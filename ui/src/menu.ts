// Right-click menu on games.
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { call } from "./api";
import { openCatalog } from "./catalog";
import { canCombine, openCombine, splitDiscs } from "./combine";
import { openJoin } from "./discs";
import { el, present } from "./dom";
import { STATUS_ICONS, STATUS_LABELS } from "./format";
import { downloadManuals, openManual, patchGames, pickCover, removeFromConsole, scrapeGames, searchManualOnline, sendGames } from "./games";
import { ic, type IconName } from "./icons";
import { reload, render } from "./render";
import { backupSaves } from "./saves";
import { gameById, isApp, state } from "./state";
import { toast } from "./toast";
import { putLatestSaves } from "./transfer";
import type { Game } from "./types";
import { walkthroughRows } from "./walkthroughs";

const ctx = el("div", { id: "ctx", class: "ctx", hidden: true });

function closeMenu(): void { ctx.hidden = true; ctx.replaceChildren(); }

export function initMenu(): void {
  document.body.append(ctx);
  document.addEventListener("mousedown", (e) => { if (!ctx.hidden && !ctx.contains(e.target as Node)) closeMenu(); });
  document.addEventListener("keydown", (e) => { if (e.key === "Escape" && !ctx.hidden) { e.stopPropagation(); closeMenu(); } }, true);
  window.addEventListener("blur", closeMenu);
  window.addEventListener("resize", closeMenu);
  document.addEventListener("scroll", closeMenu, true);
  // No browser menu anywhere except in text fields.
  document.addEventListener("contextmenu", (e) => {
    if (!(e.target instanceof Element && e.target.closest("input, textarea"))) e.preventDefault();
  });
}

interface ItemOptions {
  icon?: IconName;
  onclick?: () => unknown;
  disabled?: boolean;
  checked?: boolean;
  hint?: string;
  danger?: boolean;
  sub?: HTMLElement[];
}

export function item(label: string, { icon, onclick, disabled, checked, hint, danger, sub }: ItemOptions = {}): HTMLElement {
  const row = el("div", { class: "mi" + (disabled ? " off" : "") + (danger ? " danger" : "") + (sub ? " has-sub" : "") },
    el("span", { class: "mi-ic" }, checked ? el("span", { class: "check", text: "✓" }) : icon ? ic(icon) : null),
    el("span", { class: "mi-l", text: label }),
    hint ? el("span", { class: "mi-h", text: hint }) : null,
    sub ? el("span", { class: "mi-arrow", text: "›" }) : null,
    sub ? el("div", { class: "ctx sub" }, sub) : null);
  if (onclick && !disabled) row.addEventListener("click", async (e) => {
    e.stopPropagation();
    closeMenu();
    try { await onclick(); } catch { /* call() already showed the error */ }
  });
  return row;
}
const separator = () => el("div", { class: "msep" });

/** Through the app, not navigator.clipboard: WebView2 can ask for leave to read the clipboard for that. */
async function copy(text: string): Promise<void> {
  try { await writeText(text); } catch (e) { toast(String(e), true); return; }
  toast("Copied");
}

