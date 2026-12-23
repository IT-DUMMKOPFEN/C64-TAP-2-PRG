//! Tests with home-made tapes (no commercial software in this repository).

use c64pack_core::asm;
use tap2prg_core::machine::Machine;
use tap2prg_core::tap::{self, Tap};
use tap2prg_core::{analyze, Status};

const S: u8 = 0x30;
const M: u8 = 0x42;
const L: u8 = 0x56;

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn pause(&mut self, cycles: u32) {
        self.0.push(0);
        self.0.extend(&cycles.to_le_bytes()[..3]);
    }
    fn kernal_byte(&mut self, b: u8) {
        self.0.extend([L, M]);
        let mut par = 1;
        for k in 0..8 {
            let bit = b >> k & 1;
            par ^= bit;
            self.0.extend(if bit == 1 { [M, S] } else { [S, M] });
        }
        self.0.extend(if par == 1 { [M, S] } else { [S, M] });
    }
    /// One KERNAL block with repeat. `damage`: byte that is broken in the
    /// first copy.
    fn block(&mut self, d: &[u8], leader: usize, damage: Option<usize>) {
        let sum = d.iter().fold(0, |a, b| a ^ b);
        for rep in 0..2u8 {
            self.0.extend(std::iter::repeat(S).take(if rep == 0 { leader } else { 79 }));
            for k in 0..9 {
                self.kernal_byte((if rep == 0 { 0x89 } else { 0x09 }) - k);
            }
            for (i, b) in d.iter().enumerate() {
                let at = self.0.len();
                self.kernal_byte(*b);
                if rep == 0 && damage == Some(i) {
                    self.0[at + 6] = S;
                    self.0[at + 7] = S;
                }
            }
            self.kernal_byte(sum);
            self.0.extend([L, S]);
        }
        self.0.extend(std::iter::repeat(S).take(78));
    }
    fn header(&mut self, kind: u8, s: u16, e: u16, name: &str, rest: &[u8]) {
        let mut h = vec![0x20; 192];
        h[0] = kind;
        h[1..3].copy_from_slice(&s.to_le_bytes());
        h[3..5].copy_from_slice(&e.to_le_bytes());
        h[5..5 + name.len()].copy_from_slice(name.as_bytes());
        h[21..21 + rest.len()].copy_from_slice(rest);
        self.block(&h, 2000, None);
        self.pause(300_000);
    }
    fn file(&mut self, kind: u8, s: u16, name: &str, d: &[u8], damage: Option<usize>) {
        self.header(kind, s, s + d.len() as u16, name, &[]);
        self.block(d, 1500, damage);
        self.pause(1_000_000);
    }
    /// Turbo bytes: short = 0, long = 1, highest bit first.
    fn turbo(&mut self, d: &[u8]) {
        for b in d {
            for k in (0..8).rev() {
                self.0.push(if b >> k & 1 == 1 { 0x28 } else { 0x1a });
            }
        }
    }
    fn tap(&self) -> Vec<u8> {
        let mut t = b"C64-TAPE-RAW\x01\0\0\0".to_vec();
        t.extend((self.0.len() as u32).to_le_bytes());
        t.extend(&self.0);
        t
    }
}

fn noise(n: usize, mut r: u32) -> Vec<u8> {
    (0..n)
        .map(|i| {
            r = r.wrapping_mul(1103515245).wrapping_add(12345);
            if i % 5 < 3 { (r >> 16) as u8 } else { (i / 256) as u8 }
        })
        .collect()
}

fn sys_program(n: usize) -> Vec<u8> {
    let mut d = vec![0x0b, 0x08, 0x0a, 0, 0x9e, b'2', b'0', b'6', b'1', 0, 0, 0, 0xee, 0x20, 0xd0, 0x4c, 0x0d, 0x08];
    d.extend(noise(n, 7));
    d
}

#[test]
fn kernal_file_is_copied_bit_by_bit() {
    let d = sys_program(3000);
    let mut w = Writer::default();
    w.file(1, 0x0801, "MY GAME", &d, None);
    let r = analyze(&w.tap(), &mut |_| {}).unwrap();
    assert_eq!(r.programs.len(), 1);
    let p = &r.programs[0];
    assert_eq!((p.status, p.name.as_str(), p.ok), (Status::Plain, "MY GAME", true));
    assert_eq!(p.prg[..2], [1, 8]);
    assert_eq!(p.prg[2..], d[..]);
}

