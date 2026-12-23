//! Disk images (D64, D81) and cartridges (CRT, Magic Desk).

use c64pack_core::asm;

/// PETSCII name for the directory.
pub fn disk_name(name: &str, max: usize) -> Vec<u8> {
    let up = name.to_uppercase().replace('Ä', "AE").replace('Ö', "OE").replace('Ü', "UE").replace('ß', "SS");
    let v: Vec<u8> = up.chars().map(|c| if c.is_ascii() && (' '..='Z').contains(&c) && !",:*?\"=$@".contains(c) { c as u8 } else { b' ' }).collect();
    let s = String::from_utf8(v).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    let mut v: Vec<u8> = s.into_bytes();
    v.truncate(max);
    while v.last() == Some(&b' ') {
        v.pop();
    }
    if v.is_empty() {
        v = b"PROGRAM".to_vec();
    }
    v
}

pub struct DiskFile {
    pub name: Vec<u8>,
    /// with the two bytes of the load address
    pub data: Vec<u8>,
}

struct Shape {
    tracks: usize,
    dir_track: usize,
    dir_sector: usize,
    interleave: usize,
}

struct Disk {
    d81: bool,
    data: Vec<u8>,
    used: Vec<Vec<bool>>,
    shape: Shape,
}

impl Disk {
    fn sectors(&self, t: usize) -> usize {
        if self.d81 {
            return 40;
        }
        match t {
            1..=17 => 21,
            18..=24 => 19,
            25..=30 => 18,
            _ => 17,
        }
    }
    fn pos(&self, t: usize, s: usize) -> usize {
        ((1..t).map(|t| self.sectors(t)).sum::<usize>() + s) * 256
    }
    fn new(d81: bool) -> Disk {
        let shape = if d81 { Shape { tracks: 80, dir_track: 40, dir_sector: 3, interleave: 1 } } else { Shape { tracks: 35, dir_track: 18, dir_sector: 1, interleave: 10 } };
        let mut d = Disk { d81, data: vec![], used: vec![], shape };
        d.used = (0..=d.shape.tracks).map(|t| vec![false; if t == 0 { 0 } else { d.sectors(t) }]).collect();
        d.data = vec![0; d.pos(d.shape.tracks + 1, 0)];
        d
    }
    /// Next free block, tracks near the directory first.
    fn alloc(&mut self, last: Option<(usize, usize)>) -> Option<(usize, usize)> {
        let dt = self.shape.dir_track;
        let mut order: Vec<usize> = Vec::new();
        if let Some((t, _)) = last {
            order.push(t);
            // go on in the same direction
            if t < dt { order.extend((1..t).rev()) } else { order.extend(t + 1..=self.shape.tracks) }
        }
        for k in 1..self.shape.tracks {
            if k < dt {
                order.push(dt - k);
            }
            if dt + k <= self.shape.tracks {
                order.push(dt + k);
            }
        }
        for t in order {
            let n = self.sectors(t);
            let from = match last {
                Some((lt, s)) if lt == t => (s + self.shape.interleave) % n,
                _ => 0,
            };
            if let Some(s) = (0..n).map(|k| (from + k) % n).find(|s| !self.used[t][*s]) {
                self.used[t][s] = true;
                return Some((t, s));
            }
        }
        None
    }
    fn file(&mut self, data: &[u8]) -> Option<(usize, usize)> {
        let mut first = None;
        let mut last: Option<(usize, usize)> = None;
        for c in data.chunks(254) {
            let b = self.alloc(last)?;
            if let Some((t, s)) = last {
                let p = self.pos(t, s);
                self.data[p] = b.0 as u8;
                self.data[p + 1] = b.1 as u8;
            }
            first = first.or(Some(b));
            let p = self.pos(b.0, b.1);
            self.data[p] = 0;
            self.data[p + 1] = c.len() as u8 + 1;
            self.data[p + 2..p + 2 + c.len()].copy_from_slice(c);
            last = Some(b);
        }
        first
    }
    fn bam(&mut self, name: &[u8]) {
        let (d81, dt) = (self.d81, self.shape.dir_track);
        let entry = |u: &[bool], bytes: usize| {
            let mut e = vec![u.iter().filter(|x| !**x).count() as u8];
            e.resize(1 + bytes, 0);
            for (s, used) in u.iter().enumerate() {
                if !used {
                    e[1 + s / 8] |= 1 << (s % 8);
                }
            }
            e
        };
        let mut title = vec![0xa0u8; 27];
        title[..name.len().min(16)].copy_from_slice(&name[..name.len().min(16)]);
        if d81 {
            title[18..20].copy_from_slice(b"IT");
            title[21..23].copy_from_slice(b"3D");
            let p = self.pos(dt, 0);
            self.data[p..p + 4].copy_from_slice(&[40, 3, 0x44, 0]);
            self.data[p + 4..p + 4 + 25].copy_from_slice(&title[..25]);
            for k in 0..2 {
                let p = self.pos(dt, 1 + k);
                let link = if k == 0 { [40, 2] } else { [0, 0xff] };
                self.data[p..p + 8].copy_from_slice(&[link[0], link[1], 0x44, 0xbb, b'I', b'T', 0xc0, 0]);
                for i in 0..40 {
                    let e = entry(&self.used[1 + k * 40 + i], 5);
                    self.data[p + 16 + i * 6..p + 22 + i * 6].copy_from_slice(&e);
                }
            }
        } else {
            title[18..20].copy_from_slice(b"IT");
            title[21..23].copy_from_slice(b"2A");
            let p = self.pos(dt, 0);
            self.data[p..p + 4].copy_from_slice(&[18, 1, 0x41, 0]);
            for t in 1..=35 {
                let e = entry(&self.used[t], 3);
                self.data[p + t * 4..p + t * 4 + 4].copy_from_slice(&e);
            }
            self.data[p + 0x90..p + 0x90 + 27].copy_from_slice(&title);
        }
    }
    fn write(mut self, name: &[u8], files: &[DiskFile]) -> Option<Vec<u8>> {
        let (dt, ds) = (self.shape.dir_track, self.shape.dir_sector);
        for s in 0..ds {
            self.used[dt][s] = true;
        }
        let mut sector = ds;
        for (i, group) in files.chunks(8).enumerate() {
            if i > 0 {
                let step = if self.d81 { 1 } else { 3 };
                let n = self.sectors(dt);
                let next = (0..n).map(|k| (sector + step + k) % n).find(|s| !self.used[dt][*s])?;
                let p = self.pos(dt, sector);
                self.data[p..p + 2].copy_from_slice(&[dt as u8, next as u8]);
                sector = next;
            }
            self.used[dt][sector] = true;
            let p = self.pos(dt, sector);
            self.data[p..p + 2].copy_from_slice(&[0, 0xff]);
            for (k, f) in group.iter().enumerate() {
                let (t, s) = self.file(&f.data)?;
                let e = p + k * 32 + 2;
                let blocks = ((f.data.len() + 253) / 254) as u16;
                self.data[e..e + 3].copy_from_slice(&[0x82, t as u8, s as u8]);
                self.data[e + 3..e + 19].fill(0xa0);
                self.data[e + 3..e + 3 + f.name.len().min(16)].copy_from_slice(&f.name[..f.name.len().min(16)]);
                self.data[e + 28..e + 30].copy_from_slice(&blocks.to_le_bytes());
            }
        }
        if files.is_empty() {
            self.used[dt][ds] = true;
            let p = self.pos(dt, ds);
            self.data[p + 1] = 0xff;
        }
        self.bam(name);
        Some(self.data)
    }
}