export function openGameMenu(e: MouseEvent, g: Game): void {
  e.preventDefault();
  if (!state.selected.has(g.id)) {
    state.selected = new Set([g.id]);
    // An open panel follows, a closed one stays closed: opening it would move the cards from under the menu.
    if (state.focus !== null) state.focus = g.id;
    render();
  }
  const ids = [...state.selected];
  const games = ids.map(gameById).filter(present);
  const many = games.length > 1;
  const n = many ? ` (${games.length})` : "";
  const con = state.console?.device;
  const onCon = con && games.some((x) => x.devices.includes(con.id));
  /** The value all selected games share, if they do. */
  const same = <K extends keyof Game>(key: K): Game[K] | undefined => games.every((x) => x[key] === g[key]) ? g[key] : undefined;
  const status = same("status"), rating = same("rating");
  const apps = games.every(isApp);

  showMenu(e.clientX, e.clientY, [
    el("div", { class: "mhead", text: many ? `${games.length} games` : g.title }),
    apps ? null : item(con ? `Send to ${con.name}${n}` : "Send to console", { icon: "upload", disabled: !con || state.sending,
      onclick: () => sendGames(ids), hint: con ? "" : "not connected" }),
    onCon && !apps ? item(`Delete from ${con.name}${n}`, { icon: "trash", danger: true, onclick: () => removeFromConsole(ids) }) : null,
    apps ? null : item(`Back up saves${n}`, { icon: "download", disabled: !con, onclick: () => backupSaves(ids) }),
    apps ? null : item(con ? `Put latest saves on ${con.name}${n}` : "Put latest saves on console", { icon: "upload", disabled: !con,
      onclick: () => putLatestSaves(games) }),
    separator(),
    item("Status", { icon: "chart", sub: state.info.statuses.map((s) =>
      item(`${STATUS_ICONS[s]}  ${STATUS_LABELS[s]}`, { checked: status === s, onclick: () => patchGames(ids, { status: s }) })) }),
    item("Rating", { icon: "star", sub: [
      ...[5, 4, 3, 2, 1].map((r) => item("★".repeat(r) + "☆".repeat(5 - r), { checked: rating === r, onclick: () => patchGames(ids, { rating: r }) })),
      item("No rating", { checked: rating === 0, onclick: () => patchGames(ids, { rating: 0 }) })] }),
    state.devices.length ? item("Installed on", { icon: "console", sub: state.devices.map((d) => {
      const all = games.every((x) => x.devices.includes(d.id));
      return item(d.name, { checked: all, onclick: async () => { await call("set_on_device", { ids, device: d.id, on: !all }); await reload(); } });
    }) }) : null,
    separator(),
    item(`Find cover and info${n}`, { icon: "search", disabled: state.scraping, onclick: () => scrapeGames(ids, true) }),
    item("Pick cover from catalog…", { icon: "catalog", disabled: !g.system, onclick: () => openCatalog(g, ids) }),
    many ? null : item("Use cover from disk…", { icon: "image", onclick: () => pickCover(g) }),
    apps ? null : many || !g.manual
      ? item(`Download manual${many ? "s" : ""}${n}`, { icon: "book", disabled: state.manuals, onclick: () => downloadManuals(ids) })
      : item("Open manual", { icon: "book", onclick: () => openManual(g) }),
    many || apps ? null : item("Search manual online", { icon: "search", onclick: () => searchManualOnline(g) }),
    many ? null : item("Walkthrough", { icon: "route", sub: walkthroughRows(g) }),
    canCombine(games) ? item(`Combine into one game${n}…`, { icon: "disc", onclick: () => openCombine(games) }) : null,
    !many && g.combined ? item("Split into separate discs…", { icon: "disc", onclick: () => splitDiscs(g) }) : null,
    games.some((x) => /\.(cue|ccd|m3u)$/i.test(x.file_name)) ? item(`Convert disc to _mixed (.bin + .cue)${n}…`, { icon: "disk", disabled: state.joining, onclick: () => openJoin(ids) }) : null,
    separator(),
    many ? null : item("Show in folder", { icon: "folder", onclick: () => revealItemInDir(g.path) }),
    item(many ? "Copy titles" : "Copy title", { icon: "copy", onclick: () => copy(games.map((x) => x.title).join("\n")) }),
    item(many ? "Copy file paths" : "Copy file path", { icon: "copy", onclick: () => copy(games.map((x) => x.path).join("\n")) }),
  ].filter(present));
}

export function showMenu(left: number, top: number, rows: HTMLElement[]): void {
  ctx.replaceChildren(...rows);
  ctx.hidden = false;
  // Keep the menu on screen; open submenus to the left near the right edge.
  const w = ctx.offsetWidth, h = ctx.offsetHeight;
  const x = Math.min(left, innerWidth - w - 6), y = Math.min(top, innerHeight - h - 6);
  ctx.style.left = x + "px"; ctx.style.top = Math.max(6, y) + "px";
  ctx.classList.toggle("flip", x + w + 200 > innerWidth);
}
