//! Cheat search: the built-in C64 plays the game (keys, random joystick)
//! and watches which counters go down.

use crate::analyze::Source;
use crate::freeze::{Entry, Snapshot};
use crate::machine::{Key, Machine, PAL_HZ};
use crate::tap::Tap;
use std::collections::BTreeMap;

/// One change in memory: address, new value.
pub type Patch = (u16, u8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Lives,
    Time,
    Collision,
    Counter,
}

#[derive(Clone, Debug)]
pub struct Cheat {
    pub kind: Kind,
    /// counter in memory (0 for collisions)
    pub addr: u16,
    /// value the counter starts with
    pub start: u8,
    /// how sure the search is (0-100)
    pub score: u32,
    pub patches: Vec<Patch>,
}

// ------------------------------------------------------------------ watching

#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub time: u64,
    /// instruction to change
    pub pc: u16,
    pub addr: u16,
    pub old: u8,
    pub new: u8,
}

#[derive(Clone, Default)]
pub struct Watch {
    pub events: Vec<Event>,
    /// how often each instruction counted
    pub per_pc: BTreeMap<u16, u32>,
    /// instructions that read $D01E/$D01F
    pub hits: BTreeMap<u16, [u8; 3]>,
    /// code around each instruction (6 bytes before, 10 from it on)
    pub code: BTreeMap<u16, [u8; 16]>,
    /// all changes of one address
    pub track: Option<u16>,
    pub changes: Vec<(u64, u8, u8)>,
    last: Option<u8>,
    /// new instructions whose code is not stored yet
    fresh: Vec<u16>,
    pc: u16,
    op: u8,
    dec: Option<(u16, u8)>,
    /// register, instruction, old, new, age
    calc: [Option<(u16, u8, u8, u8)>; 3],
}

pub fn before(m: &mut Machine) {
    let pc = m.r.pc;
    let op = m.ram[pc as usize];
    let b = |i: u16| m.ram[pc.wrapping_add(i) as usize];
    let w = |i: u16| b(i) as u16 | (b(i + 1) as u16) << 8;
    let dec = match op {
        0xc6 => Some(b(1) as u16),
        0xd6 => Some(b(1).wrapping_add(m.r.x) as u16),
        0xce => Some(w(1)),
        0xde => Some(w(1).wrapping_add(m.r.x as u16)),
        _ => None,
    }
    .filter(|a| *a < 0xd000 || *a >= 0xe000)
    .map(|a| (a, m.ram[a as usize]));
    // SBC #n, ADC #-n, DEX, DEY: remember, the store comes later
    let sub = match op {
        0xe9 | 0x69 => Some((0, m.r.a)),
        0xca => Some((1, m.r.x)),
        0x88 => Some((2, m.r.y)),
        _ => None,
    };
    let store = match op {
        0x85 => Some((0, b(1) as u16)),
        0x95 => Some((0, b(1).wrapping_add(m.r.x) as u16)),
        0x8d => Some((0, w(1))),
        0x9d => Some((0, w(1).wrapping_add(m.r.x as u16))),
        0x99 => Some((0, w(1).wrapping_add(m.r.y as u16))),
        0x86 => Some((1, b(1) as u16)),
        0x8e => Some((1, w(1))),
        0x84 => Some((2, b(1) as u16)),
        0x8c => Some((2, w(1))),
        _ => None,
    };
    let hit = matches!(op, 0xad | 0xae | 0xac | 0x2d | 0x0d | 0x4d) && (w(1) == 0xd01e || w(1) == 0xd01f) && m.bank() & 3 != 0;
    let bytes = [op, b(1), b(2)];
    let (time, old) = (m.cyc, store.map(|(_, a)| m.ram[a as usize]));
    let regs = [m.r.a, m.r.x, m.r.y];
    let t = m.watch.as_mut().unwrap();
    t.pc = pc;
    t.op = op;
    t.dec = dec;
    if hit && t.hits.insert(pc, bytes).is_none() {
        t.fresh.push(pc);
    }
    for c in t.calc.iter_mut() {
        *c = match *c {
            Some((p, o, n, age)) if age < 8 => Some((p, o, n, age + 1)),
            _ => None,
        };
    }
    if let (Some((r, a)), Some(old)) = (store, old) {
        if let Some((p, o, n, _)) = t.calc[r] {
            if o == old && n == regs[r] {
                t.note(Event { time, pc: p, addr: a, old, new: n });
                t.calc[r] = None;
            }
        }
    }
    if let Some((r, v)) = sub {
        t.calc[r] = Some((pc, v, 0, 255));
    }
}

