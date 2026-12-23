//! Small BASIC interpreter for programs that load further parts: follows
//! variables, loops, DATA, PEEK/POKE, SYS, LOAD and the "RETURN over printed
//! lines" trick. No ROM code; one statement per call.

use crate::machine::{Halt, Machine};
use crate::rom;
use std::collections::HashMap;

#[rustfmt::skip]
const WORDS: [&str; 76] = [
    "END", "FOR", "NEXT", "DATA", "INPUT#", "INPUT", "DIM", "READ", "LET", "GOTO", "RUN", "IF", "RESTORE", "GOSUB",
    "RETURN", "REM", "STOP", "ON", "WAIT", "LOAD", "SAVE", "VERIFY", "DEF", "POKE", "PRINT#", "PRINT", "CONT", "LIST",
    "CLR", "CMD", "SYS", "OPEN", "CLOSE", "GET", "NEW", "TAB(", "TO", "FN", "SPC(", "THEN", "NOT", "STEP", "+", "-",
    "*", "/", "^", "AND", "OR", ">", "=", "<", "SGN", "INT", "ABS", "USR", "FRE", "POS", "SQR", "RND", "LOG", "EXP",
    "COS", "SIN", "TAN", "ATN", "PEEK", "LEN", "STR$", "VAL", "ASC", "CHR$", "LEFT$", "RIGHT$", "MID$", "GO",
];

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    N(f64),
    S(Vec<u8>),
}
use Val::{N, S};

#[derive(Clone, Default)]
pub struct Basic {
    vars: HashMap<Vec<u8>, Val>,
    loops: Vec<(Vec<u8>, f64, f64, u16)>,
    subs: Vec<u16>,
    data: Option<u16>,
    /// statements since the last SYS, LOAD or start
    pub count: u32,
    pub total: u32,
    gets: u32,
}

/// Statements without SYS or LOAD after which this is "just a BASIC program".
const LIMIT: u32 = 300_000;

struct Fail;
type R<T> = Result<T, Fail>;

struct P<'a, 'b> {
    m: &'a mut Machine<'b>,
    p: u16,
}

impl P<'_, '_> {
    fn raw(&self) -> u8 {
        self.m.ram[self.p as usize]
    }
    fn c(&mut self) -> u8 {
        while self.raw() == b' ' {
            self.p = self.p.wrapping_add(1);
        }
        self.raw()
    }
    fn next(&mut self) {
        self.p = self.p.wrapping_add(1);
    }
    fn eat(&mut self, c: u8) -> bool {
        let y = self.c() == c;
        if y {
            self.next()
        }
        y
    }
    fn need(&mut self, c: u8) -> R<()> {
        if self.eat(c) { Ok(()) } else { Err(Fail) }
    }
    fn end(&mut self) -> bool {
        matches!(self.c(), 0 | b':')
    }

