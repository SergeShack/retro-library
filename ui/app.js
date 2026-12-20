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
  roots: [], devices: [],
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
// ---------- icons (inline SVG, drawn with the text colour) ----------
const ICONS = {
  upload: '<path d="M12 15V3M7 8l5-5 5 5"/><path d="M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4"/>',
  download: '<path d="M12 3v12M7 10l5 5 5-5"/><path d="M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4"/>',
  trash: '<path d="M3 6h18M8 6V4h8v2M6 6l1 14h10l1-14M10 11v6M14 11v6"/>',
  search: '<circle cx="11" cy="11" r="7"/><path d="M21 21l-4.3-4.3"/>',
  catalog: '<path d="M4 19.5A2.5 2.5 0 0 1 6.5 17H20V3H6.5A2.5 2.5 0 0 0 4 5.5z"/><path d="M4 19.5A2.5 2.5 0 0 0 6.5 22H20v-5"/><path d="M9 7h7M9 11h5"/>',
  image: '<rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="9" cy="9" r="2"/><path d="M21 15l-5-5L5 21"/>',
  imageoff: '<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M21 15l-5-5-4 4M3 3l18 18"/>',
  folder: '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
  folderplus: '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><path d="M12 11v6M9 14h6"/>',
  x: '<path d="M6 6l12 12M18 6L6 18"/>',
  gear: '<circle cx="12" cy="12" r="3"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9 7 7M17 17l2.1 2.1M4.9 19.1 7 17M17 7l2.1-2.1"/>',
  scan: '<path d="M21 12a9 9 0 1 1-2.6-6.4"/><path d="M21 3v6h-6"/>',
  chart: '<path d="M4 20V10M10 20V4M16 20v-7M2 20h20"/>',
  disk: '<path d="M5 3h11l5 5v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z"/><path d="M7 3v5h8V3M7 21v-7h10v7"/>',
  star: '<path d="M12 3l2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1-4.4-4.3 6.1-.9z"/>',
  copy: '<rect x="9" y="9" width="12" height="12" rx="2"/><path d="M5 15H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v1"/>',
  console: '<rect x="2" y="6" width="20" height="12" rx="3"/><path d="M6 12h4M8 10v4"/><circle cx="16" cy="11" r="1"/><circle cx="18" cy="13" r="1"/>',
};
function ic(name) {
  const s = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  s.setAttribute("viewBox", "0 0 24 24");
  s.setAttribute("class", "ic");
  s.setAttribute("aria-hidden", "true");
  s.innerHTML = ICONS[name] || "";
  return s;
}
// Static buttons: <button data-icon="x"><span class="lbl">Text</span></button>
document.querySelectorAll("[data-icon]").forEach((b) => b.prepend(ic(b.dataset.icon)));
const setLabel = (btn, text) => { const l = btn.querySelector(".lbl"); if (l) l.textContent = text; else btn.textContent = text; };
// Icon button helper: ibtn("search", { title, onclick }, "optional label")
function ibtn(name, attrs, label) {
  return el("button", { type: "button", ...attrs, class: ((attrs && attrs.class) || "") + (label ? "" : " icon-only") }, ic(name), label ? el("span", { class: "lbl", text: label }) : null);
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
const DEV_COLORS = ["#4fd18b", "#ffcb47", "#5ab0ff", "#ff8fb1", "#c39bff", "#7fe0d8", "#ffa26b"];
const devColor = (d) => DEV_COLORS[(state.devices.findIndex((x) => x.id === d.id) + DEV_COLORS.length) % DEV_COLORS.length];
const devById = (id) => state.devices.find((d) => d.id === id);
const stars = (n) => "★".repeat(n) + "☆".repeat(5 - n);
function fmtDuration(sec) {
  if (!sec) return "—";
  const h = Math.floor(sec / 3600), m = Math.round((sec % 3600) / 60);
  return h ? `${h} h ${m} min` : `${m} min`;
}
const fmtDate = (ts) => (ts ? new Date(ts * 1000).toLocaleString("en-GB", { dateStyle: "short", timeStyle: "short" }) : "—");
function fmtSize(b) {
  if (b > 1 << 30) return (b / (1 << 30)).toFixed(1) + " GB";
  if (b > 1 << 20) return (b / (1 << 20)).toFixed(1) + " MB";
  return Math.max(1, Math.round(b / 1024)) + " KB";
}
function coverUrl(g) {
  if (!g.cover) return null;
  // The cover path is part of the URL so a changed cover isn't served from cache.
  return T.core.convertFileSrc(String(g.id), "cover") + "?cors&v=" + encodeURIComponent(g.cover.slice(-24));
}

// ---------- faded covers ----------
// Many scans have grey where the print is black. Stretching the levels on screen brings the
// depth back; the cover files are never changed. Good covers are left alone.
const coverFilters = new Map();
const enhanceOn = () => state.settings.enhance_covers !== "0";

// Luminance histogram -> CSS filter. brightness(b) contrast(c) with these values is exactly
// (v - lo) / (hi - lo).
function levelsFilter(hist) {
  const total = hist.reduce((a, b) => a + b, 0);
  if (!total) return "";
  const at = (share) => { let n = 0; for (let i = 0; i < 256; i++) { n += hist[i]; if (n >= total * share) return i; } return 255; };
  let lo = at(0.005), hi = at(0.995);
  if (lo <= 16 && hi >= 235) return "";
  // Caps: bright or dark artwork is often meant to be that way.
  lo = Math.min(lo, 70); hi = Math.max(hi, 225);
  return `brightness(${(255 / (hi + lo)).toFixed(3)}) contrast(${(1 + 2 * lo / (hi - lo)).toFixed(3)})`;
}

function coverFilter(img) {
  let f = coverFilters.get(img.src);
  if (f !== undefined) return f;
  f = "";
  try {
    const k = Math.min(1, 160 / Math.max(img.naturalWidth, img.naturalHeight));
    const w = Math.max(1, Math.round(img.naturalWidth * k)), h = Math.max(1, Math.round(img.naturalHeight * k));
    const ctx2d = el("canvas", { width: w, height: h }).getContext("2d", { willReadFrequently: true });
    ctx2d.drawImage(img, 0, 0, w, h);
    const px = ctx2d.getImageData(0, 0, w, h).data, hist = new Array(256).fill(0);
    for (let i = 0; i < px.length; i += 4)
      if (px[i + 3] > 127) hist[Math.round(0.299 * px[i] + 0.587 * px[i + 1] + 0.114 * px[i + 2])]++;
    f = levelsFilter(hist);
  } catch (e) { console.warn("cover levels", e); }
  coverFilters.set(img.src, f);
  return f;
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
    // Whole cover, never cropped: boxes differ in shape (SNES is wide, Saturn tall).
    // A blurred copy behind it fills the empty space.
    const bg = el("img", { class: "bg", crossorigin: "anonymous", src: url, loading: "lazy", alt: "" });
    const img = el("img", { class: "fg", crossorigin: "anonymous", src: url, loading: "lazy", alt: "" });
    if (enhanceOn() && !isApp(g)) {
      const known = coverFilters.get(url);
      if (known !== undefined) img.style.filter = known;
      else img.addEventListener("load", () => { img.style.filter = coverFilter(img); });
    }
    img.addEventListener("error", ph);
    box.append(bg, img);
  } else ph();
  return box;
}

