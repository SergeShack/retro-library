// How long something still takes, from how fast it went lately.

const WINDOW = 30_000;
/** Before this the speed says little. */
const SOONEST = 3_000;

export class Eta {
  private seen: { at: number; done: number }[] = [];

  reset(): void { this.seen = []; }

  /** Tells the progress and gives the text to show, empty while it is not known. */
  left(done: number, total: number, now = Date.now()): string {
    if (this.seen.length && done < this.seen.at(-1)!.done) this.reset(); // something new has begun
    this.seen.push({ at: now, done });
    // The last one before the window stays, so that slow steps have something to compare with.
    while (this.seen.length > 2 && this.seen[1]!.at < now - WINDOW) this.seen.shift();
    const first = this.seen[0]!;
    if (now - first.at < SOONEST || done <= first.done || done >= total) return "";
    return fmtLeft(((total - done) * (now - first.at)) / (done - first.done));
  }
}

/** Rounded, so that it does not flicker. */
export function fmtLeft(ms: number): string {
  const s = ms / 1000;
  if (s < 55) return `about ${Math.max(5, Math.ceil(s / 5) * 5)} s left`;
  const min = Math.round(s / 60);
  if (min < 60) return `about ${min} min left`;
  const m = Math.round(min / 5) * 5;
  return `about ${Math.floor(m / 60)} h${m % 60 ? ` ${m % 60} min` : ""} left`;
}