    // ---- expressions
    fn name(&mut self) -> R<Vec<u8>> {
        let c = self.c();
        if !c.is_ascii_uppercase() {
            return Err(Fail);
        }
        let mut n = vec![c];
        self.next();
        while self.c().is_ascii_alphanumeric() {
            if n.len() < 2 {
                n.push(self.raw());
            }
            self.next();
        }
        if matches!(self.c(), b'$' | b'%') {
            n.push(self.raw());
            self.next();
        }
        if self.c() == b'(' {
            self.next();
            n.push(b'(');
            loop {
                let i = self.num()? as i64;
                n.extend(format!("{},", i).bytes());
                if !self.eat(b',') {
                    break;
                }
            }
            self.need(b')')?;
        }
        Ok(n)
    }
    fn is_str(n: &[u8]) -> bool {
        n.contains(&b'$')
    }
    fn get(&mut self, n: &[u8]) -> Val {
        match n {
            b"ST" => return N(self.m.ram[0x90] as i8 as f64),
            b"TI" => return N((self.m.cyc / 16421) as f64),
            _ => {}
        }
        self.m.basic.vars.get(n).cloned().unwrap_or(if Self::is_str(n) { S(vec![]) } else { N(0.0) })
    }
    fn set(&mut self, n: Vec<u8>, v: Val) -> R<()> {
        let v = match v {
            S(_) if Self::is_str(&n) => v,
            N(x) if !Self::is_str(&n) => N(if n.contains(&b'%') { x.floor() } else { x }),
            _ => return Err(Fail),
        };
        self.m.basic.vars.insert(n, v);
        Ok(())
    }
    fn num(&mut self) -> R<f64> {
        match self.expr()? {
            N(x) => Ok(x),
            _ => Err(Fail),
        }
    }
    fn word(&mut self) -> R<u16> {
        let x = self.num()?;
        if (0.0..65536.0).contains(&x) { Ok(x as u16) } else { Err(Fail) }
    }
    fn byte(&mut self) -> R<u8> {
        let x = self.num()?;
        if (0.0..256.0).contains(&x) { Ok(x as u8) } else { Err(Fail) }
    }
    fn string(&mut self) -> R<Vec<u8>> {
        match self.expr()? {
            S(x) => Ok(x),
            _ => Err(Fail),
        }
    }
    fn expr(&mut self) -> R<Val> {
        let mut a = self.and()?;
        while self.eat(0xb0) {
            let b = self.and()?;
            a = Self::bits(a, b, |x, y| x | y)?;
        }
        Ok(a)
    }
    fn bits(a: Val, b: Val, f: fn(i32, i32) -> i32) -> R<Val> {
        match (a, b) {
            (N(a), N(b)) => Ok(N(f(a.floor() as i32, b.floor() as i32) as f64)),
            _ => Err(Fail),
        }
    }
    fn and(&mut self) -> R<Val> {
        let mut a = self.not()?;
        while self.eat(0xaf) {
            let b = self.not()?;
            a = Self::bits(a, b, |x, y| x & y)?;
        }
        Ok(a)
    }
    fn not(&mut self) -> R<Val> {
        if self.eat(0xa8) {
            return match self.not()? {
                N(x) => Ok(N(-x.floor() - 1.0)),
                _ => Err(Fail),
            };
        }
        self.compare()
    }
    fn compare(&mut self) -> R<Val> {
        let mut a = self.sum()?;
        loop {
            let mut want = 0;
            while matches!(self.c(), 0xb1..=0xb3) {
                want |= 1 << (self.raw() - 0xb1); // 1 >, 2 =, 4 <
                self.next();
            }
            if want == 0 {
                return Ok(a);
            }
            let b = self.sum()?;
            let o = match (&a, &b) {
                (N(x), N(y)) => x.partial_cmp(y),
                (S(x), S(y)) => Some(x.cmp(y)),
                _ => return Err(Fail),
            };
            let is = match o {
                Some(std::cmp::Ordering::Greater) => 1,
                Some(std::cmp::Ordering::Equal) => 2,
                _ => 4,
            };
            a = N(if want & is != 0 { -1.0 } else { 0.0 });
        }
    }
    fn sum(&mut self) -> R<Val> {
        let mut a = self.product()?;
        loop {
            if self.eat(0xaa) {
                a = match (a, self.product()?) {
                    (N(x), N(y)) => N(x + y),
                    (S(mut x), S(y)) => {
                        x.extend(y);
                        S(x)
                    }
                    _ => return Err(Fail),
                };
            } else if self.eat(0xab) {
                a = match (a, self.product()?) {
                    (N(x), N(y)) => N(x - y),
                    _ => return Err(Fail),
                };
            } else {
                return Ok(a);
            }
        }
    }
    fn product(&mut self) -> R<Val> {
        let mut a = self.power()?;
        loop {
            let c = self.c();
            if c != 0xac && c != 0xad {
                return Ok(a);
            }
            self.next();
            a = match (a, self.power()?) {
                (N(x), N(y)) if c == 0xac => N(x * y),
                (N(x), N(y)) if y != 0.0 => N(x / y),
                _ => return Err(Fail),
            };
        }
    }
    fn power(&mut self) -> R<Val> {
        if self.eat(0xab) {
            return match self.power()? {
                N(x) => Ok(N(-x)),
                _ => Err(Fail),
            };
        }
        if self.eat(0xaa) {
            return self.power();
        }
        let mut a = self.atom()?;
        while self.eat(0xae) {
            a = match (a, self.power()?) {
                (N(x), N(y)) => N(x.powf(y)),
                _ => return Err(Fail),
            };
        }
        Ok(a)
    }
    fn digits(&mut self) -> R<f64> {
        let mut s = String::new();
        loop {
            let c = self.c();
            match c {
                b'0'..=b'9' | b'.' => s.push(c as char),
                b'E' if !s.is_empty() => {
                    s.push('E');
                    self.next();
                    match self.c() {
                        0xab | b'-' => s.push('-'),
                        0xaa | b'+' => {}
                        _ => continue,
                    }
                }
                _ => break,
            }
            self.next();
        }
        if s == "." { Ok(0.0) } else { s.parse().map_err(|_| Fail) }
    }
    fn atom(&mut self) -> R<Val> {
        let c = self.c();
        match c {
            b'"' => {
                self.next();
                let mut s = vec![];
                while !matches!(self.raw(), 0 | b'"') {
                    s.push(self.raw());
                    self.next();
                }
                if self.raw() == b'"' {
                    self.next();
                }
                Ok(S(s))
            }
            b'0'..=b'9' | b'.' => Ok(N(self.digits()?)),
            b'(' => {
                self.next();
                let v = self.expr()?;
                self.need(b')')?;
                Ok(v)
            }
            0xff => {
                self.next();
                Ok(N(std::f64::consts::PI))
            }
            0xb4..=0xc7 => {
                self.next();
                self.need(b'(')?;
                let v = self.expr()?;
                self.need(b')')?;
                match (c, v) {
                    (0xb4, N(x)) => Ok(N(if x == 0.0 { 0.0 } else { x.signum() })),
                    (0xb5, N(x)) => Ok(N(x.floor())),
                    (0xb6, N(x)) => Ok(N(x.abs())),
                    (0xb7, _) | (0xb9, _) => Ok(N(0.0)),
                    (0xb8, _) => Ok(N(30000.0)),
                    (0xba, N(x)) if x >= 0.0 => Ok(N(x.sqrt())),
                    (0xbb, _) => Ok(N((self.m.cyc.wrapping_mul(2654435761) >> 8 & 0xffff) as f64 / 65536.0)),
                    (0xbc, N(x)) if x > 0.0 => Ok(N(x.ln())),
                    (0xbd, N(x)) => Ok(N(x.exp())),
                    (0xbe, N(x)) => Ok(N(x.cos())),
                    (0xbf, N(x)) => Ok(N(x.sin())),
                    (0xc0, N(x)) => Ok(N(x.tan())),
                    (0xc1, N(x)) => Ok(N(x.atan())),
                    (0xc2, N(x)) if (0.0..65536.0).contains(&x) => {
                        let a = x as u16;
                        Ok(N(if a == 1 { self.m.ram[1] } else { self.m.read(a) } as f64))
                    }
                    (0xc3, S(s)) => Ok(N(s.len() as f64)),
                    (0xc4, N(x)) => Ok(S(text(x))),
                    (0xc5, S(s)) => {
                        let t: String = s.iter().filter(|c| **c != b' ').map(|c| *c as char).collect();
                        let n = t.char_indices().find(|(i, c)| !(c.is_ascii_digit() || *c == '.' || (*i == 0 && (*c == '-' || *c == '+')))).map_or(t.len(), |x| x.0);
                        Ok(N(t[..n].parse().unwrap_or(0.0)))
                    }
                    (0xc6, S(s)) => s.first().map(|c| N(*c as f64)).ok_or(Fail),
                    (0xc7, N(x)) => Ok(S(vec![x as u8])),
                    _ => Err(Fail),
                }
            }
            0xc8..=0xca => {
                self.next();
                self.need(b'(')?;
                let s = self.string()?;
                self.need(b',')?;
                let n = self.byte()? as usize;
                let mut l = 255;
                if self.eat(b',') {
                    l = self.byte()? as usize;
                }
                self.need(b')')?;
                let k = s.len();
                Ok(S(match c {
                    0xc8 => s[..n.min(k)].to_vec(),
                    0xc9 => s[k - n.min(k)..].to_vec(),
                    _ if n == 0 => return Err(Fail),
                    _ => s[(n - 1).min(k)..(n - 1 + l).min(k)].to_vec(),
                }))
            }
            _ => {
                let n = self.name()?;
                Ok(self.get(&n))
            }
        }
    }

