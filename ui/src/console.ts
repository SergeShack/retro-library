// The network console dialog, and adding the Android games installed on a handheld.
import { call } from "./api";
import { $, el, onBusyClick, onEnter } from "./dom";
import { notAGame } from "./emulators";
import { reload, render } from "./render";
import { backupSaves } from "./saves";
import { devById, state } from "./state";
import { toast } from "./toast";
import type { ConsoleApp, ConsoleInfo } from "./types";

const input = (id: string) => $<HTMLInputElement>(id);

export function setConsole(info: ConsoleInfo | null): void {
  state.console = info;
  const pill = $("#btn-console");
  pill.className = "console-pill " + (info ? "on" : "off");
  pill.textContent = info ? `● ${info.device.name}` : "● Console sync";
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

function fillConsoleForm(): void {
  const id = Number($<HTMLSelectElement>("#c-device").value);
  $("#c-name-wrap").hidden = id !== 0;
  input("#c-host").value = devById(id)?.host ?? "";
}

export function openConsole(): void {
  const tortos = state.devices.filter((d) => d.kind === "tortos");
  const sel = $<HTMLSelectElement>("#c-device");
  sel.replaceChildren(...tortos.map((d) => el("option", { value: d.id, text: d.name })),
    el("option", { value: 0, text: "＋ New network console…" }));
  const last = Number(state.settings.last_device ?? 0);
  sel.value = String(tortos.some((d) => d.id === last) ? last : (tortos[0]?.id ?? 0));
  fillConsoleForm();
  input("#c-pin").value = "";
  $("#c-msg").textContent = "";
  $<HTMLDialogElement>("#console-dlg").showModal();
  $(state.console ? "#c-refresh" : input("#c-host").value ? "#c-pin" : "#c-host").focus();
}

async function connectConsole(): Promise<void> {
  const host = input("#c-host").value.trim(), pin = input("#c-pin").value.trim();
  if (!host || !pin) { toast("Enter the address and PIN", true); return; }
  const btn = $<HTMLButtonElement>("#c-connect");
  btn.disabled = true; btn.textContent = "Connecting…";
  try {
    const info = await call("console_connect", {
      deviceId: Number($<HTMLSelectElement>("#c-device").value), name: input("#c-name").value.trim(), host, pin });
    state.settings.last_device = String(info.device.id);
    void call("set_setting", { key: "last_device", value: String(info.device.id) });
    state.devices = await call("list_devices");
    setConsole(info);
    toast(`Connected: ${info.device.name}`);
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

async function refreshGames(): Promise<void> {
  const n = await call("console_refresh");
  toast(`Found ${n} library games on "${state.console?.device.name}"`);
  await reload();
}

export function initConsole(): void {
  $("#btn-console").addEventListener("click", openConsole);
  $("#c-device").addEventListener("change", fillConsoleForm);
  $("#c-connect").addEventListener("click", connectConsole);
  onEnter(input("#c-pin"), connectConsole);
  $("#c-disconnect").addEventListener("click", async () => { await call("console_disconnect"); setConsole(null); });
  onBusyClick("#c-refresh", "Checking…", refreshGames);
  onBusyClick("#c-apps", "Asking the handheld…", openApps);
  onBusyClick("#apps-import", "Importing…", importApps);
  onBusyClick("#c-stats", "Downloading library.db…", importStats);
  $("#c-saves").addEventListener("click", () => { $<HTMLDialogElement>("#console-dlg").close(); void backupSaves([]); });
}
