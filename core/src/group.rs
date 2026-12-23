//! Recognizes the sides or tapes of one game by the file names.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

const WORDS: [&str; 11] = ["side", "seite", "tape", "cassette", "kassette", "cass", "part", "teil", "s", "t", "band"];

fn mark(s: &str) -> Option<u32> {
    match s.as_bytes() {
        [c @ b'1'..=b'9'] => Some((c - b'0') as u32),
        [c @ b'a'..=b'h'] => Some((c - b'a' + 1) as u32),
        _ => None,
    }
}

/// "Alien_Storm_Side_1" -> ("Alien Storm", [1])
fn split(stem: &str) -> (String, Vec<u32>) {
    let words: Vec<&str> = stem.split(|c: char| !(c.is_alphanumeric() || c == '.' || c == '\'' || c == '!' || c == '&' || c == '+')).filter(|w| !w.is_empty()).collect();
    let (mut name, mut marks) = (Vec::new(), Vec::new());
    let mut i = 0;
    while i < words.len() {
        let w = words[i].to_lowercase();
        let next = words.get(i + 1).map(|s| s.to_lowercase());
        let long = w.len() > 1 && WORDS.contains(&w.as_str());
        if let Some(m) = next.as_deref().and_then(mark).filter(|_| long && i > 0) {
            marks.push(m);
            i += 2;
        } else if let Some(m) = (i > 0).then(|| WORDS.iter().filter_map(|p| w.strip_prefix(p)).find_map(mark)).flatten() {
            // Side1, S1, TapeB
            marks.push(m);
            i += 1;
        } else if let (Some(m), Some("of" | "von"), true) = (mark(&w), next.as_deref(), i > 0 && words.get(i + 2).map_or(false, |x| mark(x).is_some())) {
            marks.push(m);
            i += 3;
        } else {
            name.push(words[i]);
            i += 1;
        }
    }
    (name.join(" "), marks)
}

pub struct Group {
    pub name: String,
    pub files: Vec<PathBuf>,
}

/// Files that belong together, in the right order.
pub fn group(files: &[PathBuf]) -> Vec<Group> {
    let stem = |p: &Path| p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut sets: HashMap<(PathBuf, String), Vec<(Vec<u32>, usize)>> = HashMap::new();
    let mut names = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let (n, m) = split(&stem(f));
        if !m.is_empty() && !n.is_empty() {
            sets.entry((f.parent().map(|p| p.to_path_buf()).unwrap_or_default(), n.to_lowercase())).or_default().push((m, i));
        }
        names.push(n);
    }
    let mut owner: Vec<Option<Vec<usize>>> = vec![Some(vec![]); files.len()];
    for v in sets.values_mut() {
        v.sort();
        // two files with the same number: not clear, leave them alone
        if v.len() < 2 || v.len() > 8 || v.windows(2).any(|w| w[0].0 == w[1].0) || v[0].0.iter().any(|m| *m != 1) {
            continue;
        }
        let first = v.iter().map(|x| x.1).min().unwrap();
        for x in v.iter() {
            owner[x.1] = None;
        }
        owner[first] = Some(v.iter().map(|x| x.1).collect());
    }
    let mut out = Vec::new();
    for (i, o) in owner.into_iter().enumerate() {
        match o {
            Some(v) if v.is_empty() => out.push(Group { name: stem(&files[i]), files: vec![files[i].clone()] }),
            Some(v) => out.push(Group { name: names[i].clone(), files: v.iter().map(|k| files[*k].clone()).collect() }),
            None => {}
        }
    }
    out
}