#[test]
fn damaged_byte_comes_from_the_repeat() {
    let d = sys_program(500);
    let mut w = Writer::default();
    w.file(1, 0x0801, "SCRATCH", &d, Some(100));
    let r = analyze(&w.tap(), &mut |_| {}).unwrap();
    assert!(r.programs[0].ok);
    assert_eq!(r.programs[0].prg[2..], d[..]);
}

#[test]
fn machine_code_without_autostart_and_second_copy() {
    let d = noise(700, 3);
    let mut w = Writer::default();
    w.file(3, 0xc000, "TOOL", &d, None);
    w.file(3, 0xc000, "TOOL", &d, None);
    let r = analyze(&w.tap(), &mut |_| {}).unwrap();
    assert_eq!(r.programs.len(), 2);
    assert_eq!(r.programs[0].status, Status::Raw);
    assert_eq!(r.programs[0].prg[2..], d[..]);
    assert_eq!(r.programs[1].copy_of, Some(0));
}

#[test]
fn turbo_tape_file_without_loader() {
    let d = noise(900, 11);
    let mut w = Writer::default();
    let sync = |w: &mut Writer| {
        w.turbo(&[2; 250]);
        w.turbo(&[9, 8, 7, 6, 5, 4, 3, 2, 1]);
    };
    sync(&mut w);
    let mut h = vec![1, 0x01, 0x08, 0x85, 0x0b, 0];
    h.extend(b"TURBO FILE      ");
    h.extend([0x20; 170]);
    w.turbo(&h);
    w.pause(400_000);
    sync(&mut w);
    w.turbo(&[0]);
    w.turbo(&d);
    w.turbo(&[d.iter().fold(0, |a, b| a ^ b)]);
    w.pause(400_000);
    let r = analyze(&w.tap(), &mut |_| {}).unwrap();
    assert_eq!(r.programs.len(), 1);
    assert_eq!((r.programs[0].name.as_str(), r.programs[0].ok), ("TURBO FILE", true));
    assert_eq!(r.programs[0].prg[2..], d[..]);
}

/// Own small turbo loader: starts itself, loads two parts to $4000 and
/// $E000 and jumps to $4000.
#[test]
fn autostart_turbo_loader_becomes_one_prg() {
    // timer A of CIA 2: $01xx = short pulse, $00xx = long pulse
    let mut block = vec![0u8; 0x0304 - 0x02a7];
    let code = asm::assemble(LOADER, &|_| None).unwrap().single().unwrap().1;
    block.fill(0xea);
    let n = block.len();
    block[n - 2..].copy_from_slice(&[0xa7, 0x02]);
    let boot = asm::assemble(
        "* = $02a7\n        lda #$00\n        sta $9d\n        lda #$01\n        tax\n        ldy #$01\n        jsr $ffba\n        lda #$00\n        jsr $ffbd\n        lda #$00\n        jsr $ffd5\n        jmp $c000\n",
        &|_| None,
    )
    .unwrap()
    .single()
    .unwrap()
    .1;
    block[..boot.len()].copy_from_slice(&boot);

    let mut a = noise(0x1000, 5);
    a[..6].copy_from_slice(&[0xee, 0x20, 0xd0, 0x4c, 0x00, 0x40]);
    let b = noise(0x0800, 9);
    let mut w = Writer::default();
    w.file(3, 0x02a7, "TURBOTEST", &block, None);
    w.file(3, 0xc000, "", &code, None);
    for d in [&a, &b] {
        w.turbo(&[2; 300]);
        w.turbo(&[0xaa]);
        w.turbo(d);
        w.turbo(&[2; 4]);
        w.pause(200_000);
    }
    let r = analyze(&w.tap(), &mut |_| {}).unwrap();
    assert_eq!(r.programs.len(), 1);
    let p = &r.programs[0];
    assert_eq!((p.status, p.entry), (Status::Built, Some(0x4000)), "{:?}", p.notes);

    // start the finished PRG
    let t = Tap { version: 1, pulses: vec![1000], time: vec![0, 1000], truncated: false, sides: vec![] };
    let mut m = Machine::new(&t, &[], 0);
    m.ram[0x0801..0x0801 + p.prg.len() - 2].copy_from_slice(&p.prg[2..]);
    m.r.pc = 0x080d;
    while m.r.pc != 0x4000 && m.halt.is_none() && m.cyc < 50_000_000 {
        m.step();
    }
    assert_eq!(m.r.pc, 0x4000);
    assert_eq!(m.ram[0x4000..0x5000], a[..]);
    assert_eq!(m.ram[0xe000..0xe800], b[..]);
    assert_eq!(m.vic[0x20], 6);
}

