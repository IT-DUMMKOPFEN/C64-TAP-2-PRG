//! Replacement for the BASIC/KERNAL ROM routines that tape loaders use.
//! This is not a copy of the ROM: each entry only does what is visible to
//! the caller.

use crate::cpu::{C, Z};
use crate::machine::{Halt, LoadInfo, Machine, PAL_HZ, W_LOAD};

/// Bytes a program can expect when it reads ROM (vectors only).
pub fn rom_byte(a: u16) -> u8 {
    match a {
        0xa000 => 0x94,
        0xa001 => 0xe3,
        0xa002 => 0x7b,
        0xa003 => 0xe3,
        0xfffa => 0x43,
        0xfffb => 0xfe,
        0xfffc => 0xe2,
        0xfffd => 0xfc,
        0xfffe => 0x48,
        0xffff => 0xff,
        _ => 0,
    }
}

fn carry(m: &mut Machine, on: bool) {
    if on {
        m.r.p |= C
    } else {
        m.r.p &= !C
    }
}

fn motor(m: &mut Machine, on: bool) {
    let v = m.ram[1];
    m.set_port(if on { v & !0x20 } else { v | 0x20 });
}

/// JMP through a RAM vector; vectors that point to ROM are handled directly.
fn via(m: &mut Machine, vec: u16) {
    m.r.pc = m.peek16(vec);
    m.jumped = true;
}