/// D64 if everything fits, otherwise D81. Returns the extension, too.
pub fn disk(name: &str, files: &[DiskFile]) -> Result<(Vec<u8>, &'static str), String> {
    let n = disk_name(name, 16);
    for (d81, ext) in [(false, "d64"), (true, "d81")] {
        if let Some(d) = Disk::new(d81).write(&n, files) {
            return Ok((d, ext));
        }
    }
    Err("Zu viele Daten für eine Diskette / too much data for one disk".into())
}

/// Largest number of 8 KB banks.
const MAX_BANKS: usize = 128;

pub struct CartProgram {
    pub name: String,
    /// starts with RUN
    pub prg: Vec<u8>,
}

/// Bank 0: starts the C64 like after power-on, copies a program to $0801 and
/// starts it with RUN. More than one program: a menu comes first.
fn boot(name: &str, programs: &[(&CartProgram, usize)]) -> Result<Vec<u8>, String> {
    let mut s = String::from("* = $8000\n        !byte <cold,>cold,<nmi,>nmi,$c3,$c2,$cd,$38,$30\nnmi\n        rti\ncold\n        sei\n        cld\n        ldx #$ff\n        txs\n        jsr $fda3\n        jsr $fd50\n        lda #$a0\n        sta $0284\n        jsr $fd15\n        jsr $ff5b\n        jsr $e453\n        jsr $e3bf\n        jsr $e422\n        ldx #$fb\n        txs\n        cli\n");
    if programs.len() > 1 {
        s += "        jsr $e544\n        lda #0\n        sta $d020\n        sta $d021\n        lda #1\n        sta $0286\n        ldx #0\nm1\n        lda text,x\n        beq m2\n        jsr $ffd2\n        inx\n        bne m1\nm2\n        ldx #0\nm3\n        lda text2,x\n        beq key\n        jsr $ffd2\n        inx\n        bne m3\n";
        s += &format!("key\n        jsr $ffe4\n        sec\n        sbc #$31\n        cmp #{}\n        bcs key\n        pha\n        lda #14\n        sta $d020\n        sta $0286\n        lda #6\n        sta $d021\n        jsr $e544\n        pla\n        tax\n        lda #0\n        sta $02\n", programs.len());
    } else {
        s += "        ldx #0\n";
    }
    s += "        lda t_bank,x\n        sta $f7\n        lda t_pages,x\n        sta $f8\n        lda t_endl,x\n        sta $2d\n        lda t_endh,x\n        sta $2e\n        ldy #copyend-copy\nc1\n        lda copy-1,y\n        sta $0333,y\n        dey\n        bne c1\n        jmp $0334\n";
    // runs at $0334; bytes behind the end of the file are copied, too
    s += "copy\n        lda #$01\n        sta $f9\n        lda #$08\n        sta $fa\nk0\n        lda $f7\n        sta $de00\n        lda #$00\n        sta $fb\n        lda #$80\n        sta $fc\nk1\n        ldy #0\nk2\n        lda ($fb),y\n        sta ($f9),y\n        iny\n        bne k2\n        inc $fa\n        inc $fc\n        dec $f8\n        beq k3\n        lda $fc\n        cmp #$a0\n        bne k1\n        inc $f7\n        bne k0\nk3\n        lda #$80\n        sta $de00\n        lda #0\n        ldx #6\nk4\n        sta $f6,x\n        dex\n        bne k4\n        jsr $a659\n        jmp $a7ae\ncopyend\n";
    let list = |f: &dyn Fn(&(&CartProgram, usize)) -> u8| programs.iter().map(|p| f(p).to_string()).collect::<Vec<_>>().join(",");
    let end = |p: &CartProgram| 0x0801 + p.prg.len() - 2;
    s += &format!("t_bank\n        !byte {}\n", list(&|p| p.1 as u8));
    s += &format!("t_pages\n        !byte {}\n", list(&|p| ((p.0.prg.len() - 2 + 255) / 256) as u8));
    s += &format!("t_endl\n        !byte {}\n", list(&|p| end(p.0) as u8));
    s += &format!("t_endh\n        !byte {}\n", list(&|p| (end(p.0) >> 8) as u8));
    if programs.len() > 1 {
        let mut t = vec![vec![13, 32, 32, 158], disk_name(name, 32), vec![5, 13, 13]].concat();
        let mut u = Vec::new();
        for (i, p) in programs.iter().enumerate() {
            let line = [&[13, 32, 32, 0x31 + i as u8, 32, 32][..], &disk_name(&p.0.name, 30), &[13]].concat();
            if t.len() + line.len() < 250 && u.is_empty() { t.extend(line) } else { u.extend(line) }
        }
        let hint = format!("1-{}: SPIEL WAEHLEN / SELECT GAME", programs.len());
        u.extend([vec![13, 13, 32, 32, 154], hint.into_bytes()].concat());
        if u.len() > 254 {
            return Err("Zu viele Programme für ein Modul / too many programs for one cartridge".into());
        }
        for (l, d) in [("text", t), ("text2", u)] {
            s += &format!("{}\n", l);
            for c in d.chunks(16) {
                s += &format!("        !byte {}\n", c.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(","));
            }
            s += "        !byte 0\n";
        }
    }
    let mut b = asm::assemble(&s, &|_| None)?.single()?.1;
    if b.len() > 0x2000 {
        return Err("Boot-Bank zu lang".into());
    }
    b.resize(0x2000, 0xff);
    Ok(b)
}