    /// create an array like BASIC does, behind the variables
    fn array(&mut self, n: &[u8], dims: &[u16]) -> R<()> {
        let (int, text) = (n.contains(&b'%') as u8, n.contains(&b'$') as u8);
        let two = n.get(1).copied().filter(|c| c.is_ascii_alphanumeric()).unwrap_or(0);
        let size = if int == 1 { 2 } else if text == 1 { 3 } else { 5 };
        let len = dims.iter().fold(size as u32, |a, d| a.saturating_mul(*d as u32)) + 5 + 2 * dims.len() as u32;
        let at = self.m.peek16(0x31).max(self.m.peek16(0x2d));
        if at as u32 + len > self.m.peek16(0x37) as u32 || at < 0x0800 {
            return Err(Fail);
        }
        let mut b = vec![n[0] | int << 7, two | (int | text) << 7, len as u8, (len >> 8) as u8, dims.len() as u8];
        for d in dims.iter().rev() {
            b.extend(d.to_be_bytes());
        }
        b.resize(len as usize, 0);
        for (i, v) in b.iter().enumerate() {
            self.m.ram[at as usize + i] = *v;
            self.m.wrote[at as usize + i] |= 1;
        }
        self.m.poke16(0x31, at + len as u16);
        Ok(())
    }

