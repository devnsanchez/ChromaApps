//! Direct lighting only, using the Windows report format validated by RustSynapse
//! (hardware, dock, studio). See also OpenRazer's extended matrix protocol:
//! https://github.com/openrazer/openrazer/tree/master/driver
//! The live editor sends volatile frames. Explicit static settings are read back.
use crate::lighting::{Color, device_lock, parse_color, processes};
use crate::{OutputGuard, TestDevices, UsbIdentity};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    sync::{
        Mutex,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};

mod coordination;
mod usb;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Zone {
    Mouse,
    Keyboard,
    Dock,
}
const ALL: [Zone; 3] = [Zone::Mouse, Zone::Keyboard, Zone::Dock];

impl Zone {
    fn key(self) -> &'static str {
        match self {
            Self::Mouse => "mouse",
            Self::Keyboard => "keyboard",
            Self::Dock => "dock",
        }
    }

    fn led(self, write: bool) -> u8 {
        match self {
            Self::Mouse => 4,
            Self::Dock if write => 0, // reads use 5, writing uses broadcast
            _ => 5,
        }
    }

    fn tx(self, frame: bool) -> u8 {
        static NEXT: [AtomicU8; 3] = [const { AtomicU8::new(0) }; 3];
        if self == Self::Dock || (self == Self::Mouse && frame) {
            return 0x3f;
        }
        NEXT[self as usize].update(Ordering::Relaxed, Ordering::Relaxed, |id| (id + 1) % 31)
    }
}

type Packet = [u8; 91];
fn checksum(packet: &Packet) -> u8 {
    packet[3..89].iter().fold(0, |sum, b| sum ^ b)
}

fn response<'a>(sent: &Packet, answer: &'a Packet) -> Result<Option<&'a [u8]>> {
    ensure!(
        answer[0] == 0
            && answer[2..6] == sent[2..6]
            && answer[7..9] == sent[7..9]
            && answer[6] <= 80
            && answer[89] == checksum(answer),
        "Réponse HID Razer invalide ou concurrente."
    );
    match answer[1] {
        1 => Ok(None),
        2 => Ok(Some(&answer[9..9 + usize::from(answer[6])])),
        4 => bail!("L’appareil ne répond pas. Réveille-le puis réessaie."),
        code => bail!("Commande d’éclairage refusée par le périphérique ({code:02X})."),
    }
}

struct Light {
    brightness: u8,
    effect: &'static str,
    rgb: Option<Color>,
}

impl Light {
    fn matches(&self, rgb: Color) -> bool {
        self.brightness == 255 && self.effect == "Static" && self.rgb == Some(rgb)
    }
}

struct Session<F> {
    zone: Zone,
    exchange: F,
}

impl<F: Fn(&Packet) -> Result<Vec<u8>>> Session<F> {
    fn command(&self, class: u8, cmd: u8, size: u8, args: &[u8]) -> Result<Vec<u8>> {
        let frame = class == 15 && (cmd == 3 || (cmd == 2 && args.first() == Some(&0)));
        ensure!(
            matches!(
                (class, cmd),
                (15, 2 | 3 | 4 | 0x82 | 0x84) | (7, 0x80 | 0x84)
            ) && size <= 80
                && args.len() <= usize::from(size),
            "Commande Razer non autorisée."
        );
        let mut packet: Packet = [0; 91];
        packet[2] = self.zone.tx(frame);
        packet[6..9].copy_from_slice(&[size, class, cmd]);
        packet[9..9 + args.len()].copy_from_slice(args);
        packet[89] = checksum(&packet);
        (self.exchange)(&packet)
    }

    fn brightness(&self) -> Result<u8> {
        let led = self.zone.led(false);
        let data = self.command(15, 0x84, 3, &[1, led])?;
        ensure!(
            data.len() >= 3 && data[1] == led,
            "Luminosité Razer illisible."
        );
        Ok(data[2])
    }

    fn read(&self) -> Result<Light> {
        let brightness = self.brightness()?;
        let led = self.zone.led(false);
        let data = self.command(15, 0x82, 80, &[1, led])?;
        ensure!(
            data.len() >= 6 && (data[1] == led || (data[1] == 0 && data[2] == 8)),
            "Zone d’éclairage Razer non confirmée."
        );
        let effect = match data[2] {
            0 => "Off",
            1 if data[5] == 1 => "Static",
            2 if data[5] == 1 => "Breathing",
            3 => "Spectrum",
            8 => "Direct",
            _ => "Other",
        };
        let rgb = if matches!(effect, "Static" | "Breathing") {
            Some(
                data.get(6..9)
                    .context("Couleur Razer incomplète.")?
                    .try_into()?,
            )
        } else {
            None
        };
        Ok(Light {
            brightness,
            effect,
            rgb,
        })
    }

