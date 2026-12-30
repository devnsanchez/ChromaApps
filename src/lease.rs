//! Independent, opt-in sessions for ASUS lighting and the NZXT CAM relay.
//! No access to Kraken hardware or thermal controls. No service installation,
//! shell interpreter, service-name parameter, or change of startup policy.
mod broker;
pub(crate) use broker::config_string;
pub mod setup;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    env,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Command, Stdio},
    ptr::{null, null_mut},
    sync::{Arc, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{Com::*, Services::*, Threading::*},
    UI::{Shell::*, WindowsAndMessaging::SW_HIDE},
};

const MODE: &str = "--chroma-lighting-lease";
const CAM_MODE: &str = "--chroma-cam-lease";
// Exact executable observed in the Windows service configuration on this PC.
// No unquoted paths, switches, variable expansion or paths from IPC.
const CAM_BINARY: &str = r"C:\Program Files\NZXT CAM\resources\app.asar.unpacked\node_modules\@nzxt\cam-core\dist\service.exe";
const LIMIT: Duration = Duration::from_secs(8 * 3600);
const CAM_GRACE: Duration = Duration::from_secs(25);
const REFUSED: i32 = 21;
const NOT_RUNNING: i32 = 22;
const STOP_FAILED: i32 = 23;
const RESTORE_FAILED: i32 = 24;
const EARLY: i32 = 25;
const CAM_BUSY: i32 = 26;
const CAM_REOPENED: i32 = 27;
const CAM_IDENTITY: i32 = 28;
const CAM_STALE: i32 = 29;
const SERVICE_ACCESS: i32 = 30;
const PARENT_IMAGE: i32 = 31;
const RELAY_BUSY: i32 = 32;
const RELAY_FAILED: i32 = 33;
const KEPT: i32 = 34;
const KEEP_FAILED: i32 = 35;
const RESUME_FAILED: i32 = 36;
const RELAY_WIN32: i32 = 0x10000;
const CONTROL_RIGHTS: u32 = SERVICE_START | SERVICE_STOP | SERVICE_QUERY_CONFIG;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Access {
    Relay,
    Direct,
    Session,
    Windows,
}

impl Access {
    fn detect(target: Target) -> Result<Self> {
        let access = Self::choose(
            target,
            || Ok(broker::open()?.is_some()),
            || Service::open(target, CONTROL_RIGHTS).is_ok(),
        )?;
        Ok(access.with_session(crate::cooling::session_elevated()))
    }

    fn with_session(self, elevated: bool) -> Self {
        match (self, elevated) {
            (Self::Windows, true) => Self::Session,
            _ => self,
        }
    }

    fn choose(
        target: Target,
        relay: impl FnOnce() -> Result<bool>,
        direct: impl FnOnce() -> bool,
    ) -> Result<Self> {
        if target == Target::Cam {
            return Ok(Self::Windows);
        }
        // Only a genuinely absent relay permits the legacy fallback. Never
        // use elevation to bypass an installed relay's ACL or a failed check.
        if relay()? {
            Ok(Self::Relay)
        } else if direct() {
            Ok(Self::Direct)
        } else {
            Ok(Self::Windows)
        }
    }

    fn annotate(self, target: Target, mut result: Value) -> Value {
        if target == Target::Asus && result.get("access").is_none() {
            result["access"] = json!(match self {
                Self::Relay => "relay",
                Self::Direct => "direct",
                Self::Session => "session",
                Self::Windows => "windows",
            });
        }
        result
    }

    fn unavailable() -> Value {
        Self::Relay.annotate(Target::Asus, exit_status(Target::Asus, RELAY_FAILED))
    }

    // Redetect on every attempt. A cached relay may have been uninstalled
    // since the last colour, including during a Gen1 follow-up.
    fn start_allowed(self, silent: bool) -> bool {
        !silent || self != Self::Windows
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Target {
    Asus,
    Cam,
}

impl Target {
    fn mode(self) -> &'static str {
        match self {
            Self::Asus => MODE,
            Self::Cam => CAM_MODE,
        }
    }
    fn service(self) -> *const u16 {
        match self {
            Self::Asus => windows_sys::w!("LightingService"),
            Self::Cam => windows_sys::w!("CAMService"),
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Asus => "LightingService",
            Self::Cam => "CAMService",
        }
    }
    fn session(self) -> std::sync::MutexGuard<'static, Option<Arc<Session>>> {
        let slot = match self {
            Self::Asus => &SESSION,
            Self::Cam => &CAM_SESSION,
        };
        slot.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn interrupted(self) -> bool {
        self == Self::Cam && !crate::lighting::processes().is_ok_and(|names| cam_clear(&names))
    }
}

pub(crate) fn cam_clear(names: &std::collections::BTreeSet<String>) -> bool {
    !names.is_empty()
        && !names.iter().any(|name| {
            let name = name.to_ascii_lowercase();
            matches!(
                name.as_str(),
                "nzxt cam.exe"
                    | "cam_helper.exe"
                    | "nzxt_cam.exe"
                    | "nzxtcam.exe"
                    | "nzxt cam helper.exe"
                    | "cam_elevation_helper.exe"
                    | "firmware-update.exe"
                    | "rvclib-fw-updater.exe"
                    | "uninstall nzxt cam.exe"
                    | "elevate.exe"
                    | "krakendriver.exe"
                    | "liquidctl.exe"
                    | "fancontrol.exe"
                    | "openrgb.exe"
                    | "signalrgb.exe"
                    | "signalrgbcore.exe"
                    | "whirlwindfx.exe"
            ) || name.starts_with("nzxt cam ")
                || (name.starts_with("nzxt")
                    && (name.contains("update")
                        || name.contains("setup")
                        || name.contains("install")))
        })
}

fn cam_image_matches(image: &str, config: bool) -> bool {
    if config {
        image
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .is_some_and(|s| s.eq_ignore_ascii_case(CAM_BINARY))
    } else {
        image.eq_ignore_ascii_case(CAM_BINARY)
    }
}

pub(crate) fn owned(h: HANDLE) -> Result<OwnedHandle> {
    if h.is_null() || h == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error().into());
    }
    // All callers pass freshly created or duplicated kernel handles.
    Ok(unsafe { OwnedHandle::from_raw_handle(h) })
}
fn event() -> Result<OwnedHandle> {
    owned(unsafe { CreateEventW(null(), 1, 0, null()) })
}
fn signal(h: &OwnedHandle) -> Result<()> {
    ensure!(
        unsafe { SetEvent(h.as_raw_handle()) } != 0,
        "Signal de session indisponible."
    );
    Ok(())
}
fn signaled(h: &OwnedHandle) -> bool {
    unsafe { WaitForSingleObject(h.as_raw_handle(), 0) != WAIT_TIMEOUT }
}
fn wait(handles: &[&OwnedHandle], ms: u32) -> u32 {
    let raw: Vec<_> = handles.iter().map(|h| h.as_raw_handle()).collect();
    unsafe { WaitForMultipleObjects(raw.len() as u32, raw.as_ptr(), 0, ms) }
}

