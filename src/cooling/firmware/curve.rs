//! Temporary duty floors on the existing Smart Fan IV curves. A process
//! failure can leave a higher floor, but never a weaker original curve.
use super::{Channel, OUTPUTS, Read, chip, connect, readings, wmi::Reader};
use crate::cooling::{asus, control::Motor};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Curve {
    mode: u8,
    source: u8,
    temp: [u8; 4],
    duty: [u8; 4],
    critical: [u8; 3],
}
impl Curve {
    fn read(io: &impl Read, bank: u8) -> Result<Self> {
        let r = |index| io.byte(bank, index);
        Ok(Self {
            source: r(0)?,
            mode: r(2)?,
            temp: [r(0x21)?, r(0x22)?, r(0x23)?, r(0x24)?],
            duty: [r(0x27)?, r(0x28)?, r(0x29)?, r(0x2a)?],
            critical: [r(0x35)?, r(0x36)?, r(0x37)?],
        })
    }
    fn validate(&self) -> Result<()> {
        // Only the exact mode and sensor routing observed on this PCB. Never
        // change Q-Fan configuration to force an unsupported channel to work.
        ensure!(
            self.mode == 0x40 && self.source == 0x1c,
            "Mode Smart Fan IV ou source thermique différents du modèle vérifié."
        );
        ensure!(
            self.temp.is_sorted()
                && self.temp[0] <= 65
                && self.temp[3] <= 100
                && self.duty.is_sorted()
                && self.duty[0] >= 51
                && self.duty[3] == 255
                && (70..=125).contains(&self.critical[0])
                && self.critical[1..] == [1, 255],
            "Courbe ou protection thermique non reconnue. Régulation d’origine conservée."
        );
        Ok(())
    }
    fn minimum(&self, channel: Channel) -> u8 {
        channel
            .floor()
            .max(60)
            .max((u16::from(self.duty[0]) * 100).div_ceil(255) as u8)
    }
    fn target(self, channel: Channel, demand: u8) -> Result<(u8, Self)> {
        self.validate()?;
        ensure!(
            (channel.floor()..=100).contains(&demand),
            "Consigne de ventilation hors limites."
        );
        let duty = demand.max(self.minimum(channel));
        let floor = (u16::from(duty) * 255).div_ceil(100) as u8;
        let mut next = self;
        let start = self
            .temp
            .iter()
            .rposition(|&t| t <= 70)
            .context("Point de protection absent.")?;
        // Never delay full speed past 70, including repeated temperature points.
        for (i, p) in next.duty.iter_mut().enumerate() {
            *p = if self.temp[i] >= self.temp[start] {
                255
            } else {
                (*p).max(floor)
            };
        }
        Ok((duty, next))
    }
}
fn baseline(io: &impl Read, bank: u8) -> Result<Curve> {
    let original = Curve::read(io, bank)?;
    original.validate()?;
    ensure!(
        original == Curve::read(io, bank)?,
        "La régulation change pendant la lecture."
    );
    Ok(original)
}
pub(super) fn describe(io: &Reader) -> Value {
    let mut channels = Vec::new();
    let mut reasons = json!({});
    let mut minimum = json!({});
    let reading = readings(io);
    for (channel, bank) in OUTPUTS {
        let key = serde_json::to_value(channel).expect("channel");
        let key = key.as_str().expect("channel name");
        let compatible = io.curve_supported().and_then(|_| baseline(io, bank));
        match compatible {
            Ok(curve) => {
                channels.push(channel);
                minimum[key] = json!(curve.minimum(channel));
            }
            Err(e) => reasons[key] = json!(format!("{e:#}")),
        }
    }
    let message = match &reading {
        Err(e) => format!("Sonde CPU indisponible. {e:#}"),
        Ok(_) => format!(
            "{} courbe(s) Smart Fan IV reconnue(s) sur 5. Aucune commande envoyée.",
            channels.len()
        ),
    };
    json!({"readable":reading.is_ok(),"channels":channels,"minimum":minimum,
        "message":message,"reasons":reasons,"verified":false})
}
pub(in crate::cooling) fn probe() -> Value {
    match connect() {
        Ok(io) => describe(&io),
        Err(e) => {
            json!({"readable":false,"channels":[],"verified":false,"message":format!("{e:#}")})
        }
    }
}

fn exclusive() -> Result<()> {
    ensure!(
        !asus::service_running()?,
        "Le service de ventilation ASUS possède les prises."
    );
    let names = crate::lighting::processes()?;
    ensure!(
        !names.is_empty()
            && !names.iter().any(|name| matches!(
                name.as_str(),
                "asusfancontrolservice.exe"
                    | "fancontrol.exe"
                    | "argusmonitor.exe"
                    | "speedfan.exe"
                    | "aisuite3.exe"
                    | "librehardwaremonitor.exe"
                    | "openhardwaremonitor.exe"
                    | "ghelper.exe"
            )),
        "Un autre gestionnaire peut modifier les ventilateurs. Contrôle direct suspendu."
    );
    Ok(())
}
pub(in crate::cooling) fn available() -> Result<()> {
    exclusive()
}

