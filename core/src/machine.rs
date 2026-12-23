//! A small C64: RAM, banking, both CIAs, VIC raster, datasette.
//! No Commodore ROM is included. Whenever the program jumps into ROM,
//! `rom.rs` does what the loader expects from that routine.

use crate::cpu::{Regs, I};
use crate::tap::{Block, Tap};

pub const CYCLES_PER_LINE: u64 = 63;
pub const LINES: u64 = 312;
pub const PAL_HZ: u64 = 985_248;

/// `wrote` flags
pub const W_CPU: u8 = 1;
pub const W_LOAD: u8 = 2;
pub const W_PUSH: u8 = 4;

#[derive(Clone)]
pub struct Cia {
    pub latch: [u16; 2],
    pub val: [u16; 2],
    pub run: [bool; 2],
    pub under: [u64; 2],
    pub cr: [u8; 2],
    pub icr: u8,
    /// the interrupt line stays active until $DxxD is read, even when the
    /// mask is cleared in between
    held: bool,
    pub mask: u8,
    pub port: [u8; 2],
    pub ddr: [u8; 2],
    pub tod: [u8; 4],
    /// the clock runs after the program has set the tenths of a second
    pub tod_runs: bool,
    /// serial port: underflows of timer A until the byte is sent
    serial: u8,
    sdr: u8,
}

impl Cia {
    fn new() -> Cia {
        Cia {
            latch: [0xffff; 2],
            val: [0xffff; 2],
            run: [false; 2],
            under: [u64::MAX; 2],
            cr: [0; 2],
            icr: 0,
            held: false,
            mask: 0,
            port: [0; 2],
            ddr: [0; 2],
            tod: [0; 4],
            tod_runs: false,
            serial: 0,
            sdr: 0,
        }
    }
    pub fn irq(&self) -> bool {
        self.held || self.pending()
    }
    pub fn pending(&self) -> bool {
        self.icr & self.mask & 0x1f != 0
    }
    fn timer(&self, t: usize, now: u64) -> u16 {
        if self.run[t] && self.under[t] != u64::MAX {
            // the value 0 is never seen, the latch value appears twice
            (self.under[t].saturating_sub(now) as u32).min(self.latch[t].max(self.val[t]) as u32) as u16
        } else {
            self.val[t]
        }
    }
    fn next(&self) -> u64 {
        self.under[0].min(self.under[1])
    }
    fn counts_cycles(&self, t: usize) -> bool {
        if t == 0 {
            self.cr[0] & 0x20 == 0
        } else {
            self.cr[1] & 0x60 == 0
        }
    }
    fn underflow(&mut self, t: usize) {
        self.icr |= 1 << t;
        if t == 0 && self.serial > 0 && self.cr[0] & 0x40 != 0 {
            self.serial -= 1;
            if self.serial == 0 {
                self.icr |= 8;
            }
        }
        if self.cr[t] & 8 != 0 {
            self.run[t] = false;
            self.cr[t] &= !1;
            self.val[t] = self.latch[t];
            self.under[t] = u64::MAX;
        } else if self.counts_cycles(t) {
            self.under[t] += self.latch[t] as u64 + 1;
        } else {
            self.val[t] = self.latch[t];
        }
        // timer B counting underflows of timer A
        if t == 0 && self.run[1] && self.cr[1] & 0x40 != 0 {
            if self.val[1] == 0 {
                self.underflow(1);
            } else {
                self.val[1] -= 1;
            }
        }
    }
    fn events(&mut self, now: u64) {
        for t in 0..2 {
            while self.under[t] <= now {
                self.underflow(t);
            }
        }
    }
    fn write(&mut self, r: u16, v: u8, now: u64) {
        match r {
            0 | 1 => self.port[r as usize] = v,
            2 | 3 => self.ddr[r as usize - 2] = v,
            4 | 6 => {
                let t = (r as usize - 4) / 2;
                self.latch[t] = (self.latch[t] & 0xff00) | v as u16;
            }
            5 | 7 => {
                let t = (r as usize - 5) / 2;
                self.latch[t] = (self.latch[t] & 0xff) | (v as u16) << 8;
                if !self.run[t] {
                    self.val[t] = self.latch[t];
                }
            }
            8..=11 => {
                self.tod[r as usize - 8] = v;
                self.tod_runs |= r == 8;
            }
            12 => {
                self.sdr = v;
                if self.cr[0] & 0x40 != 0 {
                    self.serial = 16;
                }
            }
            13 => {
                self.held = self.irq();
                if v & 0x80 != 0 {
                    self.mask |= v & 0x1f
                } else {
                    self.mask &= !(v & 0x1f)
                }
            }
            14 | 15 => {
                let t = r as usize - 14;
                let cur = self.timer(t, now);
                self.val[t] = if v & 0x10 != 0 { self.latch[t] } else { cur };
                self.cr[t] = v & !0x10;
                self.run[t] = v & 1 != 0;
                self.under[t] = if self.run[t] && self.counts_cycles(t) { now + self.val[t] as u64 + 3 } else { u64::MAX };
            }
            _ => {}
        }
    }
    fn read(&mut self, r: u16, now: u64) -> u8 {
        match r {
            2 | 3 => self.ddr[r as usize - 2],
            4 => self.timer(0, now) as u8,
            5 => (self.timer(0, now) >> 8) as u8,
            6 => self.timer(1, now) as u8,
            7 => (self.timer(1, now) >> 8) as u8,
            12 => self.sdr,
            8 => ((now / (PAL_HZ / 10)) % 10) as u8,
            9 => {
                let s = (now / PAL_HZ) % 60;
                ((s / 10) << 4 | s % 10) as u8
            }
            10 => {
                let s = (now / PAL_HZ / 60) % 60;
                ((s / 10) << 4 | s % 10) as u8
            }
            11 => 1,
            13 => {
                let v = self.icr | if self.irq() { 0x80 } else { 0 };
                self.icr = 0;
                self.held = false;
                v
            }
            14 | 15 => self.cr[r as usize - 14],
            _ => 0xff,
        }
    }
}

