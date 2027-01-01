pub mod ambient;
pub mod aura;
pub mod cooling;
pub mod display;
pub mod inventory;
pub mod lease;
pub mod lighting;
mod razer;
pub mod telemetry;
mod update;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
pub use update::check_at_startup;

pub const PRODUCT: &str = "RustCore Chroma";
const ZONES: [&str; 7] = [
    "monitor", "board", "logo", "ring", "keyboard", "mouse", "dock",
];
pub static WRITES: AtomicUsize = AtomicUsize::new(0);
struct Active;
impl Active {
    fn new() -> Self {
        WRITES.fetch_add(1, Ordering::SeqCst);
        Self
    }
}
impl Drop for Active {
    fn drop(&mut self) {
        WRITES.fetch_sub(1, Ordering::SeqCst);
    }
}
static RGB: Mutex<()> = Mutex::new(());
static FILES: Mutex<()> = Mutex::new(());
pub fn root() -> Result<PathBuf> {
    let p = PathBuf::from(std::env::var_os("LOCALAPPDATA").context("LocalAppData indisponible")?)
        .join("RustCore Chroma");
    fs::create_dir_all(&p)?;
    Ok(p)
}
fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().context("Dossier invalide")?)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
fn color(s: &Value) -> bool {
    s.as_str().is_some_and(|s| {
        s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
    })
}
fn validate_scene(v: &Value) -> Result<()> {
    let colors = v["colors"].as_object().context("Scène sans couleurs")?;
    ensure!(
        !colors.is_empty()
            && colors
                .iter()
                .all(|(k, c)| ZONES.contains(&k.as_str()) && color(c)),
        "Couleurs ou zones invalides"
    );
    Ok(())
}
fn validate_settings(v: &Value) -> Result<()> {
    ensure!(v["version"] == 1, "Format de sauvegarde non reconnu");
    ensure!(
        ["closeToTray", "autoTower"]
            .iter()
            .all(|k| v.get(*k).is_none_or(Value::is_boolean)),
        "Préférence de lancement ou de fermeture invalide"
    );
    cooling::validate_settings(&v["cooling"])?;
    if !v["scene"].is_null() {
        validate_scene(&v["scene"])?;
    }
    if !v["profiles"].is_null() {
        let profiles = v["profiles"]
            .as_array()
            .context("Liste de profils invalide")?;
        ensure!(profiles.len() <= 128, "Maximum 128 profils");
        for p in profiles {
            ensure!(
                p["name"]
                    .as_str()
                    .is_some_and(|s| !s.trim().is_empty() && s.len() <= 150),
                "Nom invalide"
            );
            validate_scene(&p["scene"])?;
            cooling::validate_settings(&p["cooling"])?;
        }
    }
    Ok(())
}
const SETTINGS_LIMIT: usize = 2_000_000;

fn read_settings(path: &Path) -> Result<(Value, Vec<u8>)> {
    let file = fs::File::open(path)?;
    let size = file.metadata()?.len();
    ensure!(size < SETTINGS_LIMIT as u64, "Fichier trop volumineux");
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(SETTINGS_LIMIT as u64).read_to_end(&mut bytes)?;
    ensure!(bytes.len() < SETTINGS_LIMIT, "Fichier trop volumineux");
    let v: Value = serde_json::from_slice(&bytes)?;
    validate_settings(&v)?;
    Ok((v, bytes))
}
fn load(path: &Path) -> Result<Value> {
    read_settings(path).map(|(value, _)| value)
}
fn settings(root: &Path, action: &str, req: &Value) -> Result<Value> {
    let _guard = FILES.lock().unwrap_or_else(|e| e.into_inner());
    let path = root.join("settings.json");
    let backup = root.join("settings.previous.json");
    if action == "settings.save" {
        let v = &req["value"];
        validate_settings(v)?;
        let bytes = serde_json::to_vec_pretty(v)?;
        ensure!(bytes.len() < SETTINGS_LIMIT, "Paramètres trop volumineux");
        // Back up exactly the bytes validated, even if another writer replaces the file.
        if let Ok((_, previous)) = read_settings(&path) {
            atomic(&backup, &previous)?;
        }
        atomic(&path, &bytes)?;
        return Ok(json!({"ok":true}));
    }
    if action == "settings.previous" {
        return load(&backup);
    }
    if !path.exists() {
        return Ok(json!({"version":1}));
    }
    load(&path).or_else(|_| load(&backup).context("Fichier illisible, sauvegarde indisponible"))
}
// A test can span a USB disconnection. Keep the identities in this transaction
// only, never in the JSON reply, settings, or logs. A missing pin cannot restore.
#[derive(PartialEq, Eq)]
enum UsbIdentity {
    Hid(std::ffi::CString, Option<String>),
    Razer(Vec<u16>),
}

