import { renderDetails } from "./details";
import { openConsole } from "./console";
import { $, el } from "./dom";
import { doorsSwap } from "./doors";
import { STATUS_ICONS, STATUS_LABELS } from "./format";
import { renderGrid } from "./grid";
import { openSettings } from "./settings";
import { drawStorage, gauge } from "./space";
import { devColor, state, type Filter } from "./state";
import type { Game } from "./types";

function navItem(label: string, n: number, filter: Filter, dotColor?: string, title = ""): HTMLElement {
  const active = state.filter.kind === filter.kind && state.filter.value === filter.value;
  return el("a", {
    class: active ? "active" : "",
    title,
    onclick: () => {
      if (active) return;
      state.filter = filter;
      renderSidebar();
      void doorsSwap(() => { renderGrid(); renderDetails(); $("#grid").scrollTop = 0; });
    },
  }, dotColor ? el("span", { class: "dot", style: `background:${dotColor}` }) : null,
     el("span", { text: label }), el("span", { class: "n", text: String(n) }));
}

export function renderSidebar(): void {
  const present = state.games.filter((g) => !g.missing);
  const count = (fn: (g: Game) => boolean) => present.filter(fn).length;
  const main = [navItem("All games", present.length, { kind: "all", value: null })];
  const saves = count((g) => g.has_saves);
  if (saves || state.filter.kind === "saves") main.push(navItem("With saves", saves, { kind: "saves", value: null }, undefined, "Games whose saves are backed up on this PC"));
  const missing = state.games.filter((g) => g.missing).length;
  if (missing) main.push(navItem("Missing from disk", missing, { kind: "missing", value: null }));
  $("#nav-main").replaceChildren(...main);

  const devs = state.devices.flatMap((d) => [
    navItem(d.name + (state.console?.device.id === d.id ? " · online" : ""), count((g) => g.devices.includes(d.id)),
      { kind: "device", value: d.id }, devColor(d)),
    gauge(d, openConsole)].filter((x) => x !== null));
  if (state.devices.length) devs.push(navItem("Not installed anywhere", count((g) => !g.devices.length), { kind: "nowhere", value: null }));
  else devs.push(el("a", { class: "hint", onclick: openSettings, text: "＋ Add a console" }));
  $("#nav-devices").replaceChildren(...devs);

  drawStorage();

  $("#nav-status").replaceChildren(...state.info.statuses.map((s) =>
    navItem(`${STATUS_ICONS[s]}  ${STATUS_LABELS[s]}`, count((g) => g.status === s), { kind: "status", value: s })));

  const systems = state.info.systems.filter((s) => present.some((g) => g.system === s.folder))
    .map((s) => navItem(s.name, count((g) => g.system === s.folder), { kind: "system", value: s.folder }, s.color));
  const unknown = count((g) => !g.system);
  if (unknown) systems.push(navItem("Unknown", unknown, { kind: "system", value: "" }, "#666"));
  $("#nav-systems").replaceChildren(...systems);

  $("#nav-tags").replaceChildren(...(state.tags.length
    ? state.tags.map(([t, n]) => navItem("# " + t, n, { kind: "tag", value: t }))
    : [el("div", { class: "hint", style: "padding: 4px 8px", text: "No tags yet" })]));
}