/// `levels`: banks that come right after the first one.
pub fn cartridge(name: &str, programs: &[CartProgram], levels: &[u8]) -> Result<Vec<u8>, String> {
    if programs.len() > 9 {
        return Err("Höchstens 9 Programme passen in ein Modul-Menü / a cartridge menu can hold 9 programs".into());
    }
    let mut rom = levels.to_vec();
    let mut list = Vec::new();
    for p in programs {
        if p.prg.len() < 3 || p.prg[..2] != [1, 8] {
            return Err("Nur Programme, die mit RUN starten, passen in ein Modul / only programs that start with RUN fit into a cartridge".into());
        }
        list.push((p, 1 + rom.len() / 0x2000));
        rom.extend(&p.prg[2..]);
        rom.resize((rom.len() + 0x1fff) & !0x1fff, 0xff);
    }
    let banks = 1 + rom.len() / 0x2000;
    if banks > MAX_BANKS {
        return Err("Zu viele Daten für ein Modul / too much data for one cartridge".into());
    }
    let mut data = boot(name, &list)?;
    data.extend(rom);
    let mut out = b"C64 CARTRIDGE   ".to_vec();
    out.extend(0x40u32.to_be_bytes());
    out.extend([1, 0, 0, 19, 0, 1, 0, 0, 0, 0, 0, 0]);
    let mut n = disk_name(name, 31);
    n.resize(32, 0);
    out.extend(n);
    for (i, b) in data.chunks(0x2000).enumerate() {
        out.extend(b"CHIP");
        out.extend(0x2010u32.to_be_bytes());
        out.extend(0u16.to_be_bytes());
        out.extend((i as u16).to_be_bytes());
        out.extend(0x8000u16.to_be_bytes());
        out.extend(0x2000u16.to_be_bytes());
        out.extend(b);
    }
    Ok(out)
}
