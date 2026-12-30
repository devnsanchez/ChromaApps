//! Personalise the bundled, inert MSI using Windows Installer's transaction API.
//! Neither a service name, a path nor an account can be supplied by the UI.
use super::*;
use std::path::Path;
use windows_sys::Win32::{
    Security::{Authorization::ConvertSidToStringSidW, *},
    System::ApplicationInstallationAndServicing::*,
};

const PLACEHOLDER: &str = "S-1-0-0";
const ACL_SQL: &str = "SELECT * FROM `MsiLockPermissionsEx`";
const OWNER_SQL: &str = "SELECT * FROM `LaunchCondition`";

#[derive(Clone, Copy)]
pub(super) enum Package {
    Aura,
    Sensors,
}

impl Package {
    fn service(self) -> &'static str {
        match self {
            Self::Aura => "RustCoreChromaAura",
            Self::Sensors => "RustCoreChromaSensors",
        }
    }

    fn template(self) -> &'static [u8] {
        match self {
            Self::Aura => TEMPLATE,
            Self::Sensors => SENSORS,
        }
    }

    fn access_mask(self) -> &'static str {
        match self {
            Self::Aura => "0x00000135",
            Self::Sensors => "0x00000115",
        }
    }
}
fn account_sid() -> Result<String> {
    let mut handle = null_mut();
    let mut len = 0;
    let mut buffer = [0usize; 128];
    // SAFETY: the process token is opened for query only. The aligned buffer
    // owns TOKEN_USER and its SID for the duration of the conversion.
    unsafe {
        ensure!(
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut handle) != 0,
            "Compte Windows indisponible."
        );
        let token = owned(handle)?;
        ensure!(
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                buffer.as_mut_ptr().cast(),
                size_of_val(&buffer) as u32,
                &mut len
            ) != 0,
            "Utilisateur Windows non identifié."
        );
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = null_mut();
        ensure!(
            ConvertSidToStringSidW(user.User.Sid, &mut text) != 0,
            "Compte Windows non reconnu."
        );
        let mut n = 0;
        while *text.add(n) != 0 {
            n += 1;
        }
        let sid = String::from_utf16(std::slice::from_raw_parts(text, n));
        LocalFree(text.cast());
        sid.context("Identifiant Windows invalide.")
    }
}

fn individual(sid: &str) -> bool {
    let Some(rest) = sid.strip_prefix("S-1-5-21-") else {
        return false;
    };
    rest.split('-').count() == 4
        && rest.split('-').all(|field| {
            !field.is_empty()
                && field.bytes().all(|b| b.is_ascii_digit())
                && field.parse::<u32>().is_ok()
        })
}

struct Msi(MSIHANDLE);
impl Drop for Msi {
    fn drop(&mut self) {
        // All MSI handles are created, used and closed on this one worker.
        unsafe {
            MsiCloseHandle(self.0);
        }
    }
}

fn check(code: u32) -> Result<()> {
    ensure!(
        code == ERROR_SUCCESS,
        "Préparation du composant impossible (Windows Installer {code})."
    );
    Ok(())
}

impl Msi {
    fn db(path: &Path, write: bool) -> Result<Self> {
        let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let mode = if write {
            MSIDBOPEN_TRANSACT
        } else {
            MSIDBOPEN_READONLY
        };
        let mut handle = 0;
        check(unsafe { MsiOpenDatabaseW(name.as_ptr(), mode, &mut handle) })?;
        Ok(Self(handle))
    }
    fn rows(&self, sql: &str, mut visit: impl FnMut(&Msi, &Msi) -> Result<()>) -> Result<()> {
        let query: Vec<_> = sql.encode_utf16().chain([0]).collect();
        let mut handle = 0;
        check(unsafe { MsiDatabaseOpenViewW(self.0, query.as_ptr(), &mut handle) })?;
        let view = Msi(handle);
        check(unsafe { MsiViewExecute(view.0, 0) })?;
        loop {
            let mut row = 0;
            let code = unsafe { MsiViewFetch(view.0, &mut row) };
            if code == ERROR_NO_MORE_ITEMS {
                break;
            }
            check(code)?;
            visit(&view, &Msi(row))?;
        }
        check(unsafe { MsiViewClose(view.0) })
    }
    fn field(&self, column: u32) -> Result<String> {
        let mut data = [0u16; 1024];
        let mut size = data.len() as u32;
        check(unsafe { MsiRecordGetStringW(self.0, column, data.as_mut_ptr(), &mut size) })?;
        String::from_utf16(&data[..size as usize]).context("Champ MSI non reconnu.")
    }
    fn replace(&self, view: &Msi, column: u32, value: &str, sid: &str) -> Result<()> {
        let text: Vec<_> = value
            .replace(PLACEHOLDER, sid)
            .encode_utf16()
            .chain([0])
            .collect();
        // REPLACE also handles the primary key of LaunchCondition.
        check(unsafe { MsiRecordSetStringW(self.0, column, text.as_ptr()) })?;
        check(unsafe { MsiViewModify(view.0, MSIMODIFY_REPLACE, self.0) })
    }