trait Bus: Read {
    fn guard(&self) -> Result<()>;
    fn write(&self, bank: u8, index: u8, data: u8) -> Result<()>;
}
impl Bus for Reader {
    fn guard(&self) -> Result<()> {
        exclusive()?;
        chip(self)?;
        Ok(())
    }
    fn write(&self, bank: u8, index: u8, data: u8) -> Result<()> {
        self.set_curve_byte(bank, index, data)
    }
}
struct Output<B, L> {
    io: B,
    bank: u8,
    channel: Channel,
    original: Curve,
    current: Curve,
    attempted: Option<Curve>,
    rotation: Rotation,
    _lock: L,
}

#[derive(Default)]
struct Rotation {
    seen: bool,
    lost: Option<Instant>,
}
impl Rotation {
    fn observe(&mut self, now: Instant, rpm: Option<u16>) -> Result<()> {
        if matches!(rpm, Some(1..=20_000)) {
            self.seen = true;
            self.lost = None;
        } else if self.seen {
            let since = self.lost.get_or_insert(now);
            ensure!(
                now.saturating_duration_since(*since) < Duration::from_secs(6),
                "Retour de vitesse perdu sur une prise qui tournait. Vérifie le ventilateur."
            );
        }
        Ok(())
    }
}

fn rotation(io: &impl Read, channel: Channel) -> Option<u16> {
    match channel {
        Channel::Cha1 => io.word(0xc0).ok(),
        Channel::Cha2 => io.word(0xc4).ok(),
        Channel::Cha3 => io.word(0xc6).ok(),
        Channel::Cpu => io
            .word(0xc2)
            .ok()
            .filter(|v| (1..=20_000).contains(v))
            .or_else(|| io.word(0xce).ok()),
        Channel::Aio => io.word(0xca).ok(),
        _ => None,
    }
}
impl<B: Bus, L> Output<B, L> {
    fn verify(&mut self) -> Result<()> {
        self.io.guard()?;
        let actual = Curve::read(&self.io, self.bank)?;
        ensure!(
            actual == self.current || Some(actual) == self.attempted,
            "Un autre contrôleur a modifié la courbe. Aucun écrasement."
        );
        self.current = actual;
        self.attempted = None;
        Ok(())
    }
    fn transition(&mut self, to: Curve) -> Result<()> {
        self.verify()?;
        // Raise hotter points first, lower cooler points first. Mid-write
        // failures are reconciled from hardware, never from a cached success.
        let increases = (0..4).rev().map(|i| (i, true));
        let decreases = (0..4).map(|i| (i, false));
        for (i, raising) in increases.chain(decreases) {
            let next = to.duty[i];
            if self.current.duty[i] == next || (next > self.current.duty[i]) != raising {
                continue;
            }
            let mut step = self.current;
            step.duty[i] = next;
            ensure!(step.duty.is_sorted(), "Transition de courbe incompatible.");
            ensure!(
                next >= self.original.duty[i],
                "Protection de la courbe d’origine."
            );
            self.verify()?;
            self.attempted = Some(step);
            self.io.write(self.bank, 0x27 + i as u8, next)?;
            self.verify()?;
            ensure!(self.current == step, "Point de courbe non confirmé.");
        }
        ensure!(self.current == to, "Courbe complète non confirmée.");
        Ok(())
    }
}
impl<B: Bus, L> Motor for Output<B, L> {
    fn set(&mut self, duty: u8) -> Result<u8> {
        self.rotation
            .observe(Instant::now(), rotation(&self.io, self.channel))?;
        let (target, next) = self.original.target(self.channel, duty)?;
        self.transition(next)?;
        Ok(target)
    }
    fn restore(&mut self) -> Result<()> {
        if self.original != self.current || self.attempted.is_some() {
            self.transition(self.original)?;
        }
        Ok(())
    }
}
pub(in crate::cooling) fn open(channel: Channel) -> Result<Box<dyn Motor>> {
    ensure!(
        super::elevated(),
        "Autorise le moteur de refroidissement dans Windows."
    );
    exclusive()?;
    let bank = OUTPUTS
        .iter()
        .find(|(c, _)| *c == channel)
        .context("Prise incompatible.")?
        .1;
    let key = match channel {
        Channel::Cha1 => "QFan.CHA1",
        Channel::Cha2 => "QFan.CHA2",
        Channel::Cha3 => "QFan.CHA3",
        Channel::Cpu => "QFan.CPU",
        Channel::Aio => "QFan.AIO",
        _ => bail!("Prise inconnue."),
    };
    let lock = crate::lighting::device_lock(key)?;
    let start = Instant::now();
    let io = connect()?;
    io.curve_supported()?;
    let original = baseline(&io, bank)?;
    super::temperature(&io)?;
    ensure!(
        start.elapsed() < Duration::from_secs(2),
        "Vérification de la courbe trop lente."
    );
    Ok(Box::new(Output {
        io,
        bank,
        channel,
        original,
        current: original,
        attempted: None,
        rotation: Rotation::default(),
        _lock: lock,
    }))
}
