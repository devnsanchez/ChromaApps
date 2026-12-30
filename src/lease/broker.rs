//! Client of the optional MSI-installed ASUS service. All control goes through
//! the SCM. The client never installs a service or changes any ACL.
use super::*;
use winreg::{
    RegKey,
    enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY},
};

const NAME: *const u16 = windows_sys::w!("RustCoreChromaAura");
const RIGHTS: u32 = CONTROL_RIGHTS | SERVICE_QUERY_STATUS | SERVICE_USER_DEFINED_CONTROL;
const PULSE: u32 = 128;
const KEEP: u32 = 129;
const PULSE_MS: u32 = 3000;

pub(super) struct Broker(SC_HANDLE);
impl Drop for Broker {
    fn drop(&mut self) {
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}

// Only absence is a reason to consider the legacy Windows approval route.
pub(super) fn open() -> Result<Option<Broker>> {
    let manager = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) };
    ensure!(
        !manager.is_null(),
        "Gestionnaire des services inaccessible."
    );
    let manager = Service(manager, Target::Asus);
    let handle = unsafe { OpenServiceW(manager.0, NAME, RIGHTS) };
    if handle.is_null() {
        if unsafe { GetLastError() } == ERROR_SERVICE_DOES_NOT_EXIST {
            return Ok(None);
        }
        bail!("Accès au relais ASUS refusé.");
    }
    let relay = Broker(handle);
    relay.verify()?;
    Ok(Some(relay))
}

fn matches_installation(
    program_files: &str,
    image: &str,
    account: &str,
    kind: u32,
    startup: u32,
) -> bool {
    kind == SERVICE_WIN32_OWN_PROCESS
        && startup == SERVICE_DEMAND_START
        && account.eq_ignore_ascii_case("LocalSystem")
        && std::path::Path::new(program_files).is_absolute()
        && image.eq_ignore_ascii_case(&format!(
            "\"{}\\RustCore Chroma Aura\\ChromaAura.exe\"",
            program_files.trim_end_matches('\\')
        ))
}

pub(crate) fn config_string(buf: &[usize], field: *const u16) -> Option<String> {
    let offset = (field as usize).checked_sub(buf.as_ptr() as usize)?;
    if offset >= size_of_val(buf) || !offset.is_multiple_of(2) {
        return None;
    }
    // Both strings must fit inside the aligned, initialized SCM result.
    let units =
        unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u16>(), size_of_val(buf) / 2) };
    let tail = &units[offset / 2..];
    let end = tail.iter().position(|&w| w == 0)?;
    String::from_utf16(&tail[..end]).ok()
}

// Serialize Chroma helpers across Windows sessions, including startup and
// restoration. SCM ownership checks below also cover non-Chroma clients.
struct Exclusive(OwnedHandle);
impl Exclusive {
    fn acquire() -> Option<Self> {
        let h = owned(unsafe {
            CreateMutexW(
                null(),
                0,
                windows_sys::w!("Global\\RustCoreChroma.AuraRelaySession"),
            )
        })
        .ok()?;
        match unsafe { WaitForSingleObject(h.as_raw_handle(), 0) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Some(Self(h)),
            _ => None,
        }
    }
}
impl Drop for Exclusive {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0.as_raw_handle());
        }
    }
}

fn owns(state: &SERVICE_STATUS_PROCESS, pid: u32) -> bool {
    pid != 0 && state.dwCurrentState == SERVICE_RUNNING && state.dwProcessId == pid
}

fn finished(state: &SERVICE_STATUS_PROCESS, lighting: u32, expected: u32) -> bool {
    state.dwCurrentState == SERVICE_STOPPED
        && state.dwWin32ExitCode == NO_ERROR
        && lighting == expected
}

#[derive(Debug, PartialEq, Eq)]
enum Release {
    Stop,
    Wait,
    Restored,
    Lost,
}

