// Putting save backups on the connected console: the confirmation dialog and the copying.
import { call, invoke } from "./api";
import { renderDetails } from "./details";
import { $, el } from "./dom";
import { fmtDate } from "./format";
import { hud } from "./hud";
import { state } from "./state";
import { toast } from "./toast";
import type { Game, SaveBackup, TransferPlan } from "./types";

interface Item {
  g: Game;
  b: SaveBackup;
  /** The target console has a newer backup of its own. */
  newer?: boolean;
}
type Planned = Item & ({ plan: TransferPlan } | { error: string });
type Ready = Item & { plan: TransferPlan };

const hasWork = (x: Planned): x is Ready => "plan" in x && x.plan.writes.length > 0;

/** The newest backup of each game made on another console. For one game that has none, its newest backup of this console. */
export async function putLatestSaves(games: Game[]): Promise<void> {
  const con = state.console?.device;
  if (!con) return;
  const items: Item[] = [], none: string[] = [];
  for (const g of games) {
    const rows = (await call("list_save_backups", { gameId: g.id })).filter((b) => b.note !== "before restore");
    const b = rows.find((x) => x.device_id !== con.id) ?? (games.length === 1 ? rows[0] : undefined);
    if (b) items.push({ g, b, newer: rows[0] !== b }); else none.push(g.title);
  }
  if (!items.length) { toast(games.length === 1 ? "No backups of this game yet. Back up its saves first." : "No backups from another console. Connect that console and back up its saves first.", true); return; }
  await putSaves(items, none);
}

/** Shows exactly what will be written where, then copies after a confirmation. */
export async function putSaves(items: Item[], none: string[] = []): Promise<void> {
  const con = state.console?.device.name;
  if (con === undefined) return;
  const dlg = $<HTMLDialogElement>("#xfer-dlg"), go = $<HTMLButtonElement>("#xfer-go"), list = $("#xfer-list");
  const states = $<HTMLInputElement>("#xfer-states"), statesWrap = $("#xfer-states-wrap");
  let plans: Planned[] = [], run = 0;

  const load = async () => {
    const mine = ++run;
    go.disabled = true;
    list.replaceChildren(el("div", { class: "hint", text: "Looking at the console…" }));
    const next: Planned[] = [];
    for (const it of items) {
      try { next.push({ ...it, plan: await invoke("plan_transfer", { backupId: it.b.id, withStates: states.checked }) }); }
      catch (e) { next.push({ ...it, error: String(e) }); }
      if (mine !== run || !dlg.open) return;
    }
    plans = next;
    statesWrap.hidden = !plans.some((x) => "plan" in x && x.plan.states_possible);
    list.replaceChildren(...plans.map((x) => planNode(x, con)), ...(none.length
      ? [el("div", { class: "xfer-item" }, el("p", { class: "hint", text: `No backup from another console: ${none.join(", ")}.` }))] : []));
    go.disabled = !plans.some(hasWork);
  };

  $("#xfer-title").textContent = `Put saves on ${con}`;
  $("#xfer-sub").textContent = items.length > 1 ? `${items.length} games` : "";
  states.checked = false;
  statesWrap.hidden = true;
  states.onchange = load;
  go.onclick = () => {
    const withStates = states.checked;
    dlg.close();
    return copyAll(plans.filter(hasWork), withStates, con);
  };
  dlg.showModal();
  await load();
}

async function copyAll(ready: Ready[], withStates: boolean, con: string): Promise<void> {
  hud.show("Copying saves", { text: "" });
  let files = 0;
  const failed: string[] = [];
  for (const [i, { g, b, plan }] of ready.entries()) {
    hud.set({ done: i + 1, total: ready.length, text: g.title });
    try {
      files += await invoke("apply_transfer", { backupId: b.id, withStates, writes: plan.writes.map((w) => w.shown), remove: plan.remove });
    } catch (e) { failed.push(`${g.title}: ${String(e)}`); }
  }
  hud.hide();
  toast([files ? `Copied ${files} file${files > 1 ? "s" : ""} to "${con}".` : "", ...failed].filter(Boolean).join("\n"), !!failed.length);
  renderDetails();
}

function planNode(x: Planned, con: string): HTMLElement {
  const plan = "plan" in x ? x.plan : null;
  const notes = [...(x.newer ? [`"${con}" has a newer backup of its own for this game.`] : []), ...(plan?.notes ?? [])];
  if (plan && !plan.writes.length) notes.push("Nothing to copy.");
  const file = (tag: string, text: string, cls = "") => el("div", { class: "xfer-file" },
    el("span", { class: "xfer-tag" + cls, text: tag }), el("span", { text }));
  return el("div", { class: "xfer-item" },
    el("b", { text: x.g.title }), el("span", { class: "xfer-from", text: ` ${x.b.device || "?"} · ${fmtDate(x.b.created_at)}` }),
    "error" in x ? el("p", { class: "xfer-err", text: x.error }) : null,
    plan?.writes.map((w) => file(w.replaces ? "replace" : "new", w.shown + (w.app ? `  (${w.app})` : ""))),
    plan?.remove.map((r) => file("remove", `${r}  (${r.startsWith("saves/") ? "not part of the copied save" : "automatic state: the console would resume it instead of the copied save"})`, " del")),
    notes.map((t) => el("p", { class: "hint", text: t })));
}
