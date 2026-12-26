// The Setup dialog: game folders, consoles, covers, the log.
import { openUrl, revealItemInDir } from "@tauri-apps/plugin-opener";
import { call } from "./api";
import { setConsole } from "./console";
import { enhanceOn } from "./covers";
import { renderDetails } from "./details";
import { $, el, onEnter } from "./dom";
import { addRoot, scan } from "./games";
import { renderGrid } from "./grid";
import { reload } from "./render";
import { devColor, state } from "./state";
import { toast } from "./toast";
import { checksAtStart } from "./updates";
import type { Device, ScreenScraperView } from "./types";

/** Folders were added or removed: scan when the dialog closes. */
let rootsChanged = false;

/** The choice in a list of systems, as a console keeps it. */
const system = (v: string): Pick<Device, "kind" | "os"> =>
  v === "other" ? { kind: "other", os: "" } : { kind: "tortos", os: v as Device["os"] };

function deviceRow(d: Device): HTMLElement {
  const name = el("input", { value: d.name, title: "Name" });
  const kind = el("select", { style: "max-width:105px" }, el("option", { value: "other", text: "Other", selected: d.kind !== "tortos" }),
    el("option", { value: "tortos", text: "TortOS", selected: d.kind === "tortos" && d.os === "tortos" }),
    el("option", { value: "android", text: "Android companion", selected: d.kind === "tortos" && d.os === "android" }));
  if (d.kind === "tortos" && !d.os) kind.append(el("option", { value: "", text: "TortOS or Android?", selected: true }));
  const host = el("input", { value: d.host, placeholder: "Wi-Fi", title: "Wi-Fi address", style: "max-width:122px" });
  const usb = el("input", { value: d.usb_host, placeholder: "USB", title: "USB cable address (TortOS)", style: "max-width:98px" });
  host.hidden = usb.hidden = d.kind !== "tortos";
  const save = async () => {
    await call("save_device", { device: { id: d.id, name: name.value, ...system(kind.value), host: host.value, usb_host: usb.value } });
    await reload(); renderSettings();
  };
  for (const x of [name, kind, host, usb]) x.addEventListener("change", save);
  const n = state.games.filter((g) => g.devices.includes(d.id)).length;
  return el("div", { class: "item" },
    el("span", { class: "dot", style: `background:${devColor(d)}` }), name, kind, host, usb,
    el("button", { class: "x", type: "button", title: `Delete console (marks on ${n} games will be lost)`, text: "✕",
      onclick: async () => {
        await call("delete_device", { id: d.id });
        if (state.console?.device.id === d.id) setConsole(null);
        await reload(); renderSettings();
      } }));
}

export function renderSettings(): void {
  $("#roots").replaceChildren(...(state.roots.length ? state.roots.map((p) =>
    el("div", { class: "item" }, el("span", { class: "path", text: p }),
      el("button", { class: "x", type: "button", title: "Remove folder from the library", text: "✕",
        onclick: async () => { state.roots = await call("remove_root", { path: p }); renderSettings(); rootsChanged = true; } })))
    : [el("div", { class: "empty-row", text: "No folders yet" })]));
  $("#devices").replaceChildren(...(state.devices.length ? state.devices.map(deviceRow)
    : [el("div", { class: "empty-row", text: "No consoles yet" })]));
}

function showScreenScraper(v: ScreenScraperView): void {
  $<HTMLInputElement>("#ss-devid").value = v.dev_id;
  $<HTMLInputElement>("#ss-user").value = v.user;
  for (const [id, has] of [["#ss-devpass", v.has_dev_password], ["#ss-pass", v.has_password]] as const) {
    const input = $<HTMLInputElement>(id);
    input.value = "";
    input.placeholder = has ? "Saved (type to change)" : id === "#ss-pass" ? "Your password (optional)" : "Developer password";
  }
  $("#ss-state").textContent = v.dev_id && v.has_dev_password ? "Manuals can be downloaded." : "Not set up yet.";
}

async function saveScreenScraper(): Promise<void> {
  const pass = (id: string) => $<HTMLInputElement>(id).value || null;
  const login = $<HTMLInputElement>("#ss-user").value.trim();
  showScreenScraper(await call("set_screenscraper", {
    devId: $<HTMLInputElement>("#ss-devid").value, devPassword: pass("#ss-devpass"),
    // No login: no password either.
    user: login, password: login ? pass("#ss-pass") : "",
  }));
  toast("ScreenScraper settings saved");
}

export function openSettings(): void {
  $<HTMLInputElement>("#s-enhance").checked = enhanceOn();
  $<HTMLInputElement>("#s-updates").checked = checksAtStart();
  $("#s-update").textContent = "";
  void call("get_screenscraper").then(showScreenScraper);
  rootsChanged = false;
  renderSettings();
  $<HTMLDialogElement>("#settings-dlg").showModal();
}

/** Nothing is sent: the user attaches the saved copy of the log to the form in the browser. */
async function reportProblem(): Promise<void> {
  const failed = (e: unknown) => toast(String(e), true);
  await call("log_report").then(revealItemInDir).catch(failed);
  await openUrl(`https://github.com/SergeShack/retro-library/issues/new?template=bug_report.yml&version=${encodeURIComponent(state.info.version)}`).catch(failed);
}

async function addDevice(): Promise<void> {
  const name = $<HTMLInputElement>("#d-name");
  const value = name.value.trim();
  if (!value) { name.focus(); return; }
  await call("save_device", { device: { id: 0, name: value, ...system($<HTMLSelectElement>("#d-kind").value), host: "", usb_host: "" } });
  name.value = "";
  await reload(); renderSettings();
}

export function initSettings(): void {
  $("#btn-settings").addEventListener("click", openSettings);
  const enhance = $<HTMLInputElement>("#s-enhance");
  enhance.addEventListener("change", async () => {
    const value = enhance.checked ? "1" : "0";
    state.settings.enhance_covers = value;
    renderGrid(); renderDetails();
    await call("set_setting", { key: "enhance_covers", value });
  });
  $("#s-add-root").addEventListener("click", async () => { if (await addRoot()) rootsChanged = true; });
  $("#s-log").addEventListener("click", async () => revealItemInDir(await call("log_path")).catch((e: unknown) => toast(String(e), true)));
  $("#s-report").addEventListener("click", reportProblem);
  $("#d-add").addEventListener("click", addDevice);
  $("#ss-save").addEventListener("click", saveScreenScraper);
  for (const id of ["#ss-devid", "#ss-devpass", "#ss-user", "#ss-pass"]) onEnter($<HTMLInputElement>(id), saveScreenScraper);
  onEnter($<HTMLInputElement>("#d-name"), addDevice);
  $("#settings-dlg").addEventListener("close", () => { if (rootsChanged) void scan(); });
}
