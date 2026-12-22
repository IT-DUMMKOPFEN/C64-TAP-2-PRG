//! "Stark" (strong) format: bit oriented LZ with Elias gamma codes,
//! a repeat-offset match and optimal parsing.
//!
//! Stream (bits MSB first, raw bytes interleaved where they are read):
//! ```text
//! state M (start / after match):  bit 0 -> literals, bit 1 -> new offset match
//! literals: gamma(count), count raw bytes, then state L
//! state L (after literals):       bit 0 -> repeat match, bit 1 -> new offset match
//! repeat match: gamma(len)  (same offset as last match)          -> state M
//! new offset:   gamma(hi+1), raw byte lo, gamma(len-1)           -> state M
//!               with offset-1 = hi*256+lo; gamma(hi+1) == 256 ends the stream
//! gamma(v): for every bit after the leading 1: bit 0, data bit; then bit 1
//! ```

use crate::matchfind;

pub const MAX_OFFSET: usize = 255 * 256; // hi <= 254 -> offset-1 <= 65279
const INF: u32 = u32::MAX / 4;

#[inline]
pub fn gamma_bits(v: u32) -> u32 {
    2 * (31 - v.leading_zeros()) + 1
}

#[inline]
fn offset_bits(off: u32) -> u32 {
    gamma_bits(((off - 1) >> 8) + 1) + 8
}

#[derive(Clone, Copy)]
struct Node {
    cost: u32,
    prev: u32,
    prev_state: u8, // 0 = M, 1 = L
    kind: u8,       // 0 = literal byte, 1 = repeat, 2 = new match
    off: u32,
    len: u32,
    last: u32, // last match offset on this path
    run: u32,  // literal run length (L state only)
}

const EMPTY: Node = Node { cost: INF, prev: 0, prev_state: 0, kind: 0, off: 0, len: 0, last: 1, run: 0 };

enum Tok {
    Lit(usize, usize),
    Rep(u32),
    New(u32, u32),
}

struct BitWriter {
    out: Vec<u8>,
    bitpos: usize,
    mask: u8,
}

impl BitWriter {
    fn bit(&mut self, b: bool) {
        if self.mask == 0 {
            self.bitpos = self.out.len();
            self.out.push(0);
            self.mask = 0x80;
        }
        if b {
            self.out[self.bitpos] |= self.mask;
        }
        self.mask >>= 1;
    }
    fn gamma(&mut self, v: u32) {
        let nb = 32 - v.leading_zeros();
        for i in (0..nb - 1).rev() {
            self.bit(false);
            self.bit((v >> i) & 1 == 1);
        }
        self.bit(true);
    }
}

fn relax(slot: &mut Node, cand: Node) {
    if cand.cost < slot.cost {
        *slot = cand;
    }
}

/// Lengths worth trying for a candidate with lengths in lo..=hi.
fn lengths(lo: u32, hi: u32, mut f: impl FnMut(u32)) {
    let mut l = lo;
    while l <= hi && l <= 255 {
        f(l);
        l += 1;
    }
    if hi > 255 && hi >= lo {
        f(hi);
    }
}

