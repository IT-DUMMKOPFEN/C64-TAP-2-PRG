//! Builds one self-starting PRG from the memory of the finished C64.

use crate::cpu::I;
use crate::machine::{Machine, W_CPU, W_LOAD};
use crate::tap::Tap;
use c64pack_core::decrunch::{self, Lang};
use c64pack_core::{asm, Mode};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entry {
    /// continue at the current registers
    Jump,
    /// BASIC RUN
    Basic,
}

pub struct Built {
    pub prg: Vec<u8>,
    pub areas: Vec<(u32, u32)>,
    pub entry: Option<u16>,
    pub notes: Vec<String>,
}

/// Zero page of the decruncher: BASIC work area, never needed at start.
const ZP: u8 = 0x57;
const TOP: u32 = 0x10000;

/// Written memory from `from` on as merged ranges.
pub fn areas(m: &Machine, from: u32) -> Vec<(u32, u32)> {
    merge(m, from, 64)
}

fn merge(m: &Machine, from: u32, gap: u32) -> Vec<(u32, u32)> {
    let mut v: Vec<(u32, u32)> = Vec::new();
    for a in from..TOP {
        if m.wrote[a as usize] != 0 {
            match v.last_mut() {
                Some(l) if a - l.1 <= gap => l.1 = a + 1,
                _ => v.push((a, a + 1)),
            }
        }
    }
    v
}

struct Runs(Vec<(u16, Vec<u8>)>);
impl Runs {
    fn add(&mut self, a: u16, v: u8) {
        if let Some(l) = self.0.last_mut() {
            if l.0 as usize + l.1.len() == a as usize && l.1.len() < 255 {
                l.1.push(v);
                return;
            }
        }
        self.0.push((a, vec![v]));
    }
    fn table(&self) -> Vec<u8> {
        let mut t = Vec::new();
        for (a, d) in &self.0 {
            t.push(d.len() as u8);
            t.extend(a.to_le_bytes());
            t.extend(d);
        }
        t.push(0);
        t
    }
}

fn low_memory(m: &Machine, entry: Entry, low: bool, wipe: (usize, usize), r: &mut Runs) {
    // stack above the stack pointer
    if entry == Entry::Jump {
        // some programs keep marks below the stack pointer (copy protection)
        for a in 0x100..(0x100 + m.r.sp as usize).saturating_sub(5) {
            if m.wrote[a] & W_CPU != 0 && !(wipe.0..wipe.1).contains(&a) {
                r.add(a as u16, m.ram[a]);
            }
        }
        for a in 0x101 + m.r.sp as usize..0x200 {
            if m.wrote[a] != 0 || a >= 0x1f6 {
                r.add(a as u16, m.ram[a]);
            }
        }
    }
    if m.ram[0] != 0x2f {
        r.add(0, m.ram[0]);
    }
    for a in 2..0x100usize {
        let ptr = (0x2b..0x33).contains(&a) || a == 0x9d;
        // SYS and the unpacker use the BASIC part of the zero page; put the
        // values after power-on back ($73-$8A is a routine of the ROM)
        let used = entry == Entry::Jump && a < 0x90 && !(0x73..0x8b).contains(&a);
        if used || m.wrote[a] != 0 || (ptr && !(a >= 0x2f && m.ram[a] == [3, 8][(a - 0x2f) & 1])) {
            r.add(a as u16, m.ram[a]);
        }
    }
    if low {
        return;
    }
    // vectors that do not point into the dead loader
    for a in (0x300..0x334usize).step_by(2) {
        if a == 0x30c || a == 0x30e || a == 0x310 || a == 0x312 {
            continue;
        }
        let t = m.peek16(a as u16);
        if m.wrote[a] != 0 && t >= 0x0400 && !(m.ran[t as usize] && t < 0xa000 && entry == Entry::Basic) {
            r.add(a as u16, m.ram[a]);
            r.add(a as u16 + 1, m.ram[a + 1]);
        }
    }
    // variables in $0200-$03FF, but not the loader itself
    let mut x = Runs(Vec::new());
    for a in (0x200..0x300usize).chain(0x334..0x400) {
        if m.wrote[a] != 0 && m.wrote[a] & W_LOAD == 0 && !m.ran[a] {
            x.add(a as u16, m.ram[a]);
        }
    }
    if x.table().len() < 120 {
        r.0.extend(x.0);
    }
}

