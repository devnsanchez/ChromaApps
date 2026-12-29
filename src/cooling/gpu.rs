//! NVIDIA fan control for the supervised worker only. NVML switches to manual
//! mode on the first write. Never depend on unloading the DLL to restore it.
//! https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceCommands.html
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{any::Any, ffi::c_void, ptr::null_mut};

const AUTO: u32 = 0;
const MANUAL: u32 = 1;
const MIN_DUTY: u8 = 40;
const MAX_FANS: usize = 16;
type Readback = [(u32, u32); MAX_FANS];

fn thermal_floor(temp: u32) -> u8 {
    MIN_DUTY + 3 * temp.saturating_sub(60).min(20) as u8
}

type Device = *mut c_void;
type Count = unsafe extern "C" fn(*mut u32) -> i32;
type Handle = unsafe extern "C" fn(u32, *mut Device) -> i32;
type Scalar = unsafe extern "C" fn(Device, *mut u32) -> i32;
type Range = unsafe extern "C" fn(Device, *mut u32, *mut u32) -> i32;
type Query = unsafe extern "C" fn(Device, u32, *mut u32) -> i32;
type Set = unsafe extern "C" fn(Device, u32, u32) -> i32;
type Reset = unsafe extern "C" fn(Device, u32) -> i32;

fn check(code: i32, action: &str) -> Result<()> {
    let reason = match code {
        0 => return Ok(()),
        2 => "argument refusé par le pilote",
        3 => "fonction non prise en charge par ce GPU ou ce pilote",
        4 => "droits insuffisants pour cette opération",
        9 => "pilote indisponible",
        15 => "carte inaccessible",
        _ => "erreur du pilote",
    };
    bail!("NVIDIA · {action} · {reason} (NVML {code}).")
}

struct Nvml {
    device: Device,
    count: Scalar,
    range: Range,
    temperature: Query,
    policy: Query,
    target: Query,
    set: Set,
    reset: Reset,
}

impl Nvml {
    fn open() -> Result<Self> {
        let lib = crate::telemetry::nvml().context("NVML indisponible dans le pilote NVIDIA.")?;
        // SAFETY: signatures from NVIDIA nvml.h, including unsigned fan policies.
        // The System32 module is pinned by telemetry for the process lifetime.
        unsafe {
            macro_rules! symbol {
                ($name:literal,$ty:ty) => {
                    *lib.get::<$ty>(concat!("nvmlDevice", $name, "\0").as_bytes())
                        .context(concat!("Pilote NVIDIA sans nvmlDevice", $name, "."))?
                };
            }
            let mut n = 0;
            check((symbol!("GetCount_v2", Count))(&mut n), "inventaire GPU")?;
            ensure!(n == 1, "Le contrôle exige une seule carte NVIDIA détectée.");
            let mut device = null_mut();
            check(
                (symbol!("GetHandleByIndex_v2", Handle))(0, &mut device),
                "accès au GPU",
            )?;
            ensure!(!device.is_null(), "GPU NVIDIA indisponible.");
            Ok(Self {
                device,
                count: symbol!("GetNumFans", Scalar),
                range: symbol!("GetMinMaxFanSpeed", Range),
                temperature: symbol!("GetTemperature", Query),
                policy: symbol!("GetFanControlPolicy_v2", Query),
                target: symbol!("GetTargetFanSpeed", Query),
                set: symbol!("SetFanSpeed_v2", Set),
                reset: symbol!("SetDefaultFanSpeed_v2", Reset),
            })
        }
    }

    fn query(&self, func: Query, idx: u32, label: &str) -> Result<u32> {
        let mut value = 0;
        // SAFETY: valid NVML device and output storage. Ignore values on error.
        check(unsafe { func(self.device, idx, &mut value) }, label)?;
        Ok(value)
    }
}

