//! Looks at the whole tape and turns every program into a PRG.

use crate::image::{self, CartProgram, DiskFile};
use crate::levels;
use crate::media::{LevelSet, Medium, MAX_FILES};
use crate::freeze::{self, Built, Entry, Options, Snapshot};
use c64pack_core::pack::{self, PrgOptions, Start};
use crate::machine::{Halt, Machine, PAL_HZ};
use crate::rom;
use crate::tap::{self, Block, Tap, PAUSE};
use crate::turbo;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// original file, 1:1 from tape
    Plain,
    /// loader was executed, memory was packed into one PRG
    Built,
    /// block saved as it is, start address unknown
    Raw,
    Failed,
}

/// What a PRG is made of.
pub enum Source {
    None,
    /// finished file; `run`: starts with RUN
    File { prg: Vec<u8>, run: bool },
    Memory { snap: Box<Snapshot>, entry: Entry, low: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Prg,
    Disk,
    Cart,
}

/// Levels that the game loads later.
pub struct LevelInfo {
    pub count: usize,
    /// address of the loading routine for every level
    pub entries: Vec<u16>,
    pub disk: Result<LevelSet, String>,
    pub cart: Result<LevelSet, String>,
}

/// PRG with the wanted packing.
pub struct Output {
    /// PRG, D64, D81 or CRT
    pub prg: Vec<u8>,
    pub ext: &'static str,
    pub packed: bool,
    pub notes: Vec<String>,
}

/// One or more programs on one disk or in one cartridge.
pub fn collection(name: &str, programs: &[(&Program, &str, &Options)], format: Format) -> Result<Output, String> {
    let (mut files, mut carts, mut banks) = (Vec::new(), Vec::new(), Vec::new());
    let mut level_files = Vec::new();
    let mut out = Output { prg: vec![], ext: "prg", packed: false, notes: vec![] };
    let mut used: Vec<Vec<u8>> = Vec::new();
    for (p, title, o) in programs {
        let set = p.levels.as_ref().and_then(|l| if format == Format::Disk { l.disk.as_ref() } else { l.cart.as_ref() }.ok());
        let mut code = Vec::new();
        if let Some(s) = set {
            if format == Format::Disk {
                if level_files.len() + s.len() > MAX_FILES {
                    return Err("Zu viele Level für eine Diskette / too many levels for one disk".into());
                }
                let (c, f) = s.disk(level_files.len());
                code = c;
                level_files.extend(f);
            } else {
                let (c, b) = s.cart(1 + banks.len() / 0x2000);
                code = c;
                banks.extend(b);
            }
        } else if p.levels.is_some() {
            out.notes.push(if format == Format::Disk { "nolevels:CRT" } else { "nolevels:D64" }.into());
        }
        let r = p.render_with(o, &code)?;
        out.packed |= r.packed;
        for n in r.notes {
            if !out.notes.contains(&n) {
                out.notes.push(n);
            }
        }
        let mut n = image::disk_name(title, 16);
        let mut i = 2;
        while used.contains(&n) {
            n = image::disk_name(title, 13);
            n.extend(format!(" {}", i).bytes());
            i += 1;
        }
        used.push(n.clone());
        files.push(DiskFile { name: n, data: r.prg.clone() });
        carts.push(CartProgram { name: title.to_string(), prg: r.prg });
    }
    if format == Format::Disk {
        files.extend(level_files.into_iter().map(|f| DiskFile { name: vec![f.0], data: f.1 }));
        let (d, ext) = image::disk(name, &files)?;
        out.prg = d;
        out.ext = ext;
    } else {
        out.prg = image::cartridge(name, &carts, &banks)?;
        out.ext = "crt";
    }
    Ok(out)
}

impl Program {
    /// Only this program.
    pub fn render_as(&self, name: &str, format: Format, o: &Options) -> Result<Output, String> {
        match format {
            Format::Prg => self.render(o),
            _ => collection(name, &[(self, name, o)], format),
        }
    }
    pub fn render(&self, o: &Options) -> Result<Output, String> {
        self.render_with(o, &[])
    }
    fn render_with(&self, o: &Options, code: &[(u16, Vec<u8>)]) -> Result<Output, String> {
        match &self.source {
            Source::None => Err("Kein PRG vorhanden / no PRG available".into()),
            // the menu needs the unpacker of the memory version
            Source::File { prg, run: true } if o.menu.as_ref().map_or(false, |m| !m.items.is_empty()) => {
                let b = freeze::build(&Snapshot::from_file(prg), Entry::Basic, false, o)?;
                Ok(Output { ext: "prg", prg: b.prg, packed: b.packed, notes: b.notes })
            }
            Source::File { prg, run } => {
                if !o.pack || !run {
                    let notes = if o.pack { vec!["packstart".into()] } else { vec![] };
                    return Ok(Output { ext: "prg", prg: prg.clone(), packed: false, notes });
                }
                let opts = PrgOptions { mode: o.mode, start: Start::Basic, final01: 0x37, effect: o.effect, text: o.text.clone() };
                freeze::check_options(o)?;
                let r = match pack::pack_prg(prg, &opts) {
                    Ok(r) => r,
                    // not possible for this file: keep the original
                    Err(e) => return Ok(Output { ext: "prg", prg: prg.clone(), packed: false, notes: vec![format!("error:{}", e)] }),
                };
                Ok(Output { ext: "prg", prg: r.file, packed: true, notes: r.warnings.into_iter().map(|w| format!("error:{}", w)).collect() })
            }
            Source::Memory { snap, entry, low } => {
                let b = build_with(snap, *entry, *low, o, code)?;
                Ok(Output { ext: "prg", prg: b.prg, packed: b.packed, notes: b.notes })
            }
        }
    }
}

pub struct Program {
    pub source: Source,
    pub name: String,
    pub status: Status,
    /// "kernal", "turbo", "turbotape"
    pub loader: &'static str,
    pub first_pulse: usize,
    pub last_pulse: usize,
    pub t0: f64,
    pub t1: f64,
    pub prg: Vec<u8>,
    pub load: u16,
    pub end: u32,
    /// start address (None: RUN)
    pub entry: Option<u16>,
    /// memory areas of the program
    pub areas: Vec<(u32, u32)>,
    pub parts: usize,
    /// checksum of KERNAL blocks ok
    pub ok: bool,
    /// index of an identical earlier program
    pub copy_of: Option<usize>,
    pub notes: Vec<String>,
    pub levels: Option<LevelInfo>,
}

pub struct Segment {
    pub t0: f64,
    pub t1: f64,
    /// "kernal", "turbo", "pause"
    pub kind: &'static str,
}

pub struct TapeInfo {
    pub version: u8,
    pub pulses: usize,
    pub seconds: f64,
    /// start of every further side
    pub sides: Vec<f64>,
    pub segments: Vec<Segment>,
    /// pulse lengths in 8 cycle steps
    pub histogram: Vec<u32>,
    pub programs: Vec<Program>,
}

fn sec(t: u64) -> f64 {
    t as f64 / PAL_HZ as f64
}

pub fn analyze(file: &[u8], progress: &mut dyn FnMut(f64)) -> Result<TapeInfo, String> {
    analyze_tapes(&[file], progress)
}

/// Several sides or tapes of one game.
pub fn analyze_tapes(files: &[&[u8]], progress: &mut dyn FnMut(f64)) -> Result<TapeInfo, String> {
    let tap = Tap::join(files.iter().map(|f| Tap::parse(f)).collect::<Result<Vec<_>, _>>()?);
    let blocks = tap::kernal_blocks(&tap.pulses);
    let n = tap.pulses.len();
    let mut programs: Vec<Program> = Vec::new();
    let mut pos = 0;
    while let Some(h) = blocks.iter().find(|b| b.start >= pos && b.header().map_or(false, |h| h.kind == 1 || h.kind == 3)) {
        progress(h.start as f64 / n as f64);
        for t in turbo::find(&tap.pulses, pos, h.start) {
            programs.push(turbo_file(&tap, t));
        }
        let mut p = convert(&tap, &blocks, h, &mut |x| progress(x));
        let next = blocks.iter().find(|b| b.start >= p.last_pulse.max(h.end) && b.header().is_some()).map_or(n, |b| b.start);
        find_levels(&tap, &blocks, &mut p, next, &mut |x| progress(x));
        pos = p.last_pulse.max(h.end);
        // a lot of data left that belongs to this program: more levels
        let rest: u64 = tap.pulses[pos.min(next)..next].iter().filter(|x| **x < 1100).map(|x| *x as u64).sum();
        if p.status == Status::Built && rest > 40 * PAL_HZ {
            p.notes.push(if p.levels.is_some() { "levelsmore" } else { "multiload" }.into());
        }
        programs.push(p);
    }
    for t in turbo::find(&tap.pulses, pos, n) {
        programs.push(turbo_file(&tap, t));
    }
    for i in 1..programs.len() {
        if programs[i].status != Status::Failed {
            programs[i].copy_of = (0..i).find(|&j| programs[j].copy_of.is_none() && programs[j].prg == programs[i].prg);
        }
    }
    // an empty name on the tape gets a useful one
    let mut histogram = vec![0u32; 128];
    for p in &tap.pulses {
        histogram[(*p / 8).min(127) as usize] += (*p < 1016) as u32;
    }
    let sides = tap.sides.iter().map(|s| sec(tap.time[*s])).collect();
    Ok(TapeInfo { sides, version: tap.version, pulses: n, seconds: sec(tap.time[n]), segments: segments(&tap, &blocks), histogram, programs })
}

fn segments(tap: &Tap, blocks: &[Block]) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut a = 0;
    for i in 0..=tap.pulses.len() {
        if i == tap.pulses.len() || tap.pulses[i] > PAUSE {
            if i - a > 100 {
                let kernal = blocks.iter().any(|b| b.start < i && b.end > a);
                out.push(Segment { t0: sec(tap.time[a]), t1: sec(tap.time[i]), kind: if kernal { "kernal" } else { "turbo" } });
            }
            if i < tap.pulses.len() && tap.pulses[i] > 200_000 {
                out.push(Segment { t0: sec(tap.time[i]), t1: sec(tap.time[i + 1]), kind: "pause" });
            }
            a = i + 1;
        }
    }
    out
}

