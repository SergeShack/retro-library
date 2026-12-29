// Data the Rust side sends and takes. Keep in step with the structs in src-tauri/src.

/** lib.rs: AppInfo */
export interface AppInfo {
  version: string;
  data_dir: string;
  systems: System[];
  statuses: Status[];
}

/** systems.rs: System */
export interface System {
  name: string;
  /** Folder under Roms/ on the console; also the system key in the database. */
  folder: string;
  tag: string;
  color: string;
}

export type Status = "not_played" | "wishlist" | "playing" | "beaten" | "completed" | "dropped";

/** Key-value settings kept in the database. */
export interface Settings {
  sort?: SortKey;
  last_device?: string;
  /** "0" turns off the correction of faded covers. */
  enhance_covers?: string;
  /** OldTracks: the last choice in the dialog that joins disc tracks. */
  join_old?: string;
  /** "0": do not ask GitHub for a new version at the start. */
  check_updates?: string;
}

/** updates.rs: UpdateView */
export interface Update {
  version: string;
  size: number;
  /** The release with its notes. */
  page: string;
}

export type SortKey = "title" | "rating" | "played" | "recent" | "added";

/** db.rs: Device */
export interface Device {
  /** 0 for a console that is not saved yet. */
  id: number;
  name: string;
  /** "tortos" speaks Over The Hare, so it can be connected to. */
  kind: DeviceKind;
  /** Address on Wi-Fi. */
  host: string;
  /** Address on the USB cable. */
  usb_host: string;
  /** What answers there; empty until the first connection. */
  os: "tortos" | "android" | "";
  /** Room on it when it was last connected. Null if it never told. */
  space: Space | null;
}

/** space.rs: Volume. In bytes. */
export interface Volume {
  name: string;
  free: number;
  /** 0 if the console does not tell. */
  total: number;
}

/** space.rs: Space */
export interface Space {
  /** Unix seconds. */
  at: number;
  /** New games go to the first one. */
  volumes: Volume[];
  /** Empty until the card was looked at. `volume` is an index of `volumes`. */
  used: { volume: number; folder: string; bytes: number }[];
}

export type DeviceKind = "tortos" | "other";

/** db.rs: Game. Times are Unix seconds. */
export interface Game {
  id: number;
  path: string;
  file_name: string;
  title: string;
  system: string | null;
  size: number;
  rating: number;
  status: Status;
  notes: string;
  cover: string | null;
  missing: boolean;
  devices: number[];
  last_sent_at: number | null;
  added_at: number;
  tags: string[];
  play_seconds: number;
  play_sessions: number;
  last_played: number | null;
  genre: string | null;
  developer: string | null;
  publisher: string | null;
  year: string | null;
  players: string | null;
  description: string | null;
  scraped_at: number | null;
  /** Nintendo 3DS title id or PSP disc id. */
  title_id: string | null;
  encrypted: boolean;
  /** Path of the manual (PDF). */
  manual: string | null;
  /** Path of the user's own walkthrough (PDF or text). */
  walkthrough: string | null;
  /** Discs the user put together, which can be taken apart again. */
  combined: boolean;
  /** Discs in the playlist, 0 for a game without one. */
  discs: number;
  /** There is a backup of its saves on the PC. */
  has_saves: boolean;
}

/** db.rs: GamePatch */
export type GamePatch = Partial<Pick<Game, "title" | "rating" | "status" | "notes"> & { system: string }>;

/** Tag and how many games have it. */
export type TagCount = [tag: string, games: number];

/** scan.rs: ScanResult */
export interface ScanResult {
  found: number;
  added: number;
  missing: number;
  covers: number;
  skipped_unknown: number;
  removed: number;
  /** Library folders that are not reachable right now. */
  offline: string[];
}

/** lib.rs: ConsoleInfo */
export interface ConsoleInfo {
  device: Device;
  base: string;
  rom_folders: string[];
}

/** lib.rs: ConsoleApp */
export interface ConsoleApp {
  package: string;
  label: string;
  /** Android marks it as a game. */
  game: boolean;
  version: string;
  in_library: boolean;
}

/** lib.rs: SendResult */
export interface SendResult {
  id: number;
  title: string;
  ok: boolean;
  error: string | null;
  /** What is left to do on the console. */
  note: string | null;
}

/** lib.rs: RemoveResult */
export interface RemoveResult {
  removed: number;
  files: number;
  errors: string[];
}

/** stats.rs: StatsResult */
export interface StatsResult {
  sessions: number;
  matched: number;
  unmatched_roms: string[];
}

/** lib.rs: ScrapeResult */
export interface ScrapeResult {
  total: number;
  covers: number;
  meta: number;
  not_found: string[];
  errors: string[];
}

/** manuals.rs: CredsView. The passwords never come to the page. */
export interface ScreenScraperView {
  dev_id: string;
  has_dev_password: boolean;
  user: string;
  has_password: boolean;
}

/** walkthroughs.rs: Page */
export interface WalkthroughPage {
  url: string;
  /** False when no page has this title: the address is then a search on the wiki. */
  found: boolean;
}

/** lib.rs: ManualResult */
export interface ManualResult {
  total: number;
  found: number;
  had: number;
  not_found: string[];
  no_manual: string[];
  errors: string[];
  stopped: string | null;
}

/** lib.rs: ManualProgress */
export interface ManualProgress {
  done: number;
  total: number;
  title: string;
  game_id: number | null;
  found: boolean;
}

