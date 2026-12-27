// Walkthroughs: pages about the game in the browser, and the user's own file.
import { ask, open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { call } from "./api";
import { present } from "./dom";
import { item, showMenu } from "./menu";
import { reload, render } from "./render";
import { isApp, replaceGame } from "./state";
import { toast } from "./toast";
import type { Game } from "./types";

const browse = (url: string) => openUrl(url).catch((e: unknown) => toast(String(e), true));

async function openWiki(g: Game): Promise<void> {
  const page = await call("find_walkthrough", { id: g.id });
  if (!page.found) toast(`No StrategyWiki page was found for "${g.title}". This is the search there.`);
  await browse(page.url);
}

async function attachWalkthrough(g: Game): Promise<void> {
  const src = await open({ title: "Walkthrough for " + g.title, filters: [{ name: "PDF or text", extensions: ["pdf", "txt"] }] });
  if (!src) return;
  replaceGame(await call("attach_walkthrough", { id: g.id, src }));
  render();
}

export async function openWalkthrough(g: Game): Promise<void> {
  try { await call("open_walkthrough", { id: g.id }); }
  catch { await reload(); }
}

export async function removeWalkthrough(g: Game): Promise<void> {
  const ok = await ask(`Remove the walkthrough of "${g.title}"?\n\n${g.walkthrough}\n\nThis file goes to the Recycle Bin.`,
    { title: "Remove walkthrough", kind: "warning", okLabel: "Remove", cancelLabel: "Cancel" });
  if (!ok) return;
  replaceGame(await call("remove_walkthrough", { id: g.id }));
  render();
}

export function walkthroughRows(g: Game): HTMLElement[] {
  const q = encodeURIComponent(g.title);
  return [
    g.walkthrough ? item("Open my file", { icon: "route", onclick: () => openWalkthrough(g) }) : null,
    item("StrategyWiki", { icon: "external", onclick: () => openWiki(g) }),
    item("Search GameFAQs", { icon: "search", onclick: () => browse(`https://gamefaqs.gamespot.com/search?game=${q}`) }),
    item("Search archive.org", { icon: "search", onclick: () => browse(`https://archive.org/search?query=${q}%20guide`) }),
    isApp(g) ? null : g.walkthrough
      ? item("Remove my file…", { icon: "trash", danger: true, onclick: () => removeWalkthrough(g) })
      : item("Attach a PDF or TXT file…", { icon: "folderplus", onclick: () => attachWalkthrough(g) }),
  ].filter(present);
}

export function walkthroughMenu(g: Game, button: HTMLElement): void {
  const at = button.getBoundingClientRect();
  showMenu(at.left, at.bottom + 4, walkthroughRows(g));
}
