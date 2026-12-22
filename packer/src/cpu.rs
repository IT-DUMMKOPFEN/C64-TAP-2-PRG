//! Small 6502 emulator (official opcodes, flat 64 KB RAM). Used to run the
//! real decruncher on the packed data and compare the result.

pub struct Cpu {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub p: u8,
    pub pc: u16,
    pub mem: Vec<u8>,
    pub cycles: u64,
}

const C: u8 = 0x01;
const Z: u8 = 0x02;
const I: u8 = 0x04;
const D: u8 = 0x08;
const V: u8 = 0x40;
const N: u8 = 0x80;

#[derive(Clone, Copy, PartialEq)]
enum Am {
    Imp,
    Acc,
    Imm,
    Zp,
    Zpx,
    Zpy,
    Abs,
    Abx,
    Aby,
    Ind,
    Izx,
    Izy,
    Rel,
}

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}

impl Cpu {
    pub fn new() -> Self {
        Cpu { a: 0, x: 0, y: 0, sp: 0xfd, p: 0x24, pc: 0, mem: vec![0; 65536], cycles: 0 }
    }

    #[inline]
    fn rd(&self, a: u16) -> u8 {
        self.mem[a as usize]
    }
    #[inline]
    fn wr(&mut self, a: u16, v: u8) {
        self.mem[a as usize] = v;
    }
    fn rd16zp(&self, a: u8) -> u16 {
        self.rd(a as u16) as u16 | (self.rd(a.wrapping_add(1) as u16) as u16) << 8
    }
    fn rd16(&self, a: u16) -> u16 {
        self.rd(a) as u16 | (self.rd(a.wrapping_add(1)) as u16) << 8
    }
    fn push(&mut self, v: u8) {
        self.wr(0x100 | self.sp as u16, v);
        self.sp = self.sp.wrapping_sub(1);
    }
    fn pull(&mut self) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        self.rd(0x100 | self.sp as u16)
    }
    fn nz(&mut self, v: u8) {
        self.p = (self.p & !(N | Z)) | (v & N) | if v == 0 { Z } else { 0 };
    }
    fn flag(&mut self, f: u8, on: bool) {
        if on {
            self.p |= f
        } else {
            self.p &= !f
        }
    }

    fn addr(&mut self, am: Am) -> u16 {
        let pc = self.pc;
        match am {
            Am::Imm => {
                self.pc = pc.wrapping_add(1);
                pc
            }
            Am::Zp => {
                self.pc = pc.wrapping_add(1);
                self.rd(pc) as u16
            }
            Am::Zpx => {
                self.pc = pc.wrapping_add(1);
                self.rd(pc).wrapping_add(self.x) as u16
            }
            Am::Zpy => {
                self.pc = pc.wrapping_add(1);
                self.rd(pc).wrapping_add(self.y) as u16
            }
            Am::Abs => {
                self.pc = pc.wrapping_add(2);
                self.rd16(pc)
            }
            Am::Abx => {
                self.pc = pc.wrapping_add(2);
                self.rd16(pc).wrapping_add(self.x as u16)
            }
            Am::Aby => {
                self.pc = pc.wrapping_add(2);
                self.rd16(pc).wrapping_add(self.y as u16)
            }
            Am::Ind => {
                self.pc = pc.wrapping_add(2);
                let a = self.rd16(pc);
                // 6502 page wrap bug
                let hi = (a & 0xff00) | ((a + 1) & 0x00ff);
                self.rd(a) as u16 | (self.rd(hi) as u16) << 8
            }
            Am::Izx => {
                self.pc = pc.wrapping_add(1);
                self.rd16zp(self.rd(pc).wrapping_add(self.x))
            }
            Am::Izy => {
                self.pc = pc.wrapping_add(1);
                self.rd16zp(self.rd(pc)).wrapping_add(self.y as u16)
            }
            Am::Rel => {
                self.pc = pc.wrapping_add(1);
                let o = self.rd(pc) as i8;
                self.pc.wrapping_add(o as i16 as u16)
            }
            Am::Imp | Am::Acc => 0,
        }
    }

    fn adc(&mut self, v: u8) {
        if self.p & D != 0 {
            // decimal mode (rarely used, simple implementation)
            let c = (self.p & C) as u16;
            let mut lo = (self.a & 0x0f) as u16 + (v & 0x0f) as u16 + c;
            let mut hi = (self.a >> 4) as u16 + (v >> 4) as u16;
            if lo > 9 {
                lo += 6;
                hi += 1;
            }
            if hi > 9 {
                hi += 6;
            }
            let r = ((hi << 4) | (lo & 0x0f)) as u8;
            self.flag(C, hi > 15);
            self.nz(r);
            self.a = r;
            return;
        }
        let s = self.a as u16 + v as u16 + (self.p & C) as u16;
        let r = s as u8;
        self.flag(V, (!(self.a ^ v) & (self.a ^ r) & 0x80) != 0);
        self.flag(C, s > 0xff);
        self.a = r;
        self.nz(r);
    }
    fn sbc(&mut self, v: u8) {
        if self.p & D != 0 {
            let b = 1 - (self.p & C) as i16;
            let mut lo = (self.a & 0x0f) as i16 - (v & 0x0f) as i16 - b;
            let mut hi = (self.a >> 4) as i16 - (v >> 4) as i16;
            if lo < 0 {
                lo -= 6;
                hi -= 1;
            }
            if hi < 0 {
                hi -= 6;
            }
            let full = self.a as i16 - v as i16 - b;
            self.flag(C, full >= 0);
            let r = (((hi << 4) | (lo & 0x0f)) & 0xff) as u8;
            self.nz(r);
            self.a = r;
            return;
        }
        self.adc(!v);
    }
    fn cmp(&mut self, r: u8, v: u8) {
        let d = r.wrapping_sub(v);
        self.flag(C, r >= v);
        self.nz(d);
    }

    /// Execute one instruction. Returns Err on an unknown opcode.
    pub fn step(&mut self) -> Result<(), String> {
        let op = self.rd(self.pc);
        let opc = self.pc;
        self.pc = self.pc.wrapping_add(1);
        let (name, am, cyc) = decode(op).ok_or_else(|| format!("Unbekannter Opcode ${:02X} bei ${:04X}", op, opc))?;
        self.cycles += cyc as u64;
        let ea = self.addr(am);
        macro_rules! val {
            () => {
                if am == Am::Imm {
                    self.rd(ea)
                } else {
                    self.rd(ea)
                }
            };
        }
        macro_rules! rmw {
            ($f:expr) => {{
                let v = if am == Am::Acc { self.a } else { self.rd(ea) };
                let r: u8 = $f(self, v);
                if am == Am::Acc {
                    self.a = r
                } else {
                    self.wr(ea, r)
                }
                self.nz(r);
            }};
        }
        match name {
            "LDA" => {
                self.a = val!();
                self.nz(self.a)
            }
            "LDX" => {
                self.x = val!();
                self.nz(self.x)
            }
            "LDY" => {
                self.y = val!();
                self.nz(self.y)
            }
            "STA" => self.wr(ea, self.a),
            "STX" => self.wr(ea, self.x),
            "STY" => self.wr(ea, self.y),
            "ADC" => {
                let v = val!();
                self.adc(v)
            }
            "SBC" => {
                let v = val!();
                self.sbc(v)
            }
            "AND" => {
                self.a &= val!();
                self.nz(self.a)
            }
            "ORA" => {
                self.a |= val!();
                self.nz(self.a)
            }
            "EOR" => {
                self.a ^= val!();
                self.nz(self.a)
            }
            "CMP" => {
                let v = val!();
                self.cmp(self.a, v)
            }
            "CPX" => {
                let v = val!();
                self.cmp(self.x, v)
            }
            "CPY" => {
                let v = val!();
                self.cmp(self.y, v)
            }
            "BIT" => {
                let v = val!();
                self.flag(Z, self.a & v == 0);
                self.p = (self.p & !(N | V)) | (v & (N | V));
            }
            "ASL" => rmw!(|s: &mut Cpu, v: u8| {
                s.flag(C, v & 0x80 != 0);
                v << 1
            }),
            "LSR" => rmw!(|s: &mut Cpu, v: u8| {
                s.flag(C, v & 1 != 0);
                v >> 1
            }),
            "ROL" => rmw!(|s: &mut Cpu, v: u8| {
                let c = s.p & C;
                s.flag(C, v & 0x80 != 0);
                (v << 1) | c
            }),
            "ROR" => rmw!(|s: &mut Cpu, v: u8| {
                let c = s.p & C;
                s.flag(C, v & 1 != 0);
                (v >> 1) | (c << 7)
            }),
            "INC" => rmw!(|_s: &mut Cpu, v: u8| v.wrapping_add(1)),
            "DEC" => rmw!(|_s: &mut Cpu, v: u8| v.wrapping_sub(1)),
            "INX" => {
                self.x = self.x.wrapping_add(1);
                self.nz(self.x)
            }
            "INY" => {
                self.y = self.y.wrapping_add(1);
                self.nz(self.y)
            }
            "DEX" => {
                self.x = self.x.wrapping_sub(1);
                self.nz(self.x)
            }
            "DEY" => {
                self.y = self.y.wrapping_sub(1);
                self.nz(self.y)
            }
            "TAX" => {
                self.x = self.a;
                self.nz(self.x)
            }
            "TAY" => {
                self.y = self.a;
                self.nz(self.y)
            }
            "TXA" => {
                self.a = self.x;
                self.nz(self.a)
            }
            "TYA" => {
                self.a = self.y;
                self.nz(self.a)
            }
            "TSX" => {
                self.x = self.sp;
                self.nz(self.x)
            }
            "TXS" => self.sp = self.x,
            "PHA" => self.push(self.a),
            "PHP" => self.push(self.p | 0x30),
            "PLA" => {
                self.a = self.pull();
                self.nz(self.a)
            }
            "PLP" => self.p = (self.pull() & !0x10) | 0x20,
            "JMP" => self.pc = ea,
            "JSR" => {
                let ret = self.pc.wrapping_sub(1);
                self.push((ret >> 8) as u8);
                self.push(ret as u8);
                self.pc = ea;
            }
            "RTS" => {
                let lo = self.pull() as u16;
                let hi = self.pull() as u16;
                self.pc = (lo | hi << 8).wrapping_add(1);
            }
            "RTI" => {
                self.p = (self.pull() & !0x10) | 0x20;
                let lo = self.pull() as u16;
                let hi = self.pull() as u16;
                self.pc = lo | hi << 8;
            }
            "BRK" => return Err(format!("BRK bei ${:04X}", opc)),
            "BCC" | "BCS" | "BEQ" | "BNE" | "BMI" | "BPL" | "BVC" | "BVS" => {
                let take = match name {
                    "BCC" => self.p & C == 0,
                    "BCS" => self.p & C != 0,
                    "BEQ" => self.p & Z != 0,
                    "BNE" => self.p & Z == 0,
                    "BMI" => self.p & N != 0,
                    "BPL" => self.p & N == 0,
                    "BVC" => self.p & V == 0,
                    _ => self.p & V != 0,
                };
                if take {
                    self.cycles += 1;
                    self.pc = ea;
                }
            }
            "CLC" => self.flag(C, false),
            "SEC" => self.flag(C, true),
            "CLI" => self.flag(I, false),
            "SEI" => self.flag(I, true),
            "CLD" => self.flag(D, false),
            "SED" => self.flag(D, true),
            "CLV" => self.flag(V, false),
            "NOP" => {}
            _ => return Err(format!("Opcode {} nicht implementiert", name)),
        }
        Ok(())
    }

    /// Run until PC == stop, or the cycle limit is reached.
    pub fn run_until(&mut self, stop: u16, max_cycles: u64) -> Result<(), String> {
        while self.pc != stop {
            if self.cycles > max_cycles {
                return Err(format!("Zeitlimit überschritten (PC=${:04X})", self.pc));
            }
            self.step()?;
        }
        Ok(())
    }
}

