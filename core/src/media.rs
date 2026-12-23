//! Levels from disk or cartridge instead of tape, and the D64/D81/CRT files.

use crate::levels::{Call, Levels};
use crate::machine::{Machine, PAL_HZ};
use crate::tiny;
use c64pack_core::asm;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Medium {
    Disk,
    Cart,
}

/// Zero page bytes used by the routine: source, target, copy pointer, bank.
const ZP: u8 = 0xf7;
const ZP_LEN: usize = 7;
/// Zero page bytes used by the serial routines of the KERNAL.
const KERNAL_ZP: [u8; 6] = [0x90, 0x94, 0x95, 0xa3, 0xa4, 0xa5];
/// Order of the CIA registers at the end: ports, timers, start, mask.
const CIA_ORDER: [u8; 12] = [2, 3, 0, 1, 4, 5, 6, 7, 14, 15, 13, 13];
/// Level data starts here in every bank, the code is in front of it.
pub const BANK_CODE: usize = 0x0300;

/// The installed routine: pieces of code and the jumps to them.
pub struct Routine {
    pub medium: Medium,
    pub code: Vec<(u16, Vec<u8>)>,
    /// address of the byte with the number of the next level
    pub number: u16,
    /// start of the routine
    pub start: u16,
    /// saved zero page inside the routine
    save: u16,
    save_kernal: u16,
    /// code for the beginning of every bank (cartridge)
    pub rom: Vec<u8>,
    bank_tables: (u16, u16, u16),
}

fn z(i: u8) -> String {
    format!("${:02X}", ZP + i)
}

