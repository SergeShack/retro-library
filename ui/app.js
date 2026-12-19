"use strict";
const T = window.__TAURI__;
const invoke = T.core.invoke;
const $ = (s) => document.querySelector(s);

const STATUS_LABELS = {
  not_played: "Not played", wishlist: "Wishlist", playing: "Playing",
  beaten: "Beaten", completed: "Completed 100%", dropped: "Dropped",
};
const STATUS_ICONS = { not_played: "○", wishlist: "☆", playing: "▶", beaten: "✓", completed: "★", dropped: "✕" };

const state = {
  info: null, settings: {}, games: [], tags: [],
  filter: { kind: "all", value: null }, search: "", sort: "title",
  selected: new Set(), focus: null, lastClicked: null,
  console: null, sending: false, scraping: false,
};

// ---------- helpers ----------
function el(tag, props = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === "class") e.className = v;
    else if (k === "text") e.textContent = v;
    else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (v !== undefined && v !== null && v !== false) e.setAttribute(k, v === true ? "" : v);
  }
  for (const c of children.flat()) if (c != null) e.append(c);
  return e;
}
function toast(msg, isErr = false) {
  // Toasts sit under a modal dialog, so mirror errors into the open dialog.
  const dlg = document.querySelector("dialog[open]");
  if (dlg) { const m = dlg.querySelector(".msg"); if (m) m.textContent = isErr ? msg : ""; }
  const t = el("div", { class: "toast" + (isErr ? " err" : ""), text: msg });
  $("#toasts").append(t);
  setTimeout(() => t.remove(), isErr ? 8000 : 4500);
}
async function call(cmd, args) {
  try { return await invoke(cmd, args); }
  catch (e) { toast(String(e), true); throw e; }
}
const sysByFolder = (f) => state.info.systems.find((s) => s.folder === f);
const stars = (n) => "★".repeat(n) + "☆".repeat(5 - n);
function fmtDuration(sec) {
  if (!sec) return "—";
  const h = Math.floor(sec / 3600), m = Math.round((sec % 3600) / 60);
  return h ? `${h} h ${m} min` : `${m} min`;
}
const fmtDate = (ts) => (ts ? new Date(ts * 1000).toLocaleString("en-GB") : "—");
function fmtSize(b) {
  if (b > 1 << 30) return (b / (1 << 30)).toFixed(1) + " GB";
  if (b > 1 << 20) return (b / (1 << 20)).toFixed(1) + " MB";
  return Math.max(1, Math.round(b / 1024)) + " KB";
}
function coverUrl(g) {
  if (!g.cover) return null;
  // The cover path is part of the URL so a changed cover isn't served from cache.
  return T.core.convertFileSrc(String(g.id), "cover") + "?v=" + encodeURIComponent(g.cover.slice(-24));
}
function coverNode(g, cls) {
  const box = el("div", { class: cls });
  const url = coverUrl(g);
  const ph = () => {
    const sys = sysByFolder(g.system);
    box.style.background = sys ? `linear-gradient(160deg, ${sys.color}, #1d1a2b)` : "";
    box.replaceChildren(el("div", { class: "ph", text: g.title }));
  };
  if (url) {
    const img = el("img", { src: url, loading: "lazy", alt: "" });
    img.addEventListener("error", ph);
    box.append(img);
  } else ph();
  return box;
}

// ---------- data ----------
async function reload() {
  [state.games, state.tags] = await Promise.all([call("list_games"), call("list_tags")]);
  const ids = new Set(state.games.map((g) => g.id));
  for (const id of [...state.selected]) if (!ids.has(id)) state.selected.delete(id);
  if (state.focus && !ids.has(state.focus)) state.focus = null;
  render();
}
function replaceGame(g) {
  const i = state.games.findIndex((x) => x.id === g.id);
  if (i >= 0) state.games[i] = g;
}

