#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tap2prg_core::{analyze, Effect, Mode, Options, Program, Status};
use tauri::{Emitter, State};
use tauri_plugin_dialog::DialogExt;

#[derive(Default)]
struct AppState {
    programs: Mutex<Arc<Vec<Program>>>,
    prgs: Mutex<Vec<Vec<u8>>>,
}

/// Packer settings from the window.
#[derive(Deserialize)]
struct PackArgs {
    pack: bool,
    mode: String,
    effect: String,
    text: String,
}

/// Finished PRG of one program with these settings.
#[derive(Serialize, Default)]
struct RenderOut {
    size: usize,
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
}

#[derive(Serialize)]
struct TapeOut {
    path: String,
    name: String,
    size: usize,
    version: u8,
    pulses: usize,
    seconds: f64,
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

#[tauri::command]
async fn pick_file(app: tauri::AppHandle) -> Result<Option<String>, String> {
    match app.dialog().file().add_filter("C64 TAP", &["tap", "TAP"]).add_filter("*", &["*"]).blocking_pick_file() {
        Some(p) => Ok(Some(p.into_path().map_err(|e| e.to_string())?.to_string_lossy().to_string())),
        None => Ok(None),
    }
}

#[tauri::command]
async fn open_tap(app: tauri::AppHandle, state: State<'_, AppState>, path: String) -> Result<TapeOut, String> {
    let bytes = std::fs::read(&path).map_err(|e| format!("Datei kann nicht gelesen werden / cannot read file ({})", e))?;
    let size = bytes.len();
    let handle = app.clone();
    let info = tauri::async_runtime::spawn_blocking(move || {
        analyze(&bytes, &mut |p| {
            let _ = handle.emit("progress", p);
        })
    })
    .await
    .map_err(|_| "Interner Fehler bei der Analyse / internal error while analysing".to_string())??;

    let file = Path::new(&path);
    let name = file.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let stem = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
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
            };
            out
        })
        .collect();
    state.prgs.lock().unwrap().clear();
    *state.programs.lock().unwrap() = Arc::new(info.programs);
    Ok(TapeOut {
        path,
        name,
        size,
        version: info.version,
        pulses: info.pulses,
        seconds: info.seconds,
        segments: info.segments.into_iter().map(|s| SegmentOut { t0: s.t0, t1: s.t1, kind: s.kind }).collect(),
        histogram: info.histogram,
        programs,
    })
}

/// Build all PRGs with the packer settings.
#[tauri::command]
async fn render(state: State<'_, AppState>, args: PackArgs) -> Result<Vec<RenderOut>, String> {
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
    };
    let programs = state.programs.lock().unwrap().clone();
    let (prgs, out) = tauri::async_runtime::spawn_blocking(move || {
        let mut prgs = Vec::new();
        let mut out = Vec::new();
        for p in programs.iter() {
            if p.status == Status::Failed || p.copy_of.is_some() {
                prgs.push(Vec::new());
                out.push(RenderOut::default());
                continue;
            }
            match p.render(&o) {
                Ok(r) => {
                    out.push(RenderOut { size: r.prg.len(), packed: r.packed, notes: r.notes });
                    prgs.push(r.prg);
                }
                Err(e) => {
                    out.push(RenderOut { notes: vec![format!("error:{}", e)], ..Default::default() });
                    prgs.push(Vec::new());
                }
            }
        }
        (prgs, out)
    })
    .await
    .map_err(|_| "Interner Fehler beim Packen / internal error while packing".to_string())?;
    *state.prgs.lock().unwrap() = prgs;
    Ok(out)
}

fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    std::fs::write(path, data).map_err(|e| format!("Speichern fehlgeschlagen / saving failed ({}: {})", path.display(), e))
}

fn prg(state: &AppState, index: usize) -> Result<Vec<u8>, String> {
    state.prgs.lock().unwrap().get(index).filter(|p| !p.is_empty()).cloned().ok_or_else(|| "Kein PRG vorhanden / no PRG available".into())
}

#[tauri::command]
async fn save_prg(app: tauri::AppHandle, state: State<'_, AppState>, index: usize, name: String) -> Result<Option<String>, String> {
    let data = prg(&state, index)?;
    let n = clean(&name);
    let n = if n.is_empty() { "program".into() } else { n };
    let Some(p) = app.dialog().file().set_file_name(format!("{}.prg", n)).add_filter("C64 PRG", &["prg"]).blocking_save_file() else {
        return Ok(None);
    };
    let mut path: PathBuf = p.into_path().map_err(|e| e.to_string())?;
    if !path.extension().map_or(false, |e| e.eq_ignore_ascii_case("prg")) {
        let mut s = path.into_os_string();
        s.push(".prg");
        path = s.into();
    }
    write(&path, &data)?;
    Ok(Some(path.to_string_lossy().to_string()))
}

/// Save several programs into one folder. Existing files are never replaced.
#[tauri::command]
async fn save_all(app: tauri::AppHandle, state: State<'_, AppState>, items: Vec<(usize, String)>) -> Result<Option<(usize, String)>, String> {
    let Some(dir) = app.dialog().file().blocking_pick_folder() else { return Ok(None) };
    let dir = dir.into_path().map_err(|e| e.to_string())?;
    for (index, name) in &items {
        let data = prg(&state, *index)?;
        let n = clean(name);
        let n = if n.is_empty() { "program".into() } else { n };
        let mut path = dir.join(format!("{}.prg", n));
        let mut i = 2;
        while path.exists() {
            path = dir.join(format!("{} {}.prg", n, i));
            i += 1;
        }
        write(&path, &data)?;
    }
    Ok(Some((items.len(), dir.to_string_lossy().to_string())))
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![pick_file, open_tap, render, save_prg, save_all])
        .run(tauri::generate_context!())
        .expect("error while running C64-TAP-2-PRG");
}