/// Pieces of the routine. Everything in RAM for the disk; for the cartridge
/// only what has to run while the ROM is hidden.
fn pieces(medium: Medium) -> Vec<(&'static str, String)> {
    let (s, s1, d, d1, f, f1, bank) = (z(0), z(1), z(2), z(3), z(4), z(5), z(6));
    let disk = medium == Medium::Disk;
    let port = if disk { 0x36 } else { 0x37 };
    // memory access with everything RAM
    let access = format!("rd\n        lda #$34\n        sta $01\n        lda ({f}),y\n        pha\n        lda #${port:02X}\n        sta $01\n        pla\n        rts\nwr\n        pha\n        lda #$34\n        sta $01\n        pla\n        sta ({d}),y\n        lda #${port:02X}\n        sta $01\n        rts\n");
    let quiet = "        lda #$7f\n        sta $dc0d\n        sta $dd0d\n        lda $dc0d\n        lda $dd0d\n        lda #0\n        sta $d011\n        sta $d01a\n        sta $d404\n        sta $d40b\n        sta $d412\n";
    // pieces of the level file
    let segments = "sg\n        jsr get\n        beq sx\n        jsr get\n        sta @d\n        jsr get\n        sta @e\n        jsr unpack\n        jmp sg\nsx\n";
    let runs = "rn\n        jsr get\n        beq st\n        tax\n        jsr get\n        sta @d\n        jsr get\n        sta @e\nrn1\n        jsr get\n        sta (@d),y\n        inc @d\n        bne rn2\n        inc @e\nrn2\n        dex\n        bne rn1\n        beq rn\nst\n        jsr get\n        beq st1\n        jsr get\n        tax\n        txs\nst1\n        jsr get\n        beq st3\n        tax\nst2\n        jsr get\n        pha\n        dex\n        bne st2\nst3\n";
    let runs = runs.replace("@d", &d).replace("@e", &d1);
    let segments = segments.replace("@d", &d).replace("@e", &d1);
    let unpack = format!("unpack\nul\n        jsr get\n        beq ue\n        bmi um\n        tax\nui\n        jsr get\n        jsr wr1\n        dex\n        bne ui\n        beq ul\num\n        cmp #$c0\n        and #$3f\n        tax\n        inx\n        inx\n        lda #0\n        bcc us\n        jsr get\nus\n        sta {f1}\n        jsr get\n        sta {f}\n        clc\n        lda {d}\n        sbc {f}\n        sta {f}\n        lda {d1}\n        sbc {f1}\n        sta {f1}\nuc\n        jsr rd\n        jsr wr1\n        inc {f}\n        bne uc1\n        inc {f1}\nuc1\n        dex\n        bne uc\n        beq ul\nue\n        rts\nwr1\n        jsr wr\n        inc {d}\n        bne w1\n        inc {d1}\nw1\n        rts\n");
    let cia = "        lda $dc0d\n        lda $dd0d\n        ldx #0\nci\n        ldy citab,x\n        lda cibuf,x\n        sta $dc00,y\n        lda cibuf+12,x\n        sta $dd00,y\n        inx\n        cpx #12\n        bne ci\n";
    let order: Vec<String> = CIA_ORDER.iter().map(|r| r.to_string()).collect();
    let restore = format!("        ldy #{}\nrz\n        lda zpsave,y\n        sta ${:04X},y\n        dey\n        bpl rz\n", ZP_LEN - 1, ZP);
    let save = format!("        ldy #{}\nsz\n        lda ${:04X},y\n        sta zpsave,y\n        dey\n        bpl sz\n", ZP_LEN - 1, ZP);
    let leave = "        pla\n        sta $01\n        pla\n        tay\n        pla\n        tax\n        pla\n        plp\n        rts\n";
    let buffer = format!("cibuf\n        !fill 24\nzpsave\n        !fill {}\nkzsave\n        !fill 6\n", ZP_LEN);
    let begin = format!("start\n        sei\n        cld\n        lda #$2f\n        sta $00\n        lda #${port:02X}\n        sta $01\n");
    if !disk {
        return vec![
            ("start", format!("{begin}number_i\n        ldx #0\n        lda #codebank\n        sta $de00\n        jmp romcode\n")),
            ("access", access),
            ("leave", format!("leave\n        lda #$80\n        sta $de00\n{leave}")),
            ("buffer", buffer),
            (
                "rom",
                format!(
                    "romcode\n{save}        lda tab_b,x\n        sta {bank}\n        sta $de00\n        lda tab_l,x\n        sta {s}\n        lda tab_h,x\n        sta {s1}\n{quiet}        ldy #0\n{segments}{runs}        ldx #0\ncr\n        jsr get\n        sta cibuf,x\n        inx\n        cpx #24\n        bne cr\n{cia}{restore}        jmp leave\n{unpack}get\n        lda ({s}),y\n        inc {s}\n        bne g1\n        inc {s1}\n        pha\n        lda {s1}\n        cmp #$a0\n        bne g2\n        lda #>dstart\n        sta {s1}\n        inc {bank}\n        lda {bank}\n        sta $de00\ng2\n        pla\ng1\n        cmp #0\n        rts\ncitab\n        !byte {}\n",
                    order.join(",")
                ),
            ),
        ];
    }
    let kz: Vec<String> = KERNAL_ZP.iter().map(|r| r.to_string()).collect();
    vec![
        (
            "start",
            format!("{begin}{save}        ldy #5\nsk\n        ldx kztab,y\n        lda $00,x\n        sta kzsave,y\n        dey\n        bpl sk\n        jsr quiet\n        jsr open\n{segments}        jmp rn\n"),
        ),
        ("quiet", format!("quiet\n{quiet}        sta $d015\n        rts\n")),
        (
            "open",
            "open\n        lda $dd00\n        and #$03\n        ora #$04\n        sta $dd00\n        lda #$3f\n        sta $dd02\n        ldy #0\n        sty $90\n        sty $94\n        sty $a3\n        lda #$28\n        jsr $ed11\n        lda #$f0\n        jsr $edb9\nnumber_i\n        lda #0\n        jsr $eddd\n        jsr $edfe\n        lda #$48\n        jsr $ed11\n        lda #$60\n        jsr $edc7\n        ldy #0\n        jsr get\nget\n        stx gx+1\n        sty gy+1\n        jsr $ee13\ngx\n        ldx #0\ngy\n        ldy #0\n        cmp #0\n        rts\n".into(),
        ),
        ("runs", format!("{runs}        ldx #0\ncr\n        jsr get\n        sta cibuf,x\n        inx\n        cpx #24\n        bne cr\n        jsr close\n        jmp fin\n")),
        ("close", "close\n        jsr $edef\n        lda #$28\n        jsr $ed11\n        lda #$e0\n        jsr $edb9\n        jmp $edfe\n".into()),
        ("fin", format!("fin\n        sei\n{cia}{restore}        ldy #5\nrk\n        ldx kztab,y\n        lda kzsave,y\n        sta $00,x\n        dey\n        bpl rk\n{leave}")),
        ("unpack", unpack),
        ("access", access),
        ("tables", format!("citab\n        !byte {}\nkztab\n        !byte {}\n", order.join(","), kz.join(","))),
        ("buffer", buffer),
    ]
}