    // ---- helpers for statements
    fn skip(&mut self, line: bool) {
        let mut q = false;
        while self.raw() != 0 && (line || q || self.raw() != b':') {
            q ^= self.raw() == b'"';
            self.next();
        }
    }
    fn line_number(&mut self) -> R<u16> {
        let mut n = 0u32;
        while self.c().is_ascii_digit() {
            n = n * 10 + (self.raw() - b'0') as u32;
            self.next();
        }
        u16::try_from(n).map_err(|_| Fail)
    }
    /// jump to a line: position in front of its first statement
    fn goto(&mut self, n: u16) -> R<()> {
        let mut a = self.m.peek16(0x2b);
        for _ in 0..20_000 {
            let next = self.m.peek16(a);
            if next >> 8 == 0 {
                break;
            }
            if self.m.peek16(a.wrapping_add(2)) == n {
                self.p = a.wrapping_sub(1);
                return Ok(());
            }
            a = next;
        }
        Err(Fail)
    }
    fn read_data(&mut self) -> R<Vec<u8>> {
        let start = self.m.peek16(0x2b).wrapping_sub(1);
        let mut d = P { p: self.m.basic.data.unwrap_or(start), m: self.m };
        // d.p: on ',' inside a DATA line, otherwise search the next DATA
        if d.raw() != b',' {
            let mut guard = 0;
            loop {
                guard += 1;
                if guard > 60_000 {
                    return Err(Fail);
                }
                if d.raw() == 0 {
                    if d.m.ram[d.p.wrapping_add(2) as usize] == 0 {
                        return Err(Fail);
                    }
                    d.p = d.p.wrapping_add(4);
                }
                d.next();
                if d.c() == 0x83 {
                    break;
                }
                d.skip(false);
            }
        }
        d.next();
        d.c();
        let mut v = vec![];
        if d.raw() == b'"' {
            d.next();
            while !matches!(d.raw(), 0 | b'"') {
                v.push(d.raw());
                d.next();
            }
            if d.raw() == b'"' {
                d.next();
            }
            d.c();
        } else {
            while !matches!(d.raw(), 0 | b',' | b':') {
                v.push(d.raw());
                d.next();
            }
        }
        let p = d.p;
        self.m.basic.data = Some(p);
        Ok(v)
    }
}

