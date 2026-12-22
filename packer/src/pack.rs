//! Front ends: pack a C64 program into a self-starting PRG, or pack a
//! data block into a .bin plus an ACME decruncher source.

use crate::asm;
use crate::cpu::Cpu;
use crate::decrunch::{self, Lang, ZP_BYTES};
use crate::Mode;

pub const PAL_HZ: f64 = 985_248.0;
const STUB_ADDR: u16 = 0x080d;

fn stub_len(decr_len: usize) -> u32 {
    if decr_len <= 255 {
        15
    } else {
        26
    }
}
const PRG_ZP: u16 = 0x02;

// ------------------------------------------------------------------ analysis

#[derive(Debug, Clone)]
pub struct PrgInfo {
    pub load: u16,
    /// exclusive end address
    pub end: u32,
    pub size: usize,
    /// SYS address found in the first BASIC line
    pub sys: Option<u16>,
    /// true if the BASIC part is just one line with SYS
    pub sys_only: bool,
    /// a BASIC program at $0801
    pub basic: bool,
}

pub fn analyze_prg(prg: &[u8]) -> Result<PrgInfo, String> {
    if prg.len() < 3 {
        return Err("Datei zu kurz / file too short".into());
    }
    let load = u16::from_le_bytes([prg[0], prg[1]]);
    let size = prg.len() - 2;
    let end = load as u32 + size as u32;
    if end > 0x10000 {
        return Err("Programm reicht über $FFFF / program exceeds $FFFF".into());
    }
    let mut sys = None;
    let mut sys_only = false;
    let mut basic = false;
    if load == 0x0801 && size >= 6 {
        let d = &prg[2..];
        let link = u16::from_le_bytes([d[0], d[1]]);
        if link > 0x0801 && (link as usize) < 0x0801 + size {
            basic = true;
            // first line tokens start at d[4]
            let mut i = 4;
            while i < d.len() && d[i] != 0 {
                if d[i] == 0x9e {
                    let mut j = i + 1;
                    while j < d.len() && (d[j] == b' ' || d[j] == b'(') {
                        j += 1;
                    }
                    let mut v: u32 = 0;
                    let mut digits = 0;
                    while j < d.len() && d[j].is_ascii_digit() && digits < 5 {
                        v = v * 10 + (d[j] - b'0') as u32;
                        j += 1;
                        digits += 1;
                    }
                    if digits > 0 && v < 0x10000 {
                        sys = Some(v as u16);
                    }
                    break;
                }
                i += 1;
            }
            let next = (link - 0x0801) as usize;
            if next + 1 < d.len() && d[next] == 0 && d[next + 1] == 0 {
                sys_only = sys.is_some();
            }
        }
    }
    Ok(PrgInfo { load, end, size, sys, sys_only, basic })
}

// ------------------------------------------------------------------ helpers

fn overlaps(a: (u32, u32), b: (u32, u32)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

fn hex(v: u32) -> String {
    format!("${:04X}", v)
}

/// A memory region for the memory map in the UI.
#[derive(Debug, Clone)]
pub struct Region {
    pub start: u32,
    pub end: u32,
    pub kind: &'static str, // "orig", "packed", "decr", "stub", "file"
}

// ------------------------------------------------------------------ PRG mode

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Start {
    Jump(u16),
    Basic,
}

#[derive(Debug, Clone)]
pub struct PrgOptions {
    pub mode: Mode,
    pub start: Start,
    /// value for $01 before jumping to the program (ignored for BASIC)
    pub final01: u8,
    pub effect: Effect,
    /// text shown at the bottom right while decrunching (max 20 chars, may be empty)
    pub text: String,
}

/// Effect while decrunching.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    None,
    /// flashing border
    Border,
    /// flashing text (reverse on/off)
    Text,
    /// flashing border and flashing text
    Both,
}

pub const MAX_TEXT: usize = 20;

