//! Builds one self-starting PRG from the memory of the finished C64.

use crate::cpu::I;
use crate::cpu::Regs;
use crate::machine::{char_byte, Cia, Machine, W_CPU, W_LOAD};
use crate::tap::Tap;
use crate::tiny;
use c64pack_core::decrunch::{self, Lang};
use c64pack_core::pack::{screen_codes, Effect};
use c64pack_core::{asm, Mode};

/// How the finished PRG should look.
#[derive(Clone, Debug)]
pub struct Options {
    /// false: store the program unpacked if it fits
    pub pack: bool,
    pub mode: Mode,
    pub effect: Effect,
    /// shown at the bottom right while unpacking (max. 20 characters)
    pub text: String,
    /// cheat menu at the start
    pub menu: Option<Menu>,
}

/// Selector that is shown before the program starts.
#[derive(Clone, Debug, Default)]
pub struct Menu {
    pub title: String,
    pub german: bool,
    /// label and changes in memory
    pub items: Vec<(String, Vec<(u16, u8)>)>,
}

pub const MAX_CHEATS: usize = 9;
pub const MAX_LABEL: usize = 26;

/// Screen codes; umlauts become AE, OE, UE, anything unknown a space.
fn screen(text: &str, max: usize) -> Vec<u8> {
    let t = text.to_uppercase().replace('Ä', "AE").replace('Ö', "OE").replace('Ü', "UE").replace('ẞ', "SS");
    let mut v: Vec<u8> = t.chars().map(|c| screen_codes(&c.to_string()).ok().and_then(|v| v.first().copied()).unwrap_or(0x20)).collect();
    v.truncate(max);
    v
}

impl Menu {
    fn check(&self) -> Result<(), String> {
        if self.items.len() > MAX_CHEATS {
            return Err("Höchstens 9 Cheats sind möglich / no more than 9 cheats are possible".into());
        }
        if self.items.iter().map(|i| i.1.len()).sum::<usize>() > 60 {
            return Err("Die Cheats ändern zu viele Speicherstellen / the cheats change too many memory locations".into());
        }
        Ok(())
    }

    /// Runs with the KERNAL before anything is unpacked. The answers are
    /// written into the unpacker (st_e+3...) which is still part of the file.
    fn source(&self) -> String {
        let n = self.items.len();
        let first = 7u32;
        let step = 2;
        let row = |r: u32, c: u32| 0x0400 + r * 40 + c;
        let mut text: Vec<(u32, u8, Vec<u8>)> = Vec::new();
        let mut center = |r: u32, color: u8, t: &str| {
            let v = screen(t, 38);
            text.push((row(r, (40 - v.len() as u32) / 2), color, v));
        };
        let l = |de: &'static str, en: &'static str| if self.german { de } else { en };
        center(1, 1, &self.title);
        center(3, 14, l("CHEAT-SELEKTOR", "CHEAT SELECTOR"));
        center(21, 15, l("CRSR ODER JOYSTICK 2: WAEHLEN", "CRSR OR JOYSTICK 2: MOVE"));
        center(22, 15, l("RETURN ODER FEUER: AENDERN", "RETURN OR FIRE: CHANGE"));
        center(23, 15, l("F1: SPIEL STARTEN", "F1: START GAME"));
        let gap = if n > 6 { 1 } else { step };
        let rows: Vec<u32> = (0..n as u32).map(|i| first + i * gap).chain([first + n as u32 * gap + 1]).collect();
        for (i, (label, _)) in self.items.iter().enumerate() {
            let mut v = vec![0x31 + i as u8, 0x20];
            v.extend(screen(label, MAX_LABEL));
            text.push((row(rows[i], 5), 13, v));
        }
        text.push((row(rows[n], 5), 7, screen(l("SPIEL STARTEN", "START GAME"), 30)));

        let bytes = |v: &[u8]| -> String {
            v.chunks(16).map(|c| format!("        !byte {}\n", c.iter().map(|b| format!("${:02X}", b)).collect::<Vec<_>>().join(","))).collect()
        };
        let mut s = String::from(
            "        cld\n        lda #0\n        sta $d020\n        sta $d021\n        jsr $e544\nmn_t\n        jsr mn_get\n        sta $fb\n        sta $fd\n        jsr mn_get\n        beq mn_draw\n        sta $fc\n        clc\n        adc #$d4\n        sta $fe\n        jsr mn_get\n        sta mn_c+1\n        ldy #0\nmn_tl\n        jsr mn_get\n        cmp #$ff\n        beq mn_t\n        sta ($fb),y\nmn_c\n        lda #0\n        sta ($fd),y\n        iny\n        bne mn_tl\n",
        );
        s += &format!("mn_draw\n        ldx #0\nmn_d1\n        lda mn_lo,x\n        sta $fb\n        sta $fd\n        lda mn_hi,x\n        sta $fc\n        clc\n        adc #$d4\n        sta $fe\n        ldy #0\n        lda #1\n        sta ($fd),y\n        lda #$20\n        cpx mn_cur\n        bne mn_d2\n        lda #$3e\nmn_d2\n        sta ($fb),y\n        cpx #{n}\n        beq mn_loop\n        stx mn_x+1\n        lda st_e+3,x\n        beq mn_d3\n        lda #4\nmn_d3\n        tax\n        ldy #31\nmn_d4\n        lda mn_word,x\n        sta ($fb),y\n        lda mn_wcol,x\n        sta ($fd),y\n        inx\n        iny\n        cpy #35\n        bne mn_d4\nmn_x\n        ldx #0\n        inx\n        bne mn_d1\n");
        // joystick: only changes count, short wait against bouncing contacts
        s += "mn_loop\n        jsr $ffe4\n        bne mn_key\n        lda $dc00\n        and #$1f\n        cmp mn_joy\n        beq mn_loop\n        sta mn_joy\n        ldy #12\nmn_w\n        dex\n        bne mn_w\n        dey\n        bne mn_w\n        lsr\n        bcc mn_up\n        lsr\n        bcc mn_down\n        and #4\n        beq mn_do\n        bne mn_loop\n";
        s += &format!("mn_key\n        cmp #$11\n        beq mn_down\n        cmp #$91\n        beq mn_up\n        cmp #$0d\n        beq mn_do\n        cmp #$20\n        beq mn_do\n        cmp #$85\n        bne mn_k1\n        jmp mn_go\nmn_k1\n        sec\n        sbc #$31\n        cmp #{n}\n        bcs mn_loop\n        tax\n        bcc mn_tog\n");
        s += &format!("mn_up\n        ldx mn_cur\n        bne mn_u1\n        ldx #{}\nmn_u1\n        dex\n        stx mn_cur\n        jmp mn_draw\nmn_down\n        ldx mn_cur\n        inx\n        cpx #{}\n        bne mn_e1\n        ldx #0\nmn_e1\n        stx mn_cur\n        jmp mn_draw\n", n + 1, n + 1);
        s += &format!("mn_do\n        ldx mn_cur\n        cpx #{n}\n        beq mn_go\nmn_tog\n        lda st_e+3,x\n        eor #1\n        sta st_e+3,x\n        jmp mn_draw\n");
        // clean up: the program must not notice the menu
        s += "mn_go\n        lda $dc00\n        and #$10\n        beq mn_go\n        jsr $e544\n        lda #$0e\n        sta $d020\n        lda #$06\n        sta $d021\n        lda #0\n        sta $c6\n        sta $fb\n        sta $fc\n        sta $fd\n        sta $fe\n        jmp st_go\n";
        s += "mn_get\n        lda mn_txt\n        inc mn_get+1\n        bne mn_g1\n        inc mn_get+2\nmn_g1\n        cmp #0\n        rts\n";
        s += &format!("mn_cur\n        !byte 0\nmn_joy\n        !byte $1f\nmn_word\n{}mn_wcol\n        !byte 10,10,10,10,5,5,5,5\n", bytes(&[screen(l("NEIN", "NO  "), 4), screen(l("JA  ", "YES "), 4)].concat()));
        s += &format!("mn_lo\n{}mn_hi\n{}mn_txt\n", bytes(&rows.iter().map(|r| row(*r, 3) as u8).collect::<Vec<_>>()), bytes(&rows.iter().map(|r| (row(*r, 3) >> 8) as u8).collect::<Vec<_>>()));
        for (a, c, v) in &text {
            s += &bytes(&[&[*a as u8, (*a >> 8) as u8, *c], &v[..], &[0xff]].concat());
        }
        s += "        !byte 0,0\n";
        s
    }

