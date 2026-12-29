import { coverNode } from "./covers";
import { renderDetails } from "./details";
import { $, el, present } from "./dom";
import { STATUS_ICONS, STATUS_LABELS } from "./format";
import { ic } from "./icons";
import { openGameMenu } from "./menu";
import { forecast } from "./space";
import { devById, devColor, gameById, isApp, state, sysByFolder } from "./state";
import type { Game, SortKey } from "./types";

function matchesFilter(g: Game): boolean {
  const f = state.filter;
  switch (f.kind) {
    case "device": if (!g.devices.includes(f.value)) return false; break;
    case "nowhere": if (g.devices.length) return false; break;
    case "missing": if (!g.missing) return false; break;
    case "saves": if (!g.has_saves) return false; break;
    case "status": if (g.status !== f.value) return false; break;
    case "system": if ((g.system || "") !== f.value) return false; break;
    case "tag": if (!g.tags.includes(f.value)) return false; break;
  }
  if (f.kind !== "missing" && g.missing) return false;
  const q = state.search.trim().toLowerCase();
  return !q || [g.title, g.file_name, ...g.tags, g.genre, g.developer, g.publisher, g.year]
    .some((x) => x?.toLowerCase().includes(q));
}

const byTitle = (a: Game, b: Game) => a.title.localeCompare(b.title, "en");
const SORTS: Record<SortKey, (a: Game, b: Game) => number> = {
  title: byTitle,
  rating: (a, b) => b.rating - a.rating || byTitle(a, b),
  played: (a, b) => b.play_seconds - a.play_seconds || byTitle(a, b),
  recent: (a, b) => (b.last_played ?? 0) - (a.last_played ?? 0),
  added: (a, b) => b.added_at - a.added_at || b.id - a.id,
};
export const isSortKey = (s: string): s is SortKey => Object.hasOwn(SORTS, s);

/** The games the filter and the search let through, sorted. */
export const visibleGames = (): Game[] => state.games.filter(matchesFilter).sort(SORTS[state.sort]);

const sameName = (g: Game): string => `${g.system}/${g.title.toLowerCase()}`;

/** What tells games of one name apart: the region, version or translation in the file name, or else the folder. */
export function variants(games: Game[]): Map<number, string> {
  const groups = new Map<string, Game[]>(), out = new Map<number, string>();
  for (const g of games) groups.set(sameName(g), [...(groups.get(sameName(g)) ?? []), g]);
  for (const group of groups.values()) {
    if (group.length < 2) continue;
    const tags = group.map((g) => (g.file_name.match(/\([^()]*\)|\[[^[\]]*\]/g) ?? []).join(" "));
    group.forEach((g, i) => {
      const own = tags[i]!;
      const folder = g.path.split(/[\\/]/).at(-2) ?? "";
      out.set(g.id, own && tags.indexOf(own) === tags.lastIndexOf(own) ? own : [own, folder].filter(Boolean).join(" · "));
    });
  }
  return out;
}

function card(g: Game, games: Game[], variant = ""): HTMLElement {
  const sys = sysByFolder(g.system);
  return el("div", {
    class: "card" + (state.selected.has(g.id) ? " sel" : "") + (g.missing ? " missing" : ""),
    onclick: (e) => onCardClick(e, g, games),
    oncontextmenu: (e) => openGameMenu(e, g),
    title: `${g.title}\n${variant ? g.path : g.file_name}`,
  },
    el("div", { class: "art" },
      coverNode(g, "cover"),
      g.status !== "not_played" ? el("div", { class: "badge", text: `${STATUS_ICONS[g.status]} ${STATUS_LABELS[g.status]}` }) : null,
      g.discs > 1 ? el("div", { class: "badge discs", title: `${g.discs} discs` }, ic("disc"), String(g.discs)) : null,
      g.devices.length ? el("div", { class: "devs" }, g.devices.map(devById).filter(present).map((d) =>
        el("span", { style: `background:${devColor(d)}`, title: "Installed on " + d.name, text: d.name }))) : null),
    el("div", { class: "meta" },
      el("div", { class: "t", text: g.title }),
      el("div", { class: "s" },
        el("span", { class: "g", text: [variant, sys ? sys.name : "?", g.year].filter(Boolean).join(" · ") }),
        g.rating ? el("span", { class: "stars", text: "★".repeat(g.rating) }) : null)));
}

export function renderGrid(): void {
  const games = visibleGames();
  $("#empty").hidden = state.games.length > 0;
  $("#grid").hidden = state.games.length === 0;
  $("#count").textContent = state.games.length ? `${games.length} games` : "";
  showCount();
  const names = variants(games);
  $("#grid").replaceChildren(...games.map((g) => card(g, games, names.get(g.id))));
}

function showCount(): void {
  const nsel = state.selected.size;
  $("#sel-info").textContent = nsel > 1 ? `${nsel} selected` : "";
  $("#btn-send-selected").hidden = nsel < 2;
  forecast(nsel < 2 ? [] : [...state.selected].filter((id) => { const g = gameById(id); return !(g && isApp(g)); }));
}

/** Marks the selected cards without building the grid again: `list` is what it shows. */
function showSelection(list: Game[]): void {
  const cards = $("#grid").children;
  list.forEach((g, i) => cards[i]?.classList.toggle("sel", state.selected.has(g.id)));
  showCount();
}

/** Brings the card of a game into view, if the filter shows it. */
export function scrollToGame(id: number): void {
  const at = visibleGames().findIndex((g) => g.id === id);
  $("#grid").children[at]?.scrollIntoView({ block: "nearest", behavior: "smooth" });
}

function onCardClick(e: MouseEvent, g: Game, list: Game[]): void {
  if (e.shiftKey && state.lastClicked != null) {
    const a = list.findIndex((x) => x.id === state.lastClicked), b = list.findIndex((x) => x.id === g.id);
    if (a >= 0 && b >= 0) for (const x of list.slice(Math.min(a, b), Math.max(a, b) + 1)) state.selected.add(x.id);
  } else if (e.ctrlKey || e.metaKey) {
    if (!state.selected.delete(g.id)) state.selected.add(g.id);
  } else {
    state.selected = new Set([g.id]);
  }
  state.lastClicked = g.id;
  const opens = state.focus === null;
  state.focus = g.id;
  showSelection(list); renderDetails();
  // The panel takes room from the grid, so the clicked card can end up rows away.
  if (opens) scrollToGame(g.id);
}