/// Convert text to C64 screen codes (upper case / graphics charset).
pub fn screen_codes(text: &str) -> Result<Vec<u8>, String> {
    let mut v = Vec::new();
    for ch in text.chars() {
        let c = ch.to_ascii_uppercase();
        let code = match c {
            '@' => 0,
            'A'..='Z' => c as u8 - b'A' + 1,
            '[' => 27,
            '£' => 28,
            ']' => 29,
            ' '..='?' => c as u8,
            'Ä' | 'ä' => 1,
            'Ö' | 'ö' => 15,
            'Ü' | 'ü' => 21,
            _ => return Err(format!("Zeichen '{}' gibt es auf dem C64 nicht / character '{}' is not available on the C64", ch, ch)),
        };
        v.push(code);
    }
    if v.len() > MAX_TEXT {
        return Err(format!("Text zu lang (max. {} Zeichen) / text too long (max. {} characters)", MAX_TEXT, MAX_TEXT));
    }
    Ok(v)
}

/// Effect settings used for code generation.
#[derive(Clone)]
struct Fx {
    border: bool,
    text: Vec<u8>,
    text_blink: bool,
}

impl Fx {
    fn text_addr(&self) -> u32 {
        0x07c0 + 40 - self.text.len() as u32
    }
    /// code run per token
    fn token_code(&self) -> String {
        let mut s = String::new();
        if self.border {
            s += "        inc $d020\n";
        }
        if self.text_blink && !self.text.is_empty() {
            s += &format!(
                "        inc dp_cnt\n        lda dp_cnt\n        and #$7f\n        bne dp_nb\n        ldx #{}\ndp_bl\n        lda ${:04X},x\n        eor #$80\n        sta ${:04X},x\n        dex\n        bpl dp_bl\ndp_nb\n",
                self.text.len() - 1,
                self.text_addr(),
                self.text_addr()
            );
        }
        s
    }
}

#[derive(Debug, Clone)]
pub struct PrgOutput {
    pub file: Vec<u8>,
    pub orig_start: u32,
    pub orig_end: u32,
    pub packed_len: usize,
    pub decr_addr: u32,
    pub decr_len: usize,
    pub data_addr: u32,
    pub file_end: u32,
    pub mem_cfg: u8,
    pub cycles: u64,
    pub regions: Vec<Region>,
    pub warnings: Vec<String>,
}