const LOADER: &str = "* = $c000
        sei
        lda #$05
        sta $01
        lda #$07
        sta $dd04
        lda #$02
        sta $dd05
        lda #$00
        sta $fb
        lda #$40
        sta $fc
        lda #$10
        jsr part
        lda #$e0
        sta $fc
        lda #$08
        jsr part
        lda #$37
        sta $01
        lda #$06
        sta $d020
        jmp $4000
part
        sta $fd
sync
        jsr getbit
        rol $fe
        lda $fe
        cmp #$02
        bne sync
syn2
        jsr byte
        cmp #$02
        beq syn2
        cmp #$aa
        bne sync
        ldy #$00
get
        jsr byte
        sta ($fb),y
        iny
        bne get
        inc $fc
        dec $fd
        bne get
        rts
byte
        lda #$01
        sta $fe
bl
        jsr getbit
        rol $fe
        bcc bl
        lda $fe
        rts
getbit
        lda #$10
bw
        bit $dc0d
        beq bw
        lda $dd05
        ldx #$11
        stx $dd0e
        eor #$01
        lsr
        rts
";

#[test]
fn garbage_is_rejected() {
    assert!(analyze(b"hello", &mut |_| {}).is_err());
    assert!(Tap::parse(&[0; 100]).is_err());
    assert!(tap::kernal_blocks(&[100, 200, 300]).is_empty());
}

/// Broken tapes must never crash the program.
#[test]
fn damaged_tapes_do_not_crash() {
    let mut w = Writer::default();
    w.file(1, 0x0801, "A", &sys_program(300), None);
    w.file(3, 0x02a7, "B", &noise(0x5d, 4), None);
    w.file(3, 0x01f0, "C", &noise(0x20, 6), None);
    let good = w.tap();
    let mut r = 99u32;
    for round in 0..40 {
        let mut t = good.clone();
        for _ in 0..(1 << (round % 8)) {
            r = r.wrapping_mul(1103515245).wrapping_add(12345);
            let i = 20 + (r >> 8) as usize % (t.len() - 20);
            t[i] = (r >> 3) as u8;
        }
        if round % 5 == 0 {
            t.truncate(t.len() / 2);
        }
        let _ = analyze(&t, &mut |_| {});
    }
}

fn run_prg(prg: &[u8], stop: u16) -> Vec<u8> {
    let t = Tap { version: 1, pulses: vec![1000], time: vec![0, 1000], truncated: false, sides: vec![] };
    let mut m = Machine::new(&t, &[], 0);
    m.ram[0x0801..0x0801 + prg.len() - 2].copy_from_slice(&prg[2..]);
    m.r.pc = 0x080d;
    while m.r.pc != stop && m.halt.is_none() && m.cyc < 80_000_000 {
        m.step();
    }
    assert_eq!(m.r.pc, stop);
    assert_eq!(m.vic[0x20] & 15, 14, "border colour restored");
    m.ram.clone()
}

/// A file at $0801 that starts with RUN: all packing choices.
#[test]
fn packing_is_optional() {
    use tap2prg_core::{Effect, Mode, Options};
    let d = sys_program(3000);
    let mut w = Writer::default();
    w.file(1, 0x0801, "MY GAME", &d, None);
    let r = analyze(&w.tap(), &mut |_| {}).unwrap();
    let p = &r.programs[0];
    let mut o = Options { pack: false, ..Default::default() };
    let x = p.render(&o).unwrap();
    assert!(!x.packed);
    assert_eq!(x.prg[2..], d[..]);
    o.pack = true;
    for mode in [Mode::Strong, Mode::Fast] {
        for effect in [Effect::None, Effect::Border, Effect::Text, Effect::Both] {
            o.mode = mode;
            o.effect = effect;
            o.text = "LOADING...".into();
            let x = p.render(&o).unwrap();
            assert!(x.packed);
        }
    }
    o.text.clear();
    assert!(p.render(&o).is_err(), "flashing text needs a text");
}

