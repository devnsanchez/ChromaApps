//! Sorties HID de couleur fixe ou par LED. L'inventaire ne construit jamais de transport.
//! Les paquets HID sont réservés aux actions confirmées rgb.live, rgb.apply et rgb.probe.
mod kraken;
mod refresh;
use crate::{OutputGuard, UsbIdentity};
use anyhow::{Context, Result, bail, ensure};
use hidapi::{DeviceInfo, HidApi, HidDevice};
pub(crate) use refresh::take_error as take_board_refresh_error;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    ptr::null,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_NO_MORE_FILES, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
        WAIT_ABANDONED, WAIT_OBJECT_0,
    },
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
    },
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
};

pub(crate) type Color = [u8; 3];
type Report = [u8; 65];

// HANDLE n'est pas Send. La libération du mutex a lieu sur le thread propriétaire.
struct OwnedMutex(HANDLE);
impl Drop for OwnedMutex {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

pub(crate) fn device_lock(id: &str) -> Result<impl Drop> {
    let name: Vec<_> = format!("Local\\RustCoreChroma.{id}\0")
        .encode_utf16()
        .collect();
    // SAFETY: nom UTF-16 terminé par NUL et vivant pour la durée de l'appel.
    unsafe {
        let h = CreateMutexW(null(), 0, name.as_ptr());
        ensure!(!h.is_null(), "Verrou indisponible pour {id}.");
        // Le Kraken ou une lecture complète de RustSynapse peuvent dépasser 1 s.
        // Conserver Local\RustCoreChroma.Razer.{mouse,keyboard,dock} dans les deux applications.
        let timeout = if id == "KrakenX2" || id.starts_with("Razer.") {
            2200
        } else {
            300
        };
        match WaitForSingleObject(h, timeout) {
            WAIT_OBJECT_0 => Ok(OwnedMutex(h)),
            WAIT_ABANDONED => {
                drop(OwnedMutex(h));
                bail!("Opération précédente interrompue sur {id}. Vérifier le périphérique.")
            }
            _ => {
                CloseHandle(h);
                bail!("{id} est occupé par une autre opération.")
            }
        }
    }
}

/// Même verrou local pour les mesures, l'éclairage et la régulation Kraken.
pub fn kraken_lock() -> Result<impl Drop> {
    device_lock("KrakenX2")
}

/// Liste des exécutables seulement. Aucun accès aux arguments ou aux profils.
pub(crate) fn processes() -> Result<BTreeSet<String>> {
    // SAFETY: entry a la taille attendue par Windows. On ferme le cliché même si
    // l'énumération est incomplète. Aucun handle de processus tiers n'est ouvert.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        ensure!(
            snapshot != INVALID_HANDLE_VALUE,
            "Liste des gestionnaires inaccessible."
        );
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut names = BTreeSet::new();
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            let end = entry
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(entry.szExeFile.len());
            names.insert(String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase());
            more = Process32NextW(snapshot, &mut entry);
        }
        let status = GetLastError();
        CloseHandle(snapshot);
        ensure!(
            !names.is_empty() && status == ERROR_NO_MORE_FILES,
            "Liste des gestionnaires incomplète."
        );
        Ok(names)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Target {
    Monitor,
    Board,
    Kraken,
}

const DEVICES: [Target; 3] = [Target::Monitor, Target::Board, Target::Kraken];

impl Target {
    fn identity(self) -> (&'static str, &'static str, &'static [&'static str]) {
        match self {
            Self::Monitor => ("monitor", "ASUS PG32UCDMR · arrière", &["monitor"]),
            Self::Board => ("board", "ASUS B550-F · Aura", &["board"]),
            Self::Kraken => ("kraken", "NZXT Kraken série X2", &["ring", "logo"]),
        }
    }

    fn accepts(self, vid: u16, pid: u16, interface: i32, page: u16, usage: u16) -> bool {
        match self {
            Self::Monitor => {
                (vid, pid, interface, page, usage) == (0x0b05, 0x1c9b, 1, 0xff72, 0x00a1)
            }
            Self::Board => {
                (vid, pid, interface, page, usage) == (0x0b05, 0x1939, 2, 0xff72, 0x00a1)
            }
            Self::Kraken => {
                (vid, pid, page, usage) == (0x1e71, 0x170e, 0xff00, 1)
                    && matches!(interface, -1 | 0)
            }
        }
    }

    pub(crate) fn find(self, api: &HidApi) -> Result<&DeviceInfo> {
        let mut matches = api.device_list().filter(|d| {
            self.accepts(
                d.vendor_id(),
                d.product_id(),
                d.interface_number(),
                d.usage_page(),
                d.usage(),
            )
        });
        let device = matches
            .next()
            .context("Interface HID exacte absente. Vérifier la connexion USB de données.")?;
        ensure!(
            matches.next().is_none(),
            "Plusieurs interfaces identiques. Sélection automatique refusée."
        );
        if self == Self::Board {
            let key = RegKey::predef(HKEY_LOCAL_MACHINE)
                .open_subkey(r"HARDWARE\DESCRIPTION\System\BIOS")
                .context("Carte mère non identifiable.")?;
            let board: String = key.get_value("BaseBoardProduct")?;
            let vendor: String = key.get_value("BaseBoardManufacturer")?;
            ensure!(
                board.trim().eq_ignore_ascii_case("ROG STRIX B550-F GAMING")
                    && vendor.trim().eq_ignore_ascii_case("ASUSTeK COMPUTER INC."),
                "Modèle B550-F non confirmé."
            );
        }
        Ok(device)
    }

    fn conflicts(self, names: &BTreeSet<String>) -> Vec<&'static str> {
        let mut checks = vec![
            ("OpenRGB", &["openrgb.exe"][..]),
            (
                "SignalRGB",
                &["signalrgb.exe", "signalrgbcore.exe", "whirlwindfx.exe"],
            ),
        ];
        match self {
            Self::Kraken => checks.extend([
                ("NZXT CAM", &crate::inventory::CAM_EXES[..]),
                ("FanControl", &["fancontrol.exe"][..]),
                ("liquidctl", &["liquidctl.exe"][..]),
            ]),
            _ => checks.extend([
                ("ASUS LightingService", &["lightingservice.exe"][..]),
                ("Aura", &["aura.exe", "auracreator.exe"][..]),
            ]),
        }
        checks
            .into_iter()
            .filter_map(|(label, exes)| exes.iter().any(|e| names.contains(*e)).then_some(label))
            .collect()
    }

    // L'ouverture HID partagée réussit aussi quand ASUS maintient les LED
    // éteintes. Ne jamais annoncer un envoi dans ce cas. Seule la tour peut
    // demander la session temporaire depuis l'éditeur de couleur.
    fn needs_exclusive(self, conflicts: &[&str]) -> bool {
        self == Self::Board && conflicts == ["ASUS LightingService"]
    }
}

fn check_targets(req: &Value) -> Result<&'static [Target]> {
    match req.get("target") {
        None => Ok(&DEVICES),
        Some(target) if target == "board" => Ok(&[Target::Board]),
        _ => bail!("Cible de diagnostic inconnue."),
    }
}

fn check(req: &Value) -> Result<Value> {
    let targets = check_targets(req)?;
    // L'accès à la tour ne doit pas attendre une lecture de température du Kraken.
    let _kraken = targets
        .contains(&Target::Kraken)
        .then(kraken_lock)
        .transpose()?;
    let api = HidApi::new().context("Inventaire HID indisponible.")?;
    let names = processes()?;
    let dynamic = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Lighting")
        .ok()
        .and_then(|k| k.get_value::<u32, _>("AmbientLightingEnabled").ok())
        .map(|v| v != 0);
    let devices: Vec<_> = targets.iter().copied().map(|target| {
        let (id, name, zones) = target.identity();
        let found = target.find(&api);
        let detected = found.is_ok();
        let mut conflicts = target.conflicts(&names);
        if target == Target::Kraken
            && !conflicts.contains(&"NZXT CAM")
            && !kraken::ready()
        {
            conflicts.push("CAMService");
        }
        let ready = detected && conflicts.is_empty();
        let message = match found {
            Err(error) => error.to_string(),
            Ok(_) if !ready => blocked_message(&conflicts),
            Ok(_) => "Identité vérifiée. Aucune commande de test envoyée.".into(),
        };
        json!({"id":id,"name":name,"zones":zones,"detected":detected,"ready":ready,
               "needsExclusive":detected && target.needs_exclusive(&conflicts),"conflicts":conflicts,"message":message})
    }).collect();
    Ok(
        json!({"ok":true,"devices":devices,"dynamicLighting":dynamic,
        "armouryCrateService":names.contains("armourycrate.service.exe"),
        "asusFanControlService":names.contains("asusfancontrolservice.exe")}),
    )
}