fn text(x: f64) -> Vec<u8> {
    format!("{}{}", if x < 0.0 { "" } else { " " }, x).into_bytes()
}

/// Character output into the screen memory (only so that PEEK and the
/// RETURN trick see it; it does not count as "written by the program").
pub fn put(m: &mut Machine, c: u8) {
    // a picture that was loaded stays as it is
    if m.wrote[0x0400..0x07e8].iter().any(|w| *w != 0) {
        return;
    }
    let (mut x, mut y) = ((m.ram[0xd3] % 40) as usize, (m.ram[0xd6] as usize).min(24));
    let base = 0x0400;
    let mut show = |m: &mut Machine, v: u8| {
        m.ram[base + y * 40 + x] = v | m.ram[0xc7].min(1) << 7;
        x += 1;
        if x == 40 {
            x = 0;
            y += 1;
        }
    };
    match c {
        0x20..=0x3f => show(m, c),
        0x40..=0x5f => show(m, c - 0x40),
        0x60..=0x7f => show(m, c - 0x20),
        0xa0..=0xbf => show(m, c - 0x40),
        0xc0..=0xfe => show(m, c - 0x80),
        0xff => show(m, 0x5e),
        0x0d | 0x8d => {
            x = 0;
            y += 1;
            m.ram[0xc7] = 0;
        }
        0x11 => y += 1,
        0x91 => y = y.saturating_sub(1),
        0x1d => {
            x += 1;
            if x == 40 {
                x = 0;
                y += 1;
            }
        }
        0x9d | 0x14 => {
            if x > 0 {
                x -= 1
            } else if y > 0 {
                x = 39;
                y -= 1;
            }
            if c == 0x14 {
                m.ram[base + y * 40 + x] = 0x20;
            }
        }
        0x13 | 0x93 => {
            (x, y) = (0, 0);
            if c == 0x93 {
                m.ram[base..base + 1000].fill(0x20);
            }
        }
        0x12 => m.ram[0xc7] = 1,
        0x92 => m.ram[0xc7] = 0,
        _ => {}
    }
    if y > 24 {
        m.ram.copy_within(base + 40..base + 1000, base);
        m.ram[base + 960..base + 1000].fill(0x20);
        y = 24;
    }
    m.ram[0xd3] = x as u8;
    m.ram[0xd6] = y as u8;
    m.poke16(0xd1, (base + y * 40) as u16);
}

pub fn say(m: &mut Machine, t: &[u8]) {
    for c in t {
        put(m, *c);
    }
}

/// Text of a typed or printed line -> tokens in the input buffer ($0200).
pub fn direct(m: &mut Machine, line: &[u8]) {
    let mut out: Vec<u8> = vec![];
    let mut i = 0;
    let mut quote = false;
    while i < line.len() && out.len() < 86 {
        let c = line[i];
        quote ^= c == b'"';
        if quote || c == b'"' || c == b' ' || c.is_ascii_digit() {
            out.push(c);
            i += 1;
            continue;
        }
        let found = WORDS.iter().enumerate().find_map(|(t, w)| {
            let w = w.as_bytes();
            let rest = &line[i..];
            if rest.starts_with(w) {
                return Some((t, w.len()));
            }
            // shortened: last letter with SHIFT
            (2..=w.len().min(rest.len())).find(|&k| rest[..k - 1] == w[..k - 1] && rest[k - 1] == w[k - 1] | 0x80).map(|k| (t, k))
        });
        match found {
            Some((t, n)) => {
                out.push(0x80 + t as u8);
                i += n;
            }
            None => {
                out.push(if c == b'?' { 0x99 } else { c });
                i += 1;
            }
        }
    }
    out.extend([0, 0, 0]);
    m.ram[0x0200..0x0200 + out.len()].copy_from_slice(&out);
    m.poke16(0x7a, 0x01ff);
    m.basic.count = 0;
}

