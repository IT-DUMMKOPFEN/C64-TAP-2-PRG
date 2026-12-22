//! A small two pass 6502 assembler for the ACME subset that the generated
//! decruncher sources use. It lets the app build the decruncher bytes from
//! exactly the same source text that it hands out as `.asm` file.
//!
//! Supported: `label`, `NAME = expr`, `* = expr`, mnemonics with all
//! official addressing modes, `!byte`, `!word`, `!fill n[, v]`,
//! `!binary "file"`, comments with `;`, numbers `$hex %bin dec`,
//! expressions with `+ - < >`.

use crate::cpu::{encode, AmPub as Am};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct Assembled {
    /// (start address, bytes) of every `* =` segment, in source order
    pub segments: Vec<(u16, Vec<u8>)>,
    pub symbols: HashMap<String, i64>,
}

impl Assembled {
    /// All segments must be contiguous; return the single block.
    pub fn single(&self) -> Result<(u16, Vec<u8>), String> {
        let mut it = self.segments.iter().filter(|s| !s.1.is_empty());
        let first = it.next().ok_or("kein Code")?.clone();
        let (start, mut bytes) = first;
        for (a, b) in it {
            if *a as usize != start as usize + bytes.len() {
                return Err("Segmente nicht zusammenhängend".into());
            }
            bytes.extend_from_slice(b);
        }
        Ok((start, bytes))
    }
    pub fn sym(&self, name: &str) -> Result<u16, String> {
        self.symbols.get(name).map(|v| *v as u16).ok_or_else(|| format!("Symbol {} fehlt", name))
    }
}

#[derive(Debug, Clone)]
enum Stmt {
    Label(String),
    Const(String, String),
    Org(String),
    Ins(String, String),
    Byte(Vec<String>),
    Word(Vec<String>),
    Fill(String, String),
    Binary(String),
}

fn split_args(s: &str) -> Vec<String> {
    s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
}

fn parse(src: &str) -> Result<Vec<(usize, Stmt)>, String> {
    let mut out = Vec::new();
    for (ln, raw) in src.lines().enumerate() {
        let ln = ln + 1;
        // strip comment (no ';' inside strings in our sources except in !binary names)
        let mut line = String::new();
        let mut in_str = false;
        for ch in raw.chars() {
            if ch == '"' {
                in_str = !in_str;
            }
            if ch == ';' && !in_str {
                break;
            }
            line.push(ch);
        }
        let line = line.trim_end();
        if line.trim().is_empty() {
            continue;
        }
        let starts_ws = line.starts_with(' ') || line.starts_with('\t');
        let t = line.trim();
        // NAME = expr  or  * = expr
        if let Some(eq) = t.find('=') {
            let (l, r) = t.split_at(eq);
            let l = l.trim();
            let r = r[1..].trim();
            if l == "*" {
                out.push((ln, Stmt::Org(r.to_string())));
                continue;
            }
            if !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !t.starts_with('!') {
                out.push((ln, Stmt::Const(l.to_string(), r.to_string())));
                continue;
            }
        }
        let mut rest = t;
        if !starts_ws && !t.starts_with('!') {
            // label first
            let end = rest.find(|c: char| c.is_whitespace()).unwrap_or(rest.len());
            let name = rest[..end].trim_end_matches(':');
            out.push((ln, Stmt::Label(name.to_string())));
            rest = rest[end..].trim();
            if rest.is_empty() {
                continue;
            }
        }
        let end = rest.find(|c: char| c.is_whitespace()).unwrap_or(rest.len());
        let word = &rest[..end];
        let arg = rest[end..].trim();
        let st = match word.to_ascii_lowercase().as_str() {
            "!byte" | "!by" | "!8" => Stmt::Byte(split_args(arg)),
            "!word" | "!wo" | "!16" => Stmt::Word(split_args(arg)),
            "!fill" | "!fi" => {
                let a = split_args(arg);
                Stmt::Fill(a.first().cloned().ok_or(format!("Zeile {}: !fill ohne Anzahl", ln))?, a.get(1).cloned().unwrap_or_else(|| "0".into()))
            }
            "!binary" | "!bin" | "!bi" => Stmt::Binary(arg.trim_matches('"').to_string()),
            w if w.len() == 3 && w.chars().all(|c| c.is_ascii_alphabetic()) => Stmt::Ins(w.to_ascii_uppercase(), arg.to_string()),
            _ => return Err(format!("Zeile {}: unbekannt: {}", ln, t)),
        };
        out.push((ln, st));
    }
    Ok(out)
}

fn parse_num(s: &str) -> Option<i64> {
    if let Some(h) = s.strip_prefix('$') {
        i64::from_str_radix(h, 16).ok()
    } else if let Some(b) = s.strip_prefix('%') {
        i64::from_str_radix(b, 2).ok()
    } else if s.chars().next().map_or(false, |c| c.is_ascii_digit()) {
        s.parse().ok()
    } else {
        None
    }
}