/// Which piece into which room? Smallest suitable rooms first.
fn fit(need: &[u16], k: usize, left: &mut Vec<u16>, place: &mut [usize], tries: &mut u32) -> bool {
    if k == need.len() {
        return true;
    }
    let mut c: Vec<usize> = (0..left.len()).filter(|&i| left[i] >= need[k]).collect();
    c.sort_by_key(|&i| left[i]);
    c.dedup_by_key(|i| left[*i]);
    for i in c {
        if *tries == 0 {
            return false;
        }
        *tries -= 1;
        left[i] -= need[k];
        place[k] = i;
        if fit(need, k + 1, left, place, tries) {
            return true;
        }
        left[i] += need[k];
    }
    false
}

/// Place the pieces into the free rooms.
pub fn routine(rooms: &[(u16, u16)], medium: Medium) -> Result<Routine, String> {
    let all = pieces(medium);
    let consts = "codebank = 0\ntab_b = $8000\ntab_l = $8080\ntab_h = $8100\ndstart = $8300\n";
    // sizes: assemble at a dummy address
    let dummy: String = all.iter().map(|p| format!("e_{}\n{}", p.0, p.1)).collect::<String>() + "e_end\n";
    let a = asm::assemble(&format!("{consts}* = $4000\n{dummy}"), &|_| None)?;
    let mut size = Vec::new();
    for (i, p) in all.iter().enumerate() {
        let next = all.get(i + 1).map_or("e_end".to_string(), |n| format!("e_{}", n.0));
        size.push(a.sym(&next)? - a.sym(&format!("e_{}", p.0))?);
    }
    let mut order: Vec<usize> = (0..all.len()).filter(|&i| all[i].0 != "rom").collect();
    order.sort_by_key(|&i| std::cmp::Reverse(size[i]));
    // only where the routine sees RAM while it runs
    let ok: &[(u16, u16)] = if medium == Medium::Disk { &[(0x0100, 0xd000)] } else { &[(0x0100, 0x8000), (0xc000, 0xd000)] };
    let free: Vec<u16> = rooms.iter().flat_map(|r| ok.iter().map(move |o| (r.0.max(o.0), r.1.min(o.1)))).filter(|r| r.0 < r.1).flat_map(|r| [r.0, r.1]).collect();
    let starts: Vec<u16> = free.iter().step_by(2).copied().collect();
    let mut left: Vec<u16> = free.chunks(2).map(|r| r[1] - r[0]).collect();
    let need: Vec<u16> = order.iter().map(|&i| size[i]).collect();
    let mut place = vec![0; need.len()];
    let mut tries = 200_000;
    if !fit(&need, 0, &mut left, &mut place, &mut tries) {
        return Err("Kein Platz für die Lade-Routine / no room for the loading routine".into());
    }
    let mut src = consts.to_string();
    let mut at = starts;
    for (k, &i) in order.iter().enumerate() {
        src += &format!("* = ${:04X}\n{}", at[place[k]], all[i].1);
        at[place[k]] += size[i];
    }
    if let Some(p) = all.iter().find(|p| p.0 == "rom") {
        src += &format!("* = $8180\n{}", p.1);
    }
    let a = asm::assemble(&src, &|_| None)?;
    let (code, rom): (Vec<_>, Vec<_>) = a.segments.iter().filter(|s| !s.1.is_empty()).cloned().partition(|s| medium == Medium::Disk || s.0 != 0x8180);
    let mut head = vec![0u8; BANK_CODE];
    if let Some(r) = rom.first() {
        if 0x180 + r.1.len() > BANK_CODE {
            return Err("Bank-Code zu lang".into());
        }
        head[0x180..0x180 + r.1.len()].copy_from_slice(&r.1);
    }
    Ok(Routine {
        medium,
        code,
        number: a.sym("number_i")? + 1,
        start: a.sym("start")?,
        save: a.sym("zpsave")?,
        save_kernal: a.sym("kzsave")?,
        rom: head,
        bank_tables: (0, 0x80, 0x100),
    })
}

