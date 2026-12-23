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
        // ---- serial bus with one drive (only for the own disk routine)
        0xed11 | 0xedb9 | 0xeddd | 0xedfe | 0xedc7 | 0xee13 | 0xedef if m.disk.is_some() => {
            let a = m.r.a;
            match pc {
                0xedb9 => m.drive.0 = a,
                0xeddd if m.drive.0 == 0xf0 => {
                    let d = m.disk.clone().unwrap();
                    m.drive.1 = d.iter().position(|f| f.0 == a).map_or(usize::MAX, |i| i);
                    m.drive.2 = 0;
                }
                0xee13 => {
                    let d = m.disk.clone().unwrap();
                    m.r.a = d.get(m.drive.1).and_then(|f| f.1.get(m.drive.2)).copied().unwrap_or(13);
                    m.drive.2 += 1;
                }
                _ => {}
            }
            // the KERNAL ends with CLI
            m.r.p &= !crate::cpu::I;
            for z in [0x90, 0x94, 0x95, 0xa3, 0xa4, 0xa5] {
                m.ram[z] = 0x55;
            }
            m.rts();
        }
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
        0xf34a => {
            // OPEN: there is no drive or printer
            if m.ram[0xba] >= 4 {
                m.ram[0x90] = 0x80;
                m.r.a = 5;
                carry(m, true);
            } else {
                carry(m, false);
            }
            m.rts()
        }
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
        0xf8e1 => {
            // back from the first STOP check: the block arrives, next check
            if let Some(l) = m.loads.last().copied() {
                let blocks = m.blocks;
                for (k, v) in blocks[l.data].data.iter().enumerate() {
                    let a = l.start.wrapping_add(k as u16);
                    if a >= 0x0334 && a < l.end {
                        m.ram[a as usize] = *v;
                    }
                }
            }
            m.push(0xa4);
            m.push(0x7a);
            via(m, 0x0328)
        }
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
        0xa7ae | 0xa7b1 | 0xa7e4 | 0xa7e7 | 0xa7ea => {
            if m.peek16(0x7a) == m.peek16(0x2b).wrapping_sub(1) {
                m.run_event = Some((m.cyc, m.peek16(0x2d)));
            }
            newstt(m)
        }
        0xa7e1 => {
            // own routine for BASIC statements
            let t = m.peek16(0x0308);
            if m.wrote[0x0308] != 0 && t != 0xa7e4 && t != 0 && !(0xa000..=0xffff).contains(&t) {
                m.r.pc = t;
            } else {
                newstt(m)
            }
        }
        0xa7ed => crate::basic::single(m),
        0xa871 => {
            run(m);
        }
        0xa659 | 0xa68e => {
            let a = m.peek16(0x2b).wrapping_sub(1);
            m.poke16(0x7a, a);
            m.rts()
        }
        0xa474 | 0xa47b | 0xa480 | 0xa483 | 0xa437 | 0xe386 | 0xe37b | 0xe37e | 0xe38b => basic_ready(m),
        0xe394 => {
            // BASIC cold start keeps the keyboard buffer
            m.default_vectors();
            m.poke16(0x2b, 0x0801);
            basic_ready(m)
        }
        0xe175 => {
            // back from an own LOAD routine: the program starts again
            if !autostart(m) {
                restart(m);
            }
        }
        0xe168 | 0xe16f => load(m, true),
        _ => {
            // text output, clear, relink, ... -> nothing to do
            if matches!(pc, 0xf1ca | 0xe716) {
                let c = m.r.a;
                crate::basic::put(m, c);
                carry(m, false);
            }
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
    m.loads.push(LoadInfo { header, data: i, start: s, end: e, ok: b.ok });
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
    crate::basic::say(m, b"\rFOUND ");
    crate::basic::say(m, &hd.name);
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
    // $029F: IRQ vector that the KERNAL puts back at the end of LOAD
    let irq = m.peek16(0x029f);
    if m.wrote[0x029f] & W_LOAD != 0 && m.wrote[0x02a0] & W_LOAD != 0 && (0x0100..0xa000).contains(&irq) {
        m.wrote[0x029f] &= !W_LOAD;
        m.poke16(0x0314, irq);
        sentinel(m);
        // same stack as in a real interrupt
        for v in [0xf8, 0xbe, 0x20, m.r.a, m.r.x, m.r.y] {
            m.push(v);
        }
        m.r.p |= crate::cpu::I;
        m.r.pc = irq;
        return true;
    }
    for (v, d) in [(0x0328u16, 0xf6edu16), (0x0326, 0xf1ca), (0x0302, 0xa483), (0x0300, 0xe38b), (0x0324, 0xf157), (0x0314, 0xea31)] {
        let t = m.peek16(v);
        let changed = m.wrote[v as usize] & W_LOAD != 0;
        if t != d && changed && !(t >= 0xe000 || (0xa000..0xc000).contains(&t)) {
            if v == 0x0328 {
                // STOP is polled all the time while the tape is read
                m.push(0xf8);
                m.push(0xe0);
            } else {
                sentinel(m);
            }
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
    crate::basic::say(m, b"\rLOADING\rREADY.\r");
    let l = m.loads.last().unwrap();
    if then_run && l.start == 0x0801 {
        crate::basic::say(m, b"RUN:\r");
        run(m);
    } else {
        m.halt = Some(Halt::Ready);
    }
}

pub fn run(m: &mut Machine) {
    crate::basic::clear(m);
    let t = m.peek16(0x2b).wrapping_sub(1);
    m.poke16(0x7a, t);
    m.r.sp = 0xf6;
    m.run_event = Some((m.cyc, m.peek16(0x2d)));
    m.r.pc = 0xa7e1;
}

/// READY prompt.
pub fn ready(m: &mut Machine) {
    crate::basic::say(m, b"\rREADY.\r");
    m.r.sp = 0xf6;
    basic_ready(m)
}

/// Input loop: vectors, then whatever is in the keyboard buffer.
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
    let mut keys: Vec<u8> = m.ram[0x277..0x277 + n].to_vec();
    m.ram[0xc6] = 0;
    m.r.sp = 0xf6;
    if keys.contains(&0x83) {
        keys = b"LOAD\rRUN\r".to_vec();
    }
    // type until RETURN; the rest stays in the buffer
    let mut line = vec![];
    while !keys.is_empty() {
        let k = keys.remove(0);
        if k == 13 {
            m.ram[0x277..0x277 + keys.len()].copy_from_slice(&keys);
            m.ram[0xc6] = keys.len() as u8;
            if line.is_empty() {
                line = crate::basic::screen_line(m);
            } else {
                crate::basic::put(m, 13);
            }
            if line.is_empty() {
                return basic_ready(m);
            }
            crate::basic::direct(m, &line);
            m.r.pc = 0xa7e1;
            return;
        }
        if matches!(k, 0x20..=0x7f | 0xa0..=0xff) {
            line.push(k);
        } else {
            crate::basic::put(m, k);
        }
    }
    m.halt = Some(Halt::Ready);
}

pub fn sys(m: &mut Machine, a: u16) {
    m.push(0xa7);
    m.push(0xe9);
    m.push(0xe1);
    m.push(0x46); // returns to $E147 like the real SYS
    m.set_port(m.ram[1] | 7);
    m.r.a = 0;
    m.r.pc = a;
    m.jumped = true;
    // number of the SYS as it stays in the zero page
    let [lo, hi] = a.to_le_bytes();
    // second number: without the last digit, as a floating point value
    let ten = (a / 10 * 10).max(1);
    let [mlo, mhi] = (ten << ten.leading_zeros()).to_le_bytes();
    for (z, v) in [(0x69, 0x90 - ten.leading_zeros() as u8), (0x6a, mhi), (0x6b, mlo), (0x6c, 0), (0x6d, 0), (0x6e, 0), (0x6f, 0), (0x70, 0), (0x71, 0x06), (0x72, 0xa3)] {
        m.ram[z] = v;
        m.wrote[z] |= 1;
    }
    for (z, v) in [(0x14, lo), (0x15, hi), (0x61, 0x90 - a.leading_zeros() as u8), (0x62, 0), (0x63, 0), (0x64, hi), (0x65, lo), (0x66, 0)] {
        m.ram[z] = v;
        m.wrote[z] |= 1;
    }
    m.r.p &= !crate::cpu::I;
}

/// Go on with the BASIC program at $7A.
fn newstt(m: &mut Machine) {
    m.jumped = false;
    let _ = PAL_HZ;
    crate::basic::statement(m)
}

/// LOAD as a BASIC statement (name and numbers are already set).
pub fn basic_load(m: &mut Machine, direct: bool) {
    let vec = m.peek16(0x0330);
    if vec != 0xf4a5 && !(0xa000..=0xffff).contains(&vec) {
        // the program brought its own LOAD routine
        let a = m.peek16(0x2b);
        m.poke16(0xc3, a);
        m.push(0xe1);
        m.push(0x74); // LOAD returns to $E175
        m.ram[0x93] = 0;
        m.r.a = 0;
        m.r.x = a as u8;
        m.r.y = (a >> 8) as u8;
        m.r.pc = vec;
        return;
    }
    let old = m.peek16(0x2d);
    load(m, true);
    if m.halt.is_some() || autostart(m) {
        return;
    }
    if direct {
        ready(m);
        return;
    }
    // program LOAD keeps the end pointer and restarts at the first line
    if m.loads.last().map_or(true, |l| l.start != 0x0801) {
        m.poke16(0x2d, old);
    }
    restart(m);
}

fn restart(m: &mut Machine) {
    let t = m.peek16(0x2b).wrapping_sub(1);
    m.poke16(0x7a, t);
    m.r.sp = 0xf6;
    m.run_event = Some((m.cyc, m.peek16(0x2d)));
    crate::basic::restart(m);
    m.r.pc = 0xa7e1;
}
