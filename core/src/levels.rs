//! Games that load more levels from tape.
//!
//! The running game still contains its tape routine. This module finds it by
//! calling every subroutine of the game in the small C64 and looking which
//! one reads the tape and then goes on with the game. All levels are fetched
//! that way, one after the other. Later the entry of the routine is replaced
//! by a jump to a small routine (`media`) that brings the same memory content
//! from disk or cartridge.

use crate::cpu;
use crate::machine::{Halt, Machine, PAL_HZ};
use std::collections::BTreeMap;

/// One load: state before, state after.
#[derive(Clone)]
pub struct Call<'a> {
    pub entry: u16,
    /// where the jump to the new routine has to be written: the entry, or
    /// the place from which the game copies its loader each time
    pub hook: u16,
    pub before: Machine<'a>,
    /// `wrote`, `vic_wrote` ... only contain what the load itself did
    pub after: Machine<'a>,
    /// ends with RTS
    pub ret: bool,
    /// the stack pointer was set to a fixed value
    pub fixed_sp: bool,
    pub from_pulse: usize,
    pub to_pulse: usize,
    /// written by the game between the last load and this one
    pub pre: Vec<u8>,
    /// only used while loading: room for the new routine
    free: Vec<bool>,
}

pub struct Levels<'a> {
    pub calls: Vec<Call<'a>>,
    /// room for the new routine, unchanged in every level
    pub room: Vec<(u16, u16)>,
}

const SENTINEL: u16 = 0x02ff;

/// Press fire, space and directions like a player, only depending on the time
/// since `m.last_active`.
pub fn operate(m: &mut Machine) {
    let idle = m.cyc.saturating_sub(m.last_active);
    let step = idle / (PAL_HZ / 4);
    let dir = [1, 2, 4, 8][(step / 4 % 4) as usize];
    m.press = idle > 5 * PAL_HZ && step & 3 == 0;
    m.joy = if idle > 14 * PAL_HZ && (step & 3 == 2 || (m.press && step / 16 % 2 == 1)) { dir } else { 0 };
}

fn prepare<'a>(m: &Machine<'a>, entry: u16) -> Machine<'a> {
    let mut m = m.clone();
    m.press = false;
    m.joy = 0;
    m.halt = None;
    m.push((SENTINEL - 1 >> 8) as u8);
    m.push((SENTINEL - 1) as u8);
    m.r.pc = entry;
    m.last_active = m.cyc;
    m.wrote.fill(0);
    m.vic_wrote = [false; 64];
    m.sid = [None; 25];
    m.cia_wrote = [false; 2];
    m.color_wrote = false;
    m
}

/// The bytes at `entry` came with the last load, or they are a copy of such
/// bytes. `wrote` = written by the game since then.
fn hook(m: &Machine, entry: u16) -> Option<u16> {
    let e = entry as usize;
    if e > 0xffe0 {
        return None;
    }
    let kept = |a: usize| m.wrote[a..a + 3].iter().all(|w| *w == 0);
    if kept(e) {
        return Some(entry);
    }
    let mut found = (0x0400..0xffe0).filter(|&a| a != e && m.ram[a..a + 24] == m.ram[e..e + 24] && kept(a));
    let a = found.next()?;
    found.next().is_none().then_some(a as u16)
}

/// Does a call of `entry` start the tape and read data?
fn starts_tape(m: &Machine, entry: u16) -> bool {
    let mut m = prepare(m, entry);
    let sp = m.r.sp.wrapping_add(2);
    let motor = m.motor_on();
    let h0 = m.turbo_pulses;
    let mut end = m.cyc + PAL_HZ * 3 / 2;
    let mut more = false;
    while m.halt.is_none() {
        if m.cyc >= end {
            if more || motor || !m.motor_on() {
                return false;
            }
            more = true;
            end += 14 * PAL_HZ;
        }
        m.step();
        if m.r.pc == SENTINEL && m.r.sp == sp {
            return false;
        }
        if m.turbo_pulses >= h0 + 200 {
            return true;
        }
    }
    false
}

/// Enough memory was filled for the pulses that were read.
fn useful(m: &Machine, turbo: u64) -> bool {
    let n = (0x0400..0x10000).filter(|&i| m.wrote[i] != 0).count() as u64;
    n >= 300 && n * 24 >= m.turbo_pulses - turbo
}