/// Name of a level file on disk.
pub fn file_name(level: usize) -> u8 {
    if level < 9 { b'1' + level as u8 } else { b'A' + (level - 9) as u8 }
}
pub const MAX_FILES: usize = 35;

impl Routine {
    fn covers(&self, a: usize) -> bool {
        self.code.iter().any(|c| (c.0 as usize..c.0 as usize + c.1.len()).contains(&a))
    }
    /// Bytes that install the routine for level `n` (0 = first load).
    pub fn install(&self, l: &Levels, n: usize) -> Vec<(u16, Vec<u8>)> {
        let mut v = self.code.clone();
        for c in &mut v {
            if (c.0..c.0 + c.1.len() as u16).contains(&self.number) {
                c.1[(self.number - c.0) as usize] = self.value(n);
            }
        }
        v.push((l.calls[n].hook, self.jump()));
        v
    }
    fn jump(&self) -> Vec<u8> {
        vec![0x4c, self.start as u8, (self.start >> 8) as u8]
    }
    fn value(&self, n: usize) -> u8 {
        if self.medium == Medium::Disk { file_name(n) } else { n as u8 }
    }

    /// Everything that level `n` changes, as one file.
    /// The second value is the position of the number of the next level.
    pub fn level(&self, l: &Levels, n: usize) -> (Vec<u8>, usize) {
        let c: &Call = &l.calls[n];
        let m = &c.after;
        let next = l.calls.get(n + 1).map(|c| c.hook);
        let mut ram = m.ram.clone();
        let mut take: Vec<bool> = (0..0x10000).map(|a| a >= 0x0200 && m.wrote[a] != 0 && !self.covers(a)).collect();
        if let Some(e) = next {
            for (i, b) in self.jump().iter().enumerate() {
                ram[e as usize + i] = *b;
                take[e as usize + i] = true;
            }
        }
        let mut out = Vec::new();
        let mut runs: Vec<(u16, u8)> = Vec::new();
        // memory: larger pieces packed
        let mut a = 0x0200;
        while a < 0x10000 {
            if !take[a] {
                a += 1;
                continue;
            }
            let s = a;
            while a < 0x10000 && take[a] {
                a += 1;
            }
            if a - s < 12 && !(0xd000..0xe000).contains(&s) {
                runs.extend((s..a).map(|k| (k as u16, ram[k])));
            } else {
                out.extend([1, s as u8, (s >> 8) as u8]);
                out.extend(tiny::compress(&ram[s..a]));
            }
        }
        out.push(0);
        // the next level
        out.extend([1, self.number as u8, (self.number >> 8) as u8, self.value(n + 1)]);
        let at = out.len() - 1;
        if n + 1 == l.calls.len() {
            // nothing left to load: the next call restarts the C64
            let (a, d) = match self.medium {
                // lda #0 / sta $de00 / jmp $fce2 (see `pieces`)
                Medium::Cart => (self.number + 1, vec![0xa9, 0, 0x8d, 0, 0xde, 0x4c, 0xe2, 0xfc]),
                Medium::Disk => (self.start, vec![0x78, 0xa9, 0x37, 0x85, 1, 0x4c, 0xe2, 0xfc]),
            };
            out.extend([d.len() as u8, a as u8, (a >> 8) as u8]);
            out.extend(d);
        }
        // zero page; what the routine itself uses goes to its save area
        for a in 2..0x100usize {
            if m.wrote[a] == 0 {
                continue;
            }
            let k = a as i32 - ZP as i32;
            let t = if (0..ZP_LEN as i32).contains(&k) {
                self.save + k as u16
            } else if let (Medium::Disk, Some(i)) = (self.medium, KERNAL_ZP.iter().position(|z| *z as usize == a)) {
                self.save_kernal + i as u16
            } else {
                a as u16
            };
            runs.push((t, m.ram[a]));
        }
        // stack: only with a fixed stack pointer the addresses are known
        let sp = m.r.sp as usize;
        if c.fixed_sp {
            for a in 0x100..0x200usize {
                if m.wrote[a] != 0 && (a > 0x100 + sp || a + 24 < 0x100 + sp) {
                    runs.push((a as u16, m.ram[a]));
                }
            }
        }
        // screen, colours, sound
        if m.color_wrote {
            runs.extend((0..1000).map(|i| (0xd800 + i as u16, m.color[i])));
        }
        for r in 0..0x2fu16 {
            if r != 0x19 && r != 0x1e && r != 0x1f && (m.vic_wrote[r as usize] || matches!(r, 0x11 | 0x12 | 0x15 | 0x16 | 0x18 | 0x1a)) {
                runs.push((0xd000 + r, m.vic[r as usize] & if r == 0x11 { 0x7f } else { 0xff }));
            }
        }
        for (r, v) in m.sid.iter().enumerate() {
            if let Some(v) = v {
                runs.push((0xd400 + r as u16, *v));
            }
        }
        runs.push((0xd019, 0x0f));
        let mut i = 0;
        while i < runs.len() {
            let mut n = 1;
            while n < 255 && i + n < runs.len() && runs[i + n].0 == runs[i].0.wrapping_add(n as u16) {
                n += 1;
            }
            out.extend([n as u8, runs[i].0 as u8, (runs[i].0 >> 8) as u8]);
            out.extend(runs[i..i + n].iter().map(|r| r.1));
            i += n;
        }
        out.push(0);
        // stack pointer and what lies on the stack
        let mut push: Vec<u8> = Vec::new();
        if c.fixed_sp {
            out.extend([1, m.r.sp]);
        } else {
            out.push(0);
            if !c.ret {
                let (old, new) = (c.before.r.sp, m.r.sp);
                if new < old {
                    push.extend((new + 1..=old).rev().map(|a| m.ram[0x100 + a as usize]));
                }
            }
        }
        if !c.ret {
            let x = m.r.pc.wrapping_sub(1);
            push.extend([(x >> 8) as u8, x as u8]);
        }
        push.extend([m.r.p & !0x10, m.r.a, m.r.x, m.r.y, m.ram[1] | 0x20]);
        out.push(push.len() as u8);
        out.extend(push);
        for (k, c) in [&m.cia1, &m.cia2].into_iter().enumerate() {
            for (i, r) in CIA_ORDER.iter().enumerate() {
                out.push(match (*r, i) {
                    (0 | 1, _) => c.port[*r as usize],
                    (2 | 3, _) => c.ddr[*r as usize - 2],
                    (4..=7, _) => {
                        let l = c.latch[(*r as usize - 4) / 2];
                        if r & 1 == 0 { l as u8 } else { (l >> 8) as u8 }
                    }
                    (14 | 15, _) => c.cr[*r as usize - 14] | 0x10,
                    (_, 10) => 0x7f,
                    // no tape line any more
                    _ => 0x80 | c.mask & if k == 0 { 0x0f } else { 0x1f },
                });
            }
        }
        (out, at)
    }

