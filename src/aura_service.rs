//! Optional, demand-start SCM relay. No UI, network, shell, files, IPC payloads,
//! device commands or configurable targets. Only the installer grants access.
#![windows_subsystem = "windows"]
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{Services::*, Threading::*},
};

const NAME: *const u16 = windows_sys::w!("RustCoreChromaAura");
const IMAGE: &str = r"C:\Program Files (x86)\LightingService\LightingService.exe";
const PULSE: u32 = 128;
const KEEP: u32 = 129;
const MAX_SILENCE: Duration = Duration::from_secs(30);
const MAX_LEASE: Duration = Duration::from_secs(8 * 3600);
static STOP: AtomicBool = AtomicBool::new(false);
static ALIVE: AtomicBool = AtomicBool::new(false);
static FINISH: AtomicBool = AtomicBool::new(false);

fn main() {
    if std::env::args_os().len() != 1 {
        return;
    }
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: NAME.cast_mut(),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW {
            lpServiceName: null_mut(),
            lpServiceProc: None,
        },
    ];
    // The dispatcher retains the table until this synchronous call returns.
    unsafe {
        StartServiceCtrlDispatcherW(table.as_ptr());
    }
}

unsafe extern "system" fn control(code: u32, _: u32, _: *mut c_void, _: *mut c_void) -> u32 {
    match code {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => STOP.store(true, Ordering::Release),
        PULSE => ALIVE.store(true, Ordering::Release),
        KEEP => FINISH.store(true, Ordering::Release),
        SERVICE_CONTROL_INTERROGATE => (),
        _ => return ERROR_CALL_NOT_IMPLEMENTED,
    }
    NO_ERROR
}

struct Reporter(SERVICE_STATUS_HANDLE);
impl Reporter {
    fn report(&self, state: u32, progress: u32, error: u32) -> bool {
        let pending = matches!(state, SERVICE_START_PENDING | SERVICE_STOP_PENDING);
        let status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: if state == SERVICE_RUNNING {
                SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
            } else {
                0
            },
            dwWin32ExitCode: error,
            dwServiceSpecificExitCode: 0,
            dwCheckPoint: if pending { progress } else { 0 },
            dwWaitHint: if pending { 45_000 } else { 0 },
        };
        // Only the service thread reports transitions, including a single STOPPED.
        unsafe { SetServiceStatus(self.0, &status) != 0 }
    }
}

fn restore_request(units: &[u16]) -> bool {
    units
        .iter()
        .copied()
        .eq("restore-lighting".encode_utf16().chain([0]))
}

unsafe extern "system" fn service_main(argc: u32, argv: *mut *mut u16) {
    let h = unsafe { RegisterServiceCtrlHandlerExW(NAME, Some(control), null()) };
    if h.is_null() {
        return;
    }
    let reporter = Reporter(h);
    // The SCM supplies the service name and, only on explicit return to
    // ASUS, one fixed verb. The program itself accepts no command line.
    let result = std::panic::catch_unwind(|| {
        if !(1..=2).contains(&argc) || !reporter.report(SERVICE_START_PENDING, 1, 0) {
            return false;
        }
        let Some(service) = Lighting::open() else {
            return false;
        };
        if argc == 2 {
            if argv.is_null() {
                return false;
            }
            // SAFETY: SCM supplies argc pointers to terminated UTF-16 strings.
            let verb = unsafe { *argv.add(1) };
            if verb.is_null() {
                return false;
            }
            let mut units = [0; "restore-lighting".len() + 1];
            for (i, u) in units.iter_mut().enumerate() {
                *u = unsafe { *verb.add(i) };
                if *u == 0 {
                    break;
                }
            }
            return restore_request(&units)
                && service.current() == Some(SERVICE_STOPPED)
                && service.restart();
        }
        supervise(&service, &reporter)
    });
    let error = if matches!(result, Ok(true)) {
        NO_ERROR
    } else {
        ERROR_SERVICE_NOT_ACTIVE
    };
    reporter.report(SERVICE_STOPPED, 0, error);
}

