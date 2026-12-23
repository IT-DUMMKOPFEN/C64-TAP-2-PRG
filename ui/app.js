"use strict";

const T = window.__TAURI__;
const invoke = (cmd, args) => T.core.invoke(cmd, args);
const $ = (id) => document.getElementById(id);

// tapes: { id, path, name, r (result), err, names, out, cheats, dirty, doing }
const state = { lang: "de", tapes: [], cur: 0, round: 0, nextId: 1, working: false, saving: false, status: null,
  opts: { pack: "no", mode: "strong", effect: "none", text: "", cheats: "no", format: "prg", together: "no" } };
try { state.lang = localStorage.getItem("tap2prg.lang") || "de"; } catch (e) { /* no storage */ }
try { Object.assign(state.opts, JSON.parse(localStorage.getItem("tap2prg.opts") || "{}")); } catch (e) { /* no storage */ }

// ------------------------------------------------------------------ texts
function t(key, vars) {
  let s = I18N[state.lang][key] ?? I18N.de[key] ?? key;
  if (vars) for (const k in vars) s = s.replace("{" + k + "}", () => vars[k]);
  return s;
}

/** Messages from Rust are "Deutsch / English (detail)". */
function msg(m) {
  m = String(m);
  const i = m.indexOf(" / ");
  if (i < 0) return m;
  const en = m.slice(i + 3);
  const detail = en.match(/\s\(.*\)$/);
  return state.lang === "de" ? m.slice(0, i) + (detail ? detail[0] : "") : en;
}

function note(n) {
  if (n.startsWith("error:")) return msg(n.slice(6));
  if (n.startsWith("nolevels:")) return t("n_nolevels", { a: n.slice(9) });
  if (n.startsWith("jam:")) return t("n_jam", { a: n.slice(4) });
  return t("n_" + n);
}

const hex4 = (v) => "$" + v.toString(16).toUpperCase().padStart(4, "0");
const num = (n) => n.toLocaleString(state.lang === "de" ? "de-DE" : "en-US");
const clock = (s) => Math.floor(s / 60) + ":" + String(Math.floor(s % 60)).padStart(2, "0");

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

/** key + vars are kept so that the line can be translated later. */
function status(key, vars, cls) {
  state.status = { key, vars, cls };
  const f = $("status");
  f.className = cls || "";
  f.textContent = key === "raw" ? msg(vars) : t(key, vars);
}

function applyLang() {
  document.documentElement.lang = state.lang;
  $("btn-lang").textContent = state.lang === "de" ? "EN" : "DE";
  document.querySelectorAll("[data-i18n]").forEach((e) => { e.textContent = t(e.dataset.i18n); });
  showOptions();
  show();
  if (state.status) status(state.status.key, state.status.vars, state.status.cls);
}

// ------------------------------------------------------------------ tapes
const cur = () => state.tapes[state.cur];

/** programs that can be saved, without backup copies */
function usable(tape) {
  if (!tape || !tape.r) return [];
  return tape.r.programs.map((p, i) => [p, i])
    .filter(([p, i]) => p.size > 0 && p.copy_of === null && (!tape.out[i] || tape.out[i].size > 0));
}

/** programs whose cheats are still unknown */
function toSearch(tape) {
  if (state.opts.cheats !== "yes" || !tape.r) return [];
  return usable(tape).filter(([p, i]) => p.status !== "raw" && !tape.cheats[i]).map(([, i]) => i);
}

const ready = (tape) => tape.err || (tape.r && !tape.dirty && !toSearch(tape).length);
const finished = () => state.tapes.every(ready);

/** new files or folders */
async function open(paths) {
  if (state.saving || !paths || !paths.length) return;
  let files;
  try { files = await invoke("find_tapes", { paths }); } catch (e) { status("raw", e, "err"); return; }
  if (!files.length) { status("not_tap", null, "err"); return; }
  state.round++;
  await invoke("clear");
  state.tapes = files.map((f) => ({ id: state.nextId++, paths: f.paths, files: f.files, name: f.name, allName: f.name, names: [], out: [], cheats: [], dirty: true }));
  state.cur = 0;
  show();
  work();
}

