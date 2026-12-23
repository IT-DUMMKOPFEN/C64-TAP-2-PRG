//! Very small packer for the last step: the area where the unpacker itself
//! was running is restored by a routine of about 100 bytes.
//!
//! Token 0 = end, 1-127 = literals, $80-$BF = match with 1 byte offset,
//! $C0-$FF = match with 2 byte offset (high byte first), length = low 6 bits + 2.

pub fn compress(d: &[u8]) -> Vec<u8> {
    let n = d.len();
    let mut head = vec![usize::MAX; 65536];
    let mut prev = vec![usize::MAX; n];
    let find = |i: usize, head: &[usize], prev: &[usize]| -> (usize, usize) {
        let mut best = (0, 0);
        if i + 2 > n {
            return best;
        }
        let mut c = head[d[i] as usize | (d[i + 1] as usize) << 8];
        let max = (n - i).min(65);
        let mut tries = 64;
        while c != usize::MAX && tries > 0 {
            let l = (0..max).take_while(|k| d[c + k] == d[i + k]).count();
            let off = i - c;
            let gain = |l: usize, o: usize| l as i32 - if o <= 256 { 2 } else { 3 };
            if l >= 2 && gain(l, off) > 0 && (best.0 == 0 || gain(l, off) > gain(best.0, best.1)) {
                best = (l, off);
                if l == max {
                    break;
                }
            }
            c = prev[c];
            tries -= 1;
        }
        best
    };
    let mut out = Vec::new();
    let mut lit: Vec<u8> = Vec::new();
    let flush = |out: &mut Vec<u8>, lit: &mut Vec<u8>| {
        for c in lit.chunks(127) {
            out.push(c.len() as u8);
            out.extend(c);
        }
        lit.clear();
    };
    let add = |i: usize, head: &mut Vec<usize>, prev: &mut Vec<usize>| {
        if i + 1 < n {
            let k = d[i] as usize | (d[i + 1] as usize) << 8;
            prev[i] = head[k];
            head[k] = i;
        }
    };
    let mut i = 0;
    while i < n {
        let (l, o) = find(i, &head, &prev);
        add(i, &mut head, &mut prev);
        let lazy = l > 0 && l < 32 && find(i + 1, &head, &prev).0 > l + 1;
        if l == 0 || lazy {
            lit.push(d[i]);
            i += 1;
            continue;
        }
        flush(&mut out, &mut lit);
        let t = l as u8 - 2;
        if o <= 256 {
            out.extend([0x80 | t, (o - 1) as u8]);
        } else {
            out.extend([0xc0 | t, ((o - 1) >> 8) as u8, (o - 1) as u8]);
        }
        for k in i + 1..i + l {
            add(k, &mut head, &mut prev);
        }
        i += l;
    }
    flush(&mut out, &mut lit);
    out.push(0);
    out
}

/// Data and the largest lead of written over read bytes.
pub fn decompress(c: &[u8]) -> (Vec<u8>, i64) {
    let (mut out, mut p, mut lead) = (Vec::new(), 0, 0i64);
    while c[p] != 0 {
        let t = c[p];
        p += 1;
        if t < 0x80 {
            out.extend(&c[p..p + t as usize]);
            p += t as usize;
        } else {
            let mut o = 0;
            if t >= 0xc0 {
                o = (c[p] as usize) << 8;
                p += 1;
            }
            o += c[p] as usize + 1;
            p += 1;
            for _ in 0..(t & 63) + 2 {
                out.push(out[out.len() - o]);
            }
        }
        lead = lead.max(out.len() as i64 - p as i64);
    }
    (out, lead)
}

/// 6502 routine, falls through at the end. Uses 6 bytes from `zp` on.
pub fn source(zp: u8, src: u32, dst: u32) -> String {
    let z = |i: u8| format!("${:02X}", zp + i);
    format!(
        "        lda #${:02X}\n        sta {s}\n        lda #${:02X}\n        sta {s1}\n        lda #${:02X}\n        sta {d}\n        lda #${:02X}\n        sta {d1}\n        ldy #0\nty_l\n        jsr ty_get\n        tax\n        beq ty_end\n        bmi ty_m\nty_li\n        jsr ty_get\n        jsr ty_put\n        dex\n        bne ty_li\n        beq ty_l\nty_m\n        cmp #$c0\n        and #$3f\n        tax\n        inx\n        inx\n        lda #0\n        bcc ty_s\n        jsr ty_get\nty_s\n        sta ty_h+1\n        jsr ty_get\n        sta ty_o+1\n        clc\n        lda {d}\nty_o\n        sbc #0\n        sta {f}\n        lda {d1}\nty_h\n        sbc #0\n        sta {f1}\nty_c\n        lda ({f}),y\n        jsr ty_put\n        inc {f}\n        bne ty_c1\n        inc {f1}\nty_c1\n        dex\n        bne ty_c\n        beq ty_l\nty_get\n        lda ({s}),y\n        inc {s}\n        bne ty_g1\n        inc {s1}\nty_g1\n        rts\nty_put\n        sta ({d}),y\n        inc {d}\n        bne ty_p1\n        inc {d1}\nty_p1\n        rts\nty_end\n",
        src & 255, src >> 8, dst & 255, dst >> 8,
        s = z(0), s1 = z(1), d = z(2), d1 = z(3), f = z(4), f1 = z(5)
    )
}

#[test]
fn round_trip() {
    let mut r = 5u32;
    for n in [1usize, 2, 3, 100, 300, 5000] {
        let d: Vec<u8> = (0..n)
            .map(|i| {
                r = r.wrapping_mul(1103515245).wrapping_add(12345);
                if i % 700 < 300 { (i / 50) as u8 } else { (r >> 16) as u8 & 7 }
            })
            .collect();
        assert_eq!(decompress(&compress(&d)).0, d);
    }
}