/// Two blocks loaded by a BASIC loader; the second one uses the screen.
#[test]
fn effects_do_not_damage_the_program() {
    use tap2prg_core::{Effect, Mode, Options};
    let boot = {
        let mut b = asm::assemble("* = $02a7\n        lda #$01\n        tax\n        tay\n        jsr $ffba\n        lda #$00\n        jsr $ffbd\n        lda #$00\n        jsr $ffd5\n        lda #$01\n        tax\n        tay\n        jsr $ffba\n        lda #$00\n        jsr $ffd5\n        jmp $4000\n", &|_| None).unwrap().single().unwrap().1;
        b.resize(0x0304 - 0x02a7, 0xea);
        let n = b.len();
        b[n - 2..].copy_from_slice(&[0xa7, 0x02]);
        b
    };
    let screen = noise(0x0400, 21);
    let mut game = noise(0x2000, 5);
    game[..6].copy_from_slice(&[0xee, 0x20, 0xd0, 0x4c, 0x00, 0x40]);
    let mut w = Writer::default();
    w.file(3, 0x02a7, "BOOT", &boot, None);
    w.file(3, 0x0400, "", &screen, None);
    w.file(3, 0x4000, "", &game, None);
    let r = analyze(&w.tap(), &mut |_| {}).unwrap();
    assert_eq!(r.programs.len(), 1);
    let p = &r.programs[0];
    assert_eq!(p.entry, Some(0x4000));
    let all = [Effect::None, Effect::Border, Effect::Text, Effect::Both];
    for (pack, mode) in [(false, Mode::Strong), (true, Mode::Strong), (true, Mode::Fast)] {
        for effect in all {
            let x = p.render(&Options { pack, mode, effect, text: "IT-DUMMKOPFEN 2026!!".into(), menu: None }).unwrap();
            assert_eq!(x.packed, pack, "{:?}", x.notes);
            let ram = run_prg(&x.prg, 0x4000);
            assert_eq!(ram[0x0400..0x0800], screen[..]);
            assert_eq!(ram[0x4000..0x6000], game[..]);
        }
    }
}

/// Small game: F1 starts, a life is lost every few seconds, 3 lives.
const GAME: &str = "* = $0801
        !byte $0b,$08,$0a,$00,$9e,$32,$30,$36,$31,$00,$00,$00
        lda #$00
        sta $0c01
        sta $0c02
title
        jsr $ffe4
        cmp #$85
        bne title
        lda #$03
        sta $0c00
play
        ldx #$03
        ldy #$00
        lda #$00
        sta $a2
wait
        lda $a2
        bne wait
wai2
        lda $a2
        beq wai2
        dex
        bne wait
        inc $0c01
        dec $0c00
        bne play
        inc $0c02
        jmp title
";

