// Games that are only on the connected console: the list to choose from, and downloading them into the library.
import { call, invoke, on } from "./api";
import { consoleTrouble } from "./console";
import { open } from "@tauri-apps/plugin-dialog";
import { $, el } from "./dom";
import { fmtDate, fmtSize } from "./format";
import { addRoot } from "./games";
import { hud } from "./hud";
import { reload } from "./render";
import { backupSaves } from "./saves";
import { state, sysByFolder } from "./state";
import { toast } from "./toast";
import type { OnlyThere, OnlyThereGame } from "./types";

const plural = (n: number) => `${n} game${n === 1 ? "" : "s"}`;
let downloading = false;

/** "E:\\" ends with a separator already. */
const join = (dir: string, name: string) => dir.replace(/[\\/]$/, "") + (dir.includes("\\") ? "\\" : "/") + name;
/** Is it one of the library folders, or inside one? */
const inLibrary = (dir: string) => state.roots.some((r) => dir === r || dir.startsWith(join(r, "")));

/** Shows on the button how many there are. */
export function showOnlyThere(n: number | null): void {
  $("#c-only .lbl").textContent = `Games only on this console${n === null ? "" : ` (${n})`}…`;
}

const wholeGames = (r: OnlyThere) => r.games.filter((g) => !g.lacks);

// ---------- the list of the last connection, until the console has been looked at ----------
let saved: OnlyThere | null = null;
/** Goes up when a look ends: an old list that comes after that is of no use. */
let ended = 0;
/** The list that is open, if it is an old one: ends it with the new one, or with why there is none. */
let renew: ((r: OnlyThere | null) => void) | null = null;

/** Is there a list to open while the console is being looked at? */
export const hasSaved = (): boolean => !!saved;

/** Gets the list of the last connection. It takes no question to the console. */
export async function loadSaved(): Promise<void> {
  const con = state.console, n = ended;
  const r = await invoke("console_only_saved").catch(() => null);
  if (!r || state.console !== con || ended !== n) return;
  saved = r;
  showOnlyThere(wholeGames(r).length);
}

/** The look is over. Without `r` it did not work. */
export function endSaved(r: OnlyThere | null): void {
  saved = null;
  ended++;
  const f = renew;
  renew = null;
  f?.(r);
}

/** What to say about them after connecting. Empty if there are none. */
export async function countOnlyThere(): Promise<string> {
  const con = state.console;
  const r = await invoke("console_only");
  if (state.console !== con) return "";
  const whole = wholeGames(r);
  showOnlyThere(whole.length);
  endSaved(r);
  return whole.length ? `${plural(whole.length)} only on this console. To download: Console sync → Games only on this console.` : "";
}

export async function openOnlyThere(): Promise<void> {
  if (downloading) { toast("A download is already running", true); return; }
  const con = state.console;
  if (!con) return;
  if (!state.roots.length && !(await addRoot())) return;
  const r = saved ?? (await call("console_only"));
  if (state.console !== con) return;
  showOnlyThere(wholeGames(r).length);
  if (!r.games.length && r.since) { toast(`There were none on ${fmtDate(r.since)}. "${con.device.name}" is still being checked.`); return; }
  if (!r.games.length) {
    toast([`Every game on "${con.device.name}" is in the library.`, ...r.problems].join("\n"), !!r.problems.length);
    return;
  }
  $<HTMLDialogElement>("#console-dlg").close();
  choose(r, con.device.name);
}

