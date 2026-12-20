// Save backups of a game: the list in the details panel and the backup itself.
import { ask } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { call, on, saveShotSrc } from "./api";
import { openConsole } from "./console";
import { renderDetails } from "./details";
import { $, el } from "./dom";
import { fmtDate, fmtSize } from "./format";
import { hud } from "./hud";
import { ibtn } from "./icons";
import { state } from "./state";
import { toast } from "./toast";
import { putSaves } from "./transfer";
import type { Game, SaveBackup } from "./types";

export function savesBlock(g: Game, ids: number[]): HTMLElement {
  const list = el("div", { class: "save-list" }, el("div", { class: "hint", text: "…" }));
  const backup = ibtn("download", {
    disabled: !state.console,
    title: state.console ? `Copy saves and save states from "${state.console.device.name}" to this PC` : "Connect a console first",
    onclick: () => backupSaves(ids),
  }, ids.length > 1 ? `Back up saves (${ids.length})` : "Back up from console");
  void loadBackups(g, list);
  return el("div", { class: "field" }, el("label", { text: "Saves" }),
    el("div", { class: "saves" }, el("div", { class: "save-tools" }, backup), list));
}

/**
 * Slot of a save-state preview, or null if the file is not one:
 * TortOS <rom>.<slot>.bmp, RetroArch <stem>.state<N>.png, DraStic <stem>_<N>.dss.bmp,
 * PPSSPP <disc id>_<version>_<N>.jpg
 */
export function shotLabel(path: string): string | null {
  if (!path.startsWith("states/") || !/\.(bmp|png|jpg)$/.test(path)) return null;
  const m = path.match(/\.state\.?(auto|\d*)\.png$/) ?? path.match(/_(\d+)\.dss\b.*$/) ?? path.match(/\.(auto|\d+)\.bmp$/) ?? path.match(/_(\d+)\.jpg$/);
  return !m ? "State" : m[1] === "auto" ? "Auto" : `Slot ${m[1] || 0}`;
}

/** A slot's files: the picture, and the state it belongs to ("Game.1.bmp" and "Game.1.state"). */
const slotFiles = (b: SaveBackup, picture: string): number[] => {
  const stem = picture.replace(/\.[^.]+$/, "");
  return b.files.flatMap((f, i) => (f.startsWith(stem) ? [i] : []));
};

/** What is different from the backup before this one: "Auto, Slot 2, save". */
export function changesOf(b: SaveBackup): string {
  if (!b.changed) return "";
  if (b.identical) return "nothing changed since the backup before";
  const left = new Set(b.changed), what: string[] = [];
  for (const f of b.files) {
    const label = shotLabel(f), mine = label ? slotFiles(b, f).filter((i) => left.has(i)) : [];
    if (label && mine.length) { what.push(label); mine.forEach((i) => left.delete(i)); }
  }
  what.sort((x, y) => x.localeCompare(y, "en", { numeric: true }));
  const rest = [...left].map((i) => b.files[i]!);
  if (rest.some((f) => f.startsWith("saves/"))) what.push("save");
  if (rest.some((f) => f.startsWith("states/"))) what.push("states");
  return what.length ? `changed: ${what.join(", ")}` : "";
}

/** Pictures of the save states. Those that are the same in the newer backup above only come out on a click. */
function shotsRow(g: Game, b: SaveBackup): HTMLElement | null {
  const same = new Set(b.same);
  const shots = b.files
    .flatMap((f, i) => {
      const label = shotLabel(f);
      return label ? [{ label, url: saveShotSrc(b.id, i), same: slotFiles(b, f).every((j) => same.has(j)) }] : [];
    })
    .sort((x, y) => x.label.localeCompare(y.label, "en", { numeric: true })); // Auto, Slot 1, Slot 2…
  if (!shots.length) return null;
  const draw = (s: (typeof shots)[number]) => {
    const img = el("img", { src: s.url, loading: "lazy", alt: s.label });
    const btn = el("button", { class: "shot" + (s.same ? " same" : ""), type: "button", title: "Click to enlarge", onclick: () => {
      $<HTMLImageElement>("#shot-img").src = s.url;
      $("#shot-cap").textContent = `${g.title} · ${s.label} · ${fmtDate(b.created_at)}`;
      $<HTMLDialogElement>("#shot-dlg").showModal();
    } }, img, el("span", { text: s.label }));
    img.addEventListener("error", () => btn.remove());
    return btn;
  };
  const old = shots.filter((s) => s.same);
  const more: HTMLElement = el("button", { class: "shots-same", type: "button", title: "Show them",
    text: `${old.length} picture${old.length > 1 ? "s" : ""} same as in the newer backup`, onclick: () => more.replaceWith(...old.map(draw)) });
  return el("div", { class: "shots" }, shots.filter((s) => !s.same).map(draw), old.length ? more : null);
}