struct Service(SC_HANDLE, Target);
impl Drop for Service {
    fn drop(&mut self) {
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}
impl Service {
    fn open(target: Target, access: u32) -> Result<Self> {
        let scm = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) };
        ensure!(
            !scm.is_null(),
            "Gestionnaire des services Windows inaccessible."
        );
        let scm = Self(scm, target);
        let svc = unsafe { OpenServiceW(scm.0, target.service(), access | SERVICE_QUERY_STATUS) };
        ensure!(
            !svc.is_null(),
            "{} introuvable ou accès refusé.",
            target.name()
        );
        Ok(Self(svc, target))
    }
    fn state(&self) -> Result<SERVICE_STATUS> {
        let mut state = SERVICE_STATUS::default();
        ensure!(
            unsafe { QueryServiceStatus(self.0, &mut state) } != 0,
            "État de {} inconnu.",
            self.1.name()
        );
        Ok(state)
    }
    fn restartable(&self) -> bool {
        // QueryServiceConfigW documents an 8 KiB maximum. Use aligned storage.
        let mut buf = [0usize; 8192 / size_of::<usize>()];
        let ptr = buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        let mut needed = 0;
        unsafe {
            if QueryServiceConfigW(self.0, ptr, 8192, &mut needed) == 0 {
                return false;
            }
            if self.1 == Target::Cam {
                let path = (*ptr).lpBinaryPathName;
                let Some(offset) = (path as usize).checked_sub(buf.as_ptr() as usize) else {
                    return false;
                };
                if offset >= 8192 || !offset.is_multiple_of(2) {
                    return false;
                }
                // This string must be NUL-terminated within the SCM output buffer.
                let units = std::slice::from_raw_parts(path, (8192 - offset) / 2);
                let Some(n) = units.iter().position(|&x| x == 0) else {
                    return false;
                };
                if !String::from_utf16(&units[..n]).is_ok_and(|s| cam_image_matches(&s, true)) {
                    return false;
                }
            }
            matches!(
                (*ptr).dwStartType,
                SERVICE_AUTO_START | SERVICE_DEMAND_START
            ) && (*ptr).dwServiceType == SERVICE_WIN32_OWN_PROCESS
        }
    }
    fn current_cam_pid(&self) -> Option<u32> {
        let mut status = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0;
        // Read-only, used only inside the elevated helper to bind the running
        // PID to its exact executable before the single permitted stop.
        let ok = unsafe {
            QueryServiceStatusEx(
                self.0,
                SC_STATUS_PROCESS_INFO,
                (&raw mut status).cast(),
                size_of::<SERVICE_STATUS_PROCESS>() as u32,
                &mut needed,
            )
        };
        (ok != 0 && status.dwCurrentState == SERVICE_RUNNING && status.dwProcessId != 0)
            .then_some(status.dwProcessId)
    }
    fn cam_binary_running(&self) -> bool {
        let Some(pid) = self.current_cam_pid() else {
            return false;
        };
        let Ok(process) = owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) })
        else {
            return false;
        };
        let mut path = [0u16; 512];
        let mut len = path.len() as u32;
        if unsafe {
            QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &mut len)
        } == 0
        {
            return false;
        }
        String::from_utf16(&path[..len as usize]).is_ok_and(|s| cam_image_matches(&s, false))
            && self.current_cam_pid() == Some(pid)
    }
    fn restore(&self) -> bool {
        let deadline = Instant::now() + Duration::from_secs(90);
        let mut attempts = 0;
        let mut next_retry = Instant::now();
        while Instant::now() < deadline {
            if let Ok(status) = self.state() {
                match status.dwCurrentState {
                    SERVICE_RUNNING => return self.1 != Target::Cam || self.cam_binary_running(),
                    SERVICE_STOPPED if Instant::now() >= next_retry && attempts < 5 => {
                        if self.1 == Target::Cam && !self.restartable() {
                            return false;
                        }
                        // Never supply service arguments. Verify RUNNING separately.
                        unsafe {
                            StartServiceW(self.0, 0, null());
                        }
                        attempts += 1;
                        next_retry = Instant::now() + Duration::from_secs(3);
                    }
                    SERVICE_STOPPED if attempts >= 5 => return false,
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(250));
        }
        false
    }
}

fn reply(ok: bool, active: bool, phase: &str, message: &str) -> Value {
    json!({"ok":ok,"active":active,"phase":phase,"message":message})
}
fn exit_status(target: Target, code: i32) -> Value {
    if target == Target::Asus && (RELAY_WIN32..RELAY_WIN32 + 65536).contains(&code) {
        let win32 = code - RELAY_WIN32;
        return reply(
            false,
            false,
            "error",
            &format!(
                "Démarrage du relais ASUS refusé (Windows {win32}). {}",
                std::io::Error::from_raw_os_error(win32)
            ),
        );
    }
    if target == Target::Asus && code == KEPT {
        return reply(
            true,
            false,
            "kept",
            "Éclairage de la tour laissé en place. LightingService reste arrêté. Son réglage de démarrage est inchangé.",
        );
    }
    if matches!(code, SERVICE_ACCESS | PARENT_IMAGE) {
        let message = if code == SERVICE_ACCESS {
            format!(
                "Windows refuse l’accès à {} ou le service est absent. Vérifie les droits du compte administrateur et l’installation du logiciel constructeur. Aucun arrêt demandé.",
                target.name()
            )
        } else {
            "L’assistant ne reconnaît pas le programme ouvert. Relance Chroma depuis le menu Démarrer. Aucun arrêt demandé.".into()
        };
        return reply(false, false, "error", &message);
    }
    if target == Target::Cam {
        let message = match code {
            0 => {
                "CAMService est de nouveau en marche. Ouvre toi-même NZXT CAM si tu veux retrouver son interface et ses profils."
            }
            NOT_RUNNING => {
                "CAMService doit être en marche et accepter l’arrêt. Aucune suspension demandée."
            }
            CAM_BUSY => {
                "CAM, un auxiliaire, un autre gestionnaire ou une mise à jour est actif, ou son état est inconnu. Aucune suspension."
            }
            CAM_IDENTITY => {
                "Le programme associé à CAMService ne correspond pas à l’installation NZXT vérifiée. Aucune suspension."
            }
            CAM_REOPENED => {
                "Session Kraken terminée après détection d’un gestionnaire ou d’une mise à jour, ou perte du suivi. CAMService est en marche. Chroma n’a pas lancé NZXT CAM."
            }
            CAM_STALE => {
                "Aucune mesure Kraken valide depuis 25 secondes. Chroma a rétabli CAMService. Rouvre NZXT CAM si tu veux retrouver son interface et ses profils."
            }
            EARLY => {
                "CAMService a redémarré pendant la session. Chroma a rendu le contrôle et n’a pas lancé NZXT CAM."
            }
            STOP_FAILED => {
                "Suspension de CAMService impossible ou interrompue. Vérifie le service dans Windows."
            }
            RESTORE_FAILED => {
                "Reprise non confirmée. Vérifie CAMService dans les Services Windows avant de rouvrir NZXT CAM."
            }
            REFUSED => "Session refusée avant la suspension de CAMService.",
            _ => {
                "Assistant interrompu. Vérifie que CAMService est en marche avant de rouvrir NZXT CAM."
            }
        };
        let restored = matches!(code, 0 | CAM_REOPENED | EARLY | CAM_STALE);
        return reply(
            restored,
            false,
            if restored { "restored" } else { "error" },
            message,
        );
    }
    let message = match code {
        0 => {
            "Contrôle rendu à ASUS. LightingService est en marche. Vérifie les effets dans Aura Sync."
        }
        NOT_RUNNING => "LightingService doit être en marche et redémarrable. Aucun arrêt demandé.",
        STOP_FAILED => "Suspension de LightingService impossible. Vérifie le service dans Windows.",
        RESTORE_FAILED => {
            "Reprise ASUS non confirmée. Vérifie LightingService dans les Services Windows et redémarre-le s’il est arrêté."
        }
        EARLY => "LightingService a redémarré pendant la session. Le mode USB direct a pris fin.",
        RELAY_BUSY => "Le relais ASUS est déjà utilisé. Aucune autre session n’a été interrompue.",
        RELAY_FAILED => {
            "Relais Chroma Aura inaccessible, non conforme ou interrompu. Vérifie son installation et les droits de ton compte."
        }
        KEEP_FAILED => {
            "Le relais n’a pas confirmé la conservation de la couleur. LightingService a repris. Mets à jour le relais Chroma Aura."
        }
        RESUME_FAILED => {
            "Reprise de LightingService non confirmée. Vérifie le relais Chroma Aura et l’état du service dans Windows."
        }
        REFUSED => "Session refusée avant la suspension de LightingService.",
        _ => "Assistant interrompu. Vérifie que LightingService est en marche dans Windows.",
    };
    reply(
        code == 0,
        false,
        if code == 0 { "restored" } else { "error" },
        message,
    )
}