type TestDevices = Mutex<std::collections::BTreeMap<&'static str, UsbIdentity>>;

#[derive(Clone, Copy)]
enum OutputGuard<'a> {
    Normal,
    Remember(&'a TestDevices),
    Require(&'a TestDevices),
}

impl OutputGuard<'_> {
    fn check(self, key: &'static str, identify: impl FnOnce() -> UsbIdentity) -> Result<()> {
        let devices = match self {
            Self::Normal => return Ok(()),
            Self::Remember(devices) | Self::Require(devices) => devices,
        };
        let id = identify();
        let mut devices = devices
            .lock()
            .map_err(|_| anyhow::anyhow!("Test d’éclairage interrompu."))?;
        use std::collections::btree_map::Entry;
        match devices.entry(key) {
            Entry::Vacant(slot) if matches!(self, Self::Remember(_)) => {
                slot.insert(id);
                Ok(())
            }
            Entry::Occupied(slot) if slot.get() == &id => Ok(()),
            _ => bail!("Le périphérique a changé pendant le test. Envoi annulé pour cette zone."),
        }
    }
}

fn send(req: &Value, guard: OutputGuard<'_>) -> Result<Value> {
    let mut native = req.clone();
    let map = native["colors"]
        .as_object_mut()
        .context("Zones invalides")?;
    map.retain(|k, _| ZONES[..4].contains(&k.as_str()));
    let mut results = if !map.is_empty() {
        lighting::guarded(&native, guard)?["results"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    } else {
        vec![]
    };
    if req["action"] == "rgb.live" && req["settled"] != true {
        results.extend(razer::apply_live(&req["colors"]));
    } else {
        results.extend(razer::apply(&req["colors"], guard));
    }
    Ok(json!({"ok":!results.is_empty()&&results.iter().all(|r|r["ok"]==true),"results":results}))
}

// Les contrôleurs indépendants peuvent avancer en parallèle pendant un geste.
// Les tests gardent les mêmes verrous jusqu'à la restauration, y compris en CLI.
fn output_locks(req: &Value) -> Result<Vec<impl Drop>> {
    [
        ("RGB.Board", &["board"][..]),
        ("RGB.Monitor", &["monitor"][..]),
        ("RGB.Kraken", &["ring", "logo"][..]),
        ("RGB.Razer", &["mouse", "keyboard", "dock"][..]),
    ]
    .into_iter()
    .filter(|(_, keys)| keys.iter().any(|k| req["colors"].get(*k).is_some()))
    .map(|(id, _)| lighting::device_lock(id))
    .collect()
}

fn rgb(req: &Value) -> Result<Value> {
    validate_scene(req)?;
    lighting::validate_pixels(req)?;
    if req["action"] == "rgb.plan" {
        return Ok(
            json!({"colors":req["colors"],"hardware":false,"check":lighting::run(&json!({"action":"rgb.check"}))?}),
        );
    }
    ensure!(req["confirm"] == true, "Confirmation matérielle requise");
    if req["action"] == "rgb.live" {
        let _active = Active::new();
        let _locks = output_locks(req)?;
        return send(req, OutputGuard::Normal);
    }
    let _guard = RGB
        .try_lock()
        .map_err(|_| anyhow::anyhow!("Un envoi est déjà en cours"))?;
    let _active = Active::new();
    let _transaction = lighting::device_lock("RGBTransaction")?;
    let _locks = output_locks(req)?;
    if req["action"] == "rgb.test" {
        let mut start = req.clone();
        start["action"] = json!("rgb.apply");
        let mut back = start.clone();
        back["colors"] = req["restore"].clone();
        back["pixels"] = req["restorePixels"].clone();
        validate_scene(&back)?;
        lighting::validate_pixels(&back)?;
        ensure!(
            req["known"] == true
                && req["colors"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .eq(back["colors"].as_object().unwrap().keys()),
            "Couleurs de retour à confirmer pour chaque zone"
        );
        let devices = TestDevices::default();
        razer::require_known(&back["colors"], &devices)?;
        let change = send(&start, OutputGuard::Remember(&devices))?;
        if change["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["ok"] == true)
        {
            std::thread::sleep(Duration::from_secs(10));
            back["colors"].as_object_mut().unwrap().retain(|k, _| {
                change["results"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["ok"] == true && r["zone"] == k.as_str())
            });
            let selected = back["colors"].clone();
            if let Some(pixels) = back["pixels"].as_object_mut() {
                pixels.retain(|k, _| selected.get(k).is_some());
            }
            let restore = send(&back, OutputGuard::Require(&devices))?;
            return Ok(
                json!({"ok":restore["ok"]==true&&change["ok"]==true,"results":change["results"],"restore":restore}),
            );
        }
        return Ok(change);
    }
    send(req, OutputGuard::Normal)
}
fn startup_command(path: &Path) -> Result<String> {
    let exe = path.to_str().context("Chemin de Chroma illisible")?;
    let command = format!("\"{exe}\" --tray");
    ensure!(
        path.is_absolute()
            && !exe.starts_with(r"\\")
            && !exe.contains(['"', '\0'])
            && exe.to_ascii_lowercase().ends_with(".exe")
            && command.encode_utf16().count() <= 260,
        "Chemin incompatible avec le démarrage Windows."
    );
    Ok(command)
}

fn startup_owned(value: Option<&str>, expected: &str) -> Result<bool> {
    let Some(value) = value else { return Ok(false) };
    ensure!(
        value.eq_ignore_ascii_case(expected),
        "Une autre installation de Chroma utilise cette entrée de démarrage."
    );
    Ok(true)
}

fn startup(enable: Option<bool>) -> Result<Value> {
    use std::io::ErrorKind;
    use winreg::{RegKey, enums::*};
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "RustCoreChroma";
    let mut exe = std::env::current_exe()?;
    if exe
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case(std::ffi::OsStr::new("chroma-cli.exe")))
    {
        exe.set_file_name("RustCoreChroma.exe");
    }
    let expected = startup_command(&exe)?;
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let key = if enable == Some(true) {
        user.create_subkey_with_flags(KEY, KEY_READ | KEY_SET_VALUE)?
            .0
    } else {
        let flags = if enable.is_some() {
            KEY_READ | KEY_SET_VALUE
        } else {
            KEY_READ
        };
        match user.open_subkey_with_flags(KEY, flags) {
            Ok(key) => key,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(json!({"enabled":false}));
            }
            Err(error) => return Err(error.into()),
        }
    };
    let status = || match key.get_value::<String, _>(NAME) {
        Ok(value) => startup_owned(Some(&value), &expected),
        Err(error) if error.kind() == ErrorKind::NotFound => startup_owned(None, &expected),
        Err(error) => Err(error.into()),
    };
    let mut enabled = status()?;
    if let Some(wanted) = enable
        && wanted != enabled
    {
        if wanted {
            key.set_value(NAME, &expected)?;
        } else {
            key.delete_value(NAME)?;
        }
        enabled = status()?;
        ensure!(
            enabled == wanted,
            "Échec de la vérification du démarrage Windows."
        );
    }
    Ok(json!({"enabled":enabled}))
}
fn running(req: &Value) -> Result<Value> {
    let names = req["names"].as_array().context("Règles invalides")?;
    ensure!(names.len() <= 128, "Trop de règles");
    if names.is_empty() {
        return Ok(json!([]));
    }
    let mut s = sysinfo::System::new();
    s.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::nothing(),
    );
    Ok(Value::Array(
        names
            .iter()
            .filter(|n| {
                n.as_str().is_some_and(|n| {
                    n.to_lowercase().ends_with(".exe")
                        && s.processes()
                            .values()
                            .any(|p| p.name().to_string_lossy().eq_ignore_ascii_case(n))
                })
            })
            .cloned()
            .collect(),
    ))
}
/// Requested separately, never executed by the background sensor loop.
fn usage() -> Value {
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let drives=disks.list().iter().filter(|d| d.total_space()>0 && !d.is_removable()).map(|d|
        json!({"drive":d.mount_point().display().to_string(),"total":d.total_space(),"free":d.available_space()})
    ).collect::<Vec<_>>();
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::nothing().with_memory(),
    );
    let mut processes = system
        .processes()
        .values()
        .filter(|p| p.memory() > 0)
        .collect::<Vec<_>>();
    processes.sort_by_key(|p| std::cmp::Reverse(p.memory()));
    let biggest = processes
        .iter()
        .take(6)
        .map(|p| json!({"name":p.name().to_string_lossy(),"bytes":p.memory()}))
        .collect::<Vec<_>>();
    json!({"drives":drives,"processes":biggest})
}
// Limites prudentes pour le Kraken 6.2 testé avec le profil Performance.
// Elles conditionnent uniquement le prêt de CAMService, jamais les moteurs.
fn kraken_ready(sample: &Value) -> bool {
    sample["firmware"] == "6.2"
        && sample["liquid_temp"]
            .as_f64()
            .is_some_and(|t| (15.0..40.0).contains(&t))
        && sample["pump_rpm"]
            .as_u64()
            .is_some_and(|v| (1600..=3500).contains(&v))
        && sample["fan_rpm"]
            .as_u64()
            .is_some_and(|v| (750..=3500).contains(&v))
}