trait Driver {
    fn limits(&self) -> Result<(u32, u32, u32)>;
    fn temperature(&self) -> Result<u32>;
    fn policy(&self, fan: u32) -> Result<u32>;
    fn target(&self, fan: u32) -> Result<u32>;
    fn write(&mut self, fan: u32, duty: u8) -> Result<()>;
    fn automatic(&mut self, fan: u32) -> Result<()>;
}

impl Driver for Nvml {
    fn limits(&self) -> Result<(u32, u32, u32)> {
        let mut n = 0;
        let (mut min, mut max) = (0, 0);
        // SAFETY: valid handle and distinct output buffers of the requested type.
        unsafe {
            check((self.count)(self.device, &mut n), "nombre de ventilateurs")?;
            check(
                (self.range)(self.device, &mut min, &mut max),
                "limites de vitesse",
            )?;
        }
        Ok((n, min, max))
    }

    fn temperature(&self) -> Result<u32> {
        for exe in crate::lighting::processes()? {
            if matches!(
                exe.as_str(),
                "msiafterburner.exe"
                    | "fancontrol.exe"
                    | "argusmonitor.exe"
                    | "gputweak.exe"
                    | "gputweakii.exe"
                    | "gputweakiii.exe"
                    | "gpu tweak iii.exe"
                    | "precisionx_x64.exe"
                    | "precisionx1.exe"
                    | "firestorm.exe"
                    | "aorus.exe"
                    | "aorusengine.exe"
                    | "gccmain.exe"
            ) {
                bail!("Contrôle GPU suspendu. Conflit possible avec {exe}.");
            }
        }
        self.query(self.temperature, 0, "température GPU")
    }

    fn policy(&self, fan: u32) -> Result<u32> {
        self.query(self.policy, fan, "mode de régulation")
    }

    fn target(&self, fan: u32) -> Result<u32> {
        self.query(self.target, fan, "consigne du ventilateur")
    }

    fn write(&mut self, fan: u32, duty: u8) -> Result<()> {
        // SAFETY: handle from NVML, index and duty checked by Session.
        check(
            unsafe { (self.set)(self.device, fan, duty.into()) },
            "commande de vitesse",
        )
    }

    fn automatic(&mut self, fan: u32) -> Result<()> {
        // SAFETY: only fans addressed by this session are reset.
        check(
            unsafe { (self.reset)(self.device, fan) },
            "retour automatique",
        )
    }
}

struct Session<D: Driver> {
    driver: D,
    fans: u32,
    min: u8,
    pending: u32,
    unconfirmed: u32,
    last: Option<u8>,
    stopped: bool,
}

impl<D: Driver> Session<D> {
    fn start(driver: D) -> Result<(Self, u32)> {
        let (fans, min, max) = driver.limits()?;
        ensure!(
            (1..=MAX_FANS as u32).contains(&fans),
            "Nombre de ventilateurs NVIDIA non pris en charge."
        );
        ensure!(
            min <= 100 && max >= 100,
            "Plage de vitesse GPU incompatible avec la protection à 100 %."
        );
        let session = Self {
            driver,
            fans,
            min: min as u8,
            pending: 0,
            unconfirmed: 0,
            last: None,
            stopped: false,
        };
        let (temperature, _) = session.preflight()?;
        Ok((session, temperature))
    }

    fn preflight(&self) -> Result<(u32, Readback)> {
        let mut before = [(0, 0); MAX_FANS];
        for fan in 0..self.fans {
            let policy = self.driver.policy(fan)?;
            let target = self.driver.target(fan)?;
            before[fan as usize] = (policy, target);
            if let Some(duty) = self.last {
                ensure!(
                    policy == MANUAL && target == u32::from(duty),
                    "GPU · ventilateur {} · consigne non confirmée ou modifiée par un autre logiciel.",
                    fan + 1
                );
            } else {
                ensure!(
                    policy == AUTO,
                    "GPU · ventilateur {} déjà en mode manuel. Rétablis le mode automatique dans le gestionnaire actuel.",
                    fan + 1
                );
                // NVML may request over 100% in automatic mode. A manual
                // curve limited to 100% cannot reproduce that demand.
                ensure!(
                    target <= 100,
                    "Le pilote NVIDIA demande plus de 100 %. Régulation automatique conservée."
                );
            }
        }
        let temp = self.driver.temperature()?;
        ensure!((1..=125).contains(&temp), "Température GPU invalide.");
        Ok((temp, before))
    }