fn prg_spot_source(opts: &PrgOptions, spot: u16, mem_cfg: u8, fx: &Fx, mv: Option<(u32, u32, u32)>, src: u32, dst: u32, end: u32) -> String {
    let mut s = String::new();
    s += &format!("DC_ZP = ${:02X}\n", PRG_ZP);
    s += &decrunch::zp_defs();
    s += &format!("        * = ${:04X}\n", spot);
    s += "        sei\n";
    if !fx.text.is_empty() {
        // write the text while I/O is still visible (colour RAM)
        let a = fx.text_addr();
        s += &format!(
            "        ldx #{}\ndp_txt\n        lda dp_text,x\n        sta ${:04X},x\n        lda $0286\n        sta ${:04X},x\n        dex\n        bpl dp_txt\n",
            fx.text.len() - 1,
            a,
            a - 0x0400 + 0xd800
        );
    }
    s += &format!("        lda #${:02X}\n        sta $01\n", mem_cfg);
    s += &format!("        ldx #{}\ndp_save\n        lda DC_ZP,x\n        sta dp_zpbuf,x\n        dex\n        bpl dp_save\n", ZP_BYTES - 1);
    if fx.border {
        s += "        lda $d020\n        sta dp_col\n";
    }
    if let Some((from, to, len)) = mv {
        // move packed data upwards (backwards copy)
        let h = len >> 8;
        let l = len & 0xff;
        let fb = from + h * 256;
        let tb = to + h * 256;
        s += &format!(
            "        lda #<${:04X}\n        sta dc_from\n        lda #>${:04X}\n        sta dc_from+1\n        lda #<${:04X}\n        sta dc_dst\n        lda #>${:04X}\n        sta dc_dst+1\n",
            fb & 0xffff, fb & 0xffff, tb & 0xffff, tb & 0xffff
        );
        s += &format!("        ldy #{}\n        beq dp_mpages\ndp_mtail\n        dey\n        lda (dc_from),y\n        sta (dc_dst),y\n        tya\n        bne dp_mtail\n", l);
        s += &format!("dp_mpages\n        ldx #{}\n        beq dp_mdone\ndp_mpage\n        dec dc_from+1\n        dec dc_dst+1\n        ldy #$ff\ndp_mbyte\n        lda (dc_from),y\n        sta (dc_dst),y\n        dey\n        bne dp_mbyte\n        lda (dc_from),y\n        sta (dc_dst),y\n        dex\n        bne dp_mpage\ndp_mdone\n", h);
    }
    s += &format!(
        "        lda #<${:04X}\n        sta dc_src\n        lda #>${:04X}\n        sta dc_src+1\n        lda #<${:04X}\n        sta dc_dst\n        lda #>${:04X}\n        sta dc_dst+1\n        jsr dc_decrunch\n",
        src, src, dst, dst
    );
    s += &format!("        ldx #{}\ndp_rest\n        lda dp_zpbuf,x\n        sta DC_ZP,x\n        dex\n        bpl dp_rest\n", ZP_BYTES - 1);
    if fx.border {
        s += "        lda dp_col\n        sta $d020\n";
    }
    if fx.text_blink && !fx.text.is_empty() {
        // leave the text in normal (not reversed) form
        s += &format!(
            "        ldx #{}\ndp_tn\n        lda ${:04X},x\n        and #$7f\n        sta ${:04X},x\n        dex\n        bpl dp_tn\n",
            fx.text.len() - 1,
            fx.text_addr(),
            fx.text_addr()
        );
    }
    match opts.start {
        Start::Basic => {
            s += &format!(
                "        lda #$37\n        sta $01\n        lda #<${:04X}\n        sta $2d\n        lda #>${:04X}\n        sta $2e\n        cli\ndp_final\n        jsr $a659\n        jmp $a7ae\n",
                end & 0xffff, end & 0xffff
            );
        }
        Start::Jump(a) => {
            s += &format!("        lda #${:02X}\n        sta $01\n        cli\ndp_final\n        jmp ${:04X}\n", opts.final01, a);
        }
    }
    s += &decrunch::routine(opts.mode, Lang::En, &fx.token_code());
    s += &format!("dp_zpbuf\n        !fill {}, 0\n", ZP_BYTES);
    if fx.border {
        s += "dp_col  !byte 0\n";
    }
    if fx.text_blink && !fx.text.is_empty() {
        s += "dp_cnt  !byte 0\n";
    }
    if !fx.text.is_empty() {
        let b: Vec<String> = fx.text.iter().map(|c| format!("${:02X}", c)).collect();
        s += &format!("dp_text !byte {}\n", b.join(","));
    }
    s
}

fn assemble_block(src: &str) -> Result<(u16, Vec<u8>), String> {
    asm::assemble(src, &|_| None)?.single()
}