    /// Cartridge banks for the level files; `first` = number of the first bank.
    pub fn banks(&self, files: &[Vec<u8>], first: usize) -> Vec<u8> {
        let mut data: Vec<u8> = Vec::new();
        let mut head = self.rom.clone();
        let size = 0x2000 - BANK_CODE;
        for (i, f) in files.iter().enumerate() {
            let p = BANK_CODE + data.len() % size;
            head[self.bank_tables.0 as usize + i] = (first + data.len() / size) as u8;
            head[self.bank_tables.1 as usize + i] = p as u8;
            head[self.bank_tables.2 as usize + i] = 0x80 + (p >> 8) as u8;
            data.extend(f);
        }
        let mut out = Vec::new();
        for c in data.chunks(size) {
            out.extend(&head);
            out.extend(c);
            out.resize((out.len() + 0x1fff) & !0x1fff, 0xff);
        }
        out
    }
    /// Run level `n` in the small C64 and compare the memory.
    pub fn check(&self, l: &Levels, n: usize, files: &[Vec<u8>]) -> Result<(), String> {
        let c = &l.calls[n];
        let mut m = c.before.clone();
        for (a, d) in self.install(l, n) {
            m.ram[a as usize..a as usize + d.len()].copy_from_slice(&d);
        }
        m.ram[c.entry as usize..c.entry as usize + 3].copy_from_slice(&self.jump());
        match self.medium {
            Medium::Cart => m.cart = Some(Arc::new(self.banks(files, 0))),
            Medium::Disk => m.disk = Some(Arc::new(files.iter().enumerate().map(|(i, f)| (file_name(i), [&[0u8, 0][..], f].concat())).collect())),
        }
        let end = m.cyc + 60 * PAL_HZ;
        let (pc, sp) = (c.after.r.pc, c.after.r.sp);
        let mut opened = false;
        while m.halt.is_none() && m.cyc < end {
            m.step();
            opened |= m.r.pc == self.start;
            if opened && m.r.pc == pc && m.r.sp == sp && !self.covers(m.r.pc as usize) {
                break;
            }
        }
        if m.r.pc != pc || m.r.sp != sp {
            return Err(format!("Level {}: Ende nicht erreicht ({:04X})", n + 1, m.r.pc));
        }
        let next = l.calls.get(n + 1).map(|c| c.hook as usize);
        let bad: Vec<usize> = (2..0x10000).filter(|&a| c.after.wrote[a] != 0 && !(0x100..0x200).contains(&a) && !self.covers(a) && next.map_or(true, |e| !(e..e + 3).contains(&a)) && m.ram[a] != c.after.ram[a]).collect();
        // an interrupt may already have changed a few bytes
        if bad.len() > 24 || (m.r.a, m.r.x, m.r.y) != (c.after.r.a, c.after.r.x, c.after.r.y) {
            return Err(format!("Level {}: {} Bytes falsch {:04x?}", n + 1, bad.len(), &bad[..bad.len().min(8)]));
        }
        Ok(())
    }
}