    fn confirm_write(&self, duty: u8, mut previous: Readback) -> Result<()> {
        // Policy and setpoint can update separately. Only wait for a value
        // still equal to the last observation, never for a competing target
        // or a return to automatic mode. No write retries.
        let expected = (MANUAL, u32::from(duty));
        for delay_ms in [0, 20, 35, 50] {
            if delay_ms != 0 {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                let temp = self.driver.temperature()?;
                ensure!(
                    (1..=125).contains(&temp) && duty >= thermal_floor(temp),
                    "Protection GPU déclenchée pendant la vérification."
                );
            }
            let mut ready = true;
            for fan in 0..self.fans {
                let old = &mut previous[fan as usize];
                let policy = self.driver.policy(fan)?;
                let target = self.driver.target(fan)?;
                ensure!(
                    (policy == old.0 || policy == expected.0)
                        && (target == old.1 || target == expected.1),
                    "GPU · ventilateur {} · mode ou consigne modifié pendant la vérification.",
                    fan + 1
                );
                *old = (policy, target);
                ready &= *old == expected;
            }
            if ready {
                return Ok(());
            }
        }
        bail!("Consigne GPU non confirmée par le pilote.")
    }

    fn update(&mut self, duty: u8) -> Result<u8> {
        ensure!(
            (MIN_DUTY..=100).contains(&duty),
            "Consigne GPU hors limites."
        );
        // Direct temperature floor independent of the selected curve, source,
        // smoothing and fixed speed. Force 100% by 80°C.
        let (temp, before) = self.preflight()?;
        let duty = duty.max(self.min).max(thermal_floor(temp));
        if self.last != Some(duty) {
            for fan in 0..self.fans {
                // A failed call may still have changed the mode.
                self.pending |= 1 << fan;
                self.driver.write(fan, duty)?;
                self.unconfirmed |= 1 << fan;
            }
            self.confirm_write(duty, before)?;
            self.unconfirmed = 0;
            self.last = Some(duty);
        }
        Ok(duty)
    }

    fn set(&mut self, duty: u8) -> Result<u8> {
        ensure!(!self.stopped, "Session GPU terminée.");
        match self.update(duty) {
            Ok(value) => Ok(value),
            Err(error) => {
                if let Err(reset) = self.restore() {
                    bail!("{error} {reset}");
                }
                Err(error)
            }
        }
    }

    fn restore(&mut self) -> Result<()> {
        self.stopped = true;
        let mut errors = Vec::new();
        for fan in 0..self.fans {
            if self.pending & (1 << fan) == 0 {
                continue;
            }
            // A failed return on one fan must not skip the others. Recheck
            // automatic policy even if a reset request lost its reply.
            // After a successful write without a confirmed readback, an
            // apparent AUTO value may still predate that write.
            let uncertain = self.unconfirmed & (1 << fan) != 0;
            if uncertain || self.driver.policy(fan).ok() != Some(AUTO) {
                let result = self.driver.automatic(fan);
                if self.driver.policy(fan).ok() != Some(AUTO) || (uncertain && result.is_err()) {
                    let why = result.err().map(|e| e.to_string()).unwrap_or_default();
                    errors.push(format!("ventilateur {} {why}", fan + 1));
                    continue;
                }
            }
            self.unconfirmed &= !(1 << fan);
            self.pending &= !(1 << fan);
        }
        ensure!(
            errors.is_empty(),
            "GPU · retour automatique non confirmé pour {}. Vérifie la ventilation NVIDIA.",
            errors.join(", ")
        );
        Ok(())
    }
}

