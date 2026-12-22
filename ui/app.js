"use strict";

const T = window.__TAURI__;
const invoke = (cmd, args) => T.core.invoke(cmd, args);
const $ = (id) => document.getElementById(id);

const state = { lang: "de", tape: null, names: [], busy: false, status: null, out: [], job: 0,
  opts: { pack: "no", mode: "strong", effect: "none", text: "" } };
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
  if (state.tape) show();
  if (state.status) status(state.status.key, state.status.vars, state.status.cls);
}

// ------------------------------------------------------------------ tape
async function open(path) {
  if (state.busy) return;
  if (!/\.tap$/i.test(path)) { status("not_tap", null, "err"); return; }
  state.busy = true;
  state.tape = null;
  $("btn-open").disabled = true;
  ["tape", "options", "programs", "file-info"].forEach((i) => $(i).classList.add("hidden"));
  $("bar").style.width = "0";
  $("busy").classList.remove("hidden");
  status("busy");
  try {
    const r = await invoke("open_tap", { path });
    state.tape = r;
    state.names = r.programs.map((p) => p.file);
    state.out = [];
    show();
    const good = usable().length;
    if (good) await render();
    if (!r.programs.length) status("none", null, "err");
    else if (!good) status("failed_all", null, "err");
    else status("done", { n: good }, "ok");
  } catch (e) {
    status("raw", e, "err");
  }
  state.busy = false;
  $("btn-open").disabled = false;
  $("busy").classList.add("hidden");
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
const packs = () => state.opts.pack === "yes" || state.out.some((o) => o.packed);

function showOptions() {
  for (const id of ["pack", "mode", "effect"]) {
    $(id).querySelectorAll("button").forEach((b) => b.classList.toggle("on", b.dataset.v === state.opts[id]));
  }
  $("pack-hint").textContent = t("pack_" + state.opts.pack);
  $("mode-hint").textContent = t("mode_" + state.opts.mode + "_hint");
  if ($("text").value !== state.opts.text) $("text").value = state.opts.text;
  $("text").placeholder = t("text_placeholder");
  $("text-count").textContent = `${state.opts.text.length}/20`;
  const err = textError();
  $("text-error").textContent = err;
  $("text").classList.toggle("bad", err !== "");
  $("pack-opts").classList.toggle("hidden", !packs());
}

/** build the PRGs with the current settings; only the newest job counts */
async function render() {
  if (!state.tape) return;
  const job = ++state.job;
  const o = state.opts;
  if (textError()) { state.ready = false; buttons(); return; }
  state.ready = false;
  buttons();
  try {
    const out = await invoke("render", { args: { pack: o.pack === "yes", mode: o.mode, effect: o.effect, text: o.text.trimEnd() } });
    if (job !== state.job) return;
    state.out = out;
    state.ready = true;
    showOptions();
    show();
  } catch (e) {
    if (job === state.job) status("raw", e, "err");
  }
}

let timer = 0;
function changed(delay) {
  try { localStorage.setItem("tap2prg.opts", JSON.stringify(state.opts)); } catch (e) { /* no storage */ }
  showOptions();
  state.job++;
  state.ready = false;
  buttons();
  clearTimeout(timer);
  timer = setTimeout(render, delay);
}

/** saving is only possible when the PRGs match the settings */
function buttons() {
  document.querySelectorAll("#btn-all, #list button").forEach((b) => { b.disabled = !state.ready; });
}

/** programs that can be saved, without backup copies */
function usable() {
  return state.tape.programs.map((p, i) => [p, i]).filter(([p, i]) => p.size > 0 && p.copy_of === null && (!state.out[i] || state.out[i].size > 0));
}

function show() {
  const r = state.tape;
  const info = $("file-info");
  info.replaceChildren(el("div", "name", r.name));
  for (const [k, v] of [["f_length", clock(r.seconds)], ["f_size", num(r.size) + " " + t("bytes")], ["f_pulses", num(r.pulses)], ["f_version", r.version]]) {
    info.append(el("div", "k", t(k)), el("div", "", v));
  }
  info.classList.remove("hidden");

  const map = $("map");
  map.replaceChildren();
  const put = (e, a, b) => {
    e.style.left = (a / r.seconds) * 100 + "%";
    e.style.width = ((b - a) / r.seconds) * 100 + "%";
    map.append(e);
  };
  for (const s of r.segments) if (s.kind !== "pause") put(el("div", "seg " + s.kind), s.t0, s.t1);
  r.programs.forEach((p, i) => put(el("div", "prog" + (p.copy_of !== null ? " copy" : p.size ? "" : " failed"), i + 1), p.t0, p.t1));
  $("tape-end").textContent = clock(r.seconds);
  $("tape").classList.remove("hidden");

  const list = $("list");
  list.replaceChildren();
  r.programs.forEach((p, i) => list.append(card(p, i)));
  if (!r.programs.length) list.append(el("div", "empty", t("none_hint")));
  $("options").classList.toggle("hidden", !r.programs.some((p) => p.size));
  $("btn-all").classList.toggle("hidden", usable().length < 2);
  $("programs").classList.remove("hidden");
  buttons();
}

function card(p, i) {
  const c = el("div", "card");
  c.append(el("div", "no", i + 1));
  const body = el("div", "body");
  c.append(body);
  if (p.copy_of !== null) {
    c.classList.add("copy");
    body.append(el("div", "", t("copy", { n: p.copy_of + 1 })));
    return c;
  }
  const row = el("div", "row");
  if (p.size) {
    const input = el("input");
    input.value = state.names[i];
    input.maxLength = 60;
    input.spellcheck = false;
    input.addEventListener("input", () => { state.names[i] = input.value; });
    row.append(input, el("span", "", ".prg"));
  } else {
    row.append(el("b", "", p.name || "?"));
  }
  const packed = state.out[i] && state.out[i].packed;
  const st = p.status === "plain" && packed ? "built" : p.status;
  row.append(el("span", "badge " + st, t("st_" + st)));
  const o = state.out[i];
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
  p.notes.forEach((n) => body.append(el("div", "note", "⚠ " + note(n))));
  if (o) {
    const soft = ["mustpack", "packstart", "usestrong", "usefast"];
    o.notes.forEach((n) => body.append(soft.includes(n) ? el("div", "note info", "ⓘ " + note(n)) : el("div", "note", "⚠ " + note(n))));
  }
  if (p.size && (!o || o.size)) {
    const b = el("button", "primary", t("save"));
    b.addEventListener("click", () => save(i));
    c.append(b);
  }
  return c;
}

async function save(i) {
  try {
    const p = await invoke("save_prg", { index: i, name: state.names[i] });
    if (p) status("saved", { p }, "ok");
  } catch (e) { status("raw", e, "err"); }
}

async function saveAll() {
  try {
    const r = await invoke("save_all", { items: usable().map(([, i]) => [i, state.names[i]]) });
    if (r) status("saved_all", { n: r[0], p: r[1] }, "ok");
  } catch (e) { status("raw", e, "err"); }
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
});
$("btn-help").addEventListener("click", () => modal("help_html"));
$("btn-info").addEventListener("click", () => modal("info_html"));
$("modal-close").addEventListener("click", closeModal);
$("modal").addEventListener("click", (e) => { if (e.target === $("modal")) closeModal(); });
document.addEventListener("keydown", (e) => { if (e.key === "Escape") closeModal(); });
$("btn-all").addEventListener("click", saveAll);
for (const id of ["pack", "mode", "effect"]) {
  $(id).addEventListener("click", (e) => {
    const v = e.target.dataset.v;
    if (v && v !== state.opts[id]) { state.opts[id] = v; changed(0); }
  });
}
$("text").addEventListener("input", () => { state.opts.text = $("text").value; changed(400); });
$("btn-open").addEventListener("click", async () => {
  try {
    const p = await invoke("pick_file");
    if (p) open(p);
  } catch (e) { status("raw", e, "err"); }
});

T.event.listen("progress", (e) => { $("bar").style.width = Math.round(e.payload * 100) + "%"; });
T.event.listen("tauri://drag-enter", () => $("drop").classList.add("over"));
T.event.listen("tauri://drag-leave", () => $("drop").classList.remove("over"));
T.event.listen("tauri://drag-drop", (e) => {
  $("drop").classList.remove("over");
  const p = e.payload.paths && e.payload.paths[0];
  if (p) open(p);
});

applyLang();
status("ready");
