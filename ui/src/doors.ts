// Blast doors: the ones over the game bay on navigation, and the big ones at startup.
import { call } from "./api";
import { $, sleep } from "./dom";

const calmMotion = matchMedia("(prefers-reduced-motion: reduce)");
let doorSeq = 0;

/** The doors close over the game bay, the content swaps, and they slide open again. */
export async function doorsSwap(fn: () => void): Promise<void> {
  if (calmMotion.matches) { fn(); return; }
  const seq = ++doorSeq;
  const doors = $("#doors");
  doors.classList.add("closed");
  await sleep(230);
  if (seq !== doorSeq) return; // a newer navigation took over; it will finish the job
  fn();
  await sleep(90);
  if (seq === doorSeq) doors.classList.remove("closed");
}

// Wait until the fonts and the covers in view are decoded, show the (hidden) window,
// and only then slide the doors open, so the animation runs on an idle page.
export async function openBootDoors(): Promise<void> {
  const boot = $("#boot");
  const imgs = [...document.querySelectorAll<HTMLImageElement>("#grid img")].slice(0, 80);
  for (const i of imgs) i.loading = "eager";
  await Promise.race([
    Promise.all([document.fonts.ready, ...imgs.map((i) => i.decode().catch(() => {}))]),
    sleep(2500),
  ]);
  try { await call("show_main"); } catch { /* shown by the backend's own timer */ }
  if (calmMotion.matches) { boot.remove(); return; }
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  await sleep(120);
  boot.classList.add("open");
  boot.addEventListener("transitionend", () => boot.remove(), { once: true });
  setTimeout(() => boot.remove(), 1500);
}