/// The character ROM is not included: a mark instead of its content. The
/// finished PRG copies the real bytes in the C64.
pub fn char_byte(a: u16) -> u8 {
    a as u8 ^ (a >> 8) as u8
}

/// Why the machine stopped by itself.
#[derive(Clone, Debug, PartialEq)]
pub enum Halt {
    Jam(u16),
    /// Program returned to the BASIC prompt.
    Ready,
    /// Real BASIC program is running (no SYS found), nothing left to emulate.
    BasicProgram,
    /// Cold start / reset.
    Reset,
    /// LOAD found nothing more on the tape.
    TapeEnd,
}

/// One key: position in the matrix and code from GETIN.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub col: u8,
    pub row: u8,
    pub code: u8,
}

#[derive(Clone)]
pub struct Machine<'a> {
    pub r: Regs,
    pub ram: Vec<u8>,
    pub wrote: Vec<u8>,
    /// executed addresses
    pub ran: Vec<bool>,
    pub ran_epoch: bool,
    /// low memory written since the last possible program start
    pub fresh: Vec<bool>,
    pub color: Vec<u8>,
    pub color_wrote: bool,
    pub vic: [u8; 64],
    pub vic_wrote: [bool; 64],
    pub vic_irq: u8,
    vic_line_irq_at: u64,
    /// written SID registers
    pub sid: [Option<u8>; 25],
    pub cia1: Cia,
    pub cia2: Cia,
    pub cia_wrote: [bool; 2],
    nmi_line: bool,
    pub cyc: u64,
    next_event: u64,
    pub jumped: bool,
    pub halt: Option<Halt>,
    pub booted: bool,
    pub basic: crate::basic::Basic,
    /// 8 KB banks of a cartridge at $8000 and the register at $DE00
    pub cart: Option<std::sync::Arc<Vec<u8>>>,
    cart_reg: u8,
    pub watched: Vec<u8>,
    /// normal memory below this address (not the CPU port)
    fast: u16,
    /// files on a disk: name (one character) and content; drive state
    pub disk: Option<std::sync::Arc<Vec<(u8, Vec<u8>)>>>,
    pub drive: (u8, usize, usize),
    /// character ROM address that was just read, and where such bytes went
    char_read: u16,
    pub chars: std::collections::BTreeMap<u16, u16>,
    /// key/fire "pressed" at the moment
    pub press: bool,
    /// joystick lines of both ports (bit 0-4: up, down, left, right, fire)
    pub joy: u8,
    /// pressed key
    pub key: Option<Key>,
    /// GETIN returned the key already
    pub key_read: bool,
    /// sprites are only drawn (for collisions) while searching cheats
    pub sprites: bool,
    line_at: u64,
    /// $D01E, $D01F
    pub collisions: [u8; 2],
    pub watch: Option<Box<crate::cheat::Watch>>,

    // tape
    pub tap: &'a Tap,
    pub blocks: &'a [Block],
    pub pos: usize,
    motor: bool,
    port_out: u8,
    /// the motor keeps turning for a moment after it was switched off
    motor_off_at: u64,
    tape_left: u64,
    tape_at: u64,
    flag_at: u64,
    /// pulses in a row that a loader really used
    pub hits: u32,
    pub last_active: u64,
    pub last_active_pos: usize,
    pub turbo_pulses: u64,
    pub first_turbo: Option<usize>,
    /// tape position after which LOAD must not search (next program)
    pub loads: Vec<LoadInfo>,
    pub notes: Vec<String>,
    pub basic_end: u16,
    /// IF lines with LOAD that were already taken
    pub run_event: Option<(u64, u16)>,
}

