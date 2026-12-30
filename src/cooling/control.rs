//! Thermal controller. One thread owns all COM objects and NVML handles.
//! Only private, typed messages cross the anonymous pipes. No WebView data
//! enters the sensor path. Dropping the owner breaks the connection.
use super::{Channel, Profile, Source, asus, firmware, gpu, preview};
use crate::telemetry::{self, GpuRead};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

mod link;
pub(super) use link::{command, monitor, refresh};
pub use link::{connected, controlling, diagnose, diagnostic_helper, helper, shutdown};
pub(crate) use link::{launch_lease, session_elevated};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Request {
    Check,
    Tick,
    Apply(Profile),
    Restore(Channel),
    Stop,
}
fn board(c: Channel) -> bool {
    matches!(
        c,
        Channel::Cpu | Channel::Aio | Channel::Cha1 | Channel::Cha2 | Channel::Cha3
    )
}
pub(super) fn target(c: Channel) -> Result<()> {
    ensure!(
        board(c) || c == Channel::Gpu,
        "Les deux courbes du Kraken se programment ensemble."
    );
    Ok(())
}

pub(super) fn inspect(r: Result<Value>) -> Value {
    match r {
        Ok(mut v) => {
            v["available"] = json!(true);
            v
        }
        Err(e) => json!({"available":false,"message":format!("{e:#}")}),
    }
}
pub(super) fn check() -> Value {
    Provider::detect().check()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Provider {
    Direct,
    Service,
}
impl Provider {
    pub(super) fn detect() -> Self {
        // A stopped or uninstalled service leaves the controller to firmware.
        // Unknown/transitioning SCM state must not authorize a direct write.
        Self::choose(firmware::supported(), asus::service_running())
    }
    fn choose(recognised: bool, service: Result<bool>) -> Self {
        if recognised && matches!(service, Ok(false)) {
            Self::Direct
        } else {
            Self::Service
        }
    }
    fn check(self) -> Value {
        let direct = if firmware::supported() && firmware::elevated() {
            firmware::probe()
        } else {
            json!({"readable":false,"verified":false,"channels":[],"message":"La lecture directe requiert la B550-F et les droits Windows du moteur de refroidissement."})
        };
        let mut board = match self {
            Self::Service => inspect(asus::probe()),
            Self::Direct => {
                let mut board = direct.clone();
                if let Err(e) = firmware::available() {
                    board["channels"] = json!([]);
                    board["message"] = json!(format!("{e:#}"));
                } else if board["readable"] != true {
                    board["channels"] = json!([]);
                }
                board
            }
        };
        board["provider"] = json!(if self == Self::Direct { "acpi" } else { "asus" });
        board["available"] = json!(board["channels"].as_array().is_some_and(|v| !v.is_empty()));
        board["direct"] = direct;
        json!({"asus":board,"gpu":inspect(gpu::probe()),"kraken":inspect(super::kraken::probe())})
    }
}

pub(super) trait Motor {
    fn set(&mut self, duty: u8) -> Result<u8>;
    fn restore(&mut self) -> Result<()>;
}
impl Motor for gpu::Gpu {
    fn set(&mut self, duty: u8) -> Result<u8> {
        self.set(duty)
    }
    fn restore(&mut self) -> Result<()> {
        self.restore()
    }
}
impl Motor for asus::Asus {
    fn set(&mut self, duty: u8) -> Result<u8> {
        self.set(duty)
    }
    fn restore(&mut self) -> Result<()> {
        self.restore()
    }
}
struct Active {
    profile: Profile,
    motor: Box<dyn Motor>,
    state: Value,
    at: Instant,
    duty: Option<u8>,
}
fn demand(
    profile: &Profile,
    sample: &Value,
    state: &Value,
    elapsed: Duration,
) -> Result<(u8, Value)> {
    target(profile.channel)?;
    profile.validate()?;
    ensure!(
        elapsed <= Duration::from_secs(10),
        "Suivi thermique interrompu."
    );
    let mut readings = sample.clone();
    readings["age_ms"] = json!(0);
    let status = preview(
        &json!({"sample":readings,"state":state,"seconds":elapsed.as_secs_f64()}),
        profile,
        false,
    )?;
    let mut duty = status["duty"]
        .as_f64()
        .context("Mesure requise absente ou incohérente. Régulation suspendue.")?
        as u8;
    if board(profile.channel) {
        let temp = sample["cpu_temp"]
            .as_f64()
            .filter(|v| (1.0..=125.).contains(v))
            .context("Une température CPU valide est nécessaire à la protection ASUS.")?;
        // Never allow a fixed value or a delayed response to defeat the
        // motherboard limit, even if the selected source is the GPU.
        duty = duty.max(if temp >= 70.0 { 100 } else { 60 });
    }
    ensure!(
        (profile.channel.floor()..=100).contains(&duty),
        "Demande hors limites."
    );
    Ok((duty, status["state"].clone()))
}
impl Active {
    fn update(&mut self, sample: &Value) -> Result<()> {
        let (next, state) = demand(&self.profile, sample, &self.state, self.at.elapsed())?;
        let actual = self.motor.set(next)?;
        ensure!(
            actual >= self.profile.channel.floor() && actual <= 100,
            "Retour matériel hors limites."
        );
        self.duty = Some(actual);
        self.at = Instant::now();
        self.state = state;
        Ok(())
    }
}
#[derive(Default)]
struct Engine {
    slots: Vec<Active>,
    warnings: Vec<String>,
    provider: Option<Provider>,
}
impl Engine {
    fn stop(&mut self, channel: Channel) -> Result<()> {
        let idx = self
            .slots
            .iter()
            .position(|v| v.profile.channel == channel)
            .context("Ce canal n’est pas piloté par Chroma.")?;
        let mut slot = self.slots.remove(idx);
        slot.motor
            .restore()
            .context("Retour à la régulation précédente non confirmé.")
    }
    fn stop_all(&mut self) -> Result<()> {
        let errors = self
            .slots
            .drain(..)
            .filter_map(|mut v| {
                v.motor
                    .restore()
                    .err()
                    .map(|e| format!("{:?} · {e:#}", v.profile.channel))
            })
            .collect::<Vec<_>>();
        ensure!(
            errors.is_empty(),
            "Restauration à vérifier. {}",
            errors.join(" / ")
        );
        Ok(())
    }
    fn set_profile(
        &mut self,
        profile: Profile,
        sample: &Value,
        open: impl FnOnce(Channel) -> Result<Box<dyn Motor>>,
    ) -> Result<()> {
        demand(&profile, sample, &Value::Null, Duration::ZERO)?;
        let channel = profile.channel;
        let slot =
            if let Some(current) = self.slots.iter_mut().find(|s| s.profile.channel == channel) {
                current.profile = profile;
                current.state = Value::Null;
                current.at = Instant::now();
                current
            } else {
                let motor = open(channel)?;
                self.slots.push(Active {
                    motor,
                    profile,
                    state: Value::Null,
                    at: Instant::now(),
                    duty: None,
                });
                self.slots.last_mut().unwrap()
            };
        if let Err(e) = slot.update(sample) {
            if let Err(recovery) = self.stop(channel) {
                bail!("{e:#} {recovery:#}");
            }
            bail!("{e:#} Retour à la régulation précédente demandé.");
        }
        Ok(())
    }
    fn tick(&mut self, sample: &Value) {
        self.tick_except(sample, None);
    }
    fn tick_except(&mut self, sample: &Value, skip: Option<Channel>) {
        let mut issues = Vec::new();
        for v in &mut self.slots {
            if Some(v.profile.channel) == skip {
                continue;
            }
            if let Err(e) = v.update(sample) {
                issues.push((v.profile.channel, e));
            }
        }
        for (c, e) in issues {
            let msg = match self.stop(c) {
                Ok(()) => "Régulation précédente rétablie.".to_string(),
                Err(error) => format!("{error:#}"),
            };
            self.warnings.push(format!("{c:?} · {e:#} {msg}"));
        }
    }
    fn handle(&mut self, request: Request) -> Value {
        let mut sample = json!({});
        if matches!(request, Request::Check) && !self.slots.iter().any(|v| board(v.profile.channel))
        {
            self.provider = Some(Provider::detect());
        }
        let provider = self.provider;
        // Never delay an explicit release for a sensor read.
        if !matches!(request, Request::Restore(_) | Request::Stop) {
            let started = Instant::now();
            if let Some(provider) = provider {
                super::read_board(&mut sample, provider);
            }
            if self
                .slots
                .iter()
                .any(|v| v.profile.source == Source::Liquid)
                || matches!(&request, Request::Apply(p) if p.source==Source::Liquid)
            {
                sample["liquid_temp"] = telemetry::liquid_for_control();
            }
            // The desktop takes its own full sample. Every tick still needs
            // a fresh, independent GPU temperature for overheat protection.
            let read = if matches!(request, Request::Tick) {
                GpuRead::Temperature
            } else {
                GpuRead::Full
            };
            telemetry::gpu(&mut sample, read);
            if started.elapsed() >= Duration::from_secs(5) {
                sample = json!({});
            }
        }
        let mut capabilities = Value::Null;
        let result = match request {
            Request::Check => {
                capabilities = provider.expect("initialised on Check").check();
                Ok(())
            }
            Request::Tick => {
                self.tick(&sample);
                Ok(())
            }
            Request::Apply(profile) => {
                self.warnings.clear();
                // A stream of edits must not starve the other controllers.
                self.tick_except(&sample, Some(profile.channel));
                self.set_profile(profile, &sample, |channel| {
                    if channel == Channel::Gpu {
                        Ok(Box::new(gpu::Gpu::open()?))
                    } else {
                        match provider
                            .context("Vérifie les accès avant de régler la ventilation.")?
                        {
                            Provider::Direct => firmware::open(channel),
                            Provider::Service => Ok(Box::new(asus::Asus::open(channel)?)),
                        }
                    }
                })
            }
            Request::Restore(c) => self.stop(c),
            Request::Stop => self.stop_all(),
        };
        let active = self
            .slots
            .iter()
            .map(|v| json!({"channel":v.profile.channel,"duty":v.duty,"profile":v.profile}))
            .collect::<Vec<_>>();
        json!({"active":active,"sample":sample,"check":capabilities,
            "warnings":self.warnings,"error":result.err().map(|e|format!("{e:#}"))})
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.stop_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};
    #[test]
    fn direct_requires_the_exact_board_and_positive_evidence_of_service_inactivity() {
        assert_eq!(Provider::choose(true, Ok(false)), Provider::Direct);
        assert_eq!(Provider::choose(true, Ok(true)), Provider::Service);
        assert_eq!(Provider::choose(false, Ok(false)), Provider::Service);
        assert_eq!(
            Provider::choose(true, Err(anyhow::anyhow!("unknown"))),
            Provider::Service
        );
    }
    struct Fake(Rc<RefCell<Vec<u8>>>, bool);
    impl Motor for Fake {
        fn set(&mut self, duty: u8) -> Result<u8> {
            self.0.borrow_mut().push(duty);
            ensure!(!self.1, "échec de test");
            Ok(duty)
        }
        fn restore(&mut self) -> Result<()> {
            self.0.borrow_mut().push(0);
            Ok(())
        }
    }
    #[test]
    fn separate_channels_recover_on_loss_of_sensor_and_owner() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut engine = Engine::default();
        for c in [Channel::Cha2, Channel::Gpu] {
            let p = Profile::preset(c, c.default_source(), "quiet").unwrap();
            engine
                .set_profile(p, &json!({"cpu_temp":36,"gpu_temp":32}), |_| {
                    Ok(Box::new(Fake(log.clone(), false)))
                })
                .unwrap();
        }
        assert_eq!(*log.borrow(), [60, 40]);
        engine.tick(&json!({"gpu_temp":35}));
        assert_eq!(engine.slots.len(), 1);
        assert_eq!(engine.slots[0].profile.channel, Channel::Gpu);
        assert_eq!(engine.warnings.len(), 1);
        drop(engine);
        assert_eq!(*log.borrow(), [60, 40, 40, 0, 0]);
    }
    #[test]
    fn gpu_overheat_protects_cpu_profile_with_temperature_only() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut engine = Engine::default();
        let p = Profile::preset(Channel::Cha1, Source::Cpu, "quiet").unwrap();
        engine
            .set_profile(p, &json!({"cpu_temp":36,"gpu_temp":32}), |_| {
                Ok(Box::new(Fake(log.clone(), false)))
            })
            .unwrap();
        engine.tick(&json!({"cpu_temp":36,"gpu_temp":85}));
        assert_eq!(*log.borrow(), [60, 100]);
    }
    #[test]
    fn verify_before_open_and_restore_on_first_failure() {
        let mut engine = Engine::default();
        let log = Rc::new(RefCell::new(Vec::new()));
        let p = Profile::preset(Channel::Cha1, Source::Gpu, "quiet").unwrap();
        assert!(
            engine
                .set_profile(p.clone(), &json!({"gpu_temp":35}), |_| panic!())
                .is_err()
        );
        assert!(
            engine
                .set_profile(p, &json!({"cpu_temp":70,"gpu_temp":35}), |_| Ok(Box::new(
                    Fake(log.clone(), true)
                )))
                .is_err()
        );
        assert!(engine.slots.is_empty());
        assert_eq!(*log.borrow(), [100, 0]);
    }
    #[test]
    fn refuses_kraken_and_stale_ticks() {
        let p = Profile::preset(Channel::KrakenPump, Source::Liquid, "quiet").unwrap();
        assert!(demand(&p, &json!({"liquid_temp":30}), &Value::Null, Duration::ZERO).is_err());
        let p = Profile::preset(Channel::Gpu, Source::Gpu, "quiet").unwrap();
        assert!(
            demand(
                &p,
                &json!({"gpu_temp":30}),
                &Value::Null,
                Duration::from_secs(11)
            )
            .is_err()
        );
    }
}