/** the next thing to do; the visible tape comes first */
function next() {
  const list = [cur(), ...state.tapes].filter(Boolean);
  for (const tape of list) {
    if (tape.err) continue;
    if (!tape.r) return () => load(tape);
    if (tape.dirty && !textError() && (tape === cur() || !toSearch(tape).length)) return () => render(tape);
    const i = toSearch(tape)[0];
    if (i !== undefined) return () => search(tape, i);
  }
  return null;
}

async function work() {
  if (state.working) return;
  state.working = true;
  let job;
  while ((job = next())) {
    const round = state.round;
    progress(0);
    await job();
    if (round === state.round) show();
  }
  state.working = false;
  $("busy").classList.add("hidden");
  summary();
  show();
}

function summary() {
  if (!state.tapes.length || textError()) return;
  const n = state.tapes.reduce((a, x) => a + usable(x).length, 0);
  if (state.tapes.length > 1) { status("all_done", { a: state.tapes.length, n }, n ? "ok" : "err"); return; }
  const x = cur();
  if (x.err) status("raw", x.err, "err");
  else if (!x.r.programs.length) status("none", null, "err");
  else if (!n) status("failed_all", null, "err");
  else status("done", { n }, "ok");
}

function progress(x) { $("bar").style.width = Math.round(x * 100) + "%"; }

function busy(tape, what, key, vars) {
  tape.doing = what;
  $("busy-text").textContent = t(key, vars);
  $("busy").classList.remove("hidden");
  if (state.tapes.length > 1) status("working_n", { a: state.tapes.filter(ready).length + 1, b: state.tapes.length });
  else status(what === "work" ? "busy" : "t_cheat");
  showList();
}

async function load(tape) {
  busy(tape, "work", "busy");
  try {
    const r = await invoke("open_tap", { id: tape.id, name: tape.name, paths: tape.paths });
    tape.r = r;
    tape.names = r.programs.map((p) => p.file);
  } catch (e) { tape.err = String(e); }
  tape.doing = null;
}

async function search(tape, i) {
  busy(tape, "cheat", "busy_cheat", { n: tape.names[i] });
  let list = [];
  try { list = await invoke("find_cheats", { id: tape.id, index: i }); } catch (e) { status("raw", e, "err"); }
  tape.cheats[i] = list.map((c) => ({ ...c, on: c.score >= 60 && (c.kind === "lives" || c.kind === "collision"), label: null }));
  tape.dirty = true;
  tape.doing = null;
}