fn blocked_message(conflicts: &[&str]) -> String {
    match conflicts {
        ["ASUS LightingService"] => return "LightingService gère ces LED. L’accès USB exclusif est disponible dans Paramètres.".into(),
        ["CAMService"] => return "État de CAMService inconnu ou en transition. Réessaie dans un instant.".into(),
        _ => {}
    }
    format!(
        "Conflit potentiel avec {}. Libérer le contrôle de cet appareil dans le logiciel concerné avant de réessayer.",
        conflicts.join(", ")
    )
}

pub(crate) fn parse_color(value: &Value) -> Result<Color> {
    let raw = value
        .as_str()
        .and_then(|s| s.strip_prefix('#'))
        .filter(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .context("Couleur invalide, format attendu #RRGGBB.")?;
    let [_, r, g, b] = u32::from_str_radix(raw, 16)?.to_be_bytes();
    Ok([r, g, b])
}

#[derive(Default, Debug)]
struct Pixels {
    monitor: Option<Vec<Color>>,
    strip: Option<Vec<Color>>,
    ring: Option<[Color; 8]>,
}

impl Pixels {
    fn parse(req: &Value) -> Result<Self> {
        let Some(value) = req.get("pixels").filter(|p| !p.is_null()) else {
            return Ok(Self::default());
        };
        let mut pixels = Self::default();
        for (zone, list) in value.as_object().context("Objet pixels attendu.")? {
            ensure!(
                req["colors"].get(zone).is_some(),
                "La zone des LED doit être sélectionnée dans colors."
            );
            let list = list
                .as_array()
                .context("Liste de couleurs par LED attendue.")?;
            let valid_length = match zone.as_str() {
                "ring" => list.len() == 8,
                "monitor" => (1..=20).contains(&list.len()),
                "board" => {
                    (1..=120).contains(&list.len())
                        && req["boardLeds"].as_u64() == Some(list.len() as u64)
                }
                _ => bail!("Cette zone ne prend pas en charge les couleurs par LED."),
            };
            ensure!(valid_length, "Nombre de LED incorrect pour {zone}.");
            let values = list.iter().map(parse_color).collect::<Result<Vec<_>>>()?;
            match zone.as_str() {
                "ring" => {
                    pixels.ring = Some(
                        values
                            .try_into()
                            .map_err(|_| anyhow::anyhow!("Huit LED requises sur l’anneau."))?,
                    )
                }
                "board" => pixels.strip = Some(values),
                "monitor" => pixels.monitor = Some(values),
                _ => unreachable!(),
            }
        }
        Ok(pixels)
    }
}

/// Validation pure pour la prévisualisation, l'import ou une scène de retour.
pub fn validate_pixels(req: &Value) -> Result<()> {
    Pixels::parse(req).map(|_| ())
}

#[derive(Default, Debug)]
struct Scene {
    monitor: Option<Color>,
    board: Option<Color>,
    ring: Option<Color>,
    logo: Option<Color>,
    board_leds: Option<u8>,
    board_gen1: bool,
    board_static: bool,
    profile_epoch: Option<u64>,
    refresh_epoch: Option<u64>,
    pixels: Pixels,
}

impl Scene {
    fn parse(req: &Value) -> Result<Self> {
        ensure!(
            req["confirm"] == true,
            "Confirmer explicitement l'application des couleurs."
        );
        let colors = req["colors"].as_object().context("Zones RGB manquantes.")?;
        ensure!(!colors.is_empty(), "Aucune zone sélectionnée.");
        let mut scene = Self {
            pixels: Pixels::parse(req)?,
            ..Self::default()
        };
        for (zone, value) in colors {
            let color = Some(parse_color(value)?);
            match zone.as_str() {
                "monitor" => scene.monitor = color,
                "board" => scene.board = color,
                "ring" => scene.ring = color,
                "logo" => scene.logo = color,
                _ => bail!("Zone inconnue pour le pilote HID."),
            }
        }
        if let Some(value) = req.get("boardLeds").filter(|v| !v.is_null()) {
            let count = value
                .as_u64()
                .filter(|n| (1..=120).contains(n))
                .context("Nombre de LED adressables attendu entre 1 et 120.")?;
            scene.board_leds = Some(count as u8);
        }
        if let Some(value) = req.get("boardGen1").filter(|v| !v.is_null()) {
            scene.board_gen1 = value.as_bool().context("Option boardGen1 invalide.")?;
            ensure!(
                !scene.board_gen1 || (scene.board.is_some() && scene.board_leds.is_some()),
                "La compatibilité Gen1 exige une cible board et la longueur de sa chaîne ARGB."
            );
        }
        if let Some(value) = req.get("boardStatic").filter(|v| !v.is_null()) {
            scene.board_static = value.as_bool().context("Option boardStatic invalide.")?;
            ensure!(
                !scene.board_static
                    || (scene.board.is_some()
                        && scene.board_leds.is_some()
                        && !scene.board_gen1
                        && scene.pixels.strip.is_none()),
                "Le mode fixe embarqué exige board, boardLeds et une couleur uniforme, sans Gen1."
            );
        }
        Ok(scene)
    }
}

trait Link {
    fn send(&self, report: &Report) -> Result<()>;
    fn receive(&self, timeout_ms: i32) -> Result<Option<Report>>;
    fn wait_for_board(&self, delay: Duration, check_access: bool) -> Result<()>;
}

impl Link for HidDevice {
    fn wait_for_board(&self, delay: Duration, check_access: bool) -> Result<()> {
        std::thread::sleep(delay);
        if check_access {
            let conflicts = Target::Board.conflicts(&processes()?);
            ensure!(conflicts.is_empty(), "{}", blocked_message(&conflicts));
        }
        Ok(())
    }

    fn send(&self, report: &Report) -> Result<()> {
        let n = self.write(report).map_err(|_| {
            anyhow::anyhow!("Envoi HID impossible. Vérifier les autres gestionnaires.")
        })?;
        ensure!(n == report.len(), "Envoi HID incomplet.");
        Ok(())
    }

    fn receive(&self, timeout_ms: i32) -> Result<Option<Report>> {
        let mut reply = [0; 65];
        let n = self
            .read_timeout(&mut reply, timeout_ms)
            .map_err(|_| anyhow::anyhow!("Lecture HID interrompue."))?;
        if n == 0 {
            return Ok(None);
        }
        // La table B0 de la carte mère utilise notamment l'octet 33 inclus.
        // Une réponse courte ne doit jamais être complétée implicitement par des zéros.
        let min = match reply[1] {
            0x30 => 34,
            0x02 => 18,
            0x31 => 6,
            _ => 2,
        };
        ensure!(
            n >= min,
            "Réponse Aura incomplète ({n} octets sur {min} nécessaires)."
        );
        Ok(Some(reply))
    }
}

fn packet<const N: usize>(prefix: [u8; N]) -> Report {
    let mut data = [0; 65];
    data[..N].copy_from_slice(&prefix);
    data
}

// Répartition du Kraken X2, logo en GRB, huit LED de l'anneau en RGB.
// 02 4C est le seul rapport de sortie Kraken de ce module.
fn kraken_report(
    logo: Option<Color>,
    ring: Option<Color>,
    pixels: Option<&[Color; 8]>,
) -> Result<Report> {
    ensure!(
        pixels.is_none() || ring.is_some(),
        "Anneau non sélectionné."
    );
    let (channel, [r, g, b], band) = match (logo, ring) {
        (Some(a), Some(b)) => (0, a, b),
        (Some(a), None) => (1, a, a),
        (None, Some(b)) => (2, b, b),
        (None, None) => bail!("Aucune LED Kraken sélectionnée."),
    };
    let mut p = packet([2, 0x4c, channel, 0, 2, g, r, b]);
    let cells = p[8..32].as_chunks_mut::<3>().0;
    if let Some(colors) = pixels {
        cells.copy_from_slice(colors);
    } else {
        cells.fill(band);
    }
    Ok(p)
}

fn clear_replies(link: &impl Link) -> Result<()> {
    for _ in 0..64 {
        if link.receive(10)?.is_none() {
            return Ok(());
        }
    }
    bail!("Réponses HID concurrentes. Libérer le contrôle Aura.")
}

fn query(link: &impl Link, command: u8) -> Result<Report> {
    ensure!(
        matches!(command, 0x82 | 0xb0),
        "Commande d'interrogation Aura non autorisée."
    );
    clear_replies(link)?;
    link.send(&packet([0xec, command]))?;
    let resp = link.receive(500)?.ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!(
                "Aucune réponse Aura à EC {command:02X}. Vérifier Aura Sync et la liaison USB."
            ),
        )
    })?;
    ensure!(
        resp[..2] == [0xec, command & 0x7f],
        "Réponse Aura inattendue à EC {command:02X} ({:02X} {:02X}).",
        resp[0],
        resp[1]
    );
    Ok(resp)
}