/// Complete load. `play`: addresses that the game itself uses.
fn load<'a>(state: &Machine<'a>, entry: u16, play: &[bool]) -> Option<(Call<'a>, Vec<bool>)> {
    let first = prepare(state, entry);
    let sp = first.r.sp.wrapping_add(2);
    let mut m = first.clone();
    let (mut n, mut t_first, mut check) = (0u32, 0u64, 0u64);
    let mut way = vec![false; 0x10000]; // executed before the tape runs
    let mut busy = vec![false; 0x10000]; // while it runs
    let mut last = vec![0u64; 0x10000];
    let mut fixed_sp = false;
    let mut ret_at = None;
    let start = m.cyc;
    let turbo = m.turbo_pulses;
    let mut seen = turbo;
    let mut t_end = 0;
    loop {
        let pc = m.r.pc as usize;
        if t_first == 0 {
            way[pc] = true;
        }
        busy[pc] = true;
        last[pc] = m.cyc;
        if m.ram[pc] == 0x9a && !m.rom_at(m.r.pc) {
            fixed_sp = true;
        }
        m.step();
        n = n.wrapping_add(1);
        if n & 0xfff == 0 {
            operate(&mut m);
        }
        if m.halt.is_some() {
            return None;
        }
        if m.turbo_pulses != seen {
            if t_first == 0 {
                t_first = m.cyc;
                check = m.cyc + 60 * PAL_HZ;
            }
            seen = m.turbo_pulses;
            t_end = m.cyc;
        }
        if m.r.pc == SENTINEL && m.r.sp == sp {
            ret_at = Some(m.cyc);
            break;
        }
        // reads the tape but nothing arrives: wrong place
        if check != 0 && m.cyc > check {
            if !useful(&m, turbo) {
                return None;
            }
            check = m.cyc + 60 * PAL_HZ;
        }
        if m.cyc > t_end.max(start) + 16 * PAL_HZ {
            break;
        }
    }
    let to_pulse = m.last_active_pos;
    if seen < turbo + 1000 || !useful(&m, turbo) {
        return None;
    }
    // code that is only needed for loading
    let free: Vec<bool> = (0..0x10000).map(|a| busy[a] && last[a] < t_end + PAL_HZ && !play[a]).collect();
    // the moment after the last use of that code
    let exit = match ret_at {
        Some(t) => t,
        None => {
            let near = |a: usize| (a.saturating_sub(2)..=a).any(|k| free[k]);
            let t = (0..0x10000).filter(|&a| near(a) && last[a] != 0 && last[a] < t_end + PAL_HZ).map(|a| last[a]).max()?;
            t.max(t_end)
        }
    };
    // second run up to this moment
    let mut m = first.clone();
    let mut n = 0u32;
    loop {
        let before = m.cyc;
        if before > exit || (ret_at.is_some() && m.r.pc == SENTINEL && m.r.sp == sp) {
            break;
        }
        m.step();
        n = n.wrapping_add(1);
        if n & 0xfff == 0 {
            operate(&mut m);
        }
    }
    m.press = false;
    m.joy = 0;
    let c = Call { entry, hook: hook(state, entry)?, before: first, after: m, ret: ret_at.is_some(), fixed_sp, from_pulse: state.pos, to_pulse, pre: state.wrote.clone(), free };
    Some((c, way))
}

/// Let the game run a little, returns the addresses it executes.
fn play<'a>(m: &Machine<'a>, seconds: u64) -> (Machine<'a>, Vec<bool>) {
    let mut m = m.clone();
    let mut ran = vec![false; 0x10000];
    let end = m.cyc + seconds * PAL_HZ;
    let pos = m.turbo_pulses;
    let mut good = m.clone();
    let mut next = m.cyc + PAL_HZ;
    while m.halt.is_none() && m.cyc < end && m.turbo_pulses == pos && !m.motor_on() {
        ran[m.r.pc as usize] = true;
        m.step();
        if m.cyc > next {
            good = m.clone();
            next += PAL_HZ / 2;
        }
    }
    let ok = m.halt.is_none() && m.turbo_pulses == pos && !m.motor_on();
    (if ok { m } else { good }, ran)
}