pub fn compress(data: &[u8]) -> Vec<u8> {
    let n = data.len();
    let mf = matchfind::find(data, MAX_OFFSET, 512);
    let mut ms = vec![EMPTY; n + 1];
    let mut ls = vec![EMPTY; n + 1];
    ms[0].cost = 0;
    for i in 0..n {
        let m = ms[i];
        let l = ls[i];
        // literal from M
        if m.cost < INF {
            relax(&mut ls[i + 1], Node { cost: m.cost + 1 + gamma_bits(1) + 8, prev: i as u32, prev_state: 0, kind: 0, off: 0, len: 1, last: m.last, run: 1 });
        }
        // literal continuation from L
        if l.cost < INF {
            let c = l.cost + 8 + gamma_bits(l.run + 1) - gamma_bits(l.run);
            relax(&mut ls[i + 1], Node { cost: c, prev: i as u32, prev_state: 1, kind: 0, off: 0, len: 1, last: l.last, run: l.run + 1 });
            // repeat match
            let off = l.last as usize;
            if off <= i {
                let r = matchfind::match_len(data, i - off, i, n - i) as u32;
                if r > 0 {
                    let base = l.cost + 1;
                    lengths(1, r, |len| {
                        let j = i + len as usize;
                        relax(&mut ms[j], Node { cost: base + gamma_bits(len), prev: i as u32, prev_state: 1, kind: 1, off: l.last, len, last: l.last, run: 0 });
                    });
                }
            }
        }
        // new offset matches from M and L
        let mut lo = 2u32;
        for &(off, maxlen) in &mf.candidates[i] {
            let ob = offset_bits(off);
            for (st, node) in [(0u8, m), (1u8, l)] {
                if node.cost >= INF {
                    continue;
                }
                let base = node.cost + 1 + ob;
                lengths(lo, maxlen, |len| {
                    let j = i + len as usize;
                    relax(&mut ms[j], Node { cost: base + gamma_bits(len - 1), prev: i as u32, prev_state: st, kind: 2, off, len, last: off, run: 0 });
                });
            }
            lo = maxlen + 1;
        }
    }
    // pick end state
    let (mut pos, mut state) = if ms[n].cost <= ls[n].cost { (n, 0u8) } else { (n, 1u8) };
    let mut steps: Vec<Node> = Vec::new();
    while pos > 0 {
        let node = if state == 0 { ms[pos] } else { ls[pos] };
        steps.push(node);
        state = node.prev_state;
        pos = node.prev as usize;
    }
    steps.reverse();
    // tokens
    let mut toks = Vec::new();
    let mut p = 0usize;
    for s in &steps {
        match s.kind {
            0 => {
                if let Some(Tok::Lit(_, len)) = toks.last_mut() {
                    *len += 1;
                } else {
                    toks.push(Tok::Lit(p, 1));
                }
                p += 1;
            }
            1 => {
                toks.push(Tok::Rep(s.len));
                p += s.len as usize;
            }
            _ => {
                toks.push(Tok::New(s.off, s.len));
                p += s.len as usize;
            }
        }
    }
    let mut w = BitWriter { out: Vec::new(), bitpos: 0, mask: 0 };
    for t in &toks {
        match *t {
            Tok::Lit(start, len) => {
                w.bit(false);
                w.gamma(len as u32);
                w.out.extend_from_slice(&data[start..start + len]);
            }
            Tok::Rep(len) => {
                w.bit(false);
                w.gamma(len);
            }
            Tok::New(off, len) => {
                w.bit(true);
                let o = off - 1;
                w.gamma((o >> 8) + 1);
                w.out.push((o & 0xff) as u8);
                w.gamma(len - 1);
            }
        }
    }
    w.bit(true);
    w.gamma(256);
    w.out
}

/// Reference decoder that mirrors the 6502 routine exactly.
pub fn decompress(p: &[u8]) -> Result<(Vec<u8>, i64), String> {
    let mut out: Vec<u8> = Vec::new();
    let mut pos = 0usize;
    let mut bits: u8 = 0x80;
    let mut maxdiff: i64 = 0;
    let err = || "Stark: Datenstrom beschädigt / stream corrupt".to_string();
    macro_rules! byte {
        () => {{
            let b = *p.get(pos).ok_or_else(err)?;
            pos += 1;
            b
        }};
    }
    macro_rules! getbit {
        () => {{
            let mut c = bits >> 7;
            bits <<= 1;
            if bits == 0 {
                let b = byte!();
                c = b >> 7;
                bits = (b << 1) | 1;
            }
            c == 1
        }};
    }
    macro_rules! gamma {
        () => {{
            let mut v: u32 = 1;
            loop {
                if getbit!() {
                    break;
                }
                v = (v << 1) | getbit!() as u32;
                if v > 0x10000 {
                    return Err(err());
                }
            }
            v
        }};
    }
    let mut off: usize = 1;
    let mut after_lit = false;
    loop {
        let flag = getbit!();
        let len: usize;
        if !after_lit && !flag {
            let count = gamma!() as usize;
            for _ in 0..count {
                let b = byte!();
                out.push(b);
            }
            after_lit = true;
            continue;
        }
        if after_lit && !flag {
            len = gamma!() as usize;
        } else {
            let hi = gamma!();
            if hi >= 256 {
                break;
            }
            let lo = byte!() as usize;
            off = ((hi as usize - 1) << 8 | lo) + 1;
            len = gamma!() as usize + 1;
        }
        if off > out.len() {
            return Err(err());
        }
        for _ in 0..len {
            let b = out[out.len() - off];
            out.push(b);
        }
        maxdiff = maxdiff.max(out.len() as i64 - pos as i64);
        after_lit = false;
        if out.len() > 0x10000 {
            return Err(err());
        }
    }
    Ok((out, maxdiff))
}
