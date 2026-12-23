//! Optional: Klaus Dormann's 6502 functional test.
//! KLAUS=/path/6502_functional_test.bin cargo test --release
use tap2prg_core::machine::Machine;
use tap2prg_core::tap::Tap;

#[test]
fn functional_test() {
    let Ok(f) = std::env::var("KLAUS") else { return };
    let d = std::fs::read(f).unwrap();
    let tap = Tap { version: 1, pulses: vec![1000], time: vec![0, 1000], truncated: false, sides: vec![] };
    let mut m = Machine::new(&tap, &[], 0);
    m.ram.copy_from_slice(&d);
    // flat RAM: all banks off
    m.ram[0] = 0xff;
    m.ram[1] = 0x20;
    m.cia1.mask = 0;
    m.r.pc = 0x0400;
    m.r.p |= 4;
    loop {
        let pc = m.r.pc;
        m.step();
        if m.r.pc == pc || m.halt.is_some() {
            break;
        }
    }
    assert_eq!(m.r.pc, 0x3469, "trap at {:04x}", m.r.pc);
}
