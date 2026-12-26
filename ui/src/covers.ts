import { coverSrc } from "./api";
import { el } from "./dom";
import { isApp, state, sysByFolder } from "./state";
import type { Game } from "./types";

function coverUrl(g: Game): string | null {
  if (!g.cover) return null;
  // The cover path is part of the URL so a changed cover isn't served from cache.
  return coverSrc(g.id) + "?cors&v=" + encodeURIComponent(g.cover.slice(-24));
}

// ---------- faded covers ----------
// Many scans have grey where the print is black. Stretching the levels on screen brings the
// depth back; the cover files are never changed. Good covers are left alone.
const coverFilters = new Map<string, string>();
export const enhanceOn = (): boolean => state.settings.enhance_covers !== "0";

/** How far the levels go towards full black and white: all the way makes colours glaring. */
const STRENGTH = 0.6;

// Luminance histogram -> CSS filter. brightness(b) contrast(c) with these values is exactly
// (v - lo) / (hi - lo).
export function levelsFilter(hist: number[]): string {
  const total = hist.reduce((a, b) => a + b, 0);
  if (!total) return "";
  const at = (share: number): number => {
    let n = 0;
    for (const [i, count] of hist.entries()) { n += count; if (n >= total * share) return i; }
    return 255;
  };
  let lo = at(0.005), hi = at(0.995);
  if (lo <= 16 && hi >= 235) return "";
  // Caps: bright or dark artwork is often meant to be that way.
  lo = Math.min(lo, 50) * STRENGTH; hi = 255 - (255 - Math.max(hi, 225)) * STRENGTH;
  return `brightness(${(255 / (hi + lo)).toFixed(3)}) contrast(${(1 + 2 * lo / (hi - lo)).toFixed(3)})`;
}

function coverFilter(img: HTMLImageElement): string {
  let f = coverFilters.get(img.src);
  if (f !== undefined) return f;
  f = "";
  try {
    const k = Math.min(1, 160 / Math.max(img.naturalWidth, img.naturalHeight));
    const w = Math.max(1, Math.round(img.naturalWidth * k)), h = Math.max(1, Math.round(img.naturalHeight * k));
    const ctx = el("canvas", { width: w, height: h }).getContext("2d", { willReadFrequently: true });
    if (!ctx) throw new Error("no 2d canvas");
    ctx.drawImage(img, 0, 0, w, h);
    const px = ctx.getImageData(0, 0, w, h).data, hist = new Array<number>(256).fill(0);
    for (let i = 0; i < px.length; i += 4)
      if (px[i + 3]! > 127) hist[Math.round(0.299 * px[i]! + 0.587 * px[i + 1]! + 0.114 * px[i + 2]!)]!++;
    f = levelsFilter(hist);
  } catch (e) { console.warn("cover levels", e); }
  coverFilters.set(img.src, f);
  return f;
}

/** Cover picture, or the title on the system's colour when there is none. */
export function coverNode(g: Game, cls: string): HTMLElement {
  const box = el("div", { class: cls });
  const url = coverUrl(g);
  const placeholder = () => {
    const sys = sysByFolder(g.system);
    box.style.background = sys ? `linear-gradient(160deg, ${sys.color}, #1d1a2b)` : "";
    box.replaceChildren(el("div", { class: "ph", text: g.title }));
  };
  if (!url) { placeholder(); return box; }
  // Whole cover, never cropped: boxes differ in shape (SNES is wide, Saturn tall).
  // A blurred copy behind it fills the empty space.
  const bg = el("img", { class: "bg", crossorigin: "anonymous", src: url, loading: "lazy", alt: "" });
  const img = el("img", { class: "fg", crossorigin: "anonymous", src: url, loading: "lazy", alt: "" });
  if (enhanceOn() && !isApp(g)) {
    const known = coverFilters.get(url);
    if (known !== undefined) img.style.filter = known;
    else img.addEventListener("load", () => { img.style.filter = coverFilter(img); });
  }
  img.addEventListener("error", placeholder);
  box.append(bg, img);
  return box;
}