#[test]
fn cheat_search_and_menu() {
    use tap2prg_core::cheat::{search, Kind};
    use tap2prg_core::machine::Key;
    use tap2prg_core::{Menu, Options};
    let d = asm::assemble(GAME, &|_| None).unwrap().single().unwrap().1;
    let mut w = Writer::default();
    w.file(1, 0x0801, "LIVES", &d, None);
    let r = analyze(&w.tap(), &mut |_| {}).unwrap();
    let p = &r.programs[0];
    let list = search(&p.source, &|_| {}, &|| false);
    assert!(!list.is_empty(), "no cheat found");
    assert_eq!((list[0].kind, list[0].addr), (Kind::Lives, 0x0c00));

    // the menu must work with and without packing
    for pack in [false, true] {
        let menu = Menu { title: "Lives".into(), german: true, items: vec![("Unendlich Leben".into(), list[0].patches.clone())] };
        let x = p.render(&Options { pack, menu: Some(menu), ..Default::default() }).unwrap();
        for cheat in [false, true] {
            let t = Tap { version: 1, pulses: vec![1000], time: vec![0, 1000], truncated: false, sides: vec![] };
            let mut m = Machine::new(&t, &[], 0);
            m.ram[0x0801..0x0801 + x.prg.len() - 2].copy_from_slice(&x.prg[2..]);
            m.r.pc = 0x080d;
            m.r.p &= !4;
            let press = |m: &mut Machine, code: u8, ms: u64| {
                m.key = Some(Key { col: 0, row: 4, code });
                m.key_read = false;
                let end = m.cyc + 100_000;
                while m.cyc < end && m.halt.is_none() {
                    m.step();
                }
                m.key = None;
                let end = m.cyc + ms * 985;
                while m.cyc < end && m.halt.is_none() {
                    m.step();
                }
            };
            if cheat {
                press(&mut m, b'1', 300);
            }
            press(&mut m, 133, 3000); // F1: leave the menu
            press(&mut m, 133, 90_000); // F1: start the game
            assert_eq!(m.halt, None);
            assert!(m.ram[0x0c01] >= 3, "game was played");
            assert_eq!(m.ram[0x0c02] > 0, !cheat, "game over only without the cheat (packed {pack})");
        }
        // the same with the joystick: fire = on, up = "start", fire
        let t = Tap { version: 1, pulses: vec![1000], time: vec![0, 1000], truncated: false, sides: vec![] };
        let mut m = Machine::new(&t, &[], 0);
        m.ram[0x0801..0x0801 + x.prg.len() - 2].copy_from_slice(&x.prg[2..]);
        m.r.pc = 0x080d;
        m.r.p &= !4;
        for (joy, ms) in [(0, 300), (16, 100), (0, 100), (1, 100), (0, 100), (16, 100), (0, 3000)] {
            m.joy = joy;
            let end = m.cyc + ms * 985;
            while m.cyc < end && m.halt.is_none() {
                m.step();
            }
        }
        let (at, v) = list[0].patches[0];
        assert_eq!(m.ram[at as usize], v, "cheat switched on with the joystick");
        assert!(m.r.pc >= 0xa000 || (0x080d..0x0900).contains(&m.r.pc), "game runs");
    }
}

/// BASIC program that loads two parts; variables survive each LOAD. Then a
/// second kind: LOAD commands printed on the screen, RETURN from the
/// keyboard buffer.
#[test]
fn basic_loaders_with_several_parts() {
    fn basic(lines: &[(u16, &[u8])]) -> Vec<u8> {
        let mut d: Vec<u8> = vec![];
        for (n, l) in lines {
            let next = 0x0801 + d.len() as u16 + 5 + l.len() as u16;
            d.extend(next.to_le_bytes());
            d.extend(n.to_le_bytes());
            d.extend(*l);
            d.push(0);
        }
        d.extend([0, 0]);
        d
    }
    let part = |seed| noise(0x0800, seed);
    let mut code = part(3);
    // a jump and a small game loop
    code[..6].copy_from_slice(&[0xee, 0x20, 0xd0, 0x4c, 0x00, 0x90]);

    // 10 A=A+1 : 20 IF A=1 THEN LOAD"P1",1,1 : 30 IF A=2 THEN LOAD"P2",1,1 : 40 SYS 9*4096
    let boot = basic(&[
        (10, b"A\xb2A\xaa1"),
        (20, b"\x8b A\xb21 \xa7 \x93\"P1\",1,1"),
        (30, b"\x8b A\xb22 \xa7 \x93\"P2\",1,1"),
        (40, b"\x81 I\xb21 \xa4 20:\x82:\x9e 9\xac4096"),
    ]);
    // print"{clr}{down}{down}{down}load"p1",1,1" ... , 5 RETURNs
    let q = b"\xc7(34)";
    let line = |down: usize, name: &[u8]| {
        let mut l = b"\x99\"".to_vec();
        l.extend(vec![0x11; down]);
        l.extend(b"LOAD\"");
        l.extend(q);
        l.extend(b"\"");
        l.extend(name);
        l.extend(b"\"");
        l.extend(q);
        l.extend(b"\",1,1\"");
        l
    };
    let (a, b) = (line(2, b"P1"), line(5, b"P2"));
    let boot2 = basic(&[
        (10, b"\x99\"\x93\";"),
        (20, &a),
        (30, &b),
        (40, b"\x99\"\x11\x11\x11\x11\x11SYS36864\""),
        (50, b"\x99\"\x13\";:\x97198,3:\x81I\xb2631\xa4 633:\x97I,13:\x82"),
    ]);
    for boot in [boot, boot2] {
        let mut w = Writer::default();
        w.file(1, 0x0801, "BOOT", &boot, None);
        w.file(3, 0x8000, "P1", &part(9), None);
        w.file(3, 0x9000, "P2", &code, None);
        let r = analyze(&w.tap(), &mut |_| {}).unwrap();
        assert_eq!(r.programs.len(), 1, "one program out of three files");
        let p = &r.programs[0];
        assert_eq!((p.status, p.entry), (Status::Built, Some(0x9000)));
        let ram = run_prg(&p.prg, 0x9000);
        assert_eq!(ram[0x8000..0x8800], part(9)[..]);
        assert_eq!(ram[0x9000..0x9800], code[..]);
    }
}