fn chips(m: &Machine, r: &mut Runs) {
    for a in 0..0x2f {
        if m.vic_wrote[a] && a != 0x19 {
            let mut v = m.vic[a];
            if a == 0x11 {
                v &= 0x7f;
            }
            r.add(0xd000 + a as u16, v);
        }
    }
    r.add(0xd019, 0x0f);
    for (a, v) in m.sid.iter().enumerate() {
        if let Some(v) = v {
            r.add(0xd400 + a as u16, *v);
        }
    }
    for (k, c) in [(0u16, &m.cia1), (1, &m.cia2)] {
        if !m.cia_wrote[k as usize] {
            continue;
        }
        let b = 0xdc00 + k * 0x100;
        r.add(b, c.port[0]);
        r.0.push((b + 2, c.ddr.to_vec()));
        r.0.push((b + 4, vec![c.latch[0] as u8, (c.latch[0] >> 8) as u8, c.latch[1] as u8, (c.latch[1] >> 8) as u8]));
        r.0.push((b + 13, vec![0x7f]));
        // the tape line stays off, there is no tape any more
        let mask = c.mask & if k == 0 { 0x0f } else { 0x1f };
        if mask != 0 {
            r.0.push((b + 13, vec![0x80 | mask]));
        }
        r.0.push((b + 14, vec![c.cr[0] | 0x10, c.cr[1] | 0x10]));
    }
}

fn hole_source(m: &Machine, at: u32, entry: Entry, mode: Mode, mv: (u32, u32, u32), segs: &[(u32, u32)], table: &[u8], color: &[u8], wipe: Option<usize>) -> String {
    let (from, to, len) = mv;
    let mut s = format!("DC_ZP = ${:02X}\n", ZP);
    s += &decrunch::zp_defs();
    s += &format!("        * = ${:04X}\n", at);
    // move packed data to the end of the memory, last byte first
    let (h, l) = (len >> 8, len & 255);
    s += &format!(
        "        lda #${:02X}\n        sta dc_from\n        lda #${:02X}\n        sta dc_from+1\n        lda #${:02X}\n        sta dc_dst\n        lda #${:02X}\n        sta dc_dst+1\n",
        from & 255,
        (from >> 8) + h,
        to & 255,
        (to >> 8) + h
    );
    s += &format!("        ldy #{}\n        beq mv_p\nmv_t\n        dey\n        lda (dc_from),y\n        sta (dc_dst),y\n        tya\n        bne mv_t\nmv_p\n        ldx #{}\n        beq mv_e\nmv_l\n        dec dc_from+1\n        dec dc_dst+1\nmv_b\n        dey\n        lda (dc_from),y\n        sta (dc_dst),y\n        tya\n        bne mv_b\n        dex\n        bne mv_l\nmv_e\n", l, h);
    s += &format!("        ldx #0\nsg_l\n        lda sg_tab,x\n        cmp #0\n        beq sg_e\n        sta dc_dst+1\n        inx\n        lda sg_tab,x\n        sta dc_dst\n        inx\n        lda sg_tab,x\n        sta dc_src\n        inx\n        lda sg_tab,x\n        sta dc_src+1\n        inx\n        stx sg_x+1\n        jsr dc_decrunch\nsg_x\n        ldx #0\n        jmp sg_l\nsg_e\n");
    let sp = if entry == Entry::Basic { 0xf6 } else { m.r.sp };
    s += &format!("        ldx #${:02X}\n        txs\n        lda #$35\n        sta $01\n", sp);
    if !color.is_empty() {
        s += "        lda #<cr_tab\n        sta dc_src\n        lda #>cr_tab\n        sta dc_src+1\n        lda #$00\n        sta dc_dst\n        lda #$d8\n        sta dc_dst+1\n        jsr dc_decrunch\n";
    }
    s += "rs_run\n        jsr rs_get\n        beq rs_e\n        tax\n        jsr rs_get\n        sta rs_st+1\n        jsr rs_get\n        sta rs_st+2\nrs_cp\n        jsr rs_get\nrs_st\n        sta $ffff\n        inc rs_st+1\n        bne rs_n\n        inc rs_st+2\nrs_n\n        dex\n        bne rs_cp\n        beq rs_run\nrs_e\n        lda $dc0d\n        lda $dd0d\n";
    match entry {
        Entry::Basic => {
            s += "        lda #$37\n        sta $01\n        cli\n        jsr $a659\nfr_go\n        jmp $a7ae\n";
        }
        Entry::Jump => match wipe {
            Some(a) => s += &format!("fr_go\n        jmp ${:04X}\n", a),
            None => s += &go_source(m),
        },
    }
    s += "rs_get\n        lda rs_tab\n        inc rs_get+1\n        bne rs_g\n        inc rs_get+2\nrs_g\n        cmp #0\n        rts\n";
    s += &decrunch::routine(mode, Lang::En, "");
    s += "sg_tab\n";
    for (d, src) in segs {
        s += &format!("        !byte ${:02X},${:02X},${:02X},${:02X}\n", d >> 8, d & 255, src & 255, src >> 8);
    }
    s += "        !byte 0\n";
    for (label, data) in [("rs_tab", table), ("cr_tab", color)] {
        s += &format!("{}\n", label);
        for c in data.chunks(16) {
            let b: Vec<String> = c.iter().map(|v| format!("${:02X}", v)).collect();
            s += &format!("        !byte {}\n", b.join(","));
        }
    }
    s
}