#[derive(Clone, Copy, Debug)]
pub struct LoadInfo {
    pub header: usize,
    pub data: usize,
    pub start: u16,
    pub end: u16,
    pub ok: bool,
}

impl<'a> Machine<'a> {
    pub fn new(tap: &'a Tap, blocks: &'a [Block], pos: usize) -> Machine<'a> {
        let mut m = Machine {
            r: Regs { sp: 0xf6, p: 0x20, ..Default::default() },
            ram: vec![0; 65536],
            wrote: vec![0; 65536],
            ran: vec![false; 65536],
            ran_epoch: true,
            fresh: vec![false; 0x400],
            color: vec![0x0e; 1024],
            color_wrote: false,
            vic: [0; 64],
            vic_wrote: [false; 64],
            vic_irq: 0,
            vic_line_irq_at: u64::MAX,
            sid: [None; 25],
            cia1: Cia::new(),
            cia2: Cia::new(),
            cia_wrote: [false; 2],
            nmi_line: false,
            cyc: 0,
            next_event: 0,
            jumped: false,
            halt: None,
            booted: false,
            basic: Default::default(),
            cart: None,
            cart_reg: 0x80,
            watched: vec![],
            fast: 0xa000,
            disk: None,
            drive: (0, 0, 0),
            char_read: 0,
            chars: Default::default(),
            press: false,
            joy: 0,
            key: None,
            key_read: false,
            sprites: false,
            line_at: u64::MAX,
            collisions: [0; 2],
            watch: None,
            tap,
            blocks,
            pos,
            motor: false,
            port_out: 0x37,
            motor_off_at: u64::MAX,
            tape_left: tap.pulses.get(pos).copied().unwrap_or(0) as u64,
            tape_at: u64::MAX,
            flag_at: 0,
            hits: 0,
            last_active: 0,
            last_active_pos: pos,
            turbo_pulses: 0,
            first_turbo: None,
            loads: Vec::new(),
            notes: Vec::new(),
            basic_end: 0x0803,
            run_event: None,
        };
        m.boot();
        m
    }

    /// Memory and chip state of a C64 that shows READY.
    fn boot(&mut self) {
        let w = |m: &mut Self, a: u16, v: u16| {
            m.ram[a as usize] = v as u8;
            m.ram[a as usize + 1] = (v >> 8) as u8;
        };
        // RAM pattern after power-on; some loaders check for it because
        // freezer cartridges leave empty memory behind
        for a in 0x0800..0x10000 {
            self.ram[a] = if a & 0x40 != 0 { 0xff } else { 0 };
        }
        self.ram[0x0800..0x0804].fill(0);
        self.ram[0] = 0x2f;
        self.ram[1] = 0x37;
        for (a, v) in [
            (0x03, 0xb1aa),
            (0x05, 0xb391),
            (0x14, 0x0000),
            (0x2b, 0x0801),
            (0x2d, 0x0803),
            (0x2f, 0x0803),
            (0x31, 0x0803),
            (0x37, 0xa000),
            (0x7a, 0x0800),
            (0x33, 0xa000),
            (0x41, 0x0800),
            (0xb2, 0x033c),
            (0xd1, 0x0400),
            (0xf3, 0xd800),
            (0xf5, 0xeb81),
            (0x281, 0x0800),
            (0x283, 0xa000),
        ] {
            w(self, a, v);
        }
        for (a, v) in [(0x07, 0x22), (0x0b, 0x4c), (0x16, 0x19), (0x8b, 0x80), (0x8c, 0x4f), (0x8d, 0xc7), (0x8e, 0x52), (0x8f, 0x58), (0x91, 0xff), (0x53, 3), (0x54, 0x4c), (0x9a, 3), (0x9d, 0x80), (0xba, 1), (0xc5, 0x40), (0xcb, 0x40), (0xd5, 0x27), (0xcd, 0x14), (0x286, 0x0e), (0x288, 4), (0x289, 10), (0x28b, 4), (0x28c, 0x10), (0x2a6, 1)] {
            self.ram[a] = v;
        }
        for k in 0..26 {
            self.ram[0xd9 + k] = 0x84 + (k * 40 / 256) as u8;
        }
        // USR vector: JMP $B248
        self.ram[0x0310..0x0313].copy_from_slice(&[0x4c, 0x48, 0xb2]);
        // number buffer: "38911" from the start message
        self.ram[0x0100..0x010b].copy_from_slice(&[0x33, 0x38, 0x39, 0x31, 0x31, 0, 0x30, 0x30, 0x30, 0x30, 0x30]);
        self.default_vectors();
        for a in 0x0400..0x07e8 {
            self.ram[a] = 0x20;
        }
        self.vic_defaults();
        self.cia_defaults();
    }

    pub fn default_vectors(&mut self) {
        let basic: [u16; 6] = [0xe38b, 0xa483, 0xa57c, 0xa71a, 0xa7e4, 0xae86];
        for (i, v) in basic.iter().enumerate() {
            self.poke16(0x0300 + 2 * i as u16, *v);
        }
        self.kernal_vectors();
    }
    pub fn kernal_vectors(&mut self) {
        let k: [u16; 16] = [
            0xea31, 0xfe66, 0xfe47, 0xf34a, 0xf291, 0xf20e, 0xf250, 0xf333, 0xf157, 0xf1ca, 0xf6ed, 0xf13e, 0xf32f, 0xfe66, 0xf4a5, 0xf5ed,
        ];
        for (i, v) in k.iter().enumerate() {
            self.poke16(0x0314 + 2 * i as u16, *v);
        }
    }
    pub fn vic_defaults(&mut self) {
        let v: [u8; 47] = [
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x1b, 0x37, 0, 0, 0, 0x08, 0, 0x14, 0, 0, 0, 0, 0, 0, 0, 0x0e, 0x06, 1, 2, 3, 4, 0, 1, 2, 3, 4, 5, 6, 7, 0x0c,
        ];
        self.vic[..47].copy_from_slice(&v);
        self.vic_wrote = [false; 64];
        self.vic_irq = 0;
        self.schedule_raster();
    }
    pub fn cia_defaults(&mut self) {
        let now = self.cyc;
        self.cia1.mask = 1;
        self.cia1.icr = 0;
        self.cia1.ddr = [0xff, 0];
        self.cia1.port = [0x7f, 0xff];
        self.cia1.latch[0] = 0x4025;
        self.cia1.write(14, 0x11, now);
        self.cia1.write(15, 0x08, now);
        self.cia2.mask = 0;
        self.cia2.icr = 0;
        self.cia2.ddr = [0x3f, 0];
        self.cia2.port = [0x97, 0xff];
        self.cia2.write(14, 0x08, now);
        self.cia2.write(15, 0x08, now);
        self.next_event = 0;
    }

    /// Let the CIA timers of a copied machine run from now on.
    pub fn restart_timers(&mut self) {
        let now = self.cyc;
        for c in [&mut self.cia1, &mut self.cia2] {
            c.icr = 0;
            for t in 0..2 {
                let v = c.cr[t] | 0x10;
                c.write(14 + t as u16, v, now);
            }
        }
        self.schedule_raster();
    }

    pub fn poke16(&mut self, a: u16, v: u16) {
        self.ram[a as usize] = v as u8;
        self.ram[a.wrapping_add(1) as usize] = (v >> 8) as u8;
    }
    pub fn peek16(&self, a: u16) -> u16 {
        self.ram[a as usize] as u16 | (self.ram[a.wrapping_add(1) as usize] as u16) << 8
    }

    // ------------------------------------------------------------- time

    #[inline]
    pub fn tick(&mut self) {
        self.cyc += 1;
        if self.cyc >= self.next_event {
            self.events();
        }
    }

    fn events(&mut self) {
        let now = self.cyc;
        self.cia1.events(now);
        self.cia2.events(now);
        while self.tape_at <= now {
            // falling edge on the FLAG line
            if self.cia1.icr & 0x10 != 0 {
                self.hits = 0;
            }
            self.cia1.icr |= 0x10;
            self.flag_at = self.tape_at;
            self.pos += 1;
            match self.tap.pulses.get(self.pos) {
                Some(p) => {
                    // noise and pauses, no data
                    if *p > 4000 {
                        self.hits = 0;
                    }
                    self.tape_at += *p as u64
                }
                None => self.tape_at = u64::MAX,
            }
        }
        if self.motor_off_at <= now {
            self.motor_off_at = u64::MAX;
            self.motor_stop();
        }
        if self.vic_line_irq_at <= now {
            self.vic_irq |= 1;
            self.vic_line_irq_at += CYCLES_PER_LINE * LINES;
        }
        if self.line_at <= now {
            crate::vic::line(self);
            self.line_at += CYCLES_PER_LINE;
        }
        self.reschedule();
    }
    /// Switch the sprite unit on.
    pub fn sprites_on(&mut self) {
        self.sprites = true;
        self.line_at = (self.cyc / CYCLES_PER_LINE + 1) * CYCLES_PER_LINE;
        self.next_event = 0;
    }
    fn reschedule(&mut self) {
        self.next_event = self.cia1.next().min(self.cia2.next()).min(self.tape_at).min(self.motor_off_at).min(self.vic_line_irq_at).min(self.line_at);
    }
    pub fn raster(&self) -> u64 {
        (self.cyc / CYCLES_PER_LINE) % LINES
    }
    fn schedule_raster(&mut self) {
        let line = self.vic[0x12] as u64 | ((self.vic[0x11] as u64 & 0x80) << 1);
        self.vic_line_irq_at = if self.vic[0x1a] & 1 != 0 && line < LINES {
            let frame = CYCLES_PER_LINE * LINES;
            let mut t = self.cyc / frame * frame + line * CYCLES_PER_LINE;
            if t <= self.cyc {
                t += frame;
            }
            t
        } else {
            u64::MAX
        };
        self.next_event = 0;
    }

    // ------------------------------------------------------------- tape

    fn update_motor(&mut self) {
        // a line switched to input keeps its last level
        self.port_out = (self.port_out & !self.ram[0]) | (self.ram[1] & self.ram[0]);
        let on = self.port_out & 0x20 == 0;
        if on {
            self.motor_off_at = u64::MAX;
        }
        if on == self.motor {
            return;
        }
        if !on {
            if self.motor_off_at == u64::MAX {
                self.motor_off_at = self.cyc + 32_000;
                self.next_event = 0;
            }
            return;
        }
        self.motor = true;
        self.motor_changed(true)
    }
    pub fn motor_on(&self) -> bool {
        self.motor && self.motor_off_at == u64::MAX
    }
    fn motor_stop(&mut self) {
        self.motor = false;
        self.motor_changed(false)
    }
    fn motor_changed(&mut self, on: bool) {
        if on {
            self.tape_at = if self.pos < self.tap.pulses.len() { self.cyc + self.tape_left.max(1) } else { u64::MAX };
        } else {
            if self.tape_at != u64::MAX {
                self.tape_left = self.tape_at - self.cyc.min(self.tape_at);
            }
            self.tape_at = u64::MAX;
        }
        self.next_event = 0;
    }
    pub fn seek(&mut self, pos: usize) {
        self.pos = pos;
        self.tape_left = self.tap.pulses.get(pos).copied().unwrap_or(0) as u64;
        if self.motor {
            self.tape_at = if pos < self.tap.pulses.len() { self.cyc + self.tape_left.max(1) } else { u64::MAX };
        }
        self.next_event = 0;
    }
    pub fn set_port(&mut self, v: u8) {
        self.ram[1] = v;
        self.update_motor();
    }

    // ------------------------------------------------------------- bus

    #[inline]
    pub fn bank(&self) -> u8 {
        (self.ram[1] | !self.ram[0]) & 7
    }
    #[inline]
    pub fn rom_at(&self, a: u16) -> bool {
        match a >> 12 {
            0xa | 0xb => self.bank() & 3 == 3,
            0xe | 0xf => self.bank() & 2 != 0,
            _ => false,
        }
    }

    #[inline]
    pub fn read(&mut self, a: u16) -> u8 {
        self.tick();
        if a < self.fast && a > 1 {
            return self.ram[a as usize];
        }
        self.read_slow(a)
    }

    /// Remember every address that is read from now on.
    pub fn watch(&mut self) {
        self.watched = vec![0; 0x10000];
        self.fast = 0;
    }

    fn read_slow(&mut self, a: u16) -> u8 {
        if !self.watched.is_empty() && !self.rom_at(a) {
            self.watched[a as usize] = 1;
        }
        match a {
            0 => self.ram[0],
            1 => {
                let d = self.ram[0];
                (self.ram[1] & d) | (0x07 & !d)
            }
            0x8000..=0x9fff => {
                if self.bank() & 3 == 3 && self.cart_reg < 0x80 {
                    if let Some(c) = &self.cart {
                        return c.get(self.cart_reg as usize * 0x2000 + (a as usize - 0x8000)).copied().unwrap_or(0xff);
                    }
                }
                self.ram[a as usize]
            }
            0xd000..=0xdfff => {
                let b = self.bank();
                if b & 3 == 0 {
                    self.ram[a as usize]
                } else if b & 4 == 0 {
                    self.char_read = a;
                    char_byte(a)
                } else {
                    self.io_read(a)
                }
            }
            _ => {
                if self.rom_at(a) {
                    crate::rom::rom_byte(a)
                } else {
                    self.ram[a as usize]
                }
            }
        }
    }

    fn io_read(&mut self, a: u16) -> u8 {
        match a & 0x0f00 {
            0x000..=0x300 => {
                let r = (a & 0x3f) as usize;
                match r {
                    0x11 => (self.vic[r] & 0x7f) | ((self.raster() >> 1) & 0x80) as u8,
                    0x12 => self.raster() as u8,
                    0x16 => self.vic[r] | 0xc0,
                    0x18 => self.vic[r] | 1,
                    0x19 => self.vic_irq | 0x70 | if self.vic_irq & self.vic[0x1a] & 0x0f != 0 { 0x80 } else { 0 },
                    0x1a => self.vic[r] | 0xf0,
                    0x1e | 0x1f => std::mem::take(&mut self.collisions[r - 0x1e]),
                    0x20..=0x2e => self.vic[r] | 0xf0,
                    0x2f..=0x3f => 0xff,
                    _ => self.vic[r],
                }
            }
            0x400..=0x700 => match a & 0x1f {
                0x1b | 0x1c => (self.cyc.wrapping_mul(2654435761) >> 13) as u8,
                0x19 | 0x1a => 0xff,
                _ => 0,
            },
            0x800..=0xb00 => self.color[(a & 0x3ff) as usize] | 0xf0,
            0xc00 => {
                let r = a & 15;
                match r {
                    0 | 1 => {
                        let mut v = 0xff;
                        if self.press {
                            // fire on both ports + space bar
                            v &= 0xef;
                        }
                        let i = r as usize;
                        v &= !self.joy;
                        if let Some(k) = self.key {
                            // the other port selects rows/columns
                            let other = self.cia1.port[1 - i] | !self.cia1.ddr[1 - i];
                            let (mine, sel) = if i == 1 { (k.row, k.col) } else { (k.col, k.row) };
                            if other >> sel & 1 == 0 {
                                v &= !(1 << mine);
                            }
                        }
                        (self.cia1.port[i] | !self.cia1.ddr[i]) & v
                    }
                    13 => {
                        let now = self.cyc;
                        let v = self.cia1.read(13, now);
                        // a late read only clears an old edge
                        if v & 0x10 != 0 && now - self.flag_at < 2000 {
                            self.used_pulse();
                        }
                        v
                    }
                    _ => {
                        let now = self.cyc;
                        self.cia1.read(r, now)
                    }
                }
            }
            0xd00 => {
                let now = self.cyc;
                match a & 15 {
                    0 => (self.cia2.port[0] | !self.cia2.ddr[0]) | 0xc0,
                    1 => self.cia2.port[1] | !self.cia2.ddr[1],
                    r => self.cia2.read(r, now),
                }
            }
            _ => 0xff,
        }
    }

    /// The program fetched a tape pulse.
    fn used_pulse(&mut self) {
        self.hits += 1;
        if self.hits >= 64 {
            self.last_active = self.cyc;
            self.last_active_pos = self.pos;
            self.turbo_pulses += 1;
            if self.first_turbo.is_none() {
                self.first_turbo = Some(self.pos.saturating_sub(64));
            }
        }
    }

    #[inline]
    pub fn write(&mut self, a: u16, v: u8) {
        self.tick();
        if self.char_read != 0 {
            let s = std::mem::take(&mut self.char_read);
            if a >= 0x0400 && v == char_byte(s) {
                self.chars.insert(a, s);
            }
        }
        if a > 1 && a < 0xd000 {
            self.ram[a as usize] = v;
            self.wrote[a as usize] |= W_CPU;
            if a < 0x400 {
                self.fresh[a as usize] = true;
            }
            return;
        }
        match a {
            0 | 1 => {
                self.ram[a as usize] = v;
                self.wrote[a as usize] |= W_CPU;
                self.update_motor();
            }
            0xd000..=0xdfff if self.bank() & 3 != 0 && self.bank() & 4 != 0 => self.io_write(a, v),
            _ => {
                self.ram[a as usize] = v;
                self.wrote[a as usize] |= W_CPU;
            }
        }
    }

    fn io_write(&mut self, a: u16, v: u8) {
        match a & 0x0f00 {
            0x000..=0x300 => {
                let r = (a & 0x3f) as usize;
                if r == 0x19 {
                    self.vic_irq &= !v;
                    return;
                }
                self.vic[r] = v;
                self.vic_wrote[r] = true;
                if matches!(r, 0x11 | 0x12 | 0x1a) {
                    self.schedule_raster();
                }
            }
            0x400..=0x700 => {
                if let Some(r) = self.sid.get_mut((a & 0x1f) as usize) {
                    *r = Some(v)
                }
            }
            0x800..=0xb00 => {
                self.color[(a & 0x3ff) as usize] = v & 15;
                self.color_wrote = true;
            }
            0xc00 | 0xd00 => {
                let now = self.cyc;
                let c = if a & 0x0f00 == 0xc00 { 0 } else { 1 };
                self.cia_wrote[c] = true;
                let cia = if c == 0 { &mut self.cia1 } else { &mut self.cia2 };
                cia.write(a & 15, v, now);
                self.next_event = 0;
            }
            0xe00 if self.cart.is_some() => {
                self.cart_reg = v;
                self.fast = if v < 0x80 { 0x8000 } else { 0xa000 };
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------- run

    /// One instruction (or interrupt, or ROM routine).
    pub fn step(&mut self) {
        let nmi = self.cia2.irq();
        if nmi && !self.nmi_line {
            self.nmi_line = true;
            self.interrupt(0xfffa);
        } else {
            self.nmi_line = nmi;
            if self.r.p & I == 0 && (self.cia1.irq() || self.vic_irq & self.vic[0x1a] & 0x0f != 0) {
                self.interrupt(0xfffe);
            }
        }
        let pc = self.r.pc;
        if pc >= 0xa000 && self.rom_at(pc) {
            crate::rom::call(self, pc);
            return;
        }
        if self.ran_epoch {
            self.ran[pc as usize] = true;
        }
        if self.watch.is_some() {
            crate::cheat::before(self);
            if !self.exec() {
                self.halt = Some(Halt::Jam(pc));
            }
            crate::cheat::after(self);
            return;
        }
        if !self.exec() {
            self.halt = Some(Halt::Jam(pc));
        }
    }
}