fn monitor_count(link: &impl Link) -> Result<u8> {
    let leds = query(link, 0xb0)?[32];
    ensure!(
        (1..=20).contains(&leds),
        "Nombre de LED du PG32UCDMR non reconnu ({leds})."
    );
    Ok(leds)
}

#[derive(Debug)]
struct Channel {
    id: u8,
    kind: u8,
    max: u8,
}

// EC 31 choisit l'entrée à interroger, EC B1 demande sa description. Ces
// commandes ne sélectionnent pas de mode lumineux et ne valident aucune couleur.
fn effect_channels(link: &impl Link) -> Result<Vec<Channel>> {
    let mut channels = Vec::new();
    for id in 0..16 {
        clear_replies(link)?;
        link.send(&packet([0xec, 0x31, id]))?;
        link.send(&packet([0xec, 0xb1]))?;
        let Some(r) = link.receive(500)? else { break };
        ensure!(
            r[..3] == [0xec, 0x31, id],
            "Réponse inattendue pour le canal Aura {id} ({:02X} {:02X} {:02X}).",
            r[0],
            r[1],
            r[2]
        );
        if r[3] == 0 {
            break;
        }
        channels.push(Channel {
            id,
            kind: r[3],
            max: r[5],
        });
    }
    Ok(channels)
}

struct BoardInfo {
    firmware: String,
    fixed: u8,
    headers: u8,
    strips: u8,
    channels: Vec<Channel>,
    fixed_modes: Vec<u8>,
    strip_mode: Option<u8>,
    strip_max: Option<u8>,
    mapping: &'static str,
}

impl BoardInfo {
    fn read(link: &impl Link) -> Result<Self> {
        let version = query(link, 0x82)?;
        let bytes = &version[2..18];
        let end = bytes
            .iter()
            .position(|v| *v == 0 || *v == 0xff)
            .unwrap_or(bytes.len());
        ensure!(
            end >= 4 && bytes[..end].iter().all(u8::is_ascii_graphic),
            "Micrologiciel Aura non identifié."
        );
        let firmware = String::from_utf8_lossy(&bytes[..end]).into_owned();
        let config = query(link, 0xb0)?;
        let fixed = config[4 + 0x1b];
        let headers = config[4 + 0x1d];
        let strips = config[4 + 2];
        let channels = effect_channels(link)?;
        let mut fixed_modes: Vec<_> = channels
            .iter()
            .filter(|c| c.kind & 0xf0 == 0x10)
            .map(|c| c.id)
            .collect();
        let mut addressable = channels.iter().filter(|c| c.kind == 0x20);
        let first = addressable.next();
        let strip_max = first.map(|c| c.max).filter(|n| *n > 0);
        let mut strip_mode = first.map(|c| c.id);
        let mapping = if channels.is_empty() {
            // Repli du pilote AuraMainboardController si la carte ne publie
            // aucune table de canaux. Le modèle ciblé a une seule prise ARGB.
            let reversed = firmware.starts_with("AULA3-AR32");
            fixed_modes.push(u8::from(reversed));
            strip_mode = Some(u8::from(!reversed));
            "firmware"
        } else if !fixed_modes.is_empty()
            && first.is_some()
            && addressable.next().is_none()
            && channels.len() == fixed_modes.len() + 1
        {
            "reported"
        } else {
            "incomplete"
        };
        Ok(Self {
            firmware,
            fixed,
            headers,
            strips,
            channels,
            fixed_modes,
            strip_mode,
            strip_max,
            mapping,
        })
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            (1..=20).contains(&self.fixed)
                && self.headers <= 2
                && self.headers <= self.fixed
                && self.strips == 1,
            "Topologie Aura inattendue ({} LED fixes, {} RGB, {} ARGB). Aucun changement de mode.",
            self.fixed,
            self.headers,
            self.strips
        );
        ensure!(
            self.mapping != "incomplete",
            "Table des canaux Aura ambiguë. Aucun changement de mode."
        );
        Ok(())
    }

    fn describe(&self) -> Value {
        let channels: Vec<_> = self
            .channels
            .iter()
            .map(|c| {
                let kind = match c.kind & 0xf0 {
                    0x10 => "fixed",
                    0x20 => "argb",
                    _ => "unknown",
                };
                json!({"id":c.id,"kind":kind,"index":c.kind&0x0f,"maxLeds":c.max})
            })
            .collect();
        json!({"firmware":self.firmware,"fixedLeds":self.fixed,"rgbHeaders":self.headers,
              "argbHeaders":self.strips,"channels":channels,"mapping":self.mapping,
              "fixedModes":self.fixed_modes,"argbMode":self.strip_mode,"argbMaxLeds":self.strip_max,
              "compatible":self.validate().is_ok(),"actualStripLeds":null})
    }
}

fn inspect_topology(target: Target, link: &impl Link) -> Result<Value> {
    match target {
        Target::Board => Ok(BoardInfo::read(link)?.describe()),
        Target::Monitor => Ok(
            json!({"ledCount":monitor_count(link)?,"independentFront":false,
            "independentStand":false,"zones":["monitor"]}),
        ),
        Target::Kraken => bail!("Sonde Aura incompatible avec le Kraken."),
    }
}

fn read_topology(target: Target) -> Result<Value> {
    let _guard = device_lock(match target {
        Target::Board => "B550Aura",
        Target::Monitor => "PG32Aura",
        Target::Kraken => bail!("Cible non autorisée."),
    })?;
    let api = HidApi::new().context("Inventaire HID indisponible.")?;
    let info = target.find(&api)?;
    let conflicts = target.conflicts(&processes()?);
    ensure!(conflicts.is_empty(), "{}", blocked_message(&conflicts));
    let dev = info.open_device(&api).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            "Interface Aura occupée ou absente.",
        )
    })?;
    inspect_topology(target, &dev)
}

pub(crate) fn board_topology() -> Result<Value> {
    read_topology(Target::Board)
}

/// Interrogation active, limitée aux paquets descriptifs du périphérique choisi.
/// Ne jamais appeler automatiquement durant l'inventaire.
pub fn probe(params: &Value) -> Result<Value, String> {
    if params["confirm"] != true {
        return Err("Confirmer l’interrogation USB Aura.".into());
    }
    let target = match params["target"].as_str() {
        Some("monitor") => Target::Monitor,
        Some("board") => Target::Board,
        _ => return Err("Choisir board ou monitor pour l’interrogation Aura.".into()),
    };
    let id = target.identity().0;
    Ok(match read_topology(target) {
        Ok(topology) => {
            let message = if topology["compatible"] == false {
                "Configuration lue, contrôle bloqué car les canaux ne correspondent pas au pilote."
            } else {
                "Configuration lue par USB. Aucune commande de mode ou de couleur envoyée."
            };
            json!({"ok":true,"target":id,"topology":topology,"message":message})
        }
        Err(e) => json!({"ok":false,"target":id,"topology":null,"message":e.to_string()}),
    })
}

fn direct(
    link: &impl Link,
    channel: u8,
    count: u8,
    color: Color,
    pixels: Option<&[Color]>,
) -> Result<()> {
    ensure!(
        count > 0
            && count <= 120
            && matches!(channel, 0 | 4)
            && pixels.is_none_or(|values| values.len() == usize::from(count)),
        "Zone Aura invalide."
    );
    for offset in (0..count).step_by(20) {
        let n = (count - offset).min(20);
        let commit = if offset + n == count { 0x80 } else { 0 };
        let mut p = packet([0xec, 0x40, channel | commit, offset, n]);
        let cells = p[5..5 + 3 * n as usize].as_chunks_mut::<3>().0;
        if let Some(colors) = pixels {
            cells.copy_from_slice(&colors[usize::from(offset)..usize::from(offset + n)]);
        } else {
            cells.fill(color);
        }
        link.send(&p)?;
    }
    Ok(())
}

fn monitor(
    link: &impl Link,
    color: Color,
    pixels: Option<&[Color]>,
    measured: &mut Option<u8>,
) -> Result<()> {
    let leds = monitor_count(link)?;
    *measured = Some(leds);
    ensure!(
        pixels.is_none_or(|values| values.len() == usize::from(leds)),
        "Le PG32UCDMR indique {leds} LED. Adapter la liste. Aucun changement de mode."
    );
    link.send(&packet([0xec, 0x35, 0, 0, 0, 0xff, 0, 0, 1]))?;
    direct(link, 4, leds, color, pixels)
}

fn known_ar42(info: &BoardInfo) -> bool {
    info.firmware == "AULA3-AR42-0222"
        && info.mapping == "reported"
        && info.fixed == 5
        && info.headers == 2
        && info.fixed_modes == [0, 1, 2, 3, 4]
        && info.strip_mode == Some(5)
        && info.strip_max == Some(120)
}