/// `low`: the program still needs what the loader left in $0200-$03FF.
pub fn build(m: &Machine, entry: Entry, low: bool) -> Result<Built, String> {
    let mut last = String::new();
    // First choice: also clear the memory that the PRG file itself occupied.
    // Strong first: a smaller file also leaves more free memory.
    for (mode, clean) in [(Mode::Strong, true), (Mode::Strong, false), (Mode::Fast, false)] {
        let clean = clean && entry == Entry::Jump;
        let mut full = None;
        let mut r = build_mode(m, entry, mode, low, clean, None, &mut full);
        if let (Err(_), Some(w)) = (&r, full) {
            // no free memory: borrow an area filled with one value and
            // clean it afterwards
            r = build_mode(m, entry, mode, low, clean, Some(w), &mut None);
        }
        match r {
            Ok(b) => return Ok(b),
            Err(e) => {
                if last.is_empty() {
                    last = e
                }
            }
        }
    }
    Err(last)
}

/// Routine in the dead part of the stack page: cleans the borrowed area.
fn wipe_source(m: &Machine, at: usize, hole: u32, pages: u32, v: u8) -> String {
    let mut s = format!("* = ${:04X}\n        ldx #0\n        lda #${:02X}\nw_l\n", at, v);
    for k in 0..pages {
        s += &format!("        sta ${:04X},x\n", hole + k * 256);
    }
    s + "        inx\n        bne w_l\n" + &go_source(m)
}

fn go_source(m: &Machine) -> String {
    format!(
        "        lda #${:02X}\n        sta $01\n        lda #${:02X}\n        pha\n        lda #${:02X}\n        ldx #${:02X}\n        ldy #${:02X}\n        plp\nfr_go\n        jmp ${:04X}\n",
        m.ram[1] | 0x20,
        m.r.p & !0x10,
        m.r.a,
        m.r.x,
        m.r.y,
        m.r.pc
    )
}