impl<D: Driver> Drop for Session<D> {
    fn drop(&mut self) {
        if self.pending != 0 {
            let _ = self.restore();
        }
    }
}

/// Read-only readiness. The existence of symbols never proves write access.
pub(crate) fn probe() -> Result<Value> {
    let (session, temperature) = Session::start(Nvml::open()?)?;
    Ok(json!({
        "fans":session.fans, "min":session.min.max(MIN_DUTY), "max":100,
        "driver_min":session.min, "temperature":temperature, "automatic":true,
        "write_verified":false
    }))
}

pub(crate) struct Gpu {
    // Drop the session before releasing the thread-owned Windows mutex.
    session: Session<Nvml>,
    _lock: Box<dyn Any>,
}

impl Gpu {
    pub(crate) fn open() -> Result<Self> {
        let lock = crate::lighting::device_lock("NvidiaGPU")?;
        let (session, _) = Session::start(Nvml::open()?)?;
        Ok(Self {
            session,
            _lock: Box::new(lock),
        })
    }

    pub(crate) fn set(&mut self, duty: u8) -> Result<u8> {
        self.session.set(duty)
    }

    pub(crate) fn restore(&mut self) -> Result<()> {
        self.session.restore()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, collections::VecDeque, rc::Rc};

    type Changes = Rc<RefCell<Vec<(u32, Option<u8>)>>>;

    #[derive(Default)]
    struct Mock {
        modes: [u32; 2],
        targets: [u32; 2],
        changes: Changes,
        temp: u32,
        fail_second: bool,
        refuse_default: Option<u32>,
        ignore_target: bool,
        second_reads: RefCell<VecDeque<(u32, u32)>>,
    }

    impl Mock {
        fn idle() -> Self {
            Self {
                temp: 48,
                ..Self::default()
            }
        }
    }

    impl Driver for Mock {
        fn limits(&self) -> Result<(u32, u32, u32)> {
            Ok((2, 45, 100))
        }
        fn temperature(&self) -> Result<u32> {
            Ok(self.temp)
        }
        fn policy(&self, fan: u32) -> Result<u32> {
            if fan == 1
                && self.modes[1] == MANUAL
                && let Some(&(mode, _)) = self.second_reads.borrow().front()
            {
                return Ok(mode);
            }
            Ok(self.modes[fan as usize])
        }
        fn target(&self, fan: u32) -> Result<u32> {
            if fan == 1
                && self.modes[1] == MANUAL
                && let Some((_, target)) = self.second_reads.borrow_mut().pop_front()
            {
                return Ok(target);
            }
            Ok(self.targets[fan as usize])
        }
        fn write(&mut self, fan: u32, duty: u8) -> Result<()> {
            self.changes.borrow_mut().push((fan, Some(duty)));
            self.modes[fan as usize] = MANUAL;
            if !self.ignore_target {
                self.targets[fan as usize] = duty.into();
            }
            ensure!(!self.fail_second || fan != 1, "réponse perdue");
            Ok(())
        }
        fn automatic(&mut self, fan: u32) -> Result<()> {
            self.changes.borrow_mut().push((fan, None));
            ensure!(self.refuse_default != Some(fan), "retour refusé");
            self.modes[fan as usize] = AUTO;
            Ok(())
        }
    }

    #[test]
    fn preflight_never_writes_or_steals_manual_fans() {
        let mut mock = Mock::idle();
        let events = mock.changes.clone();
        mock.modes[1] = MANUAL;
        assert!(Session::start(mock).is_err());
        assert!(events.borrow().is_empty());
        let mut boosted = Mock::idle();
        boosted.targets[0] = 105;
        assert!(Session::start(boosted).is_err());
        let (mut session, temp) = Session::start(Mock::idle()).unwrap();
        assert_eq!(temp, 48);
        assert!(session.set(39).is_err());
        assert!(session.driver.changes.borrow().is_empty());
    }