// ---------- data ----------
async function reload() {
  [state.games, state.tags, state.devices, state.roots] =
    await Promise.all([call("list_games"), call("list_tags"), call("list_devices"), call("list_roots")]);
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
    case "device": if (!g.devices.includes(f.value)) return false; break;
    case "nowhere": if (g.devices.length) return false; break;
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
// Blast doors close over the game bay, the content swaps, and they slide open again.
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const calmMotion = matchMedia("(prefers-reduced-motion: reduce)");
let doorSeq = 0;
async function doorsSwap(fn) {
  if (calmMotion.matches) { fn(); return; }
  const seq = ++doorSeq;
  const doors = $("#doors");
  doors.classList.add("closed");
  await sleep(230);
  if (seq !== doorSeq) return; // a newer navigation took over; it will finish the job
  fn();
  await sleep(90);
  if (seq === doorSeq) doors.classList.remove("closed");
}

function render() { renderSidebar(); renderGrid(); renderDetails(); }

function navItem(label, n, kind, value, dotColor) {
  const active = state.filter.kind === kind && state.filter.value === value;
  return el("a", {
    class: active ? "active" : "",
    onclick: () => {
      if (active) return;
      state.filter = { kind, value };
      renderSidebar();
      doorsSwap(() => { renderGrid(); renderDetails(); $("#grid").scrollTop = 0; });
    },
  }, dotColor ? el("span", { class: "dot", style: `background:${dotColor}` }) : null,
     el("span", { text: label }), el("span", { class: "n", text: String(n) }));
}

function renderSidebar() {
  const present = state.games.filter((g) => !g.missing);
  const count = (fn) => present.filter(fn).length;
  const main = [navItem("All games", present.length, "all", null)];
  const missing = state.games.filter((g) => g.missing).length;
  if (missing) main.push(navItem("Missing from disk", missing, "missing", null));
  $("#nav-main").replaceChildren(...main);

  const devs = state.devices.map((d) =>
    navItem(d.name + (state.console?.device.id === d.id ? " · online" : ""), count((g) => g.devices.includes(d.id)), "device", d.id, devColor(d)));
  if (state.devices.length) devs.push(navItem("Not installed anywhere", count((g) => !g.devices.length), "nowhere", null));
  else devs.push(el("a", { class: "hint", onclick: openSettings, text: "＋ Add a console" }));
  $("#nav-devices").replaceChildren(...devs);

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
  $("#sel-info").textContent = nsel > 1 ? `${nsel} selected` : "";
  $("#btn-send-selected").hidden = nsel < 2;
  $("#grid").replaceChildren(...games.map((g) => {
    const sys = sysByFolder(g.system);
    return el("div", {
      class: "card" + (state.selected.has(g.id) ? " sel" : "") + (g.missing ? " missing" : ""),
      onclick: (e) => onCardClick(e, g, games),
      oncontextmenu: (e) => onCardMenu(e, g),
      title: g.file_name,
    },
      el("div", { class: "art" },
        coverNode(g, "cover"),
        g.status !== "not_played" ? el("div", { class: "badge", text: `${STATUS_ICONS[g.status]} ${STATUS_LABELS[g.status]}` }) : null,
        g.devices.length ? el("div", { class: "devs" }, g.devices.map(devById).filter(Boolean).map((d) =>
          el("span", { style: `background:${devColor(d)}`, title: "Installed on " + d.name, text: d.name }))) : null),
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
  const devToggles = state.devices.length ? el("div", { class: "dev-toggles" }, state.devices.map((d) => {
    const on = g.devices.includes(d.id);
    return el("button", {
      class: on ? "on" : "", style: on ? `background:${devColor(d)};border-color:${devColor(d)}` : "",
      title: on ? "Unmark" : "Mark the game as installed on this console",
      text: (on ? "✓ " : "") + d.name,
      onclick: async () => {
        await call("set_on_device", { ids: multi ? [...state.selected] : [g.id], device: d.id, on: !on });
        await reload();
      },
    });
  })) : null;
  const ids = multi ? [...state.selected] : [g.id];
  const metaRows = [["Genre", g.genre], ["Year", g.year], ["Developer", g.developer],
                    ["Publisher", g.publisher], ["Players", g.players]].filter(([, v]) => v);
  const stat = (k, v) => el("div", { class: "cell" }, el("span", { text: k }), el("b", { text: v }));
  const field = (label, ...ctl) => el("div", { class: "field" }, el("label", { text: label }), ...ctl);
  notes.rows = 3;

  box.replaceChildren(...[
    multi ? el("div", { class: "multi-note", text: `${state.selected.size} games selected. Consoles and buttons below apply to all of them.` }) : null,
    el("div", { class: "dhead" },
      coverNode(g, "dcover"),
      el("div", { class: "dinfo" },
        title,
        el("div", { class: "file", title: g.path, text: isApp(g) ? `Android app · ${g.file_name}` : `${g.file_name} · ${fmtSize(g.size)}${g.missing ? " · file not found" : ""}` }),
        metaRows.length ? el("div", { class: "meta-grid" }, metaRows.flatMap(([k, v]) => [el("span", { text: k }), el("span", { text: v })]))
                        : el("div", { class: "hint", text: isApp(g) ? "Android game from the handheld. Pick a cover from disk if the icon is not enough." : g.scraped_at ? "No game info in the libretro database for this system." : "No info yet. Press the search button to look it up." }),
        rating)),
    isApp(g) ? el("div", { class: "toolbar-row" },
      ibtn("image", { class: "grow", title: "Use a cover image from disk…", onclick: () => pickCover(g) }, "Cover from disk"),
      g.cover ? ibtn("imageoff", { title: "Remove cover", onclick: () => setCover(g, "") }) : null) :
    el("div", { class: "toolbar-row" },
      ibtn("upload", { class: "primary grow", disabled: state.sending || g.missing,
        title: state.console ? `Send to "${state.console.device.name}"` : "Connect a console first",
        onclick: () => sendGames(ids) }, multi ? `To console (${state.selected.size})` : "To console"),
      state.console && ids.some((id) => state.games.find((x) => x.id === id)?.devices.includes(state.console.device.id))
        ? ibtn("trash", { class: "danger", title: `Delete from "${state.console.device.name}" (saves stay)`, onclick: () => removeFromConsole(ids) })
        : null,
      ibtn("search", { title: "Find cover and info (libretro)", disabled: state.scraping,
        onclick: () => scrapeGames(ids, true) }),
      ibtn("catalog", { title: "Pick a cover from the libretro catalog…", disabled: !g.system,
        onclick: () => openCatalog(g, ids) }),
      ibtn("image", { title: "Use a cover image from disk…", onclick: () => pickCover(g) }),
      g.cover ? ibtn("imageoff", { title: "Remove cover", onclick: () => setCover(g, "") }) : null,
      ibtn("folder", { title: "Show file in folder",
        onclick: () => T.opener.revealItemInDir(g.path).catch((e) => toast(String(e), true)) })),
    el("div", { class: "two" }, field("Status", status), field("System", system)),
    devToggles ? field("Installed on", devToggles) : null,
    field("Tags (Enter to add)", chips),
    el("div", { class: "stats" },
      stat("Played", fmtDuration(g.play_seconds)),
      stat("Sessions", String(g.play_sessions || "—")),
      stat("Last played", fmtDate(g.last_played)),
      stat("Sent", fmtDate(g.last_sent_at))),
    field("Notes", notes),
    isApp(g) ? null : savesBlock(g, ids),
    g.description ? el("details", { class: "desc-box" }, el("summary", { text: "Description" }), el("div", { class: "desc", text: g.description })) : null,
  ].filter(Boolean));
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
async function addRoot() {
  const dir = await T.dialog.open({ directory: true, title: "Games folder" });
  if (!dir) return false;
  state.roots = await call("add_root", { path: dir });
  renderSettings();
  return true;
}
async function addRootAndScan() { if (await addRoot()) await scan(); }

async function scan() {
  const btn = $("#btn-scan");
  btn.disabled = true; setLabel(btn, "Scanning…");
  hud.show("Scanning", { text: "Looking through your game folders…" });
  let ok = false;
  try {
    const r = await call("scan_library");
    ok = true;
    hud.done(`${r.found} games, ${r.added} new`, r.covers ? `${r.covers} covers found next to the ROMs` : "");
    let msg = `Found ${r.found} games, ${r.added} new, ${r.covers} covers.`;
    if (r.missing) msg += `\nMissing from disk: ${r.missing}.`;
    if (r.removed) msg += `\nRemoved duplicates and extra files: ${r.removed}.`;
    if (r.offline.length) msg += `\nUnavailable (drive disconnected?): ${r.offline.join(", ")}.`;
    if (r.skipped_unknown) msg += `\nSkipped files outside TortOS system folders: ${r.skipped_unknown}.`;
    toast(msg);
    await reload();
  } finally {
    btn.disabled = false; setLabel(btn, "Scan");
    if (!ok) hud.hide();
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

function isApp(g) { return g.system === "Android"; }

async function sendGames(ids) {
  ids = ids.filter((id) => !isApp(state.games.find((x) => x.id === id) || {}));
  if (!ids.length) { toast("Android games are installed on the handheld itself", true); return; }
  if (!state.console) { openConsole(); toast("Connect to a console first", true); return; }
  state.sending = true; renderDetails();
  hud.show("Uploading", { text: "Preparing…" });
  try {
    const res = await call("send_to_console", { ids });
    const ok = res.filter((r) => r.ok), bad = res.filter((r) => !r.ok);
    if (ok.length) toast(ok.length === 1 ? `"${ok[0].title}" is on the console` : `Sent ${ok.length} games`);
    for (const b of bad) toast(`«${b.title}»: ${b.error}`, true);
    await reload();
  } finally {
    state.sending = false;
    hud.hide();
    renderDetails();
  }
}

async function scrapeGames(ids, force) {
  if (state.scraping) return;
  state.scraping = true; renderDetails();
  const btn = $("#btn-scrape");
  btn.disabled = true;
  scrapeTally = { covers: 0, meta: 0, miss: 0 };
  hud.show("Scraping", { thumb: true, text: "Loading libretro catalogs…" });
  let finished = false;
  try {
    const r = await call("scrape_games", { ids, force });
    finished = true;
    if (r.total) hud.done(`${r.covers} covers, ${r.meta} with info`); else hud.hide();
    if (!r.total) toast("All games are already scraped. Use the button in the game panel to redo one.");
    else {
      let msg = `Processed ${r.total} games: ${r.covers} covers, ${r.meta} with info.`;
      if (r.not_found.length) msg += `\nNothing found: ${r.not_found.length}` +
        (r.not_found.length <= 5 ? ` (${r.not_found.join(", ")})` : "");
      toast(msg);
    }
    if (r.errors.length) toast("Network errors: " + r.errors.slice(0, 3).join("\n"), true);
    await reload();
  } finally {
    state.scraping = false;
    btn.disabled = false;
    if (!finished) hud.hide();
    renderDetails();
  }
}

let scrapeTally = { covers: 0, meta: 0, miss: 0 };
T.event.listen("scrape-progress", ({ payload: p }) => {
  if (p.game_id == null) { hud.set({ done: p.done, total: p.total, text: p.title }); return; }
  if (p.cover) { scrapeTally.covers++; hud.thumb(T.core.convertFileSrc(String(p.game_id), "cover") + "?v=" + Date.now()); }
  if (p.meta) scrapeTally.meta++;
  if (!p.cover && !p.meta) scrapeTally.miss++;
  hud.set({ done: p.done, total: p.total,
    sub: `Covers ${scrapeTally.covers} · Info ${scrapeTally.meta} · Not found ${scrapeTally.miss}` });
});

T.event.listen("scan-progress", ({ payload: p }) => {
  if (p.phase === "walk") hud.set({ done: 0, total: 0, text: p.label || "…", sub: `${p.done} files checked · ${p.found} games so far` });
  else hud.set({ done: p.done, total: p.total, text: p.label, sub: "Adding to the library" });
});

T.event.listen("upload-progress", ({ payload: p }) => {
  const pct = p.total ? Math.round((p.sent / p.total) * 100) : 100;
  const prefix = p.count > 1 ? `[${p.index + 1}/${p.count}] ` : "";
  hud.set({ done: pct, total: 100, text: `${prefix}${p.title}`, sub: `${p.file} — ${fmtSize(p.sent)} of ${fmtSize(p.total)}` });
  hud.box.querySelector(".hud-count").textContent = pct + "%";
});

async function removeFromConsole(ids) {
  const dev = state.console.device;
  const on = ids.map((id) => state.games.find((x) => x.id === id)).filter((g) => g && g.devices.includes(dev.id));
  if (!on.length) return;
  const what = on.length === 1 ? `"${on[0].title}"` : `${on.length} games`;
  const ok = await T.dialog.ask(
    `Delete ${what} from "${dev.name}"?\n\nThe ROM files and the cover are removed from the console. ` +
    `Saves and save states stay there, and the game stays in this library.`,
    { title: "Delete from console", kind: "warning", okLabel: "Delete", cancelLabel: "Cancel" });
  if (!ok) return;
  const r = await call("remove_from_console", { ids: on.map((g) => g.id) });
  if (r.removed) toast(r.removed === 1 ? `"${on[0].title}" deleted from "${dev.name}".` : `Deleted ${r.removed} games from "${dev.name}".`);
  if (r.errors.length) toast(r.errors.slice(0, 3).join("\n"), true);
  await reload();
}

// ---------- right-click menu ----------
const ctx = el("div", { id: "ctx", class: "ctx", hidden: true });
document.body.append(ctx);
function closeMenu() { ctx.hidden = true; ctx.replaceChildren(); }
document.addEventListener("mousedown", (e) => { if (!ctx.hidden && !ctx.contains(e.target)) closeMenu(); });
document.addEventListener("keydown", (e) => { if (e.key === "Escape" && !ctx.hidden) { e.stopPropagation(); closeMenu(); } }, true);
window.addEventListener("blur", closeMenu);
window.addEventListener("resize", closeMenu);
document.addEventListener("scroll", closeMenu, true);
// No browser menu anywhere except in text fields.
document.addEventListener("contextmenu", (e) => { if (!e.target.closest("input, textarea")) e.preventDefault(); });

function mi(label, { icon, onclick, disabled, checked, hint, danger, sub } = {}) {
  const row = el("div", { class: "mi" + (disabled ? " off" : "") + (danger ? " danger" : "") + (sub ? " has-sub" : "") },
    el("span", { class: "mi-ic" }, checked ? el("span", { class: "check", text: "✓" }) : icon ? ic(icon) : null),
    el("span", { class: "mi-l", text: label }),
    hint ? el("span", { class: "mi-h", text: hint }) : null,
    sub ? el("span", { class: "mi-arrow", text: "›" }) : null,
    sub ? el("div", { class: "ctx sub" }, sub) : null);
  if (onclick && !disabled) row.addEventListener("click", async (e) => {
    e.stopPropagation();
    closeMenu();
    try { await onclick(); } catch (_) { /* call() already showed the error */ }
  });
  return row;
}
const sep = () => el("div", { class: "msep" });

async function patchGames(ids, patch) {
  for (const id of ids) replaceGame(await call("update_game", { id, patch }));
  render();
}

function onCardMenu(e, g) {
  e.preventDefault();
  if (!state.selected.has(g.id)) { state.selected = new Set([g.id]); state.focus = g.id; render(); }
  const ids = [...state.selected];
  const games = ids.map((id) => state.games.find((x) => x.id === id)).filter(Boolean);
  const many = games.length > 1;
  const n = many ? ` (${games.length})` : "";
  const con = state.console;
  const onCon = con && games.some((x) => x.devices.includes(con.device.id));
  const same = (f) => games.every((x) => f(x) === f(games[0])) ? f(games[0]) : undefined;
  const status = same((x) => x.status), rating = same((x) => x.rating);
  const apps = games.every(isApp);

  const items = [
    el("div", { class: "mhead", text: many ? `${games.length} games` : g.title }),
    apps ? null : mi(con ? `Send to ${con.device.name}${n}` : "Send to console", { icon: "upload", disabled: !con || state.sending, onclick: () => sendGames(ids),
      hint: con ? "" : "not connected" }),
    onCon && !apps ? mi(`Delete from ${con.device.name}${n}`, { icon: "trash", danger: true, onclick: () => removeFromConsole(ids) }) : null,
    apps ? null : mi(`Back up saves${n}`, { icon: "download", disabled: !con, onclick: () => backupSaves(ids) }),
    apps ? null : mi(con ? `Put latest saves on ${con.device.name}${n}` : "Put latest saves on console", { icon: "upload", disabled: !con,
      onclick: () => putLatestSaves(games) }),
    sep(),
    mi("Status", { icon: "chart", sub: state.info.statuses.map((s) =>
      mi(`${STATUS_ICONS[s]}  ${STATUS_LABELS[s]}`, { checked: status === s, onclick: () => patchGames(ids, { status: s }) })) }),
    mi("Rating", { icon: "star", sub: [
      ...[5, 4, 3, 2, 1].map((r) => mi("★".repeat(r) + "☆".repeat(5 - r), { checked: rating === r, onclick: () => patchGames(ids, { rating: r }) })),
      mi("No rating", { checked: rating === 0, onclick: () => patchGames(ids, { rating: 0 }) })] }),
    state.devices.length ? mi("Installed on", { icon: "console", sub: state.devices.map((d) => {
      const all = games.every((x) => x.devices.includes(d.id));
      return mi(d.name, { checked: all, onclick: async () => { await call("set_on_device", { ids, device: d.id, on: !all }); await reload(); } });
    }) }) : null,
    sep(),
    mi(`Find cover and info${n}`, { icon: "search", disabled: state.scraping, onclick: () => scrapeGames(ids, true) }),
    mi("Pick cover from catalog…", { icon: "catalog", disabled: !g.system, onclick: () => openCatalog(g, ids) }),
    many ? null : mi("Use cover from disk…", { icon: "image", onclick: () => pickCover(g) }),
    sep(),
    many ? null : mi("Show in folder", { icon: "folder", onclick: () => T.opener.revealItemInDir(g.path) }),
    mi(many ? "Copy titles" : "Copy title", { icon: "copy", onclick: async () => { await navigator.clipboard.writeText(games.map((x) => x.title).join("\n")); toast("Copied"); } }),
    mi(many ? "Copy file paths" : "Copy file path", { icon: "copy", onclick: async () => { await navigator.clipboard.writeText(games.map((x) => x.path).join("\n")); toast("Copied"); } }),
  ].filter(Boolean);
  ctx.replaceChildren(...items);
  ctx.hidden = false;
  // Keep the menu on screen; open submenus to the left near the right edge.
  const w = ctx.offsetWidth, h = ctx.offsetHeight;
  const x = Math.min(e.clientX, innerWidth - w - 6), y = Math.min(e.clientY, innerHeight - h - 6);
  ctx.style.left = x + "px"; ctx.style.top = Math.max(6, y) + "px";
  ctx.classList.toggle("flip", x + w + 200 > innerWidth);
}

// ---------- progress panel ----------
const LEDS = 36;
$(".leds").append(...Array.from({ length: LEDS }, () => el("i")));
const hud = {
  box: $("#progress"),
  timer: null,
  show(title, opts = {}) {
    clearTimeout(this.timer);
    const b = this.box;
    b.className = "hud" + (opts.thumb ? " with-thumb" : "");
    b.hidden = false;
    b.querySelector(".hud-title").textContent = title;
    b.querySelector(".hud-thumb").hidden = !opts.thumb;
    b.querySelector(".hud-thumb").replaceChildren();
    this.set({ text: opts.text || "", sub: "", done: 0, total: 0 });
  },
  set({ done, total, text, sub }) {
    const b = this.box;
    if (text !== undefined) b.querySelector(".hud-text").textContent = text;
    if (sub !== undefined) b.querySelector(".hud-sub").textContent = sub;
    if (done === undefined) return;
    const pad = (n) => String(n).padStart(String(total || n).length, "0");
    b.querySelector(".hud-count").textContent = total ? `${pad(done)}/${total}` : done ? String(done) : "";
    b.classList.toggle("sweep", !total);
    const lit = total ? Math.round((Math.min(done, total) / total) * LEDS) : 0;
    b.querySelectorAll(".leds i").forEach((led, i) => led.classList.toggle("on", i < lit));
  },
  thumb(url) {
    const t = this.box.querySelector(".hud-thumb");
    const img = el("img", { src: url, alt: "" });
    img.addEventListener("load", () => { t.replaceChildren(img); });
  },
  // Light the whole bar green for a moment, then slide away. The panel never blocks clicks.
  done(text, sub) {
    const b = this.box;
    b.classList.remove("sweep");
    b.classList.add("complete");
    b.querySelector(".hud-title").textContent = "Complete";
    if (text) b.querySelector(".hud-text").textContent = text;
    if (sub !== undefined) b.querySelector(".hud-sub").textContent = sub;
    b.querySelectorAll(".leds i").forEach((led) => led.classList.add("on"));
    this.timer = setTimeout(() => this.hide(), 1100);
  },
  hide() { clearTimeout(this.timer); this.box.hidden = true; },
};

// ---------- saves ----------
function savesBlock(g, ids) {
  const list = el("div", { class: "save-list" }, el("div", { class: "hint", text: "…" }));
  const backup = ibtn("download", {
    disabled: !state.console,
    title: state.console ? `Copy saves and save states from "${state.console.device.name}" to this PC` : "Connect a console first",
    onclick: () => backupSaves(ids),
  }, ids.length > 1 ? `Back up saves (${ids.length})` : "Back up from console");
  const box = el("div", { class: "saves" }, el("div", { class: "save-tools" }, backup), list);
  loadBackups(g, list);
  return el("div", { class: "field" }, el("label", { text: "Saves" }), box);
}

// Slot of a save-state preview, or null if the file is not one:
// TortOS <rom>.<slot>.bmp, RetroArch <stem>.state<N>.png, DraStic <stem>_<N>.dss.bmp
function shotLabel(path) {
  if (!path.startsWith("states/") || !/\.(bmp|png)$/.test(path)) return null;
  const m = path.match(/\.state\.?(auto|\d*)\.png$/) || path.match(/_(\d+)\.dss\b.*$/) || path.match(/\.(auto|\d+)\.bmp$/);
  return !m ? "State" : m[1] === "auto" ? "Auto" : `Slot ${m[1] || 0}`;
}

function shotsRow(g, b) {
  const shots = b.files.map((f, i) => ({ label: shotLabel(f), url: T.core.convertFileSrc(`${b.id}/${i}`, "saveshot").replace(/%2F/i, "/") })).filter((s) => s.label)
    .sort((x, y) => x.label.localeCompare(y.label, "en", { numeric: true })); // Auto, Slot 1, Slot 2…
  if (!shots.length) return null;
  return el("div", { class: "shots" }, shots.map((s) => {
    const img = el("img", { src: s.url, loading: "lazy", alt: s.label });
    const btn = el("button", { class: "shot", type: "button", title: "Click to enlarge", onclick: () => {
      $("#shot-img").src = s.url;
      $("#shot-cap").textContent = `${g.title} · ${s.label} · ${fmtDate(b.created_at)}`;
      $("#shot-dlg").showModal();
    } }, img, el("span", { text: s.label }));
    img.addEventListener("error", () => btn.remove());
    return btn;
  }));
}
$("#shot-dlg").addEventListener("click", () => $("#shot-dlg").close());

async function loadBackups(g, list) {
  let rows;
  try { rows = await call("list_save_backups", { gameId: g.id }); } catch (_) { return; }
  if (state.focus !== g.id) return;
  if (!rows.length) {
    list.replaceChildren(el("div", { class: "hint", text: "No backups yet." }));
    return;
  }
  list.replaceChildren(...rows.map((b, i) => {
    const states = b.files.filter((f) => f.startsWith("states/") && !shotLabel(f)).length;
    const battery = b.files.filter((f) => f.startsWith("saves/")).length;
    const what = [battery ? `${battery} save${battery > 1 ? "s" : ""}` : "", states ? `${states} state${states > 1 ? "s" : ""}` : ""].filter(Boolean).join(", ");
    return el("div", { class: "save-item" }, el("div", { class: "save-row" + (i === 0 ? " latest" : "") },
      el("div", { class: "when" },
        el("b", { text: fmtDate(b.created_at) }),
        el("span", { text: [b.device, what, fmtSize(b.bytes), b.note].filter(Boolean).join(" · "), title: b.files.join("\n") })),
      ibtn("upload", { title: state.console ? `Put on "${state.console.device.name}"` : "Connect a console first",
        disabled: !state.console, onclick: () => putSaves([{ g, b }]) }),
      ibtn("folder", { title: "Show backup folder",
        onclick: async () => T.opener.revealItemInDir(await call("save_backup_dir", { backupId: b.id })).catch((e) => toast(String(e), true)) }),
      ibtn("x", { class: "x", title: "Delete this backup",
        onclick: async () => {
          if (!(await T.dialog.ask(`Delete the backup from ${fmtDate(b.created_at)}?`, { title: "Delete backup", kind: "warning", okLabel: "Delete", cancelLabel: "Cancel" }))) return;
          await call("delete_save_backup", { backupId: b.id });
          loadBackups(g, list);
        } })), shotsRow(g, b));
  }));
}

async function backupSaves(ids) {
  if (!state.console) { openConsole(); toast("Connect to a console first", true); return; }
  hud.show("Backing up saves", { text: "Reading saves on the console…" });
  try {
    const r = await call("backup_saves", { ids });
    let msg = r.saved ? `Backed up ${r.saved} game${r.saved > 1 ? "s" : ""}: ${r.files} files, ${fmtSize(r.bytes)}.` : "No new saves to back up.";
    if (r.unchanged) msg += `\nUnchanged since the last backup: ${r.unchanged}.`;
    if (ids.length && r.empty) msg += `\nNo saves on the console: ${r.empty}.`;
    if (r.other_files) msg += `\nSaves of games not in the library: ${r.other_files} (kept in save-backups/_other).`;
    toast(msg);
  } finally {
    hud.hide();
    renderDetails();
  }
}

// The newest backup of each game made on another console.
async function putLatestSaves(games) {
  const con = state.console.device, items = [], none = [];
  for (const g of games) {
    const rows = (await call("list_save_backups", { gameId: g.id })).filter((b) => b.note !== "before restore");
    const b = rows.find((x) => x.device_id !== con.id);
    if (b) items.push({ g, b, newer: rows[0] !== b }); else none.push(g.title);
  }
  if (!items.length) { toast("No backups from another console. Connect that console and back up its saves first.", true); return; }
  await putSaves(items, none);
}

// Shows exactly what will be written where, then copies after a confirmation.
async function putSaves(items, none = []) {
  const con = state.console.device.name, dlg = $("#xfer-dlg"), go = $("#xfer-go"), box = $("#xfer-states");
  let plans = [], run = 0;
  const load = async () => {
    const mine = ++run;
    go.disabled = true;
    $("#xfer-list").replaceChildren(el("div", { class: "hint", text: "Looking at the console…" }));
    const next = [];
    for (const it of items) {
      try { next.push({ ...it, p: await T.core.invoke("plan_transfer", { backupId: it.b.id, withStates: box.checked }) }); }
      catch (e) { next.push({ ...it, error: String(e) }); }
      if (mine !== run || !dlg.open) return;
    }
    plans = next;
    $("#xfer-states-wrap").hidden = !plans.some((x) => x.p && x.p.states_possible);
    $("#xfer-list").replaceChildren(...plans.map(xferItem), ...(none.length
      ? [el("div", { class: "xfer-item" }, el("p", { class: "hint", text: `No backup from another console: ${none.join(", ")}.` }))] : []));
    go.disabled = !plans.some((x) => x.p && x.p.writes.length);
  };
  $("#xfer-title").textContent = `Put saves on ${con}`;
  $("#xfer-sub").textContent = items.length > 1 ? `${items.length} games` : "";
  box.checked = false;
  $("#xfer-states-wrap").hidden = true;
  box.onchange = load;
  go.onclick = async () => {
    const good = plans.filter((x) => x.p && x.p.writes.length), withStates = box.checked;
    dlg.close();
    hud.show("Copying saves", { text: "" });
    let files = 0;
    const failed = [];
    for (const [i, x] of good.entries()) {
      hud.set({ done: i + 1, total: good.length, text: x.g.title });
      try {
        files += await T.core.invoke("apply_transfer", { backupId: x.b.id, withStates, writes: x.p.writes.map((w) => w.shown), remove: x.p.remove });
      } catch (e) { failed.push(`${x.g.title}: ${e}`); }
    }
    hud.hide();
    toast([files ? `Copied ${files} file${files > 1 ? "s" : ""} to "${con}".` : "", ...failed].filter(Boolean).join("\n"), !!failed.length);
    renderDetails();
  };
  dlg.showModal();
  await load();
}

function xferItem({ g, b, p, error, newer }) {
  const notes = [...(newer ? [`"${state.console.device.name}" has a newer backup of its own for this game.`] : []), ...(p ? p.notes : [])];
  if (p && !p.writes.length) notes.push("Nothing to copy.");
  return el("div", { class: "xfer-item" },
    el("b", { text: g.title }), el("span", { class: "xfer-from", text: ` ${b.device || "?"} · ${fmtDate(b.created_at)}` }),
    error ? el("p", { class: "xfer-err", text: error }) : null,
    p ? p.writes.map((w) => el("div", { class: "xfer-file" }, el("span", { class: "xfer-tag", text: w.replaces ? "replace" : "new" }),
      el("span", { text: w.shown + (w.app ? `  (${w.app})` : "") }))) : null,
    p ? p.remove.map((r) => el("div", { class: "xfer-file" }, el("span", { class: "xfer-tag del", text: "remove" }),
      el("span", { text: `${r}  (automatic state: the console would resume it instead of the copied save)` }))) : null,
    notes.map((t) => el("p", { class: "hint", text: t })));
}

T.event.listen("save-progress", ({ payload: p }) => {
  hud.set({ done: p.done + 1, total: p.total, text: p.title });
});

// ---------- console dialog ----------
function setConsole(info) {
  state.console = info;
  const pill = $("#btn-console");
  pill.className = "console-pill " + (info ? "on" : "off");
  pill.textContent = info ? `● ${info.device.name}` : "● Console";
  $("#console-off").hidden = !!info;
  $("#console-on").hidden = !info;
  if (info) {
    $("#c-devname").textContent = info.device.name;
    $("#c-base").textContent = info.base;
    $("#c-folders").textContent = info.rom_folders.length
      ? "ROM folders on the console: " + info.rom_folders.join(", ") : "";
  }
  render();
}
function fillConsoleForm() {
  const id = Number($("#c-device").value);
  const d = devById(id);
  $("#c-name-wrap").hidden = id !== 0;
  $("#c-host").value = d ? d.host : "";
}
function openConsole() {
  const tortos = state.devices.filter((d) => d.kind === "tortos");
  const sel = $("#c-device");
  sel.replaceChildren(...tortos.map((d) => el("option", { value: d.id, text: d.name })),
    el("option", { value: 0, text: "＋ New network console…" }));
  const last = Number(state.settings.last_device || 0);
  sel.value = String(tortos.some((d) => d.id === last) ? last : (tortos[0]?.id ?? 0));
  fillConsoleForm();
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
    const info = await call("console_connect", {
      deviceId: Number($("#c-device").value), name: $("#c-name").value.trim(), host, pin });
    state.settings.last_device = String(info.device.id);
    call("set_setting", { key: "last_device", value: String(info.device.id) });
    state.devices = await call("list_devices");
    setConsole(info);
    toast(`Connected: ${info.device.name}`);
  } finally {
    btn.disabled = false; btn.textContent = "Connect";
  }
}

// ---------- cover from the libretro catalog ----------
let catTimer = null, catCtx = null;
function openCatalog(g, ids) {
  catCtx = { g, ids };
  const sys = sysByFolder(g.system);
  $("#cat-for").textContent = (ids.length > 1 ? `For ${ids.length} selected games. ` : "") +
    `System: ${sys ? sys.name : g.system}. Click a cover to use it.`;
  // Start from the title's first words: "Policenauts_SegaSat_D1" -> "Policenauts".
  $("#cat-q").value = g.title.replace(/[_\-].*$/, "").trim() || g.title;
  $("#catalog-dlg .msg").textContent = "";
  $("#catalog-dlg").showModal();
  $("#cat-q").select();
  runCatalogSearch();
}
async function runCatalogSearch() {
  const q = $("#cat-q").value.trim(), box = $("#cat-results");
  if (q.length < 2) { box.replaceChildren(el("div", { class: "hint", text: "Type at least 2 letters" })); return; }
  box.replaceChildren(el("div", { class: "hint", text: "Searching…" }));
  let hits;
  try { hits = await invoke("catalog_search", { system: catCtx.g.system, query: q }); }
  catch (e) { box.replaceChildren(el("div", { class: "hint", text: String(e) })); return; }
  if (q !== $("#cat-q").value.trim()) return; // a newer search is on its way
  if (!hits.length) { box.replaceChildren(el("div", { class: "hint", text: "Nothing found. Try a single word from the title." })); return; }
  box.replaceChildren(...hits.map((h) => {
    const img = el("img", { src: h.url, loading: "lazy", alt: "" });
    img.addEventListener("error", () => { if (img.src !== h.mirror_url) img.src = h.mirror_url; }, { once: false });
    return el("div", { class: "cat-item", title: h.name, onclick: () => applyCatalog(h) },
      el("div", { class: "pic" }, img), el("div", { class: "nm", text: h.name }));
  }));
}
async function applyCatalog(h) {
  $("#catalog-dlg .msg").textContent = "";
  $("#cat-results").style.opacity = ".5";
  try {
    await call("apply_catalog_cover", { ids: catCtx.ids, remote: h.remote, name: h.name });
    $("#catalog-dlg").close();
    toast(`Cover: ${h.name}`);
    await reload();
  } finally {
    $("#cat-results").style.opacity = "";
  }
}
$("#cat-q").addEventListener("input", () => { clearTimeout(catTimer); catTimer = setTimeout(runCatalogSearch, 300); });
$("#cat-q").addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); clearTimeout(catTimer); runCatalogSearch(); } });

// ---------- settings dialog ----------
function renderSettings() {
  $("#roots").replaceChildren(...(state.roots.length ? state.roots.map((p) =>
    el("div", { class: "item" }, el("span", { class: "path", text: p }),
      el("button", { class: "x", type: "button", title: "Remove folder from the library", text: "✕",
        onclick: async () => { state.roots = await call("remove_root", { path: p }); renderSettings(); state.rootsChanged = true; } })))
    : [el("div", { class: "empty-row", text: "No folders yet" })]));

  $("#devices").replaceChildren(...(state.devices.length ? state.devices.map((d) => {
    const name = el("input", { value: d.name, title: "Name" });
    const kind = el("select", {}, el("option", { value: "other", text: "Other", selected: d.kind !== "tortos" }),
      el("option", { value: "tortos", text: "TortOS / Android companion", selected: d.kind === "tortos" }));
    const host = el("input", { value: d.host, placeholder: "address", title: "Over The Hare address", style: "max-width:130px" });
    host.hidden = d.kind !== "tortos";
    const save = async () => {
      await call("save_device", { device: { id: d.id, name: name.value, kind: kind.value, host: host.value } });
      await reload(); renderSettings();
    };
    for (const x of [name, kind, host]) x.addEventListener("change", save);
    const n = state.games.filter((g) => g.devices.includes(d.id)).length;
    return el("div", { class: "item" },
      el("span", { class: "dot", style: `background:${devColor(d)}` }), name, kind, host,
      el("button", { class: "x", type: "button", title: `Delete console (marks on ${n} games will be lost)`, text: "✕",
        onclick: async () => {
          await call("delete_device", { id: d.id });
          if (state.console?.device.id === d.id) setConsole(null);
          await reload(); renderSettings();
        } }));
  }) : [el("div", { class: "empty-row", text: "No consoles yet" })]));
}
$("#s-enhance").addEventListener("change", async (e) => {
  state.settings.enhance_covers = e.target.checked ? "1" : "0";
  renderGrid(); renderDetails();
  await call("set_setting", { key: "enhance_covers", value: state.settings.enhance_covers });
});
function openSettings() {
  $("#s-enhance").checked = enhanceOn();
  state.rootsChanged = false;
  renderSettings();
  $("#settings-dlg").showModal();
}
$("#s-add-root").addEventListener("click", async () => { if (await addRoot()) state.rootsChanged = true; });
$("#d-add").addEventListener("click", async () => {
  const name = $("#d-name").value.trim();
  if (!name) { $("#d-name").focus(); return; }
  await call("save_device", { device: { id: 0, name, kind: $("#d-kind").value, host: "" } });
  $("#d-name").value = "";
  await reload(); renderSettings();
});
$("#d-name").addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); $("#d-add").click(); } });
$("#settings-dlg").addEventListener("close", () => { if (state.rootsChanged) scan(); });
$("#c-device").addEventListener("change", fillConsoleForm);

