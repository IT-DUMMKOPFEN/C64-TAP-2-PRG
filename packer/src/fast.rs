//! "Schnell" (fast) format: byte oriented LZ, optimal parsing.
//!
//! ```text
//! token  = LLLL MMMM
//! LLLL   = literal count (15 -> + extension bytes, 255 means "add and continue")
//! literal bytes
//! offset = 2 bytes (lo, hi), 0 = end of stream
//! MMMM   = match length - 2 (15 -> + extension bytes)
//! ```

use crate::matchfind;

pub const MAX_OFFSET: usize = 65535;
const INF: u32 = u32::MAX / 4;

#[inline]
fn ext_bytes(v: u32) -> u32 {
    if v < 15 {
        0
    } else {
        1 + (v - 15) / 255
    }
}

#[derive(Clone, Copy)]
struct Node {
    cost: u32,
    prev: u32,
    prev_state: u8,
    kind: u8, // 0 literal, 2 match
    off: u32,
    len: u32,
    run: u32,
}

const EMPTY: Node = Node { cost: INF, prev: 0, prev_state: 0, kind: 0, off: 0, len: 0, run: 0 };

fn relax(slot: &mut Node, cand: Node) {
    if cand.cost < slot.cost {
        *slot = cand;
    }
}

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

fn put_ext(out: &mut Vec<u8>, v: u32) {
    if v >= 15 {
        let mut r = v - 15;
        loop {
            if r >= 255 {
                out.push(255);
                r -= 255;
            } else {
                out.push(r as u8);
                break;
            }
        }
    }
}

pub fn compress(data: &[u8]) -> Vec<u8> {
    let n = data.len();
    let mf = matchfind::find(data, MAX_OFFSET, 256);
    // M = at a token boundary (no pending literals), L = inside a literal run
    let mut ms = vec![EMPTY; n + 1];
    let mut ls = vec![EMPTY; n + 1];
    ms[0].cost = 0;
    for i in 0..n {
        let m = ms[i];
        let l = ls[i];
        if m.cost < INF {
            relax(&mut ls[i + 1], Node { cost: m.cost + 1, prev: i as u32, prev_state: 0, kind: 0, off: 0, len: 1, run: 1 });
        }
        if l.cost < INF {
            let c = l.cost + 1 + ext_bytes(l.run + 1) - ext_bytes(l.run);
            relax(&mut ls[i + 1], Node { cost: c, prev: i as u32, prev_state: 1, kind: 0, off: 0, len: 1, run: l.run + 1 });
        }
        let mut lo = 2u32;
        for &(off, maxlen) in &mf.candidates[i] {
            for (st, node) in [(0u8, m), (1u8, l)] {
                if node.cost >= INF {
                    continue;
                }
                let base = node.cost + 3; // token + 2 offset bytes
                lengths(lo, maxlen, |len| {
                    let j = i + len as usize;
                    relax(&mut ms[j], Node { cost: base + ext_bytes(len - 2), prev: i as u32, prev_state: st, kind: 2, off, len, run: 0 });
                });
            }
            lo = maxlen + 1;
        }
    }
    let (mut pos, mut state) = if ms[n].cost <= ls[n].cost { (n, 0u8) } else { (n, 1u8) };
    let mut steps = Vec::new();
    while pos > 0 {
        let node = if state == 0 { ms[pos] } else { ls[pos] };
        steps.push(node);
        state = node.prev_state;
        pos = node.prev as usize;
    }
    steps.reverse();
    // group into (lit_start, lit_len, Option<(off,len)>)
    let mut out = Vec::new();
    let mut p = 0usize;
    let mut lit_start = 0usize;
    let mut lit_len = 0usize;
    let emit = |out: &mut Vec<u8>, ls: usize, ll: usize, m: Option<(u32, u32)>| {
        let lc = ll as u32;
        let (off, mlen) = m.unwrap_or((0, 2));
        let mc = mlen - 2;
        out.push(((lc.min(15) as u8) << 4) | mc.min(15) as u8);
        put_ext(out, lc);
        out.extend_from_slice(&data[ls..ls + ll]);
        out.push((off & 0xff) as u8);
        out.push((off >> 8) as u8);
        if m.is_some() {
            put_ext(out, mc);
        }
    };
    for s in &steps {
        if s.kind == 0 {
            if lit_len == 0 {
                lit_start = p;
            }
            lit_len += 1;
            p += 1;
        } else {
            emit(&mut out, lit_start, lit_len, Some((s.off, s.len)));
            lit_len = 0;
            p += s.len as usize;
        }
    }
    emit(&mut out, lit_start, lit_len, None);
    out
}

pub fn decompress(p: &[u8]) -> Result<(Vec<u8>, i64), String> {
    let err = || "Schnell: Datenstrom beschädigt / stream corrupt".to_string();
    let mut out: Vec<u8> = Vec::new();
    let mut pos = 0usize;
    let mut maxdiff = 0i64;
    macro_rules! byte {
        () => {{
            let b = *p.get(pos).ok_or_else(err)?;
            pos += 1;
            b
        }};
    }
    macro_rules! ext {
        ($v:expr) => {{
            let mut v = $v as usize;
            if v == 15 {
                loop {
                    let b = byte!();
                    v += b as usize;
                    if b != 255 {
                        break;
                    }
                }
            }
            v
        }};
    }
    loop {
        let tok = byte!();
        let lc = ext!(tok >> 4);
        for _ in 0..lc {
            let b = byte!();
            out.push(b);
        }
        let lo = byte!() as usize;
        let hi = byte!() as usize;
        let off = lo | hi << 8;
        if off == 0 {
            break;
        }
        let len = ext!(tok & 15) + 2;
        if off > out.len() || out.len() + len > 0x10000 {
            return Err(err());
        }
        for _ in 0..len {
            let b = out[out.len() - off];
            out.push(b);
        }
        maxdiff = maxdiff.max(out.len() as i64 - pos as i64);
    }
    Ok((out, maxdiff))
}
