// Things done to games: scanning folders, covers, scraping, manuals, sending to and deleting from the console.
import { ask, open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { call, coverSrc, on } from "./api";
import { consoleTrouble, openConsole } from "./console";
import { renderDetails } from "./details";
import { $, present } from "./dom";
import { fmtRoom } from "./format";
import { hud } from "./hud";
import { setLabel } from "./icons";
import { reload, render } from "./render";
import { renderSettings } from "./settings";
import { roomThere } from "./space";
import { gameById, isApp, replaceGame, state } from "./state";
import { toast } from "./toast";
import type { Game, GamePatch } from "./types";

// ---------- folders and scanning ----------
export async function addRoot(): Promise<boolean> {
  const dir = await open({ directory: true, title: "Games folder" });
  if (!dir) return false;
  state.roots = await call("add_root", { path: dir });
  renderSettings();
  return true;
}
export async function addRootAndScan(): Promise<void> { if (await addRoot()) await scan(); }

export async function scan(): Promise<void> {
  const btn = $<HTMLButtonElement>("#btn-scan");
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

on("scan-progress", (p) => {
  if (p.phase === "walk") hud.set({ done: 0, total: 0, text: p.label || "…", sub: `${p.done} files checked · ${p.found} games so far` });
  else hud.set({ done: p.done, total: p.total, text: p.label, sub: "Adding to the library" });
});

// ---------- edits ----------
export async function pickCover(g: Game): Promise<void> {
  const file = await open({
    title: "Cover for " + g.title,
    filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp"] }],
  });
  if (file) await setCover(g, file);
}

/** An empty `src` removes the cover. */
export async function setCover(g: Game, src: string): Promise<void> {
  replaceGame(await call("set_cover", { id: g.id, src }));
  render();
}

export async function patchGames(ids: number[], patch: GamePatch): Promise<void> {
  for (const id of ids) replaceGame(await call("update_game", { id, patch }));
  render();
}

// ---------- scraping ----------
let tally = { covers: 0, meta: 0, miss: 0 };

/** No ids means every game that was not scraped yet. */
export async function scrapeGames(ids: number[], force: boolean): Promise<void> {
  if (state.scraping) return;
  state.scraping = true; renderDetails();
  const btn = $<HTMLButtonElement>("#btn-scrape");
  btn.disabled = true;
  tally = { covers: 0, meta: 0, miss: 0 };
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

on("scrape-progress", (p) => {
  if (p.game_id == null) { hud.set({ done: p.done, total: p.total, text: p.title }); return; }
  if (p.cover) { tally.covers++; hud.thumb(coverSrc(p.game_id) + "?v=" + Date.now()); }
  if (p.meta) tally.meta++;
  if (!p.cover && !p.meta) tally.miss++;
  hud.set({ done: p.done, total: p.total, sub: `Covers ${tally.covers} · Info ${tally.meta} · Not found ${tally.miss}` });
});

// ---------- manuals ----------
let manualTally = { found: 0, miss: 0 };

export async function downloadManuals(selected: number[]): Promise<void> {
  const ids = selected.filter((id) => { const g = gameById(id); return g && !isApp(g); });
  if (state.manuals || !ids.length) return;
  state.manuals = true; renderDetails();
  manualTally = { found: 0, miss: 0 };
  hud.show("Manuals", { text: "Asking ScreenScraper…" });
  let finished = false;
  try {
    const r = await call("download_manuals", { ids });
    finished = true;
    if (r.found) hud.done(r.found === 1 ? "1 manual" : `${r.found} manuals`); else hud.hide();
    const one = r.total === 1 ? gameById(ids[0]!) : undefined;
    if (one && r.found) toast(`The manual of "${one.title}" is downloaded.`);
    else if (one && r.had) toast(`"${one.title}" already has a manual.`);
    else if (one && r.not_found.length) toast(`ScreenScraper does not know "${one.title}". Try "Search manual online".`, true);
    else if (one && r.no_manual.length) toast(`ScreenScraper has no manual for "${one.title}". Try "Search manual online".`, true);
    else if (!one) {
      let msg = `Manuals: ${r.found} downloaded`;
      if (r.had) msg += `, ${r.had} already there`;
      if (r.no_manual.length) msg += `\nNo manual on ScreenScraper: ${r.no_manual.length}` + (r.no_manual.length <= 5 ? ` (${r.no_manual.join(", ")})` : "");
      if (r.not_found.length) msg += `\nGame not known to ScreenScraper: ${r.not_found.length}` + (r.not_found.length <= 5 ? ` (${r.not_found.join(", ")})` : "");
      toast(msg);
    }
    if (r.errors.length) toast(r.errors.slice(0, 3).join("\n"), true);
    if (r.stopped) toast(r.stopped, true);
    await reload();
  } finally {
    state.manuals = false;
    if (!finished) hud.hide();
    renderDetails();
  }
}

on("manual-progress", (p) => {
  if (p.game_id == null) { hud.set({ done: p.done, total: p.total, text: p.title }); return; }
  if (p.found) manualTally.found++; else manualTally.miss++;
  hud.set({ done: p.done, total: p.total, sub: `Found ${manualTally.found} · Not found ${manualTally.miss}` });
});

export async function openManual(g: Game): Promise<void> {
  try { await call("open_manual", { id: g.id }); }
  catch { await reload(); }
}

/** Manual collections that ScreenScraper does not cover, searched by title in the browser. */
export async function searchManualOnline(g: Game): Promise<void> {
  const system = g.system ? ` ${g.system}` : "";
  const q = encodeURIComponent(`${g.title}${system} manual`);
  await openUrl(`https://archive.org/search?query=${q}`).catch((e: unknown) => toast(String(e), true));
}

// ---------- console ----------
export async function sendGames(selected: number[]): Promise<void> {
  const ids = selected.filter((id) => { const g = gameById(id); return !(g && isApp(g)); });
  if (!ids.length) { toast("Android games are installed on the handheld itself", true); return; }
  if (!state.console) { openConsole(); toast("Connect to a console first", true); return; }
  const room = roomThere();
  const need = room ? await call("send_size", { ids }) : 0;
  if (room && need > room.free && !await ask(
    `This needs ${fmtRoom(need)}, but "${state.console.device.name}" has only ${fmtRoom(room.free)} free.\n\nGames that do not fit will not be sent.`,
    { title: "Not enough room", kind: "warning", okLabel: "Send what fits", cancelLabel: "Cancel" })) return;
  state.sending = true; renderDetails();
  hud.show("Uploading", { text: "Preparing…" });
  try {
    const res = await call("send_to_console", { ids });
    const ok = res.filter((r) => r.ok);
    if (ok.length) toast(ok.length === 1 ? `"${ok[0]!.title}" is on the console` : `Sent ${ok.length} games`);
    for (const note of new Set(ok.map((r) => r.note))) {
      if (note) toast(`${ok.filter((r) => r.note === note).map((r) => `"${r.title}"`).join(", ")}: ${note}`);
    }
    const bad = res.filter((r) => !r.ok);
    for (const b of bad.slice(0, 3)) toast(`«${b.title}»: ${b.error}`, true);
    if (bad.length > 3) toast(`${bad.length - 3} more games were not sent`, true);
    if (bad.length) consoleTrouble();
    await reload();
  } finally {
    state.sending = false;
    hud.hide();
    renderDetails();
  }
}

on("upload-progress", (p) => {
  hud.bytes({ ...p, done: p.sent, text: p.title, sub: p.file });
});

export async function removeFromConsole(ids: number[]): Promise<void> {
  const dev = state.console?.device;
  if (!dev) return;
  const games = ids.map(gameById).filter(present).filter((g) => g.devices.includes(dev.id));
  const [first] = games;
  if (!first) return;
  const what = games.length === 1 ? `"${first.title}"` : `${games.length} games`;
  const ok = await ask(
    `Delete ${what} from "${dev.name}"?\n\nThe ROM files and the cover are removed from the console. ` +
    `Saves and save states stay there, and the game stays in this library.`,
    { title: "Delete from console", kind: "warning", okLabel: "Delete", cancelLabel: "Cancel" });
  if (!ok) return;
  const r = await call("remove_from_console", { ids: games.map((g) => g.id) });
  if (r.removed) toast(r.removed === 1 ? `"${first.title}" deleted from "${dev.name}".` : `Deleted ${r.removed} games from "${dev.name}".`);
  if (r.errors.length) toast(r.errors.slice(0, 3).join("\n"), true);
  await reload();
}