    /// Changes the finished memory for every cheat that was chosen.
    fn apply(&self) -> &'static str {
        "        lda #$34\n        sta $01\n        ldx #0\nch_l\n        ldy ch_tab,x\n        bmi ch_e\n        lda ch_on,y\n        beq ch_s\n        lda ch_tab+1,x\n        sta ch_st+1\n        lda ch_tab+2,x\n        sta ch_st+2\n        lda ch_tab+3,x\nch_st\n        sta $ffff\nch_s\n        inx\n        inx\n        inx\n        inx\n        bne ch_l\nch_e\n"
    }
    fn table(&self) -> Vec<u8> {
        let mut t = Vec::new();
        for (i, (_, p)) in self.items.iter().enumerate() {
            for (a, v) in p {
                t.extend([i as u8, *a as u8, (*a >> 8) as u8, *v]);
            }
        }
        t.push(0xff);
        t
    }
}

impl Default for Options {
    fn default() -> Self {
        Options { pack: true, mode: Mode::Strong, effect: Effect::None, text: String::new(), menu: None }
    }
}

/// Text and effect fit together and the C64 has all characters.
pub fn check_options(o: &Options) -> Result<(), String> {
    Fx::new(o, Pack::Crunch(o.mode)).map(|_| ())
}

#[derive(Clone)]
/// Everything of the C64 that is needed to build a PRG later.
pub struct Snapshot {
    r: Regs,
    ram: Vec<u8>,
    wrote: Vec<u8>,
    ran: Vec<bool>,
    color: Vec<u8>,
    color_wrote: bool,
    vic: [u8; 64],
    vic_wrote: [bool; 64],
    sid: [Option<u8>; 25],
    cia1: Cia,
    cia2: Cia,
    cia_wrote: [bool; 2],
    /// copies of the character ROM: (to, from, length)
    chars: Vec<(u16, u16, u16)>,
    /// own code below $0400
    own: Vec<bool>,
    /// time of the snapshot
    pub cyc: u64,
}