fn wants_light(color: Color, pixels: Option<&[Color]>) -> bool {
    color != [0; 3] || pixels.is_some_and(|p| p.iter().any(|c| *c != [0; 3]))
}

// Aura Dark coupe la sortie indépendamment de la couleur du canal.
// Séquence de réactivation observée dans Armoury Crate (Polylux §9.4.0b).
// Ni changement d'effet de veille, ni enregistrement EC 3F.
fn enable_ar42(
    link: &impl Link,
    info: &BoardInfo,
    color: Color,
    pixels: Option<&[Color]>,
) -> Result<()> {
    if known_ar42(info) && wants_light(color, pixels) {
        for bank in [1, 0] {
            link.send(&packet([0xec, 0x38, bank, 1]))?;
        }
    }
    Ok(())
}

/// Variante lumineuse embarquée sans commande de sauvegarde. Sur le firmware
/// AR42, les cinq entrées fixes prennent les bits 0 à 4 du masque et la prise
/// ARGB a une couleur d'effet unique (bit 5), quelle que soit sa longueur.
fn board_static(link: &impl Link, color: Color, count: u8) -> Result<()> {
    let info = BoardInfo::read(link)?;
    info.validate()?;
    ensure!(
        known_ar42(&info) && (1..=120).contains(&count),
        "Le mode fixe embarqué est réservé à la configuration B550-F AR42 identifiée."
    );
    enable_ar42(link, &info, color, None)?;
    send_static(link, color)
}

fn send_static(link: &impl Link, color: Color) -> Result<()> {
    // OpenRGB AuraMainboardController::SetMode et SendColor. Pas de mode
    // d'extinction, d'enregistrement EC 3F ni de bascule de génération.
    for (mode, first, n, mask) in [(0, 0, 5, 0x1f), (5, 5, 1, 0x20)] {
        link.send(&packet([0xec, 0x35, mode, 0, 0, 1]))?;
        let mut p = packet([0xec, 0x36, 0, mask, 0]);
        p[5..].as_chunks_mut::<3>().0[first..first + n].fill(color);
        link.send(&p)?;
    }
    Ok(())
}

fn board(
    link: &impl Link,
    color: Color,
    board_leds: Option<u8>,
    pixels: Option<&[Color]>,
    gen1: bool,
    profile: Option<u64>,
) -> Result<(u8, u8, bool)> {
    ensure!(
        board_leds.is_none_or(|n| (1..=120).contains(&n))
            && pixels.is_none_or(|values| Some(values.len()) == board_leds.map(usize::from)),
        "Longueur ARGB différente du nombre de LED configuré."
    );
    ensure!(
        !gen1 || board_leds.is_some(),
        "Nombre de LED ARGB requis pour Gen1."
    );
    let info = BoardInfo::read(link)?;
    info.validate()?;
    check_profile(profile)?;
    if let (Some(count), Some(max)) = (board_leds, info.strip_max) {
        ensure!(
            count <= max,
            "La prise ARGB indique une capacité de {max} LED. Vérifier la longueur."
        );
    }
    let strip_mode = info.strip_mode.context("Canal ARGB non identifié.")?;
    if board_leds.is_some() {
        enable_ar42(link, &info, color, pixels)?;
    }
    if gen1 {
        // Opt-in seulement. Même séquence et délais qu'OpenRGB SetGen1.
        link.send(&packet([0xec, 0x52, 0x53, 0, 1]))?;
        let _ = link.receive(100)?;
        std::thread::sleep(std::time::Duration::from_millis(50));
        check_profile(profile)?;
    }
    let ar42 = known_ar42(&info);
    let fixed_mode = info.fixed_modes[0];
    let mut modes = info.fixed_modes;
    if board_leds.is_some() {
        modes.push(strip_mode);
    }
    modes.sort_unstable();
    for mode in modes {
        link.send(&packet([0xec, 0x35, mode, 0, 0, 0xff]))?;
    }
    if gen1 {
        // Après SetGen1, OpenRGB effectue aussi DeviceUpdateMode pour chacune
        // des deux zones avant son tout premier DeviceUpdateLEDs.
        for mode in [fixed_mode, strip_mode] {
            link.send(&packet([0xec, 0x35, mode, 0, 0, 0xff]))?;
        }
    }
    check_profile(profile)?;
    send_board(link, color, info.fixed, board_leds, pixels)?;
    Ok((info.fixed, strip_mode, ar42))
}

fn send_board(
    link: &impl Link,
    color: Color,
    fixed: u8,
    board_leds: Option<u8>,
    pixels: Option<&[Color]>,
) -> Result<()> {
    direct(link, 4, fixed, color, None)?;
    if let Some(count) = board_leds {
        direct(link, 0, count, color, pixels)?;
    }
    Ok(())
}

// Une initialisation par geste. Le cache ne conserve ni poignée USB ni
// réglage sur disque. Le maintien Gen1 utilise sa propre poignée de session.
struct BoardBurst {
    lit: bool,
    path: std::ffi::CString,
    when: std::time::Instant,
    leds: Option<u8>,
    gen1: bool,
    onboard: bool,
    fixed: u8,
    strip_mode: u8,
    ar42: bool,
}

// L'interface peut remplacer une sélection pendant que le thread USB garde
// la poignée. L'annulation ne doit donc jamais attendre le verrou de la carte.
static PROFILE_EPOCH: AtomicU64 = AtomicU64::new(0);

pub fn board_profile_epoch() -> u64 {
    PROFILE_EPOCH.load(Ordering::SeqCst)
}

pub fn cancel_board_profile() {
    PROFILE_EPOCH.fetch_add(1, Ordering::SeqCst);
}

fn check_profile(epoch: Option<u64>) -> Result<()> {
    ensure!(
        epoch.is_none_or(|id| id == board_profile_epoch()),
        "Profil remplacé."
    );
    Ok(())
}

// Sur l'AR42, une seule trame après la bascule Gen1 peut laisser revenir
// l'arc-en-ciel. Reproduire un geste court, sans réinitialiser la prise.
fn finish_profile(link: &impl Link, scene: &Scene, fixed: u8) -> Result<()> {
    let color = scene.board.context("Couleur carte manquante.")?;
    for frame in 1..=24 {
        link.wait_for_board(Duration::from_millis(65), frame % 4 == 0)?;
        check_profile(scene.profile_epoch)?;
        send_board(
            link,
            color,
            fixed,
            scene.board_leds,
            scene.pixels.strip.as_deref(),
        )?;
    }
    Ok(())
}

fn board_burst() -> std::sync::MutexGuard<'static, Option<BoardBurst>> {
    static BURST: std::sync::Mutex<Option<BoardBurst>> = std::sync::Mutex::new(None);
    BURST.lock().unwrap_or_else(|e| e.into_inner())
}

// ASUS peut changer les modes sans changer le chemin HID, même entre deux
// couleurs d'un même geste. La reprise doit alors réinitialiser les canaux.
pub(crate) fn reset_board_burst() {
    *board_burst() = None;
}

fn board_frame(
    cache: &mut Option<BoardBurst>,
    link: &impl Link,
    path: &std::ffi::CStr,
    scene: &Scene,
    live: bool,
    settled: bool,
) -> Result<bool> {
    let color = scene.board.context("Couleur carte manquante.")?;
    let pixels = scene.pixels.strip.as_deref();
    let profile = scene.profile_epoch.filter(|_| scene.board_gen1 && !settled);
    // Un verrouillage peut aussi annuler une confirmation manuelle en attente.
    check_profile(profile.or(scene.refresh_epoch))?;
    // take invalide la série si un seul envoi échoue.
    let warm = cache.take().filter(|b| {
        live && b.path.as_c_str() == path
            && b.when.elapsed() < std::time::Duration::from_secs(3)
            && b.leds == scene.board_leds
            && b.gen1 == scene.board_gen1
            && b.onboard == scene.board_static
            && (b.lit || !wants_light(color, pixels))
    });
    let (fixed, strip_mode, ar42) = if settled {
        let b = warm.context("La session USB de la tour a changé. Renvoie la couleur.")?;
        ensure!(b.gen1 && !b.onboard, "Reprise réservée au ruban Gen1.");
        let count = b.leds.context("Longueur ARGB manquante.")?;
        link.send(&packet([0xec, 0x35, b.strip_mode, 0, 0, 0xff]))?;
        direct(link, 0, count, color, pixels)?;
        (b.fixed, b.strip_mode, b.ar42)
    } else if let Some(b) = warm {
        if b.onboard {
            send_static(link, color)?;
        } else {
            send_board(link, color, b.fixed, b.leds, pixels)?;
        }
        (b.fixed, b.strip_mode, b.ar42)
    } else if scene.board_static {
        board_static(
            link,
            color,
            scene.board_leds.context("Longueur ARGB manquante.")?,
        )?;
        (5, 5, true)
    } else {
        board(
            link,
            color,
            scene.board_leds,
            pixels,
            scene.board_gen1,
            profile,
        )?
    };
    if ar42 && profile.is_some() {
        finish_profile(link, scene, fixed)?;
    }
    if live {
        *cache = Some(BoardBurst {
            lit: wants_light(color, pixels),
            path: path.into(),
            when: std::time::Instant::now(),
            leds: scene.board_leds,
            gen1: scene.board_gen1,
            onboard: scene.board_static,
            fixed,
            strip_mode,
            ar42,
        });
    }
    Ok(ar42 && profile.is_some())
}