/// Files of a D64 by following the directory and the block chains.
fn read_d64(d: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    assert_eq!(d.len(), 174_848);
    let pos = |t: usize, s: usize| ((1..t).map(|t| match t { 1..=17 => 21, 18..=24 => 19, 25..=30 => 18, _ => 17 }).sum::<usize>() + s) * 256;
    let chain = |mut t: usize, mut s: usize| {
        let mut v = Vec::new();
        while t != 0 {
            let b = &d[pos(t, s)..pos(t, s) + 256];
            (t, s) = (b[0] as usize, b[1] as usize);
            v.extend(if t != 0 { &b[2..] } else { &b[2..=s] });
        }
        v
    };
    let mut files = Vec::new();
    let mut at = (18, 1);
    while at.0 != 0 {
        let b = &d[pos(at.0, at.1)..pos(at.0, at.1) + 256];
        for e in b.chunks(32).filter(|e| e[2] == 0x82) {
            files.push((e[5..21].iter().copied().filter(|c| *c != 0xa0).collect(), chain(e[3] as usize, e[4] as usize)));
        }
        at = (b[0] as usize, b[1] as usize);
    }
    files
}

/// A game with a turbo loader that gets three more levels, the last one from
/// the second side of the tape: everything on disk and cartridge.
#[test]
fn levels_go_to_disk_and_cartridge() {
    use tap2prg_core::{analyze_tapes, collection, Format, Options};
    let mut block = vec![0xeau8; 0x0304 - 0x02a7];
    let n = block.len();
    block[n - 2..].copy_from_slice(&[0xa7, 0x02]);
    let boot = asm::assemble(
        "* = $02a7\n        lda #$00\n        sta $9d\n        lda #$01\n        tax\n        ldy #$01\n        jsr $ffba\n        lda #$00\n        jsr $ffbd\n        lda #$00\n        jsr $ffd5\n        jmp $c000\n",
        &|_| None,
    )
    .unwrap()
    .single()
    .unwrap()
    .1;
    block[..boot.len()].copy_from_slice(&boot);
    // Fire has to be held for a second, so that nobody gets there by chance.
    // $c000 loads the game, $c003 the next level to $6000
    let start = "* = $c000\n        jmp first\n        jmp more\nsetup\n        sei\n        lda #$05\n        sta $01\n        lda #$07\n        sta $dd04\n        lda #$02\n        sta $dd05\n        lda #$00\n        sta $fb\n        rts\nfirst\n        jsr setup\n        lda #$40\n        sta $fc\n        lda #$10\n        jsr part\n        lda #$37\n        sta $01\n        jmp $4000\nmore\n        jsr setup\n        lda #$60\n        sta $fc\n        lda #$20\n        jsr part\n        lda #$37\n        sta $01\n        rts\n        !fill 400, 234\n";
    let code = asm::assemble(&format!("{}{}", start, &LOADER[LOADER.find("part\n        sta $fd").unwrap()..]), &|_| None).unwrap().single().unwrap().1;
    let game = asm::assemble("* = $4000\n        lda #0\n        sta $5000\nwait\n        ldx #0\n        ldy #0\nhold\n        lda $dc00\n        and #$10\n        bne wait\n        inx\n        bne hold\n        iny\n        bne hold\n        jsr $c003\n        inc $5000\n        lda $6000\n        sta $d020\nrel\n        lda $dc00\n        and #$10\n        beq rel\n        jmp wait\n", &|_| None).unwrap().single().unwrap().1;
    let mut a = noise(0x1000, 5);
    a[..game.len()].copy_from_slice(&game);
    let levels: Vec<Vec<u8>> = (0..3).map(|i| noise(0x2000, 100 + i)).collect();
    let mut w = Writer::default();
    w.file(3, 0x02a7, "LEVELTEST", &block, None);
    w.file(3, 0xc000, "", &code, None);
    let mut side2 = Writer::default();
    side2.pause(500_000);
    for (i, d) in [&a, &levels[0], &levels[1], &levels[2]].into_iter().enumerate() {
        let w = if i < 3 { &mut w } else { &mut side2 };
        w.turbo(&[2; 300]);
        w.turbo(&[0xaa]);
        w.turbo(d);
        w.turbo(&[2; 4]);
        w.pause(900_000);
    }
    let r = analyze_tapes(&[&w.tap(), &side2.tap()], &mut |_| {}).unwrap();
    assert_eq!((r.programs.len(), r.sides.len()), (1, 1));
    let p = &r.programs[0];
    let l = p.levels.as_ref().expect("levels found");
    assert_eq!(l.count, 3);
    assert!(l.disk.is_ok() && l.cart.is_ok(), "{:?} {:?}", l.disk.as_ref().err(), l.cart.as_ref().err());

    // cartridge: header and banks
    let x = p.render_as("LEVEL TEST", Format::Cart, &Options::default()).unwrap();
    assert_eq!((x.ext, &x.prg[..16], (x.prg.len() - 64) % 0x2010), ("crt", &b"C64 CARTRIDGE   "[..], 0));

    // play the version on disk
    let o = Options::default();
    let x = collection("LEVEL TEST", &[(p, "LEVEL TEST", &o)], Format::Disk).unwrap();
    assert_eq!(x.ext, "d64");
    let files = read_d64(&x.prg);
    assert_eq!(files.len(), 4);
    assert_eq!(files[0].0, b"LEVEL TEST");
    let t = Tap { version: 1, pulses: vec![1000], time: vec![0, 1000], truncated: false, sides: vec![] };
    let mut m = Machine::new(&t, &[], 0);
    m.ram[0x0801..0x0801 + files[0].1.len() - 2].copy_from_slice(&files[0].1[2..]);
    m.r.pc = 0x080d;
    m.disk = Some(std::sync::Arc::new(files[1..].iter().map(|f| (f.0[0], f.1.clone())).collect()));
    while m.r.pc != 0x4000 && m.halt.is_none() && m.cyc < 80_000_000 {
        m.step();
    }
    assert_eq!(m.r.pc, 0x4000);
    for (i, l) in levels.iter().enumerate() {
        for press in [true, false] {
            m.press = press;
            let end = m.cyc + 20_000_000;
            while m.cyc < end && m.halt.is_none() {
                m.step();
            }
        }
        assert_eq!(m.ram[0x5000], i as u8 + 1);
        assert!(m.ram[0x6000..0x8000] == l[..], "level {}", i + 1);
        assert_eq!(m.vic[0x20] & 15, l[0] & 15);
    }
}

