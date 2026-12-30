//! Passive telemetry only. A fixed, demand-start service publishes the latest
//! hardware reading in a volatile, machine-owned key. No client-supplied path,
//! register address, fan setting or profile ever crosses this boundary.
use crate::lease::config_string;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    ptr::null,
    sync::{OnceLock, mpsc},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST, GetLastError},
    System::{Services::*, SystemInformation::GetTickCount64},
};
use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};

const SERVICE: *const u16 = windows_sys::w!("RustCoreChromaSensors");
const RIGHTS: u32 =
    SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS | SERVICE_START | SERVICE_USER_DEFINED_CONTROL;
const PATH: &str = r"SYSTEM\CurrentControlSet\Services\RustCoreChromaSensors\Readings";
const REFRESH: u32 = 128;
const WAIT: Duration = Duration::from_millis(1500);

struct Handle(SC_HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: created only from a successfully opened local SCM handle.
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}

fn valid_config(root: &str, image: &str, account: &str, kind: u32, start: u32) -> bool {
    kind == SERVICE_WIN32_OWN_PROCESS
        && start == SERVICE_DEMAND_START
        && account.eq_ignore_ascii_case("LocalSystem")
        && std::path::Path::new(root).is_absolute()
        && image.eq_ignore_ascii_case(&format!(
            r#""{}\RustCore Chroma Sensors\ChromaSensors.exe""#,
            root.trim_end_matches('\\')
        ))
}

fn open() -> Result<Option<Handle>> {
    // SAFETY: fixed service on the local machine. No change-config or stop rights.
    let manager = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) };
    ensure!(!manager.is_null(), "Gestionnaire de services inaccessible.");
    let manager = Handle(manager);
    let service = unsafe { OpenServiceW(manager.0, SERVICE, RIGHTS) };
    if service.is_null() {
        if unsafe { GetLastError() } == ERROR_SERVICE_DOES_NOT_EXIST {
            return Ok(None);
        }
        bail!("Le compte actuel ne peut pas utiliser le service de sondes.");
    }
    let service = Handle(service);
    let root: String = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion")?
        .get_value("ProgramFilesDir")?;
    let mut buffer = [0usize; 8192 / size_of::<usize>()];
    let ptr = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    let mut size = 0;
    // SAFETY: aligned, initialized result buffer. Both variable-size strings
    // are bounds-checked by config_string before use.
    ensure!(
        unsafe { QueryServiceConfigW(service.0, ptr, 8192, &mut size) } != 0,
        "Configuration du service de sondes indisponible."
    );
    let cfg = unsafe { &*ptr };
    ensure!(
        valid_config(
            &root,
            &config_string(&buffer, cfg.lpBinaryPathName).context("Chemin absent.")?,
            &config_string(&buffer, cfg.lpServiceStartName).context("Compte absent.")?,
            cfg.dwServiceType,
            cfg.dwStartType,
        ),
        "Configuration du service de sondes inattendue."
    );
    Ok(Some(service))
}

pub(crate) fn installed() -> Result<bool> {
    Ok(open()?.is_some())
}

impl Handle {
    fn state(&self) -> Result<SERVICE_STATUS_PROCESS> {
        let mut state = SERVICE_STATUS_PROCESS::default();
        let mut len = 0;
        // SAFETY: a single live SERVICE_STATUS_PROCESS receives the response.
        ensure!(
            unsafe {
                QueryServiceStatusEx(
                    self.0,
                    SC_STATUS_PROCESS_INFO,
                    (&raw mut state).cast(),
                    size_of_val(&state) as u32,
                    &mut len,
                )
            } != 0,
            "État du lecteur de sondes inconnu."
        );
        Ok(state)
    }
}

fn decode(text: &str, pid: u32, now: u64, requested: u64) -> Option<Value> {
    if pid == 0 || text.len() > 4096 {
        return None;
    }
    let envelope: Value = serde_json::from_str(text).ok()?;
    let tick = envelope["tick_ms"].as_u64()?;
    if envelope["pid"] != pid
        || now.checked_sub(tick)? > 3000
        || tick < requested.saturating_sub(1000)
    {
        return None;
    }
    let data = &envelope["sample"];
    let temp = data["cpu_temp"].as_f64()?;
    if data["board_provider"] != "acpi"
        || !matches!(data["cpu_sensor"].as_str(), Some("TSI0" | "CPUTIN"))
        || !(10.0..=125.0).contains(&temp)
    {
        return None;
    }
    // Allow-list actual readings. In particular never forward a session,
    // diagnostic HTML, a command or a motor response from the registry.
    let mut out = json!({"cpu_temp":temp,"cpu_sensor":data["cpu_sensor"],"board_provider":"acpi"});
    for &field in &super::BOARD_KEYS[1..] {
        if let Some(rpm @ 0..=20_000) = data[field].as_u64() {
            out[field] = json!(rpm);
        }
    }
    Some(out)
}