/// `wipe`: (address, pages) of a borrowed area. `full` is set when the build
/// fails only because there is no free memory.
fn build_mode(m: &Machine, entry: Entry, mode: Mode, low: bool, clean: bool, wipe: Option<(u32, u32)>, full: &mut Option<(u32, u32)>) -> Result<Built, String> {
    let from = if low { 0x0200 } else { 0x0400 };
    let mut gap = 64;
    let mut segs = merge(m, from, gap);
    while segs.len() > 12 {
        gap *= 2;
        segs = merge(m, from, gap);
    }
    if segs.is_empty() {
        return Err("Es wurden keine Daten geladen / no data was loaded".into());
    }
    let shown = segs.clone();
    if clean {
        let mut v = vec![];
        for r in segs.iter().filter(|s| s.1 <= 0x0801) {
            v.push(*r);
        }
        let first = segs.iter().filter(|s| s.1 > 0x0801 && s.0 < 0xa000).map(|s| s.0).min().unwrap_or(0x0801).min(0x0801);
        let last = segs.iter().filter(|s| s.1 > 0x0801 && s.0 < 0xa000).map(|s| s.1).max().unwrap_or(0).max(0xa000);
        v.push((first, last));
        v.extend(segs.iter().filter(|s| s.0 >= 0xa000));
        segs = v;
    }
    if let Some((h, pages)) = wipe {
        segs = segs
            .iter()
            .flat_map(|&(a, b)| [(a, b.min(h)), (a.max(h + pages * 256), b)])
            .filter(|(a, b)| a < b)
            .collect();
    }
    let mut runs = Runs(Vec::new());
    // tiny ranges go into the table
    segs.retain(|&(a, b)| {
        if b - a <= 24 && !(0xd000..0xe000).contains(&a) {
            (a..b).for_each(|x| runs.add(x as u16, m.ram[x as usize]));
            false
        } else {
            true
        }
    });

    // pack; the last bytes below $FFFF may have to stay unpacked
    let mut tail = 0u32;
    let (packed, starts, tail_at) = loop {
        let mut s2 = segs.clone();
        let mut tail_at = 0;
        if tail > 0 {
            if let Some(l) = s2.last_mut() {
                l.1 -= tail.min(l.1 - l.0 - 1);
                tail_at = l.1;
            }
        }
        let mut packed = Vec::new();
        let mut info = Vec::new();
        for &(a, b) in &s2 {
            let d = &m.ram[a as usize..b as usize];
            let c = mode.compress(d);
            let (check, diff) = mode.decompress(&c)?;
            if check != d {
                return Err("Interner Fehler beim Packen / internal pack error".into());
            }
            info.push((a, b, packed.len() as u32, diff.max(0) as u32));
            packed.extend(c);
        }
        let p = TOP - packed.len() as u32;
        let fits = info.iter().enumerate().all(|(i, &(a, b, off, diff))| {
            let src = p + off;
            let own = src >= a + diff || src >= b;
            let next = info.get(i + 1).map_or(true, |n| p + n.2 >= b);
            own && next
        });
        if fits {
            break (packed, info.iter().map(|x| (x.0, p + x.2)).collect::<Vec<_>>(), tail_at);
        }
        tail = if tail == 0 { 8 } else { tail * 2 };
        if tail > 128 {
            return Err("Das Programm füllt den ganzen Speicher und passt nicht in ein PRG / the program fills the whole memory and does not fit into one PRG".into());
        }
    };
    if tail > 0 {
        let e = segs.last().unwrap().1;
        for a in tail_at..e {
            runs.add(a as u16, m.ram[a as usize]);
        }
    }
    chips(m, &mut runs);
    // the cleaning routine sits directly below the stack
    let wipe_len = 32 + 3 * wipe.map_or(0, |w| w.1 as usize);
    let wipe_at = (0x100 + m.r.sp as usize - 6).saturating_sub(wipe_len).max(0x100);
    low_memory(m, entry, low, if wipe.is_some() { (wipe_at, wipe_at + wipe_len) } else { (0, 0) }, &mut runs);
    let wipe_go = match wipe {
        Some((h, pages)) => {
            let a = asm::assemble(&wipe_source(m, wipe_at, h, pages, m.ram[h as usize]), &|_| None)?;
            let go = a.sym("fr_go")?;
            let code = a.single()?;
            if code.1.len() > wipe_len {
                return Err("Interner Fehler / internal error (wipe)".into());
            }
            runs.0.push(code);
            Some(go)
        }
        None => None,
    };
    let table = runs.table();
    // colour RAM as the loader left it
    let mut color = if m.color_wrote { mode.compress(&m.color[..1000]) } else { vec![] };
    let mut notes = Vec::new();
    if color.len() > 800 {
        color.clear();
        notes.push("color".to_string());
    }
    let plen = packed.len() as u32;
    let p = TOP - plen;

    let assemble = |at: u32, from: u32| -> Result<(Vec<u8>, u16), String> {
        let a = asm::assemble(&hole_source(m, at, entry, mode, (from, p, plen), &starts, &table, &color, wipe.map(|_| wipe_at)), &|_| None)?;
        let go = a.sym("fr_go")?;
        Ok((a.single()?.1, go))
    };
    let clen = assemble(0xc000, 0x2000)?.0.len() as u32;
    // stub: 12 bytes BASIC + copy loop
    let stub = |hole: u32| -> Result<Vec<u8>, String> {
        let pages = (clen + 255) / 256;
        let mut s = String::from("* = $0801\n!byte $0b,$08,$0a,$00,$9e,$32,$30,$36,$31,$00,$00,$00\n        sei\n        ldx #0\nst_l\n");
        for k in 0..pages {
            s += &format!("        lda st_e+{},x\n        sta ${:04X},x\n", k * 256, hole + k * 256);
        }
        s += &format!("        inx\n        bne st_l\n        lda #$34\n        sta $01\n        jmp ${:04X}\nst_e\n", hole);
        Ok(asm::assemble(&s, &|_| None)?.single()?.1)
    };
    let pages = (clen + 255) / 256;
    if pages > 6 {
        return Err("Zu viele Einzeldaten / too much scattered data".into());
    }
    let slen = stub(0xc000)?.len() as u32;
    let from = 0x0801 + slen + clen;
    let file_end = from + plen;
    if file_end > 0xd000 {
        return Err(format!("Das PRG wäre zu groß (Ende ${:04X}) / the PRG would be too large", file_end));
    }
    // free memory for the unpacker (whole pages are copied)
    let need = pages * 256;
    let mut busy: Vec<(u32, u32)> = segs.clone();
    busy.push((0x0801, file_end));
    busy.push((p, TOP));
    let free = |a: u32| {
        let e = a + need;
        let allowed = a >= 0x0334 && (e <= 0xa000 || (a >= 0xc000 && e <= 0xd000));
        let keep = runs.0.iter().any(|(x, d)| (*x as u32) < e && *x as u32 + d.len() as u32 > a);
        allowed && !keep && !busy.iter().any(|b| a < b.1 && b.0 < e)
    };
    let hole = match wipe {
        Some((h, n)) if n >= pages && (file_end <= h || h + n * 256 <= 0x0801) && h + n * 256 <= p => h,
        Some(_) => return Err("Kein Platz / no room".into()),
        None => {
            let h = (0xc000..0xd000)
                .step_by(256)
                .chain((0x0800..0xa000).rev().step_by(16))
                .chain((0x0334..0x0800).step_by(4))
                .find(|a| free(*a));
            if h.is_none() && entry == Entry::Jump && m.r.sp >= 0x70 {
                *full = same_value(m, &runs, file_end + 512, p.saturating_sub(512), pages);
            }
            h.ok_or("Kein freier Speicher für den Entpacker / no free memory for the unpacker")?
        }
    };
    let (code, go) = assemble(hole, from)?;
    let mut prg = vec![0x01, 0x08];
    prg.extend(stub(hole)?);
    prg.extend(&code);
    prg.extend(&packed);

    let check_color = !color.is_empty();
    verify(m, &prg, wipe_go.unwrap_or(go), &shown, entry, check_color)?;
    Ok(Built { prg, areas: shown, entry: if entry == Entry::Jump { Some(m.r.pc) } else { None }, notes })
}