pub fn after(m: &mut Machine) {
    let regs = [m.r.a, m.r.x, m.r.y];
    let time = m.cyc;
    let t = m.watch.as_mut().unwrap();
    if !t.fresh.is_empty() {
        // remember the code of new instructions
        for p in std::mem::take(&mut t.fresh) {
            let mut c = [0; 16];
            for (i, b) in c.iter_mut().enumerate() {
                *b = m.ram[p.wrapping_sub(6).wrapping_add(i as u16) as usize];
            }
            t.code.insert(p, c);
        }
    }
    if let Some((a, old)) = t.dec {
        t.note(Event { time, pc: t.pc, addr: a, old, new: old.wrapping_sub(1) });
    }
    if let Some(a) = t.track {
        let v = m.ram[a as usize];
        if let Some(o) = t.last {
            if o != v && t.changes.len() < 5000 {
                t.changes.push((time, o, v));
            }
        }
        t.last = Some(v);
    }
    for r in 0..3 {
        if let Some((p, o, _, 255)) = t.calc[r] {
            let n = regs[r];
            // really counted down, by a small step
            t.calc[r] = (n < o && o - n <= 16).then_some((p, o, n, 0));
        }
    }
}

impl Watch {
    fn note(&mut self, e: Event) {
        let n = self.per_pc.entry(e.pc).or_insert(0);
        *n += 1;
        if *n == 1 {
            self.fresh.push(e.pc);
        }
        // fast counters are of no interest
        if *n <= 2000 {
            self.events.push(e);
        }
    }
}

// ------------------------------------------------------------------ playing

const KEYS: [(&str, Key); 9] = [
    ("F1", Key { col: 0, row: 4, code: 133 }),
    ("F3", Key { col: 0, row: 5, code: 134 }),
    ("F5", Key { col: 0, row: 6, code: 135 }),
    ("F7", Key { col: 0, row: 3, code: 136 }),
    ("SPACE", Key { col: 7, row: 4, code: 32 }),
    ("RETURN", Key { col: 0, row: 1, code: 13 }),
    ("1", Key { col: 7, row: 0, code: 49 }),
    ("S", Key { col: 1, row: 5, code: 83 }),
    ("N", Key { col: 4, row: 7, code: 78 }),
];

/// How a game is started in one run.
#[derive(Clone, Copy, Debug)]
pub enum Style {
    /// one key, then joystick
    Key(usize),
    Fire,
    /// joystick up starts (some games of the time)
    Up,
    /// all start keys one after the other
    All,
}

pub const STYLES: [Style; 8] = [Style::Key(0), Style::Key(1), Style::Key(2), Style::Fire, Style::Up, Style::Key(4), Style::Key(6), Style::All];

fn random(r: &mut u32) -> u32 {
    *r ^= *r << 13;
    *r ^= *r >> 17;
    *r ^= *r << 5;
    *r
}

/// Input at a point of time (in 1/10 seconds).
fn input(m: &mut Machine, style: Style, tick: u64, r: &mut u32) {
    m.key = None;
    let old_joy = m.joy;
    m.joy = 0;
    m.key_read = false;
    let begin = 40; // title screen
    if tick < begin {
        return;
    }
    let t = tick - begin;
    // press the start key again from time to time (game over -> new game)
    let phase = t % 300;
    if phase < 30 {
        let on = phase % 10 < 3;
        match style {
            Style::Key(k) if on => m.key = Some(KEYS[k].1),
            Style::Fire if on => m.joy = 0x10,
            Style::Up if on => m.joy = 0x01,
            Style::All if on => m.key = Some(KEYS[((t / 300 * 3 + phase / 10) % 9) as usize].1),
            _ => {}
        }
        return;
    }
    // hold a direction for a while, fire in bursts
    let x = random(r);
    m.joy = if x % 5 == 0 { [0, 1, 2, 4, 8, 5, 6, 9, 10][(x >> 8) as usize % 9] } else { old_joy & 0x0f };
    if (x >> 16) % 3 == 0 {
        m.joy |= 0x10;
    }
}