pub fn call(m: &mut Machine, pc: u16) {
    m.cyc += 20;
    m.tick();
    match pc {
        // ---- interrupts
        0xff48 => {
            m.push(m.r.a);
            m.push(m.r.x);
            m.push(m.r.y);
            let p = m.ram[0x0100 | m.r.sp.wrapping_add(4) as usize];
            via(m, if p & 0x10 != 0 { 0x0316 } else { 0x0314 })
        }
        0xea31..=0xea7a => {
            if pc < 0xea61 {
                // jiffy clock
                for a in [0xa2, 0xa1, 0xa0] {
                    m.ram[a] = m.ram[a].wrapping_add(1);
                    if m.ram[a] != 0 {
                        break;
                    }
                }
            }
            // keyboard scan
            let k = m.key.map_or(64, |k| k.col * 8 + k.row);
            m.ram[0xc5] = m.ram[0xcb];
            m.ram[0xcb] = k;
            // PLAY is always pressed: motor runs unless locked by $C0
            if m.ram[0xc0] == 0 {
                motor(m, true);
            }
            m.read(0xdc0d);
            exit_irq(m)
        }
        0xea7b..=0xea80 => {
            m.read(0xdc0d);
            exit_irq(m)
        }
        0xea81..=0xea85 | 0xfebc..=0xfec0 => exit_irq(m),
        0xea86 | 0xfec1 => m.rti(),
        0xfe43 => via(m, 0x0318),
        0xfe47..=0xfe5d => m.rti(),
        // BRK / RESTORE
        0xfe66 => basic_ready(m),

        // ---- jump table
        0xffe1 => via(m, 0x0328),
        0xffd2 => via(m, 0x0326),
        0xffe4 => via(m, 0x032a),
        0xffcf => via(m, 0x0324),
        0xffc0 => via(m, 0x031a),
        0xffc3 => via(m, 0x031c),
        0xffc6 => via(m, 0x031e),
        0xffc9 => via(m, 0x0320),
        0xffcc => via(m, 0x0322),
        0xffe7 => via(m, 0x032c),
        0xf6ed => {
            // STOP: not pressed
            m.r.a = 0xff;
            m.r.p &= !Z;
            m.rts()
        }
        0xf13e | 0xf157 => {
            // GETIN / CHRIN
            let n = m.ram[0xc6];
            if n > 0 {
                m.r.a = m.ram[0x277];
                m.ram.copy_within(0x278..0x281, 0x277);
                m.ram[0xc6] = n - 1;
            } else {
                m.r.a = if pc == 0xf157 {
                    13
                } else if m.press {
                    32
                } else if let Some(k) = m.key.filter(|_| !m.key_read) {
                    m.key_read = true;
                    k.code
                } else {
                    0
                };
            }
            let z = m.r.a == 0;
            m.r.p = (m.r.p & !(Z | C)) | if z { Z } else { 0 };
            m.rts()
        }
        0xffba | 0xfe00 => {
            m.ram[0xb8] = m.r.a;
            m.ram[0xba] = m.r.x;
            m.ram[0xb9] = m.r.y;
            m.rts()
        }
        0xffbd | 0xfdf9 => {
            m.ram[0xb7] = m.r.a;
            m.ram[0xbb] = m.r.x;
            m.ram[0xbc] = m.r.y;
            m.rts()
        }
        0xffd5 | 0xf49e => {
            m.ram[0xc3] = m.r.x;
            m.ram[0xc4] = m.r.y;
            via(m, 0x0330)
        }
        0xf4a5..=0xf5a1 => load(m, false),
        0xff90 | 0xfe18 => {
            m.ram[0x9d] = m.r.a;
            m.rts()
        }
        0xffb7 => {
            m.r.a = m.ram[0x90];
            m.rts()
        }
        0xffbf..=0xffbf => m.rts(),
        0xff81 | 0xff5b | 0xe518 => {
            for a in 0x0400..0x07e8 {
                m.ram[a] = 0x20;
            }
            m.vic_defaults();
            m.rts()
        }
        0xe544 | 0xe566 => {
            for a in 0x0400..0x07e8 {
                m.ram[a] = 0x20;
            }
            m.cyc += 15_000;
            m.rts()
        }
        0xe5a0 | 0xe5a8 => {
            m.vic_defaults();
            m.rts()
        }
        0xff84 | 0xfda3 => {
            m.cia_defaults();
            m.ram[0] = 0x2f;
            m.set_port(0xe7);
            m.rts()
        }
        0xff87 | 0xfd50 => {
            m.ram[2..0x0400].iter_mut().enumerate().for_each(|(i, b)| {
                if !(0xfe..0x1fe).contains(&i) {
                    *b = 0
                }
            });
            m.poke16(0xb2, 0x033c);
            m.poke16(0x281, 0x0800);
            m.poke16(0x283, 0xa000);
            m.ram[0x288] = 4;
            m.rts()
        }
        0xff8a | 0xfd15 => {
            m.kernal_vectors();
            // the real routine also writes to the RAM below its table
            m.ram.copy_within(0x0314..0x0334, 0xfd30);
            m.rts()
        }
        0xe453 => {
            let k: Vec<u8> = m.ram[0x0314..0x0334].to_vec();
            m.default_vectors();
            m.ram[0x0314..0x0334].copy_from_slice(&k);
            m.rts()
        }
        0xe3bf => m.rts(),

        // ---- tape routines
        0xfcca => {
            motor(m, false);
            m.rts()
        }
        0xfc93 => {
            // screen on, motor off, default IRQ back
            let v = m.vic[0x11] | 0x10;
            m.vic[0x11] = v;
            motor(m, false);
            m.cia_defaults();
            if m.ram[0x2a0] != 0 {
                m.ram[0x314] = m.ram[0x29f];
                m.ram[0x315] = m.ram[0x2a0];
            }
            m.rts()
        }
        0xf817 | 0xf82e | 0xf838 => {
            m.r.p = (m.r.p & !C) | Z;
            m.rts()
        }
        0xf7d0 => {
            m.r.x = m.ram[0xb2];
            m.r.y = m.ram[0xb3];
            carry(m, m.r.y >= 2);
            m.rts()
        }
        0xf7d7 => {
            let a = m.peek16(0xb2);
            m.poke16(0xc1, a);
            m.poke16(0xae, a.wrapping_add(192));
            m.rts()
        }
        0xf72c | 0xf7ea => {
            // find a header, put it into the tape buffer
            match find_header(m, pc == 0xf7ea) {
                Some(h) => {
                    header_to_buffer(m, h);
                    m.r.x = m.blocks[h].data[0];
                    m.r.a = m.r.x;
                    carry(m, false)
                }
                None => {
                    tape_end(m);
                    return;
                }
            }
            m.rts()
        }
        0xf841 => {
            let a = m.peek16(0xb2);
            m.poke16(0xc1, a);
            m.poke16(0xae, a.wrapping_add(192));
            read_block(m)
        }
        0xf84a..=0xf874 => read_block(m),
        0xfb8e => {
            m.ram[0xad] = m.ram[0xc2];
            m.ram[0xac] = m.ram[0xc1];
            m.rts()
        }
        0xfcdb => {
            let a = m.peek16(0xac).wrapping_add(1);
            m.poke16(0xac, a);
            m.rts()
        }
        0xfcd1 => {
            let (a, e) = (m.peek16(0xac), m.peek16(0xae));
            carry(m, a >= e);
            m.rts()
        }
        0xfce2 | 0xfcef => m.halt = Some(Halt::Reset),

        // ---- BASIC
        0xe147 => {
            // back from SYS
            m.pull();
            m.pull();
            newstt(m)
        }
        0xa7ae | 0xa7b1 | 0xa7e4 | 0xa7e7 | 0xa7ea | 0xa7ed => {
            if m.peek16(0x7a) == m.peek16(0x2b).wrapping_sub(1) {
                m.run_event = Some((m.cyc, m.peek16(0x2d)));
            }
            newstt(m)
        }
        0xa871 => {
            run(m);
        }
        0xa659 | 0xa68e => {
            let a = m.peek16(0x2b).wrapping_sub(1);
            m.poke16(0x7a, a);
            m.rts()
        }
        0xa474 | 0xa47b | 0xa480 | 0xa483 | 0xa437 | 0xe386 | 0xe37b | 0xe38b => basic_ready(m),
        0xe394 => {
            // BASIC cold start keeps the keyboard buffer
            m.default_vectors();
            m.poke16(0x2b, 0x0801);
            basic_ready(m)
        }
        0xe168 | 0xe16f => load(m, true),
        _ => {
            // text output, clear, relink, ... -> nothing to do
            if !matches!(pc, 0xf1ca | 0xe716 | 0xab1e | 0xa533 | 0xa642 | 0xa644 | 0xa65e | 0xa660 | 0xa663 | 0xe68e | 0xffff) {
                let n = format!("${:04X}", pc);
                if !m.notes.contains(&n) && m.notes.len() < 50 {
                    m.notes.push(n);
                }
            }
            m.rts()
        }
    }
}