    fn status(&self, direct: bool) -> Result<Value> {
        let mut light = self.read()?;
        // Firmware can return the stored effect underneath a temporary frame.
        // Never offer that stored color as proof of the current output.
        if direct {
            light.effect = "Direct";
            light.rgb = None;
        }
        let mut state = json!({"zone":self.zone.key(),"ready":true, "effect":light.effect,
            "rgb":light.rgb,"brightness":(u16::from(light.brightness)*100+127)/255});
        if self.zone == Zone::Mouse {
            if let Ok(data) = self.command(7, 0x80, 2, &[])
                && let [0, level, ..] = data[..]
            {
                state["battery"] = json!(u16::from(level) * 100 / 255);
            }
            if let Ok(data) = self.command(7, 0x84, 2, &[])
                && let [0, charging @ 0..=1, ..] = data[..]
            {
                state["charging"] = json!(charging == 1);
            }
        }
        Ok(state)
    }

    fn normalize(&self, value: u8) -> Result<()> {
        // Chroma already scales RGB by master and per-zone brightness.
        if value != 255 {
            self.command(15, 4, 3, &[1, self.zone.led(true), 255])?;
        }
        Ok(())
    }

    fn apply_static(&self, rgb: Color, direct: bool) -> Result<()> {
        // GET effect may return the saved color or fail while custom mode is
        // active. Confirm the zone via brightness and always leave that mode.
        // A periodic scan by another program can also interrupt a GET.
        let (brightness, write) = if direct {
            (self.brightness().or_else(|_| self.brightness())?, true)
        } else {
            let before = self.read().or_else(|_| self.read())?;
            (
                before.brightness,
                before.effect != "Static" || before.rgb != Some(rgb),
            )
        };
        if write {
            let [r, g, b] = rgb;
            self.command(15, 2, 9, &[1, self.zone.led(true), 1, 0, 0, 1, r, g, b])?;
        }
        self.normalize(brightness)?;
        // Retry only the readback. Never replay a persistent SET.
        if !self.read().is_ok_and(|value| value.matches(rgb)) {
            ensure!(
                self.read()?.matches(rgb),
                "Couleur différente après relecture USB."
            );
        }
        Ok(())
    }

    fn frame(&self, rgb: Color, first: bool) -> Result<()> {
        let brightness = if first {
            let value = self.brightness()?;
            let mut custom = [0; 12];
            custom[2] = 8;
            self.command(15, 2, 12, &custom)?;
            value
        } else {
            255
        };
        let (rows, cols) = if self.zone == Zone::Keyboard {
            (6, 22)
        } else {
            (1, 1)
        };
        let mut data = [0; 71];
        data[4] = cols - 1;
        data[5..].as_chunks_mut::<3>().0[..usize::from(cols)].fill(rgb);
        for row in 0..rows {
            data[2] = row;
            self.command(15, 3, 71, &data)?;
        }
        self.normalize(brightness)
    }
}

// Keep only a local path and timestamp between successive frames, never an
// open device handle. An error, new interface or gap forces a new handshake.
struct Stream {
    path: Vec<u16>,
    at: Option<Instant>,
}
static STREAMS: [Mutex<Option<Stream>>; 3] = [const { Mutex::new(None) }; 3];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Check,
    Known,
    Static,
    Live,
}

fn operate(
    zone: Zone,
    paths: &[u16],
    action: Action,
    color: &Value,
    guard: OutputGuard<'_>,
) -> Result<Value> {
    let lock = format!("Razer.{}", zone.key());
    let _guard = device_lock(&lock)?;
    let endpoint = usb::Endpoint::find(zone, paths)?;
    guard.check(zone.key(), || UsbIdentity::Razer(endpoint.path.to_vec()))?;
    let session = Session {
        zone,
        exchange: |p: &Packet| endpoint.exchange(p),
    };
    let mut stream = STREAMS[zone as usize]
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let previous = stream.as_ref().filter(|last| last.path == endpoint.path);
    if action == Action::Check {
        let mut status = session.status(previous.is_some())?;
        status["pid"] = json!(endpoint.pid);
        return Ok(status);
    }
    let rgb = parse_color(color)?;
    match action {
        Action::Known => {
            ensure!(
                previous.is_none() && session.read()?.matches(rgb),
                "La couleur de retour ne correspond pas à un effet fixe relu à 100 % ({}).",
                zone.key()
            );
            return Ok(Value::Null);
        }
        Action::Static => {
            session.apply_static(rgb, previous.is_some())?;
            *stream = None;
        }
        Action::Live => {
            let first = previous
                .and_then(|last| last.at)
                .is_none_or(|at| at.elapsed() > Duration::from_secs(1));
            // Even a lost acknowledgement may have selected volatile mode.
            // Keep the obligation to restore static mode on the final color.
            let current = stream.insert(Stream {
                path: endpoint.path.to_owned(),
                at: None,
            });
            session.frame(rgb, first)?;
            current.at = Some(Instant::now());
        }
        Action::Check => unreachable!(),
    }
    let verified = action == Action::Static;
    Ok(
        json!({"zone":zone.key(),"color":color,"ok":true,"verified":verified,"lastReadingMatches":verified,
        "status":if verified {"verified"}else{"sent"},
        "message":if verified {"Couleur relue en USB."}else{"Couleur envoyée en direct par USB."}}),
    )
}