function matchesFilter(g) {
  const f = state.filter;
  switch (f.kind) {
    case "console": if (!g.on_console) return false; break;
    case "missing": if (!g.missing) return false; break;
    case "status": if (g.status !== f.value) return false; break;
    case "system": if ((g.system || "") !== f.value) return false; break;
    case "tag": if (!g.tags.includes(f.value)) return false; break;
  }
  if (f.kind !== "missing" && g.missing) return false;
  const q = state.search.trim().toLowerCase();
  if (q && !(g.title.toLowerCase().includes(q) || g.file_name.toLowerCase().includes(q) ||
             g.tags.some((t) => t.toLowerCase().includes(q)) ||
             [g.genre, g.developer, g.publisher, g.year].some((x) => x && x.toLowerCase().includes(q)))) return false;
  return true;
}
function visibleGames() {
  const list = state.games.filter(matchesFilter);
  const by = {
    title: (a, b) => a.title.localeCompare(b.title, "en"),
    rating: (a, b) => b.rating - a.rating || a.title.localeCompare(b.title, "en"),
    played: (a, b) => b.play_seconds - a.play_seconds || a.title.localeCompare(b.title, "en"),
    recent: (a, b) => (b.last_played || 0) - (a.last_played || 0),
    added: (a, b) => b.added_at - a.added_at || b.id - a.id,
  }[state.sort];
  return list.sort(by);
}

// ---------- render ----------
function render() { renderSidebar(); renderGrid(); renderDetails(); }

function navItem(label, n, kind, value, dotColor) {
  const active = state.filter.kind === kind && state.filter.value === value;
  return el("a", {
    class: active ? "active" : "",
    onclick: () => { state.filter = { kind, value }; render(); },
  }, dotColor ? el("span", { class: "dot", style: `background:${dotColor}` }) : null,
     el("span", { text: label }), el("span", { class: "n", text: String(n) }));
}

function renderSidebar() {
  const present = state.games.filter((g) => !g.missing);
  const count = (fn) => present.filter(fn).length;
  const main = [navItem("All games", present.length, "all", null)];
  if (state.games.some((g) => g.on_console)) main.push(navItem("On the console", count((g) => g.on_console), "console", null));
  const missing = state.games.filter((g) => g.missing).length;
  if (missing) main.push(navItem("Missing from disk", missing, "missing", null));
  $("#nav-main").replaceChildren(...main);

  $("#nav-status").replaceChildren(...state.info.statuses.map((s) =>
    navItem(`${STATUS_ICONS[s]}  ${STATUS_LABELS[s]}`, count((g) => g.status === s), "status", s)));

  const systems = state.info.systems.filter((s) => present.some((g) => g.system === s.folder))
    .map((s) => navItem(s.name, count((g) => g.system === s.folder), "system", s.folder, s.color));
  const unknown = count((g) => !g.system);
  if (unknown) systems.push(navItem("Unknown", unknown, "system", "", "#666"));
  $("#nav-systems").replaceChildren(...systems);

  $("#nav-tags").replaceChildren(...(state.tags.length
    ? state.tags.map(([t, n]) => navItem("# " + t, n, "tag", t))
    : [el("div", { class: "hint", style: "padding: 4px 8px", text: "No tags yet" })]));
}

function renderGrid() {
  const games = visibleGames();
  $("#empty").hidden = state.games.length > 0;
  $("#grid").hidden = state.games.length === 0;
  $("#count").textContent = state.games.length ? `${games.length} games` : "";
  const nsel = state.selected.size;
  $("#sel-info").textContent = nsel > 1 ? `Selected: ${nsel}` : "";
  $("#btn-send-selected").hidden = nsel < 2;
  $("#grid").replaceChildren(...games.map((g) => {
    const sys = sysByFolder(g.system);
    return el("div", {
      class: "card" + (state.selected.has(g.id) ? " sel" : "") + (g.missing ? " missing" : ""),
      onclick: (e) => onCardClick(e, g, games),
      title: g.file_name,
    },
      coverNode(g, "cover"),
      g.status !== "not_played" ? el("div", { class: "badge", text: `${STATUS_ICONS[g.status]} ${STATUS_LABELS[g.status]}` }) : null,
      g.on_console ? el("div", { class: "oncon", title: "On the console", text: "TortOS" }) : null,
      el("div", { class: "meta" },
        el("div", { class: "t", text: g.title }),
        el("div", { class: "s" },
          el("span", { class: "g", text: [sys ? sys.name : "?", g.year].filter(Boolean).join(" · ") }),
          g.rating ? el("span", { class: "stars", text: "★".repeat(g.rating) }) : null)));
  }));
}