pub struct Run {
    pub watch: Watch,
    pub seconds: u64,
    pub crashed: bool,
}

pub fn play(snap: &Snapshot, entry: Entry, style: Style, seconds: u64, seed: u32, patches: &[Patch], track: Option<u16>, stop: &dyn Fn() -> bool) -> Run {
    let tap = Tap { version: 1, pulses: vec![1000], time: vec![0, 1000], truncated: false, sides: vec![] };
    let mut m = snap.machine(&tap, entry);
    for (a, v) in patches {
        m.ram[*a as usize] = *v;
    }
    m.ran_epoch = false;
    m.sprites_on();
    m.watch = Some(Box::new(Watch { track, ..Default::default() }));
    let mut r = 0x1234_5678 ^ seed.wrapping_mul(0x9e37_79b9);
    let step = PAL_HZ / 10;
    let mut tick = 0;
    while tick < seconds * 10 && m.halt.is_none() && !stop() {
        input(&mut m, style, tick, &mut r);
        tick += 1;
        let end = tick * step;
        while m.cyc < end && m.halt.is_none() {
            m.step();
        }
    }
    Run { crashed: m.halt.is_some(), seconds: m.cyc / PAL_HZ, watch: *m.watch.take().unwrap() }
}

// ------------------------------------------------------------------ search

struct Found {
    addr: u16,
    kind: Kind,
    score: u32,
    start: u8,
    pcs: Vec<u16>,
    style: usize,
    seed: u32,
}

/// Number that a counter shows: plain, or a digit on the screen.
fn digit(v: u8) -> Option<u8> {
    match v {
        1..=9 => Some(v),
        0x31..=0x39 | 0xb1..=0xb9 => Some(v & 15),
        _ => None,
    }
}

/// What does this address look like in one run?
fn judge(ev: &[&Event]) -> Option<(Kind, u32, u8)> {
    let hz = PAL_HZ as f64;
    let gap: Vec<f64> = ev.windows(2).map(|w| (w[1].time - w[0].time) as f64 / hz).collect();
    let linked = ev.windows(2).filter(|w| w[1].old == w[0].new).count();
    let start = ev.iter().map(|e| e.old).max()?;
    // lives: small number, goes down one by one, seconds apart
    if ev.len() <= 24 && gap.iter().all(|g| *g > 2.5) && ev.iter().all(|e| e.old.wrapping_sub(e.new) == 1) {
        let first = digit(ev[0].old)?;
        let ok = ev.windows(2).all(|w| w[1].old == w[0].new || w[1].old >= ev[0].old);
        if (2..=9).contains(&first) && ok {
            let mut s = 30 + 15 * (linked.min(3) as u32);
            if (3..=5).contains(&first) {
                s += 8;
            }
            // really used up, then a new game with the same number
            if ev.iter().any(|e| e.new & 15 == 0 || e.new == 0xff) {
                s += 10;
            }
            if ev.windows(2).any(|w| w[1].old == ev[0].old && w[0].new < w[1].old) {
                s += 5;
            }
            if linked == 0 {
                s -= 15;
            }
            return Some((Kind::Lives, s, start));
        }
    }
    // time, energy, fuel: many regular steps
    if ev.len() >= 12 && start >= 15 && linked * 10 >= (ev.len() - 1) * 8 {
        let mut g = gap.clone();
        g.sort_by(|a, b| a.total_cmp(b));
        let mid = g[g.len() / 2];
        let near = g.iter().filter(|x| (**x - mid).abs() < mid * 0.25).count();
        if (0.3..4.0).contains(&mid) && near * 10 >= g.len() * 6 {
            return Some((Kind::Time, 40 + (linked.min(40) / 2) as u32, start));
        }
    }
    None
}

