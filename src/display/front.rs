//! Voyant et télécommande du PG32UCDMR. Le seul transport est l'outil ASUS
//! Display Control 1.0.0 x64. La sortie de list contient des numéros de série
//! et ne doit jamais être journalisée, exposée dans les erreurs ou sérialisée.
use super::{MODEL, Route, conflicts, device_lock, route};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::Read,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ, FILE_SHARE_WRITE,
    },
    System::{SystemInformation::GetWindowsDirectoryW, Threading::CREATE_NO_WINDOW},
};

const FILES: [(&str, u64, &str); 6] = [
    (
        "dwc.exe",
        260232,
        "529994803CF1261A01588878B14A244F383336E3053F170B15118E9BB3A844D9",
    ),
    (
        "AsusDisplayControlAPI.dll",
        242824,
        "B26DA07894D7BCC2878A497F419C67956CD079287D6A5240BD34DC7FCB1E06E3",
    ),
    (
        "AsusDisplayMonitorInfo.dll",
        316552,
        "039BC54FE6F1F241B190B4ADFFE6C0F58563A08824B3DD06BA33E55B72649AF3",
    ),
    (
        "msvcp140.dll",
        553552,
        "DEF46AA6A8F72F27BAFAC0C43334419486A4D1DCDB6C479A8EF7034B3E1FA4CB",
    ),
    (
        "vcruntime140.dll",
        123472,
        "184146852727A9DB4EEA06178716BEC3CDBB1015C911F6B0F915B184AD7775B2",
    ),
    (
        "vcruntime140_1.dll",
        47264,
        "E6BFB3662AB4B1969A73441DBE35C96D51441B6BFF8CF1FE7430BD5B246CA605",
    ),
];
const KEYS: [&str; 8] = [
    "close", "open", "up", "down", "right", "left", "enter", "back",
];
const OUTPUT_MAX: u64 = 32_768;
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Read,
    Set { value: bool, expected: bool },
    Osd(usize),
}

fn parse(req: &Value) -> Result<Action> {
    let fields = req.as_object().context("Commande d’écran invalide.")?;
    let (action, allowed): (Action, &[&str]) = match req["action"].as_str() {
        Some("front.read") => (Action::Read, &[]),
        Some("front.menu") => {
            ensure!(req["confirm"] == true, "Confirme la commande du menu ASUS.");
            let open = req["open"]
                .as_bool()
                .context("État du menu attendu sous forme de booléen.")?;
            (Action::Osd(usize::from(open)), &["confirm", "open"])
        }
        Some("front.set") => {
            ensure!(req["confirm"] == true, "Confirme le changement du voyant.");
            (
                Action::Set {
                    value: req["value"]
                        .as_bool()
                        .context("État du voyant attendu sous forme de booléen.")?,
                    expected: req["expected"]
                        .as_bool()
                        .context("Relis l’état du voyant avant de le modifier.")?,
                },
                &["confirm", "value", "expected"],
            )
        }
        Some("front.osd") => {
            ensure!(req["confirm"] == true, "Confirme l’envoi de cette touche.");
            let key = KEYS
                .iter()
                .position(|k| Some(*k) == req["key"].as_str())
                .context("Touche du menu non reconnue.")?;
            (Action::Osd(key), &["confirm", "key"])
        }
        _ => bail!("Action d’écran non autorisée."),
    };
    ensure!(
        fields
            .keys()
            .all(|k| matches!(k.as_str(), "action" | "n") || allowed.contains(&k.as_str())),
        "Paramètre non autorisé pour cette commande d’écran."
    );
    Ok(action)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    List,
    Read(u8),
    Set(u8, bool),
    Osd(u8, usize),
}

impl Operation {
    fn args(self) -> Vec<String> {
        match self {
            Self::List => vec!["list".into()],
            Self::Read(id) => vec![
                "get".into(),
                "PowerIndicator".into(),
                "--id".into(),
                id.to_string(),
            ],
            Self::Set(id, value) => vec![
                "set".into(),
                "PowerIndicator".into(),
                u8::from(value).to_string(),
                "--id".into(),
                id.to_string(),
            ],
            Self::Osd(id, key) => vec![
                "set".into(),
                "EZOSD".into(),
                key.to_string(),
                "--id".into(),
                id.to_string(),
            ],
        }
    }
}