static CAM_TRANSITION: Mutex<()> = Mutex::new(());

fn cam_control(action: &str, req: &Value) -> Result<Value> {
    let _active = Active::new();
    let _change = CAM_TRANSITION
        .try_lock()
        .map_err(|_| anyhow::anyhow!("Changement de session Kraken en cours."))?;
    let current = lease::run(&json!({"action":"cam_direct.status"}))?;
    let active = current["active"] == true;
    match action {
        "kraken.watch" => telemetry::kraken_watch(req),
        "kraken.unwatch" => {
            ensure!(
                !active,
                "Rends d’abord le contrôle à CAMService pour arrêter le suivi."
            );
            Ok(telemetry::kraken_unwatch())
        }
        "cam_direct.stop" => {
            let r = lease::run(req)?;
            if active && r["active"] != true {
                telemetry::kraken_unwatch();
            }
            Ok(r)
        }
        "cam_direct.start" => {
            ensure!(
                req["confirm"] == true && req.get("path").is_none() && req.get("service").is_none(),
                "Confirme la suspension de CAMService et le suivi du Kraken."
            );
            if active {
                return Ok(current);
            }
            let before = telemetry::kraken_probe(req)?;
            ensure!(
                before["cam_service_active"] == true && kraken_ready(&before),
                "Prêt refusé. Vérifie CAMService, le Kraken 6.2, le liquide (15 à moins de 40 °C), la pompe (1 600 à 3 500 tr/min) et la ventilation (750 à 3 500 tr/min)."
            );
            let r = lease::run(req)?;
            if r["active"] != true {
                return Ok(r);
            }
            telemetry::kraken_unwatch();
            let after = telemetry::kraken_watch(req);
            if !after
                .as_ref()
                .is_ok_and(|s| s["cam_service_active"] == false && kraken_ready(s))
            {
                let detail = after
                    .err()
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "Mesures hors limites.".to_string());
                telemetry::kraken_unwatch();
                let restored = lease::run(&json!({"action":"cam_direct.stop"}))?;
                bail!(
                    "Contrôle du Kraken interrompu. {detail} {}",
                    restored["message"].as_str().unwrap_or_default()
                );
            }
            lease::cam_heartbeat();
            Ok(r)
        }
        _ => bail!("Action Kraken non autorisée."),
    }
}