function onCardClick(e, g, list) {
  if (e.shiftKey && state.lastClicked != null) {
    const a = list.findIndex((x) => x.id === state.lastClicked), b = list.findIndex((x) => x.id === g.id);
    if (a >= 0 && b >= 0) for (let i = Math.min(a, b); i <= Math.max(a, b); i++) state.selected.add(list[i].id);
  } else if (e.ctrlKey || e.metaKey) {
    state.selected.has(g.id) ? state.selected.delete(g.id) : state.selected.add(g.id);
  } else {
    state.selected = new Set([g.id]);
  }
  state.lastClicked = g.id;
  state.focus = g.id;
  renderGrid(); renderDetails();
}

function renderDetails() {
  const box = $("#details");
  const g = state.games.find((x) => x.id === state.focus);
  box.hidden = !g;
  if (!g) return;

  const save = async (patch) => {
    const ng = await call("update_game", { id: g.id, patch });
    replaceGame(ng); render();
  };

  const title = el("input", { class: "title-input", value: g.title });
  title.addEventListener("change", () => save({ title: title.value }));

  const system = el("select", {},
    el("option", { value: "", text: "— unknown —" }),
    state.info.systems.map((s) => el("option", { value: s.folder, text: s.name, selected: s.folder === g.system })));
  system.addEventListener("change", () => save({ system: system.value }));

  const status = el("select", {}, state.info.statuses.map((s) =>
    el("option", { value: s, text: `${STATUS_ICONS[s]}  ${STATUS_LABELS[s]}`, selected: s === g.status })));
  status.addEventListener("change", () => save({ status: status.value }));

  const rating = el("div", { class: "rating", title: "Click the current star to clear the rating" },
    [1, 2, 3, 4, 5].map((n) => el("span", {
      class: n <= g.rating ? "on" : "", text: "★",
      onclick: () => save({ rating: g.rating === n ? 0 : n }),
    })));

  const tagInput = el("input", { placeholder: g.tags.length ? "" : "RPG, co-op, childhood…", list: "tag-list" });
  const setTags = async (tags) => {
    const ng = await call("set_game_tags", { id: g.id, tags });
    replaceGame(ng); state.tags = await call("list_tags"); render();
    $("#details input[list=tag-list]")?.focus();
  };
  tagInput.addEventListener("keydown", (e) => {
    if ((e.key === "Enter" || e.key === ",") && tagInput.value.trim()) {
      e.preventDefault();
      const add = tagInput.value.split(",").map((t) => t.trim()).filter(Boolean);
      setTags([...new Set([...g.tags, ...add])]);
    } else if (e.key === "Backspace" && !tagInput.value && g.tags.length) {
      setTags(g.tags.slice(0, -1));
    }
  });
  const chips = el("div", { class: "chips", onclick: () => tagInput.focus() },
    g.tags.map((t) => el("span", { class: "chip" }, t,
      el("b", { text: "×", title: "Remove tag", onclick: () => setTags(g.tags.filter((x) => x !== t)) }))),
    tagInput,
    el("datalist", { id: "tag-list" }, state.tags.map(([t]) => el("option", { value: t }))));

  const notes = el("textarea", { placeholder: "Notes: passwords, where you stopped…" });
  notes.value = g.notes;
  notes.addEventListener("change", () => save({ notes: notes.value }));

  const multi = state.selected.size > 1 && state.selected.has(g.id);
  box.replaceChildren(
    coverNode(g, "dcover"),
    title,
    el("div", { class: "file", text: `${g.file_name} · ${fmtSize(g.size)}${g.missing ? " · file not found" : ""}` }),
    metaBlock(g),
    el("label", { text: "System" }), system,
    el("label", { text: "Status" }), status,
    el("label", { text: "Rating" }), rating,
    el("label", { text: "Tags (Enter to add)" }), chips,
    el("label", { text: "Notes" }), notes,
    el("label", { text: "Stats from the console" }),
    el("div", { class: "stat" }, el("span", { text: "Played" }), el("b", { text: fmtDuration(g.play_seconds) })),
    el("div", { class: "stat" }, el("span", { text: "Sessions" }), el("b", { text: String(g.play_sessions || "—") })),
    el("div", { class: "stat" }, el("span", { text: "Last played" }), el("b", { text: fmtDate(g.last_played) })),
    el("div", { class: "stat" }, el("span", { text: "Sent to console" }), el("b", { text: fmtDate(g.last_sent_at) })),
    el("div", { class: "actions" },
      el("button", { class: "primary", disabled: state.sending || g.missing,
        text: multi ? `⇪ Send selected (${state.selected.size})` : "⇪ Send to console",
        onclick: () => sendGames(multi ? [...state.selected] : [g.id]) }),
      el("button", { text: "🔎 Find cover and info", disabled: state.scraping,
        onclick: () => scrapeGames(multi ? [...state.selected] : [g.id], true) }),
      el("button", { text: "🖼 Choose cover…", onclick: () => pickCover(g) }),
      g.cover ? el("button", { text: "Remove cover", onclick: () => setCover(g, "") }) : null,
      el("button", { text: "📂 Show in folder", onclick: () => T.opener.revealItemInDir(g.path).catch((e) => toast(String(e), true)) }),
    ),
  );
}

