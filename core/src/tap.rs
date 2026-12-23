//! TAP file parser and decoder for the standard C64 KERNAL tape format.

/// Pulses longer than this are pauses.
pub const PAUSE: u32 = 5000;

pub struct Tap {
    pub version: u8,
    /// Pulse lengths in C64 clock cycles.
    pub pulses: Vec<u32>,
    /// Start time of every pulse in cycles (one entry more than pulses).
    pub time: Vec<u64>,
    /// Length in the header differs from the real file size.
    pub truncated: bool,
    /// first pulse of every tape side after the first
    pub sides: Vec<usize>,
}

fn times(pulses: &[u32]) -> Vec<u64> {
    let mut time = Vec::with_capacity(pulses.len() + 1);
    let mut t = 0u64;
    for p in pulses {
        time.push(t);
        t += *p as u64;
    }
    time.push(t);
    time
}

impl Tap {
    pub fn parse(d: &[u8]) -> Result<Tap, String> {
        if d.len() < 21 || (&d[0..12] != b"C64-TAPE-RAW" && &d[0..12] != b"C16-TAPE-RAW") {
            return Err("Das ist keine TAP-Datei / this is not a TAP file".into());
        }
        if &d[0..3] == b"C16" {
            return Err("Das ist ein Tape für C16/Plus4, nicht für den C64 / this is a C16/Plus4 tape, not a C64 tape".into());
        }
        let version = d[12];
        let len = u32::from_le_bytes([d[16], d[17], d[18], d[19]]) as usize;
        let body = &d[20..];
        let body = if len > 0 && len < body.len() { &body[..len] } else { body };
        let mut raw = Vec::with_capacity(body.len());
        let mut i = 0;
        while i < body.len() {
            let b = body[i];
            if b != 0 {
                raw.push(b as u32 * 8);
                i += 1;
            } else if version == 0 {
                raw.push(20_000);
                i += 1;
            } else {
                if i + 3 >= body.len() {
                    break;
                }
                raw.push((u32::from_le_bytes([body[i + 1], body[i + 2], body[i + 3], 0])).max(8));
                i += 4;
            }
        }
        // version 2 stores half waves
        let pulses: Vec<u32> = if version == 2 { raw.chunks(2).map(|c| c.iter().sum()).collect() } else { raw };
        if pulses.is_empty() {
            return Err("Die TAP-Datei ist leer / the TAP file is empty".into());
        }
        Ok(Tap { version, time: times(&pulses), pulses, truncated: len != d.len() - 20, sides: vec![] })
    }

    /// Several sides or tapes of one game, one after the other.
    pub fn join(taps: Vec<Tap>) -> Tap {
        let mut it = taps.into_iter();
        let mut t = it.next().unwrap();
        for x in it {
            t.pulses.push(3_000_000);
            t.sides.push(t.pulses.len());
            t.pulses.extend(x.pulses);
            t.truncated |= x.truncated;
        }
        t.time = times(&t.pulses);
        t
    }
}

/// One block in KERNAL format (first copy and repeat already merged).
#[derive(Clone, Debug)]
pub struct Block {
    /// first pulse / pulse after the last one (including the repeat)
    pub start: usize,
    pub end: usize,
    /// payload without countdown and checksum
    pub data: Vec<u8>,
    pub ok: bool,
    /// bytes that had to be taken from the repeat
    pub repaired: usize,
}

#[derive(Clone, Debug)]
pub struct Header {
    /// 1 = BASIC (relocatable), 3 = absolute, 4 = SEQ, 5 = end of tape
    pub kind: u8,
    pub start: u16,
    pub end: u16,
    pub name: Vec<u8>,
}

impl Block {
    pub fn header(&self) -> Option<Header> {
        let d = &self.data;
        if d.len() != 192 || !(1..=5).contains(&d[0]) || d[0] == 2 {
            return None;
        }
        Some(Header {
            kind: d[0],
            start: u16::from_le_bytes([d[1], d[2]]),
            end: u16::from_le_bytes([d[3], d[4]]),
            name: d[5..21].to_vec(),
        })
    }
}

struct RawBlock {
    start: usize,
    end: usize,
    first: bool,
    /// value, parity ok
    bytes: Vec<(u8, bool)>,
}

/// Find all KERNAL blocks on the tape.
pub fn kernal_blocks(p: &[u32]) -> Vec<Block> {
    let mut v = find_blocks(p);
    // Headers can be a little shorter than 192 bytes. They only count when
    // the next block has exactly the announced length.
    for i in 0..v.len().saturating_sub(1) {
        let d = &v[i].data;
        if v[i].ok && (21..192).contains(&d.len()) && matches!(d[0], 1 | 3) {
            let len = u16::from_le_bytes([d[3], d[4]]).wrapping_sub(u16::from_le_bytes([d[1], d[2]]));
            if len > 0 && v[i + 1].data.len() == len as usize {
                v[i].data.resize(192, 0x20);
            }
        }
    }
    v
}