async function withButton(btn, busyText, fn) {
  const lbl = btn.querySelector(".lbl") || btn;
  const old = lbl.textContent;
  btn.disabled = true; lbl.textContent = busyText;
  try { await fn(); } finally { btn.disabled = false; lbl.textContent = old; }
}

$("#c-connect").addEventListener("click", connectConsole);
$("#c-pin").addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); connectConsole(); } });
$("#c-disconnect").addEventListener("click", async () => { await call("console_disconnect"); setConsole(null); });
$("#c-refresh").addEventListener("click", (e) => withButton(e.currentTarget, "Checking…", async () => {
  const n = await call("console_refresh");
  toast(`Found ${n} library games on "${state.console.device.name}"`);
  await reload();
}));
$("#c-apps").addEventListener("click", (e) => withButton(e.currentTarget, "Asking the handheld…", async () => {
  const apps = await call("console_apps");
  const box = $("#apps-list");
  const onlyGames = $("#apps-games");
  const draw = () => {
    const shown = apps.filter((a) => !onlyGames.checked || a.game);
    box.replaceChildren(...(shown.length ? shown.map((a) => el("label", { class: "app-row" + (a.in_library ? " have" : "") },
      el("input", { type: "checkbox", value: a.package, checked: a.game && !a.in_library, disabled: a.in_library }),
      el("img", { "data-pkg": a.package, alt: "" }),
      el("span", { class: "app-name", text: a.label }),
      el("span", { class: "app-pkg", text: a.in_library ? "in library" : a.package })))
      : [el("p", { class: "hint", text: "Android does not mark any app here as a game. Untick the filter to see all apps." })]));
  };
  const icons = async () => {
    for (const img of box.querySelectorAll("img[data-pkg]")) {
      if (img.src && img.src.startsWith("blob:")) continue;
      try {
        const bytes = await call("console_app_icon", { package: img.dataset.pkg });
        if (bytes) img.src = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: "image/png" }));
      } catch { /* no icon */ }
    }
  };
  onlyGames.onchange = () => { draw(); icons(); };
  draw(); icons();
  $("#apps-msg").textContent = "";
  $("#console-dlg").close();
  $("#apps-dlg").showModal();
}));
$("#apps-import").addEventListener("click", (e) => withButton(e.currentTarget, "Importing…", async () => {
  const packages = [...document.querySelectorAll("#apps-list input:checked:not(:disabled)")].map((i) => i.value);
  if (!packages.length) { $("#apps-msg").textContent = "Tick the games to add."; return; }
  const n = await call("import_console_apps", { packages });
  $("#apps-dlg").close();
  toast(`Added ${n} Android game${n === 1 ? "" : "s"}`);
  await reload();
}));
$("#c-saves").addEventListener("click", () => { $("#console-dlg").close(); backupSaves([]); });
$("#c-stats").addEventListener("click", (e) => withButton(e.currentTarget, "Downloading library.db…", async () => {
  const r = await call("import_stats");
  let msg = `${r.sessions} sessions, ${r.matched} matched to the library.`;
  if (r.unmatched_roms.length) msg += `\nNot in the library: ${r.unmatched_roms.slice(0, 5).join(", ")}${r.unmatched_roms.length > 5 ? "…" : ""}`;
  toast(msg);
  await reload();
}));