fn release_step(
    state: &SERVICE_STATUS_PROCESS,
    pid: u32,
    sent: bool,
    asus_running: bool,
) -> Release {
    match state.dwCurrentState {
        SERVICE_STOPPED if asus_running => Release::Restored,
        SERVICE_STOPPED | SERVICE_STOP_PENDING => Release::Wait,
        SERVICE_RUNNING if owns(state, pid) && !sent => Release::Stop,
        SERVICE_RUNNING if owns(state, pid) => Release::Wait,
        _ => Release::Lost,
    }
}

impl Broker {
    fn verify(&self) -> Result<()> {
        // Do not trust environment variables inherited from the launcher.
        let program_files: String = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey_with_flags(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion",
                KEY_READ | KEY_WOW64_64KEY,
            )?
            .get_value("ProgramFilesDir")?;
        let mut buf = [0usize; 8192 / size_of::<usize>()];
        let base = buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        let mut needed = 0;
        ensure!(
            unsafe { QueryServiceConfigW(self.0, base, 8192, &mut needed) } != 0,
            "Configuration du relais indisponible."
        );
        let cfg = unsafe { &*base };
        let image = config_string(&buf, cfg.lpBinaryPathName).context("Chemin absent.")?;
        let account = config_string(&buf, cfg.lpServiceStartName).context("Compte absent.")?;
        ensure!(
            matches_installation(
                &program_files,
                &image,
                &account,
                cfg.dwServiceType,
                cfg.dwStartType
            ),
            "Configuration du relais invalide."
        );
        Ok(())
    }

    fn state(&self) -> Result<SERVICE_STATUS_PROCESS> {
        let mut state = SERVICE_STATUS_PROCESS::default();
        let mut size = 0;
        ensure!(
            unsafe {
                QueryServiceStatusEx(
                    self.0,
                    SC_STATUS_PROCESS_INFO,
                    (&raw mut state).cast(),
                    size_of::<SERVICE_STATUS_PROCESS>() as u32,
                    &mut size,
                )
            } != 0,
            "État du relais inconnu."
        );
        Ok(state)
    }