pub(crate) struct Session {
    target: Target,
    access: Access,
    // Anonymous manual-reset events. The helper duplicates only these handles
    // from the live GUI. An invocation with invented arguments cannot grant
    // itself the second, post-launch authorisation.
    hello: OwnedHandle,
    consent: OwnedHandle,
    stop: OwnedHandle,
    ready: OwnedHandle,
    // ASUS only. Exiting the UI, dropping the lease or signalling stop never
    // sets this event. Only an explicit keep request on a ready lease can.
    keep: Option<OwnedHandle>,
    // CAM only. An auto-reset event coalesces readings and cannot accumulate
    // credits that would keep a stalled GUI alive.
    heartbeat: Option<OwnedHandle>,
    // The verified MSI relay already owns the watchdog. Its local supervisor
    // needs neither a second copy of the desktop EXE nor another UAC prompt.
    relay_result: Arc<OnceLock<i32>>,
    child: OnceLock<OwnedHandle>,
    started: OnceLock<Instant>,
}
impl Session {
    fn new(target: Target, access: Access) -> Result<Self> {
        Ok(Self {
            target,
            access,
            hello: event()?,
            consent: event()?,
            stop: event()?,
            ready: event()?,
            keep: (target == Target::Asus).then(event).transpose()?,
            heartbeat: if target == Target::Cam {
                Some(owned(unsafe { CreateEventW(null(), 0, 0, null()) })?)
            } else {
                None
            },
            relay_result: Arc::new(OnceLock::new()),
            child: OnceLock::new(),
            started: OnceLock::new(),
        })
    }
    fn status(&self) -> Value {
        self.access.annotate(self.target, self.raw_status())
    }
    fn raw_status(&self) -> Value {
        if let Some(child) = self.child.get()
            && signaled(child)
        {
            let code = if self.access == Access::Relay {
                self.relay_result.get().copied().unwrap_or(RELAY_FAILED)
            } else {
                let mut exit = 0;
                if unsafe { GetExitCodeProcess(child.as_raw_handle(), &mut exit) } == 0 {
                    return exit_status(self.target, -1);
                }
                exit as i32
            };
            let mut state = exit_status(self.target, code);
            state["exitCode"] = json!(code);
            return state;
        }
        let name = self.target.name();
        if signaled(&self.stop) {
            return reply(
                false,
                false,
                "restoring",
                &format!("Rétablissement de {name} en cours. Vérifie à nouveau son état."),
            );
        }
        if self.keep.as_ref().is_some_and(signaled) {
            return reply(
                false,
                false,
                "keeping",
                "Vérification de la fin de session ASUS en cours.",
            );
        }
        if !signaled(&self.ready) {
            return reply(
                false,
                false,
                "starting",
                &format!("Autorisation ou suspension de {name} en cours."),
            );
        }
        if self.target.interrupted() {
            // The helper independently monitors the same condition even
            // while the GUI is in the tray. Do not report the lease as active.
            let _ = signal(&self.stop);
            return reply(
                false,
                false,
                "restoring",
                "Contrôle Kraken interrompu. Vérification du retour de CAMService en cours.",
            );
        }
        if !Service::open(self.target, 0)
            .and_then(|s| s.state())
            .is_ok_and(|s| s.dwCurrentState == SERVICE_STOPPED)
        {
            if self.target == Target::Cam {
                let _ = signal(&self.stop);
            }
            return reply(
                false,
                false,
                "unavailable",
                &format!("Arrêt de {name} non confirmé. Diffusion USB suspendue."),
            );
        }
        let elapsed = self.started.get().map_or(Duration::ZERO, Instant::elapsed);
        let mut result = reply(
            true,
            true,
            "active",
            match self.target {
                Target::Asus => "Mode direct actif. Les effets ASUS sont suspendus.",
                Target::Cam => {
                    "Mode Kraken direct actif. CAMService est suspendu. La régulation existante est conservée. Rends la main avant de rouvrir NZXT CAM."
                }
            },
        );
        result["remaining_seconds"] = json!(LIMIT.saturating_sub(elapsed).as_secs());
        result
    }
    pub(crate) fn elevated(exe: &std::path::Path, arguments: &str) -> Result<OwnedHandle> {
        // Only the session worker (or an explicit CLI diagnostic) needs UAC.
        static PROMPT: Mutex<()> = Mutex::new(());
        let _prompt = PROMPT.lock().unwrap_or_else(|e| e.into_inner());
        let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
        let params: Vec<u16> = arguments.encode_utf16().chain([0]).collect();
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: windows_sys::w!("runas"),
            lpFile: path.as_ptr(),
            lpParameters: params.as_ptr(),
            nShow: SW_HIDE,
            ..Default::default()
        };
        // The WebView dispatcher runs this on a dedicated worker.
        let hr = unsafe {
            CoInitializeEx(
                null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        ensure!(hr >= 0, "Initialisation de l’assistant Windows impossible.");
        let launched = unsafe { ShellExecuteExW(&mut info) };
        let error = unsafe { GetLastError() };
        unsafe {
            CoUninitialize();
        }
        if launched == 0 {
            if error == ERROR_CANCELLED {
                bail!("Autorisation Windows annulée. Aucun service modifié.")
            }
            bail!("Lancement de l’assistant impossible (Windows {error}).");
        }
        owned(info.hProcess).context("L’assistant n’a pas fourni de processus.")
    }
    fn launch_relay(&self) -> Result<()> {
        ensure!(self.target == Target::Asus, "Relais réservé à la tour.");
        let parent = owned(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, std::process::id()) })?;
        let ready = self.ready.try_clone()?;
        let stop = self.stop.try_clone()?;
        let consent = self.consent.try_clone()?;
        let keep = self
            .keep
            .as_ref()
            .context("Signal de fin ASUS absent.")?
            .try_clone()?;
        let result = self.relay_result.clone();
        let worker = thread::Builder::new()
            .name("Chroma Aura".into())
            .spawn(move || {
                let code = if wait(&[&stop, &consent], 10_000) != WAIT_OBJECT_0 + 1 {
                    REFUSED
                } else if let Ok(Some(relay)) = broker::open() {
                    relay.run(&parent, &stop, &ready, &keep)
                } else {
                    RELAY_FAILED
                };
                let _ = result.set(code);
            })?;
        self.child
            .set(worker.into())
            .map_err(|_| anyhow::anyhow!("Relais déjà lancé."))?;
        self.authorize()
    }

    fn launch(&self) -> Result<()> {
        if self.access == Access::Relay {
            return self.launch_relay();
        }
        let last = self
            .heartbeat
            .as_ref()
            .or(self.keep.as_ref())
            .context("Signal de session absent.")?;
        let events = [&self.hello, &self.consent, &self.stop, &self.ready, last]
            .map(|event| event.as_raw_handle() as usize);
        let child = match self.access {
            Access::Direct => spawn_lease(self.target, std::process::id(), events)?,
            Access::Session => crate::cooling::launch_lease(self.target == Target::Cam, events)?,
            Access::Windows => bail!("Accès Windows terminé. Rouvre Chroma pour le rétablir."),
            Access::Relay => unreachable!("Relais déjà traité"),
        };
        self.child
            .set(child)
            .map_err(|_| anyhow::anyhow!("Assistant déjà lancé."))?;
        let child = self.child.get().context("Assistant indisponible.")?;
        if wait(&[child, &self.stop, &self.hello], 10_000) != WAIT_OBJECT_0 + 2 {
            bail!("L’assistant ne répond pas. Aucune suspension autorisée.");
        }
        self.authorize()
    }
    fn authorize(&self) -> Result<()> {
        let child = self.child.get().context("Assistant indisponible.")?;
        signal(&self.consent)?;
        if wait(&[child, &self.stop, &self.ready], 45_000) == WAIT_OBJECT_0 + 2 {
            let _ = self.started.set(Instant::now());
            return Ok(());
        }
        if signaled(child) {
            return Ok(());
        }
        bail!(
            "Suspension non confirmée. Rétablissement de {} demandé.",
            self.target.name()
        );
    }
}
fn spawn_lease(target: Target, pid: u32, events: [usize; 5]) -> Result<OwnedHandle> {
    let child = Command::new(env::current_exe()?)
        .arg(target.mode())
        .arg(pid.to_string())
        .args(events.map(|id| id.to_string()))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("Lancement de l’assistant Chroma impossible.")?;
    Ok(child.into())
}

/// Called only inside the thermal worker. The verified UI process remains the
/// lease owner, including consent, the CAM heartbeat and restoration on exit.
pub(crate) fn launch_for_session(
    parent: &OwnedHandle,
    cam: bool,
    events: [usize; 5],
) -> Result<usize> {
    // SAFETY: the live owner handle was verified when opening the private pipes.
    let pid = unsafe { GetProcessId(parent.as_raw_handle()) };
    ensure!(pid != 0 && !cfg!(test), "Session Chroma indisponible.");
    let target = if cam { Target::Cam } else { Target::Asus };
    let child = spawn_lease(target, pid, events)?;
    share_lease_status(parent, &child)
}

pub(crate) fn share_lease_status(parent: &OwnedHandle, child: &OwnedHandle) -> Result<usize> {
    let mut remote = null_mut();
    // SAFETY: this copy belongs to the UI and only allows waiting and reading
    // the exit status. It cannot change, terminate or duplicate the assistant.
    let ok = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            child.as_raw_handle(),
            parent.as_raw_handle(),
            &mut remote,
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            0,
        )
    };
    ensure!(ok != 0, "Connexion à l’assistant Chroma impossible.");
    Ok(remote as usize)
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = signal(&self.stop);
    }
}