/// Evaluate: [<|>] term {(+|-) term}. Returns None if a symbol is unknown.
fn eval(e: &str, syms: &HashMap<String, i64>) -> Result<Option<i64>, String> {
    let e = e.trim();
    if let Some(r) = e.strip_prefix('<') {
        return Ok(eval(r, syms)?.map(|v| v & 0xff));
    }
    if let Some(r) = e.strip_prefix('>') {
        return Ok(eval(r, syms)?.map(|v| (v >> 8) & 0xff));
    }
    let mut total = 0i64;
    let mut sign = 1i64;
    let mut cur = String::new();
    let mut unknown = false;
    let mut flush = |cur: &mut String, sign: i64, total: &mut i64| -> Result<(), String> {
        let t = cur.trim();
        if t.is_empty() {
            return Err(format!("Ausdruck fehlerhaft: {}", e));
        }
        if let Some(v) = parse_num(t) {
            *total += sign * v;
        } else if let Some(v) = syms.get(t) {
            *total += sign * v;
        } else if t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            unknown = true;
        } else {
            return Err(format!("Ausdruck fehlerhaft: {}", e));
        }
        cur.clear();
        Ok(())
    };
    for ch in e.chars() {
        if ch == '+' || ch == '-' {
            if cur.trim().is_empty() && ch == '-' && total == 0 {
                sign = -sign;
                continue;
            }
            flush(&mut cur, sign, &mut total)?;
            sign = if ch == '+' { 1 } else { -1 };
        } else {
            cur.push(ch);
        }
    }
    flush(&mut cur, sign, &mut total)?;
    Ok(if unknown { None } else { Some(total) })
}

enum Op {
    None,
    Imm(String),
    Ind(String),
    Izx(String),
    Izy(String),
    Idx(String, char),
    Plain(String),
}

fn parse_operand(s: &str) -> Op {
    let s = s.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("a") {
        return Op::None;
    }
    if let Some(r) = s.strip_prefix('#') {
        return Op::Imm(r.trim().into());
    }
    let lower = s.to_ascii_lowercase().replace(' ', "");
    if lower.starts_with('(') {
        if lower.ends_with("),y") {
            return Op::Izy(s[1..s.rfind(')').unwrap()].trim().into());
        }
        if lower.ends_with(",x)") {
            let inner = &s[1..s.rfind(',').unwrap()];
            return Op::Izx(inner.trim().into());
        }
        if lower.ends_with(')') {
            return Op::Ind(s[1..s.len() - 1].trim().into());
        }
    }
    if lower.ends_with(",x") || lower.ends_with(",y") {
        let c = lower.chars().last().unwrap();
        return Op::Idx(s[..s.rfind(',').unwrap()].trim().into(), c);
    }
    Op::Plain(s.into())
}

fn is_branch(m: &str) -> bool {
    matches!(m, "BCC" | "BCS" | "BEQ" | "BNE" | "BMI" | "BPL" | "BVC" | "BVS")
}