fn turbo_file(tap: &Tap, t: turbo::TurboFile) -> Program {
    let mut prg = t.start.to_le_bytes().to_vec();
    prg.extend(&t.data);
    let end = t.start as u32 + t.data.len() as u32;
    Program {
        source: Source::File { prg: prg.clone(), run: t.start == 0x0801 },
        name: tap::petscii(&t.name),
        status: if t.start == 0x0801 { Status::Plain } else { Status::Raw },
        loader: "turbotape",
        first_pulse: t.start_pulse,
        last_pulse: t.end_pulse,
        t0: sec(tap.time[t.start_pulse]),
        t1: sec(tap.time[t.end_pulse]),
        prg,
        load: t.start,
        end,
        entry: None,
        areas: vec![(t.start as u32, end)],
        parts: 1,
        ok: t.ok,
        copy_of: None,
        levels: None,
        notes: if t.ok { vec![] } else { vec!["checksum".into()] },
    }
}

/// Emulated time without tape activity after which loading is finished.
const IDLE: u64 = 14 * PAL_HZ;
const IDLE_MORE: u64 = 45 * PAL_HZ;
/// "Press a key / fire" pages between two parts: play the user while the tape
/// stands still. Returns the time without tape activity.
fn operate(m: &mut Machine) -> u64 {
    let idle = m.cyc.saturating_sub(m.last_active);
    let step = idle / (PAL_HZ / 4);
    m.press = idle > 5 * PAL_HZ && step & 3 == 0;
    // later also up/down, left/right (selections)
    m.joy = if idle > IDLE && step & 3 == 2 { [1, 2, 4, 8][(step / 4 % 4) as usize] } else { 0 };
    idle
}

