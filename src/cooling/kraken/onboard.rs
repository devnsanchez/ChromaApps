//! One-shot changes to both liquid-temperature tables. Never called by the
//! sampling loop, profile loader, simulator or RGB code. Explicit editor edits
//! send both complete curves in one pass. CLI programming retains its initial
//! full-speed pass. An unplug can still interrupt either non-atomic transfer.

use super::{COUNT, LENGTH, Pair, Report, TOTAL, compile};
use crate::{
    lighting,
    telemetry::{self, CamService},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

mod hid;

const FULL: Pair = Pair {
    fan: [100; COUNT],
    pump: [100; COUNT],
};

fn environment() -> Result<(Vec<u16>, CamService)> {
    let path = telemetry::kraken_path()?;
    let service = telemetry::service_identity()?;
    ensure!(
        crate::lease::cam_clear(&lighting::processes()?),
        "Ferme NZXT CAM et les autres gestionnaires du Kraken avant de programmer les courbes."
    );
    Ok((path, service))
}

/// PnP, service status and process names only. Do not disturb ongoing reads.
pub(super) fn probe() -> Result<Value> {
    let (_, service) = environment()?;
    Ok(json!({
        "available":true, "verified":false, "cam_service_active":matches!(service, CamService::Running(_)),
        "message":"Kraken X2 détecté. L’accès exclusif, le firmware 6.2 et les mesures seront vérifiés avant tout envoi."
    }))
}

#[derive(Clone, Copy)]
enum Program {
    Full,
    Apply(Pair),
    Edit(Pair),
}

/// Neither synthetic readings nor recovery drafts can authorize real writes.
/// The outer dispatch additionally reserves live edits for the desktop IPC.
fn request(req: &Value) -> Result<Program> {
    ensure!(
        req["confirm"] == true,
        "Confirme la programmation des deux canaux du Kraken."
    );
    let curves = match req["action"].as_str() {
        Some("cooling.kraken_apply") => true,
        Some("cooling.kraken_full") => false,
        _ => bail!("Action Kraken non reconnue."),
    };
    let allowed = |key: &str| match key {
        "action" | "confirm" | "n" => true,
        "fan" | "pump" => curves,
        "live" => curves && req["live"] == true,
        _ => false,
    };
    ensure!(
        req.as_object()
            .is_some_and(|obj| obj.keys().all(|key| allowed(key))),
        "Argument inattendu pour la programmation du Kraken."
    );
    if !curves {
        return Ok(Program::Full);
    }
    let pair = Pair::parse(req)?;
    Ok(if req["live"] == true {
        Program::Edit(pair)
    } else {
        Program::Apply(pair)
    })
}

pub(super) fn apply(req: &Value) -> Result<Value> {
    let target = request(req)?;
    ensure!(
        !cfg!(test),
        "Programmation matérielle désactivée pendant les tests."
    );
    let _change = crate::CAM_TRANSITION
        .try_lock()
        .map_err(|_| anyhow::anyhow!("Changement de session Kraken en cours."))?;
    let _guard = lighting::kraken_lock()?;
    let mut device = hid::Device::open(environment()?)?;
    transfer(&mut device, target)
}

trait Link {
    fn check(&self) -> Result<()>;
    fn sample(&mut self) -> Result<Value>;
    fn output_len(&self) -> usize;
    fn send(&mut self, packet: &Report) -> Result<usize>;
}

fn observe(device: &mut impl Link, allow_reduction: bool) -> Result<Value> {
    device.check()?;
    let started = Instant::now();
    let sample = device.sample()?;
    device.check()?;
    ensure!(
        started.elapsed() < Duration::from_secs(2),
        "Mesure Kraken trop ancienne."
    );
    ensure!(
        sample["firmware"] == "6.2",
        "Seul le micrologiciel Kraken X2 6.2 est pris en charge."
    );
    let temp = sample["liquid_temp"]
        .as_f64()
        .context("Sonde liquide absente.")?;
    let pump = sample["pump_rpm"]
        .as_u64()
        .context("Retour de pompe absent.")?;
    let fan = sample["fan_rpm"]
        .as_u64()
        .context("Retour du radiateur absent.")?;
    ensure!(
        (0.0..=100.0).contains(&temp) && pump < 65535 && fan < 65535,
        "Mesures Kraken invalides."
    );
    if allow_reduction {
        ensure!(
            (15.0..40.0).contains(&temp)
                && (1000..=3500).contains(&pump)
                && (250..=3500).contains(&fan),
            "Réduction refusée. Vérifie le liquide ({temp:.1} °C), la pompe ({pump} tr/min) et le radiateur ({fan} tr/min)."
        );
    }
    Ok(sample)
}

/// Write every index, even if a former command in this process requested
/// the same duty. CAM, sleep or a reconnect could have replaced either table.
/// FULL here selects ascending indices in compile(). It is not readback.
fn send_pair(device: &mut impl Link, pair: &Pair, sent: &mut usize) -> Result<()> {
    let packets = compile(&FULL, pair)?;
    let started = Instant::now();
    for (i, packet) in packets.iter().enumerate() {
        // The immediately preceding observation already checked the first channel.
        if i == COUNT {
            device.check()?;
        }
        ensure!(
            started.elapsed() < Duration::from_secs(2),
            "Délai de programmation Kraken dépassé."
        );
        // A short transfer is ambiguous. Never retry its suffix as a new HID report.
        ensure!(
            device.send(&packet.forward)? == device.output_len(),
            "Rapport Kraken incomplet."
        );
        *sent += 1;
    }
    Ok(())
}

fn transfer(device: &mut impl Link, program: Program) -> Result<Value> {
    // The five-byte command must fit. All remaining bytes are padding.
    ensure!(
        (5..=LENGTH).contains(&device.output_len()),
        "Longueur de rapport de sortie Kraken incompatible."
    );
    let pair = match program {
        Program::Full => FULL,
        Program::Apply(pair) | Program::Edit(pair) => pair,
    };
    pair.validate()?;
    let reduces = !matches!(program, Program::Full);
    let before = observe(device, reduces)?;
    let mut sent = 0;
    let result = (|| -> Result<Value> {
        if matches!(program, Program::Apply(_)) {
            send_pair(device, &FULL, &mut sent)?;
            observe(device, true)?;
        }
        send_pair(device, &pair, &mut sent)?;
        observe(device, reduces)
    })();
    let sample = match result {
        Ok(sample) => sample,
        Err(error) => {
            // Same exclusive handle only. A timeout may mean the last point
            // was accepted. Recover with a complete image, never an inverse
            // computed from an unverified profile or a reopened device.
            let rescue = (|| -> Result<()> {
                observe(device, false)?;
                let mut rescue_sent = 0;
                send_pair(device, &FULL, &mut rescue_sent)?;
                observe(device, false)?;
                Ok(())
            })();
            let fallback = match rescue {
                Ok(()) => "Secours à 100 % envoyé aux deux canaux, sans relecture des courbes."
                    .to_string(),
                Err(e) => {
                    format!("Secours incertain ({e}). Une programmation partielle est possible.")
                }
            };
            bail!(
                "Transfert Kraken interrompu après {sent} rapports complets. {error} {fallback} Vérifie immédiatement le refroidissement."
            );
        }
    };
    let mut message = if reduces {
        "Courbes du radiateur et de la pompe envoyées."
    } else {
        "Pompe et radiateur demandés à 100 %."
    }
    .to_owned();
    if sample["fan_rpm"] == before["fan_rpm"] && sample["pump_rpm"] == before["pump_rpm"] {
        message.push_str(" Vitesses inchangées au premier relevé.");
    }
    message.push_str(" Le Kraken ne confirme pas les courbes.");
    if sample["pump_rpm"].as_u64().unwrap_or_default() < 1000
        || sample["fan_rpm"].as_u64().unwrap_or_default() < 250
        || sample["liquid_temp"].as_f64().unwrap_or_default() >= 50.0
    {
        message.push_str(" Alerte, vérifie immédiatement le refroidissement.");
    }
    Ok(json!({
        "ok":true, "sent":true, "verified":false, "reports":sent, "reports_per_pair":TOTAL,
        "live":matches!(program, Program::Edit(_)), "before":before,
        "bytes_per_report":device.output_len(),
        "firmware":sample["firmware"], "liquid_temp":sample["liquid_temp"],
        "fan_rpm":sample["fan_rpm"], "pump_rpm":sample["pump_rpm"], "message":message
    }))
}

#[cfg(test)]
mod tests;