/// Line on the screen at the cursor (or the next one with text).
pub fn screen_line(m: &mut Machine) -> Vec<u8> {
    let y = (m.ram[0xd6] as usize).min(24);
    for k in y..(y + 6).min(25) {
        let l: Vec<u8> = m.ram[0x0400 + k * 40..0x0400 + k * 40 + 80.min(1000 - k * 40)]
            .iter()
            .map(|c| match c & 0x7f {
                c @ 0..=0x1f => c + 0x40,
                c @ 0x20..=0x3f => c,
                c => c + 0x80,
            })
            .collect();
        let first = &l[..40];
        if first.iter().all(|c| *c == b' ') || first.starts_with(b"READY.") {
            continue;
        }
        let long = first[39] != b' ';
        let t = if long { &l[..] } else { first };
        m.ram[0xd6] = k as u8 + long as u8;
        m.ram[0xd3] = 0;
        put(m, 13);
        let n = t.iter().rposition(|c| *c != b' ').map_or(0, |x| x + 1);
        return t[..n].to_vec();
    }
    put(m, 13);
    vec![]
}

pub fn clear(m: &mut Machine) {
    let total = m.basic.total;
    m.basic = Basic { total, ..Default::default() };
    let (v, top) = (m.peek16(0x2d), m.peek16(0x37));
    m.poke16(0x2f, v);
    m.poke16(0x31, v);
    m.poke16(0x33, top);
    m.ram[0x16] = 0x19;
}

/// Program start after LOAD inside a program: variables stay.
pub fn restart(m: &mut Machine) {
    m.basic.loops.clear();
    m.basic.subs.clear();
    m.basic.data = None;
    m.basic.count = 0;
}

/// One statement at $7A for a machine program, then back to it ($A7ED).
pub fn single(m: &mut Machine) {
    m.cyc += 700;
    m.tick();
    let mut p = P { p: m.peek16(0x7a), m };
    match run(&mut p) {
        Ok(true) => {
            let e = p.p;
            m.poke16(0x7a, e);
            m.rts();
        }
        Ok(false) => {}
        Err(_) => rom::ready(m),
    }
}

/// Execute one statement; $7A/$7B point to the byte in front of it.
pub fn statement(m: &mut Machine) {
    m.cyc += 700;
    m.tick();
    m.basic.count += 1;
    m.basic.total += 1;
    if m.basic.count > LIMIT {
        m.halt = Some(Halt::BasicProgram);
        return;
    }
    let mut p = P { p: m.peek16(0x7a), m };
    if p.p == 0x01ff {
        p.next();
    } else if p.raw() == 0 {
        // end of a direct line or of the program
        if p.p >= 0x0200 && p.p < 0x0260 || p.m.ram[p.p.wrapping_add(2) as usize] == 0 {
            p.m.ram[0x3a] = 0xff;
            rom::ready(p.m);
            return;
        }
        let n = p.m.peek16(p.p.wrapping_add(3));
        p.m.poke16(0x39, n);
        p.p = p.p.wrapping_add(5);
    } else if p.raw() == b':' {
        p.next();
    }
    match run(&mut p) {
        Ok(true) => {
            let e = p.p;
            m.poke16(0x7a, e);
            m.r.pc = 0xa7e1;
        }
        Ok(false) => {}
        Err(_) => {
            // error message, back to the prompt
            say(m, b"\r?ERROR");
            rom::ready(m)
        }
    }
}

