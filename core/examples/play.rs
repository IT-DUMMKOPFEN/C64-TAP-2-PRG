//! cargo run --release -p tap2prg-core --example play -- tape.tap [all]
//! Shows what the cheat search finds (and with "all" what it sees).
use tap2prg_core::cheat::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let r = tap2prg_core::analyze(&std::fs::read(&a[1]).unwrap(), &mut |_| {}).unwrap();
    for p in r.programs.iter().filter(|p| p.copy_of.is_none()) {
        let t = std::time::Instant::now();
        println!("== {}", p.name);
        for c in search(&p.source, &|_| {}, &|| false) {
            println!("   {:?} ${:04X} start {} score {} {:04X?}", c.kind, c.addr, c.start, c.score, c.patches);
        }
        println!("   {:.1}s", t.elapsed().as_secs_f32());
        if a.len() < 3 { continue; }
        let Some((snap, entry)) = snapshot_of(&p.source) else { continue };
        for style in STYLES {
            let run = play(&snap, entry, style, 150, 0, &[], None, &|| false);
            println!("-- {:?} {}s crashed {} events {} hits {:04X?}", style, run.seconds, run.crashed, run.watch.events.len(), run.watch.hits.keys().collect::<Vec<_>>());
            let mut by: std::collections::BTreeMap<(u16, u16), Vec<&Event>> = Default::default();
            for e in &run.watch.events { by.entry((e.addr, e.pc)).or_default().push(e); }
            for ((ad, pc), v) in by {
                if v.len() > 14 || v.windows(2).any(|w| w[1].time - w[0].time < 1_500_000) || v[0].old > 9 { continue; }
                println!("   {:04X} by {:04X}: {}", ad, pc, v.iter().take(12).map(|e| format!("{:.1}s {:02X}>{:02X}", e.time as f64 / 985248.0, e.old, e.new)).collect::<Vec<_>>().join(", "));
            }
        }
    }
}