/// Does the code read the register A (or the flags) before it is loaded again?
fn a_is_used(ram: &[u8], mut pc: usize) -> bool {
    for _ in 0..10 {
        let op = ram[pc & 0xffff];
        match op {
            // loads
            0xa9 | 0xa5 | 0xb5 | 0xad | 0xbd | 0xb9 | 0xa1 | 0xb1 | 0x68 | 0x8a | 0x98 => return false,
            0x4c => {
                pc = ram[(pc + 1) & 0xffff] as usize | (ram[(pc + 2) & 0xffff] as usize) << 8;
                continue;
            }
            0x20 | 0x60 | 0x40 | 0x6c | 0x00 => return false,
            // everything that uses A
            _ if op & 3 == 1 => return true,
            0x48 | 0xaa | 0xa8 | 0x0a | 0x2a | 0x4a | 0x6a | 0x24 | 0x2c => return true,
            _ => {}
        }
        pc += match op & 0x1f {
            0x0c..=0x0e | 0x19..=0x1e => 3,
            0x08 | 0x0a | 0x18 | 0x12 => 1,
            _ => 2,
        };
    }
    false
}

/// Possible changes that switch one counting instruction off.
fn variants(code: &[u8; 16], ram_at: &[u8], pc: usize) -> Vec<u8> {
    let used = a_is_used(ram_at, pc + if code[6] == 0xce || code[6] == 0xde { 3 } else { 2 });
    // LDA keeps the flags right, BIT/NOP keep A
    let two = |lda: u8, bit: u8| if used { vec![bit, lda] } else { vec![lda, bit] };
    match code[6] {
        0xce => two(0xad, 0x2c),
        0xc6 => two(0xa5, 0x24),
        0xde => two(0xbd, 0x3c),
        0xd6 => two(0xb5, 0x34),
        0xca | 0x88 => vec![0xea],
        0xe9 | 0x69 => vec![0x00],
        _ => vec![],
    }
}

/// Position of running code in the memory of the program start (code may have
/// been copied by the program).
fn locate(ram: &[u8], pc: u16, code: &[u8; 16]) -> Option<usize> {
    let at = (pc as usize).checked_sub(6)?;
    let n = ram.len().min(0x10000);
    if at + 16 <= n && ram[at + 6..at + 9] == code[6..9] {
        return Some(pc as usize);
    }
    let mut hit = None;
    for i in 0x0200..n - 16 {
        if ram[i..i + 16] == code[..] {
            if hit.is_some() {
                return None;
            }
            hit = Some(i + 6);
        }
    }
    hit
}

fn parallel<T: Send, R: Send>(jobs: Vec<T>, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    let n = std::thread::available_parallelism().map_or(2, |n| n.get()).min(8);
    let count = jobs.len();
    let queue = std::sync::Mutex::new(jobs.into_iter().enumerate().collect::<Vec<_>>());
    let out = std::sync::Mutex::new((0..count).map(|_| None).collect::<Vec<Option<R>>>());
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| loop {
                let Some((i, j)) = queue.lock().unwrap().pop() else { break };
                let r = f(j);
                out.lock().unwrap()[i] = Some(r);
            });
        }
    });
    out.into_inner().unwrap().into_iter().flatten().collect()
}

const PLAY: u64 = 150;