function metaBlock(g) {
  const rows = [["Genre", g.genre], ["Year", g.year], ["Developer", g.developer],
                ["Publisher", g.publisher], ["Players", g.players]].filter(([, v]) => v);
  if (!rows.length && !g.description) return null;
  return el("div", {},
    rows.length ? el("div", { class: "meta-grid" }, rows.flatMap(([k, v]) => [el("span", { text: k }), el("span", { text: v })])) : null,
    g.description ? el("div", { class: "desc", text: g.description }) : null);
}

// ---------- actions ----------
async function pickFolder() {
  const dir = await T.dialog.open({ directory: true, title: "Games folder", defaultPath: state.settings.rom_root });
  if (!dir) return;
  await call("set_setting", { key: "rom_root", value: dir });
  state.settings.rom_root = dir;
  await scan();
}

async function scan() {
  const btn = $("#btn-scan");
  btn.disabled = true; btn.textContent = "⟳ Scanning…";
  try {
    const r = await call("scan_library");
    let msg = `Games found: ${r.found}. New: ${r.added}. Covers: ${r.covers}.`;
    if (r.missing) msg += `\nMissing from disk: ${r.missing}.`;
    if (r.removed) msg += `\nDuplicates and extra files removed: ${r.removed}.`;
    if (r.skipped_unknown) msg += `\nFiles outside TortOS system folders skipped: ${r.skipped_unknown}.`;
    toast(msg);
    await reload();
  } finally {
    btn.disabled = false; btn.textContent = "⟳ Scan";
  }
}

async function pickCover(g) {
  const file = await T.dialog.open({
    title: "Cover for " + g.title,
    filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp"] }],
  });
  if (file) await setCover(g, file);
}
async function setCover(g, src) {
  const ng = await call("set_cover", { id: g.id, src });
  replaceGame(ng); render();
}

async function sendGames(ids) {
  if (!state.console) { openConsole(); toast("Connect to a console first", true); return; }
  state.sending = true; renderDetails();
  $("#progress").hidden = false;
  $("#progress .progress-text").textContent = "Preparing…";
  $("#progress .fill").style.width = "0";
  try {
    const res = await call("send_to_console", { ids });
    const ok = res.filter((r) => r.ok), bad = res.filter((r) => !r.ok);
    if (ok.length) toast(ok.length === 1 ? `"${ok[0].title}" is on the console` : `Games sent: ${ok.length}`);
    for (const b of bad) toast(`«${b.title}»: ${b.error}`, true);
    await reload();
  } finally {
    state.sending = false;
    $("#progress").hidden = true;
    renderDetails();
  }
}

async function scrapeGames(ids, force) {
  if (state.scraping) return;
  state.scraping = true; renderDetails();
  const btn = $("#btn-scrape");
  btn.disabled = true;
  $("#progress").hidden = false;
  $("#progress .progress-text").textContent = "Loading libretro catalogs…";
  $("#progress .fill").style.width = "0";
  try {
    const r = await call("scrape_games", { ids, force });
    if (!r.total) toast("All games are already scraped. A single game has a button in its panel.");
    else {
      let msg = `Games processed: ${r.total}. Covers: ${r.covers}. With info: ${r.meta}.`;
      if (r.not_found.length) msg += `\nNothing found: ${r.not_found.length}` +
        (r.not_found.length <= 5 ? ` (${r.not_found.join(", ")})` : "");
      toast(msg);
    }
    if (r.errors.length) toast("Network errors: " + r.errors.slice(0, 3).join("\n"), true);
    await reload();
  } finally {
    state.scraping = false;
    btn.disabled = false;
    $("#progress").hidden = true;
    renderDetails();
  }
}

