use super::*;
use crate::cooling::{Channel, Profile, Source};
use std::collections::VecDeque;

fn curves() -> Value {
    let fan = Profile::preset(Channel::KrakenFan, Source::Liquid, "quiet").unwrap();
    let pump = Profile::preset(Channel::KrakenPump, Source::Liquid, "balanced").unwrap();
    json!({"action":"cooling.kraken_apply","confirm":true,"fan":fan,"pump":pump,"n":1})
}

fn sample() -> Value {
    json!({"firmware":"6.2","liquid_temp":32.5,"pump_rpm":2155,"fan_rpm":1018})
}

#[derive(Default)]
struct Fake {
    reports: Vec<[u8; LENGTH]>,
    readings: VecDeque<Value>,
    output_len: Option<usize>,
    short_at: Option<usize>,
    conflict_at: Option<usize>,
}

impl Link for Fake {
    fn check(&self) -> Result<()> {
        ensure!(self.conflict_at != Some(self.reports.len()), "Conflit");
        Ok(())
    }

    fn sample(&mut self) -> Result<Value> {
        Ok(self.readings.pop_front().unwrap_or_else(sample))
    }

    fn output_len(&self) -> usize {
        self.output_len.unwrap_or(LENGTH)
    }

    fn send(&mut self, packet: &Report) -> Result<usize> {
        let short = self.short_at == Some(self.reports.len());
        self.reports.push(packet.0);
        Ok(self.output_len() - usize::from(short))
    }
}

#[test]
fn malformed_descriptors_block_output_and_short_writes_never_count_as_success() {
    for len in [0, 4, LENGTH + 1] {
        let mut device = Fake {
            output_len: Some(len),
            ..Fake::default()
        };
        assert!(transfer(&mut device, Program::Full).is_err());
        assert!(device.reports.is_empty());
    }
    for len in [33, 64, LENGTH] {
        let mut device = Fake {
            output_len: Some(len),
            ..Fake::default()
        };
        assert_eq!(
            transfer(&mut device, Program::Full).unwrap()["bytes_per_report"],
            len
        );
        device.short_at = Some(TOTAL);
        assert!(transfer(&mut device, Program::Full).is_err());
    }
}

#[test]
fn confirmation_and_both_real_profiles_required() {
    for (field, invalid) in [
        ("confirm", json!(false)),
        ("confirm", json!("true")),
        ("live", json!("true")),
        ("live", json!(false)),
        ("action", json!("cooling.kraken_plan")),
        ("action", json!("cooling.kraken_full")),
        ("fan", Value::Null),
        ("pump", Value::Null),
        ("sample", sample()),
        ("recovery", curves()),
        ("fault", json!("crash")),
        ("path", json!("override")),
    ] {
        let mut req = curves();
        req[field] = invalid;
        assert!(request(&req).is_err());
    }
    let mut req = curves();
    req["pump"]["fixed"] = json!(64);
    assert!(request(&req).is_err());
    req["pump"]["fixed"] = json!(65);
    req["fan"]["rise"] = json!(1);
    assert!(request(&req).is_err());
    assert!(matches!(
        request(&json!({"action":"cooling.kraken_full","confirm":true})),
        Ok(Program::Full)
    ));
    assert!(request(&json!({"action":"cooling.kraken_full","confirm":true,"live":true})).is_err());
}

#[test]
fn initialize_both_axes_then_reduce_at_valid_indices_only() {
    let mut device = Fake::default();
    let program = request(&curves()).unwrap();
    let Program::Apply(pair) = program else {
        panic!()
    };
    let result = transfer(&mut device, program).unwrap();
    assert_eq!(result["live"], false);
    assert_eq!(result["reports"], TOTAL * 2);
    assert_eq!(result["sent"], true);
    assert_eq!(result["verified"], false);
    assert_eq!(result["fan_rpm"], 1018);
    assert_eq!(device.reports.len(), TOTAL * 2);
    let mut state = FULL;
    for (i, &bytes) in device.reports.iter().enumerate() {
        let report = Report(bytes);
        let (_, index, percent) = report.decode().unwrap();
        assert_eq!(index, i % COUNT);
        if i < TOTAL {
            assert_eq!(percent, 100);
        }
        state.accept(&report).unwrap();
    }
    assert_eq!(state, pair);
}

#[test]
fn preflight_refuses_missing_hot_stalled_and_wrong_firmware_without_writes() {
    for (key, bad) in [
        ("liquid_temp", json!(40.0)),
        ("liquid_temp", json!(14.9)),
        ("fan_rpm", Value::Null),
        ("pump_rpm", json!(999)),
        ("fan_rpm", json!(249)),
        ("firmware", json!("6.3")),
    ] {
        let mut reading = sample();
        reading[key] = bad;
        let mut device = Fake {
            readings: [reading].into(),
            ..Fake::default()
        };
        assert!(transfer(&mut device, request(&curves()).unwrap()).is_err());
        assert!(device.reports.is_empty());
    }
    let mut device = Fake {
        conflict_at: Some(0),
        ..Fake::default()
    };
    assert!(transfer(&mut device, Program::Full).is_err());
    assert!(device.reports.is_empty());
}