static SESSION: Mutex<Option<Arc<Session>>> = Mutex::new(None);
static CAM_SESSION: Mutex<Option<Arc<Session>>> = Mutex::new(None);

/// Keep both assistants alive during updates, including UAC and restoration.
pub fn in_progress() -> bool {
    [Target::Asus, Target::Cam].iter().any(|target| {
        target
            .session()
            .as_ref()
            .is_some_and(|s| !s.child.get().is_some_and(signaled))
    })
}

/// Only call after a fresh validated Kraken sample. UI/status requests must
/// never refresh this deadline. The helper owns and checks its own clock.
pub fn cam_heartbeat() {
    let lease = Target::Cam.session().clone();
    if let Some(lease) = lease
        && lease.started.get().is_some()
        && !signaled(&lease.stop)
        && let Some(pulse) = &lease.heartbeat
    {
        let _ = signal(pulse);
    }
}

fn start(target: Target, access: Access) -> Result<Value> {
    let _operation = crate::lighting::device_lock("RGBTransaction")?;
    let _board = (target == Target::Asus)
        .then(|| crate::lighting::device_lock("RGB.Board"))
        .transpose()?;
    let _kraken = if target == Target::Cam {
        Some(crate::lighting::kraken_lock()?)
    } else {
        None
    };
    let previous = target.session().clone();
    if let Some(previous) = previous
        && !previous.child.get().is_some_and(signaled)
    {
        let state = previous.status();
        // LightingService can return just before the helper notices (one
        // relay pulse). Wait for its actual exit, never steal another lease.
        if target != Target::Asus
            || !matches!(state["phase"].as_str(), Some("unavailable" | "restoring"))
            || !previous
                .child
                .get()
                .is_some_and(|child| wait(&[child], 4_000) == WAIT_OBJECT_0)
        {
            return Ok(state);
        }
    }
    if target == Target::Asus {
        ensure!(
            crate::aura::run(&json!({"action":"aura.status"}))?["active"] == false,
            "Termine d’abord la session Aura dans Chroma."
        );
    } else if target.interrupted() {
        return Ok(exit_status(target, CAM_BUSY));
    }
    // The unelevated app needs only the public status. Some service ACLs
    // allow that read but deny QUERY_CONFIG; the helper always verifies both
    // the configured and running CAM binary after UAC and before STOP.
    let service = Service::open(target, 0)?;
    let current = service.state()?;
    if current.dwCurrentState != SERVICE_RUNNING
        || current.dwControlsAccepted & SERVICE_ACCEPT_STOP == 0
    {
        return Ok(exit_status(target, NOT_RUNNING));
    }
    if target == Target::Asus {
        crate::lighting::reset_board_burst();
    }
    let lease = Arc::new(Session::new(target, access)?);
    *target.session() = Some(lease.clone());
    if let Err(e) = lease.launch() {
        let _ = signal(&lease.stop);
        if lease.child.get().is_none() {
            *target.session() = None;
        } else if let Some(child) = lease.child.get()
            && signaled(child)
        {
            return Ok(lease.status());
        }
        return Err(e);
    }
    let mut state = lease.status();
    if state["active"] != true {
        let _ = signal(&lease.stop);
    } else if target == Target::Asus {
        state["started"] = json!(true);
    }
    Ok(state)
}

fn keep() -> Result<Value> {
    let _operation = crate::lighting::device_lock("RGBTransaction")?;
    let _board = crate::lighting::device_lock("RGB.Board")?;
    let lease = Target::Asus
        .session()
        .clone()
        .context("Aucune session ASUS à conserver.")?;
    ensure!(
        lease.status()["active"] == true,
        "La session ASUS n’est plus active."
    );
    let child = lease.child.get().context("Assistant ASUS absent.")?;
    signal(
        lease
            .keep
            .as_ref()
            .context("Signal de conservation absent.")?,
    )?;
    // The relay can need its normal watchdog/restoration interval on failure.
    // A timeout must not be reported as a successful handoff.
    if wait(&[child], 110_000) != WAIT_OBJECT_0 {
        let _ = signal(&lease.stop);
        bail!("Fin de session non confirmée. Vérifie LightingService dans Windows.");
    }
    let state = lease.status();
    if state["phase"] == "restored" {
        return Ok(lease.access.annotate(Target::Asus, reply(false, false, "error",
            "La session a pris fin avant la conservation de la couleur. LightingService a repris.")));
    }
    Ok(state)
}

fn resume() -> Result<Value> {
    let _operation = crate::lighting::device_lock("RGBTransaction")?;
    let _board = crate::lighting::device_lock("RGB.Board")?;
    ensure!(
        !Target::Asus
            .session()
            .as_ref()
            .is_some_and(|s| !s.child.get().is_some_and(signaled)),
        "Une session ASUS est en cours."
    );
    ensure!(
        crate::aura::run(&json!({"action":"aura.status"}))?["active"] == false,
        "Termine d’abord la session Aura dans Chroma."
    );
    let Some(relay) = broker::open()? else {
        bail!("Le relais Chroma Aura est requis pour rendre la main à ASUS depuis Chroma.");
    };
    let code = relay.resume();
    if code == 0 {
        *Target::Asus.session() = None;
    }
    Ok(Access::Relay.annotate(Target::Asus, exit_status(Target::Asus, code)))
}

pub fn run(req: &Value) -> Result<Value> {
    let target = match req["action"].as_str() {
        Some(
            "direct.start" | "direct.stop" | "direct.status" | "direct.keep" | "direct.resume",
        ) => Target::Asus,
        Some("cam_direct.start" | "cam_direct.stop" | "cam_direct.status") => Target::Cam,
        _ => bail!("Action de session USB inconnue."),
    };
    ensure!(
        req.get("service").is_none() && req.get("path").is_none(),
        "Un service ou chemin personnalisé n’est pas autorisé."
    );
    match req["action"].as_str() {
        Some("direct.keep" | "direct.resume") => {
            ensure!(
                req["confirm"] == true,
                "Confirme le changement de contrôle ASUS."
            );
            let result = if req["action"] == "direct.keep" {
                keep()
            } else {
                resume()
            };
            Ok(result.unwrap_or_else(|e| reply(false, false, "error", &format!("{e:#}"))))
        }
        Some("direct.start" | "cam_direct.start") => {
            ensure!(
                req["confirm"] == true,
                "{}",
                match target {
                    Target::Asus =>
                        "Confirme la suspension temporaire de tous les effets pilotés par ASUS LightingService.",
                    Target::Cam =>
                        "Confirme la suspension temporaire de CAMService. NZXT CAM doit rester fermé. La régulation de la pompe et des ventilateurs ne sera pas modifiée.",
                }
            );
            let silent = match req.get("silent") {
                None => false,
                Some(Value::Bool(value)) if target == Target::Asus => *value,
                _ => bail!("Option de reprise ASUS invalide."),
            };
            let Ok(access) = Access::detect(target) else {
                return Ok(Access::unavailable());
            };
            if !access.start_allowed(silent) {
                return Ok(access.annotate(target, reply(false, false, "approvalRequired",
                    "Accès à la tour indisponible. Rouvre Chroma pour rétablir les droits Windows.")));
            }
            let result = if target == Target::Asus {
                prepare_board(access)
            } else {
                start(target, access)
            };
            let state = result.unwrap_or_else(|e| reply(false, false, "error", &format!("{e:#}")));
            Ok(access.annotate(target, state))
        }
        Some(
            action @ ("direct.status" | "direct.stop" | "cam_direct.status" | "cam_direct.stop"),
        ) => {
            let Some(lease) = target.session().clone() else {
                let Ok(access) = Access::detect(target) else {
                    return Ok(Access::unavailable());
                };
                return Ok(access.annotate(
                    target,
                    reply(
                        true,
                        false,
                        "idle",
                        match target {
                            Target::Asus => "Aucune suspension ASUS gérée par Chroma.",
                            Target::Cam => "Aucune suspension de CAMService gérée par Chroma.",
                        },
                    ),
                ));
            };
            if matches!(action, "direct.stop" | "cam_direct.stop") {
                let _operation = crate::lighting::device_lock("RGBTransaction")?;
                let _board = (target == Target::Asus)
                    .then(|| crate::lighting::device_lock("RGB.Board"))
                    .transpose()?;
                let _kraken = if target == Target::Cam {
                    Some(crate::lighting::kraken_lock()?)
                } else {
                    None
                };
                signal(&lease.stop)?;
                if let Some(child) = lease.child.get() {
                    // The relay waits for the service to confirm restoration.
                    // A short CLI invocation must not exit mid-restoration.
                    wait(
                        &[child],
                        if lease.access == Access::Relay {
                            110_000
                        } else {
                            15_000
                        },
                    );
                }
            }
            Ok(lease.status())
        }
        _ => bail!("Action de session USB inconnue."),
    }
}