/// All places that could be the start of a subroutine.
fn candidates(m: &Machine) -> BTreeMap<u16, u32> {
    let mut v = BTreeMap::new();
    for i in 0x0200..0xfffdusize {
        if matches!(m.ram[i], 0x20 | 0x4c) {
            let t = m.peek16(i as u16 + 1);
            if t >= 0x0200 {
                *v.entry(t).or_insert(0) += 1;
            }
        }
    }
    // code around accesses to the tape line and the timers
    let mut near = vec![false; 0x10000];
    for i in 1..0xfffeusize {
        if matches!(m.ram[i] as u16 | (m.ram[i + 1] as u16) << 8, 0xdc0d | 0xdc05 | 0xdc07 | 0xdd0d | 0xdd05 | 0xdd07) {
            near[i.saturating_sub(0x200)..(i + 0x100).min(0x10000)].fill(true);
        }
    }
    for i in 0x0200..0xfffdusize {
        if near[i] && (matches!(m.ram[i - 1], 0x60 | 0x40) || matches!(m.ram[i - 3], 0x4c | 0x6c)) {
            v.entry(i as u16).or_insert(0);
        }
    }
    v
}

/// The game loads by itself after a title or a selection. Takes the last new
/// jump before the tape starts from which the complete load can be repeated.
fn natural<'a>(state: &Machine<'a>, play: &[bool]) -> Option<Call<'a>> {
    let run = |stop: Option<u64>| {
        let mut m = state.clone();
        m.last_active = m.cyc;
        let end = m.cyc + 60 * PAL_HZ;
        let turbo = m.turbo_pulses;
        let mut known = play.to_vec();
        let mut jumps: Vec<(u64, u16)> = Vec::new();
        let mut n = 0u32;
        while m.halt.is_none() && m.cyc < end && m.turbo_pulses < turbo + 200 {
            if stop.map_or(false, |s| m.cyc >= s) {
                return (m, jumps, true);
            }
            let from = m.r.pc;
            m.step();
            let pc = m.r.pc;
            if (pc < from || pc > from.wrapping_add(3)) && !known[pc as usize] && pc >= 0x0200 && !m.rom_at(pc) {
                jumps.push((m.cyc, pc));
            }
            known[pc as usize] = true;
            n = n.wrapping_add(1);
            if n & 0xfff == 0 {
                operate(&mut m);
            }
        }
        let ok = m.turbo_pulses >= turbo + 200;
        (m, jumps, ok)
    };
    let (m, jumps, ok) = run(None);
    if !ok {
        return None;
    }
    let mut best: Option<Call> = None;
    // jumps shortly before the tape was read, the first ones reach furthest
    let from = m.cyc - 20 * PAL_HZ.min(m.cyc / 20);
    for (t, pc) in jumps.iter().filter(|j| j.0 >= from).take(60) {
        let (s, _, _) = run(Some(*t));
        if s.r.pc != *pc || hook(&s, *pc).is_none() {
            continue;
        }
        if let Some((c, _)) = load(&s, *pc, play) {
            if best.as_ref().map_or(true, |b| c.to_pulse >= b.to_pulse) {
                best = Some(c);
            } else {
                break;
            }
        } else if best.is_some() {
            break;
        }
    }
    best
}

fn search<'a>(m: &Machine<'a>, play: &[bool]) -> Option<Call<'a>> {
    let mut found: Vec<(Call, Vec<bool>, u32)> = Vec::new();
    for (e, refs) in candidates(m) {
        if !play[e as usize] && hook(m, e).is_some() && starts_tape(m, e) {
            if let Some((c, way)) = load(m, e, play) {
                found.push((c, way, refs));
            }
        }
    }
    // the complete level, not only a part of it
    let end = found.iter().map(|f| f.0.to_pulse).max()?;
    found.retain(|f| f.0.to_pulse == end);
    // the place that most of the others also pass
    let score = |e: u16| found.iter().filter(|f| f.1[e as usize]).count();
    let best = (0..found.len()).max_by_key(|&i| (found[i].2 > 0, score(found[i].0.entry), found[i].0.before.r.pc))?;
    Some(found.swap_remove(best).0)
}