/// Area filled with one single value, large enough for the unpacker.
fn same_value(m: &Machine, runs: &Runs, from: u32, to: u32, pages: u32) -> Option<(u32, u32)> {
    let need = pages * 256;
    let touched = |a: u32| runs.0.iter().any(|(x, d)| (*x as u32) < a + need && *x as u32 + d.len() as u32 > a);
    let mut run = 0;
    for (lo, hi) in [(0xc000, 0xd000), (from, 0xa000)] {
        for a in lo.max(from)..hi.min(to) {
            run = if a > lo.max(from) && m.ram[a as usize] == m.ram[a as usize - 1] { run + 1 } else { 1 };
            if run >= need && !touched(a + 1 - need) {
                return Some((a + 1 - need, pages));
            }
        }
        run = 0;
    }
    None
}

/// Start the new PRG in the emulator and compare memory and registers.
fn verify(m: &Machine, prg: &[u8], go: u16, segs: &[(u32, u32)], entry: Entry, color: bool) -> Result<(), String> {
    let tap = Tap { version: 1, pulses: vec![1000], time: vec![0, 1000], truncated: false };
    let mut t = Machine::new(&tap, &[], 0);
    t.ram[0x0801..0x0801 + prg.len() - 2].copy_from_slice(&prg[2..]);
    t.r.pc = 0x080d;
    while t.r.pc != go && t.halt.is_none() && t.cyc < 200_000_000 {
        t.step();
    }
    let same = |a: u32, b: u32| t.ram[a as usize..b as usize] == m.ram[a as usize..b as usize];
    let regs = entry == Entry::Basic || (t.r.a, t.r.x, t.r.y, t.r.sp, t.r.p & I) == (m.r.a, m.r.x, m.r.y, m.r.sp, m.r.p & I);
    let colors = !color || t.color[..1000] == m.color[..1000];
    if t.r.pc != go || !regs || !colors || !segs.iter().all(|s| same(s.0, s.1)) {
        return Err("Prüfung des fertigen PRG fehlgeschlagen / verification of the finished PRG failed".into());
    }
    Ok(())
}