fn exit_irq(m: &mut Machine) {
    m.r.y = m.pull();
    m.r.x = m.pull();
    m.r.a = m.pull();
    m.rti()
}

fn tape_end(m: &mut Machine) {
    m.seek(m.tap.pulses.len());
    m.halt = Some(Halt::TapeEnd);
}

fn find_header(m: &mut Machine, named: bool) -> Option<usize> {
    let n = m.ram[0xb7] as usize;
    let a = m.peek16(0xbb);
    let want: Vec<u8> = (0..n.min(16)).map(|i| m.ram[a.wrapping_add(i as u16) as usize]).collect();
    (0..m.blocks.len()).find(|&i| {
        m.blocks[i].start + 200 >= m.pos
            && m.blocks[i].header().map_or(false, |h| (h.kind == 1 || h.kind == 3) && (!named || want.is_empty() || h.name.starts_with(&want)))
    })
}

fn header_to_buffer(m: &mut Machine, h: usize) {
    let b = m.peek16(0xb2);
    let blocks = m.blocks;
    for (i, v) in blocks[h].data.iter().enumerate() {
        let a = b.wrapping_add(i as u16) as usize;
        m.ram[a] = *v;
    }
    m.seek(blocks[h].end);
}

/// Read the next block to $C1/$C2 .. $AE/$AF.
fn read_block(m: &mut Machine) {
    let blocks = m.blocks;
    let Some(i) = (0..blocks.len()).find(|&i| blocks[i].start + 200 >= m.pos) else {
        tape_end(m);
        return;
    };
    let (s, e) = (m.peek16(0xc1), m.peek16(0xae));
    store(m, i, i, s, e);
    carry(m, false);
    m.rts()
}