pub fn assemble(src: &str, binaries: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Assembled, String> {
    let stmts = parse(src)?;
    let mut syms: HashMap<String, i64> = HashMap::new();
    // decided operand size per line (true = zero page)
    let mut zp_choice: HashMap<usize, bool> = HashMap::new();
    let mut result = Assembled { segments: Vec::new(), symbols: HashMap::new() };
    for pass in 0..3 {
        let last = pass == 2;
        let mut pc: i64 = 0;
        let mut segs: Vec<(u16, Vec<u8>)> = Vec::new();
        let mut cur: Vec<u8> = Vec::new();
        let mut seg_start: i64 = 0;
        let mut have_org = false;
        macro_rules! need {
            ($e:expr, $ln:expr) => {{
                match eval($e, &syms)? {
                    Some(v) => v,
                    None => {
                        if last {
                            return Err(format!("Zeile {}: unbekanntes Symbol in '{}'", $ln, $e));
                        }
                        0
                    }
                }
            }};
        }
        for (idx, (ln, st)) in stmts.iter().enumerate() {
            let ln = *ln;
            match st {
                Stmt::Label(name) => {
                    if !have_org {
                        return Err(format!("Zeile {}: Label vor '* ='", ln));
                    }
                    if pass > 0 {
                        if let Some(old) = syms.get(name) {
                            if *old != pc && pass == 0 {
                                return Err(format!("Zeile {}: Label {} doppelt", ln, name));
                            }
                        }
                    }
                    syms.insert(name.clone(), pc);
                }
                Stmt::Const(name, e) => {
                    if let Some(v) = eval(e, &syms)? {
                        syms.insert(name.clone(), v);
                    } else if last {
                        return Err(format!("Zeile {}: unbekanntes Symbol in '{}'", ln, e));
                    }
                }
                Stmt::Org(e) => {
                    let v = need!(e, ln);
                    if have_org {
                        segs.push((seg_start as u16, std::mem::take(&mut cur)));
                    }
                    pc = v;
                    seg_start = v;
                    have_org = true;
                }
                Stmt::Byte(args) => {
                    for a in args {
                        let v = need!(a, ln);
                        if last && !(-128..=255).contains(&v) {
                            return Err(format!("Zeile {}: Wert zu groß für !byte", ln));
                        }
                        cur.push(v as u8);
                        pc += 1;
                    }
                }
                Stmt::Word(args) => {
                    for a in args {
                        let v = need!(a, ln);
                        cur.push(v as u8);
                        cur.push((v >> 8) as u8);
                        pc += 2;
                    }
                }
                Stmt::Fill(n, v) => {
                    let n = need!(n, ln);
                    let v = need!(v, ln);
                    for _ in 0..n {
                        cur.push(v as u8);
                    }
                    pc += n;
                }
                Stmt::Binary(name) => {
                    let b = binaries(name).ok_or_else(|| format!("Zeile {}: Datei {} nicht gefunden", ln, name))?;
                    pc += b.len() as i64;
                    cur.extend_from_slice(&b);
                }
                Stmt::Ins(m, arg) => {
                    if !have_org {
                        return Err(format!("Zeile {}: Code vor '* ='", ln));
                    }
                    let op = parse_operand(arg);
                    let enc = |am: Am| encode(m, am);
                    let err = || format!("Zeile {}: Adressierung nicht möglich: {} {}", ln, m, arg);
                    let (code, opbytes): (u8, Vec<u8>) = match op {
                        Op::None => {
                            let am = if matches!(m.as_str(), "ASL" | "LSR" | "ROL" | "ROR") { Am::Acc } else { Am::Imp };
                            (enc(am).ok_or_else(err)?, vec![])
                        }
                        Op::Imm(e) => {
                            let v = need!(&e, ln);
                            if last && !(-128..=255).contains(&v) {
                                return Err(format!("Zeile {}: Wert zu groß: {}", ln, e));
                            }
                            (enc(Am::Imm).ok_or_else(err)?, vec![v as u8])
                        }
                        Op::Izy(e) | Op::Izx(e) => {
                            let am = if matches!(parse_operand(arg), Op::Izy(_)) { Am::Izy } else { Am::Izx };
                            let v = need!(&e, ln);
                            if last && !(0..=255).contains(&v) {
                                return Err(format!("Zeile {}: keine Zeropage-Adresse: {}", ln, e));
                            }
                            (enc(am).ok_or_else(err)?, vec![v as u8])
                        }
                        Op::Ind(e) => {
                            let v = need!(&e, ln);
                            (enc(Am::Ind).ok_or_else(err)?, vec![v as u8, (v >> 8) as u8])
                        }
                        Op::Idx(e, c) => {
                            let known = eval(&e, &syms)?;
                            let (zpm, absm) = if c == 'x' { (Am::Zpx, Am::Abx) } else { (Am::Zpy, Am::Aby) };
                            let zp = *zp_choice.entry(idx).or_insert_with(|| known.map_or(false, |v| (0..256).contains(&v)) && enc(zpm).is_some());
                            let v = need!(&e, ln);
                            if zp {
                                (enc(zpm).ok_or_else(err)?, vec![v as u8])
                            } else {
                                (enc(absm).ok_or_else(err)?, vec![v as u8, (v >> 8) as u8])
                            }
                        }
                        Op::Plain(e) => {
                            if is_branch(m) {
                                let v = need!(&e, ln);
                                let d = v - (pc + 2);
                                if last && !(-128..=127).contains(&d) {
                                    return Err(format!("Zeile {}: Sprung zu weit ({})", ln, e));
                                }
                                (enc(Am::Rel).ok_or_else(err)?, vec![d as u8])
                            } else {
                                let known = eval(&e, &syms)?;
                                let zp = *zp_choice.entry(idx).or_insert_with(|| known.map_or(false, |v| (0..256).contains(&v)) && enc(Am::Zp).is_some());
                                let v = need!(&e, ln);
                                if zp {
                                    (enc(Am::Zp).ok_or_else(err)?, vec![v as u8])
                                } else {
                                    (enc(Am::Abs).ok_or_else(err)?, vec![v as u8, (v >> 8) as u8])
                                }
                            }
                        }
                    };
                    cur.push(code);
                    cur.extend_from_slice(&opbytes);
                    pc += 1 + opbytes.len() as i64;
                }
            }
            if pc > 0x10000 {
                return Err(format!("Zeile {}: über $FFFF hinaus", ln));
            }
        }
        if have_org {
            segs.push((seg_start as u16, cur));
        }
        if last {
            result = Assembled { segments: segs, symbols: syms.clone() };
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn basic() {
        let src = "ZP = $fb\n* = $c000\nstart\n  lda #<data\n  sta ZP\n  lda (ZP),y\n  ldx data,y\n  bne start\n  rol\n  jmp start\ndata !byte 1,2,$ff\n";
        let a = assemble(src, &|_| None).unwrap();
        let (s, b) = a.single().unwrap();
        assert_eq!(s, 0xc000);
        assert_eq!(b, vec![0xa9, 0x0f, 0x85, 0xfb, 0xb1, 0xfb, 0xbe, 0x0f, 0xc0, 0xd0, 0xf5, 0x2a, 0x4c, 0x00, 0xc0, 1, 2, 0xff]);
    }
}