fn monitor_id(raw: &str, gdi: &str) -> Result<u8> {
    let mut lines = raw
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let mut header = lines.next().unwrap_or_default();
    let mut expected = None;
    if let Some(count) = header.strip_prefix("Detected monitor(s): ") {
        expected = Some(
            count
                .parse::<usize>()
                .context("Nombre d’écrans ASUS invalide.")?,
        );
        header = lines.next().unwrap_or_default();
    }
    ensure!(
        header
            .split_ascii_whitespace()
            .eq(["ID", "Model", "SerialNumber", "DeviceID"]),
        "Format de la liste des écrans ASUS inconnu."
    );
    let mut found = None;
    let mut used = std::collections::BTreeSet::new();
    for row in lines {
        if row.bytes().all(|b| b == b'-' || b.is_ascii_whitespace()) {
            continue;
        }
        let fields: Vec<_> = row.split_ascii_whitespace().collect();
        ensure!(fields.len() >= 3, "Liste des écrans ASUS incomplète.");
        let id = fields[0]
            .parse::<u8>()
            .ok()
            .filter(|id| *id != 0 && id.to_string() == fields[0])
            .context("Identifiant d’écran ASUS invalide.")?;
        ensure!(used.insert(id), "Identifiant d’écran ASUS ambigu.");
        let same_model = fields[1].eq_ignore_ascii_case(MODEL);
        let same_gdi = fields.last().is_some_and(|s| s.eq_ignore_ascii_case(gdi));
        if same_gdi || same_model {
            ensure!(
                same_model && same_gdi && found.is_none(),
                "Les identifiants ASUS et Windows du PG32UCDMR ne concordent pas."
            );
            found = Some(id);
        }
    }
    ensure!(
        expected.is_none_or(|n| n == used.len()),
        "Liste des écrans ASUS incomplète."
    );
    found.context("PG32UCDMR introuvable dans ASUS Display Control. Vérifie DDC/CI sur l’écran.")
}

fn indicator(raw: &str) -> Result<bool> {
    match raw.trim_start_matches('\u{feff}').trim() {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => bail!("L’écran ne renvoie pas un état de voyant valide."),
    }
}

// Keep file handles open without write or delete sharing through the last
// invocation. Reject links and additional loader files in the private bundle.
struct Cli {
    dir: PathBuf,
    _pins: Vec<File>,
    windows: PathBuf,
}

fn pin(path: &Path, directory: bool) -> Result<File> {
    let share = if directory {
        FILE_SHARE_READ | FILE_SHARE_WRITE
    } else {
        FILE_SHARE_READ
    };
    let file = OpenOptions::new()
        .read(true)
        .share_mode(share)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let info = file.metadata()?;
    ensure!(
        info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            && if directory {
                info.is_dir()
            } else {
                info.is_file()
            },
        "Fichier ASUS redirigé ou invalide."
    );
    Ok(file)
}

fn digest_matches(contents: &[u8], hex: &str) -> bool {
    hex.len() == 64
        && hex.is_ascii()
        && Sha256::digest(contents)
            .iter()
            .enumerate()
            .all(|(i, b)| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok() == Some(*b))
}

fn verified_bundle(root: &Path) -> Result<(PathBuf, Vec<File>)> {
    let base = root.join("DisplayControl");
    let dir = base.join("1.0.0");
    ensure!(dir.is_absolute(), "Emplacement ASUS invalide.");
    let mut pins = vec![pin(root, true)?, pin(&base, true)?, pin(&dir, true)?];
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry.file_name();
        ensure!(
            FILES.iter().any(|(n, _, _)| name.eq_ignore_ascii_case(n)),
            "Fichier inattendu dans le dossier ASUS."
        );
    }
    pins.extend(pin_files(&dir)?);
    Ok((dir, pins))
}

fn pin_files(dir: &Path) -> Result<Vec<File>> {
    let mut pins = Vec::with_capacity(FILES.len());
    for (name, size, hash) in FILES {
        let mut file = pin(&dir.join(name), false)?;
        ensure!(
            file.metadata()?.len() == size,
            "Taille du fichier ASUS incorrecte."
        );
        let mut contents = vec![0; size as usize];
        file.read_exact(&mut contents)?;
        ensure!(
            digest_matches(&contents, hash),
            "L’empreinte du fichier ASUS est incorrecte."
        );
        pins.push(file);
    }
    Ok(pins)
}