/// Play the first 40 seconds with and without what the loader left in
/// $0200-$03FF. A difference means that the program still needs it.
fn uses_loader(start: &Machine, snap: &Snapshot) -> bool {
    let play = |wipe: bool| {
        let mut m = start.clone();
        for a in (0x0200..0x0314).chain(0x0334..0x0400) {
            if wipe && m.wrote[a] != 0 && !freeze::low_var(snap, a) {
                m.ram[a] = 0;
            }
        }
        m.last_active = m.cyc;
        let end = m.cyc + 40 * PAL_HZ;
        let mut n = 0u32;
        while m.halt.is_none() && m.cyc < end {
            m.step();
            n = n.wrapping_add(1);
            if n & 0xfff == 0 {
                operate(&mut m);
            }
        }
        m
    };
    let (a, b) = (play(false), play(true));
    a.r.pc != b.r.pc || a.cyc != b.cyc || a.ram[0x0400..] != b.ram[0x0400..]
}
/// PRG from the memory with some changes (loading routine).
fn build_with(snap: &Snapshot, entry: Entry, low: bool, o: &Options, code: &[(u16, Vec<u8>)]) -> Result<Built, String> {
    if code.is_empty() {
        return freeze::build(snap, entry, low, o);
    }
    let mut s = snap.clone();
    for (a, d) in code {
        s.patch(*a, d);
    }
    freeze::build(&s, entry, low, o).or_else(|e| if low { Err(e) } else { freeze::build(&s, entry, true, o) })
}