fn parse_args(args: &[String]) -> Result<(u32, Vec<usize>)> {
    // Both helpers have five unique events. The last is a keep request for
    // ASUS, and the original expiring heartbeat for CAM.
    let expected = 6;
    ensure!(args.len() == expected, "Paramètres invalides.");
    let pid = args[0].parse::<u32>()?;
    ensure!(
        pid > 0 && pid != std::process::id(),
        "Processus parent invalide."
    );
    let mut ids = Vec::with_capacity(expected - 1);
    for s in &args[1..] {
        let h = s.parse::<usize>()?;
        ensure!(
            h > 0 && h < isize::MAX as usize && !ids.contains(&h),
            "Signal de session invalide."
        );
        ids.push(h);
    }
    Ok((pid, ids))
}

// A CLI process cannot inspect the desktop's private session. Report only
// whether this account can request access, without starting an assistant.
pub(crate) fn board_access() -> Value {
    match Access::detect(Target::Asus) {
        Ok(access) => access.annotate(
            Target::Asus,
            json!({
                "automatic": access != Access::Windows,
            }),
        ),
        Err(_) => json!({"access":"unavailable","automatic":false}),
    }
}

fn board_state() -> Result<Value> {
    let mut check = crate::lighting::run(&json!({"action":"rgb.check","target":"board"}))?;
    Ok(check["devices"][0].take())
}

fn verify_board(
    mut check: impl FnMut() -> Result<Value>,
    mut probe: impl FnMut() -> Result<Value>,
    mut pause: impl FnMut(),
) -> Result<(Value, Value)> {
    // The SCM can report STOPPED well before ASUS lets go of the HID
    // interface. Never retry a conflict with another lighting controller.
    let deadline = Instant::now() + Duration::from_millis(4500);
    let mut retries = 0;
    for attempt in 0..=25 {
        let board = check()?;
        let other = board["conflicts"]
            .as_array()
            .is_some_and(|names| names.iter().any(|name| name != "ASUS LightingService"));
        let last = attempt == 25 || Instant::now() >= deadline;
        if board["ready"] == true && !other {
            match probe() {
                Ok(topology) => {
                    ensure!(
                        topology["compatible"] == true,
                        "Configuration USB de la tour incompatible avec le pilote."
                    );
                    return Ok((board, topology));
                }
                Err(e)
                    if !last
                        && retries < 2
                        && e.downcast_ref::<std::io::Error>().is_some_and(|error| {
                            matches!(
                                error.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            )
                        }) =>
                {
                    retries += 1;
                }
                Err(e) => return Err(e),
            }
        } else if last || other {
            bail!(
                "{}",
                board["message"]
                    .as_str()
                    .unwrap_or("Interface USB ASUS indisponible.")
            );
        }
        pause();
    }
    unreachable!()
}

fn release_board() -> Result<()> {
    let restored = run(&json!({"action":"direct.stop","confirm":true}))?;
    ensure!(
        restored["phase"] == "restored",
        "Retour de LightingService non confirmé. {restored}"
    );
    Ok(())
}

// Shared by the desktop and the explicit RustPilot diagnostic. Hold the
// transaction until the actual USB interface has answered or been returned.
fn prepare_board(access: Access) -> Result<Value> {
    let _operation = crate::lighting::device_lock("RGBTransaction")?;
    let _board = crate::lighting::device_lock("RGB.Board")?;
    let _monitor = crate::lighting::device_lock("RGB.Monitor")?;
    let initial = board_state()?;
    let mut lease = if initial["needsExclusive"] == true {
        let state = start(Target::Asus, access)?;
        if state["active"] != true {
            return Ok(state);
        }
        state
    } else {
        ensure!(
            initial["ready"] == true,
            "{}",
            initial["message"].as_str().unwrap_or("Tour indisponible.")
        );
        let current = run(&json!({"action":"direct.status"}))?;
        if current["active"] == true {
            current
        } else {
            reply(
                true,
                false,
                "available",
                "Accès USB libre. Aucun service à suspendre.",
            )
        }
    };
    let result = (|| -> Result<()> {
        let since = Instant::now();
        let (board, topology) = verify_board(board_state, crate::lighting::board_topology, || {
            thread::sleep(Duration::from_millis(180))
        })?;
        lease["board"] = board;
        lease["topology"] = topology;
        lease["delayMs"] = json!(since.elapsed().as_millis());
        Ok(())
    })();
    if let Err(e) = result {
        if lease["started"] == true {
            release_board().with_context(|| e.to_string())?;
        }
        return Err(e);
    }
    Ok(lease)
}

// Diagnostic explicite, sans écriture de mode ou de couleur. Le processus CLI
// ne peut ni garder la suspension ni demander des droits administrateur.
pub(crate) fn probe_board(req: &Value) -> Result<Value> {
    ensure!(
        req["target"] == "board"
            && req["confirm"] == true
            && req["exclusive"] == true
            && req.as_object().is_some_and(|o| o
                .keys()
                .all(|k| matches!(k.as_str(), "action" | "target" | "confirm" | "exclusive"))),
        "Confirme le diagnostic exclusif de la tour."
    );
    if board_state()?["ready"] == true {
        return crate::lighting::probe(req).map_err(anyhow::Error::msg);
    }
    ensure!(
        Access::detect(Target::Asus)? == Access::Relay,
        "Relais ASUS vérifié requis."
    );
    let lease = prepare_board(Access::Relay)?;
    ensure!(lease["ok"] == true, "Accès tour non obtenu. {lease}");
    let suspended = lease["started"] == true;
    if suspended {
        release_board()?;
    }
    ensure!(
        lease["board"]["ready"] == true && lease["topology"]["compatible"] == true,
        "Diagnostic interrompu avant la réponse de la tour."
    );
    Ok(
        json!({"ok":true,"target":"board","access":"relay","restored":suspended,
        "message":"Configuration USB lue sans changer le mode ni la couleur.",
        "board":lease["board"],"topology":lease["topology"],"delayMs":lease["delayMs"]}),
    )
}

// Only the third wait handle can advance the CAM deadline. Check the elapsed
// time first so a late signal cannot revive an expired lease after a stall.
fn watch_step(
    target: Target,
    elapsed: Duration,
    last_sample: &mut Duration,
    event: u32,
) -> Option<i32> {
    if target == Target::Asus {
        return (elapsed >= LIMIT || event != WAIT_TIMEOUT).then_some(0);
    }
    if elapsed >= LIMIT || event == WAIT_OBJECT_0 || event == WAIT_OBJECT_0 + 1 {
        return Some(0);
    }
    if elapsed.saturating_sub(*last_sample) >= CAM_GRACE {
        return Some(CAM_STALE);
    }
    if event == WAIT_OBJECT_0 + 2 {
        *last_sample = elapsed;
        return None;
    }
    (event != WAIT_TIMEOUT).then_some(STOP_FAILED)
}

pub(crate) fn duplicate(parent: &OwnedHandle, id: usize, access: u32) -> Result<OwnedHandle> {
    let mut h = null_mut();
    ensure!(
        unsafe {
            DuplicateHandle(
                parent.as_raw_handle(),
                id as HANDLE,
                GetCurrentProcess(),
                &mut h,
                access,
                0,
                0,
            )
        } != 0,
        "Signal de session introuvable."
    );
    owned(h)
}
pub(crate) fn image_name(process: HANDLE) -> Result<Vec<u16>> {
    let mut buf = vec![0u16; 32768];
    let mut len = buf.len() as u32;
    ensure!(
        unsafe { QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len) } != 0
            && len != 0,
        "Chemin du processus inconnu."
    );
    buf.truncate(len as usize);
    Ok(buf)
}

