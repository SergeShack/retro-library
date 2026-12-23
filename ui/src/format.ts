import type { Status } from "./types";

export const STATUS_LABELS: Record<Status, string> = {
  not_played: "Not played", wishlist: "Wishlist", playing: "Playing",
  beaten: "Beaten", completed: "Completed 100%", dropped: "Dropped",
};
export const STATUS_ICONS: Record<Status, string> = {
  not_played: "○", wishlist: "☆", playing: "▶", beaten: "✓", completed: "★", dropped: "✕",
};

export function fmtDuration(sec: number): string {
  if (!sec) return "—";
  const min = Math.round(sec / 60), h = Math.floor(min / 60), m = min % 60;
  return h ? `${h} h ${m} min` : `${m} min`;
}

/** Unix seconds -> "19/12/2026, 21:59". */
export const fmtDate = (ts: number | null): string =>
  ts ? new Date(ts * 1000).toLocaleString("en-GB", { dateStyle: "short", timeStyle: "short" }) : "—";

export function fmtSize(b: number): string {
  if (b > 1 << 30) return (b / (1 << 30)).toFixed(1) + " GB";
  if (b > 1 << 20) return (b / (1 << 20)).toFixed(1) + " MB";
  return Math.max(1, Math.round(b / 1024)) + " KB";
}

/** Where deleted files go, as this system calls it. */
export const trashName = (): string => (navigator.userAgent.includes("Macintosh") ? "Trash" : "Recycle Bin");
