//! 6510 CPU. Every bus access costs one cycle, so I/O is read and written
//! at the right moment. All opcodes including the illegal ones.

use crate::machine::Machine;

pub const C: u8 = 0x01;
pub const Z: u8 = 0x02;
pub const I: u8 = 0x04;
pub const D: u8 = 0x08;
pub const B: u8 = 0x10;
pub const U: u8 = 0x20;
pub const V: u8 = 0x40;
pub const N: u8 = 0x80;

#[derive(Clone, Copy, Default, Debug)]
pub struct Regs {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub p: u8,
    pub pc: u16,
}

impl Machine<'_> {
    #[inline]
    fn fetch(&mut self) -> u8 {
        let v = self.read(self.r.pc);
        self.r.pc = self.r.pc.wrapping_add(1);
        v
    }
    #[inline]
    pub fn push(&mut self, v: u8) {
        let a = 0x100 | self.r.sp as usize;
        self.tick();
        self.ram[a] = v;
        self.wrote[a] |= crate::machine::W_PUSH;
        self.r.sp = self.r.sp.wrapping_sub(1);
    }
    #[inline]
    pub fn pull(&mut self) -> u8 {
        self.r.sp = self.r.sp.wrapping_add(1);
        self.read(0x100 | self.r.sp as u16)
    }
    #[inline]
    fn flag(&mut self, f: u8, on: bool) {
        if on {
            self.r.p |= f
        } else {
            self.r.p &= !f
        }
    }
    #[inline]
    fn nz(&mut self, v: u8) {
        self.r.p = (self.r.p & !(N | Z)) | (v & N) | if v == 0 { Z } else { 0 };
    }

    /// Hardware interrupt entry (7 cycles).
    pub fn interrupt(&mut self, vector: u16) {
        self.tick();
        self.tick();
        let pc = self.r.pc;
        self.push((pc >> 8) as u8);
        self.push(pc as u8);
        self.push((self.r.p | U) & !B);
        self.r.p |= I;
        let lo = self.read(vector) as u16;
        let hi = self.read(vector + 1) as u16;
        self.r.pc = lo | hi << 8;
        self.jumped = true;
    }

    pub fn rts(&mut self) {
        let lo = self.pull() as u16;
        let hi = self.pull() as u16;
        self.r.pc = (lo | hi << 8).wrapping_add(1);
        self.jumped = true;
    }
    pub fn rti(&mut self) {
        self.r.p = (self.pull() | U) & !B;
        let lo = self.pull() as u16;
        let hi = self.pull() as u16;
        self.r.pc = lo | hi << 8;
        self.jumped = true;
    }

    fn adc(&mut self, v: u8) {
        let a = self.r.a;
        let c = (self.r.p & C) as u16;
        if self.r.p & D != 0 {
            let mut lo = (a & 0x0f) as u16 + (v & 0x0f) as u16 + c;
            let mut hi = (a >> 4) as u16 + (v >> 4) as u16;
            let bin = a.wrapping_add(v).wrapping_add(c as u8);
            if lo > 9 {
                lo += 6;
                hi += 1;
            }
            self.flag(Z, bin == 0);
            self.flag(N, hi & 8 != 0);
            self.flag(V, (!(a ^ v) & (a ^ ((hi << 4) as u8)) & 0x80) != 0);
            if hi > 9 {
                hi += 6;
            }
            self.flag(C, hi > 15);
            self.r.a = ((hi << 4) as u8) | (lo as u8 & 0x0f);
            return;
        }
        let s = a as u16 + v as u16 + c;
        let r = s as u8;
        self.flag(V, (!(a ^ v) & (a ^ r) & 0x80) != 0);
        self.flag(C, s > 0xff);
        self.r.a = r;
        self.nz(r);
    }
    fn sbc(&mut self, v: u8) {
        if self.r.p & D != 0 {
            let a = self.r.a;
            let b = 1 - (self.r.p & C) as i16;
            let mut lo = (a & 0x0f) as i16 - (v & 0x0f) as i16 - b;
            let mut hi = (a >> 4) as i16 - (v >> 4) as i16;
            if lo < 0 {
                lo -= 6;
                hi -= 1;
            }
            if hi < 0 {
                hi -= 6;
            }
            let full = a as i16 - v as i16 - b;
            let r = full as u8;
            self.flag(V, ((a ^ v) & (a ^ r) & 0x80) != 0);
            self.flag(C, full >= 0);
            self.nz(r);
            self.r.a = ((hi << 4) as u8) | (lo as u8 & 0x0f);
            return;
        }
        self.adc(!v);
    }
    #[inline]
    fn cmp(&mut self, r: u8, v: u8) {
        self.flag(C, r >= v);
        self.nz(r.wrapping_sub(v));
    }

    // ---- addressing (returns the effective address)
    #[inline]
    fn zp(&mut self) -> u16 {
        self.fetch() as u16
    }
    #[inline]
    fn zpi(&mut self, i: u8) -> u16 {
        let b = self.fetch();
        self.tick();
        b.wrapping_add(i) as u16
    }
    #[inline]
    fn abs(&mut self) -> u16 {
        let lo = self.fetch() as u16;
        lo | (self.fetch() as u16) << 8
    }
    #[inline]
    fn absi(&mut self, i: u8, always: bool) -> u16 {
        let b = self.abs();
        let e = b.wrapping_add(i as u16);
        if always || (b ^ e) & 0xff00 != 0 {
            self.tick();
        }
        e
    }
    fn izx(&mut self) -> u16 {
        let b = self.fetch();
        self.tick();
        let z = b.wrapping_add(self.r.x);
        let lo = self.read(z as u16) as u16;
        lo | (self.read(z.wrapping_add(1) as u16) as u16) << 8
    }
    fn izy(&mut self, always: bool) -> u16 {
        let z = self.fetch();
        let lo = self.read(z as u16) as u16;
        let b = lo | (self.read(z.wrapping_add(1) as u16) as u16) << 8;
        let e = b.wrapping_add(self.r.y as u16);
        if always || (b ^ e) & 0xff00 != 0 {
            self.tick();
        }
        e
    }
    /// Address for the regular "cc=01/11" columns.
    fn ea(&mut self, op: u8, store: bool, y_index: bool) -> u16 {
        match (op >> 2) & 7 {
            0 => self.izx(),
            1 => self.zp(),
            2 => {
                let a = self.r.pc;
                self.r.pc = a.wrapping_add(1);
                a
            }
            3 => self.abs(),
            4 => self.izy(store),
            5 => {
                let i = if y_index { self.r.y } else { self.r.x };
                self.zpi(i)
            }
            6 => {
                let y = self.r.y;
                self.absi(y, store)
            }
            _ => {
                let i = if y_index { self.r.y } else { self.r.x };
                self.absi(i, store)
            }
        }
    }

    fn alu(&mut self, k: u8, v: u8) {
        match k {
            0 => {
                self.r.a |= v;
                self.nz(self.r.a)
            }
            1 => {
                self.r.a &= v;
                self.nz(self.r.a)
            }
            2 => {
                self.r.a ^= v;
                self.nz(self.r.a)
            }
            3 => self.adc(v),
            6 => self.cmp(self.r.a, v),
            7 => self.sbc(v),
            _ => {}
        }
    }
    fn shift(&mut self, k: u8, v: u8) -> u8 {
        let c = self.r.p & C;
        let r = match k {
            0 => {
                self.flag(C, v & 0x80 != 0);
                v << 1
            }
            1 => {
                self.flag(C, v & 0x80 != 0);
                v << 1 | c
            }
            2 => {
                self.flag(C, v & 1 != 0);
                v >> 1
            }
            3 => {
                self.flag(C, v & 1 != 0);
                v >> 1 | c << 7
            }
            6 => v.wrapping_sub(1),
            _ => v.wrapping_add(1),
        };
        self.nz(r);
        r
    }
    fn branch(&mut self, on: bool) {
        let o = self.fetch() as i8;
        if on {
            self.tick();
            let t = self.r.pc.wrapping_add(o as u16);
            if (t ^ self.r.pc) & 0xff00 != 0 {
                self.tick();
            }
            self.r.pc = t;
        }
    }

    /// Execute one instruction. false = CPU jammed.
    pub fn exec(&mut self) -> bool {
        self.jumped = false;
        let op = self.fetch();
        match op {
            0x00 => {
                self.fetch();
                let pc = self.r.pc;
                self.push((pc >> 8) as u8);
                self.push(pc as u8);
                self.push(self.r.p | B | U);
                self.r.p |= I;
                let lo = self.read(0xfffe) as u16;
                self.r.pc = lo | (self.read(0xffff) as u16) << 8;
                self.jumped = true;
            }
            0x20 => {
                let lo = self.fetch() as u16;
                self.tick();
                let pc = self.r.pc;
                self.push((pc >> 8) as u8);
                self.push(pc as u8);
                self.r.pc = lo | (self.read(pc) as u16) << 8;
                self.jumped = true;
            }
            0x40 => {
                self.tick();
                self.tick();
                self.rti();
            }
            0x60 => {
                self.tick();
                self.tick();
                self.rts();
                self.tick();
            }
            0x4c => {
                self.r.pc = self.abs();
                self.jumped = true;
            }
            0x6c => {
                let a = self.abs();
                let lo = self.read(a) as u16;
                self.r.pc = lo | (self.read((a & 0xff00) | (a.wrapping_add(1) & 0xff)) as u16) << 8;
                self.jumped = true;
            }
            0x08 => {
                self.tick();
                self.push(self.r.p | B | U)
            }
            0x48 => {
                self.tick();
                self.push(self.r.a)
            }
            0x28 => {
                self.tick();
                self.tick();
                self.r.p = (self.pull() | U) & !B
            }
            0x68 => {
                self.tick();
                self.tick();
                self.r.a = self.pull();
                self.nz(self.r.a)
            }
            // branches
            _ if op & 0x1f == 0x10 => {
                let f = [N, V, C, Z][(op >> 6) as usize];
                let want = op & 0x20 != 0;
                self.branch((self.r.p & f != 0) == want)
            }
            // implied
            0x18 | 0x38 | 0x58 | 0x78 | 0xb8 | 0xd8 | 0xf8 | 0x88 | 0xa8 | 0xc8 | 0xe8 | 0x8a | 0x98 | 0x9a | 0xaa | 0xba | 0xca | 0xea
            | 0x1a | 0x3a | 0x5a | 0x7a | 0xda | 0xfa => {
                self.tick();
                match op {
                    0x18 => self.flag(C, false),
                    0x38 => self.flag(C, true),
                    0x58 => self.flag(I, false),
                    0x78 => self.flag(I, true),
                    0xb8 => self.flag(V, false),
                    0xd8 => self.flag(D, false),
                    0xf8 => self.flag(D, true),
                    0x88 => {
                        self.r.y = self.r.y.wrapping_sub(1);
                        self.nz(self.r.y)
                    }
                    0xa8 => {
                        self.r.y = self.r.a;
                        self.nz(self.r.y)
                    }
                    0xc8 => {
                        self.r.y = self.r.y.wrapping_add(1);
                        self.nz(self.r.y)
                    }
                    0xe8 => {
                        self.r.x = self.r.x.wrapping_add(1);
                        self.nz(self.r.x)
                    }
                    0x8a => {
                        self.r.a = self.r.x;
                        self.nz(self.r.a)
                    }
                    0x98 => {
                        self.r.a = self.r.y;
                        self.nz(self.r.a)
                    }
                    0x9a => self.r.sp = self.r.x,
                    0xaa => {
                        self.r.x = self.r.a;
                        self.nz(self.r.x)
                    }
                    0xba => {
                        self.r.x = self.r.sp;
                        self.nz(self.r.x)
                    }
                    0xca => {
                        self.r.x = self.r.x.wrapping_sub(1);
                        self.nz(self.r.x)
                    }
                    _ => {}
                }
            }
            // JAM
            0x02 | 0x12 | 0x22 | 0x32 | 0x42 | 0x52 | 0x62 | 0x72 | 0x92 | 0xb2 | 0xd2 | 0xf2 => return false,
            // LDY/LDX/CPY/CPX immediate, BIT, STY...
            0xa0 => {
                self.r.y = self.fetch();
                self.nz(self.r.y)
            }
            0xa2 => {
                self.r.x = self.fetch();
                self.nz(self.r.x)
            }
            0xc0 => {
                let v = self.fetch();
                self.cmp(self.r.y, v)
            }
            0xe0 => {
                let v = self.fetch();
                self.cmp(self.r.x, v)
            }
            0x24 | 0x2c => {
                let e = if op == 0x24 { self.zp() } else { self.abs() };
                let v = self.read(e);
                self.flag(Z, self.r.a & v == 0);
                self.r.p = (self.r.p & !(N | V)) | (v & (N | V));
            }
            0x84 | 0x8c | 0x94 => {
                let e = self.ea(op, true, false);
                self.write(e, self.r.y)
            }
            0x86 | 0x8e | 0x96 => {
                let e = self.ea(op, true, true);
                self.write(e, self.r.x)
            }
            0xa4 | 0xac | 0xb4 | 0xbc => {
                let e = self.ea(op, false, false);
                self.r.y = self.read(e);
                self.nz(self.r.y)
            }
            0xa6 | 0xae | 0xb6 | 0xbe => {
                let e = self.ea(op, false, true);
                self.r.x = self.read(e);
                self.nz(self.r.x)
            }
            0xc4 | 0xcc => {
                let e = self.ea(op, false, false);
                let v = self.read(e);
                self.cmp(self.r.y, v)
            }
            0xe4 | 0xec => {
                let e = self.ea(op, false, false);
                let v = self.read(e);
                self.cmp(self.r.x, v)
            }
            // SHY / SHX / TAS / AHX: value & (high byte + 1)
            0x9c => {
                let b = self.abs();
                let e = b.wrapping_add(self.r.x as u16);
                self.tick();
                let v = self.r.y & ((b >> 8) as u8).wrapping_add(1);
                self.write(e, v)
            }
            0x9e | 0x9b | 0x9f => {
                let b = self.abs();
                let e = b.wrapping_add(self.r.y as u16);
                self.tick();
                let h = ((b >> 8) as u8).wrapping_add(1);
                let v = match op {
                    0x9e => self.r.x & h,
                    0x9b => {
                        self.r.sp = self.r.a & self.r.x;
                        self.r.sp & h
                    }
                    _ => self.r.a & self.r.x & h,
                };
                self.write(e, v)
            }
            0x93 => {
                let e = self.izy(true);
                let h = ((e.wrapping_sub(self.r.y as u16) >> 8) as u8).wrapping_add(1);
                self.write(e, self.r.a & self.r.x & h)
            }
            0xbb => {
                let e = self.ea(op, false, true);
                let v = self.read(e) & self.r.sp;
                self.r.sp = v;
                self.r.a = v;
                self.r.x = v;
                self.nz(v)
            }
            // NOPs with operands
            0x80 | 0x82 | 0x89 | 0xc2 | 0xe2 => {
                self.fetch();
            }
            0x04 | 0x44 | 0x64 | 0x0c | 0x14 | 0x34 | 0x54 | 0x74 | 0xd4 | 0xf4 | 0x1c | 0x3c | 0x5c | 0x7c | 0xdc | 0xfc => {
                let e = self.ea(op, false, false);
                self.read(e);
            }
            // accumulator shifts
            0x0a | 0x2a | 0x4a | 0x6a => {
                self.tick();
                self.r.a = self.shift(op >> 5, self.r.a)
            }
            // illegal immediates
            0x0b | 0x2b => {
                let v = self.fetch();
                self.r.a &= v;
                self.nz(self.r.a);
                self.flag(C, self.r.a & 0x80 != 0)
            }
            0x4b => {
                let v = self.fetch();
                self.r.a = self.shift(2, self.r.a & v)
            }
            0x6b => {
                let v = self.fetch() & self.r.a;
                let r = v >> 1 | (self.r.p & C) << 7;
                self.r.a = r;
                self.nz(r);
                self.flag(C, r & 0x40 != 0);
                self.flag(V, (r >> 6 ^ r >> 5) & 1 != 0)
            }
            0x8b => {
                let v = self.fetch();
                self.r.a = (self.r.a | 0xee) & self.r.x & v;
                self.nz(self.r.a)
            }
            0xab => {
                let v = self.fetch();
                self.r.a = (self.r.a | 0xee) & v;
                self.r.x = self.r.a;
                self.nz(self.r.a)
            }
            0xcb => {
                let v = self.fetch();
                let t = self.r.a & self.r.x;
                self.flag(C, t >= v);
                self.r.x = t.wrapping_sub(v);
                self.nz(self.r.x)
            }
            0xeb => {
                let v = self.fetch();
                self.sbc(v)
            }
            _ => {
                let k = op >> 5;
                match op & 3 {
                    1 => match k {
                        4 => {
                            let e = self.ea(op, true, false);
                            self.write(e, self.r.a)
                        }
                        5 => {
                            let e = self.ea(op, false, false);
                            self.r.a = self.read(e);
                            self.nz(self.r.a)
                        }
                        _ => {
                            let e = self.ea(op, false, false);
                            let v = self.read(e);
                            self.alu(k, v)
                        }
                    },
                    2 => {
                        let e = self.ea(op, true, false);
                        let v = self.read(e);
                        self.write(e, v);
                        let r = self.shift(k, v);
                        self.write(e, r)
                    }
                    _ => match k {
                        4 => {
                            let e = self.ea(op, true, true);
                            self.write(e, self.r.a & self.r.x)
                        }
                        5 => {
                            let e = self.ea(op, false, true);
                            self.r.a = self.read(e);
                            self.r.x = self.r.a;
                            self.nz(self.r.a)
                        }
                        _ => {
                            let e = self.ea(op, true, false);
                            let v = self.read(e);
                            self.write(e, v);
                            let r = self.shift(k, v);
                            self.write(e, r);
                            self.alu(k, r)
                        }
                    },
                }
            }
        }
        true
    }
}

/// Length of an instruction in bytes.
pub fn length(op: u8) -> usize {
    match op {
        0x20 => 3,
        0x00 | 0x40 | 0x60 => 1,
        _ => match op & 15 {
            0x8 | 0xa => 1,
            0x9 | 0xb => 2 + (op >> 4 & 1) as usize,
            0xc..=0xf => 3,
            0x2 if op & 0x1f != 2 || op < 0x80 => 1,
            _ => 2,
        },
    }
}
