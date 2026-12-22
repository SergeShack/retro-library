// The "Open console" button: the connected console's own page in a window of the app, already signed in.
// With none connected, the page of the console on the USB cable or on Wi-Fi, in the browser.
import { openUrl } from "@tauri-apps/plugin-opener";
import { call } from "./api";
import { $, onBusyClick } from "./dom";
import { item, showMenu } from "./menu";
import { state } from "./state";
import { toast } from "./toast";
import type { ConsolePage } from "./types";

async function openPage(p: ConsolePage): Promise<void> {
  try { await openUrl(p.url); } catch (e) { toast(String(e), true); return; }
  toast(`Opened ${p.name}: ${p.url}. The PIN is on the console's screen.`);
}

function whyNot(cable: boolean): string {
  if (cable) return "A console is on the USB cable, but its page is not open. On the console, choose MENU → Down To The Wire.";
  if (state.console) return `"${state.console.device.name}" has no page to open. Only TortOS consoles have one.`;
  const saved = state.devices.some((d) => d.kind === "tortos" && d.host);
  return "No TortOS console found. Plug it in with a USB cable and choose MENU → Down To The Wire on it, or MENU → Over The Hare for Wi-Fi."
    + (saved ? "" : " For Wi-Fi, also enter the console's address in Setup.");
}

async function openNearby(): Promise<void> {
  if (state.console && await call("open_console_page")) return;
  const { cable, pages } = await call("find_consoles");
  const [first] = pages;
  if (!first) { toast(whyNot(cable), true); return; }
  if (pages.length === 1) { await openPage(first); return; }
  const at = $("#btn-open-console").getBoundingClientRect();
  showMenu(at.left, at.bottom + 4, pages.map((p) =>
    item(p.name, { icon: "console", hint: p.url.replace("http://", ""), onclick: () => openPage(p) })));
}

export function initNearby(): void {
  // call() has shown the error already.
  onBusyClick("#btn-open-console", "Looking…", () => openNearby().catch(() => undefined));
}