impl Snapshot {
    pub fn new(m: &Machine) -> Snapshot {
        // unused bytes keep the power-on pattern, some programs read them
        let ram = m.ram.clone();
        let mut chars: Vec<(u16, u16, u16)> = Vec::new();
        for (&a, &s) in &m.chars {
            if m.ram[a as usize] != char_byte(s) {
                continue;
            }
            match chars.last_mut() {
                Some(l) if l.0 + l.2 == a && l.1 + l.2 == s => l.2 += 1,
                _ => chars.push((a, s, 1)),
            }
        }
        chars.retain(|c| c.2 >= 8);
        chars.truncate(12);
        Snapshot {
            chars,
            own: vec![false; 0x0400],
            cyc: m.cyc,
            r: m.r,
            ram,
            wrote: m.wrote.clone(),
            ran: m.ran.clone(),
            color: m.color.clone(),
            color_wrote: m.color_wrote,
            vic: m.vic,
            vic_wrote: m.vic_wrote,
            sid: m.sid,
            cia1: m.cia1.clone(),
            cia2: m.cia2.clone(),
            cia_wrote: m.cia_wrote,
        }
    }
    /// C64 that continues exactly here.
    pub fn machine<'a>(&self, tap: &'a Tap, entry: Entry) -> Machine<'a> {
        let mut m = Machine::new(tap, &[], 0);
        m.r = self.r;
        m.ram = self.ram.clone();
        m.color = self.color.clone();
        m.vic = self.vic;
        m.cia1 = self.cia1.clone();
        m.cia2 = self.cia2.clone();
        // timers start again, there is no tape
        m.restart_timers();
        if entry == Entry::Basic {
            m.r.pc = 0xa871;
            m.r.p &= !I;
        }
        m
    }
    pub fn ram(&self) -> &[u8] {
        &self.ram
    }
    /// C64 after LOAD of a normal file at $0801.
    pub fn from_file(prg: &[u8]) -> Snapshot {
        let tap = Tap { version: 1, pulses: vec![1000], time: vec![0, 1000], truncated: false, sides: vec![] };
        let mut m = Machine::new(&tap, &[], 0);
        let s = u16::from_le_bytes([prg[0], prg[1]]) as usize;
        let e = s + prg.len() - 2;
        m.ram[s..e].copy_from_slice(&prg[2..]);
        m.wrote[s..e].fill(W_LOAD);
        for a in [0x2d, 0x2f, 0x31] {
            m.poke16(a, e as u16);
        }
        Snapshot::new(&m)
    }
    /// Change bytes of the program.
    pub fn patch(&mut self, a: u16, data: &[u8]) {
        for (i, v) in data.iter().enumerate() {
            self.ram[a as usize + i] = *v;
            self.wrote[a as usize + i] = W_LOAD;
            if let Some(o) = self.own.get_mut(a as usize + i) {
                *o = true;
            }
        }
    }
    fn peek16(&self, a: u16) -> u16 {
        self.ram[a as usize] as u16 | (self.ram[a as usize + 1] as u16) << 8
    }
}

/// Storage of the memory areas inside the PRG.
#[derive(Clone, Copy, PartialEq)]
enum Pack {
    /// 2 bytes length + data
    Store,
    Crunch(Mode),
}

impl Pack {
    fn compress(self, d: &[u8]) -> Vec<u8> {
        match self {
            Pack::Store => [&(d.len() as u16).to_le_bytes()[..], d].concat(),
            Pack::Crunch(m) => m.compress(d),
        }
    }
    fn decompress(self, c: &[u8]) -> Result<(Vec<u8>, i64), String> {
        match self {
            Pack::Store => Ok((c[2..].to_vec(), 0)),
            Pack::Crunch(m) => m.decompress(c),
        }
    }
    fn routine(self, fx: &str) -> String {
        match self {
            Pack::Store => {
                // the copy routine at the end of the decruncher is all we need
                let r = decrunch::routine(Mode::Fast, Lang::En, "");
                let copy = &r[r.find("dc_copy\n        ldy").unwrap()..];
                format!("dc_decrunch\n        ldy #0\n        lda (dc_src),y\n        sta dc_len\n        iny\n        lda (dc_src),y\n        sta dc_len+1\n        clc\n        lda dc_src\n        adc #2\n        sta dc_from\n        lda dc_src+1\n        adc #0\n        sta dc_from+1\n{}", copy)
            }
            Pack::Crunch(m) => decrunch::routine(m, Lang::En, fx),
        }
    }
}

/// Effects while unpacking. All memory is RAM then ($01 = $34); INC $01
/// makes the I/O chips visible for a moment, so effects never touch the
/// program, even if it uses $D000-$DFFF.
#[derive(Clone)]
struct Fx {
    border: bool,
    blink: bool,
    text: Vec<u8>,
}

impl Fx {
    fn new(o: &Options, pack: Pack) -> Result<Fx, String> {
        let text = screen_codes(o.text.trim_end())?;
        let border = matches!(o.effect, Effect::Border | Effect::Both);
        let blink = matches!(o.effect, Effect::Text | Effect::Both);
        if blink && text.is_empty() {
            return Err("Für den blinkenden Text bitte einen Text eingeben / please enter a text for the flashing text".into());
        }
        if pack == Pack::Store {
            return Ok(Fx { border: false, blink: false, text: vec![] });
        }
        Ok(Fx { border, blink, text })
    }
    fn addr(&self) -> u32 {
        0x07e8 - self.text.len() as u32
    }
    fn begin(&self) -> String {
        // Code and data may pass through the screen memory: give all
        // characters the background colour, only the text is visible.
        let mut s = String::from("        inc $01\n        lda $d021\n        ldx #0\nfx_h\n");
        for k in 0..4 {
            s += &format!("        sta ${:04X},x\n", 0xd800 + k * 0x100);
        }
        s += "        inx\n        bne fx_h\n";
        if self.border {
            s += "        lda $d020\n        sta fx_col\n";
        }
        if !self.text.is_empty() {
            s += &format!(
                "        ldx #{}\nfx_t\n        lda fx_text,x\n        sta ${:04X},x\n        lda $0286\n        sta ${:04X},x\n        dex\n        bpl fx_t\n",
                self.text.len() - 1,
                self.addr(),
                self.addr() + 0xd400
            );
        }
        s + "        dec $01\n"
    }
    fn token(&self) -> String {
        let mut s = String::new();
        if self.border {
            s += "        inc $01\n        inc $d020\n        dec $01\n";
        }
        if self.blink {
            s += &format!(
                "        inc fx_cnt\n        lda fx_cnt\n        and #$7f\n        bne fx_nb\n        ldx #{}\nfx_bl\n        lda ${:04X},x\n        eor #$80\n        sta ${:04X},x\n        dex\n        bpl fx_bl\nfx_nb\n",
                self.text.len() - 1,
                self.addr(),
                self.addr()
            );
        }
        s
    }
    fn end(&self) -> &'static str {
        if self.border {
            "        lda fx_col\n        sta $d020\n"
        } else {
            ""
        }
    }
    fn data(&self) -> String {
        if !self.border && self.text.is_empty() {
            return String::new();
        }
        let mut s = String::from("fx_col\n        !byte 0\nfx_cnt\n        !byte 0\n");
        if !self.text.is_empty() {
            let b: Vec<String> = self.text.iter().map(|c| format!("${:02X}", c)).collect();
            s += &format!("fx_text\n        !byte {}\n", b.join(","));
        }
        s
    }
}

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
    pub packed: bool,
    pub notes: Vec<String>,
}