struct Sc(SC_HANDLE);
impl Drop for Sc {
    fn drop(&mut self) {
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}
struct Lighting(Sc);

fn known_image(image: &str, config: bool) -> bool {
    if config {
        image
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .is_some_and(|s| s.eq_ignore_ascii_case(IMAGE))
    } else {
        image.eq_ignore_ascii_case(IMAGE)
    }
}

impl Lighting {
    fn open() -> Option<Self> {
        let manager = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) };
        if manager.is_null() {
            return None;
        }
        let manager = Sc(manager);
        let handle = unsafe {
            OpenServiceW(
                manager.0,
                windows_sys::w!("LightingService"),
                SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS | SERVICE_STOP | SERVICE_START,
            )
        };
        if handle.is_null() {
            return None;
        }
        Some(Self(Sc(handle)))
    }
    fn handle(&self) -> SC_HANDLE {
        self.0.0
    }
    fn config_ok(&self) -> bool {
        let mut buf = [0usize; 8192 / size_of::<usize>()];
        let base = buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        let mut needed = 0;
        // QueryServiceConfigW places its strings inside the caller-owned buffer.
        if unsafe { QueryServiceConfigW(self.handle(), base, 8192, &mut needed) } == 0 {
            return false;
        }
        let cfg = unsafe { &*base };
        if cfg.dwServiceType != SERVICE_WIN32_OWN_PROCESS
            || !matches!(cfg.dwStartType, SERVICE_DEMAND_START | SERVICE_AUTO_START)
        {
            return false;
        }
        let Some(offset) = (cfg.lpBinaryPathName as usize).checked_sub(base as usize) else {
            return false;
        };
        if offset >= 8192 || !offset.is_multiple_of(2) {
            return false;
        }
        let words =
            unsafe { std::slice::from_raw_parts(cfg.lpBinaryPathName, (8192 - offset) / 2) };
        let Some(end) = words.iter().position(|u| *u == 0) else {
            return false;
        };
        String::from_utf16(&words[..end]).is_ok_and(|s| known_image(&s, true))
    }
    fn state(&self) -> Option<SERVICE_STATUS_PROCESS> {
        let mut state = SERVICE_STATUS_PROCESS::default();
        let mut size = 0;
        let ok = unsafe {
            QueryServiceStatusEx(
                self.handle(),
                SC_STATUS_PROCESS_INFO,
                (&raw mut state).cast(),
                size_of_val(&state) as u32,
                &mut size,
            )
        };
        (ok != 0).then_some(state)
    }
    fn can_stop(&self) -> bool {
        if !self.config_ok() {
            return false;
        }
        let Some(state) = self.state() else {
            return false;
        };
        if state.dwCurrentState != SERVICE_RUNNING
            || state.dwControlsAccepted & SERVICE_ACCEPT_STOP == 0
            || state.dwProcessId == 0
        {
            return false;
        }
        let process =
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, state.dwProcessId) };
        if process.is_null() {
            return false;
        }
        let mut path = [0u16; 512];
        let mut len = path.len() as u32;
        let ok = unsafe {
            let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len);
            CloseHandle(process);
            ok != 0
        };
        ok && String::from_utf16(&path[..len as usize]).is_ok_and(|p| known_image(&p, false))
            && self.state().is_some_and(|s| {
                s.dwCurrentState == SERVICE_RUNNING && s.dwProcessId == state.dwProcessId
            })
    }
}

trait Target {
    fn stop(&self) -> bool;
    fn current(&self) -> Option<u32>;
    fn restart(&self) -> bool;
}
impl Target for Lighting {
    fn stop(&self) -> bool {
        if !self.can_stop() {
            return false;
        }
        let mut state = SERVICE_STATUS::default();
        // A timeout may still have delivered the request. Always restore in that case.
        unsafe {
            ControlService(self.handle(), SERVICE_CONTROL_STOP, &mut state) != 0
                || GetLastError() == ERROR_SERVICE_REQUEST_TIMEOUT
        }
    }
    fn current(&self) -> Option<u32> {
        self.state().map(|s| s.dwCurrentState)
    }
    fn restart(&self) -> bool {
        self.config_ok()
            && unsafe {
                StartServiceW(self.handle(), 0, null()) != 0
                    || GetLastError() == ERROR_SERVICE_ALREADY_RUNNING
            }
    }
}

fn expired(elapsed: Duration, silence: Duration, stop: bool) -> bool {
    stop || silence >= MAX_SILENCE || elapsed >= MAX_LEASE
}

fn with_restore(
    t: &impl Target,
    work: impl FnOnce() -> bool,
    keep: impl FnOnce() -> bool,
    restore: impl FnOnce() -> bool,
) -> bool {
    if !t.stop() {
        return false;
    }
    let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or(false);
    if ok && keep() {
        return true;
    }
    restore() && ok
}

