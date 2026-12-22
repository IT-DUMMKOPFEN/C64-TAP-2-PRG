//! Static decoder for "Turbo Tape 64" files (saved programs whose loader is
//! not on the tape itself).

pub struct TurboFile {
    pub start_pulse: usize,
    pub end_pulse: usize,
    pub name: Vec<u8>,
    pub start: u16,
    pub data: Vec<u8>,
    pub ok: bool,
}

/// Bits between two pauses: 216 cycles = 0, 326 cycles = 1.
const LIMIT: u32 = 263;

struct Raw {
    a: usize,
    b: usize,
    bytes: Vec<u8>,
}

fn is_turbo(x: u32) -> bool {
    (140..=420).contains(&x)
}

fn raw_blocks(p: &[u32], from: usize, to: usize) -> Vec<Raw> {
    let mut out = Vec::new();
    let mut i = from;
    while i < to {
        // pilot: at least 40 bytes $02
        let mut sh = 0u8;
        let mut k = i;
        let mut pilot = 0;
        while k < to && is_turbo(p[k]) {
            sh = sh << 1 | (p[k] > LIMIT) as u8;
            k += 1;
            if sh == 2 && pilot % 8 == 0 {
                pilot += 1;
            } else if pilot > 0 {
                pilot += 1;
                if pilot % 8 == 1 {
                    // a byte boundary that is not $02
                    if pilot > 320 && sh == 9 {
                        break;
                    }
                    pilot = 0;
                }
            }
        }
        if !(k < to && is_turbo(p[k]) && pilot > 320 && sh == 9) {
            i = k.max(i) + 1;
            continue;
        }
        let mut bytes = Vec::new();
        while k + 8 <= to && p[k..k + 8].iter().all(|x| is_turbo(*x)) {
            bytes.push(p[k..k + 8].iter().fold(0u8, |v, x| v << 1 | (*x > LIMIT) as u8));
            k += 8;
        }
        if bytes.len() > 9 && bytes[..8] == [8, 7, 6, 5, 4, 3, 2, 1] {
            out.push(Raw { a: i, b: k, bytes: bytes[8..].to_vec() });
        }
        i = k;
    }
    out
}

pub fn find(p: &[u32], from: usize, to: usize) -> Vec<TurboFile> {
    let raws = raw_blocks(p, from, to);
    let mut out = Vec::new();
    for w in raws.windows(2) {
        let (h, d) = (&w[0], &w[1]);
        if !(h.bytes[0] == 1 || h.bytes[0] == 2) || h.bytes.len() < 22 || d.bytes[0] != 0 {
            continue;
        }
        let s = u16::from_le_bytes([h.bytes[1], h.bytes[2]]);
        let e = u16::from_le_bytes([h.bytes[3], h.bytes[4]]);
        let n = e.wrapping_sub(s) as usize;
        if e <= s || d.bytes.len() < n + 1 {
            continue;
        }
        let data = d.bytes[1..1 + n].to_vec();
        let x = data.iter().fold(0, |a, b| a ^ b);
        let ok = d.bytes.get(1 + n) == Some(&x);
        out.push(TurboFile { start_pulse: h.a, end_pulse: d.b, name: h.bytes[6..22].to_vec(), start: s, data, ok });
    }
    out
}