/// Never used memory as additional room.
pub fn holes(l: &Levels, start: &Machine) -> Vec<(u16, u16)> {
    let mut v: Vec<(u16, u16)> = Vec::new();
    for a in 0x0100..0xff00usize {
        let free = !(0x0259..0x02a7).contains(&a) && !(0xd000..0xe000).contains(&a) && !(0x0300..0x0334).contains(&a) && start.wrote[a] == 0 && l.calls.iter().all(|c| c.after.wrote[a] == 0 && c.pre[a] == 0);
        if !free {
            continue;
        }
        match v.last_mut() {
            Some(r) if r.1 as usize == a => r.1 += 1,
            _ => v.push((a as u16, a as u16 + 1)),
        }
    }
    // keep a distance to used memory, most of all to the stack
    v.iter()
        .flat_map(|r| if r.0 < 0x0200 && r.1 > 0x0200 { vec![(r.0, 0x0200), (0x0200, r.1)] } else { vec![*r] })
        .map(|r| if r.0 < 0x0200 { (r.0, r.1.saturating_sub(24)) } else if r.0 < 0x0400 || r.1 - r.0 < 64 { r } else { (r.0 + 8, r.1 - 8) })
        .filter(|r| r.1 >= r.0 + 24)
        .collect()
}

/// The first bank with the code is only known when the cartridge is built.
fn set_bank(code: &mut [(u16, Vec<u8>)], bank: u8) {
    for c in code {
        // lda #codebank / sta $de00
        if let Some(i) = c.1.windows(5).position(|w| w[0] == 0xa9 && w[1] != 0x80 && w[2..] == [0x8d, 0x00, 0xde]) {
            c.1[i + 1] = bank;
        }
    }
}

