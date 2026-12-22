//! cargo run --release -p tap2prg-core --example convert -- tape.tap [output folder] [no|strong|fast] [none|border|text|both] [text] [cheats]
use tap2prg_core::{analyze, Effect, Mode, Options};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let get = |i: usize| a.get(i).map(|s| s.as_str()).unwrap_or("");
    let o = Options {
        pack: get(3) != "no",
        mode: if get(3) == "fast" { Mode::Fast } else { Mode::Strong },
        effect: match get(4) {
            "border" => Effect::Border,
            "text" => Effect::Text,
            "both" => Effect::Both,
            _ => Effect::None,
        },
        text: get(5).to_string(),
        menu: None,
    };
    let r = analyze(&std::fs::read(&a[1]).unwrap(), &mut |_| {}).unwrap();
    println!("{} : v{} {} pulses {:.0}s", a[1], r.version, r.pulses, r.seconds);
    for (i, p) in r.programs.iter().enumerate() {
        println!("  {} '{}' {:?} {} {:.0}-{:.0}s ok {} entry {:04X?} copy {:?} {:?} {:04X?}", i, p.name, p.status, p.loader, p.t0, p.t1, p.ok, p.entry, p.copy_of, p.notes, p.areas);
        let mut o = o.clone();
        if get(6) == "cheats" && p.copy_of.is_none() {
            let list = tap2prg_core::cheat::search(&p.source, &|_| {}, &|| false);
            o.menu = Some(tap2prg_core::Menu {
                title: p.name.clone(),
                german: true,
                items: list.into_iter().map(|c| (format!("{:?} ${:04X}", c.kind, c.addr), c.patches)).collect(),
            });
        }
        match p.render(&o) {
            Ok(x) => {
                println!("     {} bytes packed {} {:?}", x.prg.len(), x.packed, x.notes);
                if !get(2).is_empty() {
                    std::fs::write(format!("{}/{}.prg", get(2), i), &x.prg).unwrap();
                }
            }
            Err(e) => println!("     {}", e),
        }
    }
}
