import type { AppInfo, ConsoleInfo, Device, Game, Settings, SortKey, Status, System, TagCount } from "./types";

/** What the sidebar is set to. */
export type Filter =
  | { kind: "all" | "nowhere" | "missing" | "saves"; value: null }
  | { kind: "device"; value: number }
  | { kind: "status"; value: Status }
  | { kind: "system" | "tag"; value: string };

interface State {
  /** Filled before the first render. */
  info: AppInfo;
  settings: Settings;
  games: Game[];
  tags: TagCount[];
  roots: string[];
  devices: Device[];
  filter: Filter;
  search: string;
  sort: SortKey;
  selected: Set<number>;
  /** The game in the details panel. */
  focus: number | null;
  lastClicked: number | null;
  /** The connected console. */
  console: ConsoleInfo | null;
  sending: boolean;
  scraping: boolean;
  /** Manuals are being downloaded. */
  manuals: boolean;
  /** Disc images are being converted. */
  joining: boolean;
}

export const state: State = {
  info: { version: "", data_dir: "", systems: [], statuses: [] },
  settings: {}, games: [], tags: [], roots: [], devices: [],
  filter: { kind: "all", value: null }, search: "", sort: "title",
  selected: new Set(), focus: null, lastClicked: null,
  console: null, sending: false, scraping: false, manuals: false, joining: false,
};

export const gameById = (id: number | null): Game | undefined => state.games.find((g) => g.id === id);
export const devById = (id: number): Device | undefined => state.devices.find((d) => d.id === id);
export const sysByFolder = (folder: string | null): System | undefined => state.info.systems.find((s) => s.folder === folder);

/** An app of an Android handheld, not a ROM file. */
export const isApp = (g: Game): boolean => g.system === "Android";

const DEV_COLORS = ["#4fd18b", "#ffcb47", "#5ab0ff", "#ff8fb1", "#c39bff", "#7fe0d8", "#ffa26b"];
export function devColor(d: Device): string {
  const i = state.devices.findIndex((x) => x.id === d.id) + DEV_COLORS.length;
  return DEV_COLORS[i % DEV_COLORS.length]!;
}

export function replaceGame(g: Game): void {
  const i = state.games.findIndex((x) => x.id === g.id);
  if (i >= 0) state.games[i] = g;
}