impl Cli {
    fn open() -> Result<Self> {
        let (dir,pins)=verified_bundle(&crate::root()?).context(
            "ASUS Display Control 1.0.0 x64 absent ou non conforme. Réinstalle les six fichiers vérifiés de Chroma."
        )?;
        let mut os = [0u16; 512];
        // SAFETY: buffer and capacity belong to this call only.
        let n = unsafe { GetWindowsDirectoryW(os.as_mut_ptr(), os.len() as u32) } as usize;
        ensure!((1..os.len()).contains(&n), "Dossier Windows inaccessible.");
        let windows = PathBuf::from(super::text(&os[..n]));
        Ok(Self {
            dir,
            _pins: pins,
            windows,
        })
    }

    fn call(&self, op: Operation) -> Result<String> {
        let mut child = Command::new(self.dir.join("dwc.exe"))
            .current_dir(&self.dir)
            .env_clear()
            .env("SystemRoot", &self.windows)
            .env("WINDIR", &self.windows)
            .env("PATH", self.windows.join("System32"))
            .creation_flags(CREATE_NO_WINDOW)
            .args(op.args())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("Démarrage d’ASUS Display Control impossible.")?;
        let deadline = Instant::now() + TIMEOUT;
        let result = (|| -> Result<String> {
            let stdout = child.stdout.take().context("Réponse ASUS indisponible.")?;
            let (tx, rx) = mpsc::channel();
            thread::Builder::new()
                .spawn(move || {
                    let mut bytes = Vec::new();
                    let result = stdout
                        .take(OUTPUT_MAX + 1)
                        .read_to_end(&mut bytes)
                        .map(|_| bytes);
                    let _ = tx.send(result);
                })
                .context("Lecture de la réponse ASUS impossible.")?;
            loop {
                if let Some(status) = child.try_wait().context("État de l’outil ASUS inconnu.")?
                {
                    ensure!(
                        status.success(),
                        "Commande ASUS refusée. Vérifie DDC/CI et le mode de l’écran."
                    );
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "Délai ASUS dépassé. Vérifie l’écran avant de réessayer."
                );
                thread::sleep(Duration::from_millis(12));
            }
            let bytes = rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .context("Réponse ASUS trop lente.")?
                .context("Lecture de la réponse ASUS interrompue.")?;
            ensure!(
                bytes.len() <= OUTPUT_MAX as usize,
                "Réponse ASUS trop longue."
            );
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        })();
        if result.is_err() {
            let _ = child.kill();
        }
        result
    }
}

fn check(original: &Route) -> Result<()> {
    ensure!(
        route()? == *original,
        "Écran ou mode vidéo modifié. Relance la détection."
    );
    let others = conflicts()?;
    ensure!(
        others.is_empty(),
        "Ferme les autres gestionnaires d’écran avant de continuer ({})",
        others.join(", ")
    );
    Ok(())
}

fn execute(
    action: Action,
    gdi: &str,
    mut call: impl FnMut(Operation) -> Result<String>,
) -> Result<Value> {
    let id = monitor_id(&call(Operation::List)?, gdi)?;
    if let Action::Osd(key) = action {
        call(Operation::Osd(id, key))?;
        return Ok(
            json!({"ok":true,"sent":true,"verified":false,"message":"Touche envoyée. Vérifie le menu sur l’écran."}),
        );
    }
    let current = indicator(&call(Operation::Read(id))?)?;
    let mut sent = false;
    let mut state = current;
    if let Action::Set { value, expected } = action
        && current != value
    {
        ensure!(
            current == expected,
            "Le voyant a changé depuis la dernière lecture. Actualise son état."
        );
        ensure!(
            monitor_id(&call(Operation::List)?, gdi)? == id,
            "Disposition des écrans modifiée. Relance la détection."
        );
        call(Operation::Set(id, value))?;
        sent = true;
        match call(Operation::Read(id)).and_then(|raw| indicator(&raw)) {
            Ok(read) if read == value => state = read,
            other => {
                return Ok(
                    json!({"ok":false,"sent":true,"verified":false,"value":other.ok(),"message":"Commande envoyée. L’écran n’a pas confirmé le changement du voyant. Relis son état."}),
                );
            }
        }
    }
    let message = match (action, sent, state) {
        (Action::Set { .. }, false, _) => {
            "Le voyant est déjà dans cet état. Aucune commande envoyée."
        }
        (_, _, true) => "Le voyant d’alimentation est activé.",
        (_, _, false) => "Le voyant d’alimentation est désactivé.",
    };
    Ok(json!({"ok":true,"value":state,"sent":sent,"verified":true,"message":message}))
}

