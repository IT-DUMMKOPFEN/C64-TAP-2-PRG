//! Just enough of the VIC to get sprite collisions: a game has to be able
//! to "die" while cheats are searched.

use crate::machine::Machine;

type Row = [u64; 8];

fn put(row: &mut Row, x: usize, bits: u64, width: usize) {
    // bit 63 of word 0 is the leftmost dot
    for i in 0..width {
        if bits >> (width - 1 - i) & 1 == 1 {
            let p = x + i;
            if p < 512 {
                row[p >> 6] |= 1 << (63 - (p & 63));
            }
        }
    }
}

fn hit(a: &Row, b: &Row) -> bool {
    a.iter().zip(b).any(|(x, y)| x & y != 0)
}

/// One raster line has been drawn.
pub fn line(m: &mut Machine) {
    let y = m.raster();
    let en = m.vic[0x15];
    if en == 0 {
        return;
    }
    let bank = (3 - (m.cia2.port[0] | !m.cia2.ddr[0]) as usize & 3) * 0x4000;
    let screen = bank + (m.vic[0x18] as usize >> 4) * 0x400;
    let mut rows: [Option<Row>; 8] = [None; 8];
    let mut n = 0;
    for s in 0..8 {
        if en >> s & 1 == 0 {
            continue;
        }
        let h = 1 + (m.vic[0x17] >> s & 1) as u64;
        let dy = (y as u8).wrapping_sub(m.vic[2 * s + 1]).wrapping_sub(1) as u64;
        if y > 255 + 21 || dy >= 21 * h {
            continue;
        }
        let data = bank + m.ram[screen + 0x3f8 + s] as usize * 64 + (dy / h) as usize * 3;
        let b = (m.ram[data] as u64) << 16 | (m.ram[data + 1] as u64) << 8 | m.ram[data + 2] as u64;
        if b == 0 {
            continue;
        }
        // multicolour: every pair that is not 00 is solid
        let b = if m.vic[0x1c] >> s & 1 == 1 {
            let p = (b | b >> 1) & 0x555555;
            p | p << 1
        } else {
            b
        };
        let x = m.vic[2 * s] as usize | (m.vic[0x10] as usize >> s & 1) << 8;
        let mut r = [0; 8];
        if m.vic[0x1d] >> s & 1 == 1 {
            let mut w = 0u64;
            for i in 0..24 {
                if b >> i & 1 == 1 {
                    w |= 3 << (2 * i);
                }
            }
            put(&mut r, x, w, 48);
        } else {
            put(&mut r, x, b, 24);
        }
        rows[s] = Some(r);
        n += 1;
    }
    if n == 0 {
        return;
    }
    let mut ss = 0u8;
    for a in 0..8 {
        for b in a + 1..8 {
            if let (Some(x), Some(y)) = (&rows[a], &rows[b]) {
                if hit(x, y) {
                    ss |= 1 << a | 1 << b;
                }
            }
        }
    }
    let mut sb = 0u8;
    if m.vic[0x11] & 0x10 != 0 && (51..251).contains(&y) {
        let back = background(m, y as usize, bank, screen);
        for s in 0..8 {
            if rows[s].as_ref().map_or(false, |r| hit(r, &back)) {
                sb |= 1 << s;
            }
        }
    }
    if ss != 0 && m.collisions[0] == 0 {
        m.vic_irq |= 4;
    }
    if sb != 0 && m.collisions[1] == 0 {
        m.vic_irq |= 2;
    }
    m.collisions[0] |= ss;
    m.collisions[1] |= sb;
}

fn background(m: &Machine, y: usize, bank: usize, screen: usize) -> Row {
    let mut row = [0; 8];
    let yy = y + 3 - 51 - (m.vic[0x11] as usize & 7).min(y + 3 - 51);
    let (line, fine) = (yy / 8, yy & 7);
    if line >= 25 {
        return row;
    }
    let bitmap = m.vic[0x11] & 0x20 != 0;
    let multi = m.vic[0x16] & 0x10 != 0;
    let chars = bank + (m.vic[0x18] as usize >> 1 & 7) * 0x800;
    let rom = bank & 0x4000 == 0 && (chars & 0x3fff) >> 12 == 1;
    for c in 0..40 {
        let i = line * 40 + c;
        let b = if bitmap {
            m.ram[bank + (m.vic[0x18] as usize & 8) * 0x400 + i * 8 + fine]
        } else {
            let mut ch = m.ram[screen + i] as usize;
            if m.vic[0x11] & 0x40 != 0 {
                ch &= 63;
            }
            if rom {
                // no character ROM here: letters are simple blocks
                if ch & 0x7f == 0x20 || ch == 0 { 0 } else { 0x7e }
            } else {
                m.ram[chars + ch * 8 + fine]
            }
        };
        let mc = multi && (bitmap || m.color[i] & 8 != 0);
        let b = if mc { (b & 0xaa) | (b & 0xaa) >> 1 } else { b };
        if b != 0 {
            put(&mut row, 24 + (m.vic[0x16] as usize & 7) + c * 8, b as u64, 8);
        }
    }
    row
}
