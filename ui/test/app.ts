// Runs the real page in jsdom against a made-up backend. No Rust, no files, no network:
// a command the test did not expect fails it.
import { emit } from "@tauri-apps/api/event";
import { mockConvertFileSrc, mockIPC } from "@tauri-apps/api/mocks";
import { vi } from "vitest";
import html from "../index.html?raw";
import type { Commands } from "../src/api";
import type { Device, Game } from "../src/types";

type Handler<C extends keyof Commands> = (args: Commands[C][0]) => Commands[C][1] | Promise<Commands[C][1]>;
export type Backend = { [C in keyof Commands]?: Handler<C> };

export function game(id: number, title: string, more: Partial<Game> = {}): Game {
  return {
    id, title, path: `C:\\games\\${title}.sfc`, file_name: `${title}.sfc`, system: "SNES", size: 1024, rating: 0,
    status: "not_played", notes: "", cover: null, missing: false, devices: [], last_sent_at: null, added_at: id, tags: [],
    play_seconds: 0, play_sessions: 0, last_played: null, genre: null, developer: null, publisher: null, year: null,
    players: null, description: null, scraped_at: null, title_id: null, encrypted: false, manual: null, walkthrough: null, combined: false, discs: 0, has_saves: false, ...more,
  };
}

export const BRICK: Device = { id: 1, name: "Brick", kind: "tortos", host: "10.0.0.5", usb_host: "", os: "tortos", space: null };
export const DUO: Device = { id: 2, name: "Duo", kind: "tortos", host: "10.0.0.6", usb_host: "10.42.0.1", os: "android", space: null };

/** What the page asked the backend and the dialogs for. */
export interface Call { cmd: string; args: Record<string, unknown> }

export interface App {
  calls: Call[];
  /** Arguments of every call of one command. */
  sent<C extends keyof Commands>(cmd: C): Commands[C][0][];
  games: Game[];
}

/** Starts the page. `answers` add to or replace the default backend, which keeps `games` in memory. */
let running: ReturnType<typeof setInterval>[] = [];

export async function startApp(games: Game[], answers: Backend = {}, answerDialog = "Cancel"): Promise<App> {
  vi.resetModules();
  // The page of the test before must not go on asking the backend of this one.
  running.forEach((t) => clearInterval(t));
  running = [];
  const start = globalThis.setInterval;
  globalThis.setInterval = ((f: () => void, ms: number) => { const t = start(f, ms); running.push(t); return t; }) as typeof setInterval;
  Element.prototype.scrollIntoView ??= () => {}; // jsdom has none
  document.documentElement.innerHTML = html.replace(/<script[^>]*><\/script>/, "");
  const calls: Call[] = [];
  const find = (id: number) => games.find((g) => g.id === id)!;
  const backend: Backend = {
    app_info: () => ({
      version: "test", data_dir: "none", statuses: ["not_played", "wishlist", "playing", "beaten", "completed", "dropped"],
      systems: [{ name: "SNES", folder: "SNES", tag: "SFC", color: "#7a5cff" }, { name: "Game Boy Advance", folder: "Game Boy Advance", tag: "GBA", color: "#5a4fcf" },
        { name: "Android", folder: "Android", tag: "AND", color: "#3ddc84" }],
    }),
    show_main: () => null,
    log_shown: () => null,
    console_refresh: () => ({ found: 0, incomplete: [], loose: [], unknown: [] }),
    console_only: () => ({ games: [], places: {}, roots: [], problems: [], since: null }),
    console_only_saved: () => null,
    console_check: () => "ok",
    console_disconnect: () => null,
    get_settings: () => ({}),
    set_setting: () => null,
    check_update: () => null,
    list_games: () => structuredClone(games),
    list_tags: () => [...new Set(games.flatMap((g) => g.tags))].map((t) => [t, games.filter((g) => g.tags.includes(t)).length]),
    list_devices: () => [BRICK, DUO],
    list_roots: () => ["C:\\games"],
    list_save_backups: () => [],
    get_screenscraper: () => ({ dev_id: "", has_dev_password: false, user: "", has_password: false }),
    update_game: ({ id, patch }) => structuredClone(Object.assign(find(id), patch)),
    set_game_tags: ({ id, tags }) => structuredClone(Object.assign(find(id), { tags })),
    console_connect: ({ deviceId, host }) => ({ device: deviceId === DUO.id ? DUO : BRICK, base: `http://${host}`, rom_folders: ["SNES"] }),
    ...answers,
  };
  mockIPC((cmd, payload) => {
    const args = (payload ?? {}) as Record<string, unknown>;
    calls.push({ cmd, args });
    if (cmd.startsWith("plugin:dialog|")) return answerDialog;
    if (cmd === "plugin:clipboard-manager|write_text" || cmd === "plugin:opener|reveal_item_in_dir" || cmd === "plugin:opener|open_url") return null;
    const handler = backend[cmd as keyof Commands] as ((a: unknown) => unknown) | undefined;
    if (!handler) throw new Error(`The test backend has no ${cmd}`);
    return handler(args);
  }, { shouldMockEvents: true });
  mockConvertFileSrc("windows");
  try { await import("../src/main"); } finally { globalThis.setInterval = start; }
  await vi.waitFor(() => { if (!calls.some((c) => c.cmd === "show_main")) throw new Error("not started"); });
  await settle();
  return { calls, games, sent: <C extends keyof Commands>(cmd: C) => calls.filter((c) => c.cmd === cmd).map((c) => c.args as Commands[C][0]) };
}

/** Lets promise chains finish. */
export async function settle(): Promise<void> { for (let i = 0; i < 5; i++) await new Promise((r) => setTimeout(r)); }

export const $ = <T extends HTMLElement = HTMLElement>(s: string): T => {
  const e = document.querySelector<T>(s);
  if (!e) throw new Error(`Nothing matches ${s}`);
  return e;
};
export const texts = (s: string): string[] => [...document.querySelectorAll(s)].map((e) => e.textContent ?? "");
export const titles = (): string[] => texts(".card .t");

export async function click(target: string | Element, init: MouseEventInit = {}): Promise<void> {
  (typeof target === "string" ? $(target) : target).dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, ...init }));
  await settle();
}
export const cardOf = (title: string): Element => {
  const c = [...document.querySelectorAll(".card")].find((x) => x.querySelector(".t")?.textContent === title);
  if (!c) throw new Error(`No card ${title} in ${titles().join(", ")}`);
  return c;
};
export async function type(selector: string, value: string, event = "input"): Promise<void> {
  $<HTMLInputElement>(selector).value = value;
  $(selector).dispatchEvent(new Event(event, { bubbles: true }));
  await settle();
}
export async function connect(device = BRICK): Promise<void> {
  await click("#btn-console");
  $<HTMLSelectElement>("#c-device").value = String(device.id);
  await type("#c-host", device.host);
  await type("#c-pin", "1234");
  await click("#c-connect");
  $<HTMLDialogElement>("#console-dlg").close();
}
export { emit };
