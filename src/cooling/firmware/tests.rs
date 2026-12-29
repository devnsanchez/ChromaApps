use super::*;
use std::cell::Cell;

struct Snapshot([u8; 256]);
impl Read for Snapshot {
    fn byte(&self, bank: u8, index: u8) -> Result<u8> {
        assert_eq!(bank, 4);
        Ok(self.0[index as usize])
    }
}
#[test]
fn the_six_tachometers_are_not_the_order_of_the_headers() {
    let mut r = Snapshot([0; 256]);
    r.0[0x91] = 42;
    r.0[9] = 43;
    r.0[10] = 0x80;
    for (i, n) in [0xc0, 0xc2, 0xc4, 0xc6, 0xc8, 0xca, 0xce]
        .iter()
        .enumerate()
    {
        r.0[*n..*n + 2].copy_from_slice(&(710 + i as u16 * 100).to_be_bytes());
    }
    let v = readings(&r).unwrap();
    assert_eq!(v["cpu_temp"], 43.5);
    assert_eq!(v["cpu_sensor"], "TSI0");
    assert_eq!(v["cha1_rpm"], 710);
    assert_eq!(v["cpu_rpm"], 810);
    assert_eq!(v["cha2_rpm"], 910);
    assert_eq!(v["cha3_rpm"], 1010);
    assert_eq!(v["aio_rpm"], 1210);
    assert_eq!(v["cpu_opt_rpm"], 1310);
    r.0[0xce] = 255;
    r.0[9] = 0xff;
    assert!(readings(&r).is_err());
    r.0[9] = 0;
    r.0[10] = 0;
    let v = readings(&r).unwrap();
    assert_eq!(v["cpu_sensor"], "CPUTIN");
    assert_eq!(v["cpu_temp"], 42.0);
    assert!(v["cpu_opt_rpm"].is_null());
    r.0[0x91] = 0xff;
    assert!(readings(&r).is_err());
}
#[test]
fn never_combines_bytes_from_different_samples() {
    struct Racing(Cell<u8>);
    impl Read for Racing {
        fn byte(&self, _: u8, _: u8) -> Result<u8> {
            let next = self.0.get() + 1;
            self.0.set(next);
            Ok(next)
        }
    }
    let input = Racing(Cell::new(0));
    assert!(input.word(0xc0).is_err());
    assert_eq!(input.0.get(), 6);
}