pub fn pack_prg(prg: &[u8], opts: &PrgOptions) -> Result<PrgOutput, String> {
    let info = analyze_prg(prg)?;
    let data = &prg[2..];
    let s = info.load as u32;
    let e = info.end;
    let mut warnings = Vec::new();
    if s < 0x0200 {
        return Err("Programme unter $0200 werden nicht unterstützt / programs below $0200 are not supported".into());
    }
    if opts.start == Start::Basic && info.load != 0x0801 {
        return Err("BASIC-Start nur für Programme ab $0801 / BASIC start needs load address $0801".into());
    }
    let packed = opts.mode.compress(data);
    let (check, maxdiff) = opts.mode.decompress(&packed)?;
    if check != data {
        return Err("Interner Fehler: Packen/Entpacken stimmt nicht überein / internal pack error".into());
    }
    let plen = packed.len() as u32;
    let p_min = s + maxdiff.max(0) as u32;
    if p_min + plen > 0x10000 {
        return Err("Kein Platz für die gepackten Daten hinter dem Programm / no room above the program for in-place decrunching".into());
    }
    // first pass: sizes of both variants (addresses do not change sizes)
    let probe = |mv: bool, fx: &Fx, cfg: u8| -> Result<usize, String> {
        let m = if mv { Some((0x1000, 0x2000, plen)) } else { None };
        let src = prg_spot_source(opts, 0xc000, cfg, fx, m, 0x2000, s, e);
        Ok(assemble_block(&src)?.1.len())
    };
    // memory configuration: does anything touch $D000-$DFFF?
    let io = (0xd000, 0xe000);
    let mem_cfg: u8 = if overlaps((s, e), io) || overlaps((p_min, p_min + plen), io) { 0x34 } else { 0x35 };
    let mut fx = Fx {
        border: matches!(opts.effect, Effect::Border | Effect::Both),
        text: screen_codes(opts.text.trim_end())?,
        text_blink: matches!(opts.effect, Effect::Text | Effect::Both),
    };
    if fx.text_blink && fx.text.is_empty() {
        return Err("Für den blinkenden Text bitte einen Text eingeben / please enter a text for the flashing text".into());
    }
    if mem_cfg == 0x34 && fx.border {
        fx.border = false;
        warnings.push("Rahmen-Effekt abgeschaltet, weil der Bereich $D000-$DFFF benutzt wird / border effect disabled because $D000-$DFFF is used".into());
    }
    if !fx.text.is_empty() {
        let t = (fx.text_addr(), 0x07e8);
        if overlaps(t, (s, e)) || overlaps(t, (p_min, p_min + plen)) {
            fx.text.clear();
            fx.text_blink = false;
            warnings.push("Text nicht angezeigt, weil das Programm den Bildschirmspeicher benutzt / text not shown because the program uses screen memory".into());
        }
    }
    let len0 = probe(false, &fx, mem_cfg)?;
    let c0 = STUB_ADDR as u32 + stub_len(len0) + len0 as u32;
    // (move?, decruncher length, padding, final data address)
    let (mv, decr_len, pad, p) = if c0 >= p_min {
        (false, len0, 0u32, c0)
    } else if p_min - c0 <= 64 {
        (false, len0, p_min - c0, p_min)
    } else {
        let len1 = probe(true, &fx, mem_cfg)?;
        let c1 = STUB_ADDR as u32 + stub_len(len1) + len1 as u32;
        if c1 >= p_min {
            (false, len0, p_min - c0, p_min)
        } else {
            (true, len1, 0, p_min)
        }
    };
    if decr_len > 511 {
        return Err("Entpacker zu groß / decruncher too large".into());
    }
    let sl = stub_len(decr_len);
    let c = STUB_ADDR as u32 + sl + decr_len as u32 + pad; // packed data in file
    let file_end = c + plen;
    if file_end > 0xd000 {
        return Err(format!("Gepackte Datei zu groß zum Laden (Ende {}) / packed file too large to load", hex(file_end)));
    }
    if file_end > 0xa000 {
        warnings.push("Gepackte Datei reicht über $A000 (lädt trotzdem normal) / packed file extends beyond $A000".into());
    }
    // choose decruncher location
    let text_region = if fx.text.is_empty() { (0, 0) } else { (fx.text_addr(), 0x07e8) };
    let busy = [(s, e), (p, p + plen), (0x0801u32, file_end), text_region];
    // bytes the stub copies (256 is copied as 257 so the second loop runs)
    let copy_len = if decr_len == 256 { 257 } else { decr_len };
    let dl = copy_len as u32;
    let mut cands: Vec<u32> = vec![0x0334];
    cands.extend((0xc000..0xd000).step_by(256).map(|a| a as u32));
    cands.extend((0x0800..0xa000).step_by(256).map(|a| a as u32));
    cands.extend((0x0400..0x0800).step_by(256).map(|a| a as u32));
    let spot = cands
        .into_iter()
        .find(|&a| {
            let r = (a, a + dl);
            let allowed = (a == 0x0334 && a + dl <= 0x0400) || (a >= 0x0400 && a + dl <= 0xa000) || (a >= 0xc000 && a + dl <= 0xd000);
            allowed && !busy.iter().any(|b| overlaps(r, *b))
        })
        .ok_or("Kein freier Platz für den Entpacker / no free memory for the decruncher")?;
    if (0x0400..0x0800).contains(&spot) {
        warnings.push("Entpacker liegt im Bildschirmspeicher (kurz sichtbar) / decruncher placed in screen memory".into());
    }
    let mvp = if mv { Some((c, p, plen)) } else { None };
    let src = prg_spot_source(opts, spot as u16, mem_cfg, &fx, mvp, p, s, e);
    let spot_asm = asm::assemble(&src, &|_| None)?;
    let final_addr = spot_asm.sym("dp_final")?;
    let (_, decr) = spot_asm.single()?;
    if decr.len() != decr_len {
        return Err("Interner Fehler: Entpacker-Größe / internal decruncher size error".into());
    }
    // stub
    let src_addr = STUB_ADDR as u32 + sl;
    let mut stub_src = String::from("* = $0801\n!byte $0b,$08,$0a,$00,$9e,$32,$30,$36,$31,$00,$00,$00\n        sei\n");
    if decr_len <= 255 {
        stub_src += &format!(
            "        ldx #{}\nst_loop\n        lda ${:04X},x\n        sta ${:04X},x\n        dex\n        bne st_loop\n",
            decr_len,
            src_addr - 1,
            spot - 1
        );
    } else {
        stub_src += &format!(
            "        ldx #0\nst_l1\n        lda ${:04X},x\n        sta ${:04X},x\n        inx\n        bne st_l1\n        ldx #{}\nst_l2\n        lda ${:04X},x\n        sta ${:04X},x\n        dex\n        bne st_l2\n",
            src_addr,
            spot,
            copy_len - 256,
            src_addr + 255,
            spot + 255
        );
    }
    stub_src += &format!("        jmp ${:04X}\n", spot);
    let (_, stub) = assemble_block(&stub_src)?;
    if stub.len() as u32 != 12 + sl {
        return Err("Interner Fehler: Stub-Größe / internal stub size error".into());
    }
    let mut file = vec![0x01, 0x08];
    file.extend_from_slice(&stub);
    file.extend_from_slice(&decr);
    file.extend(std::iter::repeat(0).take(pad as usize));
    file.extend_from_slice(&packed);
    debug_assert_eq!(0x0801 + file.len() as u32 - 2, file_end);

    // verify in the 6502 emulator
    let stop = final_addr;
    let mut cpu = Cpu::new();
    // pseudo random garbage
    let mut r: u32 = 0x1234567;
    for b in cpu.mem.iter_mut() {
        r = r.wrapping_mul(1103515245).wrapping_add(12345);
        *b = (r >> 16) as u8;
    }
    let zp_before: Vec<u8> = cpu.mem[PRG_ZP as usize..(PRG_ZP + ZP_BYTES) as usize].to_vec();
    cpu.mem[0x0801..0x0801 + file.len() - 2].copy_from_slice(&file[2..]);
    cpu.mem[1] = 0x37;
    cpu.pc = STUB_ADDR;
    cpu.sp = 0xf6;
    let res = cpu.run_until(stop, 400_000_000);
    let ok = res.is_ok() && &cpu.mem[s as usize..e as usize] == data && cpu.mem[PRG_ZP as usize..(PRG_ZP + ZP_BYTES) as usize] == zp_before[..];
    let ok = ok
        && match opts.start {
            Start::Basic => cpu.mem[0x2d] as u32 | (cpu.mem[0x2e] as u32) << 8 == e && cpu.mem[1] == 0x37,
            Start::Jump(_) => cpu.mem[1] == opts.final01,
        }
        && (fx.text.is_empty() || {
            let a = fx.text_addr() as usize;
            cpu.mem[a..a + fx.text.len()] == fx.text[..]
        });
    if !ok {
        return Err(format!(
            "Prüfung im 6502-Emulator fehlgeschlagen / verification in the 6502 emulator failed{}",
            res.err().map(|e| format!(" ({})", e)).unwrap_or_default()
        ));
    }
    let mut regions = vec![
        Region { start: 0x0801, end: file_end, kind: "file" },
        Region { start: s, end: e, kind: "orig" },
        Region { start: p, end: p + plen, kind: "packed" },
        Region { start: spot, end: spot + dl, kind: "decr" },
    ];
    regions.retain(|r| r.end > r.start);
    Ok(PrgOutput {
        file,
        orig_start: s,
        orig_end: e,
        packed_len: packed.len(),
        decr_addr: spot,
        decr_len,
        data_addr: p,
        file_end,
        mem_cfg,
        cycles: cpu.cycles,
        regions,
        warnings,
    })
}