/// Levels between the end of the first loading and the pulse `next`.
fn find_levels(tap: &Tap, blocks: &[Block], p: &mut Program, next: usize, progress: &mut dyn FnMut(f64)) {
    let Source::Memory { snap, entry: Entry::Jump, low } = &p.source else { return };
    let fits = |code: &[(u16, Vec<u8>)]| build_with(snap, Entry::Jump, *low, &Options::default(), code).map(|_| ());
    let pos = p.last_pulse.min(next);
    let rest: u64 = tap.pulses[pos..next].iter().filter(|x| **x < 1100).map(|x| *x as u64).sum();
    if rest < 15 * PAL_HZ {
        return;
    }
    // the tape ends where the next program begins
    let short = Tap { version: tap.version, pulses: tap.pulses[..next].to_vec(), time: tap.time[..=next].to_vec(), truncated: false, sides: vec![] };
    // The same run as in convert(). First from the last pulse, but not later
    // than the start of the program; if that does not lead far, a bit later.
    let begin = snap.cyc;
    let state = |later: bool| {
        let mut m = Machine::new(&short, blocks, p.first_pulse);
        rom::start(&mut m);
        let (mut n, mut stop) = (0u32, u64::MAX);
        let mut early: Option<Vec<u8>> = None;
        let mut first = None;
        while m.halt.is_none() && m.cyc < stop {
            if m.pos >= pos && stop == u64::MAX {
                let t = m.cyc + PAL_HZ / 5;
                stop = if later { t.max(begin) } else { t.min(begin.max(m.cyc + 1)) };
            }
            if early.is_none() && m.cyc >= begin {
                first = Some(m.clone());
                early = Some(std::mem::replace(&mut m.wrote, vec![0; 0x10000]));
            }
            m.step();
            n = n.wrapping_add(1);
            if n & 0xfff == 0 {
                operate(&mut m);
            }
        }
        m.press = false;
        m.joy = 0;
        let pre = if early.is_some() { m.wrote.clone() } else { vec![0; 0x10000] };
        if let Some(e) = early {
            m.wrote.iter_mut().zip(e).for_each(|(a, b)| *a |= b);
        }
        let first = first.unwrap_or_else(|| m.clone());
        (m, first, pre)
    };
    let total = tap.pulses.len() as f64;
    let mut best = None;
    let mut reached = pos;
    for later in [false, true] {
        let (m, first, pre) = state(later);
        if m.halt.is_some() {
            continue;
        }
        let Some(l) = levels::find(&m, &mut |i| progress((pos as f64 + (next - pos) as f64 * (i as f64 / (i as f64 + 4.0))) / total)) else { continue };
        // the first jump must survive until the first call
        let h = l.calls[0].hook as usize;
        let to = l.calls.last().unwrap().to_pulse;
        if pre[h..h + 3].iter().all(|w| *w == 0) && to > reached {
            reached = to;
            best = Some((l.calls.iter().map(|c| c.entry).collect::<Vec<_>>(), LevelSet::new(&l, &m, &first, &pre, Medium::Disk, &fits), LevelSet::new(&l, &m, &first, &pre, Medium::Cart, &fits)));
        }
        if tap.time[next] - tap.time[reached.min(next)] < 40 * PAL_HZ {
            break;
        }
    }
    let Some((entries, disk, cart)) = best else { return };
    let count = [&disk, &cart].iter().filter_map(|s| s.as_ref().ok()).map(|s| s.len()).max().unwrap_or(entries.len());
    p.levels = Some(LevelInfo { count, entries, disk, cart });
    p.last_pulse = reached;
    p.t1 = sec(tap.time[p.last_pulse]);
}