fn supervise(t: &impl Target, reporter: &Reporter) -> bool {
    let keep = std::cell::Cell::new(false);
    with_restore(
        t,
        || {
            let deadline = Instant::now() + Duration::from_secs(15);
            while t.current() != Some(SERVICE_STOPPED) {
                if Instant::now() >= deadline {
                    return false;
                }
                thread::sleep(Duration::from_millis(150));
            }
            let start = Instant::now();
            let mut pulse = start;
            if !reporter.report(SERVICE_RUNNING, 0, 0) {
                return false;
            }
            while !expired(
                start.elapsed(),
                pulse.elapsed(),
                STOP.load(Ordering::Acquire),
            ) {
                if ALIVE.swap(false, Ordering::AcqRel) {
                    pulse = Instant::now();
                }
                if t.current() != Some(SERVICE_STOPPED) {
                    break;
                }
                if FINISH.swap(false, Ordering::AcqRel) {
                    keep.set(true);
                    break;
                }
                thread::sleep(Duration::from_millis(500));
            }
            true
        },
        || {
            keep.get()
                && !STOP.load(Ordering::Acquire)
                && t.current() == Some(SERVICE_STOPPED)
                && reporter.report(SERVICE_STOP_PENDING, 1, 0)
        },
        || {
            reporter.report(SERVICE_STOP_PENDING, 1, 0);
            let deadline = Instant::now() + Duration::from_secs(60);
            let mut next_retry = Instant::now();
            let mut tries = 0;
            let mut progress = 1u32;
            while Instant::now() < deadline {
                match t.current() {
                    Some(SERVICE_RUNNING) => return true,
                    Some(SERVICE_STOPPED) if tries < 5 && Instant::now() >= next_retry => {
                        t.restart();
                        tries += 1;
                        next_retry = Instant::now() + Duration::from_secs(3);
                    }
                    _ => (),
                }
                thread::sleep(Duration::from_millis(400));
                progress += 1;
                if progress.is_multiple_of(10) {
                    reporter.report(SERVICE_STOP_PENDING, progress, 0);
                }
            }
            false
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    struct Mock(bool);
    impl Target for Mock {
        fn stop(&self) -> bool {
            self.0
        }
        fn current(&self) -> Option<u32> {
            unreachable!()
        }
        fn restart(&self) -> bool {
            unreachable!()
        }
    }
    #[test]
    fn no_arguments_substitution_or_other_targets() {
        assert!(known_image(&format!("\"{IMAGE}\""), true));
        assert!(known_image(IMAGE, false));
        for bad in [
            format!("{IMAGE} --test"),
            format!("\"{IMAGE}\" /x"),
            r"C:\Temp\LightingService.exe".into(),
        ] {
            assert!(!known_image(&bad, true));
            assert!(!known_image(&bad, false));
        }
    }
    #[test]
    fn service_never_claims_an_unstarted_lease() {
        assert!(!with_restore(
            &Mock(false),
            || panic!(),
            || panic!(),
            || panic!()
        ));
        for result in [0, 1, 2] {
            let restored = Cell::new(false);
            let ok = with_restore(
                &Mock(true),
                || match result {
                    0 => true,
                    1 => false,
                    _ => panic!(),
                },
                || false,
                || {
                    restored.set(true);
                    true
                },
            );
            assert!(restored.get());
            assert_eq!(ok, result == 0);
        }
        assert!(!with_restore(&Mock(true), || true, || false, || false));
    }
    #[test]
    fn only_a_clean_explicit_finish_can_leave_the_leds_alone() {
        assert!(with_restore(&Mock(true), || true, || true, || panic!()));
        for fail in [false, true] {
            let restored = Cell::new(false);
            assert!(!with_restore(
                &Mock(true),
                || {
                    if fail {
                        panic!()
                    }
                    false
                },
                || true,
                || {
                    restored.set(true);
                    true
                }
            ));
            assert!(restored.get());
        }
        for verb in ["restore-lighting", "restore-lighting ", "", "other"] {
            let units = verb.encode_utf16().chain([0]).collect::<Vec<_>>();
            assert_eq!(restore_request(&units), verb == "restore-lighting");
        }
    }
    #[test]
    fn watchdog_does_not_depend_on_the_desktop() {
        let s = Duration::from_secs;
        assert!(!expired(s(10), s(3), false));
        assert!(expired(s(10), s(3), true));
        assert!(expired(s(45), s(30), false));
        assert!(expired(s(28800), s(1), false));
    }
}
