use super::*;
use std::cell::{Cell, RefCell};

// Only inert values. No WMI, local system service or hardware in these tests.
const CHASSIS: Curve = Curve {
    source: 28,
    mode: 64,
    temp: [20, 65, 70, 100],
    duty: [51, 178, 255, 255],
    critical: [125, 1, 255],
};
const CHASSIS_1: Curve = Curve {
    temp: [30, 70, 70, 100],
    duty: [153, 255, 255, 255],
    ..CHASSIS
};
const FULL: Curve = Curve {
    temp: [0, 100, 100, 100],
    duty: [255; 4],
    critical: [100, 1, 255],
    ..CHASSIS
};
struct Fake {
    curve: Cell<Curve>,
    busy: Cell<bool>,
    fail_after: Cell<Option<usize>>,
    trace: RefCell<Vec<(u8, u8)>>,
}
impl Read for Fake {
    fn byte(&self, bank: u8, index: u8) -> Result<u8> {
        if bank == 4 && matches!(index, 0xc6 | 0xc7) {
            return Ok(4);
        }
        assert_eq!(bank, 8);
        let c = self.curve.get();
        Ok(match index {
            0 => c.source,
            2 => c.mode,
            0x21..=0x24 => c.temp[(index - 0x21) as usize],
            0x27..=0x2a => c.duty[(index - 0x27) as usize],
            0x35..=0x37 => c.critical[(index - 0x35) as usize],
            _ => panic!("Lecture inattendue"),
        })
    }
}
impl Bus for Fake {
    fn guard(&self) -> Result<()> {
        ensure!(!self.busy.get(), "conflit");
        Ok(())
    }
    fn write(&self, bank: u8, index: u8, data: u8) -> Result<()> {
        assert_eq!(bank, 8);
        assert!(super::super::writable(bank, index, data));
        let mut c = self.curve.get();
        c.duty[(index - 0x27) as usize] = data;
        assert!(c.duty.is_sorted());
        assert!(
            c.duty
                .iter()
                .zip(CHASSIS.duty)
                .all(|(&x, floor)| x >= floor)
        );
        self.curve.set(c);
        self.trace.borrow_mut().push((index, data));
        if self.fail_after.get() == Some(self.trace.borrow().len()) {
            self.fail_after.set(None);
            bail!("Acquittement perdu");
        }
        Ok(())
    }
}
fn output() -> Output<Fake, ()> {
    let io = Fake {
        curve: Cell::new(CHASSIS),
        busy: Cell::new(false),
        fail_after: Cell::new(None),
        trace: RefCell::new(Vec::new()),
    };
    let original = baseline(&io, 8).unwrap();
    Output {
        io,
        bank: 8,
        channel: Channel::Cha3,
        original,
        current: original,
        attempted: None,
        rotation: Rotation::default(),
        _lock: (),
    }
}
#[test]
fn disconnect_or_zero_rpm_is_only_a_loss_after_a_measured_rotation() {
    let start = Instant::now();
    let mut tach = Rotation::default();
    tach.observe(start, Some(0)).unwrap();
    tach.observe(start + Duration::from_secs(9), None).unwrap();
    tach.observe(start + Duration::from_secs(10), Some(1000))
        .unwrap();
    tach.observe(start + Duration::from_secs(11), Some(0))
        .unwrap();
    tach.observe(start + Duration::from_secs(15), Some(1100))
        .unwrap();
    tach.observe(start + Duration::from_secs(16), None).unwrap();
    assert!(
        tach.observe(start + Duration::from_secs(22), Some(0))
            .is_err()
    );
}
#[test]
fn observed_curves_are_valid_and_never_lowered() {
    for (channel, c) in [
        (Channel::Cpu, FULL),
        (Channel::Aio, FULL),
        (Channel::Cha1, CHASSIS_1),
        (Channel::Cha2, CHASSIS_1),
        (Channel::Cha3, CHASSIS),
    ] {
        for d in channel.floor()..=100 {
            let (floor, next) = c.target(channel, d).unwrap();
            assert!(floor >= 60 && floor >= d);
            assert!(next.duty.is_sorted());
            assert_eq!(
                Curve {
                    duty: c.duty,
                    ..next
                },
                c
            );
            assert!(
                next.duty
                    .iter()
                    .zip(c.duty)
                    .all(|(&a, b)| a >= b && a >= 153)
            );
            assert!(
                next.temp
                    .iter()
                    .zip(next.duty)
                    .any(|(&t, p)| t <= 70 && p == 255)
            );
        }
    }
    assert_eq!(FULL.minimum(Channel::Cpu), 100);
    assert_eq!(
        CHASSIS_1.target(Channel::Cha1, 80).unwrap().1.duty,
        [204, 255, 255, 255]
    );
    assert!(FULL.target(Channel::Aio, 99).is_err());
}
#[test]
fn only_curve_points_are_writable_and_bad_modes_fail_closed() {
    for b in 0..=u8::MAX {
        for index in 0..=u8::MAX {
            let expected =
                [1, 2, 3, 8, 10].contains(&b) && [0x27, 0x28, 0x29, 0x2a].contains(&index);
            assert_eq!(super::super::writable(b, index, 255), expected);
            assert!(!super::super::writable(b, index, 50));
        }
    }
    for bad in [
        Curve { mode: 0, ..CHASSIS },
        Curve {
            source: 0,
            ..CHASSIS
        },
        Curve {
            duty: [51, 200, 180, 255],
            ..CHASSIS
        },
        Curve {
            critical: [100, 1, 110],
            ..CHASSIS
        },
        Curve {
            temp: [0, 70, 40, 100],
            ..CHASSIS
        },
    ] {
        assert!(bad.target(Channel::Cha1, 80).is_err());
    }
}
#[test]
fn full_speed_transitions_and_restore_are_ordered_and_idempotent() {
    let mut device = output();
    assert_eq!(device.set(100).unwrap(), 100);
    device.set(100).unwrap();
    device.restore().unwrap();
    device.restore().unwrap();
    assert_eq!(device.io.curve.get(), CHASSIS);
    assert_eq!(
        *device.io.trace.borrow(),
        vec![(0x28, 255), (0x27, 255), (0x27, 51), (0x28, 178)]
    );
}
#[test]
fn lost_acknowledgement_after_each_change_reconciles_exact_hardware_state() {
    for point in 1..=2 {
        let mut device = output();
        device.io.fail_after.set(Some(point));
        assert!(device.set(100).is_err());
        device.restore().unwrap();
        assert_eq!(device.io.curve.get(), CHASSIS);
    }
}
#[test]
fn competing_service_or_external_curve_never_gets_overwritten() {
    let mut device = output();
    device.set(90).unwrap();
    let count = device.io.trace.borrow().len();
    device.io.busy.set(true);
    assert!(device.set(70).is_err());
    assert!(device.restore().is_err());
    device.io.busy.set(false);
    device.io.curve.set(FULL);
    assert!(device.restore().is_err());
    assert_eq!(device.io.curve.get(), FULL);
    assert_eq!(count, device.io.trace.borrow().len());
}