/// Play the start of the program with and without the changes in memory.
fn same_run(first: &Machine, code: &[(u16, Vec<u8>)], routine: u16) -> bool {
    let changed = |a: usize| code.iter().any(|c| (c.0 as usize..c.0 as usize + c.1.len()).contains(&a));
    let mut a = first.clone();
    let mut b = first.clone();
    for (at, d) in code {
        b.ram[*at as usize..*at as usize + d.len()].copy_from_slice(d);
    }
    a.last_active = a.cyc;
    b.last_active = b.cyc;
    let end = a.cyc + 30 * PAL_HZ;
    let mut n = 0u32;
    while a.cyc < end && a.halt.is_none() && b.halt.is_none() {
        // the first level is loaded
        if b.r.pc == routine {
            return true;
        }
        if a.r.pc != b.r.pc || a.cyc != b.cyc {
            return false;
        }
        a.step();
        b.step();
        n = n.wrapping_add(1);
        if n & 0xfff == 0 {
            crate::levels::operate(&mut a);
            crate::levels::operate(&mut b);
        }
    }
    a.halt == b.halt && (0..0x10000).all(|i| changed(i) || a.ram[i] == b.ram[i]) && code.iter().all(|(at, d)| b.ram[*at as usize..*at as usize + d.len()] == d[..])
}

/// Levels of one game for one kind of medium.
pub struct LevelSet {
    routine: Routine,
    files: Vec<(Vec<u8>, usize)>,
    /// routine and first jump, to be written into the program
    install: Vec<(u16, Vec<u8>)>,
}