fn store(m: &mut Machine, header: usize, i: usize, s: u16, e: u16) {
    let blocks = m.blocks;
    let b = &blocks[i];
    let want = e.wrapping_sub(s) as usize;
    for (k, v) in b.data.iter().take(want).enumerate() {
        let a = s.wrapping_add(k as u16);
        m.ram[a as usize] = *v;
        m.wrote[a as usize] |= W_LOAD;
    }
    m.cyc += m.tap.time[b.end] - m.tap.time[m.pos.min(b.end)];
    m.tick();
    m.seek(b.end);
    m.poke16(0xac, e);
    m.ram[0x90] = if b.ok { 0x40 } else { 0x60 };
    motor(m, false);
    m.ram[0xc0] = 1;
    m.last_active = m.cyc;
    m.last_active_pos = m.pos;
    m.loads.push(LoadInfo { header, data: i, start: s, end: e, ok: b.ok && b.data.len() >= want });
}

/// LOAD from tape. `basic`: called by the BASIC command.
fn load(m: &mut Machine, basic: bool) {
    let Some(h) = find_header(m, true) else {
        tape_end(m);
        return;
    };
    let blocks = m.blocks;
    let hd = blocks[h].header().unwrap();
    // data block must follow
    let Some(d) = blocks.get(h + 1).filter(|b| b.header().is_none() || b.data.len() == hd.end.wrapping_sub(hd.start) as usize) else {
        m.notes.push("nodata".into());
        tape_end(m);
        return;
    };
    let _ = d;
    header_to_buffer(m, h);
    let len = hd.end.wrapping_sub(hd.start);
    let relocate = hd.kind == 1 && m.ram[0xb9] == 0;
    let s = if relocate { if basic { m.peek16(0x2b) } else { m.peek16(0xc3) } } else { hd.start };
    let e = s.wrapping_add(len);
    m.poke16(0xc1, s);
    m.poke16(0xae, e);
    store(m, h, h + 1, s, e);
    // the KERNAL puts the old IRQ vector back after the tape was read
    if m.peek16(0x0314) >= 0xf900 {
        m.poke16(0x0314, 0xea31);
    }
    m.r.x = e as u8;
    m.r.y = (e >> 8) as u8;
    m.r.a = 0;
    carry(m, false);
    if basic {
        m.poke16(0x2d, e);
        m.basic_end = e;
    } else {
        m.rts();
    }
}

/// First LOAD typed by the user, followed by RUN if nothing starts itself.
pub fn start(m: &mut Machine) {
    m.ram[0xb9] = 0;
    m.ram[0xb7] = 0;
    direct_load(m, true);
}

/// true: the loaded block took over control through a vector or the stack.
fn autostart(m: &mut Machine) -> bool {
    let sentinel = |m: &mut Machine| {
        m.push(0xa4);
        m.push(0x7a); // returns to $A47B
    };
    for (v, d) in [(0x0328u16, 0xf6edu16), (0x0326, 0xf1ca), (0x0302, 0xa483), (0x0300, 0xe38b), (0x0324, 0xf157), (0x0314, 0xea31)] {
        let t = m.peek16(v);
        let changed = m.wrote[v as usize] & W_LOAD != 0;
        if t != d && changed && !(t >= 0xe000 || (0xa000..0xc000).contains(&t)) {
            sentinel(m);
            m.wrote[v as usize] &= !W_LOAD;
            m.r.pc = t;
            return true;
        }
    }
    if (0x1f0..0x1fc).all(|a| m.wrote[a] & W_LOAD != 0) {
        let sp = m.r.sp;
        let t = m.peek16(0x0101 + sp as u16).wrapping_add(1);
        for a in 0x100..0x200 {
            m.wrote[a] &= !W_LOAD;
        }
        m.r.sp = sp.wrapping_add(2);
        m.r.pc = t;
        return true;
    }
    false
}