pub fn run(req: &Value) -> Result<Value> {
    let action = parse(req)?;
    let result = (|| -> Result<Value> {
        let _guard = device_lock("PG32Image")?;
        let cli = Cli::open()?;
        let original = route()?;
        execute(action, &original.gdi_name, |op| {
            check(&original)?;
            let output = cli.call(op)?;
            if matches!(op, Operation::Read(_)) {
                check(&original)?;
            }
            Ok(output)
        })
    })();
    Ok(result.unwrap_or_else(
        |e| json!({"ok":false,"sent":false,"verified":false,"message":e.to_string()}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    const GDI: &str = r"\\.\DISPLAY1";
    const LIST: &str = "ID   Model                SerialNumber         DeviceID\r\n1    PG32UCDMR            DONNEE_PRIVEE         \\\\.\\DISPLAY1\r\n";

    #[test]
    fn windows_monitor_count_header_is_checked() {
        let rows = format!("Detected monitor(s): 1\r\n\r\n{LIST}");
        assert_eq!(monitor_id(&rows, GDI).unwrap(), 1);
        assert!(monitor_id(&rows.replace("(s): 1", "(s): 2"), GDI).is_err());
    }

    #[test]
    #[ignore = "Lecture de l’archive de référence locale si elle est disponible. Aucune exécution."]
    fn signed_package_bytes_match_manifest() {
        let dir =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("target/displayctl-v1.0.0/dwc/win-x64");
        assert_eq!(pin_files(&dir).unwrap().len(), 6);
    }

    #[test]
    fn fixed_sha256_manifest_rejects_modified_bytes() {
        let expected = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        assert!(digest_matches(b"abc", expected));
        assert!(!digest_matches(b"abd", expected));
        assert!(!digest_matches(b"abc", &expected[..62]));
        assert_eq!(FILES.len(), 6);
        assert!(FILES.iter().all(|(_, len, hex)| *len > 0
            && hex.len() == 64
            && hex.bytes().all(|b| b.is_ascii_hexdigit())));
    }

    #[test]
    fn rejects_extra_parameters_and_unconfirmed_commands_before_dispatch() {
        for req in [
            json!({"action":"front.read","path":"anything"}),
            json!({"action":"front.read","id":9}),
            json!({"action":"front.osd","confirm":true,"key":"open","repeat":3}),
            json!({"action":"front.osd","confirm":"true","key":"enter"}),
            json!({"action":"front.osd","confirm":true,"key":"--all"}),
            json!({"action":"front.osd","confirm":true,"key":["up","enter"]}),
            json!({"action":"front.set","value":false,"expected":true}),
            json!({"action":"front.set","confirm":true,"value":1,"expected":true}),
            json!({"action":"front.set","confirm":true,"value":false}),
            json!({"action":"front.set","confirm":true,"value":false,"expected":0}),
            json!({"action":"front.run","confirm":true,"args":"setvcp"}),
        ] {
            assert!(parse(&req).is_err());
        }
        assert_eq!(
            parse(&json!({"n":4,"action":"front.read"})).unwrap(),
            Action::Read
        );
    }

    #[test]
    fn model_and_gdi_must_agree_uniquely_and_serial_stays_private() {
        assert_eq!(monitor_id(LIST, GDI).unwrap(), 1);
        let other = format!("{LIST}2  OTHER  ANOTHER  \\\\.\\DISPLAY2\n");
        assert_eq!(monitor_id(&other, GDI).unwrap(), 1);
        for bad in [
            LIST.replace(MODEL, "PG32UCDM"),
            LIST.replace("DISPLAY1", "DISPLAY11"),
            LIST.replace("1    PG", "--all    PG"),
            LIST.replace("1    PG", "0    PG"),
            LIST.replace("1    PG", "01    PG"),
            LIST.replace("Model", "SerialNumber"),
            other.replace("OTHER", MODEL),
            other.replace("DISPLAY2", "DISPLAY1"),
            other.replace("2  OTHER", "1  OTHER"),
        ] {
            let err = monitor_id(&bad, GDI).unwrap_err();
            assert!(!format!("{err:#}").contains("DONNEE_PRIVEE"));
        }
        for bad in ["", "True", "1 0", "2", "Monitor 1: 0", "0\n1"] {
            assert!(indicator(bad).is_err());
        }
    }

    #[test]
    fn menu_endpoint_only_opens_or_closes() {
        for open in [true, false] {
            assert_eq!(
                parse(&json!({"action":"front.menu","open":open,"confirm":true})).unwrap(),
                Action::Osd(usize::from(open))
            );
        }
        for req in [
            json!({"action":"front.menu","open":true}),
            json!({"action":"front.menu","open":true,"confirm":true,"key":"enter"}),
            json!({"action":"front.menu","open":6,"confirm":true}),
        ] {
            assert!(parse(&req).is_err());
        }
    }

    #[test]
    fn osd_sends_only_one_addressed_key() {
        for (key, n) in [
            ("close", 0),
            ("open", 1),
            ("up", 2),
            ("down", 3),
            ("right", 4),
            ("left", 5),
            ("enter", 6),
            ("back", 7),
        ] {
            let action =
                parse(&json!({"n":3,"action":"front.osd","key":key,"confirm":true})).unwrap();
            let mut calls = Vec::new();
            let reply = execute(action, GDI, |op| {
                calls.push(op);
                Ok(LIST.into())
            })
            .unwrap();
            assert_eq!(calls, [Operation::List, Operation::Osd(1, n)]);
            assert_eq!(
                calls[1].args(),
                ["set", "EZOSD", &n.to_string(), "--id", "1"]
            );
            assert_eq!(reply["sent"], true);
            assert_eq!(reply["verified"], false);
            assert!(!reply.to_string().contains("DONNEE_PRIVEE"));
        }
    }

    #[test]
    fn read_matching_value_stale_state_and_changed_screen_never_write() {
        for (action, ok) in [
            (Action::Read, true),
            (
                Action::Set {
                    value: true,
                    expected: false,
                },
                true,
            ),
            (
                Action::Set {
                    value: false,
                    expected: false,
                },
                false,
            ),
            (
                Action::Set {
                    value: false,
                    expected: true,
                },
                false,
            ),
        ] {
            let mut lists = 0;
            let result = execute(action, GDI, |op| {
                Ok(match op {
                    Operation::List => {
                        lists += 1;
                        if lists == 1 {
                            LIST.into()
                        } else {
                            LIST.replace("1    PG", "2    PG")
                        }
                    }
                    Operation::Read(1) => "1\r\n".into(),
                    _ => panic!("Écriture inattendue"),
                })
            });
            assert_eq!(result.is_ok(), ok);
            if let Ok(value) = result {
                assert_eq!(value["sent"], false);
                assert_eq!(value["value"], true);
                assert_eq!(value["verified"], true);
            }
        }
    }

    #[test]
    fn indicator_written_once_and_only_confirmed_after_matching_readback() {
        let action =
            parse(&json!({"action":"front.set","confirm":true,"value":true,"expected":false}))
                .unwrap();
        for (feedback, confirmed) in [("1", true), ("0", false), ("unknown", false), ("", false)] {
            let mut writes = 0;
            let mut reads = 0;
            let value = execute(action, GDI, |op| {
                Ok(match op {
                    Operation::List => LIST.into(),
                    Operation::Read(1) => {
                        reads += 1;
                        if writes == 0 {
                            "0".into()
                        } else if feedback.is_empty() {
                            bail!("simulation")
                        } else {
                            feedback.into()
                        }
                    }
                    Operation::Set(1, true) => {
                        assert_eq!(reads, 1);
                        assert_eq!(op.args(), ["set", "PowerIndicator", "1", "--id", "1"]);
                        writes += 1;
                        String::new()
                    }
                    _ => panic!("Commande inattendue"),
                })
            })
            .unwrap();
            assert_eq!((writes, reads), (1, 2));
            assert_eq!(value["sent"], true);
            assert_eq!(value["ok"], confirmed);
            assert_eq!(value["verified"], confirmed);
        }
    }
}