// ------------------------------------------------------------------ data mode

#[derive(Debug, Clone)]
pub struct DataOptions {
    pub mode: Mode,
    /// destination address (ZIEL)
    pub target: u16,
    /// address of the decruncher code
    pub code_addr: u16,
    pub zp: u8,
    /// include the .bin with !binary behind the code
    pub include_bin: bool,
    /// address of the packed data if not included
    pub source: u16,
    pub lang: Lang,
    pub bin_name: String,
    pub orig_name: String,
}

#[derive(Debug, Clone)]
pub struct DataOutput {
    pub bin: Vec<u8>,
    pub asm: String,
    pub orig_len: usize,
    pub cycles: u64,
    pub code_len: usize,
    pub regions: Vec<Region>,
    pub warnings: Vec<String>,
}

pub fn data_asm(opts: &DataOptions, orig_len: usize, packed_len: usize) -> String {
    let l = opts.lang;
    let mode = match (opts.mode, l) {
        (Mode::Strong, Lang::De) => "Stark",
        (Mode::Strong, Lang::En) => "Strong",
        (Mode::Fast, Lang::De) => "Schnell",
        (Mode::Fast, Lang::En) => "Fast",
    };
    let mut s = String::new();
    s += ";=============================================================\n";
    s += &format!("; C64-Packer 0.3 - {} \"{}\"\n", l.t("Entpacker für", "decruncher for"), opts.orig_name);
    s += &format!(
        "; {}: {}   {}: {} {}   {}: {} {}\n",
        l.t("Packmodus", "Mode"),
        mode,
        l.t("Original", "Original"),
        orig_len,
        l.t("Bytes", "bytes"),
        l.t("Gepackt", "Packed"),
        packed_len,
        l.t("Bytes", "bytes")
    );
    s += &format!("; {}: acme -f cbm -o {}.prg {}\n", l.t("Assemblieren", "Assemble"), opts.bin_name.trim_end_matches(".bin"), "<this file>");
    s += ";=============================================================\n\n";
    s += &format!("; ---- {} ----\n", l.t("Einstellungen (hier anpassen)", "settings (change here)"));
    s += &format!("ZIEL     = ${:04X}    ; {}\n", opts.target, l.t("hierhin werden die Daten entpackt", "the data is unpacked to this address"));
    if !opts.include_bin {
        s += &format!("QUELLE   = ${:04X}    ; {}\n", opts.source, l.t("hier liegt die .bin im Speicher", "address of the .bin in memory"));
    }
    s += &format!("DC_ZP    = ${:02X}      ; {}\n\n", opts.zp, l.t("11 freie Zeropage-Adressen ab hier", "11 free zero page bytes from here"));
    s += &format!("; ---- {} ----\n", l.t("Zeropage", "zero page"));
    s += &decrunch::zp_defs();
    s += "\n";
    s += &format!("        * = ${:04X}    ; {}\n\n", opts.code_addr, l.t("Adresse des Entpackers", "address of the decruncher"));
    s += &format!(
        "; ---- {} ----\n",
        l.t("Aufruf: jsr entpacken  (entpackt nach ZIEL)", "call: jsr entpacken  (unpacks to ZIEL)")
    );
    let src = if opts.include_bin { "dc_daten" } else { "QUELLE" };
    s += &format!(
        "entpacken\n        lda #<{0}\n        sta dc_src\n        lda #>{0}\n        sta dc_src+1\n        lda #<ZIEL\n        sta dc_dst\n        lda #>ZIEL\n        sta dc_dst+1\n        jmp dc_decrunch\n\n",
        src
    );
    s += &format!(
        "; {}\n; {}\n",
        l.t("Allgemeine Routine: dc_src und dc_dst setzen, dann jsr dc_decrunch.", "General routine: set dc_src and dc_dst, then jsr dc_decrunch."),
        l.t("So kann eine Routine beliebig viele Blöcke entpacken.", "One routine can unpack any number of blocks this way.")
    );
    s += &decrunch::routine(opts.mode, l, "");
    if opts.include_bin {
        s += &format!("\n; ---- {} ----\ndc_daten\n        !binary \"{}\"\n", l.t("gepackte Daten", "packed data"), opts.bin_name);
    }
    s
}