/// Zero page of the decruncher: BASIC work area, never needed at start.
const ZP: u8 = 0x57;
const TOP: u32 = 0x10000;

/// Written memory from `from` on as merged ranges.
pub fn areas(m: &Machine, from: u32) -> Vec<(u32, u32)> {
    merge(&m.wrote, from, 64)
}

fn merge(wrote: &[u8], from: u32, gap: u32) -> Vec<(u32, u32)> {
    let mut v: Vec<(u32, u32)> = Vec::new();
    for a in from..TOP {
        if wrote[a as usize] != 0 {
            match v.last_mut() {
                Some(l) if a - l.1 <= gap => l.1 = a + 1,
                _ => v.push((a, a + 1)),
            }
        }
    }
    v
}

#[derive(Clone)]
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

fn low_memory(m: &Snapshot, entry: Entry, low: bool, wipe: (usize, usize), r: &mut Runs) {
    // stack above the stack pointer
    if entry == Entry::Jump {
        // some programs keep marks below the stack pointer (copy protection)
        for a in 0x100..(0x100 + m.r.sp as usize).saturating_sub(5) {
            if (m.wrote[a] & W_CPU != 0 || m.own[a]) && !(wipe.0..wipe.1).contains(&a) {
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
        let used = entry == Entry::Jump && (a < 0x90 && !(0x73..0x8b).contains(&a) || (0xb7..0xc5).contains(&a));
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
    let fills = low_fills(m, low);
    let mut x = Runs(Vec::new());
    for a in (0x200..0x300usize).chain(0x334..0x400) {
        if low_var(m, a) && !fills.iter().any(|f| (f.0..f.0 + f.1).contains(&a)) {
            x.add(a as u16, m.ram[a]);
        }
    }
    if x.table().len() < 120 {
        r.0.extend(x.0);
    }
    for a in 0x200..0x400 {
        if m.own[a] {
            r.add(a as u16, m.ram[a]);
        }
    }
}

pub fn low_var(m: &Snapshot, a: usize) -> bool {
    m.wrote[a] != 0 && m.wrote[a] & W_LOAD == 0 && !m.ran[a]
}

/// Longer ranges in $0200-$03FF that the program cleared: (start, length).
fn low_fills(m: &Snapshot, low: bool) -> Vec<(usize, usize)> {
    let mut v: Vec<(usize, usize)> = Vec::new();
    if low {
        return v;
    }
    for a in (0x200..0x300usize).chain(0x334..0x400) {
        if low_var(m, a) && m.ram[a] == 0 {
            match v.last_mut() {
                Some(l) if l.0 + l.1 == a => l.1 += 1,
                _ => v.push((a, 1)),
            }
        }
    }
    v.retain(|f| f.1 >= 24);
    v.truncate(4);
    v
}

fn chips(m: &Snapshot, r: &mut Runs) {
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
        r.0.push((b, c.port.to_vec()));
        r.0.push((b + 2, c.ddr.to_vec()));
        r.0.push((b + 4, vec![c.latch[0] as u8, (c.latch[0] >> 8) as u8, c.latch[1] as u8, (c.latch[1] >> 8) as u8]));
        if c.tod_runs {
            // hours first, the tenths start the clock
            for i in (0..4).rev() {
                r.0.push((b + 8 + i as u16, vec![c.tod[i]]));
            }
        }
        r.0.push((b + 13, vec![0x7f]));
        // the tape line stays off, there is no tape any more
        let mask = c.mask & if k == 0 { 0x0f } else { 0x1f };
        // NMIs cannot be blocked: go_source() allows them at the very end
        if mask != 0 && k == 0 {
            r.0.push((b + 13, vec![0x80 | mask]));
        }
        r.0.push((b + 14, vec![c.cr[0] | 0x10, c.cr[1] | 0x10]));
    }
}

/// Data for the unpacker: memory/chip values, colour RAM, cheats.
struct Tables {
    runs: Vec<u8>,
    color: Vec<u8>,
    cheats: Vec<u8>,
    /// address if they are not part of the code
    at: Option<u32>,
}

impl Tables {
    fn all(&self) -> [(&'static str, &[u8]); 3] {
        [("rs_tab", &self.runs), ("cr_tab", &self.color), ("ch_tab", &self.cheats)]
    }
    fn offset(&self, label: &str) -> u32 {
        self.all().iter().take_while(|x| x.0 != label).map(|x| x.1.len() as u32).sum()
    }
    fn bytes(&self) -> Vec<u8> {
        self.all().iter().flat_map(|x| x.1.to_vec()).collect()
    }
}

#[allow(clippy::too_many_arguments)]
fn hole_source(m: &Snapshot, at: u32, low: bool, entry: Entry, mode: Pack, fx: &Fx, mv: (u32, u32, u32), segs: &[(u32, u32)], tables: &Tables, finish: Option<u32>, menu: Option<&Menu>) -> String {
    let (from, to, len) = mv;
    let mut s = format!("DC_ZP = ${:02X}\n", ZP);
    s += &decrunch::zp_defs();
    s += &format!("        * = ${:04X}\n", at);
    if let Some(c) = menu {
        // the answers of the menu, always 3 bytes behind the start
        s += &format!("        jmp ho_go\nch_on\n        !fill {}, 0\nho_go\n", c.items.len());
    }
    s += &fx.begin();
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
    s += fx.end();
    if tables.color.is_empty() {
        // normal colours after power-on
        s += "        lda #$0e\n        ldx #0\nfx_c\n        sta $d800,x\n        sta $d900,x\n        sta $da00,x\n        sta $db00,x\n        inx\n        bne fx_c\n";
    } else {
        s += "        lda #<cr_tab\n        sta dc_src\n        lda #>cr_tab\n        sta dc_src+1\n        lda #$00\n        sta dc_dst\n        lda #$d8\n        sta dc_dst+1\n        jsr dc_decrunch\n";
    }
    for (i, (a, n)) in low_fills(m, low).iter().enumerate() {
        s += &format!("        lda #0\n        ldx #{}\nlf_{i}\n        sta ${:04X},x\n        dex\n        bne lf_{i}\n        sta ${:04X}\n", n - 1, a, a);
    }
    if !m.chars.is_empty() {
        // the C64 brings its own character ROM
        s += "        lda #$33\n        sta $01\n";
        for (i, &(to, src, len)) in m.chars.iter().enumerate() {
            s += "        ldx #0\n";
            for k in 0..len / 256 {
                s += &format!("ch_{i}_{k}\n        lda ${:04X},x\n        sta ${:04X},x\n        inx\n        bne ch_{i}_{k}\n", src + k * 256, to + k * 256);
            }
            if len & 255 != 0 {
                let o = len & 0xff00;
                s += &format!("ch_{i}_r\n        lda ${:04X},x\n        sta ${:04X},x\n        inx\n        cpx #{}\n        bne ch_{i}_r\n", src + o, to + o, len & 255);
            }
        }
        s += "        lda #$35\n        sta $01\n";
    }
    s += "rs_run\n        jsr rs_get\n        beq rs_e\n        tax\n        jsr rs_get\n        sta rs_st+1\n        jsr rs_get\n        sta rs_st+2\nrs_cp\n        jsr rs_get\nrs_st\n        sta $ffff\n        inc rs_st+1\n        bne rs_n\n        inc rs_st+2\nrs_n\n        dex\n        bne rs_cp\n        beq rs_run\nrs_e\n        lda $dc0d\n        lda $dd0d\n";
    if let Some(c) = menu {
        s += c.apply();
    }
    match finish {
        Some(a) => s += &format!("fr_go\n        jmp ${:04X}\n", a),
        None => s += &go_source(m, entry),
    }
    s += "rs_get\n        lda rs_tab\n        inc rs_get+1\n        bne rs_g\n        inc rs_get+2\nrs_g\n        cmp #0\n        rts\n";
    s += &mode.routine(&fx.token());
    s += &fx.data();
    s += "sg_tab\n";
    for (d, src) in segs {
        s += &format!("        !byte ${:02X},${:02X},${:02X},${:02X}\n", d >> 8, d & 255, src & 255, src >> 8);
    }
    s += "        !byte 0\n";
    for (label, data) in tables.all() {
        match tables.at {
            // inside the packed data
            Some(at) => s = format!("{} = ${:04X}\n", label, at + tables.offset(label)) + &s,
            None => {
                s += &format!("{}\n", label);
                for c in data.chunks(16) {
                    let b: Vec<String> = c.iter().map(|v| format!("${:02X}", v)).collect();
                    s += &format!("        !byte {}\n", b.join(","));
                }
            }
        }
    }
    s
}

/// `low`: the program still needs what the loader left in $0200-$03FF.
pub fn build(m: &Snapshot, entry: Entry, low: bool, o: &Options) -> Result<Built, String> {
    let menu = o.menu.as_ref().filter(|c| !c.items.is_empty());
    if let Some(c) = menu {
        c.check()?;
    }
    let mut last = String::new();
    let other = if o.mode == Mode::Strong { Mode::Fast } else { Mode::Strong };
    let mut tries = Vec::new();
    if !o.pack {
        tries.push((Pack::Store, false));
    }
    // First choice: also clear the memory that the PRG file itself occupied.
    for mode in [o.mode, other] {
        tries.extend([(Pack::Crunch(mode), true), (Pack::Crunch(mode), false)]);
    }
    for (pack, clean) in tries {
        let clean = clean && entry == Entry::Jump;
        let fx = Fx::new(o, pack)?;
        let mut places = Vec::new();
        let mut r = build_mode(m, entry, pack, &fx, menu, low, clean, None, &mut places);
        // no free memory: the unpacker works inside the program and this
        // area is restored at the very end
        for place in places {
            if r.is_ok() {
                break;
            }
            r = build_mode(m, entry, pack, &fx, menu, low, clean, Some(place), &mut Vec::new());
        }
        match r {
            Ok(mut b) => {
                b.packed = pack != Pack::Store;
                if !o.pack && b.packed {
                    b.notes.push("mustpack".into());
                } else if pack == Pack::Crunch(other) {
                    b.notes.push(if other == Mode::Strong { "usestrong" } else { "usefast" }.into());
                }
                return Ok(b);
            }
            Err(e) => {
                // the reason of the last (smallest) try is the useful one
                if pack != Pack::Store && last.is_empty() {
                    last = e
                }
            }
        }
    }
    Err(last)
}

/// PAL/NTSC flag of the KERNAL, games read it.
const PAL: usize = 0x02a6;

/// Last routine: restores the area of the unpacker and starts the program.
/// `pad`: (position, NOPs) keeps the byte `ptf` free inside the code.
fn finish_source(m: &Snapshot, entry: Entry, at: u32, src: u32, l: &Place, pad: Option<(usize, usize)>) -> String {
    let mut s = format!("* = ${:04X}\n        lda #$34\n        sta $01\n", at);
    s += &tiny::source(ZP, src, l.start);
    // the last bytes would overwrite the end mark while it is still needed
    let mut parts = Vec::new();
    for a in l.end - 2..l.end {
        parts.push(format!("        lda #${:02X}\n        sta ${:04X}\n", m.ram[a as usize], a));
    }
    for i in 0..6 {
        let a = ZP as usize + i;
        parts.push(format!("        lda #${:02X}\n        sta ${:02X}\n", m.ram[a], a));
    }
    if let Some((k, n)) = pad {
        parts.insert(k, format!("{}        jmp pt_s\nptf\n        !byte ${:02X}\npt_s\n", "        nop\n".repeat(n), m.ram[PAL]));
    }
    s += &parts.concat();
    s + &go_source(m, entry)
}

/// Registers, memory configuration, jump.
fn go_source(m: &Snapshot, entry: Entry) -> String {
    if entry == Entry::Basic {
        // RUN clears the stack and returns to the address on it
        return "        lda #$37\n        sta $01\n        lda #$a7\n        pha\n        lda #$ad\n        pha\n        cli\nfr_go\n        jmp $a659\n".into();
    }
    let nmi = if m.cia_wrote[1] && m.cia2.pending() {
        // The loader left an NMI unanswered, so no other one can happen.
        // Do the same: cause one, catch it here, never read $DD0D.
        let c = &m.cia2;
        format!(
            "        lda #$35\n        sta $01\n        lda #<nm_h\n        sta $fffa\n        lda #>nm_h\n        sta $fffb\n        lda #$10\n        sta $dd04\n        lda #0\n        sta $dd05\n        lda #${:02X}\n        sta $dd0d\n        lda #$19\n        sta $dd0e\nnm_w\n        jmp nm_w\nnm_h\n        pla\n        pla\n        pla\n        lda #${:02X}\n        sta $fffa\n        lda #${:02X}\n        sta $fffb\n        lda #${:02X}\n        sta $dd04\n        lda #${:02X}\n        sta $dd05\n        lda #${:02X}\n        sta $dd0e\n",
            0x81 | c.mask,
            m.ram[0xfffa],
            m.ram[0xfffb],
            c.latch[0] & 255,
            c.latch[0] >> 8,
            c.cr[0] | 0x10
        )
    } else if m.cia_wrote[1] && m.cia2.mask & 0x1f != 0 {
        format!("        lda #$35\n        sta $01\n        lda #${:02X}\n        sta $dd0d\n", 0x80 | (m.cia2.mask & 0x1f))
    } else {
        String::new()
    };
    nmi + &format!(
        "        lda #${:02X}\n        sta $01\n        lda #${:02X}\n        pha\n        lda #${:02X}\n        ldx #${:02X}\n        ldy #${:02X}\n        plp\nfr_go\n        jmp ${:04X}\n",
        m.ram[1] | 0x20,
        m.r.p & !0x10,
        m.r.a,
        m.r.x,
        m.r.y,
        m.r.pc
    )
}

/// Area inside the program that is used by the unpacker.
#[derive(Clone)]
struct Place {
    start: u32,
    end: u32,
    /// room for the code at the beginning
    code: u32,
    /// packed content, it waits at the end of the area
    packed: Vec<u8>,
}

/// `place`: borrowed area. `places` gets possible areas when the build fails
/// only because there is no free memory.
fn build_mode(m: &Snapshot, entry: Entry, mode: Pack, fx: &Fx, menu: Option<&Menu>, low: bool, clean: bool, place: Option<Place>, places: &mut Vec<Place>) -> Result<Built, String> {
    let from = if low { 0x0200 } else { 0x0400 };
    let mut gap = 64;
    let mut segs = merge(&m.wrote, from, gap);
    while segs.len() > 12 {
        gap *= 2;
        segs = merge(&m.wrote, from, gap);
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
    if let Some(l) = &place {
        if m.chars.iter().any(|c| (c.0 as u32) < l.end && (c.0 + c.2) as u32 > l.start) {
            return Err("Kein Platz / no room".into());
        }
    }
    let mut notes = Vec::new();
    let mut fx = std::borrow::Cow::Borrowed(fx);
    if let Some(l) = &place {
        // the text would be in the middle of the unpacker
        if !fx.text.is_empty() && l.start < 0x07e8 && l.end > fx.addr() {
            fx = std::borrow::Cow::Owned(Fx { border: fx.border, blink: false, text: vec![] });
            notes.push("notext".to_string());
        }
        segs = segs.iter().flat_map(|&(a, b)| [(a, b.min(l.start)), (a.max(l.end), b)]).filter(|(a, b)| a < b).collect();
    }
    let fx = &*fx;
    let mut base = Runs(Vec::new());
    // the text stays visible until the end, then the program gets its bytes
    if !fx.text.is_empty() {
        let (ta, te) = (fx.addr(), 0x07e8);
        segs = segs.iter().flat_map(|&(a, b)| [(a, b.min(ta)), (a.max(te), b)]).filter(|(a, b)| a < b).collect();
        for a in ta..te {
            base.add(a as u16, m.ram[a as usize]);
        }
    }
    // tiny ranges go into the table
    segs.retain(|&(a, b)| {
        if b - a <= 24 && !(0xd000..0xe000).contains(&a) {
            (a..b).for_each(|x| base.add(x as u16, m.ram[x as usize]));
            false
        } else {
            true
        }
    });
    // colour RAM as the loader left it
    let mut color = if m.color_wrote { mode.compress(&m.color[..1000]) } else { vec![] };
    if color.len() > if mode == Pack::Store { 1002 } else { 800 } {
        color.clear();
        notes.push("color".to_string());
    }

    // the last bytes below $FFFF may have to stay unpacked
    let mut tail = 0u32;
    let (packed, starts, runs, tables, finish) = loop {
        let mut s2 = segs.clone();
        let mut runs = Runs(base.0.clone());
        if tail > 0 {
            if let Some(l) = s2.last_mut() {
                let cut = l.1 - tail.min(l.1 - l.0 - 1);
                for a in cut..l.1 {
                    runs.add(a as u16, m.ram[a as usize]);
                }
                l.1 = cut;
            }
        }
        chips(m, &mut runs);
        let finish = finish_at(m, entry, low, place.as_ref(), &segs, &mut runs)?;
        let mut tables = Tables { runs: runs.table(), color: color.clone(), cheats: menu.map_or(vec![], |c| c.table()), at: None };
        let mut mem = std::borrow::Cow::Borrowed(&m.ram);
        if let Some(l) = &place {
            // tables and packed content of the area travel with the data
            let wait = l.end - l.packed.len() as u32;
            let t = tables.bytes();
            let at = wait - (t.len() as u32).min(wait);
            if at < l.start + l.code {
                return Err("Kein Platz / no room".into());
            }
            tables.at = Some(at);
            mem.to_mut()[at as usize..wait as usize].copy_from_slice(&t);
            mem.to_mut()[wait as usize..l.end as usize].copy_from_slice(&l.packed);
            s2.push((at, l.end));
            s2.sort();
        }
        let mut packed = Vec::new();
        let mut info = Vec::new();
        for &(a, b) in &s2 {
            let d = &mem[a as usize..b as usize];
            let c = mode.compress(d);
            let (check, diff) = mode.decompress(&c)?;
            if check != d {
                return Err("Interner Fehler beim Packen / internal pack error".into());
            }
            info.push((a, b, packed.len() as u32, diff.max(0) as u32));
            packed.extend(c);
        }
        if packed.len() > 0xc800 {
            return Err("Das PRG wäre zu groß / the PRG would be too large".into());
        }
        let p = TOP - packed.len() as u32;
        let fits = info.iter().enumerate().all(|(i, &(a, b, off, diff))| {
            let src = p + off;
            let own = src >= a + diff || src >= b;
            let next = info.get(i + 1).map_or(true, |n| p + n.2 >= b);
            own && next
        });
        if fits {
            break (packed, info.iter().map(|x| (x.0, p + x.2)).collect::<Vec<_>>(), runs, tables, finish);
        }
        tail = if tail == 0 { 8 } else { tail * 2 };
        if tail > 128 {
            return Err("Das Programm füllt den ganzen Speicher und passt nicht in ein PRG / the program fills the whole memory and does not fit into one PRG".into());
        }
    };
    let plen = packed.len() as u32;
    let p = TOP - plen;

    let assemble = |at: u32, from: u32| -> Result<(Vec<u8>, u16), String> {
        let a = asm::assemble(&hole_source(m, at, low, entry, mode, fx, (from, p, plen), &starts, &tables, finish.map(|f| f.0), menu), &|_| None)?;
        let go = a.sym("fr_go")?;
        Ok((a.single()?.1, go))
    };
    let clen = assemble(0xc000, 0x2000)?.0.len() as u32;
    // stub: 12 bytes BASIC + copy loop
    let stub = |hole: u32| -> Result<(Vec<u8>, u16, u16), String> {
        let pages = (clen + 255) / 256;
        let mut s = String::from("* = $0801\n!byte $0b,$08,$0a,$00,$9e,$32,$30,$36,$31,$00,$00,$00\n");
        if let Some(c) = menu {
            s += &c.source();
        }
        s += "st_go\n        sei\n        ldx #0\nst_l\n";
        for k in 0..pages {
            s += &format!("        lda st_e+{},x\n        sta ${:04X},x\n", k * 256, hole + k * 256);
        }
        s += &format!("        inx\n        bne st_l\n        lda #$34\n        sta $01\n        jmp ${:04X}\nst_e\n", hole);
        let a = asm::assemble(&s, &|_| None)?;
        let (go, flags) = (a.sym("st_go")?, a.sym("st_e")? + 3);
        Ok((a.single()?.1, go, flags))
    };
    let pages = (clen + 255) / 256;
    if pages > 6 {
        return Err("Zu viele Einzeldaten / too much scattered data".into());
    }
    let slen = stub(0xc000)?.0.len() as u32;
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
    let hole = match &place {
        Some(l) => {
            let e = l.start + need;
            if need > l.code || (l.start < file_end && e > 0x0801) || e > p {
                return Err("Kein Platz / no room".into());
            }
            l.start
        }
        None => {
            let h = (0xc000..0xd000)
                .step_by(256)
                .chain((0x0800..0xa000).rev().step_by(16))
                .chain((0x0334..0x0800).step_by(4))
                .find(|a| free(*a));
            if h.is_none() {
                // without its tables the code is much smaller
                let t = tables.bytes().len() as u32;
                let code = (clen - t + 255) / 256 * 256;
                *places = find_places(m, &runs, code, t + 190, file_end - t, p);
                places.retain(|l| !low || l.start >= 0x0400);
            }
            h.ok_or("Kein freier Speicher für den Entpacker / no free memory for the unpacker")?
        }
    };
    let (code, go) = assemble(hole, from)?;
    let mut prg = vec![0x01, 0x08];
    let (stub, begin, flags) = stub(hole)?;
    prg.extend(stub);
    prg.extend(&code);
    prg.extend(&packed);

    let check_color = !color.is_empty() || !m.color_wrote;
    let end = finish.map_or(go, |f| f.1);
    verify(m, &prg, begin, end, &shown, entry, check_color, None)?;
    if let Some(c) = menu {
        verify(m, &prg, begin, end, &shown, entry, check_color, Some((c, flags)))?;
    }
    Ok(Built { prg, areas: shown, entry: if entry == Entry::Jump { Some(m.r.pc) } else { None }, packed: true, notes })
}

/// Areas that become so small that the unpacker fits in front of their own
/// packed content.
fn find_places(m: &Snapshot, runs: &Runs, need: u32, tables: u32, file_end: u32, p: u32) -> Vec<Place> {
    let mut out: Vec<Place> = Vec::new();
    for len in [0x600u32, 0x800, 0xc00, 0x1000, 0x1800, 0x2000, 0x3000, 0x4000, 0x6000] {
        if len < need + tables + 0x40 {
            continue;
        }
        for start in std::iter::once(0x0340).chain((0x0400..0xff00u32).step_by(0x100)) {
            let (code, end) = (start + need, start + len);
            // the code must not touch the file, the moved data or the I/O area;
            // the packed data can grow a little
            let bad = (start < file_end + 0x100 && code > 0x0801) || code + len / 6 + 0x80 > p || (start < 0xe000 && code > 0xd000) || end > 0x10000;
            let text = |x: u16| (0x07c0..0x07e8).contains(&x);
            if bad || runs.0.iter().any(|(x, d)| !text(*x) && (*x as u32) < end && *x as u32 + d.len() as u32 > start) {
                continue;
            }
            let d = &m.ram[start as usize..end as usize - 2];
            let c = tiny::compress(d);
            let (check, lead) = tiny::decompress(&c);
            if check == d && c.len() as u32 + tables + need <= len && lead <= (len as i64 - c.len() as i64) {
                out.push(Place { start, end, code: need, packed: c });
            }
        }
        // small areas first, inside a size the best packed one
        if out.len() >= 6 {
            break;
        }
    }
    out.sort_by_key(|l| (l.end - l.start, l.packed.len()));
    out.truncate(8);
    out
}

/// Position and code of the last routine (only with a borrowed area), and all
/// low memory values. Returns address and the label where the program starts.
fn finish_at(m: &Snapshot, entry: Entry, low: bool, place: Option<&Place>, segs: &[(u32, u32)], runs: &mut Runs) -> Result<Option<(u32, u16)>, String> {
    let Some(l) = place else {
        low_memory(m, entry, low, (0, 0), runs);
        return Ok(None);
    };
    let wait = l.end - l.packed.len() as u32;
    let len = asm::assemble(&finish_source(m, entry, 0x0334, wait, l, None), &|_| None)?.single()?.1.len() as u32;
    let mut probe = Runs(Vec::new());
    low_memory(m, entry, low, (0, 0), &mut probe);
    let used = |a: u32| {
        probe.0.iter().chain(&runs.0).any(|(x, d)| (*x as u32) < a + len && *x as u32 + d.len() as u32 > a) || segs.iter().any(|s| s.0 < a + len && a < s.1) || (l.start < a + len && a < l.end)
    };
    // directly below the stack, or in page 2/3
    let sp = if entry == Entry::Basic { 0xf6 } else { m.r.sp as u32 };
    let stack = (0x100 + sp).saturating_sub(6 + len);
    let mut pad = None;
    let at = if stack >= 0x100 && !used(stack) {
        stack
    } else if let Some(a) = (0x0334..0x0400u32).chain(0x0200..0x0300).find(|&a| (a & 0xff) + len <= 0x100 && !used(a) && !(a <= PAL as u32 && a + len > PAL as u32)) {
        a
    } else if let Some((a, k)) = (0x0200..0x0300u32 - len).filter(|a| !used(*a)).find_map(|a| {
        // the flag stays free in the middle of the routine
        (0..=8).flat_map(|k| (0..5).map(move |n| (k, n))).find(|&k| {
            let x = asm::assemble(&finish_source(m, entry, a, wait, l, Some(k)), &|_| None);
            x.map_or(false, |x| x.sym("ptf").map_or(false, |f| f as usize == PAL) && x.single().map_or(false, |c| a + c.1.len() as u32 <= 0x0300))
        }).map(|k| (a, k))
    }) {
        pad = Some(k);
        a
    } else if stack >= 0x100 {
        // marks below the stack pointer are given up
        stack
    } else {
        return Err("Kein Platz für die letzte Routine / no room for the last routine".into());
    };
    low_memory(m, entry, low, (at as usize, (at + len + pad.map_or(0, |p| p.1 as u32 + 4)) as usize), runs);
    let a = asm::assemble(&finish_source(m, entry, at, wait, l, pad), &|_| None)?;
    let go = a.sym("fr_go")?;
    runs.0.push(a.single()?);
    Ok(Some((at, go)))
}

/// Start the new PRG in the emulator and compare memory and registers.
/// `cheats`: all cheats of the menu switched on (address of the answers).
#[allow(clippy::too_many_arguments)]
fn verify(m: &Snapshot, prg: &[u8], begin: u16, go: u16, segs: &[(u32, u32)], entry: Entry, color: bool, cheats: Option<(&Menu, u16)>) -> Result<(), String> {
    let tap = Tap { version: 1, pulses: vec![1000], time: vec![0, 1000], truncated: false, sides: vec![] };
    let mut t = Machine::new(&tap, &[], 0);
    t.ram[0x0801..0x0801 + prg.len() - 2].copy_from_slice(&prg[2..]);
    t.r.pc = begin;
    let mut want = std::borrow::Cow::Borrowed(&m.ram);
    if let Some((c, flags)) = cheats {
        for (i, (_, p)) in c.items.iter().enumerate() {
            t.ram[flags as usize + i] = 1;
            for (a, v) in p {
                want.to_mut()[*a as usize] = *v;
            }
        }
    }
    while t.r.pc != go && t.halt.is_none() && t.cyc < 200_000_000 {
        t.step();
    }
    let same = |a: u32, b: u32| t.ram[a as usize..b as usize] == want[a as usize..b as usize];
    let regs = entry == Entry::Basic || (t.r.a, t.r.x, t.r.y, t.r.sp, t.r.p & I) == (m.r.a, m.r.x, m.r.y, m.r.sp, m.r.p & I);
    let colors = !color || t.color[..1000] == m.color[..1000];
    // effects must not leave traces
    let vic = (0x20..0x25).all(|r| (t.vic[r] ^ m.vic[r]) & 15 == 0);
    if t.r.pc != go || !regs || !vic || !colors || !segs.iter().all(|s| same(s.0, s.1)) {
        return Err("Prüfung des fertigen PRG fehlgeschlagen / verification of the finished PRG failed".into());
    }
    Ok(())
}