#[test]
fn sides_are_recognized_by_name() {
    use std::path::PathBuf;
    let g = |v: &[&str]| -> Vec<(String, usize)> { tap2prg_core::group::group(&v.iter().map(PathBuf::from).collect::<Vec<_>>()).into_iter().map(|g| (g.name, g.files.len())).collect() };
    let one = |n: &str, k: usize| (n.to_string(), k);
    assert_eq!(g(&["/a/Alien_Storm_Side_1.tap", "/a/Alien_Storm_Side_2.tap", "/a/Turrican.tap"]), [one("Alien Storm", 2), one("Turrican", 1)]);
    assert_eq!(g(&["Don_Quijote_Side_1_-_Part_1.tap", "Don_Quijote_Side_2_-_Part_2.tap"]), [one("Don Quijote", 2)]);
    assert_eq!(g(&["Spiel (Seite A).tap", "Spiel (Seite B).tap"]), [one("Spiel", 2)]);
    assert_eq!(g(&["Game (Tape 2 of 2).tap", "Game (Tape 1 of 2).tap"]).len(), 2 - 1);
    // not enough or not clear
    assert_eq!(g(&["/a/X Side 1.tap", "/b/X Side 2.tap"]).len(), 2);
    assert_eq!(g(&["Friday_the_13th_Part_2.tap", "Friday_the_13th.tap"]).len(), 2);
    assert_eq!(g(&["Side 1.tap", "Side 2.tap"]).len(), 2);
}