fn apply_device(
    target: Target,
    scene: &Scene,
    api: &HidApi,
    monitor_count: &mut Option<u8>,
    live: bool,
    settled: bool,
) -> Result<BoardOutput> {
    let _guard = device_lock(match target {
        Target::Board => "B550Aura",
        Target::Monitor => "PG32Aura",
        Target::Kraken => "KrakenX2",
    })?;
    let info = target.find(api)?;
    let conflicts = target.conflicts(&processes()?);
    ensure!(conflicts.is_empty(), "{}", blocked_message(&conflicts));
    if target == Target::Kraken {
        return kraken::send(
            info,
            &kraken_report(scene.logo, scene.ring, scene.pixels.ring.as_ref())?,
        )
        .map(|()| BoardOutput::default());
    }
    let dev = info
        .open_device(api)
        .map_err(|_| anyhow::anyhow!("Interface HID occupée ou déconnectée."))?;
    match target {
        Target::Monitor => monitor(
            &dev,
            scene.monitor.context("Couleur écran manquante.")?,
            scene.pixels.monitor.as_deref(),
            monitor_count,
        )
        .map(|()| BoardOutput::default()),
        Target::Board => {
            let mut cache = board_burst();
            let repeated = board_frame(&mut cache, &dev, info.path(), scene, live, settled)?;
            let refresh = refresh::Frame::prepare(scene, cache.as_ref(), repeated, settled);
            drop(cache);
            let maintained = refresh.is_some();
            if let Some(frame) = refresh {
                frame.start(dev)?;
            }
            Ok(BoardOutput {
                repeated,
                maintained,
            })
        }
        Target::Kraken => unreachable!(),
    }
}

#[derive(Default)]
struct BoardOutput {
    repeated: bool,
    maintained: bool,
}

fn apply(req: &Value, scene: &Scene, guard: OutputGuard<'_>) -> Result<Value> {
    // L'énumération HID elle-même peut omettre une interface ouverte en
    // exclusivité. Conserver le verrou depuis l'inventaire jusqu'à l'envoi.
    let _kraken = (scene.ring.is_some() || scene.logo.is_some())
        .then(kraken_lock)
        .transpose()?;
    let api = HidApi::new().context("Inventaire HID indisponible.")?;
    let mut results = Vec::new();
    let mut success = true;
    for target in DEVICES {
        let (key, _, zones) = target.identity();
        if !zones.iter().any(|z| req["colors"].get(*z).is_some()) {
            continue;
        }
        let mut monitor_count = None;
        let mut output = BoardOutput::default();
        let selected = target.find(&api).and_then(|info| {
            guard.check(key, || {
                UsbIdentity::Hid(
                    info.path().to_owned(),
                    info.serial_number().map(str::to_owned),
                )
            })
        });
        let (status, message) = if let Err(e) = selected {
            ("blocked", e.to_string())
        } else {
            let conflicts = target.conflicts(&processes()?);
            if target.needs_exclusive(&conflicts) {
                (
                    "exclusiveRequired",
                    "ASUS contrôle la tour. Active l’accès exclusif pour ses LED.".into(),
                )
            } else if !conflicts.is_empty() {
                ("blocked", blocked_message(&conflicts))
            } else {
                let live = req["action"] == "rgb.live";
                match apply_device(target, scene, &api, &mut monitor_count, live, live && req["settled"] == true) {
                    Ok(sent) if sent.maintained => {
                        output = sent;
                        ("sent", "Couleur envoyée. Maintien du ruban Gen1 actif pendant la session. À confirmer sur les LED.".into())
                    }
                    Ok(sent) if sent.repeated => {
                        output = sent;
                        ("sent", "Couleur envoyée en série sur la tour. À confirmer sur les LED.".into())
                    }
                    Ok(_) if target == Target::Board && scene.board_static =>
                        ("sent","Couleur fixe embarquée envoyée aux deux zones, sans sauvegarde. À confirmer sur la tour.".into()),
                    Ok(_) if target == Target::Board && scene.board_leds.is_none() =>
                        ("sent","Envoyée, à confirmer. Zones fixes uniquement. Renseigner le nombre de LED pour la prise ARGB.".into()),
                    Ok(_) => ("sent","Envoyée, à confirmer sur le périphérique.".into()),
                    Err(e) => ("error", format!("{e} Vérifier l’état du périphérique avant un nouvel essai.")),
                }
            }
        };
        let ok = status == "sent";
        // Les conflits et les échecs d'ouverture précèdent board_frame.
        if target == Target::Board && !ok {
            reset_board_burst();
        }
        success &= ok;
        for &zone in zones {
            if let Some(color) = req["colors"].get(zone) {
                let count = match zone {
                    "monitor" => monitor_count,
                    "board" => scene.board_leds,
                    "ring" => Some(8),
                    "logo" => Some(1),
                    _ => None,
                };
                results.push(json!({"zone":zone,"color":color,"ok":ok,"status":status,"message":message,"verified":false,
                    "ledCount":count,"perLed":req["pixels"].get(zone).is_some(),"profileRepeated":output.repeated,
                    "boardMaintained":output.maintained,
                    "boardRefreshId":scene.refresh_epoch.filter(|_| output.maintained)}));
            }
        }
    }
    Ok(json!({"ok":success,"results":results}))
}

pub fn run(req: &Value) -> Result<Value> {
    guarded(req, OutputGuard::Normal)
}

