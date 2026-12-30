//! Profiling and simulation share validation with the opt-in controller.
//! Untrusted profiles, CLI actions and the editor all pass through validate().
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod asus;
mod control;
mod firmware;
mod gpu;
mod kraken;
pub(crate) mod sensors;
pub use control::{connected, controlling, diagnose, diagnostic_helper, helper, shutdown};
pub(crate) use control::{launch_lease, session_elevated};
pub(crate) fn monitor(sample: &mut Value) {
    control::monitor(sample);
}

const STALE_MS: u64 = 10_000;
type Curve = Vec<[u8; 2]>;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
enum Source {
    Liquid,
    Cpu,
    Gpu,
    Max,
}

impl Source {
    fn limit(self) -> u8 {
        match self {
            Self::Liquid => 50,
            Self::Cpu | Self::Gpu | Self::Max => 85,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Liquid => "Liquide",
            Self::Cpu => "CPU",
            Self::Gpu => "GPU",
            Self::Max => "CPU et GPU",
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Channel {
    KrakenPump,
    KrakenFan,
    Cha1,
    Cha2,
    Cha3,
    Cpu,
    Aio,
    Gpu,
}

impl Channel {
    fn default_source(self) -> Source {
        match self {
            Self::KrakenPump | Self::KrakenFan => Source::Liquid,
            Self::Cha1 | Self::Cha2 | Self::Cha3 => Source::Max,
            Self::Cpu | Self::Aio => Source::Cpu,
            Self::Gpu => Source::Gpu,
        }
    }

    // Conservative editor limits, not a calibration of the installed fans.
    fn floor(self) -> u8 {
        match self {
            Self::KrakenPump => 65,
            Self::KrakenFan => 30,
            Self::Aio => 100,
            _ => 40,
        }
    }

    fn requirements(self) -> &'static str {
        match self {
            Self::KrakenPump | Self::KrakenFan => {
                "Courbes sur liquide, sans filtrage logiciel. Les deux canaux sont programmés ensemble."
            }
            Self::Gpu => {
                "Commande des ventilateurs NVIDIA en groupe. Retour au pilote en fin de session."
            }
            Self::Aio => "Pour la prise AIO_PUMP, seule une consigne à 100 % est autorisée.",
            _ => {
                "Sonde CPU et courbe vérifiée requises. Minimum 60 %, puis 100 % dès 70 °C sur le CPU."
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    channel: Channel,
    source: Source,
    points: Curve,
    #[serde(default)]
    gpu_points: Curve,
    fixed: Option<u8>,
    smoothing: u8,
    hysteresis: u8,
    rise: u8,
    fall: u8,
}

impl Profile {
    fn preset(channel: Channel, source: Source, name: &str) -> Result<Self> {
        // ASUS will clamp lower commands to 60 %. Keep the three presets
        // distinct even at idle, without invalidating older saved curves.
        let board = matches!(
            channel,
            Channel::Cha1 | Channel::Cha2 | Channel::Cha3 | Channel::Cpu
        );
        let duties = match name {
            "quiet" if board => [60, 60, 62, 70, 85, 100],
            "balanced" if board => [65, 68, 72, 81, 93, 100],
            "performance" if board => [75, 78, 84, 92, 98, 100],
            "quiet" => [30, 35, 44, 60, 80, 100],
            "balanced" => [35, 43, 55, 74, 90, 100],
            "performance" => [50, 62, 75, 88, 98, 100],
            _ => bail!("Modèle de courbe inconnu."),
        };
        let temperatures = match source {
            Source::Liquid => [20, 27, 33, 38, 44, 50],
            _ => [20, 35, 50, 65, 75, 85],
        };
        let mut points = Curve::new();
        for (t, duty) in temperatures.into_iter().zip(duties) {
            let duty = if channel == Channel::KrakenPump {
                50 + duty / 2
            } else {
                duty
            };
            points.push([t, duty.max(channel.floor())]);
        }
        let gpu_points = if source == Source::Max {
            let mut other = points.clone();
            for [temp, _] in &mut other[1..5] {
                *temp -= 5;
            }
            other
        } else {
            Vec::new()
        };
        let hardware_candidate =
            matches!(channel, Channel::KrakenFan | Channel::KrakenPump) && source == Source::Liquid;
        Ok(Self {
            channel,
            source,
            points,
            gpu_points,
            fixed: None,
            smoothing: if hardware_candidate { 0 } else { 2 },
            hysteresis: if hardware_candidate { 0 } else { 3 },
            rise: 0,
            fall: if hardware_candidate { 0 } else { 6 },
        })
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.smoothing <= 30 && self.hysteresis <= 10 && self.rise <= 5 && self.fall <= 60,
            "Filtrage hors limites."
        );
        let safe = self.channel.floor()..=100;
        if let Some(percent) = self.fixed {
            ensure!(safe.contains(&percent), "Consigne fixe hors limites.");
        }
        let validate_curve = |curve: &Curve| -> Result<()> {
            ensure!(
                (2..=16).contains(&curve.len()),
                "Il faut entre 2 et 16 points."
            );
            ensure!(
                curve[0][0] == 20 && curve.last() == Some(&[self.source.limit(), 100]),
                "La courbe doit partir de 20 °C et finir à 100 % au seuil de protection."
            );
            ensure!(
                curve.iter().all(|[_, duty]| safe.contains(duty)),
                "Pourcentage hors limites pour ce canal."
            );
            ensure!(
                curve
                    .windows(2)
                    .all(|p| p[0][0] < p[1][0] && p[0][1] <= p[1][1]),
                "Les températures doivent être croissantes et les vitesses ne peuvent pas diminuer."
            );
            Ok(())
        };
        validate_curve(&self.points)?;
        if self.source == Source::Max {
            validate_curve(&self.gpu_points)?;
        } else {
            ensure!(self.gpu_points.is_empty(), "Deuxième courbe inattendue.");
        }
        Ok(())
    }

    fn duty(&self, curve: &Curve, temp: f64) -> f64 {
        if temp >= f64::from(self.source.limit()) {
            return 100.;
        }
        if let Some(fixed) = self.fixed {
            return f64::from(fixed);
        }
        if temp <= f64::from(curve[0][0]) {
            return f64::from(curve[0][1]);
        }
        for segment in curve.windows(2) {
            let [[x0, y0], [x1, y1]] = [segment[0], segment[1]];
            if temp <= f64::from(x1) {
                return f64::from(y0)
                    + f64::from(y1 - y0) * (temp - f64::from(x0)) / f64::from(x1 - x0);
            }
        }
        100.
    }

    fn onboard_candidate(&self) -> bool {
        matches!(self.channel, Channel::KrakenPump | Channel::KrakenFan)
            && self.source == Source::Liquid
            && self.smoothing == 0
            && self.hysteresis == 0
            && self.rise == 0
            && self.fall == 0
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Sample {
    cpu_temp: Option<f64>,
    gpu_temp: Option<f64>,
    liquid_temp: Option<f64>,
    pump_rpm: Option<f64>,
    fan_rpm: Option<f64>,
    age_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Fault {
    Missing,
    Stale,
    Usb,
    LowRpm,
    Write,
    Hot,
    Crash,
}

impl Fault {
    fn message(self) -> &'static str {
        match self {
            Self::Missing => "Sonde absente ou valeur incohérente",
            Self::Stale => "Mesure périmée ou non datée",
            Self::Usb => "Connexion USB perdue",
            Self::LowRpm => "Vitesse de rotation anormalement basse",
            Self::Write => "Échec de la commande",
            Self::Hot => "Seuil de protection atteint",
            Self::Crash => "Arrêt brutal du moteur simulé",
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Memory {
    filtered: f64,
    output: f64,
    pending: f64,
    rising: bool,
}

fn filter(profile: &Profile, request: f64, state: Option<Memory>, seconds: f64) -> Memory {
    let Some(mut s) = state else {
        return Memory {
            filtered: request,
            output: request,
            pending: 0.,
            rising: false,
        };
    };
    let alpha = if profile.smoothing == 0 {
        1.
    } else {
        1. - (-seconds / f64::from(profile.smoothing)).exp()
    };
    s.filtered += (request - s.filtered) * alpha;
    let diff = s.filtered - s.output;
    if diff.abs() <= f64::from(profile.hysteresis) {
        s.pending = 0.;
        return s;
    }
    let rising = diff > 0.;
    s.pending = if rising == s.rising {
        s.pending + seconds
    } else {
        seconds
    };
    s.rising = rising;
    if s.pending >= f64::from(if rising { profile.rise } else { profile.fall }) {
        s.output = s.filtered;
        s.pending = 0.;
    }
    s
}

fn assess(p: &Profile, s: &Sample) -> Option<Fault> {
    if s.age_ms.is_none_or(|age| age > STALE_MS) {
        return Some(Fault::Stale);
    }
    if s.liquid_temp.is_some_and(|t| t >= 50.)
        || s.cpu_temp.is_some_and(|t| t >= 85.)
        || s.gpu_temp.is_some_and(|t| t >= 85.)
    {
        return Some(Fault::Hot);
    }
    let valid = |t: Option<f64>| t.is_some_and(|t| (1.0..=125.).contains(&t));
    if !(match p.source {
        Source::Liquid => valid(s.liquid_temp),
        Source::Cpu => valid(s.cpu_temp),
        Source::Gpu => valid(s.gpu_temp),
        Source::Max => valid(s.cpu_temp) && valid(s.gpu_temp),
    }) {
        return Some(Fault::Missing);
    }
    if matches!(p.channel, Channel::KrakenPump | Channel::KrakenFan) {
        if !valid(s.liquid_temp) {
            return Some(Fault::Missing);
        }
        match s.pump_rpm {
            None => return Some(Fault::Missing),
            Some(r) if r < 400. => return Some(Fault::LowRpm),
            _ => {}
        }
        if p.channel == Channel::KrakenFan {
            match s.fan_rpm {
                None => return Some(Fault::Missing),
                Some(r) if r < 100. => return Some(Fault::LowRpm),
                _ => {}
            }
        }
    }
    None
}

fn preview(req: &Value, profile: &Profile, simulation: bool) -> Result<Value> {
    let sample: Sample =
        serde_json::from_value(req["sample"].clone()).context("Mesures illisibles.")?;
    let injected: Option<Fault> = serde_json::from_value(req["fault"].clone())?;
    ensure!(
        simulation || injected.is_none(),
        "Les incidents artificiels sont réservés au simulateur."
    );
    let fault = injected.or_else(|| assess(profile, &sample));
    if let Some(fault) = fault {
        return Ok(json!({
            "simulation": simulation, "writable": false, "sent": false, "fault":fault,
            "reason":fault.message(), "duty": if fault == Fault::Hot { Some(100) } else { None },
            "state":null, "recovery":"Aucune écriture. La régulation existante reste en place."
        }));
    }
    let (main_sensor, temp) = match profile.source {
        Source::Liquid => (Source::Liquid, sample.liquid_temp),
        Source::Cpu | Source::Max => (Source::Cpu, sample.cpu_temp),
        Source::Gpu => (Source::Gpu, sample.gpu_temp),
    };
    let temp = temp.context("Température indisponible.")?;
    let main = profile.duty(&profile.points, temp);
    let mut reason = format!("{} · {:.1} °C → {:.0} %", main_sensor.label(), temp, main);
    let mut demand = main;
    let mut sensor = main_sensor;
    if profile.source == Source::Max {
        let gpu = profile.duty(
            &profile.gpu_points,
            sample.gpu_temp.context("Température GPU absente.")?,
        );
        if gpu > main {
            sensor = Source::Gpu;
            demand = gpu;
        }
        reason = format!(
            "CPU {main:.0} % · GPU {gpu:.0} % · priorité au {}",
            sensor.label()
        );
    }
    let previous: Option<Memory> = serde_json::from_value(req["state"].clone())?;
    let dt = req["seconds"].as_f64().unwrap_or(1.);
    ensure!(
        (0.0..=3600.).contains(&dt),
        "Intervalle de mesure invalide."
    );
    if let Some(s) = &previous {
        let limits = f64::from(profile.channel.floor())..=100.;
        ensure!(
            limits.contains(&s.filtered)
                && limits.contains(&s.output)
                && (0.0..=60.).contains(&s.pending),
            "État de régulation invalide."
        );
    }
    let memory = filter(profile, demand, if dt <= 10. { previous } else { None }, dt);
    if (memory.output.round() - demand.round()).abs() >= 1. {
        reason.push_str(" · filtrage actif");
    }
    Ok(json!({
        "simulation":simulation, "writable":false, "sent":false, "fault":null,
        "reason":reason, "requested":demand.round(), "duty":memory.output.round(),
        "sensor":sensor, "state":memory, "candidate":profile.onboard_candidate(),
    }))
}

fn read_profile(value: &Value) -> Result<Profile> {
    let profile: Profile =
        serde_json::from_value(value.clone()).context("Format de courbe invalide.")?;
    profile.validate()?;
    Ok(profile)
}

/// Validate saved drafts and associated profiles even when devices are offline.
pub fn validate_settings(v: &Value) -> Result<()> {
    if v.is_null() {
        return Ok(());
    }
    ensure!(v["version"] == 1, "Version de courbes non prise en charge.");
    let channels = v["channels"]
        .as_object()
        .context("Canaux de refroidissement absents.")?;
    let selected = v["selected"]
        .as_str()
        .context("Canal sélectionné absent.")?;
    ensure!(
        channels.contains_key(selected),
        "Canal sélectionné inconnu."
    );
    for (id, entry) in channels {
        let channel: Channel =
            serde_json::from_value(json!(id)).context("Canal importé inconnu.")?;
        let profile = read_profile(&entry["profile"])?;
        ensure!(profile.channel == channel, "Canal et courbe incompatibles.");
        ensure!(
            matches!(
                entry["preset"].as_str(),
                Some("quiet" | "balanced" | "performance" | "custom")
            ),
            "Modèle enregistré inconnu."
        );
        if !entry["mapping"].is_null() {
            let map = entry["mapping"].as_object().context("Câblage illisible.")?;
            for (key, value) in map {
                if key == "count" {
                    ensure!(
                        value == "" || value.as_u64().is_some_and(|n| (1..=500).contains(&n)),
                        "Nombre de LED invalide."
                    );
                } else {
                    ensure!(
                        matches!(key.as_str(), "motor" | "name" | "mode" | "tach" | "light")
                            && value.as_str().is_some_and(|s| s.chars().count() <= 32),
                        "Champ de câblage invalide."
                    );
                }
            }
        }
    }
    Ok(())
}

const BOARD_KEYS: &[&str] = &[
    "cpu_temp",
    "cpu_rpm",
    "cpu_opt_rpm",
    "cha1_rpm",
    "cha2_rpm",
    "cha3_rpm",
    "aio_rpm",
];
fn merge_board(out: &mut Value, data: &Value) {
    for k in [
        "board_access_required",
        "board_diagnostic",
        "board_auto_available",
        "board_auto_error",
    ] {
        if !data[k].is_null() {
            out[k] = data[k].clone();
        } else if let Some(fields) = out.as_object_mut() {
            fields.remove(k);
        }
    }
    for k in ["board_provider", "cpu_sensor"] {
        if data[k].is_string() {
            out[k] = data[k].clone();
        }
    }
    for &k in BOARD_KEYS {
        if data[k].is_number() {
            out[k] = data[k].clone();
            if let Some(reasons) = out["reasons"].as_object_mut() {
                reasons.remove(k);
            }
        } else if out[k].is_null() {
            out[k] = Value::Null;
            out["reasons"][k] = if data["reasons"][k].is_string() {
                data["reasons"][k].clone()
            } else if data["board_access_required"] == true {
                json!("Windows demande ton autorisation pour lire les sondes de la carte mère.")
            } else if k == "cpu_temp" {
                json!("Température CPU indisponible.")
            } else {
                json!("Aucun retour de vitesse ASUS sur cette prise.")
            };
        }
    }
}
pub(crate) fn board_sample(out: &mut Value) {
    if connected() {
        merge_board(out, &json!({}));
        return;
    }
    if firmware::supported() && !firmware::elevated() {
        return passive_sample(
            out,
            sensors::read(),
            crate::lease::setup::sensors_bundled(),
            |out| read_board(out, control::Provider::detect()),
        );
    }
    read_board(out, control::Provider::detect());
}

// Only the dashboard and the read-only CLI consume service data. The motor
// controller keeps its own independent, synchronous safety measurements.
fn passive_sample(
    out: &mut Value,
    result: Result<Option<Value>>,
    bundled: bool,
    fallback: impl FnOnce(&mut Value),
) {
    match result {
        Ok(Some(data)) => {
            merge_board(out, &data);
            out["board_automatic"] = json!(true);
        }
        status => {
            fallback(out);
            if out["board_access_required"] != true {
                return;
            }
            if let Err(e) = status {
                out["board_auto_error"] = json!(e.to_string());
            } else if bundled {
                out["board_auto_available"] = json!(true);
                out["reasons"]["cpu_temp"] = json!(
                    "Dans Suivi, choisis « Activer la lecture automatique » pour autoriser les sondes une seule fois."
                );
            }
        }
    }
}

pub(crate) fn automatic_supported() -> bool {
    firmware::supported()
}

/// Check the installed reader without starting it or requesting elevation.
pub fn automatic_ready() -> bool {
    automatic_supported() && sensors::installed().unwrap_or(false)
}

/// Fixed read-only entry point for the Windows service.
pub fn sensor_service_sample() -> Result<Value> {
    firmware::sample()
}
fn read_board(out: &mut Value, provider: control::Provider) {
    let data = board_readings(
        provider,
        firmware::supported(),
        firmware::elevated(),
        firmware::sample,
        asus::sample_with_retry,
    );
    merge_board(out, &data);
}

fn board_readings(
    provider: control::Provider,
    supported: bool,
    elevated: bool,
    direct: impl FnOnce() -> Result<Value>,
    service: impl FnOnce() -> Result<Value>,
) -> Value {
    let mut direct_error = None;
    if supported && elevated {
        match direct() {
            Ok(data) => return data,
            Err(error) => direct_error = Some(error),
        }
    }
    // Keep the ASUS fallback when it works with the current token. Never
    // start a stopped service, request elevation or change control providers
    // on a sampling tick.
    let mut data = if provider == control::Provider::Direct {
        json!({})
    } else {
        service().unwrap_or_else(|e| json!({"reasons":{"cpu_temp":e.to_string()}}))
    };
    if data["cpu_temp"].is_number() {
        data["board_provider"] = json!("asus");
        data["cpu_sensor"] = json!("ASUS");
    } else if supported && !elevated {
        data["board_access_required"] = json!(true);
        if data["reasons"]["cpu_temp"].is_string() {
            data["board_diagnostic"] = data["reasons"]["cpu_temp"].take();
        }
        data["reasons"]["cpu_temp"] = json!(
            "Windows demande ton autorisation pour lire la température CPU. Dans Suivi, choisis « Autoriser la lecture »."
        );
    } else if let Some(error) = direct_error {
        data["reasons"]["cpu_temp"] = json!(format!("{error:#}"));
    }
    data
}
pub fn is_command(action: &str) -> bool {
    matches!(
        action,
        "cooling.connect"
            | "cooling.disconnect"
            | "cooling.apply"
            | "cooling.restore"
            | "cooling.kraken_apply"
            | "cooling.kraken_full"
    )
}
pub(crate) fn command(req: &Value, gui: bool) -> Result<Value> {
    ensure!(
        gui || req.get("live").is_none(),
        "Le réglage direct est réservé à l’éditeur de refroidissement."
    );
    match req["action"].as_str() {
        Some("cooling.kraken_apply" | "cooling.kraken_full") => kraken::apply(req),
        _ if gui => control::command(req),
        _ => bail!("Une session de régulation continue exige l’application Chroma ouverte."),
    }
}
pub fn run(req: &Value) -> Result<Value> {
    let channel =
        || serde_json::from_value::<Channel>(req["channel"].clone()).context("Canal inconnu.");
    match req["action"].as_str().unwrap_or_default() {
        "cooling.check" => control::refresh(),
        "cooling.catalog" => {
            let channels: Vec<_> = [
                Channel::KrakenFan,
                Channel::KrakenPump,
                Channel::Cha1,
                Channel::Cha2,
                Channel::Cha3,
                Channel::Cpu,
                Channel::Aio,
                Channel::Gpu,
            ]
            .into_iter()
            .map(|c| {
                json!({"id":c,"floor":c.floor(),"source": c.default_source(),
                    "control":match c {Channel::KrakenFan|Channel::KrakenPump=>"kraken",Channel::Gpu=>"gpu",_=>"asus"},
                    "requirements":c.requirements()})
            })
            .collect();
            Ok(
                json!({"channels":channels, "limits":{"liquid":Source::Liquid.limit(),
                "cpu":Source::Cpu.limit(), "gpu":Source::Gpu.limit(), "max":Source::Max.limit()},
                "stale_ms":STALE_MS}),
            )
        }
        "cooling.preset" => {
            let channel = channel()?;
            let source = if req["source"].is_null() {
                channel.default_source()
            } else {
                serde_json::from_value(req["source"].clone())?
            };
            let p = Profile::preset(
                channel,
                source,
                req["preset"].as_str().unwrap_or("balanced"),
            )?;
            p.validate()?;
            Ok(serde_json::to_value(p)?)
        }
        "cooling.validate" => {
            let p = read_profile(&req["profile"])?;
            Ok(
                json!({"profile":p, "candidate":p.onboard_candidate(), "writable":false, "requirements":p.channel.requirements()}),
            )
        }
        "cooling.preview" | "cooling.simulate" => {
            let p = read_profile(&req["profile"])?;
            preview(req, &p, req["action"] == "cooling.simulate")
        }
        "cooling.kraken_plan" => kraken::plan(req),
        _ => bail!("Commande de refroidissement inconnue."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_launches_use_the_installed_reader_without_requesting_session_rights() {
        for temp in [42.25, 45.5] {
            let mut out = json!({"cpu_temp":null,"reasons":{}});
            let current = json!({"board_provider":"acpi","cpu_sensor":"TSI0","cpu_temp":temp,"cha1_rpm":2200});
            passive_sample(&mut out, Ok(Some(current)), true, |_| {
                panic!("Unexpected fallback")
            });
            assert_eq!(out["cpu_temp"], temp);
            assert_eq!(out["board_automatic"], true);
            assert!(out.get("board_access_required").is_none());
            assert!(out.get("board_auto_available").is_none());
            assert!(out.get("cooling_control").is_none());
        }
    }

    #[test]
    fn setup_is_only_offered_for_a_missing_service_without_a_working_fallback() {
        for bundled in [true, false] {
            for existing in [true, false] {
                for works in [true, false] {
                    let mut out = json!({});
                    let state = if existing {
                        Err(anyhow::anyhow!("timeout"))
                    } else {
                        Ok(None)
                    };
                    passive_sample(&mut out, state, bundled, |out| {
                        if works {
                            merge_board(out, &json!({"cpu_temp":43}));
                        } else {
                            merge_board(out, &json!({"board_access_required":true}));
                        }
                    });
                    assert_eq!(
                        out["board_auto_available"] == true,
                        bundled && !existing && !works
                    );
                    assert_eq!(out["board_auto_error"].is_string(), existing && !works);
                    assert_eq!(out["cpu_temp"].is_number(), works);
                }
            }
        }
    }

    #[test]
    fn denied_board_access_is_replaced_by_the_authorised_worker_sample() {
        let denied = board_readings(
            control::Provider::Service,
            true,
            false,
            || panic!("No privileged calls from a passive tick"),
            || bail!("asComSvc (0x80070005)"),
        );
        let mut out = json!({"gpu_temp":36, "reasons":{"liquid_temp":"USB"}});
        merge_board(&mut out, &denied);
        assert_eq!(out["board_access_required"], true);
        assert_eq!(out["board_diagnostic"], "asComSvc (0x80070005)");
        assert!(out["cpu_temp"].is_null());
        assert!(
            out["reasons"]["cpu_temp"]
                .as_str()
                .unwrap()
                .contains("Suivi")
        );
        assert!(
            out["reasons"]["cha1_rpm"]
                .as_str()
                .unwrap()
                .contains("autorisation")
        );

        let live = board_readings(
            control::Provider::Service,
            true,
            true,
            || {
                Ok(
                    json!({"board_provider":"acpi","cpu_sensor":"TSI0","cpu_temp":46.625,"cha1_rpm":2150,"cpu_rpm":0}),
                )
            },
            || panic!("Direct reading succeeded"),
        );
        merge_board(&mut out, &live);
        assert!(out.get("board_access_required").is_none());
        assert!(out.get("board_diagnostic").is_none());
        assert!(out["reasons"].get("cpu_temp").is_none());
        assert_eq!(out["cpu_temp"], 46.625);
        assert_eq!(out["cpu_sensor"], "TSI0");
        assert_eq!(out["cha1_rpm"], 2150);
        assert_eq!(out["cpu_rpm"], 0);
        assert_eq!(out["gpu_temp"], 36);
        assert_eq!(out["reasons"]["liquid_temp"], "USB");
    }

    #[test]
    fn elevated_access_is_offered_only_when_the_board_can_benefit() {
        for elevated in [false, true] {
            let service = board_readings(
                control::Provider::Service,
                true,
                elevated,
                || bail!("ACPI inaccessible"),
                || Ok(json!({"cpu_temp":47})),
            );
            assert_eq!(service["cpu_temp"], 47);
            assert_eq!(service["board_provider"], "asus");
            assert!(service.get("board_access_required").is_none());

            let direct = board_readings(
                control::Provider::Direct,
                true,
                elevated,
                || bail!("Puce incompatible"),
                || panic!("Stopped service"),
            );
            if elevated {
                assert!(direct.get("board_access_required").is_none());
                assert_eq!(direct["reasons"]["cpu_temp"], "Puce incompatible");
            } else {
                assert_eq!(direct["board_access_required"], true);
            }
        }
        let unsupported = board_readings(
            control::Provider::Service,
            false,
            false,
            || panic!("Unsupported board"),
            || bail!("Carte inconnue"),
        );
        assert!(unsupported.get("board_access_required").is_none());
        assert_eq!(unsupported["reasons"]["cpu_temp"], "Carte inconnue");
    }

    fn profile(c: Channel) -> Profile {
        Profile::preset(c, c.default_source(), "balanced").unwrap()
    }

    fn simulated(c: Channel) -> Value {
        json!({"action":"cooling.simulate","profile":profile(c),
            "sample":{"age_ms":0,"cpu_temp":40,"gpu_temp":70,"liquid_temp":32,
                "pump_rpm":1500,"fan_rpm":900}})
    }

    #[test]
    fn saved_drafts_must_target_the_correct_channel() {
        let mut settings = json!({"version":1,"selected":"kraken_fan",
            "channels":{"kraken_fan":{"preset":"custom","profile":profile(Channel::KrakenFan),"mapping":{"count":12}}}});
        validate_settings(&settings).unwrap();
        settings["channels"]["kraken_fan"]["profile"]["fixed"] = json!(0);
        assert!(validate_settings(&settings).is_err());
        settings["channels"]["kraken_fan"]["profile"] = json!(profile(Channel::KrakenPump));
        assert!(validate_settings(&settings).is_err());
    }

    #[test]
    fn board_presets_give_distinct_commands_even_below_35_celsius() {
        for channel in [Channel::Cha1, Channel::Cha2, Channel::Cha3, Channel::Cpu] {
            let [quiet, balanced, performance] = ["quiet", "balanced", "performance"]
                .map(|name| Profile::preset(channel, Source::Cpu, name).unwrap())
                .map(|p| p.duty(&p.points, 32.).round() as u8);
            assert!(60 <= quiet && quiet < balanced && balanced < performance);
        }
    }

    #[test]
    fn live_kraken_requests_are_editor_only() {
        let err =
            command(&json!({"action":"cooling.kraken_apply","live":true}), false).unwrap_err();
        assert!(err.to_string().contains("éditeur"));
    }

    #[test]
    fn presets_validate_and_never_request_less_than_the_floor() {
        let catalog = run(&json!({"action":"cooling.catalog"})).unwrap();
        for row in catalog["channels"].as_array().unwrap() {
            for source in ["max", "cpu", "gpu", "liquid"] {
                for preset in ["quiet", "balanced", "performance"] {
                    let p = read_profile(
                        &run(&json!({"action":"cooling.preset","channel":row["id"],
                        "source":source,"preset":preset}))
                        .unwrap(),
                    )
                    .unwrap();
                    for t in 0..=1000 {
                        let duty = p.duty(&p.points, f64::from(t) / 10.);
                        assert!((f64::from(p.channel.floor())..=100.).contains(&duty));
                    }
                }
            }
        }
    }

    #[test]
    fn unsafe_imports_and_unknown_fields_are_rejected() {
        let req = simulated(Channel::KrakenPump);
        for (field, bad) in [
            ("fixed", json!(0)),
            ("fixed", json!(101)),
            ("smoothing", json!(31)),
            ("points", json!([])),
            ("points", json!([[20, 65], [20, 70], [50, 100]])),
            ("points", json!([[20, 65], [40, 50], [50, 100]])),
            ("points", json!([[20, 65], [50, 98]])),
            ("writable", json!(true)),
        ] {
            let mut r = req.clone();
            r["profile"][field] = bad;
            assert!(run(&r).is_err());
        }
    }

    #[test]
    fn dual_curves_compare_demands_instead_of_temperatures() {
        let mut req = simulated(Channel::Cha1);
        req["sample"]["gpu_temp"] = json!(46);
        req["sample"]["cpu_temp"] = json!(48);
        let result = run(&req).unwrap();
        assert_eq!(result["sensor"], "gpu");
        req["sample"]["gpu_temp"] = Value::Null;
        assert_eq!(run(&req).unwrap()["fault"], "missing");
    }

    #[test]
    fn hysteresis_delay_and_filter_work_in_both_directions() {
        let mut p = profile(Channel::Cha2);
        p.rise = 2;
        p.fall = 4;
        p.smoothing = 0;
        let s = filter(&p, 60., None, 1.);
        let s = filter(&p, 62., Some(s), 10.);
        assert_eq!(s.output, 60.);
        let s = filter(&p, 70., Some(s), 1.);
        assert_eq!(s.output, 60.);
        let s = filter(&p, 70., Some(s), 1.);
        assert_eq!(s.output, 70.);
        let s = filter(&p, 42., Some(s), 3.);
        assert_eq!(s.output, 70.);
        let s = filter(&p, 42., Some(s), 1.);
        assert_eq!(s.output, 42.);
        p.smoothing = 5;
        let s = filter(&p, 94., Some(s), 2.);
        assert!(s.output > 42. && s.output < 94.);
    }

    #[test]
    fn fixed_speed_and_filters_cannot_override_high_temperatures() {
        let mut req = simulated(Channel::KrakenPump);
        req["profile"]["fixed"] = json!(66);
        req["profile"]["rise"] = json!(5);
        req["state"] = run(&req).unwrap()["state"].clone();
        req["sample"]["liquid_temp"] = json!(50);
        let result = run(&req).unwrap();
        assert_eq!(result["duty"], 100);
        assert_eq!(result["fault"], "hot");
        assert!(result["state"].is_null());
        assert_eq!(result["sent"], false);
    }

    #[test]
    fn missing_stale_and_suspicious_measurements_do_not_produce_a_command() {
        for (key, value, fault) in [
            ("age_ms", json!(10001), "stale"),
            ("age_ms", Value::Null, "stale"),
            ("liquid_temp", Value::Null, "missing"),
            ("fan_rpm", json!(90), "low_rpm"),
            ("pump_rpm", json!(0), "low_rpm"),
        ] {
            let mut req = simulated(Channel::KrakenFan);
            req["sample"][key] = value;
            let result = run(&req).unwrap();
            assert_eq!(result["fault"], fault);
            assert!(result["duty"].is_null());
            assert_eq!(result["sent"], false);
        }
    }

    #[test]
    fn connection_failure_and_abrupt_exit_keep_hardware_ownership() {
        let mut req = simulated(Channel::KrakenFan);
        for fault in ["usb", "write", "crash"] {
            req["fault"] = json!(fault);
            let result = run(&req).unwrap();
            assert_eq!(result["fault"], fault);
            assert_eq!(result["sent"], false);
            assert_eq!(result["writable"], false);
            assert!(result["duty"].is_null());
        }
        req["action"] = json!("cooling.preview");
        assert!(run(&req).is_err());
    }

    #[test]
    fn kraken_only_accepts_a_matching_pair_on_one_liquid_axis() {
        let mut req = json!({"action":"cooling.kraken_plan","fan":profile(Channel::KrakenFan),
            "pump":profile(Channel::KrakenPump)});
        let plan = run(&req).unwrap();
        let rows = plan["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 36);
        assert_eq!(rows[30], json!([50, 100, 100]));
        assert_eq!(rows[35], json!([60, 100, 100]));
        req["fan"]["fall"] = json!(5);
        assert!(run(&req).is_err());
        req["fan"] = req["pump"].clone();
        assert!(run(&req).is_err());
    }

    #[test]
    fn no_user_supplied_flag_can_enable_writes() {
        for action in [
            "cooling.apply",
            "cooling.identify",
            "cooling.restore",
            "cooling.raw",
        ] {
            assert!(
                run(&json!({"action":action,"channel":"kraken_pump",
                "override":true,"consent":true,"verified":true}))
                .is_err()
            );
        }
    }
}
