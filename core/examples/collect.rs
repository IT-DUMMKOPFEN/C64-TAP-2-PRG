//! All programs of a tape in one file:
//! collect side1.tap,side2.tap name out disk|cart
use tap2prg_core::{analyze_tapes, collection, Format, Options, Status};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let files: Vec<Vec<u8>> = a[1].split(',').map(|f| std::fs::read(f).unwrap()).collect();
    let r = analyze_tapes(&files.iter().map(|f| &f[..]).collect::<Vec<_>>(), &mut |_| {}).unwrap();
    let o = Options::default();
    let list: Vec<_> = r.programs.iter().filter(|p| p.copy_of.is_none() && p.status != Status::Failed).map(|p| (p, p.name.as_str(), &o)).collect();
    let x = collection(&a[2], &list, if a[4] == "disk" { Format::Disk } else { Format::Cart }).unwrap();
    std::fs::write(format!("{}.{}", a[3], x.ext), x.prg).unwrap();
    println!("{} programs, {:?}", list.len(), x.notes);
}
