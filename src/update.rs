//! L’assistant indépendant reste ouvert quand Chroma quitte la zone de notification.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    os::windows::{ffi::OsStringExt, fs::MetadataExt, process::CommandExt},
    path::PathBuf,
    process::{Command, Stdio},
};
use windows_sys::Win32::{
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
    UI::Shell::{CSIDL_LOCAL_APPDATA, CSIDL_PROFILE, IsUserAnAdmin, SHGetFolderPathW},
};

fn folder(id: u32) -> Option<PathBuf> {
    let mut buffer = [0; 260];
    // SAFETY: the target buffer holds MAX_PATH UTF-16 code units.
    let result = unsafe {
        SHGetFolderPathW(
            std::ptr::null_mut(),
            id as i32,
            std::ptr::null_mut(),
            0,
            buffer.as_mut_ptr(),
        )
    };
    if result != 0 || buffer[0] == u16::from(b'\\') {
        return None;
    }
    let len = buffer.iter().position(|v| *v == 0)?;
    Some(PathBuf::from(OsString::from_wide(&buffer[..len])))
}

fn checked_program(mut base: PathBuf, relative: &str) -> Option<PathBuf> {
    if !base.is_absolute() {
        return None;
    }
    for component in relative.split('\\') {
        base.push(component);
        if base.symlink_metadata().ok()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return None;
        }
    }
    base.is_file().then_some(base)
}

fn resolve(local: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    local
        .and_then(|base| checked_program(base, r"Programs\RustApps\RustPilot\rustpilot.exe"))
        .or_else(|| home.and_then(|base| checked_program(base, r".cargo\bin\rustpilot.exe")))
}

pub(crate) fn pilot() -> Result<PathBuf> {
    // Never start a user-writable binary from a privileged process or via PATH.
    ensure!(
        unsafe { IsUserAnAdmin() } == 0,
        "Ouvre RustCore Chroma sans élévation pour accéder à RustPilot."
    );
    resolve(folder(CSIDL_LOCAL_APPDATA), folder(CSIDL_PROFILE))
        .context("Installe RustApps pour activer les mises à jour.")
}

fn assistant(startup: bool) -> Result<Command> {
    let mut command = Command::new(pilot()?);
    command
        .args(["update", "chroma"])
        .env_remove("RUSTPILOT_BATCH_V1")
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null());
    if startup {
        command
            .env("RUSTPILOT_UPDATE_STARTUP", "1")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    } else {
        command.env_remove("RUSTPILOT_UPDATE_STARTUP");
    }
    Ok(command)
}

pub fn check_at_startup() {
    let _ = std::thread::Builder::new()
        .name("release-check".into())
        .spawn(|| {
            loop {
                if let Ok(mut command) = assistant(true) {
                    let _ = command.status();
                }
                std::thread::sleep(std::time::Duration::from_secs(6 * 60 * 60));
            }
        });
}

fn program(variable: &str, relative: &str) -> Result<Command> {
    let path = PathBuf::from(std::env::var_os(variable).context("Dossier Windows inconnu")?)
        .join(relative);
    ensure!(
        path.is_absolute() && path.is_file(),
        "{relative} introuvable."
    );
    let mut command = Command::new(path);
    command.creation_flags(0x0800_0000);
    Ok(command)
}

fn result(success: bool, stdout: &[u8]) -> Result<Value> {
    ensure!(
        success,
        "RustPilot n’a pas pu ouvrir l’assistant de mise à jour."
    );
    let reply: Value = serde_json::from_slice(stdout).context("Réponse de RustPilot illisible")?;
    ensure!(
        reply["opened"] == true,
        "Ouverture de l’assistant non confirmée."
    );
    Ok(json!({"opened":true}))
}

pub fn open() -> Result<Value> {
    let output = assistant(false)?.output()?;
    result(output.status.success(), &output.stdout)
}

pub fn github() -> Result<Value> {
    program("SystemRoot", "explorer.exe")?
        .arg("https://github.com/devnsanchez/RustCore-Chroma")
        .spawn()?;
    Ok(json!(true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefer_rustapps_and_support_existing_developer_installations() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().to_owned();
        let find = || resolve(Some(base.clone()), Some(base.clone()));
        assert_eq!(find(), None);
        for relative in [
            r".cargo\bin\rustpilot.exe",
            r"Programs\RustApps\RustPilot\rustpilot.exe",
        ] {
            let path = base.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"fixture").unwrap();
            assert_eq!(find(), Some(path));
        }
        assert!(resolve(Some(PathBuf::from(".")), None).is_none());
    }

    #[test]
    fn update_requires_a_successful_exit_and_a_boolean_ack() {
        let valid = br#"{"opened":true}"#;
        assert_eq!(result(true, valid).unwrap(), json!({"opened":true}));
        assert!(result(false, valid).is_err());
        assert!(result(true, b"").is_err());
        assert!(result(true, br#"{"opened":"true"}"#).is_err());
        assert!(result(true, br#"{"opened":false}"#).is_err());
        assert!(result(true, br#"{"ok":true}"#).is_err());
    }

    #[test]
    fn update_actions_are_not_available_over_cli() {
        for action in ["update.open", "update.github"] {
            assert!(
                crate::dispatch(std::path::Path::new("."), &json!({"action":action}), false)
                    .is_err()
            );
        }
    }
}