/// Search cheats. `progress` gets 0..1, `stop` ends the search early.
pub fn search(source: &Source, progress: &(dyn Fn(f64) + Sync), stop: &(dyn Fn() -> bool + Sync)) -> Vec<Cheat> {
    let Some((snap, entry)) = snapshot_of(source) else { return vec![] };
    let snap = &*snap;
    let done = std::sync::atomic::AtomicUsize::new(0);
    let tick = |all: usize, from: f64, to: f64| {
        let d = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        progress(from + (to - from) * d as f64 / all as f64);
    };
    // two rounds; the second one only if the first did not find clear results
    let mut jobs: Vec<(usize, u32)> = Vec::new();
    let mut runs: Vec<Run> = Vec::new();
    for seed in 0..2u32 {
        let now: Vec<(usize, u32)> = (0..STYLES.len()).map(|s| (s, seed)).collect();
        done.store(0, std::sync::atomic::Ordering::Relaxed);
        runs.extend(parallel(now.clone(), |(s, seed)| {
            let r = play(snap, entry, STYLES[s], PLAY, seed, &[], None, stop);
            tick(STYLES.len(), 0.3 * seed as f64, 0.3 * (seed + 1) as f64);
            r
        }));
        jobs.extend(now);
        let clear = runs.iter().filter(|r| {
            let mut by: BTreeMap<u16, Vec<&Event>> = BTreeMap::new();
            r.watch.events.iter().for_each(|e| by.entry(e.addr).or_default().push(e));
            by.values().any(|ev| judge(ev).map_or(false, |j| j.0 == Kind::Lives && j.1 >= 68))
        });
        if clear.count() >= 2 {
            break;
        }
    }
    if stop() {
        return vec![];
    }

    // ---- collect counters over all runs
    let mut found: BTreeMap<u16, Found> = BTreeMap::new();
    let mut seen: BTreeMap<u16, u32> = BTreeMap::new();
    for (run, (style, seed)) in runs.iter().zip(&jobs) {
        let mut by: BTreeMap<u16, Vec<&Event>> = BTreeMap::new();
        for e in &run.watch.events {
            by.entry(e.addr).or_default().push(e);
        }
        for (addr, ev) in by {
            if ev.iter().any(|e| run.watch.per_pc[&e.pc] > 1500) {
                continue;
            }
            let Some((kind, score, start)) = judge(&ev) else { continue };
            *seen.entry(addr).or_default() += 1;
            let mut pcs: Vec<u16> = ev.iter().map(|e| e.pc).collect();
            pcs.sort();
            pcs.dedup();
            if pcs.len() > 3 {
                continue;
            }
            let old = found.get_mut(&addr);
            match old {
                Some(f) if f.kind == kind => {
                    for p in pcs {
                        if !f.pcs.contains(&p) {
                            f.pcs.push(p);
                        }
                    }
                    if score > f.score {
                        (f.score, f.start, f.style, f.seed) = (score, start, *style, *seed);
                    }
                }
                Some(f) if f.score >= score => {}
                _ => {
                    found.insert(addr, Found { addr, kind, score, start, pcs, style: *style, seed: *seed });
                }
            }
        }
    }
    // an address that also counts in other ways is probably no life counter
    for f in found.values_mut() {
        let odd = runs.iter().filter(|r| {
            let ev: Vec<&Event> = r.watch.events.iter().filter(|e| e.addr == f.addr).collect();
            !ev.is_empty() && judge(&ev).map(|j| j.0) != Some(f.kind)
        });
        f.score = f.score.saturating_sub(8 * odd.count().min(4) as u32) + 2 * seen[&f.addr].min(5);
    }
    let mut list: Vec<Found> = found.into_values().filter(|f| f.score >= 35).collect();
    list.sort_by_key(|f| std::cmp::Reverse(f.score));
    // DEC low / BNE / DEC high: only the upper half of a long counter
    list.retain(|f| {
        !f.pcs.iter().any(|p| runs.iter().filter_map(|r| r.watch.code.get(p)).any(|c| (c[2] == 0xc6 && c[4] == 0xd0) || (c[1] == 0xce && c[4] == 0xd0)))
    });
    let lives = list.iter().filter(|f| f.kind == Kind::Lives).count().min(6);
    let mut keep = (lives, 3);
    list.retain(|f| {
        let k = if f.kind == Kind::Lives { &mut keep.0 } else { &mut keep.1 };
        *k = k.wrapping_sub(1);
        *k < 100
    });

    // ---- second run with the cheat: does it work, does the game survive?
    done.store(0, std::sync::atomic::Ordering::Relaxed);
    let all = list.len() + 1;
    let mut code: BTreeMap<u16, [u8; 16]> = BTreeMap::new();
    for r in &runs {
        for (k, v) in &r.watch.code {
            code.entry(*k).or_insert(*v);
        }
    }
    let count_down = |ch: &[(u64, u8, u8)]| ch.iter().filter(|c| c.2 < c.1 && c.1 - c.2 <= 16).count();
    let resets = |ch: &[(u64, u8, u8)]| ch.iter().filter(|c| c.2 > c.1).count();
    let checked = parallel(list, |f| {
        let base = play(snap, entry, STYLES[f.style], PLAY, f.seed, &[], Some(f.addr), stop);
        // positions and speeds go up in small steps, too: never freeze them
        let ups = base.watch.changes.iter().filter(|c| c.2 > c.1 && c.2 - c.1 <= 2 && c.1 != 0).count();
        if f.kind == Kind::Time && ups * 6 > count_down(&base.watch.changes) {
            tick(all, 0.6, 1.0);
            return None;
        }
        let mut best: Option<Cheat> = None;
        for v in 0..2 {
            let mut patches: Vec<Patch> = Vec::new();
            for pc in &f.pcs {
                let Some(c) = code.get(pc) else { continue };
                let Some(at) = locate(snap.ram(), *pc, c) else { continue };
                let vs = variants(c, snap.ram(), at);
                let Some(b) = vs.get(v).or(vs.first()) else { continue };
                patches.push((if matches!(c[6], 0xe9 | 0x69) { at as u16 + 1 } else { at as u16 }, *b));
            }
            if patches.is_empty() {
                break;
            }
            let run = play(snap, entry, STYLES[f.style], PLAY, f.seed, &patches, Some(f.addr), stop);
            // the other counters must go on as before
            let others = |r: &Run| r.watch.events.iter().filter(|e| e.addr != f.addr).count();
            let alive = run.crashed == base.crashed && others(&run) * 5 >= others(&base);
            let (d0, d1) = (count_down(&base.watch.changes), count_down(&run.watch.changes));
            if !alive || d1 * 2 > d0 {
                continue;
            }
            let (r0, r1) = (resets(&base.watch.changes), resets(&run.watch.changes));
            let mut score = f.score;
            // the game does not have to start again any more
            if r1 < r0 {
                score += 15;
            }
            let c = Cheat { kind: f.kind, addr: f.addr, start: f.start, score: score.min(99), patches };
            if best.as_ref().map_or(true, |b| b.score < c.score) {
                best = Some(c);
            }
        }
        tick(all, 0.6, 1.0);
        best.map(|c| (c, f.style, f.seed))
    });
    let mut good: Vec<(Cheat, usize, u32)> = checked.into_iter().flatten().collect();
    good.sort_by_key(|c| (c.0.kind != Kind::Lives, std::cmp::Reverse(c.0.score)));

    // only the best one is called "lives"
    let mut first = true;
    for g in good.iter_mut().filter(|g| g.0.kind == Kind::Lives) {
        if !first {
            g.0.kind = Kind::Counter;
        }
        first = false;
    }

    // ---- no collisions: only if the player does not die any more
    let mut hits: BTreeMap<u16, [u8; 3]> = BTreeMap::new();
    for r in &runs {
        hits.extend(r.watch.hits.iter().map(|(k, v)| (*k, *v)));
    }
    let mut patches: Vec<Patch> = Vec::new();
    for (pc, b) in &hits {
        let op = match b[0] {
            0xad => 0xa9,
            0xae => 0xa2,
            0xac => 0xa0,
            0x2d => 0x29,
            0x0d => 0x09,
            _ => 0x49,
        };
        if let Some(at) = code.get(pc).and_then(|c| locate(snap.ram(), *pc, c)) {
            patches.extend([(at as u16, op), (at as u16 + 1, 0), (at as u16 + 2, 0xea)]);
        }
    }
    if let (false, Some((l, style, seed))) = (patches.is_empty(), good.iter().find(|g| g.0.kind == Kind::Lives)) {
        let base = play(snap, entry, STYLES[*style], PLAY, *seed, &[], Some(l.addr), stop);
        let run = play(snap, entry, STYLES[*style], PLAY, *seed, &patches, Some(l.addr), stop);
        let (d0, d1) = (count_down(&base.watch.changes), count_down(&run.watch.changes));
        if !run.crashed && d1 * 2 < d0 && patches.len() <= 30 {
            good.push((Cheat { kind: Kind::Collision, addr: 0, start: 0, score: 60, patches }, *style, *seed));
        }
    }
    good.sort_by_key(|g| (g.0.kind == Kind::Counter, g.0.kind == Kind::Time));
    progress(1.0);
    good.into_iter().map(|g| g.0).collect()
}

/// Snapshot of a program that can be played.
pub fn snapshot_of(s: &Source) -> Option<(std::borrow::Cow<'_, Snapshot>, Entry)> {
    match s {
        Source::Memory { snap, entry, .. } => Some((std::borrow::Cow::Borrowed(snap), *entry)),
        Source::File { prg, run: true } => Some((std::borrow::Cow::Owned(Snapshot::from_file(prg)), Entry::Basic)),
        _ => None,
    }
}
