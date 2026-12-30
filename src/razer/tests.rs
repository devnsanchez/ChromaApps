use super::*;
use std::cell::{Cell, RefCell};

#[test]
fn shared_lock_serializes_only_the_addressed_channel() {
    assert_eq!(ALL.map(Zone::key), ["mouse", "keyboard", "dock"]);
    let name = format!("Test.HID.{}", std::process::id());
    let held = device_lock(&name).unwrap();
    let other = || std::thread::scope(|s| s.spawn(|| device_lock(&name).is_ok()).join().unwrap());
    assert!(!other());
    drop(held);
    assert!(other());
}

#[test]
fn live_selection_then_only_volatile_rows_for_each_device() {
    for zone in ALL {
        let packets = RefCell::new(Vec::new());
        let session = Session {
            zone,
            exchange: |req: &Packet| {
                assert_eq!(req[89], checksum(req));
                assert_eq!(req[7], 15);
                packets.borrow_mut().push(*req);
                Ok(vec![1, zone.led(false), 255])
            },
        };
        session.frame([4, 8, 90], true).unwrap();
        session.frame([0, 31, 255], false).unwrap();
        let log = packets.borrow();
        let (rows, width) = if zone == Zone::Keyboard {
            (6, 22)
        } else {
            (1, 1)
        };
        assert_eq!(log.len(), 2 + rows * 2);
        assert_eq!(&log[0][6..11], &[3, 15, 0x84, 1, zone.led(false)]);
        assert_eq!(
            &log[1][6..21],
            &[12, 15, 2, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        for (i, p) in log[2..].iter().enumerate() {
            if zone != Zone::Keyboard {
                assert_eq!(p[2], 0x3f);
            } else {
                assert!(p[2] < 31);
            }
            assert_eq!(
                &p[6..14],
                &[71, 15, 3, 0, 0, (i % rows) as u8, 0, width - 1]
            );
            let end = 14 + 3 * usize::from(width);
            let color = if i < rows { [4, 8, 90] } else { [0, 31, 255] };
            assert!(p[14..end].as_chunks::<3>().0.iter().all(|c| *c == color));
            assert!(p[end..89].iter().all(|v| *v == 0));
        }
    }
}

#[test]
fn static_writes_deduplicate_and_read_back_on_exact_led() {
    for zone in ALL {
        let (rd, wr) = match zone {
            Zone::Mouse => (4, 4),
            Zone::Keyboard => (5, 5),
            Zone::Dock => (5, 0),
        };
        let brightness = Cell::new(0);
        let effect = RefCell::new(vec![0, rd, 3, 0, 0, 0]);
        let writes = Cell::new(0);
        let session = Session {
            zone,
            exchange: |req: &Packet| {
                assert_eq!(req[7], 15);
                match req[8] {
                    0x84 => return Ok(vec![1, rd, brightness.get()]),
                    0x82 => return Ok(effect.borrow().clone()),
                    2 => {
                        assert_eq!(&req[9..18], &[1, wr, 1, 0, 0, 1, 77, 125, 240]);
                        let mut data = req[9..18].to_vec();
                        data[..2].copy_from_slice(&[0, rd]);
                        effect.replace(data);
                    }
                    4 => {
                        assert_eq!(&req[9..12], &[1, wr, 255]);
                        brightness.set(req[11]);
                    }
                    _ => panic!("unexpected command"),
                }
                writes.set(writes.get() + 1);
                Ok(vec![])
            },
        };
        session.apply_static([77, 125, 240], false).unwrap();
        session.apply_static([77, 125, 240], false).unwrap();
        assert_eq!(writes.get(), 2);
        session.apply_static([77, 125, 240], true).unwrap();
        assert_eq!(writes.get(), 3);
    }
}

#[test]
fn reads_only_status_and_battery_never_claim_hidden_static_color() {
    let session = Session {
        zone: Zone::Mouse,
        exchange: |req: &Packet| {
            Ok(match (req[7], req[8]) {
                (15, 0x84) => vec![1, 4, 255],
                (15, 0x82) => vec![0, 4, 1, 0, 0, 1, 11, 12, 13],
                (7, 0x80) => vec![0, 245],
                (7, 0x84) => vec![0, 1],
                _ => panic!("unexpected write"),
            })
        },
    };
    let status = session.status(false).unwrap();
    assert_eq!(status["rgb"], json!([11, 12, 13]));
    assert_eq!(status["battery"], 96);
    assert_eq!(status["charging"], true);
    let status = session.status(true).unwrap();
    assert_eq!(status["effect"], "Direct");
    assert!(status["rgb"].is_null());
    assert!(session.command(4, 5, 7, &[]).is_err());
}

#[test]
fn no_writes_on_wrong_zone_and_no_replay_after_failure() {
    let count = Cell::new(0);
    let session = Session {
        zone: Zone::Keyboard,
        exchange: |req: &Packet| {
            count.set(count.get() + 1);
            ensure!(req[8] == 0x84, "unexpected write");
            Ok(vec![1, 4, 255])
        },
    };
    assert!(session.frame([1; 3], true).is_err());
    assert!(session.apply_static([1; 3], false).is_err());
    assert_eq!(count.get(), 3); // one frame probe and two read-only preflight attempts
    for fail in 1..=8 {
        count.set(0);
        let session = Session {
            zone: Zone::Keyboard,
            exchange: |_: &Packet| {
                count.set(count.get() + 1);
                ensure!(count.get() != fail, "busy");
                Ok(vec![1, 5, 255])
            },
        };
        assert!(session.frame([1; 3], true).is_err());
        assert_eq!(count.get(), fail);
    }
}

#[test]
fn settle_even_if_custom_effect_is_unreadable_then_read_from_a_fresh_session() {
    for zone in ALL {
        let writes = Cell::new(0);
        let effect_reads = Cell::new(0);
        let exchange = |req: &Packet| {
            let led = zone.led(false);
            assert_eq!(req[7], 15);
            match req[8] {
                0x84 => Ok(vec![1, led, 255]),
                0x82 => {
                    // This device cannot report an effect until it has left
                    // volatile mode. A competing scan spoils the first reply.
                    assert_eq!(writes.get(), 1);
                    effect_reads.set(effect_reads.get() + 1);
                    ensure!(effect_reads.get() > 1, "simulated scan");
                    Ok(vec![1, led, 1, 0, 0, 1, 2, 47, 181])
                }
                2 => {
                    assert_eq!(&req[9..18], &[1, zone.led(true), 1, 0, 0, 1, 2, 47, 181]);
                    writes.set(writes.get() + 1);
                    Ok(vec![])
                }
                _ => panic!("unexpected command"),
            }
        };
        Session { zone, exchange }
            .apply_static([2, 47, 181], true)
            .unwrap();
        let reopened = Session { zone, exchange };
        assert!(reopened.read().unwrap().matches([2, 47, 181]));
        assert_eq!(writes.get(), 1);
    }
}

#[test]
fn interrupted_commit_never_replays_persistent_write() {
    let writes = Cell::new(0);
    let session = Session {
        zone: Zone::Keyboard,
        exchange: |req: &Packet| match req[8] {
            0x84 => Ok(vec![1, 5, 255]),
            2 => {
                writes.set(writes.get() + 1);
                anyhow::bail!("no acknowledgement")
            }
            _ => panic!("unexpected transaction"),
        },
    };
    assert!(session.apply_static([2, 47, 181], true).is_err());
    assert_eq!(writes.get(), 1);
}

#[test]
fn no_false_verification_on_static_ack() {
    let session = Session {
        zone: Zone::Dock,
        exchange: |req: &Packet| {
            Ok(match req[8] {
                0x84 => vec![1, 5, 255],
                0x82 => vec![0, 5, 1, 0, 0, 1, 11, 12, 13],
                2 => vec![],
                _ => panic!("unexpected command"),
            })
        },
    };
    assert!(session.apply_static([8; 3], false).is_err());
}

#[test]
fn validate_reply_before_decoding() {
    let mut request = [0; 91];
    request[2] = 0x3f;
    request[6..12].copy_from_slice(&[3, 15, 0x84, 1, 5, 0]);
    let mut reply = request;
    reply[11] = 255;
    reply[89] = checksum(&reply);
    reply[1] = 1;
    assert_eq!(response(&request, &reply).unwrap(), None);
    reply[1] = 2;
    assert_eq!(response(&request, &reply).unwrap().unwrap(), &[1, 5, 255]);
    for i in [0, 1, 2, 6, 7, 8, 11, 89] {
        let mut bad = reply;
        bad[i] ^= 0x80;
        assert!(response(&request, &bad).is_err());
    }
}

#[test]
fn unrelated_targets_bypass_the_usb_adapter() {
    let colors = json!({"board":"#012345"});
    assert!(apply_live(&colors).is_empty());
    assert!(apply(&colors, OutputGuard::Normal).is_empty());
    assert!(require_known(&colors, &TestDevices::default()).is_ok());
}