pub(super) fn guarded(req: &Value, guard: OutputGuard<'_>) -> Result<Value> {
    match req["action"].as_str() {
        Some("rgb.check") => check(req),
        Some("rgb.apply" | "rgb.live") => {
            let mut scene = Scene::parse(req)?;
            if scene.board_gen1 && matches!(guard, OutputGuard::Normal) {
                scene.profile_epoch = req["boardProfileEpoch"].as_u64();
                if req["action"] == "rgb.live" {
                    scene.refresh_epoch = req["boardRefreshEpoch"].as_u64();
                }
            }
            apply(req, &scene, guard).inspect_err(|_| {
                if scene.board.is_some() {
                    reset_board_burst();
                }
            })
        }
        _ => bail!("Action d’éclairage inconnue."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn board_check_is_independent_of_kraken_and_display() {
        assert_eq!(check_targets(&json!({})).unwrap(), DEVICES);
        assert_eq!(
            check_targets(&json!({"target":"board"})).unwrap(),
            [Target::Board]
        );
        assert!(check_targets(&json!({"target":"unknown"})).is_err());
    }

    #[derive(Default)]
    struct Mock {
        sent: RefCell<Vec<Report>>,
        replies: RefCell<Vec<Option<Report>>>,
        waits: RefCell<Vec<(Duration, bool)>>,
        interrupt_at: Option<usize>,
    }
    impl Link for Mock {
        fn wait_for_board(&self, delay: Duration, check_access: bool) -> Result<()> {
            let mut waits = self.waits.borrow_mut();
            waits.push((delay, check_access));
            ensure!(Some(waits.len()) != self.interrupt_at, "Accès interrompu.");
            Ok(())
        }
        fn send(&self, p: &Report) -> Result<()> {
            self.sent.borrow_mut().push(*p);
            Ok(())
        }
        fn receive(&self, _: i32) -> Result<Option<Report>> {
            Ok(self.replies.borrow_mut().pop().flatten())
        }
    }
    impl Mock {
        fn new(replies: &[Report]) -> Self {
            Self {
                replies: RefCell::new(
                    replies
                        .iter()
                        .rev()
                        .flat_map(|p| [Some(*p), None])
                        .collect(),
                ),
                ..Default::default()
            }
        }
    }

    #[test]
    fn strict_presence() {
        assert!(Target::Monitor.accepts(0xb05, 0x1c9b, 1, 0xff72, 0xa1));
        assert!(!Target::Monitor.accepts(0xb05, 0x1b2b, 1, 0xff72, 0xa1));
        assert!(!Target::Board.accepts(0xb05, 0x1939, 1, 0xff72, 0xa1));
        assert!(!Target::Kraken.accepts(0x1e71, 0x1715, 0, 0xff00, 1));
        let names = ["lightingservice.exe".to_owned()].into_iter().collect();
        let blocked = Target::Board.conflicts(&names);
        assert_eq!(blocked, ["ASUS LightingService"]);
        assert!(Target::Board.needs_exclusive(&blocked));
        assert!(!Target::Monitor.needs_exclusive(&blocked));
        assert!(!Target::Board.needs_exclusive(&[]));
        let both = ["lightingservice.exe".to_owned(), "openrgb.exe".to_owned()]
            .into_iter()
            .collect();
        assert!(!Target::Board.needs_exclusive(&Target::Board.conflicts(&both)));
        assert_eq!(
            Target::Board.conflicts(&["auracreator.exe".to_owned()].into_iter().collect()),
            vec!["Aura"]
        );
        assert_eq!(
            Target::Monitor.conflicts(&names),
            vec!["ASUS LightingService"]
        );
        assert!(Target::Kraken.conflicts(&names).is_empty());
        for exe in crate::inventory::CAM_EXES {
            assert_eq!(
                Target::Kraken.conflicts(&[exe.to_owned()].into_iter().collect()),
                vec!["NZXT CAM"]
            );
        }
    }

    #[test]
    fn kraken_enumeration_waits_for_exclusive_read() {
        let (tx, rx) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            let _guard = kraken_lock().unwrap();
            tx.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(450));
        });
        rx.recv().unwrap();
        let _guard = kraken_lock().unwrap();
        reader.join().unwrap();
    }
    #[test]
    fn validate_before_opening_hid() {
        for req in [
            json!({"action":"rgb.apply","colors":{"logo":"#A900FF"}}),
            json!({"action":"rgb.apply","confirm":true,"colors":{"board":"#A900FF","fan":"#110000"}}),
            json!({"action":"rgb.apply","confirm":true,"colors":{"board":"#A900FF"},"boardLeds":121}),
            json!({"action":"rgb.apply","confirm":true,"colors":{"logo":"#ééé"}}),
        ] {
            assert!(run(&req).is_err());
        }
    }
    #[test]
    fn kraken_only_uses_lighting() {
        let logo = Some([0xa9, 0, 0xff]);
        let ring = Some([0, 5, 30]);
        let both = kraken_report(logo, ring, None).unwrap();
        assert_eq!(both[..8], [2, 0x4c, 0, 0, 2, 0, 0xa9, 0xff]);
        assert_eq!(both[8..32].as_chunks::<3>().0, [[0, 5, 30]; 8]);
        assert!(both[32..].iter().all(|v| *v == 0));
        assert_eq!(kraken_report(logo, None, None).unwrap()[..3], [2, 0x4c, 1]);
        assert_eq!(kraken_report(None, ring, None).unwrap()[..3], [2, 0x4c, 2]);
        let off = kraken_report(Some([0; 3]), Some([0; 3]), None).unwrap();
        assert_eq!(off[..2], [2, 0x4c]);
        assert!(off[5..].iter().all(|v| *v == 0));
    }
    #[test]
    fn pg32_uses_detected_count_or_aborts() {
        for count in [0, 1, 8, 20, 21, 255] {
            let mut r = packet([0xec, 0x30]);
            r[32] = count;
            let link = Mock::new(&[r]);
            let result = monitor(&link, [0xa9, 0, 0xff], None, &mut None);
            let sent = link.sent.borrow();
            if (1..=20).contains(&count) {
                result.unwrap();
                assert_eq!(sent.len(), 3);
                assert_eq!(sent[2][..8], [0xec, 0x40, 0x84, 0, count, 0xa9, 0, 0xff]);
            } else {
                assert!(result.is_err());
                assert_eq!(sent.len(), 1);
            }
        }
        let lost = Mock::default();
        assert!(monitor(&lost, [0; 3], None, &mut None).is_err());
        assert_eq!(lost.sent.borrow().len(), 1);
    }
    #[test]
    fn aura_no_flash_no_gen_switch() {
        let fw = packet([0xec, 2, b'A', b'U', b'L', b'A']);
        let mut r = packet([0xec, 0x30]);
        r[6] = 1;
        r[31] = 5;
        r[33] = 2;
        let link = Mock::new(&[fw, r]);
        board(&link, [1, 2, 3], Some(43), None, false, None).unwrap();
        let sent = link.sent.borrow();
        assert_eq!(sent[6][..5], [0xec, 0x40, 0x84, 0, 5]);
        assert_eq!(sent[7][..5], [0xec, 0x40, 0, 0, 20]);
        assert_eq!(sent[9][..5], [0xec, 0x40, 0x80, 40, 3]);
        assert!(sent.iter().all(|p| !matches!(p[1], 0x3f | 0x52)));
    }

    #[test]
    fn pixels_require_a_selected_zone_and_exact_count() {
        let mut req = json!({"colors":{"board":"#010203","monitor":"#030405","ring":"#060708","logo":"#A900FF"},
            "confirm":true,"boardLeds":2});
        for invalid in [
            json!({"ring":vec!["#000000";7]}),
            json!({"ring":vec!["#000000";9]}),
            json!({"monitor":[]}),
            json!({"monitor":vec!["#A900FF";21]}),
            json!({"board":["#FF00AA"]}),
            json!({"board":["#FFFFFF","bad"]}),
            json!({"unknown":["#000000"]}),
            json!({"logo":["#00FF00"]}),
            json!({"monitor":null}),
            json!(true),
        ] {
            req["pixels"] = invalid;
            assert!(validate_pixels(&req).is_err());
            assert!(Scene::parse(&req).is_err());
        }
        req["pixels"] =
            json!({"board":["#FFFFFF","#FF00AA"],"ring":vec!["#A900FF";8],"monitor":["#A900FF"]});
        assert!(validate_pixels(&req).is_ok());
        assert_eq!(
            Scene::parse(&req).unwrap().pixels.ring,
            Some([[169, 0, 255]; 8])
        );
        req["boardLeds"] = Value::Null;
        assert!(validate_pixels(&req).is_err());
        req["colors"] = json!({"logo":"#112233"});
        req["pixels"] = json!({"monitor":["#00FF00"]});
        assert!(validate_pixels(&req).is_err());
    }

    #[test]
    fn kraken_pixels_keep_distinct_order_and_logo() {
        let pixels = std::array::from_fn(|i| [i as u8, 255 - i as u8, 42]);
        let report = kraken_report(Some([1, 2, 3]), Some([4, 5, 6]), Some(&pixels)).unwrap();
        assert_eq!(report[..8], [2, 0x4c, 0, 0, 2, 2, 1, 3]);
        assert_eq!(report[8..32].as_chunks::<3>().0, pixels);
        assert_eq!(
            kraken_report(None, Some([0; 3]), Some(&pixels)).unwrap()[..3],
            [2, 0x4c, 2]
        );
        assert!(kraken_report(Some([0; 3]), None, Some(&pixels)).is_err());
    }

    #[test]
    fn pg32_pixels_match_the_actual_report_before_changing_mode() {
        let mut config = packet([0xec, 0x30]);
        config[32] = 2;
        let mut measured = None;
        let link = Mock::new(&[config]);
        assert!(monitor(&link, [1; 3], Some(&[[2; 3]]), &mut measured).is_err());
        assert_eq!(measured, Some(2));
        assert_eq!(&*link.sent.borrow(), &[packet([0xec, 0xb0])]);
        let link = Mock::new(&[config]);
        monitor(&link, [1; 3], Some(&[[8, 7, 6], [1, 2, 3]]), &mut measured).unwrap();
        assert_eq!(
            link.sent.borrow()[2][..11],
            [0xec, 0x40, 0x84, 0, 2, 8, 7, 6, 1, 2, 3]
        );
    }
    #[test]
    fn strip_pixels_cross_packet_boundaries_without_touching_fixed_colors() {
        let fw = packet([0xec, 2, b'A', b'U', b'L', b'A']);
        let mut config = packet([0xec, 0x30]);
        config[6] = 1;
        config[31] = 5;
        config[33] = 2;
        let pixels: Vec<_> = (0..120).map(|i| [i, 100, 255 - i]).collect();
        let link = Mock::new(&[fw, config]);
        assert!(board(&link, [7; 3], Some(119), Some(&pixels), false, None).is_err());
        assert!(link.sent.borrow().is_empty());
        board(&link, [7; 3], Some(120), Some(&pixels), false, None).unwrap();
        let sent = link.sent.borrow();
        assert_eq!(sent[6][5..20], [7; 15]);
        assert_eq!(sent.len(), 13);
        for (i, p) in sent[7..].iter().enumerate() {
            assert_eq!(
                p[..5],
                [0xec, 0x40, if i == 5 { 0x80 } else { 0 }, 20 * i as u8, 20]
            );
            assert_eq!(p[5..].as_chunks::<3>().0, &pixels[i * 20..(i + 1) * 20]);
        }
    }

    fn board_reports() -> Vec<Report> {
        let fw = packet([0xec, 2, b'A', b'U', b'L', b'A']);
        let mut table = packet([0xec, 0x30]);
        table[6] = 1;
        table[31] = 5;
        table[33] = 2;
        vec![
            fw,
            table,
            packet([0xec, 0x31, 0, 0x10, 0, 3]),
            packet([0xec, 0x31, 1, 0x11, 0, 1]),
            packet([0xec, 0x31, 2, 0x12, 0, 1]),
            packet([0xec, 0x31, 3, 0x20, 0, 80]),
            packet([0xec, 0x31, 4, 0]),
        ]
    }

    #[test]
    fn probe_requires_an_explicit_single_asus_target() {
        assert!(probe(&json!({"target":"board"})).is_err());
        assert!(probe(&json!({"confirm":true,"target":"kraken"})).is_err());
        assert!(probe(&json!({"confirm":true})).is_err());
        let link = Mock::new(&board_reports());
        let info = inspect_topology(Target::Board, &link).unwrap();
        assert_eq!(info["fixedModes"], json!([0, 1, 2]));
        assert_eq!(info["argbMode"], 3);
        assert_eq!(info["argbMaxLeds"], 80);
        assert!(info["actualStripLeds"].is_null());
        assert!(
            link.sent
                .borrow()
                .iter()
                .all(|p| matches!(p[1], 0x82 | 0xb0 | 0x31 | 0xb1))
        );
        let mut reply = packet([0xec, 0x30]);
        reply[32] = 8;
        let mon = Mock::new(&[reply]);
        assert_eq!(
            inspect_topology(Target::Monitor, &mon).unwrap()["ledCount"],
            8
        );
        assert_eq!(&*mon.sent.borrow(), &[packet([0xec, 0xb0])]);
    }

    #[test]
    fn board_enters_every_requested_mode_before_transmitting_colors() {
        let link = Mock::new(&board_reports());
        board(&link, [120, 18, 0], Some(24), None, true, None).unwrap();
        let sent = link.sent.borrow();
        assert_eq!(sent[12], packet([0xec, 0x52, 0x53, 0, 1]));
        for mode in 0..4 {
            assert_eq!(
                sent[13 + mode],
                packet([0xec, 0x35, mode as u8, 0, 0, 0xff])
            );
        }
        assert_eq!(sent[17], packet([0xec, 0x35, 0, 0, 0, 0xff]));
        assert_eq!(sent[18], packet([0xec, 0x35, 3, 0, 0, 0xff]));
        assert_eq!(sent[19][..5], [0xec, 0x40, 0x84, 0, 5]);
        assert_eq!(sent[20][..5], [0xec, 0x40, 0, 0, 20]);
        assert_eq!(sent[21][..5], [0xec, 0x40, 0x80, 20, 4]);
        assert!(sent.iter().all(|p| p[1] != 0x3f));
    }

    #[test]
    fn successive_colors_do_not_repeat_topology_or_gen1() {
        let link = Mock::new(&board_reports());
        let mut cache = None;
        let mut scene = Scene {
            board: Some([1, 2, 3]),
            board_leds: Some(60),
            board_gen1: true,
            ..Default::default()
        };
        board_frame(&mut cache, &link, c"board", &scene, true, false).unwrap();
        let n = link.sent.borrow().len();
        scene.board = Some([70, 32, 90]);
        board_frame(&mut cache, &link, c"board", &scene, true, false).unwrap();
        {
            let reports = link.sent.borrow();
            let frames = &reports[n..];
            assert_eq!(frames.len(), 4);
            assert!(
                frames
                    .iter()
                    .all(|p| p[1] == 0x40 && p[5..8] == [70, 32, 90])
            );
            assert_eq!(frames.last().unwrap()[2], 0x80);
        }
        let n = link.sent.borrow().len();
        board_frame(&mut cache, &link, c"board", &scene, true, true).unwrap();
        {
            let reports = link.sent.borrow();
            let frames = &reports[n..];
            assert_eq!(frames.len(), 4);
            assert_eq!(frames[0], packet([0xec, 0x35, 3, 0, 0, 0xff]));
            assert!(
                frames[1..]
                    .iter()
                    .all(|p| p[1] == 0x40 && p[5..8] == [70, 32, 90])
            );
            assert_eq!(frames[3][2], 0x80);
        }
        // Une reconnexion n'hérite jamais du mode de l'ancienne interface.
        let n = link.sent.borrow().len();
        assert!(board_frame(&mut cache, &link, c"other", &scene, true, true).is_err());
        assert_eq!(link.sent.borrow().len(), n);
        assert!(cache.is_none());
    }

    fn ar42_reports() -> Vec<Report> {
        let mut reports = board_reports();
        reports[0][2..17].copy_from_slice(b"AULA3-AR42-0222");
        reports.truncate(2);
        for i in 0..5 {
            reports.push(packet([0xec, 0x31, i, 0x10, 0, 1]));
        }
        reports.push(packet([0xec, 0x31, 5, 0x20, 0, 120]));
        reports.push(packet([0xec, 0x31, 6, 0]));
        reports
    }

    #[test]
    fn ar42_gen1_profile_sends_25_complete_frames_after_a_single_mode_switch() {
        let link = Mock::new(&ar42_reports());
        let mut cache = None;
        let mut scene = Scene {
            board: Some([10, 20, 220]),
            board_leds: Some(120),
            board_gen1: true,
            profile_epoch: Some(board_profile_epoch()),
            ..Default::default()
        };
        assert!(board_frame(&mut cache, &link, c"board", &scene, true, false).unwrap());
        let sent = link.sent.borrow();
        assert_eq!(sent.iter().filter(|r| r[1] == 0x52).count(), 1);
        assert!(!sent.iter().any(|r| r[1] == 0x3f));
        let frames = &sent[sent.iter().position(|r| r[1] == 0x40).unwrap()..];
        assert_eq!(frames.len(), 25 * 7);
        assert_eq!(link.waits.borrow().len(), 24);
        for (i, &wait) in link.waits.borrow().iter().enumerate() {
            assert_eq!(wait, (Duration::from_millis(65), i % 4 == 3));
        }
        for frame in frames.as_chunks::<7>().0 {
            assert_eq!(frame[0][..5], [0xec, 0x40, 0x84, 0, 5]);
            for (i, report) in frame[1..].iter().enumerate() {
                let channel = if i == 5 { 0x80 } else { 0 };
                assert_eq!(report[..5], [0xec, 0x40, channel, i as u8 * 20, 20]);
                assert!(
                    report[5..]
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .all(|c| *c == [10, 20, 220])
                );
            }
        }
        let n = sent.len();
        drop(sent);
        scene.profile_epoch = None;
        scene.board = Some([70, 32, 90]);
        assert!(!board_frame(&mut cache, &link, c"board", &scene, true, false).unwrap());
        assert_eq!(link.sent.borrow().len(), n + 7);
    }

    #[test]
    fn ar42_keeps_only_the_confirmed_strip_for_five_minutes_then_stops_on_conflict() {
        let epoch = board_profile_epoch();
        let scene = Scene {
            board: Some([6, 0, 255]),
            board_leds: Some(120),
            board_gen1: true,
            profile_epoch: Some(epoch),
            refresh_epoch: Some(epoch),
            ..Default::default()
        };
        let mut cache = None;
        let link = Mock::new(&ar42_reports());
        let repeated = board_frame(&mut cache, &link, c"board", &scene, true, false).unwrap();
        let frame = refresh::Frame::prepare(&scene, cache.as_ref(), repeated, false).unwrap();
        let link = Mock {
            interrupt_at: Some(301),
            ..Default::default()
        };
        assert!(frame.run(&link, || Ok(())).is_err());
        assert_eq!(
            *link.waits.borrow(),
            vec![(Duration::from_secs(1), true); 301]
        );
        let sent = link.sent.borrow();
        assert_eq!(sent.len(), 300 * 7);
        for frame in sent.as_chunks::<7>().0 {
            assert_eq!(frame[0], packet([0xec, 0x35, 5, 0, 0, 0xff]));
            for (i, report) in frame[1..].iter().enumerate() {
                let channel = if i == 5 { 0x80 } else { 0 };
                assert_eq!(report[..5], [0xec, 0x40, channel, i as u8 * 20, 20]);
                assert!(
                    report[5..]
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .all(|c| *c == [6, 0, 255])
                );
            }
        }
    }

    #[test]
    fn manual_refresh_preserves_pixels_and_requires_an_authorized_settled_ar42() {
        let mut scene = Scene {
            board: Some([1, 2, 3]),
            board_leds: Some(2),
            board_gen1: true,
            pixels: Pixels {
                strip: Some(vec![[3, 5, 7], [11, 13, 17]]),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut cache = None;
        let link = Mock::new(&ar42_reports());
        board_frame(&mut cache, &link, c"board", &scene, true, false).unwrap();
        assert!(refresh::Frame::prepare(&scene, cache.as_ref(), true, false).is_none());
        scene.refresh_epoch = Some(board_profile_epoch());
        assert!(refresh::Frame::prepare(&scene, cache.as_ref(), false, false).is_none());
        board_frame(&mut cache, &link, c"board", &scene, true, true).unwrap();
        let frame = refresh::Frame::prepare(&scene, cache.as_ref(), false, true).unwrap();
        let failed = Mock::new(&[]);
        assert!(
            frame
                .run(&failed, || -> Result<()> { bail!("Carte occupée") })
                .is_err()
        );
        assert!(failed.sent.borrow().is_empty());
        let link = Mock {
            interrupt_at: Some(2),
            ..Default::default()
        };
        assert!(frame.run(&link, || Ok(())).is_err());
        assert_eq!(link.sent.borrow().len(), 2);
        assert_eq!(
            link.sent.borrow()[1][..11],
            [0xec, 0x40, 0x80, 0, 2, 3, 5, 7, 11, 13, 17]
        );
        assert!(refresh::Frame::prepare(&scene, None, false, true).is_none());
        let burst = cache.as_mut().unwrap();
        burst.ar42 = false;
        assert!(refresh::Frame::prepare(&scene, Some(burst), false, true).is_none());
        burst.ar42 = true;
        burst.lit = false;
        assert!(refresh::Frame::prepare(&scene, Some(burst), false, true).is_none());
        burst.lit = true;
        burst.gen1 = false;
        assert!(refresh::Frame::prepare(&scene, Some(burst), false, true).is_none());
        burst.gen1 = true;
        scene.refresh_epoch = Some(board_profile_epoch().wrapping_add(1));
        assert!(refresh::Frame::prepare(&scene, Some(burst), false, true).is_none());
        let cancelled = Mock::new(&[]);
        assert!(board_frame(&mut cache, &cancelled, c"board", &scene, true, true).is_err());
        assert!(cancelled.sent.borrow().is_empty());
    }

    #[test]
    fn interrupted_profile_stops_before_the_next_frame() {
        let link = Mock::new(&[]);
        let scene = Scene {
            board: Some([12, 34, 56]),
            board_leds: Some(120),
            board_gen1: true,
            profile_epoch: Some(board_profile_epoch().wrapping_add(1)),
            ..Default::default()
        };
        assert!(board_frame(&mut None, &link, c"board", &scene, true, false).is_err());
        assert!(link.sent.borrow().is_empty());
        let link = Mock {
            interrupt_at: Some(3),
            ..Default::default()
        };
        let scene = Scene {
            profile_epoch: Some(board_profile_epoch()),
            ..scene
        };
        assert!(finish_profile(&link, &scene, 5).is_err());
        assert_eq!(link.sent.borrow().len(), 2 * 7);
    }

    #[test]
    fn other_gen1_boards_keep_the_normal_settle_step() {
        let link = Mock::new(&board_reports());
        let scene = Scene {
            board: Some([20, 60, 120]),
            board_leds: Some(60),
            board_gen1: true,
            profile_epoch: Some(board_profile_epoch()),
            ..Default::default()
        };
        assert!(!board_frame(&mut None, &link, c"board", &scene, true, false).unwrap());
        assert_eq!(
            link.sent.borrow().iter().filter(|p| p[1] == 0x40).count(),
            4
        );
    }

    #[test]
    fn restored_board_restarts_gen1_even_on_the_same_hid_path() {
        let mut scene = Scene {
            board: Some([1, 2, 3]),
            board_leds: Some(120),
            board_gen1: true,
            ..Default::default()
        };
        let send = |link: &Mock, scene: &Scene| {
            board_frame(&mut board_burst(), link, c"board", scene, true, false).unwrap();
        };
        let first = Mock::new(&ar42_reports());
        send(&first, &scene);
        assert!(board_burst().is_some());
        reset_board_burst();
        let restored = Mock::new(&ar42_reports());
        scene.board = Some([0, 255, 13]);
        send(&restored, &scene);
        reset_board_burst();
        let sent = restored.sent.borrow();
        assert_eq!(sent[..19], first.sent.borrow()[..19]);
        assert_eq!(sent[18][1], 0x52);
        assert_eq!(sent.last().unwrap()[5..8], [0, 255, 13]);
    }

    #[test]
    fn ar42_enables_only_requested_nonblack_lighting_before_gen1() {
        for (color, count, enabled) in [
            ([0; 3], Some(120), false),
            ([1; 3], None, false),
            ([8, 40, 255], Some(120), true),
        ] {
            let link = Mock::new(&ar42_reports());
            board(&link, color, count, None, count.is_some(), None).unwrap();
            let sent = link.sent.borrow();
            assert_eq!(
                sent.iter().filter(|r| r[1] == 0x38).count(),
                if enabled { 2 } else { 0 }
            );
            if enabled {
                assert_eq!(sent[16], packet([0xec, 0x38, 1, 1]));
                assert_eq!(sent[17], packet([0xec, 0x38, 0, 1]));
                assert_eq!(sent[18][1], 0x52);
                assert_eq!(
                    &sent.last().unwrap()[..8],
                    &[0xec, 0x40, 0x80, 100, 20, 8, 40, 255]
                );
            }
            assert!(!sent.iter().any(|r| r[1] == 0x3f));
        }
        assert!(wants_light([0; 3], Some(&[[0; 3], [0, 1, 0]])));
    }

    #[test]
    fn ar42_static_is_volatile_and_requires_exact_mapping() {
        let mut req =
            json!({"colors":{"board":"#7700BC"},"boardLeds":120,"boardStatic":true,"confirm":true});
        assert!(Scene::parse(&req).unwrap().board_static);
        req["boardGen1"] = json!(true);
        assert!(Scene::parse(&req).is_err());
        let mismatch = Mock::new(&board_reports());
        assert!(board_static(&mismatch, [1, 2, 3], 120).is_err());
        assert!(
            mismatch
                .sent
                .borrow()
                .iter()
                .all(|p| matches!(p[1], 0x82 | 0xb0 | 0x31 | 0xb1))
        );
        let link = Mock::new(&ar42_reports());
        board_static(&link, [0x77, 0, 0xbc], 120).unwrap();
        let sent = link.sent.borrow();
        assert_eq!(sent[16], packet([0xec, 0x38, 1, 1]));
        assert_eq!(sent[17], packet([0xec, 0x38, 0, 1]));
        let sent = &sent[2..];
        assert_eq!(sent.len(), 20);
        assert_eq!(sent[16], packet([0xec, 0x35, 0, 0, 0, 1]));
        assert_eq!(sent[17][..5], [0xec, 0x36, 0, 0x1f, 0]);
        assert_eq!(sent[17][5..20].as_chunks::<3>().0, [[0x77, 0, 0xbc]; 5]);
        assert_eq!(sent[18], packet([0xec, 0x35, 5, 0, 0, 1]));
        assert_eq!(sent[19][..5], [0xec, 0x36, 0, 0x20, 0]);
        assert_eq!(sent[19][20..23], [0x77, 0, 0xbc]);
        assert!(sent.iter().all(|p| !matches!(p[1], 0x3f | 0x52 | 0x40)));
    }

    #[test]
    fn board_blocks_unrequested_mode_and_invalid_layout() {
        let invalid = json!({"colors":{"board":"#010203"},"boardGen1":true,"confirm":true});
        assert!(Scene::parse(&invalid).is_err());
        let link = Mock::new(&board_reports());
        assert!(board(&link, [1; 3], Some(81), None, true, None).is_err());
        assert!(
            link.sent
                .borrow()
                .iter()
                .all(|p| matches!(p[1], 0x82 | 0xb0 | 0x31 | 0xb1))
        );
        let mut invalid_reports = board_reports();
        invalid_reports[5][3] = 0x21;
        let link = Mock::new(&invalid_reports);
        assert!(board(&link, [1; 3], Some(8), None, true, None).is_err());
        assert!(
            link.sent
                .borrow()
                .iter()
                .all(|p| matches!(p[1], 0x82 | 0xb0 | 0x31 | 0xb1))
        );
        let link = Mock::new(&board_reports());
        board(&link, [1; 3], None, None, false, None).unwrap();
        let sent = link.sent.borrow();
        assert!(
            sent.iter()
                .all(|p| p[1] != 0x52 && !(p[1] == 0x35 && p[2] == 3))
        );
        assert_eq!(sent.last().unwrap()[..5], [0xec, 0x40, 0x84, 0, 5]);
    }
}