/** scrape.rs: CatalogHit */
export interface CatalogHit {
  remote: string;
  name: string;
  url: string;
  mirror_url: string;
}

/** lib.rs: BackupResult */
export interface BackupResult {
  saved: number;
  unchanged: number;
  /** When the latest of those backups was made. */
  unchanged_since: number | null;
  empty: number;
  files: number;
  bytes: number;
  other_files: number;
  notes: string[];
}

/** lib.rs: SaveBackup */
export interface SaveBackup {
  id: number;
  created_at: number;
  device: string;
  device_id: number | null;
  /** Console paths, e.g. "saves/Game.srm". */
  files: string[];
  bytes: number;
  note: string;
  /** Positions in `files` of what is the same in the next newer backup of this console. */
  same: number[];
  /** Positions of what is new or different since the backup of this console before this one; null for the first. */
  changed: number[] | null;
  /** Nothing at all differs from the backup before this one. */
  identical: boolean;
}

/** transfer.rs: Write */
export interface TransferWrite {
  from: string;
  to: string;
  shown: string;
  app: string;
  replaces: boolean;
}

/** lib.rs: TransferView */
export interface TransferPlan {
  writes: TransferWrite[];
  remove: string[];
  notes: string[];
  states_possible: boolean;
  title: string;
  same_console: boolean;
}

// ---------- events ----------

/** scan.rs: ScanProgress */
export interface ScanProgress {
  phase: "walk" | "index";
  done: number;
  total: number;
  label: string;
  found: number;
}

/** lib.rs: CoverProgress */
export interface CoverProgress {
  done: number;
  total: number;
  title: string;
}

/** lib.rs: ScrapeProgress */
export interface ScrapeProgress {
  done: number;
  total: number;
  title: string;
  /** Set once a game is finished. */
  game_id: number | null;
  cover: boolean;
  meta: boolean;
}

/** lib.rs: Progress */
export interface UploadProgress {
  game_id: number;
  title: string;
  file: string;
  sent: number;
  total: number;
  index: number;
  count: number;
}

/** pull.rs: LookedAt */
export interface ConsoleProgress {
  step: "folders" | "sheets";
  /** Folders or sheets that are done, and all of them. The total is 0 while the systems' own folders are looked at: they tell how many more there are. */
  done: number;
  total: number;
  /** The system's folder being looked at. */
  folder: string;
  files: number;
}

/** lib.rs: SaveProgress */
export interface SaveProgress {
  done: number;
  total: number;
  title: string;
}

/** lib.rs: JoinItem */
export interface JoinItem {
  /** The game; several discs can be of one. */
  id: number;
  path: string;
  file: string;
  tracks: number;
  bytes: number;
  /** Join the tracks, fix the marks of an existing one-file image, or nothing but old files to clear away. */
  kind: "join" | "fix" | "tracks";
  /** What can be deleted: the separate tracks with their .cue (or the CloneCD files), and the .cue.old of a correction. old_bytes counts the tracks. */
  old_files: number;
  old_bytes: number;
}

/** hare.rs: Health. "denied" = opened again since, with a new PIN. */
export type Health = "ok" | "offline" | "denied";

/** lib.rs: OnConsole */
export interface OnConsole {
  found: number;
  /** Titles of library games with only some of their files there. */
  incomplete: string[];
  /** Titles of games with all their discs there, but not the playlist that makes them one game. */
  loose: string[];
  /** "system/file" of games there that the library does not have under that name. */
  unknown: string[];
}

/** pull.rs: Found */
export interface OnlyThereGame {
  /** Tells the games apart, e.g. "SNES/Game.sfc". */
  path: string;
  title: string;
  file_name: string;
  system: string;
  discs: number;
  size: number;
  /** The file of a game on the PC that looks like the same one. */
  like: string | null;
  /** A file it needs that is not on the console. Such a game cannot be downloaded. */
  lacks: string | null;
}

/** lib.rs: Folder */
export interface Folder { path: string; free: number | null }

/** lib.rs: OnlyThere */
export interface OnlyThere {
  games: OnlyThereGame[];
  /** System -> where its games are on the PC. */
  places: Record<string, Folder>;
  /** Library folders that are there now. */
  roots: Folder[];
  problems: string[];
  /** Unix seconds of the look it comes from, if that was in an earlier connection. */
  since: number | null;
}

/** lib.rs: DownloadResult */
export interface DownloadResult {
  /** The new games in the library. */
  ids: number[];
  downloaded: number;
  bytes: number;
  errors: string[];
  stopped: boolean;
}

/** lib.rs: OldTracks */
export type OldTracks = "keep" | "move" | "delete";

/** lib.rs: JoinPlan */
export interface JoinPlan {
  items: JoinItem[];
  already: number;
  skipped: string[];
}

/** lib.rs: JoinProgress */
export interface JoinProgress {
  /** Comparing the tracks with the joined file before they are deleted. */
  checking: boolean;
  file: string;
  done: number;
  total: number;
  index: number;
  count: number;
}

/** lib.rs: JoinResult */
export interface JoinResult {
  done: number;
  /** Moved to the Recycle Bin, or the Trash on a Mac. */
  deleted_files: number;
  deleted_bytes: number;
  cancelled: boolean;
  problems: string[];
}

/** A console's own page (Over The Hare, or Down To The Wire over USB). */
export interface ConsolePage { name: string; url: string }
export interface Nearby {
  /** A console is on the USB cable, whether or not its page is open. */
  cable: boolean;
  pages: ConsolePage[];
}