// ---------- wiring ----------
$("#btn-settings").addEventListener("click", openSettings);
$("#btn-folder-empty").addEventListener("click", addRootAndScan);
$("#btn-scan").addEventListener("click", () => (state.roots.length ? scan() : addRootAndScan()));
$("#btn-console").addEventListener("click", openConsole);
$("#btn-scrape").addEventListener("click", () => scrapeGames([], false));
$("#btn-send-selected").addEventListener("click", () => sendGames([...state.selected]));
$("#search").addEventListener("input", (e) => { state.search = e.target.value; renderGrid(); });
$("#sort").addEventListener("change", (e) => {
  state.sort = e.target.value;
  call("set_setting", { key: "sort", value: state.sort });
  doorsSwap(() => { renderGrid(); $("#grid").scrollTop = 0; });
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && document.activeElement === document.body) { state.selected.clear(); state.focus = null; render(); }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") { e.preventDefault(); $("#search").focus(); }
});

// Wait until the fonts and the covers in view are decoded, show the (hidden) window,
// and only then slide the doors open, so the animation runs on an idle page.
async function openBootDoors() {
  const boot = $("#boot");
  const imgs = [...document.querySelectorAll("#grid img")].slice(0, 80);
  imgs.forEach((i) => { i.loading = "eager"; });
  await Promise.race([
    Promise.all([document.fonts.ready, ...imgs.map((i) => i.decode().catch(() => {}))]),
    sleep(2500),
  ]);
  try { await call("show_main"); } catch (_) {}
  if (calmMotion.matches) { boot.remove(); return; }
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  await sleep(120);
  boot.classList.add("open");
  boot.addEventListener("transitionend", () => boot.remove(), { once: true });
  setTimeout(() => boot.remove(), 1500);
}

(async function init() {
  state.info = await call("app_info");
  state.settings = await call("get_settings");
  if (state.settings.sort) { state.sort = state.settings.sort; $("#sort").value = state.sort; }
  try { await reload(); }
  finally { await openBootDoors(); }
})();