fn direct_load(m: &mut Machine, then_run: bool) {
    load(m, true);
    if m.halt.is_some() {
        return;
    }
    if autostart(m) {
        return;
    }
    let l = m.loads.last().unwrap();
    if then_run && l.start == 0x0801 {
        run(m);
    } else {
        m.halt = Some(Halt::Ready);
    }
}

fn run(m: &mut Machine) {
    let t = m.peek16(0x2b).wrapping_sub(1);
    m.poke16(0x7a, t);
    m.r.sp = 0xf6;
    m.run_event = Some((m.cyc, m.peek16(0x2d)));
    newstt(m);
}

/// READY prompt: vectors, then whatever is in the keyboard buffer.
fn basic_ready(m: &mut Machine) {
    if autostart(m) {
        return;
    }
    let t = m.peek16(0x0302);
    if t != 0xa483 && t < 0xa000 && m.r.pc != t && !m.ran[t as usize] {
        m.r.pc = t;
        return;
    }
    let n = (m.ram[0xc6] as usize).min(10);
    let keys: Vec<u8> = m.ram[0x277..0x277 + n].to_vec();
    m.ram[0xc6] = 0;
    m.r.sp = 0xf6;
    let text: String = keys.iter().map(|&c| if c >= 0xc1 && c <= 0xda { (c - 0x80) as char } else { c as char }).collect();
    let up = text.to_uppercase();
    let screen_cr = !keys.is_empty() && keys.iter().all(|c| *c == 13 || *c == 0x13 || *c == 0x91);
    if keys.contains(&0x83) || (up.starts_with('L') && up.contains('\r')) {
        let runs = keys.contains(&0x83) || up.contains("R");
        direct_load(m, runs);
    } else if up.starts_with('R') {
        run(m);
    } else if up.starts_with("SYS") {
        let a: String = up.chars().filter(|c| c.is_ascii_digit()).collect();
        match a.parse::<u16>() {
            Ok(a) => sys(m, a),
            _ => m.halt = Some(Halt::Ready),
        }
    } else if screen_cr {
        // RETURN over a line the program printed: practically always LOAD/RUN
        direct_load(m, true);
    } else {
        m.halt = Some(Halt::Ready);
    }
}

fn sys(m: &mut Machine, a: u16) {
    m.push(0xa7);
    m.push(0xe9);
    m.push(0xe1);
    m.push(0x46); // returns to $E147 like the real SYS
    m.set_port(m.ram[1] | 7);
    m.r.a = 0;
    m.r.pc = a;
    m.r.p &= !crate::cpu::I;
}