/// Opcode table: (mnemonic, addressing mode, base cycles)
fn decode(op: u8) -> Option<(&'static str, Am, u8)> {
    static TABLE: std::sync::OnceLock<Vec<Option<(&'static str, Am, u8)>>> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = vec![None; 256];
        for o in OPCODES {
            t[o.0 as usize] = Some((o.1, o.2, o.3));
        }
        t
    });
    t[op as usize]
}

/// Encoding lookup for the assembler: (mnemonic, mode) -> opcode
pub(crate) fn encode(name: &str, am: AmPub) -> Option<u8> {
    let am = match am {
        AmPub::Imp => Am::Imp,
        AmPub::Acc => Am::Acc,
        AmPub::Imm => Am::Imm,
        AmPub::Zp => Am::Zp,
        AmPub::Zpx => Am::Zpx,
        AmPub::Zpy => Am::Zpy,
        AmPub::Abs => Am::Abs,
        AmPub::Abx => Am::Abx,
        AmPub::Aby => Am::Aby,
        AmPub::Ind => Am::Ind,
        AmPub::Izx => Am::Izx,
        AmPub::Izy => Am::Izy,
        AmPub::Rel => Am::Rel,
    };
    OPCODES.iter().find(|o| o.1 == name && o.2 == am).map(|o| o.0)
}