impl LevelSet {
    /// `fits`: can the program with the routine still be packed into a PRG?
    /// `first`: start of the program, `pre`: written between the start of the program and `start`.
    pub fn new(l: &Levels, start: &Machine, first: &Machine, pre: &[u8], medium: Medium, fits: &dyn Fn(&[(u16, Vec<u8>)]) -> Result<(), String>) -> Result<LevelSet, String> {
        // memory that the program itself needs, for example after pressing fire
        let mut pre = pre.to_vec();
        for n in 0..=l.calls.len() {
            let mut m = if n == 0 { first.clone() } else { l.calls[n - 1].after.clone() };
            if n > 0 && l.calls[n - 1].ret {
                // the game goes on where it was
                m.r = l.calls[n - 1].before.r;
                m.pull();
                m.pull();
            }
            m.last_active = m.cyc;
            m.wrote.fill(0);
            m.watch();
            let end = m.cyc + if n == 0 { 30 } else { 12 } * PAL_HZ;
            let stop = l.calls.get(n).map(|c| c.entry);
            let (mut k, mut off, mut still) = (0u32, false, m.cyc);
            while m.cyc < end && m.halt.is_none() && Some(m.r.pc) != stop && m.cyc - still < 20_000 {
                // the motor bit is also cleared for a short time to use all RAM
                off |= !m.motor_on();
                if !off || !m.motor_on() {
                    still = m.cyc;
                }
                m.step();
                k = k.wrapping_add(1);
                if k & 0xfff == 0 {
                    crate::levels::operate(&mut m);
                }
            }
            pre.iter_mut().zip(m.wrote.iter().zip(&m.watched)).for_each(|(a, (b, c))| *a |= *b | *c);
        }
        let h = holes(l, start);
        // only what is still there when the first level is loaded
        let rest = |v: &[(u16, u16)], from: u16| -> Vec<(u16, u16)> {
            v.iter().filter(|r| r.0 >= from).flat_map(|r| (r.0..r.1).collect::<Vec<_>>().split(|a| pre[*a as usize] != 0).filter(|x| x.len() >= 16).map(|x| (x[0], x[x.len() - 1] + 1)).collect::<Vec<_>>()).collect()
        };
        let all = [l.room.clone(), h].concat();
        let mut last = String::new();
        let mut best: Option<LevelSet> = None;
        for rooms in [rest(&l.room, 0x0400), rest(&all, 0x0400), rest(&l.room, 0), rest(&all, 0)] {
            let r = match routine(&rooms, medium) {
                Ok(r) => r,
                Err(e) => {
                    last = e;
                    continue;
                }
            };
            // the program must run exactly as before with the new routine
            if !same_run(first, &r.install(l, 0), r.start) {
                last = "Das Spiel überschreibt die Lade-Routine / the game overwrites the loading routine".into();
                continue;
            }
            if let Err(e) = fits(&r.install(l, 0)) {
                last = e;
                continue;
            }
            let mut files: Vec<(Vec<u8>, usize)> = (0..l.calls.len()).map(|n| r.level(l, n)).collect();
            let plain: Vec<Vec<u8>> = files.iter().map(|f| f.0.clone()).collect();
            let bad = (0..files.len()).find_map(|n| r.check(l, n, &plain).err().map(|e| (n, e)));
            if let Some((n, e)) = &bad {
                last = e.clone();
                files.truncate(*n);
            }
            if files.len() > best.as_ref().map_or(0, |b| b.files.len()) {
                best = Some(LevelSet { install: r.install(l, 0), routine: r, files });
            }
            if bad.is_none() {
                break;
            }
        }
        best.ok_or(last)
    }
    pub fn len(&self) -> usize {
        self.files.len()
    }
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
    /// Disk: names start with number `base`.
    pub fn disk(&self, base: usize) -> (Vec<(u16, Vec<u8>)>, Vec<(u8, Vec<u8>)>) {
        let mut code = self.install.clone();
        self.patch(&mut code, self.routine.number, file_name(base));
        let files = self.files.iter().enumerate().map(|(i, (f, at))| {
            let mut d = vec![0, 0];
            d.extend(f);
            d[2 + at] = file_name((base + i + 1).min(MAX_FILES - 1));
            (file_name(base + i), d)
        });
        (code, files.collect())
    }
    /// Cartridge: `first` = number of the first bank.
    pub fn cart(&self, first: usize) -> (Vec<(u16, Vec<u8>)>, Vec<u8>) {
        let mut code = self.install.clone();
        set_bank(&mut code, first as u8);
        let files: Vec<Vec<u8>> = self.files.iter().map(|f| f.0.clone()).collect();
        (code, self.routine.banks(&files, first))
    }
    fn patch(&self, code: &mut [(u16, Vec<u8>)], a: u16, v: u8) {
        for c in code {
            if (c.0..c.0 + c.1.len() as u16).contains(&a) {
                c.1[(a - c.0) as usize] = v;
            }
        }
    }
}