// ------------------------------------------------------------------ packer
const TEXT_OK = /^[A-Za-z0-9 !"#$%&'()*+,\-./:;<=>?@\[\]£ÄÖÜäöü]*$/;

/** problem with the text field or "" */
function textError() {
  const { text, effect } = state.opts;
  if (!TEXT_OK.test(text)) return t("text_bad", { c: [...new Set([...text].filter((c) => !TEXT_OK.test(c)))].join(" ") });
  if ((effect === "text" || effect === "both") && !text.trim()) return t("text_needed");
  return "";
}

/** the packer is used: wanted, or needed because it does not fit otherwise */
const packs = () => state.opts.pack === "yes" || state.tapes.some((x) => x.out.some((o) => o.packed));

const CHOICES = ["format", "together", "pack", "mode", "effect", "cheats"];

/** one file for all programs of this tape */
const together = (tape) => state.opts.format !== "prg" && state.opts.together === "yes" && usable(tape).length > 1;

function showOptions() {
  for (const id of CHOICES) {
    $(id).querySelectorAll("button").forEach((b) => b.classList.toggle("on", b.dataset.v === state.opts[id]));
  }
  $("format-hint").textContent = t("format_" + state.opts.format + "_hint");
  $("together-row").classList.toggle("hidden", state.opts.format === "prg" || !state.tapes.some((x) => usable(x).length > 1));
  $("pack-hint").textContent = t("pack_" + state.opts.pack);
  $("cheats-hint").textContent = t("cheats_" + state.opts.cheats);
  $("mode-hint").textContent = t("mode_" + state.opts.mode + "_hint");
  if ($("text").value !== state.opts.text) $("text").value = state.opts.text;
  $("text").placeholder = t("text_placeholder");
  $("text-count").textContent = `${state.opts.text.length}/20`;
  const err = textError();
  $("text-error").textContent = err;
  $("text").classList.toggle("bad", err !== "");
  $("pack-opts").classList.toggle("hidden", !packs());
}

const label = (c) => c.label ?? t("c_" + c.kind, { a: hex4(c.addr) });

function menuOf(tape, i) {
  if (state.opts.cheats !== "yes") return null;
  const items = (tape.cheats[i] || []).filter((c) => c.on).map((c) => [label(c), c.patches]);
  return items.length ? { title: tape.names[i], items } : null;
}

/** build the PRGs of one tape with the current settings */
async function render(tape) {
  const o = state.opts;
  tape.dirty = false;
  if (!usable(tape).length) return;
  try {
    tape.out = await invoke("render", { id: tape.id, args: {
      pack: o.pack === "yes", mode: o.mode, effect: o.effect, text: o.text.trimEnd(),
      format: o.format, together: together(tape), title: tape.allName, names: tape.names,
      german: state.lang === "de", menus: tape.r.programs.map((p, i) => menuOf(tape, i)),
    } });
  } catch (e) { status("raw", e, "err"); }
  showOptions();
}

let timer = 0;
/** settings changed: all tapes, or one program changed: only this tape */
function changed(delay, only) {
  try { localStorage.setItem("tap2prg.opts", JSON.stringify(state.opts)); } catch (e) { /* no storage */ }
  for (const x of only ? [only] : state.tapes) x.dirty = true;
  showOptions();
  buttons();
  clearTimeout(timer);
  timer = setTimeout(work, delay);
}

/** saving is only possible when the PRGs match the settings */
function buttons() {
  const c = cur();
  document.querySelectorAll("#list button.save").forEach((b) => { b.disabled = !c || c.dirty || state.saving || !!textError(); });
  $("btn-all").disabled = !finished() || state.saving || !!textError();
  $("btn-open").disabled = $("btn-folder").disabled = state.saving;
}

// ------------------------------------------------------------------ view
function showList() {
  const many = state.tapes.length > 1;
  $("tapes").classList.toggle("hidden", !many);
  if (!many) return;
  $("tapes-count").textContent = t("tapes_count", { a: state.tapes.filter(ready).length, b: state.tapes.length });
  const box = $("tape-list");
  const top = box.scrollTop;
  box.replaceChildren(...state.tapes.map((x, k) => {
    const row = el("div", "tape-row" + (k === state.cur ? " on" : ""));
    const n = usable(x).length;
    const good = x.r && n > 0;
    let what;
    if (x.doing) what = t("t_" + x.doing);
    else if (x.err || (x.r && !n)) what = t("t_failed");
    else if (!x.r) what = t("t_wait");
    else {
      what = t("t_programs", { n });
      const c = x.cheats.reduce((a, l) => a + (l || []).filter((y) => y.on).length, 0);
      if (state.opts.cheats === "yes") what += toSearch(x).length ? " · " + t("t_wait") : " · " + t("t_cheats", { n: c });
    }
    const bad = x.err || (x.r && !n);
    row.append(el("span", "st " + (bad ? "err" : ready(x) && good ? "ok" : ""), bad ? "✗" : x.doing ? "▶" : ready(x) ? "✓" : "·"),
      el("span", "name", x.name), el("span", "what", what));
    row.addEventListener("click", () => { state.cur = k; show(); });
    return row;
  }));
  box.scrollTop = top;
}

/** build the view again without moving the scroll position */
function show() {
  const main = document.querySelector("main");
  const top = main.scrollTop;
  build();
  main.scrollTop = top;
}

function build() {
  showList();
  const tape = cur();
  const r = tape && tape.r;
  const info = $("file-info");
  info.classList.toggle("hidden", !tape);
  $("drop").classList.toggle("compact", !!tape);
  if (tape) {
    info.replaceChildren(el("div", "name", tape.name));
    if (r) {
      for (const [k, v] of [["f_length", clock(r.seconds)], ["f_size", num(r.size) + " " + t("bytes")], ["f_pulses", num(r.pulses)], ["f_version", r.version]]) {
        info.append(el("div", "k", t(k)), el("div", "", v));
      }
    }
    if (tape.files.length > 1) info.append(el("div", "k", t("f_sides", { n: tape.files.length })), el("div", "", tape.files.join("\n")));
    if (tape.err) info.append(el("div", "note", msg(tape.err)));
  }
  $("tape").classList.toggle("hidden", !r);
  $("programs").classList.toggle("hidden", !r);
  $("options").classList.toggle("hidden", !state.tapes.length);
  if (!r) { buttons(); return; }

  const map = $("map");
  map.replaceChildren();
  const put = (e, a, b) => {
    e.style.left = (a / r.seconds) * 100 + "%";
    e.style.width = ((b - a) / r.seconds) * 100 + "%";
    map.append(e);
  };
  for (const s of r.segments) if (s.kind !== "pause") put(el("div", "seg " + s.kind), s.t0, s.t1);
  r.programs.forEach((p, i) => put(el("div", "prog" + (p.copy_of !== null ? " copy" : p.size ? "" : " failed"), i + 1), p.t0, p.t1));
  for (const s of r.sides) put(el("div", "side"), s, s);
  $("tape-end").textContent = clock(r.seconds);

  // keep the cursor when the list is built again while typing
  const act = document.activeElement;
  const keep = act && act.dataset && act.dataset.k && $("list").contains(act) ? [act.dataset.k, act.value, act.selectionStart, act.selectionEnd] : null;
  const list = $("list");
  list.replaceChildren();
  if (together(tape)) list.append(allCard(tape));
  r.programs.forEach((p, i) => list.append(card(tape, p, i)));
  if (keep) {
    const e = list.querySelector(`[data-k="${keep[0]}"]`);
    if (e) { e.value = keep[1]; e.focus(); e.setSelectionRange(keep[2], keep[3]); }
  }
  if (!r.programs.length) list.append(el("div", "empty", t("none_hint")));
  $("btn-all").classList.toggle("hidden", state.tapes.length < 2 && usable(tape).length < 2);
  buttons();
}

function textInput(cls, key, value, max, change) {
  const e = el("input", cls);
  e.dataset.k = key;
  e.value = value;
  e.maxLength = max;
  e.spellcheck = false;
  if (change) e.addEventListener("input", () => change(e.value));
  return e;
}

/** the disk or cartridge with everything */
function allCard(tape) {
  const i = tape.r.programs.length;
  const o = tape.out[i];
  const c = el("div", "card all");
  c.append(el("div", "no", "★"));
  const body = el("div", "body");
  const row = el("div", "row");
  row.append(textInput("", `all${tape.id}`, tape.allName, 60, (v) => { tape.allName = v; changed(600, tape); }), el("span", "", o && o.ext ? "." + o.ext : ""));
  row.append(el("span", "badge built", t("all_" + state.opts.format)));
  body.append(row, el("div", "facts", `${t("t_programs", { n: usable(tape).length })}  ·  ${o && o.size ? num(o.size) + " " + t("bytes") : "…"}`));
  if (o) o.notes.filter((n) => n.startsWith("error:") || n.startsWith("nolevels")).forEach((n) => body.append(el("div", "note", "⚠ " + note(n))));
  c.append(body);
  if (o && o.size) {
    const b = el("button", "primary save", t("save"));
    b.addEventListener("click", () => save(tape, i));
    c.append(b);
  }
  return c;
}

/** [number, name] of everything that can be saved */
function files(tape) {
  if (!together(tape)) return usable(tape).map(([, i]) => [i, tape.names[i]]);
  const i = tape.r.programs.length;
  return tape.out[i] && tape.out[i].size ? [[i, tape.allName]] : [];
}

function card(tape, p, i) {
  const c = el("div", "card");
  c.append(el("div", "no", i + 1));
  const body = el("div", "body");
  c.append(body);
  if (p.copy_of !== null) {
    c.classList.add("copy");
    body.append(el("div", "", t("copy", { n: p.copy_of + 1 })));
    return c;
  }
  const o = tape.out[i];
  const row = el("div", "row");
  if (p.size) {
    row.append(textInput("", `n${tape.id}-${i}`, tape.names[i], 60, (v) => {
      tape.names[i] = v;
      // the name is the title of the menu and stands in the directory
      if (menuOf(tape, i) || state.opts.format !== "prg") changed(600, tape);
    }), el("span", "", together(tape) ? "" : "." + ((o && o.ext) || "prg")));
  } else {
    row.append(el("b", "", p.name || "?"));
  }
  const st = p.status === "plain" && o && (o.packed || menuOf(tape, i)) ? "built" : p.status;
  row.append(el("span", "badge " + st, t("st_" + st)));
  if (o && o.size) row.append(el("span", "badge" + (o.packed ? " info" : ""), t(o.packed ? "packed" : "unpacked")));
  body.append(row);
  const facts = [t("ld_" + p.loader), clock(p.t0) + "–" + clock(p.t1)];
  if (p.name) facts.unshift(t("tape_name") + ": " + p.name);
  body.append(el("div", "facts", facts.join("  ·  ")));
  if (p.size) {
    const mem = p.areas.map(([a, b]) => hex4(a) + "–" + hex4(b - 1)).join(", ");
    const start = p.entry !== null ? hex4(p.entry) : p.status === "raw" ? "?" : t("run");
    body.append(el("div", "facts", `${o && o.size ? num(o.size) + " " + t("bytes") : "…"}  ·  ${t("memory")} ${mem}  ·  ${t("start")} ${start}`));
  }
  if (p.levels) {
    const f = state.opts.format;
    const where = [p.levels_disk && "D64", p.levels_cart && "CRT"].filter(Boolean).join(t("or"));
    const inside = f === "disk" ? p.levels_disk : f === "cart" && p.levels_cart;
    if (inside) body.append(el("div", "note good", "✓ " + t("lv_in", { n: p.levels })));
    else if (where) body.append(el("div", "note", "⚠ " + t("lv_choose", { n: p.levels, f: where })));
    else body.append(el("div", "note", "⚠ " + t("n_multiload")));
  }
  p.notes.forEach((n) => body.append(el("div", "note", "⚠ " + note(n))));
  if (o) {
    const soft = ["mustpack", "packstart", "usestrong", "usefast", "notext"];
    o.notes.filter((n) => !n.startsWith("nolevels")).forEach((n) => body.append(soft.includes(n) ? el("div", "note info", "ⓘ " + note(n)) : el("div", "note", "⚠ " + note(n))));
  }
  if (p.size && state.opts.cheats === "yes") body.append(cheatBox(tape, p, i));
  if (p.size && !together(tape) && (!o || o.size)) {
    const b = el("button", "primary save", t("save"));
    b.addEventListener("click", () => save(tape, i));
    c.append(b);
  }
  return c;
}

// ------------------------------------------------------------------ cheats
const number = (s) => {
  s = s.trim();
  if (/^\$[0-9a-f]{1,4}$/i.test(s)) return parseInt(s.slice(1), 16);
  return /^\d{1,5}$/.test(s) ? parseInt(s, 10) : NaN;
};

/** "POKE 3488,165:POKE 3489,0" -> [[3488,165],[3489,0]] or null */
function parsePoke(text) {
  const out = [];
  for (const part of text.split(":")) {
    const p = part.replace(/^\s*poke\s*/i, "").split(",");
    if (p.length !== 2) return null;
    const [a, v] = p.map(number);
    if (!(a >= 2 && a <= 0xffff && v >= 0 && v <= 255)) return null;
    out.push([a, v]);
  }
  return out;
}

function cheatBox(tape, p, i) {
  const box = el("div", "cheats");
  if (p.status === "raw") { box.append(el("div", "note info", t("c_raw"))); return box; }
  const list = tape.cheats[i];
  if (!list) { box.append(el("div", "note info", tape.doing === "cheat" ? t("t_cheat") : t("c_wait"))); return box; }
  if (!list.length) box.append(el("div", "note info", t("c_none")));
  list.forEach((c, k) => {
    const line = el("div", "line");
    const on = el("input");
    on.type = "checkbox";
    on.checked = c.on;
    on.addEventListener("change", () => {
      if (on.checked && list.filter((x) => x.on).length >= 9) { on.checked = false; status("c_max", null, "err"); return; }
      c.on = on.checked;
      changed(0, tape);
    });
    line.append(on, textInput("label", `c${tape.id}-${i}-${k}`, label(c), 26, (v) => { c.label = v; changed(600, tape); }));
    if (c.kind === "own") line.append(el("span", "facts", c.patches.map(([a, v]) => `${hex4(a)},${v}`).join(" : ")));
    else if (c.kind === "collision") line.append(el("span", "facts maybe", t("c_hit")));
    else {
      const sure = c.kind === "lives" && c.score >= 60;
      line.append(el("span", "facts " + (sure ? "sure" : "maybe"), t(sure ? "c_sure" : "c_maybe", { a: hex4(c.addr), s: c.start })));
    }
    box.append(line);
  });
  const line = el("div", "line");
  const poke = textInput("poke", `p${tape.id}-${i}`, "", 80);
  poke.placeholder = "POKE 3488,165";
  const add = el("button", "", t("c_add"));
  const go = () => {
    const patches = parsePoke(poke.value);
    if (!patches) { status("c_poke_bad", null, "err"); return; }
    if (list.filter((x) => x.on).length >= 9) { status("c_max", null, "err"); return; }
    list.push({ kind: "own", addr: patches[0][0], start: 0, score: 0, patches, on: true, label: "POKE " + patches[0].join(",") });
    poke.value = "";
    changed(0, tape);
    show();
  };
  add.addEventListener("click", go);
  poke.addEventListener("keydown", (e) => { if (e.key === "Enter") go(); });
  line.append(el("span", "hint", t("c_own")), poke, add, el("span", "hint", t("c_poke_hint")));
  box.append(line);
  return box;
}

// ------------------------------------------------------------------ save
async function save(tape, i) {
  try {
    const p = await invoke("save_prg", { id: tape.id, index: i, name: i < tape.names.length ? tape.names[i] : tape.allName });
    if (p) status("saved", { p }, "ok");
  } catch (e) { status("raw", e, "err"); }
}

async function saveAll() {
  let dir;
  try { dir = await invoke("pick_folder"); } catch (e) { status("raw", e, "err"); return; }
  if (!dir) return;
  state.saving = true;
  buttons();
  let n = 0;
  try {
    for (const x of state.tapes) {
      const items = files(x);
      if (items.length) n += await invoke("save_to", { dir, id: x.id, items });
    }
    status("saved_all", { n, p: dir }, "ok");
  } catch (e) { status("raw", e, "err"); }
  state.saving = false;
  buttons();
}

// ------------------------------------------------------------------ events
function modal(key) {
  $("modal-body").innerHTML = t(key);
  $("modal").classList.remove("hidden");
}
const closeModal = () => $("modal").classList.add("hidden");

$("btn-lang").addEventListener("click", () => {
  state.lang = state.lang === "de" ? "en" : "de";
  try { localStorage.setItem("tap2prg.lang", state.lang); } catch (e) { /* no storage */ }
  applyLang();
  // the menu in the PRG has the same language
  if (state.tapes.length && state.opts.cheats === "yes") changed(0);
});
$("btn-help").addEventListener("click", () => modal("help_html"));
$("btn-info").addEventListener("click", () => modal("info_html"));
$("modal-close").addEventListener("click", closeModal);
$("modal").addEventListener("click", (e) => { if (e.target === $("modal")) closeModal(); });
document.addEventListener("keydown", (e) => { if (e.key === "Escape") closeModal(); });
$("btn-all").addEventListener("click", saveAll);
for (const id of CHOICES) {
  $(id).addEventListener("click", (e) => {
    const v = e.target.dataset.v;
    if (v && v !== state.opts[id]) { state.opts[id] = v; changed(0); show(); }
  });
}
$("text").addEventListener("input", () => { state.opts.text = $("text").value; changed(400); });
$("btn-open").addEventListener("click", async () => {
  try { open(await invoke("pick_files")); } catch (e) { status("raw", e, "err"); }
});
$("btn-folder").addEventListener("click", async () => {
  try { const d = await invoke("pick_folder"); if (d) open([d]); } catch (e) { status("raw", e, "err"); }
});

T.event.listen("progress", (e) => progress(e.payload));
T.event.listen("tauri://drag-enter", () => $("drop").classList.add("over"));
T.event.listen("tauri://drag-leave", () => $("drop").classList.remove("over"));
T.event.listen("tauri://drag-drop", (e) => {
  $("drop").classList.remove("over");
  open(e.payload.paths);
});

applyLang();
status("ready");