fn request() -> Result<Option<Value>> {
    let Some(service) = open()? else {
        return Ok(None);
    };
    let start = Instant::now();
    // SAFETY: the tick counter is shared across the client and the service.
    let requested = unsafe { GetTickCount64() };
    match service.state()?.dwCurrentState {
        SERVICE_STOPPED => {
            // SAFETY: the installed executable receives no client arguments.
            ensure!(
                unsafe { StartServiceW(service.0, 0, null()) } != 0
                    || unsafe { GetLastError() } == ERROR_SERVICE_ALREADY_RUNNING,
                "Démarrage du lecteur de sondes impossible."
            );
        }
        SERVICE_START_PENDING => {}
        SERVICE_RUNNING => {
            let mut state = SERVICE_STATUS::default();
            // SAFETY: the only user-defined control asks for one fresh reading.
            ensure!(
                unsafe { ControlService(service.0, REFRESH, &mut state) } != 0,
                "Demande de mesure refusée."
            );
        }
        _ => bail!("Lecteur de sondes en transition."),
    }
    while start.elapsed() < WAIT {
        let s = service.state()?;
        if s.dwCurrentState == SERVICE_RUNNING
            && let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(PATH)
            && let Ok(text) = key.get_value::<String, _>("Sample")
            && let Some(data) = decode(&text, s.dwProcessId, unsafe { GetTickCount64() }, requested)
        {
            let after = service.state()?;
            ensure!(
                after.dwCurrentState == SERVICE_RUNNING && after.dwProcessId == s.dwProcessId,
                "Le service de sondes a changé pendant la mesure."
            );
            return Ok(Some(data));
        }
        thread::sleep(Duration::from_millis(40));
    }
    bail!("Le service de sondes n’a pas fourni de mesure CPU récente.")
}

// SCM control calls can wait on another service. Keep the rest of the
// dashboard responsive even then. No backlog or late response is reused.
pub(super) fn read() -> Result<Option<Value>> {
    type Reply = mpsc::SyncSender<Result<Option<Value>>>;
    static WORKER: OnceLock<mpsc::SyncSender<Reply>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<Reply>(1);
        thread::spawn(move || {
            for reply in rx {
                let _ = reply.send(request());
            }
        });
        tx
    });
    let (tx, rx) = mpsc::sync_channel(1);
    worker.try_send(tx).context("Lecteur de sondes occupé.")?;
    rx.recv_timeout(Duration::from_millis(1800))
        .context("Le lecteur de sondes ne répond pas.")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn service_must_be_the_installed_reader() {
        let image = r#""C:\Program Files\RustCore Chroma Sensors\ChromaSensors.exe""#;
        let check = |path: &str, account: &str, startup| {
            valid_config(
                r"C:\Program Files",
                path,
                account,
                SERVICE_WIN32_OWN_PROCESS,
                startup,
            )
        };
        assert!(check(image, "LocalSystem", SERVICE_DEMAND_START));
        assert!(!check(
            &format!("{image} --command"),
            "LocalSystem",
            SERVICE_DEMAND_START
        ));
        assert!(!check(image, "Other", SERVICE_DEMAND_START));
        assert!(!check(image, "LocalSystem", SERVICE_AUTO_START));
        assert_eq!(RIGHTS, 0x115);
    }
    #[test]
    fn only_a_recent_measurement_from_the_running_reader_reaches_the_graph() {
        let mut envelope = json!({"pid":17,"tick_ms":4000,"sample":{
            "board_provider":"acpi","cpu_sensor":"TSI0","cpu_temp":46.625,"cha1_rpm":2150,
            "cpu_rpm":0,"aio_rpm":65535,"cooling_control":{"active":[{}]},"gpu_temp":10
        }});
        let text = envelope.to_string();
        let out = decode(&text, 17, 4300, 3990).unwrap();
        assert_eq!(
            out,
            json!({"board_provider":"acpi","cpu_sensor":"TSI0","cpu_temp":46.625,"cha1_rpm":2150,"cpu_rpm":0})
        );
        for (pid, now, begin) in [
            (0, 4200, 4000),
            (18, 4200, 4000),
            (17, 3999, 3900),
            (17, 7001, 4000),
            (17, 6000, 5500),
        ] {
            assert!(decode(&text, pid, now, begin).is_none());
        }
        for bad in [Value::Null, json!(0), json!(255), json!("46.6")] {
            envelope["sample"]["cpu_temp"] = bad;
            assert!(decode(&envelope.to_string(), 17, 4300, 3990).is_none());
        }
    }
}
