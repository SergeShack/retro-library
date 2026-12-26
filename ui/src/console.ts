// The network console dialog, and adding the Android games installed on a handheld.
import { call, consoleCalls, invoke, on } from "./api";
import { $, el, onBusyClick, onEnter } from "./dom";
import { Eta } from "./eta";
import { notAGame } from "./emulators";
import { countOnlyThere, endSaved, hasSaved, loadSaved, openOnlyThere, showOnlyThere } from "./pull";
import { reload, render } from "./render";
import { backupSaves } from "./saves";
import { devById, state, sysByFolder } from "./state";
import { toast } from "./toast";
import type { ConsoleApp, ConsoleInfo, ConsoleProgress, Health, OnConsole } from "./types";

const input = (id: string) => $<HTMLInputElement>(id);

export function setConsole(info: ConsoleInfo | null): void {
  state.console = info;
  endSaved(null);
  showOnlyThere(null);
  const pill = $("#btn-console");
  pill.className = "console-pill " + (info ? "on" : "off");
  pill.textContent = info ? `● ${info.device.name}` : "● Console sync";
  pill.title = "Network console";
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

// ---------- is it still there? ----------
let misses = 0, checking = false;

/** One missed answer can be the Wi-Fi; the second one in a row means the console is gone. */
export async function checkConsole(): Promise<void> {
  const con = state.console;
  if (!con || checking || consoleCalls.active) return;
  checking = true;
  let health: Health = "offline";
  try { health = await invoke("console_check"); } catch { /* offline */ } finally { checking = false; }
  if (state.console !== con || consoleCalls.active) return;
  if (health === "ok") { misses = 0; return; }
  if (health === "offline" && ++misses < 2) return;
  misses = 0;
  await invoke("console_disconnect").catch(() => undefined);
  setConsole(null);
  const why = health === "denied" ? `"${con.device.name}" was opened again and has a new PIN` : `"${con.device.name}" went offline`;
  const pill = $("#btn-console");
  pill.classList.add("lost");
  pill.title = why;
  const open = document.querySelector("dialog[open]");
  if (health === "denied" && (!open || open.id === "console-dlg")) openConsole();
  toast(health === "denied" ? `${why}. Enter it to reconnect.` : `${why}.`, true);
}

/** Something sent to the console failed: that is one missed answer, find out about the next. */
export function consoleTrouble(): void { misses = Math.max(misses, 1); void checkConsole(); }

function fillConsoleForm(): void {
  const id = Number($<HTMLSelectElement>("#c-device").value);
  $("#c-name-wrap").hidden = id !== 0;
  input("#c-host").value = devById(id)?.host ?? "";
  input("#c-usb").value = devById(id)?.usb_host ?? "";
}

export function openConsole(): void {
  const tortos = state.devices.filter((d) => d.kind === "tortos");
  const sel = $<HTMLSelectElement>("#c-device");
  sel.replaceChildren(...tortos.map((d) => el("option", { value: d.id, text: d.name + (d.os ? ` · ${d.os === "android" ? "Android" : "TortOS"}` : "") })),
    el("option", { value: 0, text: "＋ New network console…" }));
  const last = Number(state.settings.last_device ?? 0);
  sel.value = String(tortos.some((d) => d.id === last) ? last : (tortos[0]?.id ?? 0));
  fillConsoleForm();
  input("#c-pin").value = "";
  $("#c-msg").textContent = "";
  const dlg = $<HTMLDialogElement>("#console-dlg");
  if (!dlg.open) dlg.showModal();
  $(state.console ? "#c-refresh" : input("#c-host").value || input("#c-usb").value ? "#c-pin" : "#c-host").focus();
}

async function connectConsole(): Promise<void> {
  const host = input("#c-host").value.trim(), usbHost = input("#c-usb").value.trim(), pin = input("#c-pin").value.trim();
  if (!(host || usbHost) || !pin) { toast("Enter an address and the PIN", true); return; }
  const btn = $<HTMLButtonElement>("#c-connect");
  btn.disabled = true; btn.textContent = "Connecting…";
  const chosen = Number($<HTMLSelectElement>("#c-device").value);
  try {
    const info = await call("console_connect", {
      deviceId: chosen, name: input("#c-name").value.trim(), host, usbHost, pin });
    state.settings.last_device = String(info.device.id);
    void call("set_setting", { key: "last_device", value: String(info.device.id) });
    state.devices = await call("list_devices");
    misses = 0;
    setConsole(info);
    const other = chosen !== 0 && chosen !== info.device.id;
    toast(`Connected: ${info.device.name}${other ? `, because ${info.device.os === "android" ? "Android" : "TortOS"} is running there` : ""}`);
    // What is on it may have changed since the last time. Takes a moment, so nobody waits for it.
    void look(() => refreshGames(true)).catch(() => undefined);
  } finally {
    btn.disabled = false; btn.textContent = "Connect";
  }
}

// ---------- Android games ----------
async function openApps(): Promise<void> {
  const apps = await call("console_apps");
  const onlyGames = input("#apps-games");
  onlyGames.onchange = () => { drawApps(apps); void loadIcons(); };
  drawApps(apps); void loadIcons();
  $("#apps-msg").textContent = "";
  $<HTMLDialogElement>("#console-dlg").close();
  $<HTMLDialogElement>("#apps-dlg").showModal();
}

function drawApps(apps: ConsoleApp[]): void {
  // Emulators and the like come last and unticked: some are marked as games too.
  const shown = apps.filter((a) => !input("#apps-games").checked || a.game)
    .map((a) => ({ ...a, kind: notAGame(a.package) }))
    .sort((a, b) => Number(!!a.kind) - Number(!!b.kind));
  $("#apps-list").replaceChildren(...(shown.length ? shown.map((a) => el("label", { class: "app-row" + (a.in_library ? " have" : "") },
    el("input", { type: "checkbox", value: a.package, checked: a.game && !a.kind && !a.in_library, disabled: a.in_library }),
    el("img", { "data-pkg": a.package, alt: "" }),
    el("span", { class: "app-name", text: a.label }),
    el("span", { class: "app-pkg", text: a.in_library ? "in library" : a.kind ? `${a.kind} · ${a.package}` : a.package })))
    : [el("p", { class: "hint", text: "Android does not mark any app here as a game. Untick the filter to see all apps." })]));
}

async function loadIcons(): Promise<void> {
  for (const img of $("#apps-list").querySelectorAll<HTMLImageElement>("img[data-pkg]")) {
    if (img.src.startsWith("blob:")) continue;
    try {
      const bytes = await call("console_app_icon", { package: img.dataset["pkg"] ?? "" });
      if (bytes) img.src = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: "image/png" }));
    } catch { /* no icon */ }
  }
}

