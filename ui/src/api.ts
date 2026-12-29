// The only place that talks to the Rust side. A command or event missing here does not compile.
import { convertFileSrc, invoke as tauriInvoke, type InvokeArgs } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { toast } from "./toast";
import type {
  ConsoleProgress, Folder,
  AppInfo, BackupResult, CatalogHit, ConsoleApp, ConsoleInfo, Device, Game, GamePatch, RemoveResult, SaveBackup,
  Health, JoinPlan, JoinProgress, JoinResult, ManualProgress, ManualResult, Nearby, OldTracks, ScreenScraperView, OnConsole, OnlyThere, CoverProgress, DownloadResult, SaveProgress, ScanProgress, ScanResult, ScrapeProgress, ScrapeResult, SendResult, Settings, StatsResult, TagCount,
  TransferPlan, Update, UploadProgress, WalkthroughPage,
} from "./types";

/** Command name -> [arguments, result]. Tauri turns camelCase arguments into snake_case. */
export interface Commands {
  app_info: [void, AppInfo];
  show_main: [void, null];
  get_settings: [void, Settings];
  set_setting: [{ key: keyof Settings; value: string }, null];
  /** Null when this is the newest version. */
  check_update: [void, Update | null];
  /** Installs what check_update found. The app closes and the new version opens. */
  install_update: [void, null];

  scan_library: [void, ScanResult];
  /** `ids` in the order of the discs. The first one becomes the whole game. */
  combine_discs: [{ ids: number[]; name: string }, null];
  split_discs: [{ id: number }, null];
  list_roots: [void, string[]];
  add_root: [{ path: string }, string[]];
  remove_root: [{ path: string }, string[]];

  list_devices: [void, Device[]];
  save_device: [{ device: Omit<Device, "space"> }, Device];
  delete_device: [{ id: number }, null];
  set_on_device: [{ ids: number[]; device: number; on: boolean }, null];

  list_games: [void, Game[]];
  update_game: [{ id: number; patch: GamePatch }, Game];
  set_game_tags: [{ id: number; tags: string[] }, Game];
  list_tags: [void, TagCount[]];
  /** An empty `src` removes the cover. */
  set_cover: [{ id: number; src: string }, Game];

  console_connect: [{ deviceId: number; name: string; host: string; usbHost: string; pin: string }, ConsoleInfo];
  console_disconnect: [void, null];
  console_refresh: [void, OnConsole];
  console_check: [void, Health];
  find_consoles: [void, Nearby];
  /** The connected console's page in its own window, signed in. False when it has none. */
  open_console_page: [void, boolean];
  console_apps: [void, ConsoleApp[]];
  console_app_icon: [{ package: string }, number[] | null];
  import_console_apps: [{ packages: string[] }, number];
  /** Bytes the games would take there, without those that are there already. */
  send_size: [{ ids: number[] }, number];
  send_to_console: [{ ids: number[] }, SendResult[]];
  /** Games there that this PC does not have. */
  /** From the last look at the console, unless something changed there. */
  console_only: [void, OnlyThere];
  /** The same from the last connection, while a new look runs. Null if there is none. */
  console_only_saved: [void, OnlyThere | null];
  folder_info: [{ path: string }, Folder];
  /** `paths` as console_only gave them; `root` is for systems that have no folder yet. It joins the library folders. */
  download_from_console: [{ paths: string[]; root: string }, DownloadResult];
  cancel_download: [void, null];
  remove_from_console: [{ ids: number[] }, RemoveResult];
  import_stats: [void, StatsResult];

  scrape_games: [{ ids: number[]; force: boolean }, ScrapeResult];
  catalog_search: [{ system: string; query: string }, CatalogHit[]];
  apply_catalog_cover: [{ ids: number[]; remote: string; name: string }, null];

