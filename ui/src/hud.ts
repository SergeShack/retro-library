// The LED progress panel in the corner. What is under it gets no clicks and no hover.
import { $, el } from "./dom";
import { Eta } from "./eta";
import { fmtSize } from "./format";

const LEDS = 36;

interface HudUpdate {
  done?: number;
  /** 0 = unknown: the LEDs sweep. */
  total?: number;
  /** [done, total] in finer steps than the LEDs, for the time left. */
  exact?: [number, number];
  text?: string;
  sub?: string;
}

/** Progress in bytes, of all the files together. */
interface BytesUpdate {
  done: number;
  total: number;
  /** Which game or disc of how many, counted from 0. */
  index: number;
  count: number;
  text: string;
  sub: string;
}

class Hud {
  private readonly box = $("#progress");
  private readonly leds = Array.from({ length: LEDS }, () => el("i"));
  private timer: number | undefined;
  private readonly eta = new Eta();
  /** The bytes had the bar. It fills only once, so what comes after them sweeps. */
  private filled = false;

  constructor() { this.part("leds").append(...this.leds); }

  private part(cls: string): HTMLElement { return $("." + cls, this.box); }

  show(title: string, opts: { text?: string; thumb?: boolean; cancel?: () => unknown } = {}): void {
    clearTimeout(this.timer);
    this.box.className = "hud" + (opts.thumb ? " with-thumb" : "");
    this.box.hidden = false;
    this.part("hud-title").textContent = title;
    this.part("hud-thumb").hidden = !opts.thumb;
    this.part("hud-thumb").replaceChildren();
    const stop = this.part("hud-stop") as HTMLButtonElement;
    stop.hidden = !opts.cancel;
    stop.disabled = false;
    stop.onclick = () => { stop.disabled = true; return opts.cancel?.(); };
    this.eta.reset();
    this.filled = false;
    this.set({ text: opts.text ?? "", sub: "", done: 0, total: 0 });
  }

  /** 100% only when everything is there. */
  bytes({ done, total, index, count, text, sub }: BytesUpdate): void {
    const pct = total ? Math.floor((done / total) * 100) : 100;
    this.filled = false;
    this.set({ done: pct, total: 100, exact: [done, total], text: `${count > 1 ? `[${index + 1}/${count}] ` : ""}${text}`, sub: `${sub} — ${fmtSize(done)} of ${fmtSize(total)}` });
    this.count(pct + "%");
    this.filled = true;
  }

  set({ done, total = 0, exact, text, sub }: HudUpdate): void {
    if (text !== undefined) this.part("hud-text").textContent = text;
    if (sub !== undefined) this.part("hud-sub").textContent = sub;
    if (done === undefined) return;
    if (this.filled) done = total = 0;
    const pad = (n: number) => String(n).padStart(String(total || n).length, "0");
    const [d, t] = exact ?? [done, total];
    this.part("hud-eta").textContent = t ? this.eta.left(d, t) : "";
    this.count(total ? `${pad(done)}/${total}` : done ? String(done) : "");
    this.box.classList.toggle("sweep", !total);
    const lit = total ? Math.round((Math.min(done, total) / total) * LEDS) : 0;
    this.leds.forEach((led, i) => led.classList.toggle("on", i < lit));
  }

  count(text: string): void { this.part("hud-count").textContent = text; }

  thumb(url: string): void {
    const img = el("img", { src: url, alt: "" });
    img.addEventListener("load", () => this.part("hud-thumb").replaceChildren(img));
  }

  /** Light the whole bar green for a moment, then slide away. */
  done(text?: string, sub?: string): void {
    this.box.classList.remove("sweep");
    this.box.classList.add("complete");
    this.part("hud-stop").hidden = true;
    this.part("hud-eta").textContent = "";
    this.part("hud-title").textContent = "Complete";
    if (text) this.part("hud-text").textContent = text;
    if (sub !== undefined) this.part("hud-sub").textContent = sub;
    for (const led of this.leds) led.classList.add("on");
    this.timer = window.setTimeout(() => this.hide(), 1100);
  }

  hide(): void { clearTimeout(this.timer); this.box.hidden = true; }
}

export const hud = new Hud();