/// Tiny BASIC: follows SYS, LOAD, POKE and simple GOTOs.
fn newstt(m: &mut Machine) {
    let mut p = m.peek16(0x7a);
    let mut guard = 0;
    loop {
        guard += 1;
        if guard > 5000 {
            m.halt = Some(Halt::BasicProgram);
            return;
        }
        let c = m.ram[p as usize];
        if c == 0 {
            // next line
            if m.peek16(p.wrapping_add(1)) >> 8 == 0 {
                m.poke16(0x7a, p);
                basic_ready(m);
                return;
            }
            p = p.wrapping_add(5);
        } else if c == b':' {
            p = p.wrapping_add(1);
        }
        while m.ram[p as usize] == b' ' {
            p = p.wrapping_add(1);
        }
        let tok = m.ram[p as usize];
        // statement text
        let mut e = p;
        let mut q = false;
        while m.ram[e as usize] != 0 && (q || m.ram[e as usize] != b':') {
            q ^= m.ram[e as usize] == b'"';
            e = e.wrapping_add(1);
            if e.wrapping_sub(p) > 255 {
                break;
            }
        }
        let args: Vec<u8> = (1..e.wrapping_sub(p).max(1)).map(|i| m.ram[p.wrapping_add(i) as usize]).collect();
        match tok {
            0x9e => {
                m.poke16(0x7a, e);
                match number(&args, m) {
                    Some(a) => sys(m, a),
                    None => m.halt = Some(Halt::BasicProgram),
                }
                return;
            }
            0x97 => {
                let mut it = args.split(|c| *c == b',');
                if let (Some(a), Some(v)) = (it.next().and_then(|x| number(x, m)), it.next().and_then(|x| number(x, m))) {
                    m.write(a, v as u8);
                }
            }
            0x93 => {
                let s: String = args.iter().map(|c| *c as char).collect();
                let abs = s.split(',').nth(2).map_or(false, |x| x.trim() == "1");
                m.ram[0xb9] = abs as u8;
                m.ram[0xb7] = 0;
                let old = m.peek16(0x2d);
                load(m, true);
                if m.halt.is_some() {
                    return;
                }
                if autostart(m) {
                    return;
                }
                // program LOAD keeps the end pointer and restarts at the first line
                if m.loads.last().map_or(true, |l| l.start != 0x0801) {
                    m.poke16(0x2d, old);
                }
                run(m);
                return;
            }
            0x8a => {
                run(m);
                return;
            }
            0x80 | 0x90 => {
                m.halt = Some(Halt::Ready);
                return;
            }
            // GOTO, GOSUB, IF, FOR, INPUT, GET, NEXT, ON: a real program
            0x89 | 0x8d | 0x8b | 0x81 | 0x82 | 0x85 | 0xa1 | 0x91 => {
                // still look for a SYS on the next lines
                let end = m.peek16(0x2d);
                let mut a = p;
                while a < end && m.ram[a as usize] != 0x9e {
                    a += 1;
                }
                let simple = end.wrapping_sub(0x0801) < 600 && a < end;
                if !simple {
                    m.halt = Some(Halt::BasicProgram);
                    return;
                }
                if tok == 0x8b {
                    // IF A=0 THEN A=1:LOAD...  -> take it once, skip it after the LOAD
                    let mut then = 0;
                    let mut has_load = false;
                    e = p.wrapping_add(1);
                    while m.ram[e as usize] != 0 {
                        if m.ram[e as usize] == 0xa7 && then == 0 {
                            then = e;
                        }
                        has_load |= m.ram[e as usize] == 0x93;
                        e = e.wrapping_add(1);
                    }
                    if has_load && then != 0 && !m.ifs.contains(&p) {
                        m.ifs.push(p);
                        // the token after THEN becomes a statement of its own
                        m.ram[then as usize] = b':';
                        e = then;
                    }
                }
            }
            _ => {}
        }
        p = e;
    }
}

/// Decimal number, optionally with + - * and PEEK-free.
fn number(t: &[u8], _m: &Machine) -> Option<u16> {
    let s: Vec<u8> = t.iter().copied().filter(|c| !matches!(c, b' ' | b'(' | b')')).collect();
    let mut total: i64 = 0;
    let mut sign = 1i64;
    let mut prod: i64 = 1;
    let mut num = String::new();
    let mut any = false;
    for c in s.iter().chain(std::iter::once(&0xaau8)) {
        match c {
            b'0'..=b'9' => num.push(*c as char),
            0xaa | 0xab | 0xac | b'+' | b'-' | b'*' => {
                if num.is_empty() {
                    return None;
                }
                prod *= num.parse::<i64>().ok()?;
                num.clear();
                any = true;
                if matches!(c, 0xac | b'*') {
                    continue;
                }
                total += sign * prod;
                prod = 1;
                sign = if matches!(c, 0xab | b'-') { -1 } else { 1 };
            }
            _ => return None,
        }
    }
    let _ = PAL_HZ;
    if any && (0..65536).contains(&total) {
        Some(total as u16)
    } else {
        None
    }
}