#[test]
fn emergency_is_available_when_hot_or_stalled_and_has_no_lowering_pass() {
    let mut reading = sample();
    reading["fan_rpm"] = json!(0);
    reading["liquid_temp"] = json!(51);
    let mut device = Fake {
        readings: [reading.clone(), reading].into(),
        ..Fake::default()
    };
    let result = transfer(&mut device, Program::Full).unwrap();
    assert_eq!(result["reports"], TOTAL);
    assert!(result["message"].as_str().unwrap().contains("Alerte"));
    assert!(device.reports.iter().all(|packet| packet[4] == 100));
}

#[test]
fn each_short_write_restarts_from_a_complete_rescue_pair() {
    let pair = request(&curves()).unwrap();
    for i in 0..TOTAL * 2 {
        let mut device = Fake {
            short_at: Some(i),
            ..Fake::default()
        };
        let failure = transfer(&mut device, pair).unwrap_err();
        assert!(failure.to_string().contains("Secours à 100 % envoyé"));
        assert_eq!(device.reports.len(), i + 1 + TOTAL);
        let mut addresses = Vec::new();
        for &packet in &device.reports[i + 1..] {
            assert_eq!(Report(packet).decode().unwrap().2, 100);
            addresses.push(packet[2]);
        }
        addresses.sort();
        assert_eq!(
            addresses,
            (0x80..=0xa3).chain(0xc0..=0xe3).collect::<Vec<_>>()
        );
    }
}

#[test]
fn losing_the_device_or_a_competing_manager_stops_even_rescue_writes() {
    for cut in [COUNT, TOTAL, TOTAL + COUNT, 2 * TOTAL] {
        let mut device = Fake {
            conflict_at: Some(cut),
            ..Fake::default()
        };
        let error = transfer(&mut device, request(&curves()).unwrap()).unwrap_err();
        assert!(error.to_string().contains("Secours incertain"));
        assert_eq!(device.reports.len(), cut);
    }
}

#[test]
fn failed_final_reading_replaces_requested_pair_with_full_speed() {
    let mut fault = sample();
    fault["pump_rpm"] = json!(0);
    let mut device = Fake {
        readings: [sample(), sample(), fault].into(),
        ..Fake::default()
    };
    assert!(transfer(&mut device, request(&curves()).unwrap()).is_err());
    assert_eq!(device.reports.len(), TOTAL * 3);
    assert!(
        device.reports[TOTAL * 2..]
            .iter()
            .all(|packet| packet[4] == 100)
    );
}

#[test]
fn edits_send_both_curves_once_without_a_full_speed_pulse() {
    let mut device = Fake::default();
    let mut req = curves();
    req["live"] = json!(true);
    for duty in [45, 70, 50] {
        req["fan"]["fixed"] = json!(duty);
        let program = request(&req).unwrap();
        let Program::Edit(pair) = program else {
            panic!()
        };
        let result = transfer(&mut device, program).unwrap();
        assert_eq!(result["live"], true);
        assert_eq!(result["before"], sample());
        assert_eq!(result["sent"], true);
        assert_eq!(result["verified"], false);
        assert!(result["message"].as_str().unwrap().contains("inchangées"));
        assert_eq!(result["reports"], TOTAL);
        assert_eq!(device.reports.len(), TOTAL);
        let mut state = FULL;
        for (i, &bytes) in device.reports.iter().enumerate() {
            let report = Report(bytes);
            let (motor, index, value) = report.decode().unwrap();
            assert_eq!(index, i % COUNT);
            assert_eq!(value, pair.table(motor)[index]);
            state.accept(&report).unwrap();
        }
        assert_eq!(state, pair);
        assert_eq!(state.fan[15], duty);
        assert_eq!(state.fan[30], 100);
        device.reports.clear();
    }
}

#[test]
fn live_edits_require_confirmation_and_fresh_healthy_readings() {
    let mut req = curves();
    req["live"] = json!(true);
    req["confirm"] = json!(false);
    assert!(request(&req).is_err());
    req["confirm"] = json!(true);
    let program = request(&req).unwrap();
    req["pump"]["smoothing"] = json!(1);
    assert!(request(&req).is_err());
    let mut stalled = sample();
    stalled["fan_rpm"] = json!(0);
    let mut device = Fake {
        readings: [stalled.clone(), sample(), stalled].into(),
        ..Fake::default()
    };
    assert!(transfer(&mut device, program).is_err());
    assert!(device.reports.is_empty());
    let error = transfer(&mut device, program).unwrap_err();
    assert!(error.to_string().contains("Secours à 100 % envoyé"));
    assert_eq!(device.reports.len(), 2 * TOTAL);
    assert!(
        device.reports[TOTAL..]
            .iter()
            .all(|packet| packet[4] == 100)
    );
}

#[test]
fn live_edits_never_report_success_after_short_writes_or_conflicts() {
    let mut req = curves();
    req["live"] = json!(true);
    let program = request(&req).unwrap();
    for i in 0..TOTAL {
        let mut device = Fake {
            short_at: Some(i),
            ..Fake::default()
        };
        assert!(transfer(&mut device, program).is_err());
        assert_eq!(device.reports.len(), i + 1 + TOTAL);
        assert!(
            device.reports[i + 1..]
                .iter()
                .all(|packet| packet[4] == 100)
        );
    }
    for i in [0, COUNT, TOTAL] {
        let mut device = Fake {
            conflict_at: Some(i),
            ..Fake::default()
        };
        assert!(transfer(&mut device, program).is_err());
        assert_eq!(device.reports.len(), i);
    }
}
