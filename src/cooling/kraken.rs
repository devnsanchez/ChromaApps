//! Kraken X2 table compiler, simulator and explicit onboard transfers.
//!
//! The 36 temperatures are shared by both channels. A complete image requires
//! 72 independent reports. Only apply() opens a writable handle. The protocol
//! does not report the active tables. No raw bytes are exposed to RPC callers.
//! Protocol reference: liquidctl/driver/kraken2.py, set_speed_profile.
use super::{Channel, Profile, read_profile};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

mod onboard;

pub(super) fn probe() -> Result<Value> {
    onboard::probe()
}

pub(super) fn apply(req: &Value) -> Result<Value> {
    onboard::apply(req)
}

const COUNT: usize = 36;
const TOTAL: usize = 2 * COUNT;
const LENGTH: usize = 65;
const AXIS: [u8; COUNT] = [
    20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43,
    44, 45, 46, 47, 48, 49, 50, 52, 54, 56, 58, 60,
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Motor {
    Fan,
    Pump,
}

impl Motor {
    fn address(self) -> u8 {
        match self {
            Self::Fan => 0x80,
            Self::Pump => 0xc0,
        }
    }

    fn floor(self) -> u8 {
        match self {
            Self::Fan => Channel::KrakenFan.floor(),
            Self::Pump => Channel::KrakenPump.floor(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Pair {
    fan: [u8; COUNT],
    pump: [u8; COUNT],
}

impl Pair {
    fn parse(obj: &Value) -> Result<Self> {
        let fan = read_profile(&obj["fan"])?;
        let pump = read_profile(&obj["pump"])?;
        ensure!(
            fan.channel == Channel::KrakenFan && pump.channel == Channel::KrakenPump,
            "La paire doit contenir le groupe de ventilation et la pompe du Kraken."
        );
        ensure!(
            fan.onboard_candidate() && pump.onboard_candidate(),
            "Choisir la sonde liquide et désactiver les filtres logiciels sur les deux canaux."
        );
        let table =
            |p: &Profile| AXIS.map(|t| p.duty(&p.points, f64::from(t)).round_ties_even() as u8);
        let pair = Self {
            fan: table(&fan),
            pump: table(&pump),
        };
        pair.validate()?;
        Ok(pair)
    }

    fn table(&self, motor: Motor) -> &[u8; COUNT] {
        match motor {
            Motor::Fan => &self.fan,
            Motor::Pump => &self.pump,
        }
    }

    fn validate(&self) -> Result<()> {
        for m in [Motor::Fan, Motor::Pump] {
            let values = self.table(m);
            ensure!(values.is_sorted(), "Table de régulation décroissante.");
            for (&temp, &duty) in AXIS.iter().zip(values) {
                ensure!((m.floor()..=100).contains(&duty), "Consigne hors limites.");
                ensure!(
                    temp < 50 || duty == 100,
                    "Protection haute température absente."
                );
            }
        }
        Ok(())
    }

    fn rows(&self) -> Vec<[u8; 3]> {
        AXIS.iter()
            .enumerate()
            .map(|(i, &t)| [t, self.fan[i], self.pump[i]])
            .collect()
    }

    /// Validate before changing the simulated table. The other motor would
    /// also see the new temperature on a shared axis, so changing it is forbidden.
    fn accept(&mut self, packet: &Report) -> Result<()> {
        let (motor, index, duty) = packet.decode()?;
        let mut next = *self;
        match motor {
            Motor::Fan => next.fan[index] = duty,
            Motor::Pump => next.pump[index] = duty,
        }
        next.validate()?;
        *self = next;
        Ok(())
    }
}

/// Private representation only. No constructor from user bytes.
struct Report([u8; LENGTH]);

impl Report {
    fn point(motor: Motor, i: usize, duty: u8) -> Self {
        let mut bytes = [0; LENGTH];
        bytes[..5].copy_from_slice(&[0x02, 0x4d, motor.address() + i as u8, AXIS[i], duty]);
        Self(bytes)
    }

    fn decode(&self) -> Result<(Motor, usize, u8)> {
        let data = &self.0;
        ensure!(
            data[..2] == [0x02, 0x4d] && data[5..].iter().all(|&b| b == 0),
            "Rapport de courbe mal formé."
        );
        let motor = match data[2] {
            0x80..=0xa3 => Motor::Fan,
            0xc0..=0xe3 => Motor::Pump,
            _ => bail!("Canal ou index hors table. Commandes instantanées interdites."),
        };
        let i = usize::from(data[2] - motor.address());
        ensure!(
            data[3] == AXIS[i],
            "Température incompatible avec la grille commune."
        );
        ensure!(
            (motor.floor()..=100).contains(&data[4]) && (data[3] < 50 || data[4] == 100),
            "Rapport thermique hors limites."
        );
        Ok((motor, i, data[4]))
    }
}

struct Change {
    forward: Report,
    inverse: Report,
}

/// This order is a property of the simulation, not an assertion about the
/// device. Increase hot points first, then decrease cold points first, keeping
/// every prefix monotonic when the two known starting axes already match.
fn compile(start: &Pair, target: &Pair) -> Result<Vec<Change>> {
    start.validate()?;
    target.validate()?;
    let mut changes = Vec::with_capacity(TOTAL);
    for m in [Motor::Pump, Motor::Fan] {
        let (old, new) = (start.table(m), target.table(m));
        let increases = (0..COUNT).rev().filter(|&i| new[i] > old[i]);
        let remaining = (0..COUNT).filter(|&i| new[i] <= old[i]);
        for i in increases.chain(remaining) {
            let forward = Report::point(m, i, new[i]);
            let inverse = Report::point(m, i, old[i]);
            ensure!(
                forward.decode()? == (m, i, new[i]) && inverse.decode()? == (m, i, old[i]),
                "Encodage de la paire incohérent."
            );
            changes.push(Change { forward, inverse });
        }
    }
    ensure!(changes.len() == TOTAL, "Paire incomplète.");
    Ok(changes)
}

#[derive(Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Interruption {
    Write,
    Usb,
    Crash,
}

fn rewind(current: Pair, accepted: &[Change]) -> Result<Pair> {
    let mut state = current;
    for step in accepted.iter().rev() {
        state.accept(&step.inverse)?;
    }
    Ok(state)
}

/// A lost acknowledgement has two possible states: accepted or not accepted.
/// Undo the doubtful point first in both cases. This requires a live host and
/// working link. Neither is assumed in the crash / USB loss scenarios.
fn sweep(start: Pair, target: Pair, fault: Option<Interruption>, selected: usize) -> Result<Value> {
    let changes = compile(&start, &target)?;
    let mut state = start;
    let mut divergent = 0;
    let mut mixed = 0;
    let mut selected_result = Value::Null;
    let mut inverse_checks = 0;
    for cut in 0..=TOTAL {
        if cut > 0 {
            state.accept(&changes[cut - 1].forward)?;
        }
        let changed = state != start;
        divergent += usize::from(changed);
        mixed += usize::from(changed && state != target);
        ensure!(
            rewind(state, &changes[..cut])? == start,
            "Retour de simulation incomplet."
        );
        if cut < TOTAL {
            // The acknowledgement was lost before the next point was stored.
            ensure!(
                rewind(state, &changes[..=cut])? == start,
                "Retour ambigu non couvert."
            );
            // The same rewind after the point *was* stored is checked on the next iteration.
            inverse_checks += 1;
        }
        if cut == selected
            && let Some(fault) = fault
        {
            let can_replay = fault == Interruption::Write;
            let final_state = if can_replay {
                rewind(state, &changes[..=cut])?
            } else {
                state
            };
            selected_result = json!({
                "cut":cut, "retry_link_assumed":can_replay,
                "inverse_reports":if can_replay {cut+1} else {0},
                "matches_initial":final_state==start, "matches_target":final_state==target,
                "mixed":final_state!=start && final_state!=target, "rows":final_state.rows(),
                "message":match fault {
                    Interruption::Write=>"Retour simulé avec liaison rétablie et processus vivant.",
                    Interruption::Usb=>"USB perdu. Aucun retour logiciel possible sans reconnexion.",
                    Interruption::Crash=>"Moteur arrêté. Aucune commande de retour possible.",
                },
            });
        }
    }
    ensure!(
        state == target,
        "La table simulée diffère de la paire demandée."
    );
    Ok(json!({
        "packets":changes.len(), "bytes_per_packet":LENGTH, "roundtrip":true,
        "cut_points":TOTAL+1, "rollback_checks":TOTAL+1, "lost_ack_checks":inverse_checks,
        "unrecoverable_cuts":divergent, "mixed_cuts":mixed, "incident":selected_result,
        "hardware_recovery_verified":false, "hardware_readback_verified":false
    }))
}

pub(super) fn plan(req: &Value) -> Result<Value> {
    let target = Pair::parse(req)?;
    let synthetic = req["recovery"].is_null();
    let start = if synthetic {
        Pair {
            fan: [100; COUNT],
            pump: [100; COUNT],
        }
    } else {
        Pair::parse(&req["recovery"]).context("Paire initiale de simulation invalide.")?
    };
    let fault: Option<Interruption> = serde_json::from_value(req["fault"].clone())
        .context("Incident attendu parmi write, usb ou crash.")?;
    let cut = if req["cut"].is_null() {
        TOTAL / 2
    } else {
        req["cut"]
            .as_u64()
            .filter(|&n| n <= TOTAL as u64)
            .context("Le point de coupure doit être compris entre 0 et 72.")? as usize
    };
    ensure!(
        fault.is_some() || req["cut"].is_null(),
        "Choisir un incident pour la coupure simulée."
    );
    ensure!(
        fault != Some(Interruption::Write) || cut < TOTAL,
        "Après 72 rapports, il ne reste plus de rapport en erreur."
    );
    let mut simulation = sweep(start, target, fault, cut)?;
    simulation["initial"] = json!(if synthetic {
        "synthetic_full_speed"
    } else {
        "supplied_drafts"
    });
    simulation["fault"] = req["fault"].clone();
    Ok(
        json!({"rows":target.rows(),"columns":["liquid_c","fan_pct","pump_pct"],"writable":false,
        "sent":false,"firmware_min":4,"requirements":Channel::KrakenPump.requirements(),"simulation":simulation}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cooling::Source;

    fn config() -> Value {
        let preset = |ch| Profile::preset(ch, Source::Liquid, "balanced").unwrap();
        json!({"action":"cooling.kraken_plan", "fan":preset(Channel::KrakenFan),
            "pump":preset(Channel::KrakenPump)})
    }

    #[test]
    fn report_format_matches_indexed_fan_and_pump_tables() {
        let examples = [
            (Motor::Fan, 0, 45, [2, 0x4d, 0x80, 20, 45]),
            (Motor::Fan, 35, 100, [2, 0x4d, 0xa3, 60, 100]),
            (Motor::Pump, 0, 78, [2, 0x4d, 0xc0, 20, 78]),
            (Motor::Pump, 29, 97, [2, 0x4d, 0xdd, 49, 97]),
            (Motor::Pump, 31, 100, [2, 0x4d, 0xdf, 52, 100]),
            (Motor::Pump, 35, 100, [2, 0x4d, 0xe3, 60, 100]),
        ];
        for (m, i, pct, expected) in examples {
            let report = Report::point(m, i, pct);
            assert_eq!(report.0.len(), 65);
            assert_eq!(report.0[..5], expected);
            assert_eq!(report.0[5..], [0; 60]);
            assert_eq!(report.decode().unwrap(), (m, i, pct));
        }
    }

    #[test]
    fn malformed_instantaneous_rgb_or_unsafe_reports_cannot_change_the_model() {
        let old = Pair::parse(&config()).unwrap();
        let mut state = old;
        for (offset, byte) in [
            (0, 0x04),
            (1, 0x4c),
            (2, 0x00),
            (2, 0x40),
            (2, 0xe4),
            (2, 0xa4),
            (3, 19),
            (4, 0),
            (4, 64),
            (4, 101),
            (5, 1),
            (64, 1),
        ] {
            let mut invalid = Report::point(Motor::Pump, 0, 70);
            invalid.0[offset] = byte;
            assert!(state.accept(&invalid).is_err());
            assert_eq!(state, old);
        }
        for invalid in [
            Report::point(Motor::Fan, 30, 99),
            Report::point(Motor::Fan, 1, 100),
            Report::point(Motor::Pump, 35, 65),
        ] {
            assert!(state.accept(&invalid).is_err());
            assert_eq!(state, old);
        }
    }

    #[test]
    fn custom_curve_crossings_preserve_monotonicity_in_every_prefix_and_rollback() {
        let mut req = config();
        let old = Pair::parse(&req).unwrap();
        req["fan"]["points"] = json!([[20, 45], [35, 52], [40, 91], [49, 92], [50, 100]]);
        req["pump"]["points"] = json!([[20, 75], [35, 75], [40, 99], [50, 100]]);
        let new = Pair::parse(&req).unwrap();
        for (a, b) in [(old, new), (new, old)] {
            let summary = sweep(a, b, None, 0).unwrap();
            assert_eq!(summary["rollback_checks"], 73);
            assert_eq!(summary["lost_ack_checks"], 72);
            assert!(summary["mixed_cuts"].as_u64().unwrap() > 0);
            let sequence = compile(&a, &b).unwrap();
            let mut addresses = sequence.iter().map(|r| r.forward.0[2]).collect::<Vec<_>>();
            addresses.sort();
            assert_eq!(
                addresses,
                (0x80..=0xa3).chain(0xc0..=0xe3).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn a_recovery_draft_does_not_authorize_output_or_survive_loss_of_the_host() {
        let mut req = config();
        req["recovery"] = config();
        req["pump"]["fixed"] = json!(95);
        req["fan"]["fixed"] = json!(78);
        req["confirm"] = json!(true);
        req["verified"] = json!(true);
        for (fault, restored) in [("write", true), ("usb", false), ("crash", false)] {
            req["fault"] = json!(fault);
            let result = plan(&req).unwrap();
            let sim = &result["simulation"];
            assert_eq!(sim["incident"]["matches_initial"], restored);
            assert_eq!(sim["incident"]["mixed"], !restored);
            assert_eq!(sim["initial"], "supplied_drafts");
            assert_eq!(sim["hardware_recovery_verified"], false);
            assert_eq!(result["writable"], false);
            assert_eq!(result["sent"], false);
        }
    }

    #[test]
    fn interruptions_cover_both_extremes_and_ambiguous_last_packet() {
        let mut req = config();
        req["fault"] = json!("crash");
        req["cut"] = json!(0);
        let sim = &plan(&req).unwrap()["simulation"];
        assert_eq!(sim["incident"]["matches_initial"], true);
        assert_eq!(sim["initial"], "synthetic_full_speed");
        req["cut"] = json!(72);
        let sim = &plan(&req).unwrap()["simulation"];
        assert_eq!(sim["incident"]["matches_target"], true);
        assert_eq!(sim["incident"]["matches_initial"], false);
        req["fault"] = json!("write");
        assert!(plan(&req).is_err());
        req["cut"] = json!(71);
        let sim = &plan(&req).unwrap()["simulation"];
        assert_eq!(sim["incident"]["matches_initial"], true);
        assert_eq!(sim["incident"]["inverse_reports"], 72);
        for bad in [json!(-1), json!(72.1), json!(73), json!("36")] {
            req["cut"] = bad;
            assert!(plan(&req).is_err());
        }
    }

    #[test]
    fn both_halves_of_both_pairs_must_pass_the_same_safety_gate() {
        let mut req = config();
        req["recovery"] = config();
        for key in ["fan", "pump"] {
            for name in [
                "smoothing",
                "rise",
                "fall",
                "hysteresis",
                "fixed",
                "source",
                "channel",
            ] {
                let invalid = match name {
                    "fixed" => json!(0),
                    "source" => json!("cpu"),
                    "channel" => json!("cha1"),
                    _ => json!(1),
                };
                let mut bad = req.clone();
                bad[key][name] = invalid.clone();
                assert!(plan(&bad).is_err());
                let mut bad = req.clone();
                bad["recovery"][key][name] = invalid;
                assert!(plan(&bad).is_err());
            }
        }
        let summary = plan(&req).unwrap();
        assert_eq!(summary["simulation"]["mixed_cuts"], 0);
        assert_eq!(summary["simulation"]["unrecoverable_cuts"], 0);
        assert_eq!(summary["simulation"]["hardware_recovery_verified"], false);
    }

    #[test]
    fn cam_shaped_import_and_fixed_targets_reach_full_duty_at_50() {
        let mut req = config();
        req["fan"]["points"] = json!([
            [20, 50],
            [25, 50],
            [30, 50],
            [35, 50],
            [40, 60],
            [45, 70],
            [50, 100]
        ]);
        req["pump"]["points"] = json!([
            [20, 70],
            [25, 70],
            [30, 70],
            [35, 70],
            [40, 80],
            [45, 85],
            [50, 100]
        ]);
        let p = Pair::parse(&req).unwrap();
        assert_eq!(p.rows()[17], [37, 54, 74]);
        assert_eq!(p.rows()[29], [49, 94, 97]);
        req["pump"]["fixed"] = json!(70);
        req["fan"]["fixed"] = json!(45);
        let fixed = Pair::parse(&req).unwrap();
        assert_eq!(fixed.rows()[29], [49, 45, 70]);
        for t in 30..COUNT {
            assert_eq!(fixed.rows()[t], p.rows()[t]);
            assert_eq!(&fixed.rows()[t][1..], &[100, 100]);
        }
    }
}