fn helper_run(target: Target, args: &[String]) -> Result<i32> {
    let (pid, ids) = parse_args(args)?;
    let parent = owned(unsafe {
        OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_DUP_HANDLE,
            0,
            pid,
        )
    })?;
    // Query both live processes with the same API. A shortcut and a runas
    // launch need not give GetModuleFileNameW the same spelling of a path.
    if image_name(parent.as_raw_handle())? != image_name(unsafe { GetCurrentProcess() })? {
        return Ok(PARENT_IMAGE);
    }
    let hello = duplicate(&parent, ids[0], EVENT_MODIFY_STATE)?;
    let consent = duplicate(&parent, ids[1], SYNCHRONIZATION_SYNCHRONIZE)?;
    let stop_access = if target == Target::Cam {
        SYNCHRONIZATION_SYNCHRONIZE | EVENT_MODIFY_STATE
    } else {
        SYNCHRONIZATION_SYNCHRONIZE
    };
    let stop = duplicate(&parent, ids[2], stop_access)?;
    let ready = duplicate(&parent, ids[3], EVENT_MODIFY_STATE)?;
    let last = duplicate(&parent, ids[4], SYNCHRONIZATION_SYNCHRONIZE)?;
    ensure!(!signaled(&last), "Signal de session déjà actif.");
    ensure!(!signaled(&consent) && !signaled(&stop), "Session périmée.");
    signal(&hello)?;
    if wait(&[&parent, &stop, &consent], 10_000) != WAIT_OBJECT_0 + 2 {
        return Ok(REFUSED);
    }
    if target.interrupted() {
        return Ok(CAM_BUSY);
    }
    if target == Target::Asus {
        match broker::open() {
            Ok(Some(relay)) => return Ok(relay.run(&parent, &stop, &ready, &last)),
            Ok(None) => {}
            Err(_) => return Ok(RELAY_FAILED),
        }
    }
    let Ok(service) = Service::open(target, CONTROL_RIGHTS) else {
        return Ok(SERVICE_ACCESS);
    };
    if !service.restartable() {
        return Ok(if target == Target::Cam {
            CAM_IDENTITY
        } else {
            NOT_RUNNING
        });
    }
    let state = service.state()?;
    if state.dwCurrentState != SERVICE_RUNNING
        || state.dwControlsAccepted & SERVICE_ACCEPT_STOP == 0
    {
        return Ok(NOT_RUNNING);
    }
    if target == Target::Cam && !service.cam_binary_running() {
        return Ok(CAM_IDENTITY);
    }
    if target.interrupted() {
        return Ok(CAM_BUSY);
    }
    if signaled(&parent) || signaled(&stop) {
        return Ok(REFUSED);
    }
    let mut status = SERVICE_STATUS::default();
    let stopped = unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) };
    if stopped == 0 && unsafe { GetLastError() } != ERROR_SERVICE_REQUEST_TIMEOUT {
        return Ok(STOP_FAILED);
    }
    // Every exit after an accepted (or ambiguous) STOP goes through restore,
    // including errors, failed signalling and a panic during the wait.
    Ok(with_restoration(
        target,
        || -> Result<i32> {
            if stopped == 0 {
                return Ok(STOP_FAILED);
            }
            let deadline = Instant::now() + Duration::from_secs(15);
            while service.state()?.dwCurrentState != SERVICE_STOPPED {
                if Instant::now() >= deadline {
                    return Ok(STOP_FAILED);
                }
                if wait(&[&parent, &stop], 150) != WAIT_TIMEOUT {
                    return Ok(0);
                }
            }
            if signaled(&parent) || signaled(&stop) {
                return Ok(0);
            }
            if target.interrupted() {
                return Ok(CAM_REOPENED);
            }
            signal(&ready)?;
            let started = Instant::now();
            let mut last_sample = Duration::ZERO;
            loop {
                let ms = if target == Target::Cam {
                    let remaining = (last_sample + CAM_GRACE).saturating_sub(started.elapsed());
                    remaining.as_millis().min(1000) as u32
                } else {
                    1000
                };
                let event = wait(&[&parent, &stop, &last], ms);
                if keep_requested(target, event, started.elapsed())
                    && !signaled(&parent)
                    && !signaled(&stop)
                    && service.state()?.dwCurrentState == SERVICE_STOPPED
                {
                    return Ok(KEPT);
                }
                if let Some(code) = watch_step(target, started.elapsed(), &mut last_sample, event) {
                    return Ok(code);
                }
                if service.state()?.dwCurrentState != SERVICE_STOPPED {
                    return Ok(EARLY);
                }
                if target.interrupted() {
                    return Ok(CAM_REOPENED);
                }
            }
        },
        || {
            if target == Target::Cam {
                let _ = signal(&stop);
            }
            service.restore()
        },
    ))
}

fn keep_requested(target: Target, event: u32, elapsed: Duration) -> bool {
    target == Target::Asus && event == WAIT_OBJECT_0 + 2 && elapsed < LIMIT
}

fn with_restoration(
    target: Target,
    supervise: impl FnOnce() -> Result<i32> + std::panic::UnwindSafe,
    restore: impl FnOnce() -> bool,
) -> i32 {
    let outcome = std::panic::catch_unwind(supervise);
    // This exit is produced exclusively by a confirmed ASUS keep request.
    // An error, panic, watchdog, STOP or loss of the owner still restores.
    if target == Target::Asus && matches!(outcome, Ok(Ok(KEPT))) {
        return KEPT;
    }
    if !restore() {
        return RESTORE_FAILED;
    }
    outcome.ok().and_then(Result::ok).unwrap_or(STOP_FAILED)
}

fn helper_target(mode: &str) -> Option<Target> {
    match mode {
        MODE => Some(Target::Asus),
        CAM_MODE => Some(Target::Cam),
        _ => None,
    }
}

