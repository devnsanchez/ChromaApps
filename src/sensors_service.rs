//! Demand-start, read-only motherboard telemetry. The SCM supplies a pulse,
//! never a device, register, file name, account or command to execute.
#![windows_subsystem = "windows"]

use serde_json::{Value, json};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::{Condvar, Mutex},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{Services::*, SystemInformation::GetTickCount64},
};
use winreg::{
    RegKey,
    enums::{HKEY_LOCAL_MACHINE, KEY_CREATE_SUB_KEY, KEY_SET_VALUE, REG_OPTION_VOLATILE},
};

const NAME: *const u16 = windows_sys::w!("RustCoreChromaSensors");
const SERVICE_KEY: &str = r"SYSTEM\CurrentControlSet\Services\RustCoreChromaSensors";
const PULSE: u32 = 128;
const IDLE: Duration = Duration::from_secs(20);
const MIN_INTERVAL: Duration = Duration::from_secs(1);

// None is terminal. Only startup can create a session. The handler and the
// idle timeout use the same lock so an accepted pulse cannot race expiry.
static SESSION: Mutex<Option<Demand>> = Mutex::new(None);
static WAKE: Condvar = Condvar::new();

struct Demand {
    last_request: Instant,
    last_start: Option<Instant>,
    pending: bool,
}

#[derive(Debug, PartialEq)]
enum Step {
    Read,
    Wait(Duration),
    Expire,
}

impl Demand {
    fn new(now: Instant) -> Self {
        Self {
            last_request: now,
            last_start: None,
            pending: true,
        }
    }

    fn pulse(&mut self, now: Instant) {
        self.last_request = now;
        self.pending = true;
    }

    fn step(&mut self, now: Instant) -> Step {
        let left = IDLE.saturating_sub(now.saturating_duration_since(self.last_request));
        if left.is_zero() {
            return Step::Expire;
        }
        if !self.pending {
            return Step::Wait(left);
        }
        if let Some(start) = self.last_start {
            let delay = MIN_INTERVAL.saturating_sub(now.saturating_duration_since(start));
            if !delay.is_zero() {
                return Step::Wait(delay.min(left));
            }
        }
        self.last_start = Some(now);
        self.pending = false;
        Step::Read
    }
}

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
    // SAFETY: the terminated table lives until the dispatcher returns.
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
}

unsafe extern "system" fn control(code: u32, _: u32, _: *mut c_void, _: *mut c_void) -> u32 {
    // Never wait on ACPI or registry I/O in the SCM dispatch thread.
    let Ok(mut session) = SESSION.lock() else {
        return ERROR_SERVICE_NOT_ACTIVE;
    };
    match code {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => *session = None,
        PULSE => match session.as_mut() {
            Some(request) => request.pulse(Instant::now()),
            None => return ERROR_SERVICE_NOT_ACTIVE,
        },
        SERVICE_CONTROL_INTERROGATE => return NO_ERROR,
        _ => return ERROR_CALL_NOT_IMPLEMENTED,
    }
    WAKE.notify_one();
    NO_ERROR
}

fn await_request() -> bool {
    let Ok(mut session) = SESSION.lock() else {
        return false;
    };
    while let Some(request) = session.as_mut() {
        match request.step(Instant::now()) {
            Step::Read => return true,
            Step::Expire => {
                *session = None;
                break;
            }
            Step::Wait(delay) => {
                let Ok((guard, _)) = WAKE.wait_timeout(session, delay) else {
                    return false;
                };
                session = guard;
            }
        }
    }
    false
}

fn report(handle: SERVICE_STATUS_HANDLE, state: u32, error: u32) -> bool {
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
        dwCheckPoint: u32::from(pending),
        dwWaitHint: if pending { 5_000 } else { 0 },
    };
    // SAFETY: the registered service thread owns the status handle and
    // reports STOPPED exactly once, after all resources have been released.
    unsafe { SetServiceStatus(handle, &status) != 0 }
}

fn serve(handle: SERVICE_STATUS_HANDLE) -> std::io::Result<()> {
    // The existing SCM key is protected by Windows. Inherit its access
    // controls for the volatile subkey. Never create a missing parent.
    let service = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(SERVICE_KEY, KEY_CREATE_SUB_KEY)?;
    let (readings, _) =
        service.create_subkey_with_options_flags("Readings", REG_OPTION_VOLATILE, KEY_SET_VALUE)?;
    drop(service);
    if !report(handle, SERVICE_RUNNING, NO_ERROR) {
        return Err(std::io::Error::last_os_error());
    }
    while await_request() {
        // SAFETY: uptime is independent of wall-clock changes, including
        // between this process and the reader. Measure age from acquisition.
        let tick_ms = unsafe { GetTickCount64() };
        let sample = chroma::cooling::sensor_service_sample().unwrap_or(Value::Null);
        if !SESSION.lock().is_ok_and(|session| session.is_some()) {
            break;
        }
        // One REG_SZ replacement, including an explicit null on read failure.
        let record = json!({"pid":std::process::id(), "tick_ms":tick_ms, "sample":sample});
        readings.set_value("Sample", &record.to_string())?;
    }
    report(handle, SERVICE_STOP_PENDING, NO_ERROR);
    Ok(())
}

unsafe extern "system" fn service_main(argc: u32, _: *mut *mut u16) {
    // SAFETY: static service name and handler, no borrowed context.
    let handle = unsafe { RegisterServiceCtrlHandlerExW(NAME, Some(control), null()) };
    if handle.is_null() {
        return;
    }
    let result = std::panic::catch_unwind(|| {
        // SCM passes its own name only. Never inspect additional arguments.
        if argc != 1 || !report(handle, SERVICE_START_PENDING, NO_ERROR) {
            return false;
        }
        let Ok(mut session) = SESSION.lock() else {
            return false;
        };
        *session = Some(Demand::new(Instant::now()));
        drop(session);
        serve(handle).is_ok()
    });
    if let Ok(mut session) = SESSION.lock() {
        *session = None;
    }
    let error = if matches!(result, Ok(true)) {
        NO_ERROR
    } else {
        ERROR_SERVICE_NOT_ACTIVE
    };
    report(handle, SERVICE_STOPPED, error);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_never_polls_without_consent_to_a_new_reading() {
        let start = Instant::now();
        let mut demand = Demand::new(start);
        assert_eq!(demand.step(start), Step::Read);
        assert_eq!(demand.step(start), Step::Wait(IDLE));
        assert_eq!(demand.step(start + IDLE), Step::Expire);
    }

    #[test]
    fn coalesces_bursts_and_expires_from_the_last_pulse() {
        let start = Instant::now();
        let mut demand = Demand::new(start);
        assert_eq!(demand.step(start), Step::Read);
        for ms in [1, 200, 999] {
            let now = start + Duration::from_millis(ms);
            demand.pulse(now);
            assert_eq!(
                demand.step(now),
                Step::Wait(Duration::from_millis(1000 - ms))
            );
        }
        assert_eq!(demand.step(start + MIN_INTERVAL), Step::Read);
        assert_eq!(
            demand.step(start + IDLE),
            Step::Wait(Duration::from_millis(999))
        );
        assert_eq!(
            demand.step(start + IDLE + Duration::from_millis(999)),
            Step::Expire
        );
    }
}