/// Seul le thread natif de l'application entretient le prêt, même en mode réduit.
pub fn monitored_sample() -> Value {
    let mut sample = telemetry::sample();
    cooling::monitor(&mut sample);
    // Enumerate only. Failure is distinct from an unplugged device.
    if let Ok(products) = razer::products() {
        sample["razer_hid"] = json!(products);
    }
    if let Ok(status) = lease::run(&json!({"action":"direct.status"})) {
        sample["asus_session"] = status;
    }
    if let Some((id, error)) = lighting::take_board_refresh_error() {
        sample["boardRefreshError"] = json!(error);
        sample["boardRefreshId"] = json!(id);
    }
    if let Ok(_change) = CAM_TRANSITION.try_lock()
        && let Ok(status) = lease::run(&json!({"action":"cam_direct.status"}))
    {
        if status["active"] == true
            && sample["kraken_watching"] == true
            && sample["cam_service_active"] == false
            && kraken_ready(&sample)
        {
            lease::cam_heartbeat();
        }
        sample["cam_session"] = status;
    }
    sample
}

pub fn dispatch(root: &Path, req: &Value, gui: bool) -> Result<Value> {
    let action = req["action"].as_str().context("Action absente")?;
    match action {
        "inventory" | "devices.list" => Ok(inventory::scan()),
        "sensors" | "telemetry" => Ok(telemetry::sample()),
        "status" => {
            let mut status = json!({
                "app":"chroma","version":env!("CARGO_PKG_VERSION"),
                "writes":WRITES.load(Ordering::SeqCst),"startup":startup(None).ok()
            });
            // The desktop requests settings.get separately during initialization.
            if !gui || req["skipProfile"] != true {
                status["profile"] = settings(root, "settings.get", req)?["active"].clone();
            }
            Ok(status)
        }
        "settings.get" | "settings.previous" => settings(root, action, req),
        "settings.save" if gui => settings(root, action, req),
        "profiles.list" => Ok(settings(root, "settings.get", req)?
            .get("profiles")
            .cloned()
            .unwrap_or_else(|| json!([]))),
        "update.open" if gui => update::open(),
        "update.github" if gui => update::github(),
        "startup" if gui => startup(req["enabled"].as_bool()),
        "rules.active" if gui => running(req),
        "usage" if gui => Ok(usage()),
        "ambient.audio" | "ambient.screen" if gui => ambient::run(req),
        "rgb.check" if !gui => {
            let mut check = lighting::run(req)?;
            check["boardAccess"] = lease::board_access();
            Ok(check)
        }
        "rgb.check" => lighting::run(req),
        "rgb.probe" => {
            let _guard = lighting::device_lock("RGBTransaction")?;
            if let Some(exclusive) = req.get("exclusive") {
                ensure!(exclusive.is_boolean(), "Option exclusive invalide.");
                if exclusive == true {
                    ensure!(!gui, "Diagnostic réservé à la CLI.");
                    return lease::probe_board(req);
                }
            }
            lighting::probe(req).map_err(anyhow::Error::msg)
        }
        "kraken.probe" => telemetry::kraken_probe(req),
        "cam_direct.status" if gui => lease::run(req),
        "cam_direct.start" | "cam_direct.stop" | "kraken.watch" | "kraken.unwatch" if gui => {
            cam_control(action, req)
        }
        "razer.check" => razer::check(),
        "direct.start" | "direct.status" | "direct.stop" | "direct.keep" | "direct.resume"
            if gui =>
        {
            let _active = Active::new();
            if matches!(action, "direct.start" | "direct.resume") {
                ensure!(
                    aura::run(&json!({"action":"aura.status"}))?["active"] != true,
                    "Libérer la session Aura avant l’accès USB direct."
                );
            }
            lease::run(req)
        }
        a if a.starts_with("aura.") && gui => {
            if a == "aura.start" {
                ensure!(
                    lease::run(&json!({"action":"direct.status"}))?["active"] != true,
                    "Arrêter d’abord la session USB directe."
                );
            }
            let _active = Active::new();
            let _guard = if a != "aura.status" {
                Some(lighting::device_lock("RGBTransaction")?)
            } else {
                None
            };
            aura::run(req)
        }
        "rgb.apply" | "rgb.test" | "rgb.plan" => rgb(req),
        "rgb.live" if gui => rgb(req),
        "front.read" | "front.set" | "front.menu" | "front.osd" if gui || action != "front.osd" => {
            let _active = Active::new();
            display::front::run(req)
        }
        "display.read" | "display.set" => {
            let _active = Active::new();
            display::run(req)
        }
        a if cooling::is_command(a) => {
            let _active = Active::new();
            cooling::command(req, gui)
        }
        a if a.starts_with("cooling.") => cooling::run(req),
        "profile.import" if gui => {
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("Profil Chroma", &["json"])
                .pick_file()
            {
                let v = load(&p)?;
                ensure!(v["profiles"].is_array(), "Aucun profil");
                Ok(json!({"profiles":v["profiles"]}))
            } else {
                Ok(Value::Null)
            }
        }
        "export" if gui => {
            let csv = req["csv"].as_str();
            let bytes = match csv {
                Some(s) => format!("\u{feff}{s}").into_bytes(),
                None => {
                    validate_settings(&req["value"])?;
                    let json = serde_json::to_vec_pretty(&req["value"])?;
                    ensure!(
                        json.len() < SETTINGS_LIMIT,
                        "Export trop volumineux pour être réimporté."
                    );
                    json
                }
            };
            let ext = if csv.is_some() { "csv" } else { "json" };
            if let Some(p) = rfd::FileDialog::new()
                .set_file_name(format!("Chroma.{ext}"))
                .add_filter("Export", &[ext])
                .save_file()
            {
                ensure!(
                    p.extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|s| s.eq_ignore_ascii_case(ext)),
                    "Extension incorrecte"
                );
                atomic(&p, &bytes)?;
                Ok(json!(true))
            } else {
                Ok(json!(false))
            }
        }
        _ => bail!("Action non disponible"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_test_guards_each_endpoint_across_disconnects() {
        let devices = TestDevices::default();
        let start = OutputGuard::Remember(&devices);
        let restore = OutputGuard::Require(&devices);
        let screen = || UsbIdentity::Hid(c"screen".to_owned(), Some("first".into()));
        assert!(restore.check("monitor", screen).is_err());
        start.check("monitor", screen).unwrap();
        for id in [
            UsbIdentity::Hid(c"other".to_owned(), Some("first".into())),
            UsbIdentity::Hid(c"screen".to_owned(), Some("second".into())),
            UsbIdentity::Hid(c"screen".to_owned(), None),
        ] {
            assert!(restore.check("monitor", || id).is_err());
        }
        restore.check("monitor", screen).unwrap();

        // The Razer readback precedes the first write. Neither write may
        // adopt a newly detected cable in place of the receiver.
        let mouse = || UsbIdentity::Razer(vec![1, 2, 0]);
        let cable = || UsbIdentity::Razer(vec![2, 3, 0]);
        start.check("mouse", mouse).unwrap();
        assert!(start.check("mouse", cable).is_err());
        assert!(restore.check("mouse", cable).is_err());
        restore.check("mouse", mouse).unwrap();
        assert!(restore.check("dock", mouse).is_err());
        OutputGuard::Normal
            .check("mouse", || unreachable!())
            .unwrap();
    }

    #[test]
    fn startup_is_quoted_and_rejects_another_installation() {
        let cmd = startup_command(Path::new(r"C:\Mes applis\RustCoreChroma.exe")).unwrap();
        assert_eq!(cmd, r#""C:\Mes applis\RustCoreChroma.exe" --tray"#);
        assert!(!startup_owned(None, &cmd).unwrap());
        assert!(startup_owned(Some(&cmd), &cmd).unwrap());
        assert!(startup_owned(Some("Other.exe"), &cmd).is_err());
        assert!(startup_command(Path::new("relative.exe")).is_err());
        assert!(startup_command(Path::new(r"\\server\app.exe")).is_err());
        let t = tempfile::tempdir().unwrap();
        assert!(dispatch(t.path(), &json!({"action":"startup","enabled":true}), false).is_err());
    }

    #[test]
    fn close_to_tray_round_trips_alongside_existing_settings() {
        let t = tempfile::tempdir().unwrap();
        let read = || dispatch(t.path(), &json!({"action":"settings.get"}), false).unwrap();
        let save = |value| {
            dispatch(
                t.path(),
                &json!({"action":"settings.save","value":value}),
                true,
            )
        };
        assert!(read().get("closeToTray").is_none());
        for enabled in [false, true] {
            let settings = json!({"version":1,"active":"Violet","closeToTray":enabled});
            save(settings.clone()).unwrap();
            assert_eq!(read(), settings);
        }
        assert!(save(json!({"version":1,"closeToTray":"false"})).is_err());
        assert_eq!(read()["closeToTray"], true);
    }

    #[test]
    fn cam_session_is_interactive_and_requires_valid_readings() {
        let t = tempfile::tempdir().unwrap();
        for action in [
            "cam_direct.start",
            "cam_direct.stop",
            "cam_direct.status",
            "kraken.watch",
            "kraken.unwatch",
        ] {
            assert!(dispatch(t.path(), &json!({"action":action,"confirm":true}), false).is_err());
        }
        for action in ["cam_direct.start", "kraken.watch"] {
            assert!(dispatch(t.path(), &json!({"action":action}), true).is_err());
        }
        let s = json!({"firmware":"6.2","liquid_temp":30.6,"pump_rpm":2155,"fan_rpm":1008});
        assert!(kraken_ready(&s));
        for (k, v) in [
            ("firmware", json!("6.1")),
            ("liquid_temp", json!(40.0)),
            ("pump_rpm", json!(1599)),
            ("fan_rpm", json!(0)),
            ("fan_rpm", Value::Null),
        ] {
            let mut bad = s.clone();
            bad[k] = v;
            assert!(!kraken_ready(&bad));
        }
    }
    #[test]
    fn safe_writes() {
        let t = tempfile::tempdir().unwrap();
        for r in [
            json!({"action":"rgb.apply","colors":{"logo":"#112233"}}),
            json!({"action":"rgb.apply","colors":{"pump":"#FFFF00"},"confirm":true}),
            json!({"action":"rgb.test","colors":{"logo":"#112233"},"confirm":true}),
            json!({"action":"rgb.apply","colors":{"logo":"#élève"},"confirm":true}),
        ] {
            assert!(dispatch(t.path(), &r, false).is_err());
        }
        assert!(!t.path().join("settings.json").exists());
    }
    #[test]
    fn status_skips_the_profile_only_for_explicit_desktop_requests() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("settings.json");
        let request = json!({"action":"status","skipProfile":true});
        fs::write(&path, br#"{"version":1,"active":"Nuit"}"#).unwrap();
        assert_eq!(
            dispatch(t.path(), &request, false).unwrap()["profile"],
            "Nuit"
        );
        let normal = dispatch(t.path(), &json!({"action":"status"}), true).unwrap();
        assert_eq!(normal["profile"], "Nuit");
        fs::write(&path, b"{").unwrap();
        let light = dispatch(t.path(), &request, true).unwrap();
        assert!(light.get("profile").is_none());
        assert_eq!(light["version"], normal["version"]);
        assert!(dispatch(t.path(), &request, false).is_err());
    }

    #[test]
    fn backup_preserves_validated_bytes_and_survives_invalid_settings() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("settings.json");
        let backup = t.path().join("settings.previous.json");
        let original = "{\r\n  \"active\" : \"Été\", \"version\" : 1 }\r\n".as_bytes();
        fs::write(&path, original).unwrap();
        let save = || {
            let req = json!({"action":"settings.save","value":{"version":1}});
            dispatch(t.path(), &req, true).unwrap();
        };
        save();
        assert_eq!(fs::read(&backup).unwrap(), original);
        fs::write(&path, br#"{"version":2}"#).unwrap();
        save();
        assert_eq!(fs::read(&backup).unwrap(), original);
        fs::File::create(&path)
            .unwrap()
            .set_len(SETTINGS_LIMIT as u64)
            .unwrap();
        assert_eq!(
            load(&path).unwrap_err().to_string(),
            "Fichier trop volumineux"
        );
    }

    #[test]
    fn backup() {
        let t = tempfile::tempdir().unwrap();
        for name in ["Nuit", "Bureau"] {
            dispatch(
                t.path(),
                &json!({"action":"settings.save","value":{"version":1,"active":name}}),
                true,
            )
            .unwrap();
        }
        fs::write(t.path().join("settings.json"), b"{").unwrap();
        assert_eq!(
            dispatch(t.path(), &json!({"action":"settings.get"}), true).unwrap()["active"],
            "Nuit"
        );
        assert!(validate_settings(&json!({"version":1,"profiles":[{"name":"test","scene":{"colors":{"logo":"oops"}}}]})).is_err());
    }
}