/** `before` is what was chosen in an older list of this console. */
function choose(r: OnlyThere, name: string, before?: { seen: Set<string>; chosen: Set<string>; root: string; saves: boolean }): void {
  const list = $("#only-list"), root = $<HTMLSelectElement>("#only-root"), go = $<HTMLButtonElement>("#only-go");
  const saves = $<HTMLInputElement>("#only-saves");
  // What the library seems to have already is up to the user.
  const chosen = new Set(r.games.filter((g) => !g.lacks && (before?.seen.has(g.path) ? before.chosen.has(g.path) : !g.like)).map((g) => g.path));
  const systems = [...new Set(r.games.map((g) => g.system))];
  const roots = [...r.roots];
  const free = (sys: string) => (r.places[sys] ?? roots.find((x) => x.path === root.value))?.free ?? null;
  const place = (sys: string) => r.places[sys]?.path ?? join(root.value, sys);

  const whole = (sys: string) => r.games.filter((g) => g.system === sys && !g.lacks);
  const isWhole = (sys: string) => whole(sys).length > 0 && whole(sys).every((g) => chosen.has(g.path));
  const draw = () => {
    const at = list.scrollTop;
    list.replaceChildren(...systems.flatMap((sys) => {
      const games = r.games.filter((g) => g.system === sys), can = whole(sys);
      const all = el("input", { type: "checkbox", checked: isWhole(sys), disabled: !can.length, title: "All games of this system" });
      all.addEventListener("change", () => { for (const g of can) if (all.checked) chosen.add(g.path); else chosen.delete(g.path); draw(); });
      return [
        el("label", { class: "app-row join-row only-head" }, all, el("span", { class: "app-name", text: sysByFolder(sys)?.name ?? sys }),
          el("span", { class: "app-pkg", text: `to ${place(sys)}`, title: place(sys) })),
        ...games.map((g) => row(g, chosen.has(g.path))),
      ];
    }));
    list.scrollTop = at;
    total();
  };
  const total = () => {
    const games = r.games.filter((g) => chosen.has(g.path));
    const need = games.reduce((n, g) => n + g.size, 0);
    // Folders can be on different drives, so the tightest one is what counts.
    const spaces = [...new Set(games.map((g) => free(g.system)))].filter((n) => n !== null);
    const least = spaces.length ? Math.min(...spaces) : null;
    go.disabled = !games.length || !!r.since;
    $("#only-total").textContent = `${plural(games.length)}, ${games.length ? fmtSize(need) : "0 KB"}.` + (least === null ? "" : ` Free on the disk: ${fmtSize(least)}.`);
    $("#only-total").classList.toggle("short", least !== null && need > least);
  };

  $("#only-title").textContent = `Only on ${name}`;
  root.replaceChildren(...roots.map((x) => el("option", { value: x.path, text: x.path })));
  // Nothing to choose when every system has its folder already.
  $("#only-root-wrap").hidden = systems.every((s) => r.places[s]);
  root.onchange = () => { $("#only-root-new").hidden = !root.value || inLibrary(root.value); draw(); };
  $("#only-root-new").hidden = true;
  $("#only-root-pick").onclick = async () => {
    // The system's window can make a new folder too.
    const dir = await open({ directory: true, title: "Folder for new systems", defaultPath: root.value || undefined });
    if (!dir) return;
    if (!roots.some((x) => x.path === dir)) {
      roots.push(await call("folder_info", { path: dir }));
      root.append(el("option", { value: dir, text: dir }));
    }
    root.value = dir;
    root.dispatchEvent(new Event("change"));
  };
  list.onchange = (e) => {
    const box = e.target as HTMLInputElement;
    if (!box.value.includes("/")) return; // a whole system, see above
    if (box.checked) chosen.add(box.value); else chosen.delete(box.value);
    list.querySelectorAll<HTMLInputElement>(".only-head input").forEach((all, i) => { all.checked = isWhole(systems[i]!); });
    total();
  };
  saves.checked = before?.saves ?? false;
  if (before && roots.some((x) => x.path === before.root)) { root.value = before.root; $("#only-root-new").hidden = !root.value || inLibrary(root.value); }
  const since = $("#only-since"), dlg = $<HTMLDialogElement>("#only-dlg");
  since.hidden = !r.since;
  since.textContent = r.since ? `This is the list of ${fmtDate(r.since)}. The console is being checked now. You can choose games already, and download them when that is done.` : "";
  renew = !r.since ? null : (now) => {
    if (!dlg.open) return;
    if (!now) { since.textContent = `This is the list of ${fmtDate(r.since)}. The console could not be checked, so nothing can be downloaded.`; return; }
    if (!now.games.length) { dlg.close(); toast(`Every game on "${name}" is in the library.`); return; }
    // A folder chosen in the meantime is not in the new list yet.
    const more = roots.filter((x) => !now.roots.some((y) => y.path === x.path));
    choose({ ...now, roots: [...now.roots, ...more] }, name, { seen: new Set(r.games.filter((g) => !g.lacks).map((g) => g.path)), chosen, root: root.value, saves: saves.checked });
  };
  $("#only-problems").textContent = r.problems.length ? `Could not look at:\n${r.problems.join("\n")}` : "";
  go.onclick = () => {
    $<HTMLDialogElement>("#only-dlg").close();
    return download(r.games.filter((g) => chosen.has(g.path)).map((g) => g.path), root.value, saves.checked);
  };
  draw();
  if (!dlg.open) dlg.showModal();
}

function row(g: OnlyThereGame, checked: boolean): HTMLElement {
  const note = g.lacks ? `Not complete, the console has no ${g.lacks}` : g.like ? `Looks like "${g.like}", which is in the library` : "";
  return el("label", { class: "app-row join-row" + (g.lacks ? " have" : ""), title: g.path },
    el("input", { type: "checkbox", value: g.path, checked, disabled: !!g.lacks }),
    el("span", { class: "app-name" }, g.title, el("span", { class: "app-pkg", text: `  ${g.file_name}${g.discs > 1 ? ` · ${g.discs} discs` : ""}` }),
      note ? el("span", { class: "only-note", text: note }) : null),
    el("span", { class: "app-pkg", text: fmtSize(g.size) }));
}

async function download(paths: string[], root: string, withSaves: boolean): Promise<void> {
  downloading = true;
  let ids: number[] = [];
  hud.show("Downloading", { text: "Preparing…", cancel: () => call("cancel_download") });
  try {
    const r = await call("download_from_console", { paths, root });
    ids = r.ids;
    showOnlyThere(null);
    if (r.downloaded || r.stopped) toast(`${r.stopped ? "Stopped. " : ""}Downloaded ${plural(r.downloaded)}, ${r.downloaded ? fmtSize(r.bytes) : "0 KB"}.`);
    if (r.errors.length) {
      toast([...r.errors.slice(0, 5), r.errors.length > 5 ? `and ${r.errors.length - 5} more, see the log` : ""].filter(Boolean).join("\n"), true);
      consoleTrouble();
    }
    await reload();
  } finally {
    downloading = false;
    hud.hide();
  }
  if (withSaves && ids.length && state.console) await backupSaves(ids);
}

on("cover-progress", (p) => hud.set({ done: p.done, total: p.total, text: p.title, sub: "Getting the covers from the console" }));

on("download-progress", (p) => {
  const pct = p.total ? Math.round((p.sent / p.total) * 100) : 100;
  hud.set({ done: pct, total: 100, exact: [p.sent, p.total], text: `${p.count > 1 ? `[${p.index + 1}/${p.count}] ` : ""}${p.title}`, sub: `${p.file} — ${fmtSize(p.sent)} of ${fmtSize(p.total)}` });
  hud.count(pct + "%");
});