async function loadBackups(g: Game, list: HTMLElement): Promise<void> {
  let rows: SaveBackup[];
  try { rows = await call("list_save_backups", { gameId: g.id }); } catch { return; }
  if (state.focus !== g.id) return;
  if (!rows.length) {
    list.replaceChildren(el("div", { class: "hint", text: "No backups yet." }));
    return;
  }
  const count = (n: number, what: string) => n ? `${n} ${what}${n > 1 ? "s" : ""}` : "";
  const extra = rows.filter((b) => b.identical).length;
  const tidy = el("button", { class: "save-tidy", type: "button", text: `Remove identical backups (${extra})`,
    title: "Moves backups that hold exactly the same as the one before them to the Recycle Bin", onclick: async () => {
      const text = `${extra} backup${extra > 1 ? "s hold" : " holds"} exactly the same files as the one before. Move ${extra > 1 ? "them" : "it"} to the Recycle Bin? The earlier one stays.`;
      if (!(await ask(text, { title: "Identical backups", kind: "warning", okLabel: "Move to Recycle Bin", cancelLabel: "Cancel" }))) return;
      await call("remove_identical_backups", { gameId: g.id });
      await loadBackups(g, list);
    } });
  list.replaceChildren(...(extra ? [tidy] : []), ...rows.map((b, i) => {
    const what = [
      // A Nintendo 3DS or PSP save is a folder of files.
      count(new Set(b.files.filter((f) => f.startsWith("saves/")).map((f) => f.replace(/^(saves\/(?:3DS|PSP)\/[^/]+)\/.*/, "$1"))).size, "save"),
      count(b.files.filter((f) => f.startsWith("states/") && !shotLabel(f)).length, "state"),
    ].filter(Boolean).join(", ");
    return el("div", { class: "save-item" }, el("div", { class: "save-row" + (i === 0 ? " latest" : "") },
      el("div", { class: "when" },
        el("b", { text: fmtDate(b.created_at) }),
        el("span", { text: [b.device, what, fmtSize(b.bytes), b.note].filter(Boolean).join(" · "), title: b.files.join("\n") }),
        changesOf(b) ? el("span", { class: "changes", text: changesOf(b), title: changesOf(b) }) : null),
      ibtn("upload", { title: state.console ? `Put on "${state.console.device.name}"` : "Connect a console first",
        disabled: !state.console, onclick: () => putSaves([{ g, b }]) }),
      ibtn("folder", { title: "Show backup folder",
        onclick: async () => revealItemInDir(await call("save_backup_dir", { backupId: b.id })).catch((e: unknown) => toast(String(e), true)) }),
      ibtn("x", { class: "x", title: "Delete this backup",
        onclick: async () => {
          if (!(await ask(`Delete the backup from ${fmtDate(b.created_at)}?`, { title: "Delete backup", kind: "warning", okLabel: "Delete", cancelLabel: "Cancel" }))) return;
          await call("delete_save_backup", { backupId: b.id });
          await loadBackups(g, list);
        } })), shotsRow(g, b));
  }));
}

/** No ids means every save on the console. */
export async function backupSaves(ids: number[]): Promise<void> {
  if (!state.console) { openConsole(); toast("Connect to a console first", true); return; }
  hud.show("Backing up saves", { text: "Reading saves on the console…" });
  try {
    const r = await call("backup_saves", { ids });
    let msg = r.saved ? `Backed up ${r.saved} game${r.saved > 1 ? "s" : ""}: ${r.files} files, ${fmtSize(r.bytes)}.` : "No new saves to back up.";
    if (!r.saved && r.unchanged === 1 && r.unchanged_since) msg = `Nothing changed since the backup from ${fmtDate(r.unchanged_since)}, so there is no new one.`;
    else if (r.unchanged) msg += `\nUnchanged since the last backup: ${r.unchanged}.`;
    if (ids.length && r.empty) msg += `\nNo saves on the console: ${r.empty}.`;
    if (r.other_files) msg += `\nSaves of games not in the library: ${r.other_files} (kept in save-backups/_other).`;
    toast([msg, ...r.notes].join("\n"), r.notes.length > 0);
  } finally {
    hud.hide();
    renderDetails();
  }
}

on("save-progress", (p) => hud.set({ done: p.done + 1, total: p.total, text: p.title }));

export function initSaves(): void {
  const shot = $<HTMLDialogElement>("#shot-dlg");
  shot.addEventListener("click", () => shot.close());
}