/// Jumps into code that the program itself has written since `start`.
fn later_starts<'a>(start: &Machine<'a>) -> Vec<Machine<'a>> {
    let mut m = start.clone();
    let mut old = m.ram.clone();
    let mut v = Vec::new();
    let end = m.cyc + 60 * PAL_HZ;
    while m.halt.is_none() && m.cyc < end && v.len() < 8 {
        let from = m.r.pc;
        m.jumped = false;
        m.step();
        let pc = m.r.pc as usize;
        if pc >= 0x0400 && (pc < from as usize || pc > from as usize + 3) && !m.rom_at(m.r.pc) {
            let new = (pc..(pc + 24).min(0x10000)).filter(|a| m.ram[*a] != old[*a]).count();
            if new > 12 {
                v.push(m.clone());
                old = m.ram.clone();
            }
        }
    }
    v
}
const MAX_TIME: u64 = 45 * 60 * PAL_HZ;

fn convert(tap: &Tap, blocks: &[Block], head: &Block, progress: &mut dyn FnMut(f64)) -> Program {
    let hd = head.header().unwrap();
    let total = tap.pulses.len() as f64;
    let begin = head.start;

    // ---- pass 1: let the loader run until the tape is not used any more
    let mut m = Machine::new(tap, blocks, begin);
    rom::start(&mut m);
    let mut n = 0u32;
    while m.halt.is_none() {
        m.step();
        n = n.wrapping_add(1);
        if n & 0xfff == 0 {
            let idle = operate(&mut m);
            // a lot of tape left: try to get past a title or a selection
            let more = m.turbo_pulses > 0 && tap.time[tap.pulses.len()] - tap.time[m.pos] > 60 * PAL_HZ;
            let left = tap.time[tap.pulses.len()] - tap.time[m.pos] > 3 * PAL_HZ;
            if idle > if more { IDLE_MORE } else if left { IDLE + 8 * PAL_HZ } else { IDLE } || m.cyc > MAX_TIME {
                break;
            }
            if n & 0xfffff == 0 {
                progress(m.pos as f64 / total);
            }
        }
    }
    let t_last = m.last_active;
    let end_pos = m.last_active_pos;
    let (h1, turbo_used, parts) = (m.halt.clone(), m.turbo_pulses > 0, m.loads.len());
    let datafile = m.notes.iter().any(|n| n == "datafile");
    let checks = m.loads.iter().all(|l| l.ok);
    let loads = m.loads.clone();

    let mut p = Program {
        source: Source::None,
        name: tap::petscii(&hd.name),
        status: Status::Failed,
        loader: if turbo_used { "turbo" } else { "kernal" },
        first_pulse: begin,
        last_pulse: end_pos.max(head.end),
        t0: sec(tap.time[begin]),
        t1: sec(tap.time[end_pos.max(head.end)]),
        prg: vec![],
        load: 0,
        end: 0,
        entry: None,
        areas: vec![],
        parts,
        ok: checks,
        copy_of: None,
        levels: None,
        notes: vec![],
    };
    if !checks {
        p.notes.push("checksum".into());
    }
    if datafile {
        p.notes.push("datafile".into());
    }
    if parts == 0 {
        p.notes.push("nodata".into());
        return p;
    }

    // ---- pass 2: same run again, stop at the first new code after loading
    let mut m = Machine::new(tap, blocks, begin);
    rom::start(&mut m);
    let mut n = 0u32;
    while m.halt.is_none() && m.cyc < t_last {
        m.step();
        n = n.wrapping_add(1);
        if n & 0xfff == 0 {
            operate(&mut m);
        }
    }
    m.press = false;
    m.joy = 0;
    m.ran_epoch = false;
    let ran = std::mem::take(&mut m.ran);
    m.ran = ran.clone();
    let plain = |m: &Machine| -> Option<(u16, u16)> {
        let mut l = m.loads.last()?.clone();
        let a = freeze::areas(m, 0x0400);
        if turbo_used {
            // file from a turbo loader that is started with RUN
            l.start = 0x0801;
            l.end = m.peek16(0x2d);
        }
        (a.len() == 1 && a[0].0 == 0x0801 && l.start == 0x0801 && a[0].1 <= l.end as u32).then_some((l.start, l.end))
    };
    let mut plain_file = if turbo_used { None } else { plain(&m) };
    let mut checked = false;
    let mut basic_start: Option<Machine> = plain_file.map(|_| m.clone());
    // (machine at the start of the program, kind, low memory still needed)
    let mut found: Option<(Machine, Entry, bool)> = None;
    let mut limit = m.cyc + 8 * PAL_HZ;
    let mut jumped = m.jumped;
    let mut watching = false;
    let mut from = m.r.pc;
    let mut weak_start = true;
    while plain_file.is_none() && m.cyc < limit.min(t_last + 30 * PAL_HZ) {
        let from_basic = m.run_event.map_or(false, |r| r.0 >= t_last);
        if let Some(h) = &m.halt {
            if found.is_none() && matches!(h, Halt::BasicProgram | Halt::Ready) && from_basic {
                found = Some((m.clone(), Entry::Basic, false));
            }
            break;
        }
        if from_basic && !checked {
            checked = true;
            plain_file = plain(&m);
            basic_start = Some(m.clone());
            continue;
        }
        let pc = m.r.pc;
        // the loader (below $0400) is still working: the last start was only
        // a subroutine
        if found.as_ref().map_or(false, |f| !f.2) && (2..0x0400).contains(&pc) && !m.fresh[pc as usize] {
            watching = false;
            if let Some(f) = &mut found {
                f.2 = true;
            }
            limit = limit.max(m.cyc + 8 * PAL_HZ);
        }
        if !watching && (jumped || m.jumped || from_basic) && !ran[pc as usize] && pc >= 0x0400 && !m.rom_at(pc) && m.wrote[pc as usize] != 0 {
            let keep = found.as_ref().map_or(0, |f| f.0.cyc);
            // a later start only counts when the loader itself jumps there
            let near_ran = |pc: u16| (pc.saturating_sub(128)..pc.saturating_add(16)).any(|a| ran[a as usize]);
            let by_loader = if from == 0xa7e1 { true } else if from < 0x0400 { !m.fresh[from as usize] } else { near_ran(from) };
            if found.is_none() || (by_loader && m.cyc - keep < 8 * PAL_HZ) {
                // right next to code of the loader: only the second choice
                let near = near_ran(pc);
                if !near || found.is_none() {
                    found = Some((m.clone(), Entry::Jump, false));
                }
                if !near {
                    watching = true;
                    limit = m.cyc + 4 * PAL_HZ;
                }
                if !near || weak_start {
                    m.fresh.fill(false);
                    weak_start = false;
                }
            }
        }
        jumped = false;
        from = m.r.pc;
        m.step();
    }

    // Some programs look at the header in the tape buffer (copy protection):
    // then the file alone is not enough.
    if let Some(b) = basic_start.as_ref().filter(|_| plain_file.is_some()) {
        let run = |wipe: bool| {
            let mut m = b.clone();
            if wipe {
                m.ram[0x033c..0x03fc].fill(0);
            }
            let end = m.cyc + 15 * PAL_HZ;
            while m.halt.is_none() && m.cyc < end {
                m.step();
            }
            (m.r.pc, m.cyc, m.halt)
        };
        if run(false) != run(true) {
            plain_file = None;
            let mut b = b.clone();
            // start of the header: type, addresses, name
            b.wrote[0x033c..0x0351].fill(1);
            found = Some((b, Entry::Basic, false));
        }
    }

    if let Some((s, e)) = plain_file {
        p.status = Status::Plain;
        p.prg = s.to_le_bytes().to_vec();
        p.prg.extend(&m.ram[s as usize..e as usize]);
        // the program may already have changed itself: use the bytes from tape
        if let Some(l) = loads.last().filter(|l| !turbo_used && l.start == s) {
            p.prg.truncate(2);
            p.prg.extend(&blocks[l.data].data);
            p.prg.truncate(2 + (e - s) as usize);
        }
        p.source = Source::File { prg: p.prg.clone(), run: true };
        p.load = s;
        p.end = e as u32;
        p.areas = vec![(s as u32, e as u32)];
        return p;
    }

    // a BASIC program that goes on after its machine code calls
    if let Some(b) = basic_start.filter(|_| found.as_ref().map_or(true, |f| m.basic.total >= f.0.basic.total + 3)) {
        found = Some((b, Entry::Basic, false));
    }

    // machine code block without any start: save the block itself
    if found.is_none() && !turbo_used && h1 == Some(Halt::Ready) {
        let l = loads.last().unwrap();
        p.status = Status::Raw;
        p.prg = l.start.to_le_bytes().to_vec();
        p.prg.extend(&blocks[l.data].data);
        p.source = Source::File { prg: p.prg.clone(), run: false };
        p.load = l.start;
        p.end = l.end as u32;
        p.areas = vec![(l.start as u32, l.end as u32)];
        p.notes.push("nostart".into());
        if blocks[l.data].data.len() < l.end.wrapping_sub(l.start) as usize && checks {
            p.ok = false;
            p.notes.push("checksum".into());
        }
        return p;
    }
    let (start, entry, low) = match found {
        Some(f) => f,
        None => {
            if !turbo_used || m.halt.is_some() {
                p.notes.push(match &m.halt {
                    Some(Halt::Jam(a)) => format!("jam:{:04X}", a),
                    Some(Halt::TapeEnd) => "tapeend".into(),
                    _ => "nostart".into(),
                });
                return p;
            }
            p.notes.push("guess".into());
            (m, Entry::Jump, true)
        }
    };
    let snap = Snapshot::new(&start);
    let mut low = low;
    let mut built = Err(String::new());
    if entry == Entry::Jump && !low && uses_loader(&start, &snap) {
        // the game calls something that the loader left below $0400
        built = freeze::build(&snap, entry, true, &Options::default());
        low = built.is_ok();
    }
    if built.is_err() {
        built = freeze::build(&snap, entry, low, &Options::default());
    }
    // Packed data is still packed here and cannot be made smaller: go on until
    // the program has unpacked itself.
    let mut start = start;
    let mut entry = entry;
    if built.is_err() && entry == Entry::Jump {
        for m in later_starts(&start) {
            let b = freeze::build(&Snapshot::new(&m), entry, false, &Options::default());
            if b.is_ok() {
                (built, start, low, entry) = (b, m, false, Entry::Jump);
                break;
            }
        }
    }
    let snap = Snapshot::new(&start);
    match built {
        Ok(Built { prg, areas, entry: at, notes, .. }) => {
            p.status = Status::Built;
            p.load = 0x0801;
            p.end = 0x0801 + prg.len() as u32 - 2;
            p.prg = prg;
            p.areas = areas;
            p.entry = at;
            // building notes come with every render
            let _ = notes;
            p.source = Source::Memory { snap: Box::new(snap), entry, low };
        }
        Err(e) => p.notes.push(format!("error:{}", e)),
    }
    p
}
