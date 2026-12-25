// Disc images with a file per track and CloneCD images, made into one .bin with a .cue: choosing them, and the progress.
import { ask } from "@tauri-apps/plugin-dialog";
import { call, on } from "./api";
import { $, el } from "./dom";
import { fmtSize, trashName } from "./format";
import { hud } from "./hud";
import { reload } from "./render";
import { state } from "./state";
import { toast } from "./toast";
import type { JoinItem, OldTracks } from "./types";

const isOld = (v: string | undefined): v is OldTracks => v === "keep" || v === "move" || v === "delete";
const files = (n: number) => `${n} file${n === 1 ? "" : "s"}`;
const oldOf = (items: JoinItem[]) => ({ files: items.reduce((n, i) => n + i.old_files, 0), bytes: items.reduce((n, i) => n + i.old_bytes, 0) });

/** No ids means the whole library. */
export async function openJoin(ids: number[]): Promise<void> {
  if (state.joining) { toast("A conversion is already running", true); return; }
  const plan = await call("join_plan", { ids });
  if (!plan.items.length) {
    toast([plan.already ? "Nothing to convert: every disc is already one file." : "Nothing to convert.", ...plan.skipped].join("\n"), !!plan.skipped.length);
    return;
  }
  const go = $<HTMLButtonElement>("#join-go"), old = $<HTMLSelectElement>("#join-old"), list = $("#join-list");
  $("#join-old option[value=delete]").textContent = `Delete (to the ${trashName()})`;
  const work = plan.items.filter((i) => i.kind !== "tracks"), left = plan.items.filter((i) => i.kind === "tracks");
  const deleting = () => old.value === "delete";
  /** Discs joined earlier are only of interest when their old files are to go. */
  const shown = () => deleting() ? [...work, ...left] : work;
  const off = new Set<string>();
  const chosen = () => shown().filter((i) => !off.has(i.path));
  const total = () => {
    const c = chosen(), gone = oldOf(c);
    go.disabled = !c.length;
    $("#join-total").textContent = [`${c.length} of ${shown().length} chosen`, `${fmtSize(c.reduce((n, i) => n + i.bytes, 0))} of new files`,
      deleting() ? `${files(gone.files)} to delete, ${fmtSize(gone.bytes)}` : ""].filter(Boolean).join(" · ");
  };
  const draw = () => {
    list.replaceChildren(...shown().map((i) => row(i, !off.has(i.path), deleting())));
    $("#join-old-hint").textContent = deleting()
      ? `Every track (or .img) is first compared with the new file, and stays if anything differs. The .sub of a CloneCD image goes too; a few copy-protected PlayStation games need it. The .cue.old files of corrected discs go too. Disk space is freed once you empty the ${trashName()}.`
      : left.length ? `${left.length} disc${left.length === 1 ? " was" : "s were"} converted earlier but still ${left.length === 1 ? "has" : "have"} old files (separate tracks, CloneCD files or .cue.old, ${fmtSize(oldOf(left).bytes)}). Choose Delete to clear them away.` : "";
    total();
  };
  list.onchange = (e) => {
    const box = e.target as HTMLInputElement;
    if (box.checked) off.delete(box.value); else off.add(box.value);
    total();
  };
  old.value = isOld(state.settings.join_old) ? state.settings.join_old : "keep";
  old.onchange = () => {
    state.settings.join_old = old.value;
    draw();
    void call("set_setting", { key: "join_old", value: old.value });
  };
  $("#join-skipped").textContent = plan.skipped.length ? `Cannot be converted:\n${plan.skipped.join("\n")}` : "";
  go.onclick = async () => {
    const c = chosen(), how = isOld(old.value) ? old.value : "keep", gone = oldOf(c);
    if (how === "delete" && gone.files && !await ask(
      `Move ${files(gone.files)} (${fmtSize(gone.bytes)}) to the ${trashName()}?\n\nThese are separate tracks with their .cue, CloneCD files (.ccd, .img, .sub) and .cue.old files. The _mixed images stay.`,
      { title: "Delete old files", kind: "warning", okLabel: "Delete", cancelLabel: "Cancel" })) return;
    $<HTMLDialogElement>("#join-dlg").close();
    await join(c.map(({ id, path }) => ({ id, path })), how);
  };
  draw();
  $<HTMLDialogElement>("#join-dlg").showModal();
}

function row(i: JoinItem, checked: boolean, deleting: boolean): HTMLElement {
  const what = { join: `${/\.ccd$/i.test(i.file) ? "CloneCD · " : ""}${i.tracks} track${i.tracks === 1 ? "" : "s"} · ${fmtSize(i.bytes)}`, fix: "correct track marks", tracks: "converted earlier" }[i.kind];
  return el("label", { class: "app-row join-row", title: i.file },
    el("input", { type: "checkbox", value: i.path, checked }),
    el("span", { class: "app-name", text: i.file.replace(/\.(cue|ccd)$/i, "") }),
    el("span", { class: "app-pkg", text: what + (deleting && i.kind !== "join" && i.old_files ? ` · ${i.old_bytes ? `old tracks ${fmtSize(i.old_bytes)}` : "old .cue"}` : "") }));
}

async function join(items: { id: number; path: string }[], oldTracks: OldTracks): Promise<void> {
  state.joining = true;
  hud.show("Converting", { text: "Preparing…", cancel: () => call("cancel_join") });
  let finished = false;
  try {
    const r = await call("join_tracks", { items, oldTracks });
    if (r.done && !r.cancelled) { finished = true; hud.done(`${r.done} disc${r.done === 1 ? "" : "s"} ready`); }
    toast([`${r.cancelled ? "Stopped. " : ""}Ready: ${r.done} of ${items.length}.`,
      r.deleted_files ? `Moved to the ${trashName()}: ${files(r.deleted_files)}, ${fmtSize(r.deleted_bytes)}.` : "",
      ...r.problems].filter(Boolean).join("\n"), !!r.problems.length);
    await reload();
  } finally {
    state.joining = false;
    if (!finished) hud.hide();
  }
}

on("join-progress", (p) => {
  const pct = p.total ? Math.round((p.done / p.total) * 100) : 100;
  hud.set({ done: pct, total: 100, exact: [p.done, p.total], text: `${p.count > 1 ? `[${p.index + 1}/${p.count}] ` : ""}${p.file}`, sub: `${p.checking ? "Comparing before deleting — " : ""}${fmtSize(p.done)} of ${fmtSize(p.total)}` });
  hud.count(pct + "%");
});

export function initDiscs(): void {
  $("#s-join").addEventListener("click", () => { $<HTMLDialogElement>("#settings-dlg").close(); void openJoin([]); });
}