pub fn pack_data(data: &[u8], opts: &DataOptions) -> Result<DataOutput, String> {
    if data.is_empty() {
        return Err("Keine Daten / no data".into());
    }
    if opts.target as usize + data.len() > 0x10000 {
        return Err("Ziel + Länge reicht über $FFFF / target + length exceeds $FFFF".into());
    }
    if opts.zp as u16 + ZP_BYTES > 0x100 || opts.zp < 2 {
        return Err("Zeropage-Adresse ungültig ($02-$F5) / invalid zero page address".into());
    }
    let packed = opts.mode.compress(data);
    let (check, _maxdiff) = opts.mode.decompress(&packed)?;
    if check != data {
        return Err("Interner Fehler beim Packen / internal pack error".into());
    }
    let asm_text = data_asm(opts, data.len(), packed.len());
    let bin = packed.clone();
    let assembled = asm::assemble(&asm_text, &|_| Some(bin.clone()))?;
    let (code_start, code) = assembled.single()?;
    let code_start = code_start as u32;
    let mut warnings = Vec::new();
    let code_only = if opts.include_bin { code.len() - packed.len() } else { code.len() };
    let tgt = (opts.target as u32, opts.target as u32 + data.len() as u32);
    let src_region = if opts.include_bin {
        (code_start + code_only as u32, code_start + code.len() as u32)
    } else {
        (opts.source as u32, opts.source as u32 + packed.len() as u32)
    };
    if code_start as usize + code.len() > 0x10000 || src_region.1 > 0x10000 {
        return Err("Code/Daten reichen über $FFFF / code or data exceed $FFFF".into());
    }
    let zp = (opts.zp as u32, opts.zp as u32 + ZP_BYTES as u32);
    if overlaps(tgt, (code_start, code_start + code_only as u32)) {
        return Err("Ziel überschneidet den Entpacker / target overlaps the decruncher".into());
    }
    if overlaps(tgt, zp) || overlaps((code_start, code_start + code.len() as u32), zp) {
        return Err("Zeropage-Bereich wird überschrieben / zero page area overlaps".into());
    }
    if overlaps(tgt, src_region) {
        warnings.push("Ziel überschneidet die gepackten Daten / target overlaps the packed data".into());
    }
    // verify in emulator
    let mut cpu = Cpu::new();
    for seg in &assembled.segments {
        let a = seg.0 as usize;
        cpu.mem[a..a + seg.1.len()].copy_from_slice(&seg.1);
    }
    if !opts.include_bin {
        let a = opts.source as usize;
        cpu.mem[a..a + packed.len()].copy_from_slice(&packed);
    }
    let entry = assembled.sym("entpacken")?;
    // return address: a stop marker outside all regions
    let stop: u16 = [0x0002u16, 0x0100, 0xfff0, 0x0400]
        .into_iter()
        .find(|&a| {
            let r = (a as u32, a as u32 + 1);
            !overlaps(r, tgt) && !overlaps(r, src_region) && !overlaps(r, (code_start, code_start + code.len() as u32)) && !overlaps(r, zp)
        })
        .unwrap_or(0xfff0);
    cpu.sp = 0xff;
    let ret = stop.wrapping_sub(1);
    cpu.mem[0x1ff] = (ret >> 8) as u8;
    cpu.mem[0x1fe] = ret as u8;
    cpu.sp = 0xfd;
    cpu.pc = entry;
    let res = cpu.run_until(stop, 400_000_000);
    let ok = res.is_ok() && &cpu.mem[tgt.0 as usize..tgt.1 as usize] == data;
    if !ok {
        return Err(format!(
            "Prüfung im 6502-Emulator fehlgeschlagen / verification in the 6502 emulator failed{}",
            res.err().map(|e| format!(" ({})", e)).unwrap_or_default()
        ));
    }
    let regions = vec![
        Region { start: tgt.0, end: tgt.1, kind: "orig" },
        Region { start: src_region.0, end: src_region.1, kind: "packed" },
        Region { start: code_start, end: code_start + code_only as u32, kind: "decr" },
    ];
    Ok(DataOutput { bin: packed, asm: asm_text, orig_len: data.len(), cycles: cpu.cycles, code_len: code_only, regions, warnings })
}