    #[test]
    fn limits_and_temperature_override_fixed_duty_and_drop_restores() {
        let (mut session, _) = Session::start(Mock::idle()).unwrap();
        let events = session.driver.changes.clone();
        assert_eq!(session.set(40).unwrap(), 45);
        assert_eq!(session.set(40).unwrap(), 45);
        assert_eq!(events.borrow().len(), 2);
        session.driver.temp = 70;
        assert_eq!(session.set(40).unwrap(), 70);
        session.driver.temp = 80;
        assert_eq!(session.set(40).unwrap(), 100);
        drop(session);
        assert!(events.borrow().ends_with(&[(0, None), (1, None)]));
    }

    #[test]
    fn delayed_mode_and_target_are_rechecked_without_rewriting() {
        let mut mock = Mock::idle();
        mock.targets[1] = 30;
        mock.second_reads
            .get_mut()
            .extend([(AUTO, 30), (MANUAL, 30)]);
        let (mut session, _) = Session::start(mock).unwrap();
        assert_eq!(session.set(75).unwrap(), 75);
        assert_eq!(session.driver.changes.borrow().len(), 2);
        session.restore().unwrap();
        assert_eq!(session.driver.modes, [AUTO, AUTO]);
    }

    #[test]
    fn delayed_confirmation_never_accepts_a_conflict_or_stale_automatic_mode() {
        for sequence in [
            vec![(MANUAL, 64), (MANUAL, 75)],
            vec![(MANUAL, 30), (AUTO, 30), (MANUAL, 75)],
            vec![(AUTO, 30); 5],
        ] {
            let mut mock = Mock::idle();
            mock.targets[1] = 30;
            *mock.second_reads.get_mut() = sequence.into();
            let (mut session, _) = Session::start(mock).unwrap();
            assert!(session.set(75).is_err());
            assert_eq!(session.driver.modes, [AUTO, AUTO]);
            assert_eq!(session.driver.changes.borrow().len(), 4);
            assert_eq!(session.driver.second_reads.borrow().len(), 1);
        }
    }

    #[test]
    fn ambiguous_write_failure_resets_both_and_ends_session() {
        let (mut session, _) = Session::start(Mock::idle()).unwrap();
        session.driver.fail_second = true;
        assert!(session.set(60).is_err());
        assert_eq!(session.driver.modes, [AUTO, AUTO]);
        assert!(session.set(80).is_err());
        session.restore().unwrap();
        assert_eq!(session.driver.changes.borrow().len(), 4);
    }

    #[test]
    fn mismatch_or_sensor_loss_always_ends_control() {
        for fault in 0..3 {
            let (mut session, _) = Session::start(Mock::idle()).unwrap();
            session.set(60).unwrap();
            match fault {
                0 => session.driver.ignore_target = true,
                1 => session.driver.temp = 0,
                _ => session.driver.targets[1] = 62,
            }
            assert!(session.set(80).is_err());
            assert_eq!(session.driver.modes, [AUTO, AUTO]);
        }
    }

    #[test]
    fn retries_only_unrestored_fans_and_reports_permission_errors() {
        let (mut session, _) = Session::start(Mock::idle()).unwrap();
        session.set(60).unwrap();
        session.driver.refuse_default = Some(0);
        assert!(session.restore().is_err());
        assert_eq!(session.driver.modes, [MANUAL, AUTO]);
        session.driver.refuse_default = None;
        session.restore().unwrap();
        assert_eq!(session.driver.modes, [AUTO, AUTO]);
        assert_eq!(session.driver.changes.borrow().len(), 5);
        assert!(
            check(4, "test")
                .unwrap_err()
                .to_string()
                .contains("droits insuffisants")
        );
    }
}
