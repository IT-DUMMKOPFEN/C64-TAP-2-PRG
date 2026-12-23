#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use tap2prg_core::{analyze_tapes, cheat, collection, group, Effect, Format, Menu, Mode, Options, Program, Status};
use tauri::{Emitter, State};
use tauri_plugin_dialog::DialogExt;

#[derive(Default)]
struct AppState {
    tapes: Mutex<HashMap<u32, Tape>>,
    /// changes when the list is cleared: running searches stop
    round: Arc<AtomicU32>,
}

#[derive(Default)]
struct Tape {
    programs: Arc<Vec<Program>>,
    /// finished files and their extensions; the last one: all together
    prgs: Vec<(Vec<u8>, &'static str)>,
}

#[derive(Serialize)]
struct FileOut {
    /// all sides of one game
    paths: Vec<String>,
    files: Vec<String>,
    name: String,
}

#[derive(Serialize)]
struct CheatOut {
    kind: &'static str,
    addr: u16,
    start: u8,
    score: u32,
    patches: Vec<(u16, u8)>,
}

/// Cheat menu of one program.
#[derive(Deserialize, Clone)]
struct MenuArgs {
    title: String,
    items: Vec<(String, Vec<(u16, u8)>)>,
}

/// Packer settings from the window.
#[derive(Deserialize)]
struct PackArgs {
    pack: bool,
    mode: String,
    effect: String,
    text: String,
    german: bool,
    /// "prg", "disk", "cart"
    format: String,
    /// all programs of the tape in one file
    together: bool,
    title: String,
    names: Vec<String>,
    /// one entry per program
    menus: Vec<Option<MenuArgs>>,
}

/// Finished PRG of one program with these settings.
#[derive(Serialize, Default)]
struct RenderOut {
    size: usize,
    ext: &'static str,
    packed: bool,
    notes: Vec<String>,
}

#[derive(Serialize)]
struct SegmentOut {
    t0: f64,
    t1: f64,
    kind: &'static str,
}

#[derive(Serialize)]
struct ProgramOut {
    /// name on the tape
    name: String,
    /// suggested file name without extension
    file: String,
    status: &'static str,
    loader: &'static str,
    t0: f64,
    t1: f64,
    size: usize,
    load: u16,
    end: u32,
    entry: Option<u16>,
    areas: Vec<(u32, u32)>,
    ok: bool,
    copy_of: Option<usize>,
    notes: Vec<String>,
    /// levels that the game loads later
    levels: usize,
    levels_disk: bool,
    levels_cart: bool,
}

#[derive(Serialize)]
struct TapeOut {
    size: usize,
    version: u8,
    pulses: usize,
    seconds: f64,
    sides: Vec<f64>,
    segments: Vec<SegmentOut>,
    histogram: Vec<u32>,
    programs: Vec<ProgramOut>,
}

/// Characters that are safe in file names on all three systems.
fn clean(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || " _-.+()".contains(c) { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    s.trim_matches(|c| c == '.' || c == ' ').to_string()
}

/// Tape names are often empty or very short, then the TAP file name is better.
fn suggest(tape_name: &str, stem: &str, only_one: bool, used: &mut Vec<String>) -> String {
    let n = clean(tape_name);
    let base = if only_one || n.chars().filter(|c| c.is_alphanumeric()).count() < 3 { clean(stem) } else { n };
    let base = if base.is_empty() { "program".to_string() } else { base };
    let mut s = base.clone();
    let mut i = 2;
    while used.iter().any(|u| u.eq_ignore_ascii_case(&s)) {
        s = format!("{} {}", base, i);
        i += 1;
    }
    used.push(s.clone());
    s
}

fn is_tap(p: &Path) -> bool {
    p.extension().map_or(false, |e| e.eq_ignore_ascii_case("tap"))
}

fn collect(p: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if out.len() >= 5000 {
        return;
    }
    if p.is_dir() {
        if depth > 12 {
            return;
        }
        let Ok(dir) = std::fs::read_dir(p) else { return };
        // links are not followed, they could lead in circles
        let mut list: Vec<PathBuf> = dir.flatten().filter(|e| e.file_type().map_or(false, |t| !t.is_symlink())).map(|e| e.path()).collect();
        list.sort();
        for e in list {
            collect(&e, depth + 1, out);
        }
    } else if is_tap(p) {
        out.push(p.to_path_buf());
    }
}

/// All tapes in these files and folders (with subfolders).
#[tauri::command]
async fn find_tapes(paths: Vec<String>) -> Vec<FileOut> {
    let mut out = Vec::new();
    for p in &paths {
        collect(Path::new(p), 0, &mut out);
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(p.clone()));
    group::group(&out)
        .into_iter()
        .map(|g| FileOut {
            name: g.name,
            files: g.files.iter().map(|p| p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()).collect(),
            paths: g.files.iter().map(|p| p.to_string_lossy().to_string()).collect(),
        })
        .collect()
}

#[tauri::command]
async fn pick_files(app: tauri::AppHandle) -> Result<Vec<String>, String> {
    let list = app.dialog().file().add_filter("C64 TAP", &["tap", "TAP"]).add_filter("*", &["*"]).blocking_pick_files().unwrap_or_default();
    list.into_iter().map(|p| Ok(p.into_path().map_err(|e| e.to_string())?.to_string_lossy().to_string())).collect()
}

#[tauri::command]
async fn pick_folder(app: tauri::AppHandle) -> Result<Option<String>, String> {
    match app.dialog().file().blocking_pick_folder() {
        Some(p) => Ok(Some(p.into_path().map_err(|e| e.to_string())?.to_string_lossy().to_string())),
        None => Ok(None),
    }
}

/// Forget all tapes.
#[tauri::command]
async fn clear(state: State<'_, AppState>) -> Result<(), String> {
    state.round.fetch_add(1, Ordering::Relaxed);
    state.tapes.lock().unwrap().clear();
    Ok(())
}

/// Let the built-in C64 play one program and look for cheats.
#[tauri::command]
async fn find_cheats(app: tauri::AppHandle, state: State<'_, AppState>, id: u32, index: usize) -> Result<Vec<CheatOut>, String> {
    let programs = state.tapes.lock().unwrap().get(&id).map(|t| t.programs.clone()).ok_or("?")?;
    let (round, start) = (state.round.clone(), state.round.load(Ordering::Relaxed));
    let list = tauri::async_runtime::spawn_blocking(move || {
        let Some(p) = programs.get(index) else { return vec![] };
        cheat::search(
            &p.source,
            &|x| {
                let _ = app.emit("progress", x);
            },
            &|| round.load(Ordering::Relaxed) != start,
        )
    })
    .await
    .map_err(|_| "Interner Fehler bei der Cheat-Suche / internal error in the cheat search".to_string())?;
    Ok(list
        .into_iter()
        .map(|c| CheatOut {
            kind: match c.kind {
                cheat::Kind::Lives => "lives",
                cheat::Kind::Time => "time",
                cheat::Kind::Collision => "collision",
                cheat::Kind::Counter => "counter",
            },
            addr: c.addr,
            start: c.start,
            score: c.score,
            patches: c.patches,
        })
        .collect())
}

#[tauri::command]
async fn open_tap(app: tauri::AppHandle, state: State<'_, AppState>, id: u32, name: String, paths: Vec<String>) -> Result<TapeOut, String> {
    let mut bytes = Vec::new();
    for p in &paths {
        bytes.push(std::fs::read(p).map_err(|e| format!("Datei kann nicht gelesen werden / cannot read file ({})", e))?);
    }
    let size = bytes.iter().map(|b| b.len()).sum();
    let handle = app.clone();
    let info = tauri::async_runtime::spawn_blocking(move || {
        let files: Vec<&[u8]> = bytes.iter().map(|b| &b[..]).collect();
        analyze_tapes(&files, &mut |p| {
            let _ = handle.emit("progress", p);
        })
    })
    .await
    .map_err(|_| "Interner Fehler bei der Analyse / internal error while analysing".to_string())??;

    let stem = name;
    let distinct = info.programs.iter().filter(|p| p.copy_of.is_none()).count();
    let mut used = Vec::new();
    let programs = info
        .programs
        .iter()
        .map(|p| {
            let file = if p.copy_of.is_some() { String::new() } else { suggest(&p.name, &stem, distinct == 1, &mut used) };
            let out = ProgramOut {
                file,
                name: p.name.clone(),
                status: match p.status {
                    Status::Plain => "plain",
                    Status::Built => "built",
                    Status::Raw => "raw",
                    Status::Failed => "failed",
                },
                loader: p.loader,
                t0: p.t0,
                t1: p.t1,
                size: p.prg.len(),
                load: p.load,
                end: p.end,
                entry: p.entry,
                areas: p.areas.clone(),
                ok: p.ok,
                copy_of: p.copy_of,
                notes: p.notes.clone(),
                levels: p.levels.as_ref().map_or(0, |l| l.count),
                levels_disk: p.levels.as_ref().map_or(false, |l| l.disk.is_ok()),
                levels_cart: p.levels.as_ref().map_or(false, |l| l.cart.is_ok()),
            };
            out
        })
        .collect();
    state.tapes.lock().unwrap().insert(id, Tape { programs: Arc::new(info.programs), prgs: vec![] });
    Ok(TapeOut {
        size,
        version: info.version,
        pulses: info.pulses,
        seconds: info.seconds,
        sides: info.sides,
        segments: info.segments.into_iter().map(|s| SegmentOut { t0: s.t0, t1: s.t1, kind: s.kind }).collect(),
        histogram: info.histogram,
        programs,
    })
}

/// Build all PRGs with the packer settings.
#[tauri::command]
async fn render(state: State<'_, AppState>, id: u32, args: PackArgs) -> Result<Vec<RenderOut>, String> {
    let o = Options {
        pack: args.pack,
        mode: if args.mode == "fast" { Mode::Fast } else { Mode::Strong },
        effect: match args.effect.as_str() {
            "border" => Effect::Border,
            "text" => Effect::Text,
            "both" => Effect::Both,
            _ => Effect::None,
        },
        text: args.text,
        menu: None,
    };
    let (menus, german, title, names) = (args.menus, args.german, args.title, args.names);
    let format = match args.format.as_str() {
        "disk" => Format::Disk,
        "cart" => Format::Cart,
        _ => Format::Prg,
    };
    let together = args.together && format != Format::Prg;
    let programs = state.tapes.lock().unwrap().get(&id).map(|t| t.programs.clone()).ok_or("?")?;
    let (prgs, out) = tauri::async_runtime::spawn_blocking(move || {
        let mut prgs = Vec::new();
        let mut out = Vec::new();
        let options: Vec<Options> = (0..programs.len())
            .map(|i| {
                let mut o = o.clone();
                if let Some(m) = menus.get(i).cloned().flatten() {
                    o.menu = Some(Menu { title: m.title, german, items: m.items });
                }
                o
            })
            .collect();
        let name = |i: usize| names.get(i).map(|s| s.as_str()).filter(|s| !s.trim().is_empty()).unwrap_or("PROGRAM");
        let mut put = |r: Result<tap2prg_core::Output, String>| match r {
            Ok(r) => {
                out.push(RenderOut { size: r.prg.len(), ext: r.ext, packed: r.packed, notes: r.notes });
                prgs.push((r.prg, r.ext));
            }
            Err(e) => {
                out.push(RenderOut { notes: if e.is_empty() { vec![] } else { vec![format!("error:{}", e)] }, ..Default::default() });
                prgs.push((Vec::new(), ""));
            }
        };
        let good = |p: &Program| p.status != Status::Failed && p.copy_of.is_none();
        for (i, p) in programs.iter().enumerate() {
            put(if !good(p) {
                Err(String::new())
            } else if together {
                p.render(&options[i])
            } else {
                p.render_as(name(i), format, &options[i])
            });
        }
        if together {
            // data without a start cannot be started from a cartridge menu
            let list: Vec<(&Program, &str, &Options)> = programs.iter().enumerate().filter(|(_, p)| good(p) && (format == Format::Disk || p.status != Status::Raw)).map(|(i, p)| (p, name(i), &options[i])).collect();
            put(if list.is_empty() { Err(String::new()) } else { collection(&title, &list, format) });
        }
        (prgs, out)
    })
    .await
    .map_err(|_| "Interner Fehler beim Packen / internal error while packing".to_string())?;
    if let Some(t) = state.tapes.lock().unwrap().get_mut(&id) {
        t.prgs = prgs;
    }
    Ok(out)
}

fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    std::fs::write(path, data).map_err(|e| format!("Speichern fehlgeschlagen / saving failed ({}: {})", path.display(), e))
}

fn prg(state: &AppState, id: u32, index: usize) -> Result<(Vec<u8>, &'static str), String> {
    state.tapes.lock().unwrap().get(&id).and_then(|t| t.prgs.get(index)).filter(|p| !p.0.is_empty()).cloned().ok_or_else(|| "Kein PRG vorhanden / no PRG available".into())
}

#[tauri::command]
async fn save_prg(app: tauri::AppHandle, state: State<'_, AppState>, id: u32, index: usize, name: String) -> Result<Option<String>, String> {
    let (data, ext) = prg(&state, id, index)?;
    let n = clean(&name);
    let n = if n.is_empty() { "program".into() } else { n };
    let Some(p) = app.dialog().file().set_file_name(format!("{}.{}", n, ext)).add_filter(format!("C64 {}", ext.to_uppercase()), &[ext]).blocking_save_file() else {
        return Ok(None);
    };
    let mut path: PathBuf = p.into_path().map_err(|e| e.to_string())?;
    if !path.extension().map_or(false, |e| e.eq_ignore_ascii_case(ext)) {
        let mut s = path.into_os_string();
        s.push(".");
        s.push(ext);
        path = s.into();
    }
    write(&path, &data)?;
    Ok(Some(path.to_string_lossy().to_string()))
}

/// Save programs of one tape into a folder. Existing files are never replaced.
#[tauri::command]
async fn save_to(state: State<'_, AppState>, dir: String, id: u32, items: Vec<(usize, String)>) -> Result<usize, String> {
    let dir = PathBuf::from(dir);
    for (index, name) in &items {
        let (data, ext) = prg(&state, id, *index)?;
        let n = clean(name);
        let n = if n.is_empty() { "program".into() } else { n };
        let mut path = dir.join(format!("{}.{}", n, ext));
        let mut i = 2;
        while path.exists() {
            path = dir.join(format!("{} {}.{}", n, i, ext));
            i += 1;
        }
        write(&path, &data)?;
    }
    Ok(items.len())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![find_tapes, pick_files, pick_folder, clear, open_tap, find_cheats, render, save_prg, save_to])
        .run(tauri::generate_context!())
        .expect("error while running C64-TAP-2-PRG");
}