async function importApps(): Promise<void> {
  const packages = [...document.querySelectorAll<HTMLInputElement>("#apps-list input:checked:not(:disabled)")].map((i) => i.value);
  if (!packages.length) { $("#apps-msg").textContent = "Tick the games to add."; return; }
  const n = await call("import_console_apps", { packages });
  $<HTMLDialogElement>("#apps-dlg").close();
  toast(`Added ${n} Android game${n === 1 ? "" : "s"}`);
  await reload();
}

async function importStats(): Promise<void> {
  const r = await call("import_stats");
  let msg = `${r.sessions} sessions, ${r.matched} matched to the library.`;
  if (r.unmatched_roms.length) msg += `\nNot in the library: ${r.unmatched_roms.slice(0, 5).join(", ")}${r.unmatched_roms.length > 5 ? "…" : ""}`;
  toast(msg);
  await reload();
}

/** `only` is what the look for games that are only there has found; without it, the names it did not know. */
function describe(r: OnConsole, only?: string): string {
  const some = (l: string[]) => l.slice(0, 5).join(", ") + (l.length > 5 ? ` and ${l.length - 5} more` : "");
  return [`On "${state.console?.device.name}": ${r.found} library game${r.found === 1 ? "" : "s"}.`,
    r.incomplete.length ? `Only partly there, send again: ${some(r.incomplete)}.` : "",
    r.loose.length ? `All discs are there, only the disc list (.m3u) is missing: ${some(r.loose)}.` : "",
    only ?? (r.unknown.length ? `Also there, but not in the library under that name: ${some(r.unknown)}.` : "")].filter(Boolean).join("\n");
}

// ---------- how far the look at its card is ----------
let looks = 0;
const eta = new Eta();

/** Shows the progress line while `fn` looks at the console's card. A second look would only slow down the first. */
async function look(fn: () => Promise<void>): Promise<void> {
  if (!looks++) { eta.reset(); drawProgress(null); }
  showLooks();
  try { await fn(); } finally { looks--; showLooks(); }
}

function showLooks(): void {
  $("#c-progress").hidden = !looks;
  $<HTMLButtonElement>("#c-refresh").disabled = looks > 0;
  $<HTMLButtonElement>("#c-only").disabled = looks > 0 && !hasSaved();
}

function drawProgress(p: ConsoleProgress | null): void {
  const steps = { folders: "Looking at", sheets: "Reading discs" };
  const at = p?.total ? `, ${p.done + 1} of ${p.total}` : "";
  $("#c-progress .progress-text").textContent = p
    ? `${steps[p.step]}: ${sysByFolder(p.folder)?.name ?? p.folder}${at}` : "Asking the console…";
  $("#c-progress .progress-eta").textContent = p?.total ? eta.left(p.done, p.total) : "";
  $("#c-progress .fill").style.width = `${p?.total ? Math.round((p.done / p.total) * 100) : 0}%`;
}

async function refreshGames(quiet = false): Promise<void> {
  const con = state.console;
  let r: OnConsole, only: string | undefined;
  void loadSaved().then(showLooks);
  try {
    r = await call("console_refresh");
    await reload();
    // The marks are right already; the discs of the other games take longer.
    try { only = await countOnlyThere(); } catch (e) { if (!quiet) throw e; }
  } finally {
    // Nothing to do if the new list is there. A console connected since has its own.
    if (state.console === con) endSaved(null);
  }
  toast(describe(r, only));
}

export function initConsole(): void {
  consoleCalls.onError = consoleTrouble;
  setInterval(() => void checkConsole(), 10_000);
  $("#btn-console").addEventListener("click", openConsole);
  $("#c-device").addEventListener("change", fillConsoleForm);
  // call() has shown the error already.
  const go = () => void connectConsole().catch(() => undefined);
  $("#c-connect").addEventListener("click", go);
  onEnter(input("#c-pin"), go);
  $("#c-disconnect").addEventListener("click", async () => { await call("console_disconnect"); setConsole(null); });
  on("console-progress", drawProgress);
  // call() has shown the error already.
  $("#c-refresh").addEventListener("click", () => void look(refreshGames).catch(() => undefined));
  $("#c-only").addEventListener("click", () => void (hasSaved() ? openOnlyThere() : look(openOnlyThere)).catch(() => undefined));
  onBusyClick("#c-apps", "Asking the handheld…", openApps);
  onBusyClick("#apps-import", "Importing…", importApps);
  onBusyClick("#c-stats", "Downloading library.db…", importStats);
  $("#c-saves").addEventListener("click", () => { $<HTMLDialogElement>("#console-dlg").close(); void backupSaves([]); });
}
