//! cargo run --release -p tap2prg-core --example convert -- tape.tap [output folder]
use std::time::Instant;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let d = std::fs::read(&a[1]).unwrap();
    let t = Instant::now();
    let r = tap2prg_core::analyze(&d, &mut |_| {}).unwrap();
    println!("{} : v{} {} pulses {:.0}s  ({:.1}s)", a[1], r.version, r.pulses, r.seconds, t.elapsed().as_secs_f32());
    for (i, p) in r.programs.iter().enumerate() {
        println!(
            "  {} '{}' {:?} {} {:.0}-{:.0}s parts {} ok {} ${:04X}-${:04X} entry {:04X?} copy {:?} {} bytes notes {:?}\n     areas {:04X?}",
            i, p.name, p.status, p.loader, p.t0, p.t1, p.parts, p.ok, p.load, p.end, p.entry, p.copy_of, p.prg.len(), p.notes, p.areas
        );
        if let (Some(o), false) = (a.get(2), p.prg.is_empty()) {
            std::fs::write(format!("{}/{}.prg", o, i), &p.prg).unwrap();
        }
    }
}
