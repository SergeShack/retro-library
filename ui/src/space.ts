// How much room the consoles have: the strips in the sidebar, the forecast before sending, and what takes up the room.
import { invoke } from "./api";
import { $, el } from "./dom";
import { fmtAgo, fmtRoom } from "./format";
import { devById, state, sysByFolder } from "./state";
import type { Device, Volume } from "./types";

/** Systems with a colour of their own in the console window; the smaller ones share the last. */
const SHOWN = 6;
const GB = 1 << 30;

const online = (d: Device): boolean => state.console?.device.id === d.id;

/** Little enough to think about what to delete: 8 GB, or 8% of a small card. */
const isLow = (v: Volume): boolean => v.free < (v.total ? Math.min(8 * GB, v.total * 0.08) : GB);

const percent = (part: number, all: number): string => `${Math.min(100, Math.max(0, (part / all) * 100)).toFixed(2)}%`;

const part = (cls: string, bytes: number, all: number, color = ""): HTMLElement =>
  el("i", { class: cls, style: `width:${percent(bytes, all)}${color && `;background:${color}`}` });

/** Under a console in the sidebar: the storage where new games go. The others are in the tooltip. */
export function gauge(d: Device, onclick: () => void): HTMLElement | null {
  const v = d.space?.volumes[0];
  if (!d.space || !v) return null;
  const all = d.space.volumes.map((x) => `${x.name}: ${fmtRoom(x.free)} free${x.total ? ` of ${fmtRoom(x.total)}` : ""}`);
  return el("div", {
    class: "gauge" + (isLow(v) ? " low" : "") + (online(d) ? "" : " old"),
    title: all.join("\n") + (online(d) ? "" : `\nWhen it was last connected, ${fmtAgo(d.space.at)}`),
    onclick,
  },
    v.total ? el("div", { class: "tube" }, part("u", v.total - v.free, v.total)) : null,
    el("div", { class: "gauge-text" }, el("b", { text: `${fmtRoom(v.free)} free` }),
      el("span", { text: !online(d) ? fmtAgo(d.space.at) : v.total ? `of ${fmtRoom(v.total)}` : "" })));
}

/** In the console window: every storage, with the games by system. */
export function drawStorage(): void {
  const d = state.console && devById(state.console.device.id);
  const space = d?.space;
  $("#c-space").replaceChildren(...(space?.volumes ?? []).map((v, i) => {
    const games = (space?.used ?? []).filter((u) => u.volume === i).sort((a, b) => b.bytes - a.bytes)
      .map((u) => ({ name: sysByFolder(u.folder)?.name ?? u.folder, color: sysByFolder(u.folder)?.color ?? "#c9a13a", bytes: u.bytes }));
    const rest = games.splice(games.length > SHOWN + 1 ? SHOWN : games.length);
    if (rest.length) games.push({ name: "Other systems", color: "#c9a13a", bytes: rest.reduce((n, g) => n + g.bytes, 0) });
    const known = games.reduce((n, g) => n + g.bytes, 0);
    const other = v.total - v.free - known;
    if (v.total && other > 0) games.push({ name: space?.used.length ? "Everything else" : "Used", color: "#59606a", bytes: other });
    return el("div", { class: "store" + (isLow(v) ? " low" : "") },
      el("div", { class: "store-head" }, el("b", { text: v.name }), el("span", { text: `${fmtRoom(v.free)} free${v.total ? ` of ${fmtRoom(v.total)}` : ""}` })),
      v.total ? el("div", { class: "tube" }, games.map((g) => part("", g.bytes, Math.max(v.total, known + v.free), g.color))) : null,
      el("div", { class: "legend" }, games.map((g) => el("span", {}, el("em", { style: `background:${g.color}` }), `${g.name} ${fmtRoom(g.bytes)}`))));
  }));
  // The legend names the same systems.
  $("#c-folders").hidden = !!space?.used.length;
}

/** Where a game sent now would go. */
export const roomThere = (): Volume | undefined => (state.console ? devById(state.console.device.id)?.space?.volumes[0] : undefined);

let asked = "";
let timer: ReturnType<typeof setTimeout> | undefined;

/** Beside "Send selected": what the games take and what is left then. */
export function forecast(ids: number[]): void {
  const box = $("#sel-space"), v = roomThere();
  // The same games on the same card with the same room: it is on the screen already.
  const key = v && ids.length ? JSON.stringify([state.console?.device.id, v, ids]) : "";
  if (key === asked) return;
  asked = key;
  clearTimeout(timer);
  if (!v || !key) { box.hidden = true; return; }
  // The files are looked at on the disk: not for every card on the way.
  timer = setTimeout(() => void invoke("send_size", { ids }).then((need) => {
    if (asked !== key) return;
    const fits = need <= v.free;
    box.className = "fore" + (fits ? "" : " bad");
    box.title = "What is on the console already is not counted";
    box.replaceChildren(
      ...(v.total ? [el("div", { class: "tube" }, part("u", v.total - v.free, v.total), part("p", Math.min(need, v.free), v.total))] : []),
      el("span", {}, need ? `${fmtRoom(need)}, ` : "Already there, ", el("b", { text: fits ? `${fmtRoom(v.free - need)} left` : `${fmtRoom(need - v.free)} too much` })));
    box.hidden = false;
  }).catch(() => { if (asked === key) { asked = ""; box.hidden = true; } }), 150);
}
