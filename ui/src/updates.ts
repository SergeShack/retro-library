// New versions of the app: a button above the version number, a dialog that installs, the switch in Setup.
import { openUrl } from "@tauri-apps/plugin-opener";
import { call, invoke, on } from "./api";
import { $ } from "./dom";
import { fmtSize } from "./format";
import { state } from "./state";
import { toast } from "./toast";
import type { Update } from "./types";

let found: Update | null = null;
/** From the click until the app closes: the dialog stays. */
let installing = false;

export const checksAtStart = (): boolean => state.settings.check_updates !== "0";

async function check(): Promise<void> {
  found = await invoke("check_update");
  const btn = $("#btn-update");
  btn.hidden = !found;
  btn.textContent = found ? `Update to ${found.version}` : "";
}

/** At the start. Without internet there is simply no button. */
export async function lookForUpdate(): Promise<void> {
  if (checksAtStart()) await check().catch(() => undefined);
}

function openUpdate(): void {
  if (!found) return;
  $("#up-title").textContent = `Retro Library ${found.version}`;
  $("#up-text").textContent = `You have ${state.info.version}. The new version is ${fmtSize(found.size)}. Your library, covers and settings stay as they are.`;
  $("#update-dlg .msg").textContent = "";
  $("#up-bar").hidden = true;
  const dlg = $<HTMLDialogElement>("#update-dlg");
  if (!dlg.open) dlg.showModal();
}

function busy(yes: boolean): void {
  installing = yes;
  for (const id of ["#up-later", "#up-go"]) $<HTMLButtonElement>(id).disabled = yes;
  $("#up-bar").hidden = !yes;
}

async function install(): Promise<void> {
  // Copying to a console or converting discs must not be cut off.
  if (!$("#progress").hidden) { toast("Wait until the running task is done, then update.", true); return; }
  $("#update-dlg .msg").textContent = "";
  $("#up-bar .fill").style.width = "0";
  $("#up-text").textContent = "Downloading…";
  busy(true);
  try {
    await invoke("install_update");
  } catch (e) {
    busy(false);
    openUpdate();
    toast(String(e), true);
  }
}

export function initUpdates(): void {
  $("#btn-update").addEventListener("click", openUpdate);
  $("#up-go").addEventListener("click", install);
  $("#up-notes").addEventListener("click", () => found && openUrl(found.page).catch((e: unknown) => toast(String(e), true)));
  $("#update-dlg").addEventListener("cancel", (e) => { if (installing) e.preventDefault(); });
  on("update-progress", ({ done, total }) => {
    $("#up-bar .fill").style.width = `${(done / total) * 100}%`;
    if (done >= total) $("#up-text").textContent = "Installing. The new version opens in a moment.";
  });
  const atStart = $<HTMLInputElement>("#s-updates");
  atStart.addEventListener("change", () => {
    const value = atStart.checked ? "1" : "0";
    state.settings.check_updates = value;
    void call("set_setting", { key: "check_updates", value });
  });
  $("#s-check").addEventListener("click", async () => {
    const say = $("#s-update");
    say.textContent = "Checking…";
    try {
      await check();
      say.textContent = found ? "" : "This is the newest version.";
      openUpdate();
    } catch (e) { say.textContent = ""; toast(String(e), true); }
  });
}