fn available(action: Action) -> Result<Vec<u16>> {
    let names = processes()?;
    for (exe, label) in [
        ("razerappengine.exe", "Razer Synapse"),
        ("razer synapse.exe", "Razer Synapse"),
        ("razer synapse 3.exe", "Razer Synapse"),
        ("signalrgb.exe", "SignalRGB"),
        ("signalrgbcore.exe", "SignalRGB"),
        ("openrgb.exe", "OpenRGB"),
    ] {
        ensure!(
            !names.contains(exe),
            "{label} utilise peut-être déjà les LED Razer. Quitte-le pour utiliser l’accès USB direct."
        );
    }
    coordination::check(names.contains("rustsynapse.exe"), action != Action::Live)?;
    usb::interfaces()
}

fn run(colors: &Value, action: Action, guard: OutputGuard<'_>) -> Vec<(Zone, Result<Value>)> {
    let zones = ALL
        .into_iter()
        .filter(|zone| action == Action::Check || colors.get(zone.key()).is_some())
        .collect::<Vec<_>>();
    if zones.is_empty() {
        return vec![];
    }
    let paths = available(action);
    let paths = paths.as_deref();
    // Independent USB endpoints. A sleeping receiver must not defer lighting
    // the dock or keyboard, or cancel the other zones on a failed reply.
    std::thread::scope(|scope| {
        let jobs = zones
            .into_iter()
            .map(|zone| {
                (
                    zone,
                    scope.spawn(move || {
                        operate(
                            zone,
                            paths.map_err(|e| anyhow::anyhow!("{e}"))?,
                            action,
                            &colors[zone.key()],
                            guard,
                        )
                    }),
                )
            })
            .collect::<Vec<_>>();
        jobs.into_iter()
            .map(|(zone, job)| {
                (
                    zone,
                    job.join()
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("Accès Razer interrompu."))),
                )
            })
            .collect()
    })
}

pub(super) fn require_known(colors: &Value, devices: &TestDevices) -> Result<()> {
    for (_, result) in run(colors, Action::Known, OutputGuard::Remember(devices)) {
        result?;
    }
    Ok(())
}

pub fn products() -> Result<Vec<u16>> {
    Ok(usb::products(&usb::interfaces()?))
}

pub fn check() -> Result<Value> {
    let mut lights = json!({});
    let mut last = vec![];
    for (zone, result) in run(&Value::Null, Action::Check, OutputGuard::Normal) {
        let data = result
            .unwrap_or_else(|e| json!({"zone":zone.key(),"ready":false,"message":e.to_string()}));
        lights[zone.key()] = data.clone();
        last.push(data);
    }
    let count = last.iter().filter(|item| item["ready"] == true).count();
    let message = if count == 0 {
        last[0]["message"].clone()
    } else {
        json!(format!("{count}/3 appareils Razer disponibles en USB."))
    };
    Ok(
        json!({"ready":count == ALL.len(),"message":message,"transport":"hid","battery":lights["mouse"]["battery"],
        "charging":lights["mouse"]["charging"], "lights":lights,"lastRead":last}),
    )
}

fn apply_mode(colors: &Value, action: Action, guard: OutputGuard<'_>) -> Vec<Value> {
    run(colors, action, guard)
        .into_iter()
        .map(|(zone, result)| {
            result.unwrap_or_else(|e| {
                json!({"zone":zone.key(),"color":colors[zone.key()],"ok":false,
                    "verified":false,"status":"error","message":e.to_string()})
            })
        })
        .collect()
}

pub(super) fn apply(colors: &Value, guard: OutputGuard<'_>) -> Vec<Value> {
    apply_mode(colors, Action::Static, guard)
}
pub fn apply_live(colors: &Value) -> Vec<Value> {
    apply_mode(colors, Action::Live, OutputGuard::Normal)
}

#[cfg(test)]
mod tests;