/// Ok(true): go on with the next statement.
fn run(p: &mut P) -> R<bool> {
    let t = p.c();
    if t == 0 || t == b':' {
        return Ok(true);
    }
    if t < 0x80 {
        let n = p.name()?;
        p.need(0xb2)?;
        let v = p.expr()?;
        p.set(n, v)?;
        return Ok(true);
    }
    p.next();
    match t {
        // END STOP
        0x80 | 0x90 => {
            rom::ready(p.m);
            return Ok(false);
        }
        // FOR
        0x81 => {
            let n = p.name()?;
            p.need(0xb2)?;
            let a = p.num()?;
            p.need(0xa4)?;
            let e = p.num()?;
            let s = if p.eat(0xa9) { p.num()? } else { 1.0 };
            p.set(n.clone(), N(a))?;
            if let Some(i) = p.m.basic.loops.iter().position(|l| l.0 == n) {
                p.m.basic.loops.truncate(i);
            }
            p.c();
            let at = p.p;
            p.m.basic.loops.push((n, e, s, at));
        }
        // NEXT
        0x82 => loop {
            let l = if p.end() {
                p.m.basic.loops.last().cloned().ok_or(Fail)?
            } else {
                let n = p.name()?;
                let i = p.m.basic.loops.iter().rposition(|l| l.0 == n).ok_or(Fail)?;
                p.m.basic.loops.truncate(i + 1);
                p.m.basic.loops[i].clone()
            };
            let N(x) = p.get(&l.0) else { return Err(Fail) };
            let x = x + l.2;
            p.set(l.0, N(x))?;
            if if l.2 >= 0.0 { x <= l.1 } else { x >= l.1 } {
                p.p = l.3;
                break;
            }
            p.m.basic.loops.pop();
            if !p.eat(b',') {
                break;
            }
        },
        // OPEN: there is no drive and no printer
        0x9f => {
            p.word()?;
            let dev = if p.eat(b',') { p.byte()? } else { 1 };
            p.skip(false);
            if dev == 1 {
                // data file on tape: this needs the real BASIC
                p.m.notes.push("datafile".into());
                p.m.halt = Some(Halt::BasicProgram);
                return Ok(false);
            }
            p.m.ram[0x90] = if dev >= 4 { 0x80 } else { 0 };
        }
        // DATA; OPEN CLOSE CMD PRINT# DEF VERIFY SAVE: nothing to do
        0x83 | 0x94 | 0x95 | 0x96 | 0x98 | 0x9d | 0xa0 | 0x9b => p.skip(false),
        0x8f => p.skip(true),
        // DIM: compiled programs look at the array in memory
        0x86 => loop {
            let mut n = vec![];
            while !matches!(p.c(), b'(' | 0 | b':' | b',') {
                n.push(p.raw());
                p.next();
            }
            if n.is_empty() {
                return Err(Fail);
            }
            if p.eat(b'(') {
                let mut dims = vec![];
                loop {
                    dims.push(p.word()?.wrapping_add(1));
                    if !p.eat(b',') {
                        break;
                    }
                }
                p.need(b')')?;
                p.array(&n, &dims)?;
            }
            if !p.eat(b',') {
                break;
            }
        },
        // INPUT, CONT
        0x84 | 0x85 | 0x9a => {
            p.m.halt = Some(Halt::BasicProgram);
            return Ok(false);
        }
        // READ
        0x87 => loop {
            let n = p.name()?;
            let d = p.read_data()?;
            let v = if P::is_str(&n) {
                S(d)
            } else {
                let s: String = d.iter().filter(|c| **c != b' ').map(|c| match *c { 0xab => '-', 0xaa => '+', c => c as char }).collect();
                N(if s.is_empty() || s == "." { 0.0 } else { s.parse().map_err(|_| Fail)? })
            };
            p.set(n, v)?;
            if !p.eat(b',') {
                break;
            }
        },
        0x88 => {
            let n = p.name()?;
            p.need(0xb2)?;
            let v = p.expr()?;
            p.set(n, v)?;
        }
        // GOTO, GO TO
        0x89 | 0xcb => {
            if t == 0xcb {
                p.need(0xa4)?;
            }
            let n = p.line_number()?;
            p.goto(n)?;
        }
        // RUN
        0x8a => {
            if p.end() {
                rom::run(p.m);
                return Ok(false);
            }
            let n = p.line_number()?;
            clear(p.m);
            p.goto(n)?;
        }
        // IF
        0x8b => {
            let v = p.expr()?;
            let yes = match v { N(x) => x != 0.0, S(s) => !s.is_empty() };
            if !yes {
                p.skip(true);
                return Ok(true);
            }
            if p.c() != 0x89 {
                p.need(0xa7)?;
            }
            if p.c().is_ascii_digit() {
                let n = p.line_number()?;
                p.goto(n)?;
            } else {
                return run(p);
            }
        }
        0x8c => p.m.basic.data = None,
        // GOSUB
        0x8d => {
            let n = p.line_number()?;
            p.skip(false);
            let back = p.p;
            p.m.basic.subs.push(back);
            if p.m.basic.subs.len() > 60 {
                return Err(Fail);
            }
            p.goto(n)?;
        }
        0x8e => p.p = p.m.basic.subs.pop().ok_or(Fail)?,
        // ON x GOTO/GOSUB
        0x91 => {
            let n = p.byte()?;
            let sub = p.c() == 0x8d;
            p.next();
            let mut target = None;
            for i in 1.. {
                let l = p.line_number()?;
                if i == n as u32 {
                    target = Some(l);
                }
                if !p.eat(b',') {
                    break;
                }
            }
            if let Some(l) = target {
                if sub {
                    let back = p.p;
                    p.m.basic.subs.push(back);
                }
                p.goto(l)?;
            }
        }
        // WAIT: fulfilled after a while
        0x92 => {
            p.skip(false);
            p.m.cyc += 300_000;
            p.m.tick();
        }
        // LOAD
        0x93 => {
            let name = if p.end() { vec![] } else { p.string()? };
            let mut abs = 0;
            if p.eat(b',') {
                p.byte()?;
                if p.eat(b',') {
                    abs = p.byte()?;
                }
            }
            // the name has to be somewhere in memory
            let n = name.len().min(16);
            for (i, c) in name[..n].iter().enumerate() {
                p.m.ram[0x0110 + i] = *c;
            }
            p.m.ram[0xb7] = n as u8;
            p.m.poke16(0xbb, 0x0110);
            p.m.ram[0xba] = 1;
            p.m.ram[0xb9] = abs;
            let e = p.p;
            p.m.poke16(0x7a, e);
            p.m.basic.count = 0;
            rom::basic_load(p.m, e >= 0x0200 && e < 0x0260);
            return Ok(false);
        }
        // POKE
        0x97 => {
            let a = p.word()?;
            p.need(b',')?;
            let v = p.byte()?;
            p.m.write(a, v);
        }
        // PRINT
        0x99 => {
            let mut nl = true;
            while !p.end() {
                nl = true;
                match p.c() {
                    b';' => {
                        p.next();
                        nl = false;
                    }
                    b',' => {
                        p.next();
                        put(p.m, 0x1d);
                        while p.m.ram[0xd3] % 10 != 0 {
                            put(p.m, 0x1d);
                        }
                        nl = false;
                    }
                    c @ (0xa3 | 0xa6) => {
                        p.next();
                        let n = p.byte()?;
                        p.need(b')')?;
                        let k = if c == 0xa6 { n } else { n.saturating_sub(p.m.ram[0xd3]) };
                        for _ in 0..k {
                            put(p.m, 0x1d);
                        }
                        nl = false;
                    }
                    _ => {
                        let s = match p.expr()? {
                            S(s) => s,
                            N(x) => {
                                let mut s = text(x);
                                s.push(0x1d);
                                s
                            }
                        };
                        say(p.m, &s);
                    }
                }
            }
            if nl {
                put(p.m, 13);
            }
        }
        0x9c => {
            let c = p.m.basic.count;
            clear(p.m);
            p.m.basic.count = c;
        }
        // SYS
        0x9e => {
            let a = p.word()?;
            p.skip(false);
            let e = p.p;
            p.m.poke16(0x7a, e);
            p.m.basic.count = 0;
            rom::sys(p.m, a);
            return Ok(false);
        }
        // GET
        0xa1 => {
            p.m.basic.gets += 1;
            // a key after some tries
            let k = if p.m.basic.gets % 40 == 0 { vec![b' '] } else { vec![] };
            p.m.cyc += 20_000;
            loop {
                let n = p.name()?;
                let v = if P::is_str(&n) { S(k.clone()) } else { N(0.0) };
                p.set(n, v)?;
                if !p.eat(b',') {
                    break;
                }
            }
        }
        0xa2 => {
            p.m.halt = Some(Halt::Ready);
            return Ok(false);
        }
        _ => return Err(Fail),
    }
    Ok(true)
}