/// Call before initializing the tray or enforcing the GUI single-instance lock.
pub fn helper() -> Option<i32> {
    let mut args = env::args_os().skip(1);
    let target = helper_target(args.next()?.to_str()?)?;
    let args = args
        .map(|s| s.into_string())
        .collect::<std::result::Result<Vec<_>, _>>();
    Some(
        args.ok()
            .and_then(|a| helper_run(target, &a).ok())
            .unwrap_or(REFUSED),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_session_only_replaces_the_windows_prompt() {
        for existing in [Access::Relay, Access::Direct] {
            assert_eq!(existing.with_session(true), existing);
        }
        assert_eq!(Access::Windows.with_session(false), Access::Windows);
        let access = Access::Windows.with_session(true);
        assert_eq!(access, Access::Session);
        assert!(access.start_allowed(true));
        assert_eq!(
            access.annotate(Target::Asus, json!({}))["access"],
            "session"
        );
    }
    #[test]
    fn access_is_automatic_only_for_asus_and_never_elevates_on_relay_errors() {
        let absent = || Ok(false);
        assert_eq!(
            Access::choose(Target::Cam, || panic!(), || panic!()).unwrap(),
            Access::Windows
        );
        assert_eq!(
            Access::choose(Target::Asus, || Ok(true), || panic!()).unwrap(),
            Access::Relay
        );
        assert_eq!(
            Access::choose(Target::Asus, absent, || true).unwrap(),
            Access::Direct
        );
        assert_eq!(
            Access::choose(Target::Asus, absent, || false).unwrap(),
            Access::Windows
        );
        assert!(Access::choose(Target::Asus, || bail!("refus"), || panic!()).is_err());
        let failed = Access::unavailable();
        assert_eq!(failed["ok"], false);
        assert_eq!(failed["access"], "relay");
        for (access, label) in [
            (Access::Relay, "relay"),
            (Access::Direct, "direct"),
            (Access::Windows, "windows"),
        ] {
            for phase in ["active", "idle"] {
                let state = reply(true, phase == "active", phase, "");
                assert!(
                    access
                        .annotate(Target::Cam, state.clone())
                        .get("access")
                        .is_none()
                );
                let tagged = access.annotate(Target::Asus, state);
                assert_eq!(tagged["access"], label);
                assert_eq!(
                    Access::Windows.annotate(Target::Asus, tagged)["access"],
                    label
                );
            }
        }
    }

    #[test]
    fn helper_checks_matching_images_and_reports_denied_service_access() {
        let parent =
            owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, std::process::id()) })
                .unwrap();
        assert_eq!(
            image_name(parent.as_raw_handle()).unwrap(),
            image_name(unsafe { GetCurrentProcess() }).unwrap()
        );
        for target in [Target::Asus, Target::Cam] {
            for code in [SERVICE_ACCESS, PARENT_IMAGE] {
                let result = exit_status(target, code);
                assert_eq!(result["phase"], "error");
                assert_eq!(result["active"], false);
                assert_eq!(result["ok"], false);
                assert!(result["message"].as_str().unwrap().contains("Aucun arrêt"));
            }
        }
    }
    #[test]
    fn private_signals_require_a_second_approval_and_stop_at_owner_drop() {
        // In-process copies only. Never invoke the assistant or the SCM.
        let parent =
            owned(unsafe { OpenProcess(PROCESS_DUP_HANDLE, 0, std::process::id()) }).unwrap();
        let local = Session::new(Target::Asus, Access::Windows).unwrap();
        let copy = |h: &OwnedHandle, access| {
            duplicate(&parent, h.as_raw_handle() as usize, access).unwrap()
        };
        let hello = copy(&local.hello, EVENT_MODIFY_STATE);
        let consent = copy(&local.consent, SYNCHRONIZATION_SYNCHRONIZE);
        let stop = copy(&local.stop, SYNCHRONIZATION_SYNCHRONIZE);
        assert_eq!(wait(&[&stop, &consent], 0), WAIT_TIMEOUT);
        signal(&hello).unwrap();
        assert!(signaled(&local.hello));
        assert_eq!(wait(&[&stop, &consent], 0), WAIT_TIMEOUT);
        signal(&local.consent).unwrap();
        assert_eq!(wait(&[&stop, &consent], 0), WAIT_OBJECT_0 + 1);
        drop(local);
        assert_eq!(wait(&[&stop, &consent], 0), WAIT_OBJECT_0);
    }

    #[test]
    fn wait_for_asus_rechecks_usb_and_never_ignores_other_managers() {
        let mut pauses = 0;
        let mut samples = 0;
        let (state, _) = verify_board(
            || {
                samples += 1;
                Ok(match samples {
                    1 => json!({"ready":false,"detected":false}),
                    2..=10 => json!({"ready":false,"conflicts":["ASUS LightingService"]}),
                    _ => json!({"ready":true,"conflicts":[]}),
                })
            },
            || Ok(json!({"compatible":true})),
            || pauses += 1,
        )
        .unwrap();
        assert_eq!(pauses, 10);
        assert_eq!(state["ready"], true);
        assert!(
            verify_board(
                || Ok(json!({"ready":false,"conflicts":["OpenRGB"]})),
                || panic!(),
                || panic!()
            )
            .is_err()
        );
        pauses = 0;
        assert!(verify_board(|| Ok(json!({"ready":false})), || panic!(), || pauses += 1).is_err());
        assert_eq!(pauses, 25);
    }

    #[test]
    fn board_retries_only_temporary_open_or_reply_errors_and_rechecks_conflicts() {
        use std::io::ErrorKind::{TimedOut, WouldBlock};
        let ready = || Ok(json!({"ready":true,"conflicts":[]}));
        let mut sequence = [WouldBlock, TimedOut].into_iter();
        let mut waits = 0;
        let result = verify_board(
            ready,
            || match sequence.next() {
                Some(kind) => Err(std::io::Error::from(kind).into()),
                None => Ok(json!({"compatible":true})),
            },
            || waits += 1,
        )
        .unwrap();
        assert_eq!(result.1["compatible"], true);
        assert_eq!(waits, 2);
        assert!(verify_board(ready, || Ok(json!({"compatible":false})), || panic!()).is_err());
        let mut checks = 0;
        let mut probes = 0;
        assert!(
            verify_board(
                || {
                    checks += 1;
                    if checks == 1 {
                        ready()
                    } else {
                        Ok(json!({"ready":false,"conflicts":["OpenRGB"]}))
                    }
                },
                || {
                    probes += 1;
                    Err(std::io::Error::from(WouldBlock).into())
                },
                || {}
            )
            .is_err()
        );
        assert_eq!(probes, 1);
        waits = 0;
        assert!(
            verify_board(
                ready,
                || Err(std::io::Error::from(TimedOut).into()),
                || waits += 1
            )
            .is_err()
        );
        assert_eq!(waits, 2);
    }

    #[test]
    fn diagnostic_requires_confirmation_and_cannot_select_another_service() {
        for invalid in [
            json!({"target":"board","exclusive":true}),
            json!({"target":"monitor","exclusive":true,"confirm":true}),
            json!({"target":"board","exclusive":true,"confirm":true,"service":"CAMService"}),
            json!({"target":"board","exclusive":true,"confirm":true,"colors":{}}),
            json!({"target":"board","exclusive":true,"confirm":"true"}),
        ] {
            assert!(probe_board(&invalid).is_err());
        }
        let error = exit_status(Target::Asus, RELAY_WIN32 + 5);
        assert_eq!(error["active"], false);
        assert!(error["message"].as_str().unwrap().contains("Windows 5"));
    }

    #[test]
    fn automatic_recovery_never_prompts_windows() {
        for access in [Access::Direct, Access::Relay, Access::Windows] {
            assert!(access.start_allowed(false));
            assert_eq!(access.start_allowed(true), access != Access::Windows);
        }
        for flag in [Value::Null, json!("true"), json!(1)] {
            assert!(run(&json!({"action":"direct.start","confirm":true,"silent":flag})).is_err());
        }
        assert!(run(&json!({"action":"direct.start","silent":true})).is_err());
        assert!(run(&json!({"action":"cam_direct.start","confirm":true,"silent":true})).is_err());
    }

    #[test]
    fn no_service_control_without_explicit_consent() {
        for action in ["direct.start", "direct.keep", "direct.resume"] {
            for flag in [Value::Null, json!("true"), json!(1), json!(false)] {
                assert!(run(&json!({"action":action,"confirm":flag})).is_err());
            }
            assert!(run(&json!({"action":action})).is_err());
            assert!(run(&json!({"action":action,"confirm":true,"service":"Other"})).is_err());
        }
        assert!(run(&json!({"action":"cam_direct.keep","confirm":true})).is_err());
        assert!(run(&json!({"action":"cam_direct.resume","confirm":true})).is_err());
        assert!(run(&json!({"action":"direct.restart","confirm":true})).is_err());
    }
    #[test]
    fn reject_arbitrary_names_or_reused_handles() {
        for args in [
            "2 3 4 5 6 OtherService",
            "2 3 4 5 5 6",
            "0 1 2 3 4 5",
            "2 3 4 5 0 7",
            "3 a b c d e",
        ] {
            assert!(parse_args(&args.split(' ').map(str::to_owned).collect::<Vec<_>>()).is_err());
        }
    }
    #[test]
    fn service_failures_never_look_active() {
        for code in [REFUSED, NOT_RUNNING, STOP_FAILED, RESTORE_FAILED, EARLY, -1] {
            assert_eq!(exit_status(Target::Asus, code)["active"], false);
            assert_eq!(exit_status(Target::Asus, code)["ok"], false);
        }
        assert_eq!(exit_status(Target::Asus, 0)["phase"], "restored");
    }

    #[test]
    fn helpers_require_a_fifth_unique_signal() {
        let parse =
            |text: &str| parse_args(&text.split(' ').map(str::to_owned).collect::<Vec<_>>());
        let pid = if std::process::id() == 1 { 2 } else { 1 };
        let base = format!("{pid} 4 8 12 16");
        assert!(parse(&base).is_err());
        assert_eq!(parse(&format!("{base} 20")).unwrap().1, [4, 8, 12, 16, 20]);
        for invalid in ["4", "8", "12", "16", "0", "-1", "CAMService", "20 24"] {
            assert!(parse(&format!("{base} {invalid}")).is_err());
        }
    }

    #[test]
    fn only_a_confirmed_asus_keep_can_skip_restoration() {
        let keep = WAIT_OBJECT_0 + 2;
        assert!(keep_requested(Target::Asus, keep, Duration::ZERO));
        assert!(!keep_requested(Target::Cam, keep, Duration::ZERO));
        assert!(!keep_requested(Target::Asus, keep, LIMIT));
        for event in [WAIT_OBJECT_0, WAIT_OBJECT_0 + 1, WAIT_TIMEOUT, WAIT_FAILED] {
            assert!(!keep_requested(Target::Asus, event, Duration::ZERO));
        }
        let local = Session::new(Target::Asus, Access::Direct).unwrap();
        let request = local.keep.as_ref().unwrap();
        assert!(!signaled(request));
        signal(&local.stop).unwrap();
        assert!(!signaled(request));
        signal(request).unwrap();
        assert_eq!(wait(&[&local.stop, request], 0), WAIT_OBJECT_0);
        assert!(
            Session::new(Target::Cam, Access::Windows)
                .unwrap()
                .keep
                .is_none()
        );
        assert_eq!(
            with_restoration(Target::Asus, || Ok(KEPT), || panic!()),
            KEPT
        );
        assert_eq!(
            with_restoration(Target::Cam, || Ok(KEPT), || false),
            RESTORE_FAILED
        );
        let kept = exit_status(Target::Asus, KEPT);
        assert_eq!(kept["ok"], true);
        assert_eq!(kept["active"], false);
        assert_eq!(kept["phase"], "kept");
        assert_eq!(exit_status(Target::Cam, KEPT)["ok"], false);
        let mut restored = false;
        assert_eq!(
            with_restoration(
                Target::Asus,
                || Ok(KEEP_FAILED),
                || {
                    restored = true;
                    true
                }
            ),
            KEEP_FAILED
        );
        assert!(restored);
        assert_eq!(exit_status(Target::Asus, KEEP_FAILED)["ok"], false);
        assert_eq!(
            with_restoration(Target::Asus, || Ok(KEEP_FAILED), || false),
            RESTORE_FAILED
        );
    }

    #[test]
    fn cam_expires_after_25_seconds_even_on_a_late_pulse() {
        let pulse = WAIT_OBJECT_0 + 2;
        let mut last = Duration::ZERO;
        assert_eq!(
            watch_step(
                Target::Cam,
                Duration::from_secs(25),
                &mut last,
                WAIT_TIMEOUT
            ),
            Some(CAM_STALE)
        );
        for seconds in [3, 7, 10, 14, 18, 22, 26, 30] {
            assert_eq!(
                watch_step(Target::Cam, Duration::from_secs(seconds), &mut last, pulse),
                None
            );
        }
        assert_eq!(
            watch_step(
                Target::Cam,
                Duration::from_millis(54_999),
                &mut last,
                WAIT_TIMEOUT
            ),
            None
        );
        for event in [WAIT_TIMEOUT, pulse] {
            assert_eq!(
                watch_step(Target::Cam, Duration::from_secs(55), &mut last, event),
                Some(CAM_STALE)
            );
        }
        assert_eq!(last, Duration::from_secs(30));
        assert!(
            exit_status(Target::Cam, CAM_STALE)["message"]
                .as_str()
                .unwrap()
                .contains("25 secondes")
        );
    }

    #[test]
    fn cam_owner_closure_stop_and_limit_end_lease_despite_pulses() {
        let mut last = Duration::from_secs(3);
        for target in [Target::Asus, Target::Cam] {
            for event in [WAIT_OBJECT_0, WAIT_OBJECT_0 + 1] {
                assert_eq!(
                    watch_step(target, Duration::from_secs(5), &mut last, event),
                    Some(0)
                );
            }
            assert_eq!(watch_step(target, LIMIT, &mut last, WAIT_TIMEOUT), Some(0));
        }
        assert_eq!(
            watch_step(
                Target::Asus,
                Duration::from_secs(60),
                &mut last,
                WAIT_TIMEOUT
            ),
            None
        );
        assert_eq!(
            watch_step(Target::Cam, Duration::from_secs(5), &mut last, WAIT_FAILED),
            Some(STOP_FAILED)
        );
        assert_eq!(
            watch_step(Target::Cam, LIMIT, &mut last, WAIT_OBJECT_0 + 2),
            Some(0)
        );
    }

    #[test]
    fn cam_local_signals_coalesce_without_future_credit() {
        // Only unnamed local events, no launch, process lookup or SCM access.
        let cam = Session::new(Target::Cam, Access::Windows).unwrap();
        let pulse = cam.heartbeat.as_ref().unwrap();
        assert!(!signaled(pulse));
        signal(pulse).unwrap();
        signal(pulse).unwrap();
        assert!(signaled(pulse));
        assert!(!signaled(pulse));
        assert!(
            Session::new(Target::Asus, Access::Windows)
                .unwrap()
                .heartbeat
                .is_none()
        );
    }

    #[test]
    fn cam_modes_are_closed_and_require_explicit_consent() {
        assert_eq!(helper_target(MODE), Some(Target::Asus));
        assert_eq!(helper_target(CAM_MODE), Some(Target::Cam));
        for mode in ["--chroma-cam-lease CAMService", "CAMService", "--other"] {
            assert_eq!(helper_target(mode), None);
        }
        for flag in [Value::Null, json!("true"), json!(1), json!(false)] {
            assert!(run(&json!({"action":"cam_direct.start","confirm":flag})).is_err());
        }
        for request in [
            json!({"action":"cam_direct.start"}),
            json!({"action":"cam_direct.stop","service":"LightingService"}),
            json!({"action":"cam_direct.status","path":"anything"}),
            json!({"action":"cam_direct.restart","confirm":true}),
        ] {
            assert!(run(&request).is_err());
        }
        for action in ["cam_direct.status", "cam_direct.stop"] {
            let idle = run(&json!({"action":action})).unwrap();
            assert_eq!(idle["phase"], "idle");
            assert_eq!(idle["active"], false);
        }
    }

    #[test]
    fn cam_allows_only_the_exact_installed_image_without_arguments() {
        let config = format!("\"{CAM_BINARY}\"");
        assert!(cam_image_matches(&config, true));
        assert!(cam_image_matches(&CAM_BINARY.to_uppercase(), false));
        assert!(!cam_image_matches(CAM_BINARY, true));
        assert!(!cam_image_matches(&config, false));
        for path in [
            config.replace("C:", "D:"),
            config.replace("service.exe", "other.exe"),
            config.replace("dist", r"dist\..\dist"),
            format!("{config} --other"),
            "service.exe".to_owned(),
        ] {
            assert!(!cam_image_matches(&path, true));
        }
    }

    #[test]
    fn cam_blocks_helpers_updates_and_missing_inventory() {
        assert!(!cam_clear(&Default::default()));
        let mut names = std::collections::BTreeSet::from([
            "service.exe".to_owned(),
            "RustCoreChroma.exe".to_owned(),
        ]);
        assert!(cam_clear(&names));
        for name in [
            "NZXT Cam.exe",
            "cam_helper.exe",
            "cam_elevation_helper.exe",
            "firmware-update.exe",
            "rvclib-fw-updater.exe",
            "NZXT CAM Updater.exe",
            "KrakenDriver.exe",
            "FanControl.exe",
        ] {
            names.insert(name.to_owned());
            assert!(!cam_clear(&names), "{name}");
            names.remove(name);
        }
    }

    #[test]
    fn cam_restores_once_on_close_conflict_error_or_panic() {
        for reason in [0, CAM_REOPENED, EARLY, STOP_FAILED, CAM_STALE] {
            let mut attempts = 0;
            let code = with_restoration(
                Target::Cam,
                || Ok(reason),
                || {
                    attempts += 1;
                    true
                },
            );
            assert_eq!(attempts, 1);
            assert_eq!(code, reason);
            assert_eq!(
                with_restoration(Target::Cam, || Ok(reason), || false),
                RESTORE_FAILED
            );
        }
        let mut attempts = 0;
        assert_eq!(
            with_restoration(
                Target::Cam,
                || bail!("simulated"),
                || {
                    attempts += 1;
                    true
                }
            ),
            STOP_FAILED
        );
        assert_eq!(
            with_restoration(
                Target::Cam,
                || panic!("simulated"),
                || {
                    attempts += 1;
                    true
                }
            ),
            STOP_FAILED
        );
        assert_eq!(attempts, 2);
    }

    #[test]
    fn cam_reports_restoration_separately_from_app_launch() {
        for code in [
            REFUSED,
            NOT_RUNNING,
            CAM_BUSY,
            CAM_IDENTITY,
            STOP_FAILED,
            RESTORE_FAILED,
            -1,
        ] {
            let result = exit_status(Target::Cam, code);
            assert_eq!(result["active"], false);
            assert_eq!(result["phase"], "error");
            assert_eq!(result["ok"], false);
        }
        for code in [0, CAM_REOPENED, EARLY, CAM_STALE] {
            let result = exit_status(Target::Cam, code);
            assert_eq!(result["active"], false);
            assert_eq!(result["phase"], "restored");
            let message = result["message"].as_str().unwrap();
            assert!(message.contains("CAMService") && message.contains("NZXT CAM"));
        }
    }
}