/// Public copy of the addressing modes for the assembler.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum AmPub {
    Imp,
    Acc,
    Imm,
    Zp,
    Zpx,
    Zpy,
    Abs,
    Abx,
    Aby,
    Ind,
    Izx,
    Izy,
    Rel,
}

use Am::*;
static OPCODES: &[(u8, &str, Am, u8)] = &[
    (0x69, "ADC", Imm, 2), (0x65, "ADC", Zp, 3), (0x75, "ADC", Zpx, 4), (0x6D, "ADC", Abs, 4), (0x7D, "ADC", Abx, 4), (0x79, "ADC", Aby, 4), (0x61, "ADC", Izx, 6), (0x71, "ADC", Izy, 5),
    (0x29, "AND", Imm, 2), (0x25, "AND", Zp, 3), (0x35, "AND", Zpx, 4), (0x2D, "AND", Abs, 4), (0x3D, "AND", Abx, 4), (0x39, "AND", Aby, 4), (0x21, "AND", Izx, 6), (0x31, "AND", Izy, 5),
    (0x0A, "ASL", Acc, 2), (0x06, "ASL", Zp, 5), (0x16, "ASL", Zpx, 6), (0x0E, "ASL", Abs, 6), (0x1E, "ASL", Abx, 7),
    (0x90, "BCC", Rel, 2), (0xB0, "BCS", Rel, 2), (0xF0, "BEQ", Rel, 2), (0x30, "BMI", Rel, 2), (0xD0, "BNE", Rel, 2), (0x10, "BPL", Rel, 2), (0x50, "BVC", Rel, 2), (0x70, "BVS", Rel, 2),
    (0x24, "BIT", Zp, 3), (0x2C, "BIT", Abs, 4), (0x00, "BRK", Imp, 7),
    (0x18, "CLC", Imp, 2), (0xD8, "CLD", Imp, 2), (0x58, "CLI", Imp, 2), (0xB8, "CLV", Imp, 2),
    (0xC9, "CMP", Imm, 2), (0xC5, "CMP", Zp, 3), (0xD5, "CMP", Zpx, 4), (0xCD, "CMP", Abs, 4), (0xDD, "CMP", Abx, 4), (0xD9, "CMP", Aby, 4), (0xC1, "CMP", Izx, 6), (0xD1, "CMP", Izy, 5),
    (0xE0, "CPX", Imm, 2), (0xE4, "CPX", Zp, 3), (0xEC, "CPX", Abs, 4),
    (0xC0, "CPY", Imm, 2), (0xC4, "CPY", Zp, 3), (0xCC, "CPY", Abs, 4),
    (0xC6, "DEC", Zp, 5), (0xD6, "DEC", Zpx, 6), (0xCE, "DEC", Abs, 6), (0xDE, "DEC", Abx, 7),
    (0xCA, "DEX", Imp, 2), (0x88, "DEY", Imp, 2),
    (0x49, "EOR", Imm, 2), (0x45, "EOR", Zp, 3), (0x55, "EOR", Zpx, 4), (0x4D, "EOR", Abs, 4), (0x5D, "EOR", Abx, 4), (0x59, "EOR", Aby, 4), (0x41, "EOR", Izx, 6), (0x51, "EOR", Izy, 5),
    (0xE6, "INC", Zp, 5), (0xF6, "INC", Zpx, 6), (0xEE, "INC", Abs, 6), (0xFE, "INC", Abx, 7),
    (0xE8, "INX", Imp, 2), (0xC8, "INY", Imp, 2),
    (0x4C, "JMP", Abs, 3), (0x6C, "JMP", Ind, 5), (0x20, "JSR", Abs, 6),
    (0xA9, "LDA", Imm, 2), (0xA5, "LDA", Zp, 3), (0xB5, "LDA", Zpx, 4), (0xAD, "LDA", Abs, 4), (0xBD, "LDA", Abx, 4), (0xB9, "LDA", Aby, 4), (0xA1, "LDA", Izx, 6), (0xB1, "LDA", Izy, 5),
    (0xA2, "LDX", Imm, 2), (0xA6, "LDX", Zp, 3), (0xB6, "LDX", Zpy, 4), (0xAE, "LDX", Abs, 4), (0xBE, "LDX", Aby, 4),
    (0xA0, "LDY", Imm, 2), (0xA4, "LDY", Zp, 3), (0xB4, "LDY", Zpx, 4), (0xAC, "LDY", Abs, 4), (0xBC, "LDY", Abx, 4),
    (0x4A, "LSR", Acc, 2), (0x46, "LSR", Zp, 5), (0x56, "LSR", Zpx, 6), (0x4E, "LSR", Abs, 6), (0x5E, "LSR", Abx, 7),
    (0xEA, "NOP", Imp, 2),
    (0x09, "ORA", Imm, 2), (0x05, "ORA", Zp, 3), (0x15, "ORA", Zpx, 4), (0x0D, "ORA", Abs, 4), (0x1D, "ORA", Abx, 4), (0x19, "ORA", Aby, 4), (0x01, "ORA", Izx, 6), (0x11, "ORA", Izy, 5),
    (0x48, "PHA", Imp, 3), (0x08, "PHP", Imp, 3), (0x68, "PLA", Imp, 4), (0x28, "PLP", Imp, 4),
    (0x2A, "ROL", Acc, 2), (0x26, "ROL", Zp, 5), (0x36, "ROL", Zpx, 6), (0x2E, "ROL", Abs, 6), (0x3E, "ROL", Abx, 7),
    (0x6A, "ROR", Acc, 2), (0x66, "ROR", Zp, 5), (0x76, "ROR", Zpx, 6), (0x6E, "ROR", Abs, 6), (0x7E, "ROR", Abx, 7),
    (0x40, "RTI", Imp, 6), (0x60, "RTS", Imp, 6),
    (0xE9, "SBC", Imm, 2), (0xE5, "SBC", Zp, 3), (0xF5, "SBC", Zpx, 4), (0xED, "SBC", Abs, 4), (0xFD, "SBC", Abx, 4), (0xF9, "SBC", Aby, 4), (0xE1, "SBC", Izx, 6), (0xF1, "SBC", Izy, 5),
    (0x38, "SEC", Imp, 2), (0xF8, "SED", Imp, 2), (0x78, "SEI", Imp, 2),
    (0x85, "STA", Zp, 3), (0x95, "STA", Zpx, 4), (0x8D, "STA", Abs, 4), (0x9D, "STA", Abx, 5), (0x99, "STA", Aby, 5), (0x81, "STA", Izx, 6), (0x91, "STA", Izy, 6),
    (0x86, "STX", Zp, 3), (0x96, "STX", Zpy, 4), (0x8E, "STX", Abs, 4),
    (0x84, "STY", Zp, 3), (0x94, "STY", Zpx, 4), (0x8C, "STY", Abs, 4),
    (0xAA, "TAX", Imp, 2), (0xA8, "TAY", Imp, 2), (0xBA, "TSX", Imp, 2), (0x8A, "TXA", Imp, 2), (0x9A, "TXS", Imp, 2), (0x98, "TYA", Imp, 2),
];