fn find_blocks(p: &[u32]) -> Vec<Block> {
    let mut raws: Vec<RawBlock> = Vec::new();
    let mut cur: Vec<(u8, bool)> = Vec::new();
    let mut cur_start = 0usize;
    let mut s = 368f32; // running length of a short pulse
    let mut i = 0usize;
    let mut run = 0usize; // similar pulses in a row (leader)
    let class = |x: u32, s: f32| -> u8 {
        let r = x as f32 / s;
        if r < 0.6 {
            0
        } else if r < 1.22 {
            1
        } else if r < 1.58 {
            2
        } else if r < 2.6 {
            3
        } else {
            0
        }
    };
    let mut flush = |cur: &mut Vec<(u8, bool)>, a: usize, b: usize| {
        if cur.len() >= 11 {
            let n: Vec<u8> = cur[..9].iter().map(|x| x.0).collect();
            // tolerate a few damaged countdown bytes
            let hits = |base: u8| n.iter().enumerate().filter(|(k, v)| **v == base - *k as u8).count();
            let (f, r) = (hits(0x89), hits(0x09));
            if f >= 6 || r >= 6 {
                raws.push(RawBlock { start: a, end: b, first: f >= r, bytes: cur[9..].to_vec() });
            }
        }
        cur.clear();
    };
    while i + 1 < p.len() {
        let x = p[i];
        if x > 230 && x < 520 && i > 0 && (p[i - 1] as f32 - x as f32).abs() < 60.0 {
            run += 1;
            if run > 24 {
                s = s * 0.95 + x as f32 * 0.05;
            }
        } else {
            run = 0;
        }
        if class(x, s) == 3 && class(p[i + 1], s) == 2 && i + 20 <= p.len() {
            let mut v = 0u16;
            let mut ones = 0;
            let mut good = true;
            for k in 0..9 {
                let (a, b) = (p[i + 2 + 2 * k], p[i + 3 + 2 * k]);
                let bit = match (class(a, s), class(b, s)) {
                    (1, 2) => 0,
                    (2, 1) => 1,
                    (0, _) | (_, 0) => {
                        good = false;
                        break;
                    }
                    // unclear pair: compare the two pulses directly
                    _ => {
                        ones += 2; // keeps parity, but marks below
                        good = false;
                        (a > b) as u16
                    }
                };
                v |= bit << k;
                ones += bit;
            }
            if cur.is_empty() {
                cur_start = i;
            }
            cur.push((v as u8, good && ones & 1 == 1));
            i += 20;
            // next byte marker must follow directly, otherwise the block ends
            if i + 1 >= p.len() || !(class(p[i], s) == 3 && class(p[i + 1], s) == 2) {
                // allow a glitch of up to 3 pulses inside a block
                let g = (1..=3).find(|g| i + g + 1 < p.len() && class(p[i + g], s) == 3 && class(p[i + g + 1], s) == 2);
                match g {
                    Some(g) if class(p[i], s) != 3 => i += g,
                    _ => flush(&mut cur, cur_start, i),
                }
            }
            continue;
        }
        if !cur.is_empty() {
            flush(&mut cur, cur_start, i);
        }
        i += 1;
    }
    flush(&mut cur, cur_start, p.len());

    // merge first copy + repeat
    let mut out = Vec::new();
    let mut k = 0;
    while k < raws.len() {
        let a = &raws[k];
        let rep = raws.get(k + 1).filter(|b| a.first && !b.first && b.start - a.end < 2000);
        let (mut data, mut bad, mut repaired) = (Vec::new(), 0usize, 0usize);
        let n = match rep {
            Some(b) if b.bytes.len() == a.bytes.len() => a.bytes.len(),
            Some(b) => a.bytes.len().max(b.bytes.len()),
            None => a.bytes.len(),
        };
        let xor_ok = |v: &[(u8, bool)]| v.len() > 1 && v.iter().all(|x| x.1) && v.iter().fold(0, |x, y| x ^ y.0) == 0;
        let src: Vec<(u8, bool)> = if xor_ok(&a.bytes) {
            a.bytes.clone()
        } else if rep.map_or(false, |b| xor_ok(&b.bytes)) {
            repaired = 1;
            rep.unwrap().bytes.clone()
        } else {
            (0..n)
                .map(|j| {
                    let x = a.bytes.get(j).copied().unwrap_or((0, false));
                    let y = rep.and_then(|b| b.bytes.get(j).copied()).unwrap_or((0, false));
                    if x.1 {
                        x
                    } else {
                        repaired += y.1 as usize;
                        if y.1 { y } else { x }
                    }
                })
                .collect()
        };
        let mut x = 0;
        for b in &src {
            x ^= b.0;
            bad += !b.1 as usize;
            data.push(b.0);
        }
        data.pop();
        let end = rep.map_or(a.end, |b| b.end);
        out.push(Block { start: a.start, end, data, ok: x == 0 && bad == 0, repaired });
        k += if rep.is_some() { 2 } else { 1 };
    }
    out
}

/// PETSCII file name -> readable text.
pub fn petscii(n: &[u8]) -> String {
    let s: String = n
        .iter()
        .filter_map(|&c| match c {
            0x20..=0x5a => Some(c as char),
            0x5b => Some('['),
            0x5d => Some(']'),
            0xa0 => Some(' '),
            0xc1..=0xda => Some((c - 0x80) as char),
            _ => None,
        })
        .collect();
    s.trim().to_string()
}
