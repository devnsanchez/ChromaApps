//! Firmware path for the non-WiFi B550-F. Only the local, signed Windows ACPI
//! provider is used. No ASUS application, kernel driver or port I/O library.
//! Hardware definitions: Linux hwmon nct6775-core.c and nct6775-platform.c.
//! Channel assignment checked against this board's Fan_Control.SIOBank and
//! Fan_RPM_Sensor, not inferred from the order of the connectors.
use super::Channel;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::time::Instant;
use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
mod curve;
#[cfg(test)]
mod tests;
mod wmi;
pub(super) use curve::{available, open, probe};

const BOARD: &str = "ROG STRIX B550-F GAMING";
const OUTPUTS: [(Channel, u8); 5] = [
    (Channel::Cpu, 2),
    (Channel::Cha1, 1),
    (Channel::Cha2, 3),
    (Channel::Cha3, 8),
    (Channel::Aio, 10),
];
const RPM: [(&str, u8); 6] = [
    ("cpu_rpm", 0xc2),
    ("cpu_opt_rpm", 0xce),
    ("cha1_rpm", 0xc0),
    ("cha2_rpm", 0xc4),
    ("cha3_rpm", 0xc6),
    ("aio_rpm", 0xca),
];

pub(super) fn supported() -> bool {
    let Ok(key) =
        RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"HARDWARE\DESCRIPTION\System\BIOS")
    else {
        return false;
    };
    let product: String = key.get_value("BaseBoardProduct").unwrap_or_default();
    let maker: String = key.get_value("BaseBoardManufacturer").unwrap_or_default();
    product.trim().eq_ignore_ascii_case(BOARD)
        && maker.trim().eq_ignore_ascii_case("ASUSTeK COMPUTER INC.")
}

// Only the duty points of already enabled Smart Fan IV curves. Never the
// mode, source, fan stop, temperature points, alarms, protection or BIOS.
fn writable(bank: u8, index: u8, data: u8) -> bool {
    matches!(bank, 1 | 2 | 3 | 8 | 10) && (0x27..=0x2a).contains(&index) && data >= 51
}

pub(super) fn elevated() -> bool {
    // SAFETY: this asks only about our own access token.
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

pub(super) fn sample() -> Result<Value> {
    ensure!(
        elevated(),
        "Autorise la lecture directe de la carte mère dans Windows."
    );
    let start = Instant::now();
    let data = readings(&connect()?)?;
    ensure!(
        start.elapsed().as_secs() < 3,
        "Relevé de la carte mère trop ancien."
    );
    Ok(data)
}

trait Read {
    fn byte(&self, bank: u8, index: u8) -> Result<u8>;
    fn word(&self, index: u8) -> Result<u16> {
        for _ in 0..2 {
            let hi = self.byte(4, index)?;
            let lo = self.byte(4, index + 1)?;
            if hi == self.byte(4, index)? {
                return Ok(u16::from_be_bytes([hi, lo]));
            }
        }
        anyhow::bail!("Mesure modifiée pendant la lecture.")
    }
}
impl Read for wmi::Reader {
    fn byte(&self, bank: u8, index: u8) -> Result<u8> {
        self.hwm(bank, index)
    }
}
fn chip(io: &wmi::Reader) -> Result<u16> {
    let id = u16::from_be_bytes([io.sio(0x0b, 0x20)?, io.sio(0x0b, 0x21)?]);
    ensure!(id == 0xd42b, "Révision Nuvoton non validée ({id:04X}).");
    Ok(id)
}
fn connect() -> Result<wmi::Reader> {
    ensure!(supported(), "Carte mère incompatible avec l’accès direct.");
    let io = wmi::Reader::open()?;
    chip(&io)?;
    Ok(io)
}
fn temperature(io: &impl Read) -> Result<(f64, &'static str)> {
    // AMD TSI0 encodes whole eighths of a degree. CPUTIN is a separate
    // motherboard sensor. Do not silently label it as a die measurement.
    let raw = io.word(0x09)?;
    let tsi = (raw != 0).then_some(f64::from(raw >> 5) / 8.0);
    ensure!(
        tsi.is_none_or(|t| (10.0..=125.0).contains(&t)),
        "Mesure CPU TSI0 incohérente. Régulation suspendue."
    );
    let socket = io
        .byte(4, 0x91)
        .ok()
        .filter(|v| (10..=125).contains(v))
        .map(f64::from);
    match (tsi, socket) {
        (Some(t), Some(s)) if s > t => Ok((s, "CPUTIN")),
        (Some(t), _) => Ok((t, "TSI0")),
        (_, Some(t)) => Ok((t, "CPUTIN")),
        _ => anyhow::bail!("Aucune mesure CPU exploitable sur le contrôleur Nuvoton."),
    }
}
fn readings(io: &impl Read) -> Result<Value> {
    let (t, source) = temperature(io)?;
    let mut v = json!({"cpu_temp":t,"cpu_sensor":source,"board_provider":"acpi"});
    for (name, index) in RPM {
        // NCT6798D 4C0..4CE report RPM directly, unlike 4B0 divider counts.
        match io.word(index) {
            Ok(rpm @ 0..=20_000) => v[name] = json!(rpm),
            _ => v["reasons"][name] = json!("Retour de vitesse Nuvoton indisponible."),
        }
    }
    Ok(v)
}
pub(super) fn diagnose() -> Result<Value> {
    let start = Instant::now();
    let io = connect()?;
    let mut rows = json!({});
    for (channel, bank) in OUTPUTS {
        let id = serde_json::to_value(channel)?;
        let read = |index| io.hwm(bank, index).ok();
        rows[id.as_str().context("Prise inconnue.")?] = json!({
            "bank":bank,"source":read(0),"mode":read(2),
            "temperatures":[read(0x21),read(0x22),read(0x23),read(0x24)],
            "duty":[read(0x27),read(0x28),read(0x29),read(0x2a)],
            "critical":[read(0x35),read(0x36),read(0x37)],
        });
    }
    let mut data = json!({"chip":format!("{:04X}",chip(&io)?),"hardware_write":false,
        "outputs":rows,"service_free_path":true,"tsi0":io.word(9).ok(),"cputin":io.hwm(4,0x91).ok()});
    data["readings"] = readings(&io).unwrap_or_else(|e| json!({"error":format!("{e:#}")}));
    data["elapsed_ms"] = json!(start.elapsed().as_millis());
    data["direct"] = curve::describe(&io);
    if super::asus::service_running().unwrap_or(false) {
        data["asus_reference"] =
            super::asus::sample().unwrap_or_else(|e| json!({"error":format!("{e:#}")}));
    }
    data["second_reading"] = readings(&io).unwrap_or_else(|e| json!({"error":format!("{e:#}")}));
    Ok(data)
}
