// Disc images with a file per track, made into one .bin: choosing them, and the progress.
import { call, on } from "./api";
import { $, el } from "./dom";
import { fmtSize } from "./format";
import { hud } from "./hud";
import { reload } from "./render";
import { state } from "./state";
import { toast } from "./toast";
import type { JoinItem } from "./types";

const ticked = (): number[] =>
  [...document.querySelectorAll<HTMLInputElement>("#join-list input:checked")].map((i) => Number(i.value));

/** No ids means the whole library. */
export async function openJoin(ids: number[]): Promise<void> {
  if (state.joining) { toast("A conversion is already running", true); return; }
  const plan = await call("join_plan", { ids });
  if (!plan.items.length) {
    toast([plan.already ? "Nothing to convert: every disc is already one file." : "Nothing to convert.", ...plan.skipped].join("\n"), !!plan.skipped.length);
    return;
  }
  const go = $<HTMLButtonElement>("#join-go"), move = $<HTMLInputElement>("#join-move");
  const total = () => {
    const on = new Set(ticked()), chosen = plan.items.filter((i) => on.has(i.id));
    go.disabled = !chosen.length;
    $("#join-total").textContent = `${chosen.length} of ${plan.items.length} chosen · ${fmtSize(chosen.reduce((n, i) => n + i.bytes, 0))} of new files`;
  };
  $("#join-list").replaceChildren(...plan.items.map(row));
  $("#join-list").onchange = total;
  $("#join-skipped").textContent = plan.skipped.length ? `Cannot be converted:\n${plan.skipped.join("\n")}` : "";
  move.checked = false;
  go.onclick = () => {
    const chosen = ticked();
    $<HTMLDialogElement>("#join-dlg").close();
    return join(chosen, move.checked);
  };
  total();
  $<HTMLDialogElement>("#join-dlg").showModal();
}

const row = (i: JoinItem): HTMLElement => el("label", { class: "app-row join-row", title: i.file },
  el("input", { type: "checkbox", value: i.id, checked: true }),
  el("span", { class: "app-name", text: i.file.replace(/\.cue$/i, "") }),
  el("span", { class: "app-pkg", text: i.fix ? "correct track marks" : `${i.tracks} tracks · ${fmtSize(i.bytes)}` }));

async function join(ids: number[], moveOriginals: boolean): Promise<void> {
  state.joining = true;
  hud.show("Converting", { text: "Preparing…", cancel: () => call("cancel_join") });
  let finished = false;
  try {
    const r = await call("join_tracks", { ids, moveOriginals });
    if (r.done && !r.cancelled) { finished = true; hud.done(`${r.done} disc${r.done === 1 ? "" : "s"} ready`); }
    toast([`${r.cancelled ? "Stopped. " : ""}Ready: ${r.done} of ${ids.length}.`, ...r.problems].join("\n"), !!r.problems.length);
    await reload();
  } finally {
    state.joining = false;
    if (!finished) hud.hide();
  }
}

on("join-progress", (p) => {
  const pct = p.total ? Math.round((p.done / p.total) * 100) : 100;
  hud.set({ done: pct, total: 100, text: `${p.count > 1 ? `[${p.index + 1}/${p.count}] ` : ""}${p.file}`, sub: `${fmtSize(p.done)} of ${fmtSize(p.total)}` });
  hud.count(pct + "%");
});

export function initDiscs(): void {
  $("#s-join").addEventListener("click", () => { $<HTMLDialogElement>("#settings-dlg").close(); void openJoin([]); });
}
