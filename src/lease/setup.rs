//! One-time installation offered only by the desktop UI. No external
//! download, request-supplied path, shell script, or launch on status checks.
use super::*;
use std::{
    ffi::OsString,
    fs::OpenOptions,
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};
use windows_sys::Win32::{
    Storage::FileSystem::FILE_SHARE_READ, System::SystemInformation::GetSystemDirectoryW,
};
mod msi;

const TEMPLATE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/aura.msi"));
const SENSORS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sensors.msi"));
const INSTALL_SENSORS: &str = "sensors_setup.install";
const VERSION: &str = "1.0.1";
const FILE: &str = "RustCoreChroma-AccesASUS.msi";
const INSTALL: &str = "aura_setup.install";
static INSTALLER: Mutex<()> = Mutex::new(());

pub(crate) fn sensors_bundled() -> bool {
    !SENSORS.is_empty()
}

fn compatible() -> bool {
    let Ok(svc) = Service::open(Target::Asus, SERVICE_QUERY_CONFIG) else {
        return false;
    };
    if !svc.restartable() {
        return false;
    }
    let mut buffer = [0usize; 8192 / size_of::<usize>()];
    let cfg = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    let mut len = 0;
    // Match the exact lighting service supported by the relay. Do not query
    // the thermal service or require LightingService to be currently running.
    let image = unsafe {
        if QueryServiceConfigW(svc.0, cfg, 8192, &mut len) == 0 {
            return false;
        }
        broker::config_string(&buffer, (*cfg).lpBinaryPathName)
    };
    if !image.is_some_and(|s| {
        s.eq_ignore_ascii_case(r#""C:\Program Files (x86)\LightingService\LightingService.exe""#)
    }) {
        return false;
    }
    crate::lighting::run(&json!({"action":"rgb.check","target":"board"}))
        .is_ok_and(|v| v["devices"][0]["id"] == "board" && v["devices"][0]["detected"] == true)
}

fn status_for(
    access: Result<Access>,
    available: bool,
    busy: bool,
    matches: impl FnOnce() -> bool,
) -> Value {
    let installed = matches!(access, Ok(Access::Relay));
    let eligible = available && matches!(access, Ok(Access::Windows)) && matches();
    let message = match access {
        Ok(Access::Relay) => "Accès ASUS installé et vérifié.",
        Ok(Access::Direct) => "Accès direct déjà autorisé.",
        Ok(Access::Session) => "Accès ASUS autorisé pour cette session.",
        Err(_) => "Le relais ASUS existe peut-être déjà. Vérifie ses autorisations.",
        _ if !available => "Cette compilation ne contient pas le composant ASUS.",
        _ if !eligible => "Carte ou service d’éclairage ASUS compatible non détecté.",
        _ if busy => "Une autre opération est en cours.",
        _ => "Installe l’accès ASUS une fois pour les prochaines sessions.",
    };
    json!({"installed":installed,"available":available,"eligible":eligible,"busy":busy,
        "message":message,"version":VERSION})
}

fn status() -> Value {
    let busy =
        INSTALLER.try_lock().is_err() || in_progress() || crate::WRITES.load(Ordering::SeqCst) != 0;
    status_for(
        Access::detect(Target::Asus),
        !TEMPLATE.is_empty(),
        busy,
        compatible,
    )
}

fn windows_installer() -> Result<PathBuf> {
    let mut name = [0u16; 512];
    let n = unsafe { GetSystemDirectoryW(name.as_mut_ptr(), name.len() as u32) } as usize;
    ensure!(
        n > 0 && n < name.len(),
        "Dossier système Windows indisponible."
    );
    Ok(PathBuf::from(OsString::from_wide(&name[..n])).join("msiexec.exe"))
}

fn folder() -> Result<PathBuf> {
    let mut path = [0u16; 260];
    let ok = unsafe {
        SHGetFolderPathW(
            null_mut(),
            CSIDL_LOCAL_APPDATA as i32,
            null_mut(),
            0,
            path.as_mut_ptr(),
        )
    };
    let n = path.iter().position(|u| *u == 0).unwrap_or_default();
    ensure!(
        ok == 0 && n > 2 && path[1] == b':' as u16,
        "Stockage local Windows indisponible."
    );
    let dir = PathBuf::from(OsString::from_wide(&path[..n]));
    ensure!(dir.is_absolute(), "Dossier local invalide.");
    Ok(dir)
}

fn launch(path: &Path) -> Result<u32> {
    // Windows Installer owns the UAC prompt. Chroma retains normal rights.
    let exe = windows_installer()?;
    let result = Command::new(&exe)
        .current_dir(exe.parent().context("Windows Installer indisponible.")?)
        .arg("/i")
        .arg(path)
        .args(["/passive", "/norestart"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .context("Lancement de Windows Installer impossible.")?;
    Ok(result.code().context("Installation interrompue.")? as u32)
}

fn result(code: u32, verified: bool) -> Value {
    let cancelled = matches!(code, ERROR_INSTALL_USEREXIT | ERROR_CANCELLED);
    let ok = matches!(code, ERROR_SUCCESS | ERROR_SUCCESS_REBOOT_REQUIRED) && verified;
    let message = match code {
        _ if ok => {
            "Accès ASUS vérifié. Les prochains changements de couleur utiliseront le relais."
                .to_owned()
        }
        _ if cancelled => "Installation annulée. Tu peux reprendre dans Paramètres.".to_owned(),
        ERROR_SUCCESS_REBOOT_REQUIRED => {
            "Windows demande un redémarrage pour terminer l’installation.".to_owned()
        }
        ERROR_SUCCESS => {
            "Installation terminée, mais l’accès au relais ASUS reste à vérifier.".to_owned()
        }
        ERROR_INSTALL_ALREADY_RUNNING => {
            "Une autre installation Windows est en cours. Réessaie plus tard.".to_owned()
        }
        _ => format!("Échec de l’installation ASUS (Windows Installer {code})."),
    };
    json!({"ok":ok,"installed":verified,"cancelled":cancelled,"message":message})
}

fn install() -> Result<Value> {
    let _exclusive = INSTALLER
        .try_lock()
        .map_err(|_| anyhow::anyhow!("Installation déjà en cours."))?;
    let _op = crate::lighting::device_lock("RGBTransaction")?;
    let _board = crate::lighting::device_lock("RGB.Board")?;
    ensure!(
        !in_progress()
            && crate::WRITES.load(Ordering::SeqCst) == 0
            && crate::aura::run(&json!({"action":"aura.status"}))?["active"] == false,
        "Une session matérielle est en cours."
    );
    let _active = crate::Active::new();
    let state = status_for(
        Access::detect(Target::Asus),
        !TEMPLATE.is_empty(),
        false,
        compatible,
    );
    if state["installed"] == true {
        return Ok(result(ERROR_SUCCESS, true));
    }
    ensure!(
        state["eligible"] == true,
        "{}",
        state["message"].as_str().unwrap_or_default()
    );
    let temp = tempfile::Builder::new()
        .prefix("Chroma-ASUS-")
        .tempdir_in(folder()?)?;
    let file = temp.path().join(FILE);
    let _verified_file = msi::prepare(&file, msi::Package::Aura)?;
    let code = launch(&file)?;
    // Closing msiexec successfully is not proof of usable service rights.
    let verified = matches!(broker::open(), Ok(Some(_)));
    Ok(result(code, verified))
}

fn install_sensors() -> Result<Value> {
    use crate::cooling;
    let _exclusive = INSTALLER
        .try_lock()
        .map_err(|_| anyhow::anyhow!("Installation déjà en cours."))?;
    ensure!(
        sensors_bundled() && cooling::automatic_supported(),
        "Lecture automatique indisponible sur cette carte mère."
    );
    ensure!(
        !cooling::controlling() && crate::WRITES.load(Ordering::SeqCst) == 0,
        "Une commande matérielle est en cours."
    );
    if cooling::sensors::installed()? {
        return Ok(
            json!({"ok":true,"installed":true,"message":"Lecture automatique déjà installée."}),
        );
    }
    let _active = crate::Active::new();
    let temp = tempfile::Builder::new()
        .prefix("Chroma-Sondes-")
        .tempdir_in(folder()?)?;
    let file = temp.path().join("RustCoreChroma-SondesCPU.msi");
    let _verified_file = msi::prepare(&file, msi::Package::Sensors)?;
    let code = launch(&file)?;
    let installed = cooling::sensors::installed()?;
    let ok = matches!(code, ERROR_SUCCESS | ERROR_SUCCESS_REBOOT_REQUIRED) && installed;
    let message = match code {
        _ if ok => "Service de sondes installé. En attente du prochain relevé.".to_owned(),
        ERROR_INSTALL_USEREXIT | ERROR_CANCELLED => "Installation annulée.".to_owned(),
        ERROR_SUCCESS_REBOOT_REQUIRED => {
            "Redémarre Windows pour terminer l’installation des sondes.".to_owned()
        }
        ERROR_SUCCESS => "Impossible de vérifier le service de sondes.".to_owned(),
        ERROR_INSTALL_ALREADY_RUNNING => "Une autre installation est en cours.".to_owned(),
        _ => format!("Échec de l’installation des sondes (Windows Installer {code})."),
    };
    Ok(json!({"ok":ok,"installed":installed,"message":message}))
}

pub fn from_desktop(req: &Value) -> Result<Value> {
    let args = req.as_object().context("Requête invalide.")?;
    ensure!(
        args.keys()
            .all(|k| matches!(k.as_str(), "action" | "n" | "confirm")),
        "Paramètres d’installation interdits."
    );
    match req["action"].as_str() {
        Some("aura_setup.status") => Ok(status()),
        Some(INSTALL_SENSORS) if req["confirm"] == true && !cfg!(test) => install_sensors(),
        Some(INSTALL) if req["confirm"] == true => Ok(install().unwrap_or_else(
            |e| json!({"ok":false,"installed":false,"cancelled":false,"message":e.to_string()}),
        )),
        _ => bail!("L’installation ASUS nécessite une action explicite."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn setup_is_only_offered_for_a_missing_needed_relay() {
        for mode in [
            Ok(Access::Direct),
            Ok(Access::Relay),
            Err(anyhow::anyhow!("access")),
        ] {
            assert_eq!(
                status_for(mode, true, false, || panic!())["eligible"],
                false
            );
        }
        assert_eq!(
            status_for(Ok(Access::Windows), false, false, || panic!())["eligible"],
            false
        );
        assert_eq!(
            status_for(Ok(Access::Windows), true, false, || false)["eligible"],
            false
        );
        assert_eq!(
            status_for(Ok(Access::Windows), true, false, || true)["eligible"],
            true
        );
    }
    #[test]
    fn no_unconfirmed_or_custom_setup_or_non_gui_route() {
        for req in [
            json!({"action":INSTALL_SENSORS}),
            json!({"action":INSTALL_SENSORS,"confirm":false}),
            json!({"action":INSTALL_SENSORS,"confirm":true,"path":"other.msi"}),
            json!({"action":INSTALL_SENSORS,"confirm":true,"service":"other"}),
            json!({"action":INSTALL}),
            json!({"action":INSTALL,"confirm":false}),
            json!({"action":INSTALL,"confirm":true,"path":"other.msi"}),
            json!({"action":INSTALL,"confirm":true,"args":[]}),
        ] {
            assert!(from_desktop(&req).is_err());
        }
        for gui in [true, false] {
            assert!(
                crate::dispatch(
                    Path::new("."),
                    &json!({"action":INSTALL_SENSORS,"confirm":true}),
                    gui
                )
                .is_err()
            );
            assert!(
                crate::dispatch(
                    Path::new("."),
                    &json!({"action":INSTALL,"confirm":true}),
                    gui
                )
                .is_err()
            );
        }
    }
    #[test]
    fn successful_install_also_requires_verified_service_rights() {
        assert_eq!(result(0, true)["ok"], true);
        assert_eq!(result(0, false)["ok"], false);
        assert_eq!(result(1602, false)["cancelled"], true);
        assert_eq!(result(1603, false)["ok"], false);
        assert_eq!(result(1618, false)["ok"], false);
        assert_eq!(result(3010, false)["ok"], false);
    }
}