    fn claim(&self, parent: &OwnedHandle, stop: &OwnedHandle) -> Result<u32, i32> {
        if self.state().map_err(|_| RELAY_FAILED)?.dwCurrentState != SERVICE_STOPPED {
            return Err(RELAY_BUSY);
        }
        if signaled(parent) || signaled(stop) {
            return Err(REFUSED);
        }
        // A race, timeout or failed StartService grants no ownership. Only
        // the relay's own watchdog can release an ambiguous startup.
        if unsafe { StartServiceW(self.0, 0, null()) } == 0 {
            return Err(match unsafe { GetLastError() } {
                ERROR_SERVICE_ALREADY_RUNNING => RELAY_BUSY,
                error @ 1..=65535 => RELAY_WIN32 + error as i32,
                _ => RELAY_FAILED,
            });
        }
        // The PID is reliable only in RUNNING. Even if the owner closes
        // during startup, wait for that identity so we can release it safely.
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let state = self.state().map_err(|_| RELAY_FAILED)?;
            match state.dwCurrentState {
                SERVICE_RUNNING if state.dwProcessId != 0 => return Ok(state.dwProcessId),
                SERVICE_START_PENDING if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(100));
                }
                _ => return Err(RELAY_FAILED),
            }
        }
    }

    pub(super) fn run(
        &self,
        parent: &OwnedHandle,
        stop: &OwnedHandle,
        ready: &OwnedHandle,
        keep: &OwnedHandle,
    ) -> i32 {
        let Some(_exclusive) = Exclusive::acquire() else {
            return RELAY_BUSY;
        };
        // The client has query-only access to LightingService on this route.
        let Ok(asus) = Service::open(Target::Asus, 0) else {
            return SERVICE_ACCESS;
        };
        if !asus
            .state()
            .is_ok_and(|s| s.dwCurrentState == SERVICE_RUNNING)
        {
            return NOT_RUNNING;
        }
        let pid = match self.claim(parent, stop) {
            Ok(pid) => pid,
            Err(code) => return code,
        };
        with_restoration(
            Target::Asus,
            || {
                if signaled(parent) || signaled(stop) {
                    return Ok(0);
                }
                if asus.state()?.dwCurrentState != SERVICE_STOPPED || !owns(&self.state()?, pid) {
                    return Ok(RELAY_FAILED);
                }
                signal(ready)?;
                let start = Instant::now();
                loop {
                    let event = wait(&[parent, stop, keep], PULSE_MS);
                    if keep_requested(Target::Asus, event, start.elapsed())
                        && !signaled(parent)
                        && !signaled(stop)
                    {
                        return Ok(if self.keep(pid, &asus) {
                            KEPT
                        } else {
                            KEEP_FAILED
                        });
                    }
                    match event {
                        WAIT_TIMEOUT if start.elapsed() < LIMIT => {}
                        WAIT_FAILED => return Ok(RELAY_FAILED),
                        _ => return Ok(0),
                    }
                    if asus.state()?.dwCurrentState != SERVICE_STOPPED {
                        return Ok(EARLY);
                    }
                    let mut status = SERVICE_STATUS::default();
                    if !owns(&self.state()?, pid)
                        || unsafe { ControlService(self.0, PULSE, &mut status) } == 0
                    {
                        return Ok(RELAY_FAILED);
                    }
                }
            },
            || self.release(pid, &asus),
        )
    }

    fn keep(&self, pid: u32, asus: &Service) -> bool {
        if !asus
            .state()
            .is_ok_and(|s| s.dwCurrentState == SERVICE_STOPPED)
            || !self.state().is_ok_and(|s| owns(&s, pid))
        {
            return false;
        }
        let mut status = SERVICE_STATUS::default();
        if unsafe { ControlService(self.0, KEEP, &mut status) } == 0 {
            return false;
        }
        // An older service may ignore the private control. A missing
        // acknowledgement falls back to the ordinary STOP and restoration.
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            if let Ok(state) = self.state() {
                match state.dwCurrentState {
                    SERVICE_STOPPED => {
                        return asus
                            .state()
                            .is_ok_and(|s| finished(&state, s.dwCurrentState, SERVICE_STOPPED));
                    }
                    SERVICE_STOP_PENDING => {}
                    SERVICE_RUNNING if owns(&state, pid) => {}
                    _ => return false,
                }
            }
            thread::sleep(Duration::from_millis(100));
        }
        false
    }

    pub(super) fn resume(&self) -> i32 {
        let Some(_exclusive) = Exclusive::acquire() else {
            return RELAY_BUSY;
        };
        let Ok(state) = self.state() else {
            return RESUME_FAILED;
        };
        if state.dwCurrentState != SERVICE_STOPPED {
            return RELAY_BUSY;
        }
        let Ok(asus) = Service::open(Target::Asus, 0) else {
            return SERVICE_ACCESS;
        };
        match asus.state().map(|s| s.dwCurrentState) {
            Ok(SERVICE_RUNNING) => return 0,
            Ok(SERVICE_STOPPED) => {}
            _ => return RESUME_FAILED,
        }
        // The only non-empty SCM argument list, fixed at compile time. No
        // arguments are supplied on the executable command line.
        let args = [windows_sys::w!("restore-lighting")];
        if unsafe { StartServiceW(self.0, 1, args.as_ptr()) } == 0 {
            return RESUME_FAILED;
        }
        let deadline = Instant::now() + Duration::from_secs(60);
        while Instant::now() < deadline {
            if let Ok(state) = self.state() {
                match state.dwCurrentState {
                    SERVICE_STOPPED if state.dwWin32ExitCode != NO_ERROR => return RESUME_FAILED,
                    SERVICE_STOPPED => {
                        if asus
                            .state()
                            .is_ok_and(|s| finished(&state, s.dwCurrentState, SERVICE_RUNNING))
                        {
                            return 0;
                        }
                    }
                    SERVICE_START_PENDING | SERVICE_STOP_PENDING => {}
                    // This operation never has a RUNNING supervision phase.
                    _ => return RESUME_FAILED,
                }
            }
            thread::sleep(Duration::from_millis(200));
        }
        RESUME_FAILED
    }

    fn release(&self, pid: u32, asus: &Service) -> bool {
        let deadline = Instant::now() + Duration::from_secs(95);
        let mut sent = false;
        while Instant::now() < deadline {
            if let Ok(state) = self.state() {
                let restored = state.dwCurrentState == SERVICE_STOPPED
                    && asus
                        .state()
                        .is_ok_and(|s| s.dwCurrentState == SERVICE_RUNNING);
                match release_step(&state, pid, sent, restored) {
                    Release::Restored => return true,
                    Release::Lost => return false,
                    Release::Stop => {
                        // Never retry STOP on an ambiguous result. In case of
                        // failure, let the watchdog expire and verify both states.
                        sent = true;
                        let mut status = SERVICE_STATUS::default();
                        unsafe {
                            ControlService(self.0, SERVICE_CONTROL_STOP, &mut status);
                        }
                    }
                    Release::Wait => {}
                }
            }
            thread::sleep(Duration::from_millis(200));
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_and_resume_require_opposite_confirmed_lighting_states() {
        assert_eq!(KEEP, 129);
        for expected in [SERVICE_STOPPED, SERVICE_RUNNING] {
            let mut state = SERVICE_STATUS_PROCESS {
                dwCurrentState: SERVICE_STOP_PENDING,
                ..Default::default()
            };
            assert!(!finished(&state, expected, expected));
            state.dwCurrentState = SERVICE_STOPPED;
            assert!(finished(&state, expected, expected));
            for other in [
                SERVICE_RUNNING,
                SERVICE_STOPPED,
                SERVICE_START_PENDING,
                SERVICE_STOP_PENDING,
            ] {
                assert_eq!(finished(&state, other, expected), expected == other);
            }
            state.dwWin32ExitCode = ERROR_SERVICE_NOT_ACTIVE;
            assert!(!finished(&state, expected, expected));
        }
    }

    #[test]
    fn accepts_only_the_exact_msi_configuration() {
        let root = r"C:\Program Files";
        let image = r#""C:\Program Files\RustCore Chroma Aura\ChromaAura.exe""#;
        let valid = |path: &str, user: &str, kind, start| {
            matches_installation(root, path, user, kind, start)
        };
        let kind = SERVICE_WIN32_OWN_PROCESS;
        let start = SERVICE_DEMAND_START;
        assert_eq!(RIGHTS, 0x135);
        assert!(valid(image, "LocalSystem", kind, start));
        assert!(!valid(image, "LocalService", kind, start));
        assert!(!valid(
            image,
            "LocalSystem",
            SERVICE_WIN32_SHARE_PROCESS,
            start
        ));
        assert!(!valid(image, "LocalSystem", kind, SERVICE_AUTO_START));
        for bad in [
            image.trim_matches('"').to_owned(),
            format!("{image} --other"),
            image.replace("Program Files", "Temp"),
            image.replace("ChromaAura.exe", "Other.exe"),
            image.replace("ChromaAura.exe", r"..\ChromaAura.exe"),
        ] {
            assert!(!valid(&bad, "LocalSystem", kind, start));
        }
    }

    #[test]
    fn stop_and_heartbeat_require_the_original_running_instance() {
        let state = |phase, pid| SERVICE_STATUS_PROCESS {
            dwCurrentState: phase,
            dwProcessId: pid,
            ..Default::default()
        };
        let running = state(SERVICE_RUNNING, 20);
        assert!(owns(&running, 20));
        assert!(!owns(&running, 42));
        assert!(!owns(&state(SERVICE_RUNNING, 0), 0));
        assert_eq!(release_step(&running, 42, false, false), Release::Lost);
        assert_eq!(release_step(&running, 20, false, false), Release::Stop);
        assert_eq!(release_step(&running, 20, true, true), Release::Wait);
        let starting = state(SERVICE_START_PENDING, 20);
        assert!(!owns(&starting, 20));
        assert_eq!(release_step(&starting, 20, false, false), Release::Lost);
        let stopping = state(SERVICE_STOP_PENDING, 20);
        assert_eq!(release_step(&stopping, 20, false, true), Release::Wait);
        let stopped = state(SERVICE_STOPPED, 0);
        assert_eq!(release_step(&stopped, 20, false, false), Release::Wait);
        assert_eq!(release_step(&stopped, 20, true, true), Release::Restored);
    }
}