    fn owner(&self, sid: &str, change: bool, package: Package) -> Result<()> {
        let expected = if change { PLACEHOLDER } else { sid };
        let mut seen = 0u8;
        self.rows(ACL_SQL, |view, row| {
            let sddl = row.field(4)?;
            let (flag, mask) = match row.field(1)?.as_str() {
                "RelayServiceAcl" => (1, package.access_mask()),
                "RelayDirectoryAcl" => (2, "0x001200A9"),
                "RelayFileAcl" => (4, "0x001200A9"),
                _ => bail!("Autorisation MSI inattendue."),
            };
            ensure!(
                seen & flag == 0 && sddl.ends_with(&format!(";{mask};;;{expected})")),
                "Droits du relais non reconnus."
            );
            seen |= flag;
            if change {
                row.replace(view, 4, &sddl, sid)?;
            }
            Ok(())
        })?;
        ensure!(seen == 7, "Autorisations du relais incomplètes.");
        let owner = |id: &str| format!("Installed OR UserSID = \"{id}\"");
        let mut found = false;
        self.rows(OWNER_SQL, |view, row| {
            let condition = row.field(1)?;
            if condition == owner(expected) {
                ensure!(!found, "Condition d’installation ambiguë.");
                found = true;
                if change {
                    row.replace(view, 1, &condition, sid)?;
                }
            }
            Ok(())
        })?;
        ensure!(found, "Condition de compte absente.");
        Ok(())
    }
}

fn configure(path: &Path, sid: &str, package: Package) -> Result<std::fs::File> {
    ensure!(individual(sid), "Un compte Windows individuel est requis.");
    {
        let db = Msi::db(path, true)?;
        db.owner(sid, true, package)?;
        check(unsafe { MsiDatabaseCommit(db.0) })?;
    }
    // Deny writes and replacement before the final readback and throughout
    // installation. The local user owns the temporary file, not the UI.
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)?;
    let db = Msi::db(path, false)?;
    db.owner(sid, false, package)?;
    let mut names = Vec::new();
    db.rows("SELECT `Name` FROM `ServiceInstall`", |_, row| {
        names.push(row.field(1)?);
        Ok(())
    })?;
    ensure!(
        names == [package.service()],
        "Service inattendu dans le paquet."
    );
    db.rows("SELECT `Name` FROM `_Tables`", |_, row| {
        ensure!(
            row.field(1)? != "CustomAction",
            "Action d’installation inattendue."
        );
        Ok(())
    })?;
    Ok(file)
}

pub(super) fn prepare(path: &Path, package: Package) -> Result<std::fs::File> {
    use std::io::Write;
    let mut fresh = std::fs::File::create_new(path)?;
    fresh.write_all(package.template())?;
    fresh.sync_all()?;
    drop(fresh);
    configure(path, &account_sid()?, package)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_groups_and_injected_values() {
        for id in [
            "S-1-0-0",
            "S-1-5-18",
            "S-1-5-32-544",
            "S-1-5-21-1-2-3-4)",
            "S-1-5-21-1-2-3-",
        ] {
            assert!(!individual(id));
        }
        assert!(individual("S-1-5-21-111-222-333-1001"));
    }
    #[test]
    fn bundled_package_is_personalised_and_reopened_without_installing() -> Result<()> {
        verify_package(Package::Aura)?;
        verify_package(Package::Sensors)
    }
    fn verify_package(package: Package) -> Result<()> {
        if package.template().is_empty() {
            return Ok(());
        }
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("test.msi");
        let hold = prepare(&path, package)?;
        assert!(OpenOptions::new().write(true).open(&path).is_err());
        let sid = account_sid()?;
        let db = Msi::db(&path, false)?;
        db.owner(&sid, false, package)?;
        assert!(db.owner(PLACEHOLDER, false, package).is_err());
        let other = match package {
            Package::Aura => Package::Sensors,
            Package::Sensors => Package::Aura,
        };
        assert!(db.owner(&sid, false, other).is_err());
        let mut services = Vec::new();
        db.rows("SELECT `Name` FROM `ServiceInstall`", |_, r| {
            services.push(r.field(1)?);
            Ok(())
        })?;
        assert_eq!(services, [package.service()]);
        drop(db);
        drop(hold);
        assert!(configure(&path, &sid, package).is_err());
        Ok(())
    }
}
