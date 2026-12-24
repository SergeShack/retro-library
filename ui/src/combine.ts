// Making one game of discs that the scan could not tell belong together, and taking it apart again.
import { ask } from "@tauri-apps/plugin-dialog";
import { call } from "./api";
import { $, el } from "./dom";
import { scrollToGame } from "./grid";
import { reload } from "./render";
import { state } from "./state";
import { toast } from "./toast";
import type { Game } from "./types";

const stem = (g: Game) => g.file_name.replace(/\.[^.]+$/, "");

/** Several disc images of one system. */
export const canCombine = (games: Game[]): boolean => games.length > 1 &&
  games.every((g) => g.system === games[0]!.system && !g.missing && /\.(chd|cue|gdi|cdi|ccd|mds|pbp|iso|img|toc)$/i.test(g.file_name));

/** What the titles start with, without half a word at the end: "Game D1" and "Game D2" are "Game". */
export function commonTitle(titles: string[]): string {
  const first = titles[0] ?? "";
  let n = 0;
  while (n < first.length && titles.every((t) => t[n]?.toLowerCase() === first[n]!.toLowerCase())) n++;
  const start = first.slice(0, n);
  const whole = titles.some((t) => t.length === n) ? start : start.replace(/[^\s]*$/, "");
  return whole.replace(/[\s\-_.(]+$/, "") || first;
}

export function openCombine(games: Game[]): void {
  const order = [...games].sort((a, b) => stem(a).localeCompare(stem(b), "en", { numeric: true }));
  const name = $<HTMLInputElement>("#combine-name"), go = $<HTMLButtonElement>("#combine-go"), dlg = $<HTMLDialogElement>("#combine-dlg");
  const draw = () => $("#combine-list").replaceChildren(...order.map((g, i) => el("div", { class: "combine-row", title: g.path },
    el("b", { text: `Disc ${i + 1}` }),
    el("span", { class: "app-name", text: g.file_name }),
    moveButton("▲", "Move up", i, i - 1), moveButton("▼", "Move down", i, i + 1))));
  const moveButton = (text: string, title: string, from: number, to: number) => el("button", {
    type: "button", text, title, disabled: to < 0 || to >= order.length,
    onclick: () => { order.splice(to, 0, ...order.splice(from, 1)); draw(); },
  });
  const combine = async () => {
    const id = order[0]!.id;
    go.disabled = true;
    try { await call("combine_discs", { ids: order.map((g) => g.id), name: name.value }); } finally { go.disabled = false; }
    dlg.close();
    state.selected = new Set([id]);
    if (state.focus !== null) state.focus = id;
    await reload();
    scrollToGame(id);
    toast(`${order.length} discs are one game now`);
  };
  const start = () => void combine().catch(() => { /* call() already showed the error, and the dialog stays */ });
  name.value = commonTitle(order.map((g) => g.title));
  name.onkeydown = (e) => { if (e.key === "Enter") { e.preventDefault(); if (!go.disabled) start(); } };
  go.onclick = start;
  draw();
  dlg.showModal();
  name.select();
}

export async function splitDiscs(g: Game): Promise<void> {
  if (!await ask(`Split "${g.title}" into separate discs?\n\nThe playlist ${g.file_name} is deleted, the discs stay. Rating, notes, play time and save backups go to the first disc.`,
    { title: "Split into discs", okLabel: "Split", cancelLabel: "Cancel" })) return;
  await call("split_discs", { id: g.id });
  await reload();
}