T.event.listen("scrape-progress", ({ payload: p }) => {
  $("#progress .progress-text").textContent = `🔎 [${p.done + 1}/${p.total}] ${p.title}`;
  $("#progress .fill").style.width = Math.round((p.done / Math.max(1, p.total)) * 100) + "%";
});

T.event.listen("upload-progress", ({ payload: p }) => {
  const pct = p.total ? Math.round((p.sent / p.total) * 100) : 100;
  const prefix = p.count > 1 ? `[${p.index + 1}/${p.count}] ` : "";
  $("#progress .progress-text").textContent = `${prefix}${p.file} — ${fmtSize(p.sent)} of ${fmtSize(p.total)}`;
  $("#progress .fill").style.width = pct + "%";
});

// ---------- console dialog ----------
function setConsole(info) {
  state.console = info;
  const pill = $("#btn-console");
  pill.className = "console-pill " + (info ? "on" : "off");
  pill.textContent = info ? "● Console connected" : "● Console";
  $("#console-off").hidden = !!info;
  $("#console-on").hidden = !info;
  if (info) {
    $("#c-base").textContent = info.base;
    $("#c-folders").textContent = info.rom_folders.length
      ? "ROM folders on the console: " + info.rom_folders.join(", ") : "";
  }
  renderDetails();
}
function openConsole() {
  $("#c-host").value = state.settings.console_host || "";
  $("#c-pin").value = "";
  $("#c-msg").textContent = "";
  $("#console-dlg").showModal();
  (state.console ? $("#c-refresh") : ($("#c-host").value ? $("#c-pin") : $("#c-host"))).focus();
}
async function connectConsole() {
  const host = $("#c-host").value.trim(), pin = $("#c-pin").value.trim();
  if (!host || !pin) { toast("Enter the address and PIN", true); return; }
  const btn = $("#c-connect");
  btn.disabled = true; btn.textContent = "Connecting…";
  try {
    const info = await call("console_connect", { host, pin });
    state.settings.console_host = host;
    setConsole(info);
    toast("Console connected");
  } finally {
    btn.disabled = false; btn.textContent = "Connect";
  }
}
async function withButton(btn, busyText, fn) {
  const old = btn.textContent;
  btn.disabled = true; btn.textContent = busyText;
  try { await fn(); } finally { btn.disabled = false; btn.textContent = old; }
}

$("#c-connect").addEventListener("click", connectConsole);
$("#c-pin").addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); connectConsole(); } });
$("#c-disconnect").addEventListener("click", async () => { await call("console_disconnect"); setConsole(null); });
$("#c-refresh").addEventListener("click", (e) => withButton(e.target, "Checking…", async () => {
  const n = await call("console_refresh");
  toast(`Library games found on the console: ${n}`);
  await reload();
}));
$("#c-stats").addEventListener("click", (e) => withButton(e.target, "Downloading library.db…", async () => {
  const r = await call("import_stats");
  let msg = `Sessions: ${r.sessions}, matched to the library: ${r.matched}.`;
  if (r.unmatched_roms.length) msg += `\nNot in the library: ${r.unmatched_roms.slice(0, 5).join(", ")}${r.unmatched_roms.length > 5 ? "…" : ""}`;
  toast(msg);
  await reload();
}));

// ---------- wiring ----------
$("#btn-folder").addEventListener("click", pickFolder);
$("#btn-folder-empty").addEventListener("click", pickFolder);
$("#btn-scan").addEventListener("click", () => (state.settings.rom_root ? scan() : pickFolder()));
$("#btn-console").addEventListener("click", openConsole);
$("#btn-scrape").addEventListener("click", () => scrapeGames([], false));
$("#btn-send-selected").addEventListener("click", () => sendGames([...state.selected]));
$("#search").addEventListener("input", (e) => { state.search = e.target.value; renderGrid(); });
$("#sort").addEventListener("change", (e) => {
  state.sort = e.target.value;
  call("set_setting", { key: "sort", value: state.sort });
  renderGrid();
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && document.activeElement === document.body) { state.selected.clear(); state.focus = null; render(); }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") { e.preventDefault(); $("#search").focus(); }
});

(async function init() {
  state.info = await call("app_info");
  state.settings = await call("get_settings");
  if (state.settings.sort) { state.sort = state.settings.sort; $("#sort").value = state.sort; }
  await reload();
})();