  get_screenscraper: [void, ScreenScraperView];
  /** A null password stays as it is. */
  set_screenscraper: [{ devId: string; devPassword: string | null; user: string; password: string | null }, ScreenScraperView];
  download_manuals: [{ ids: number[] }, ManualResult];
  /** Opens the PDF in the system viewer. */
  open_manual: [{ id: number }, null];

  /** The game's page on StrategyWiki. */
  find_walkthrough: [{ id: number }, WalkthroughPage];
  /** Copies a PDF or text file to the game. */
  attach_walkthrough: [{ id: number; src: string }, Game];
  /** Opens the attached file in the system viewer. */
  open_walkthrough: [{ id: number }, null];
  /** Moves the attached copy to the Recycle Bin. */
  remove_walkthrough: [{ id: number }, Game];

  backup_saves: [{ ids: number[] }, BackupResult];
  list_save_backups: [{ gameId: number }, SaveBackup[]];
  plan_transfer: [{ backupId: number; withStates: boolean }, TransferPlan];
  apply_transfer: [{ backupId: number; withStates: boolean; writes: string[]; remove: string[] }, number];
  delete_save_backup: [{ backupId: number }, null];
  save_backup_dir: [{ backupId: number }, string];

  /** No ids means the whole library. */
  join_plan: [{ ids: number[] }, JoinPlan];
  join_tracks: [{ items: { id: number; path: string }[]; oldTracks: OldTracks }, JoinResult];
  cancel_join: [void, null];

  /** Puts an error that was shown into the log. */
  log_shown: [{ text: string }, null];
  log_path: [void, string];
  /** Saves a copy of the log without names and addresses. */
  log_report: [void, string];
}

interface Events {
  "scan-progress": ScanProgress;
  "cover-progress": CoverProgress;
  "scrape-progress": ScrapeProgress;
  "upload-progress": UploadProgress;
  /** Bytes of all the games together. */
  "download-progress": UploadProgress;
  /** While console_refresh or console_only runs. */
  "console-progress": ConsoleProgress;
  "save-progress": SaveProgress;
  "join-progress": JoinProgress;
  "manual-progress": ManualProgress;
  "update-progress": { done: number; total: number };
}

type Command = keyof Commands;
type Args<C extends Command> = Commands[C][0] extends void ? [] : [args: Commands[C][0]];

/** Commands that talk to the console: while one runs, or right after one failed, see console.ts. */
const TALKS: ReadonlySet<Command> = new Set<Command>([
  "console_connect", "console_refresh", "console_apps", "console_app_icon", "import_console_apps", "send_to_console",
  "console_only", "download_from_console", "remove_from_console", "import_stats", "backup_saves", "plan_transfer", "apply_transfer",
]);
export const consoleCalls = { active: 0, onError: (): void => undefined };

/** Runs a command; the caller deals with the error. */
export async function invoke<C extends Command>(cmd: C, ...args: Args<C>): Promise<Commands[C][1]> {
  const talks = TALKS.has(cmd);
  let ok = false;
  if (talks) consoleCalls.active++;
  try {
    const r = await tauriInvoke<Commands[C][1]>(cmd, args[0] as InvokeArgs | undefined);
    ok = true;
    return r;
  } finally {
    if (talks) { consoleCalls.active--; if (!ok) consoleCalls.onError(); }
  }
}

/** Runs a command and shows its error, then passes the error on. */
export async function call<C extends Command>(cmd: C, ...args: Args<C>): Promise<Commands[C][1]> {
  try { return await invoke(cmd, ...args); }
  catch (e) { toast(String(e), true); throw e; }
}

export function on<E extends keyof Events>(event: E, fn: (payload: Events[E]) => void): void {
  void listen<Events[E]>(event, (e) => fn(e.payload));
}

/** Pictures served by the app itself (see the URI schemes in lib.rs). */
export const coverSrc = (gameId: number): string => convertFileSrc(String(gameId), "cover");
export const saveShotSrc = (backupId: number, file: number): string =>
  convertFileSrc(`${backupId}/${file}`, "saveshot").replace(/%2F/i, "/");