/// `start`: the program right after the first loading.
pub fn find<'a>(start: &Machine<'a>, progress: &mut dyn FnMut(usize)) -> Option<Levels<'a>> {
    let mut calls: Vec<Call> = Vec::new();
    let mut state = start.clone();
    state.wrote.fill(0);
    let end = start.tap.pulses.len();
    let mut known: Vec<u16> = Vec::new();
    while calls.len() < 60 {
        progress(calls.len());
        if start.tap.time[end] - start.tap.time[state.pos.min(end)] < 3 * PAL_HZ {
            break;
        }
        let (mut s, mut ran) = play(&state, if calls.is_empty() { 12 } else { 4 });
        let mut c = if calls.is_empty() { natural(&s, &ran) } else { None };
        // the same routine as last time; the moment can matter
        if let Some(l) = calls.last() {
            let size = |c: &Call| (0x0400..0x10000).filter(|&i| c.after.wrote[i] != 0).count();
            for time in [4, 1, 9, 2, 6] {
                (s, ran) = play(&state, time);
                let x = known.iter().filter(|k| starts_tape(&s, **k)).find_map(|k| load(&s, *k, &ran)).map(|x| x.0);
                if let Some(x) = x.filter(|x| x.ret == l.ret && size(x) * 2 >= size(l)) {
                    c = Some(x);
                    break;
                }
            }
        }
        let mut c = c.or_else(|| search(&s, &ran));
        for time in [4, 11] {
            if c.is_none() {
                // the state of the game at that moment can matter
                (s, ran) = play(&state, time);
                c = search(&s, &ran);
            }
        }
        let Some(c) = c else { break };
        if c.to_pulse <= state.pos {
            break;
        }
        if !known.contains(&c.entry) {
            known.insert(0, c.entry);
        }
        // what the game used after the last load must not be the room
        if let Some(l) = calls.last_mut() {
            l.free.iter_mut().zip(&ran).for_each(|(f, r)| *f &= !*r);
        }
        state = c.after.clone();
        state.wrote.fill(0);
        if c.ret {
            // go on where the game was
            state.r = s.r;
            state.press = false;
        }
        calls.push(c);
    }
    if calls.is_empty() {
        return None;
    }
    let mut free = vec![true; 0x10000];
    for c in &calls {
        for a in 0..0x10000 {
            free[a] &= c.free[a] && c.pre[a] == 0;
        }
    }
    let entries: Vec<u16> = calls.iter().flat_map(|c| [c.entry, c.hook]).collect();
    Some(Levels { room: ranges(&free, &calls[0].before.ram, &entries), calls })
}

/// Contiguous pieces of code, without the entries themselves.
fn ranges(free: &[bool], ram: &[u8], entries: &[u16]) -> Vec<(u16, u16)> {
    let mut used = vec![false; 0x10000];
    for a in 0..0x10000 {
        if free[a] {
            for k in 0..cpu::length(ram[a]) {
                if let Some(u) = used.get_mut(a + k) {
                    *u = true;
                }
            }
        }
    }
    for e in entries {
        for k in 0..3 {
            used[(*e as usize + k) & 0xffff] = false;
        }
    }
    let mut v: Vec<(u16, u16)> = Vec::new();
    for a in 0x0200..0xfff0usize {
        if !used[a] || (0x0314..0x0334).contains(&a) || (0xd000..0xe000).contains(&a) {
            continue;
        }
        match v.last_mut() {
            Some(l) if l.1 as usize == a => l.1 += 1,
            // branches that were not taken this time
            Some(l) if a - l.1 as usize <= 12 && !entries.iter().any(|e| (l.1..a as u16).contains(e) || (l.1..a as u16).contains(&(e + 2))) && (l.1 as usize..a).all(|k| !(0x0314..0x0334).contains(&k)) => l.1 = a as u16 + 1,
            _ => v.push((a as u16, a as u16 + 1)),
        }
    }
    v.retain(|r| r.1 - r.0 >= 48);
    v.sort_by_key(|r| std::cmp::Reverse(r.1 - r.0));
    v
}

/// Does the game run on after the load?
pub fn alive(m: &Machine) -> bool {
    !matches!(m.halt, Some(Halt::Jam(_)) | Some(Halt::Reset))
}
