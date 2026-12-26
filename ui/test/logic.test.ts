// Logic that needs no page.
import { mockConvertFileSrc, mockIPC } from "@tauri-apps/api/mocks";
import { beforeEach, describe, expect, it } from "vitest";
import { Eta, fmtLeft } from "../src/eta";
import { call, coverSrc, invoke, saveShotSrc } from "../src/api";
import { levelsFilter } from "../src/covers";
import { fmtDuration, fmtSize } from "../src/format";
import { isSortKey, visibleGames } from "../src/grid";
import { shotLabel } from "../src/saves";
import { state, type Filter } from "../src/state";
import type { SortKey } from "../src/types";
import { game } from "./app";
import { notAGame } from "../src/emulators";

describe("grid", () => {
  beforeEach(() => {
    state.games = [
      game(1, "Zelda", { rating: 5, devices: [1], tags: ["RPG"], year: "1991", play_seconds: 10, last_played: 300 }),
      game(2, "Aladdin", { rating: 5, status: "beaten", play_seconds: 99, last_played: 100 }),
      game(3, "Metroid", { system: "Game Boy Advance", genre: "Platform", last_played: 200 }),
      game(4, "Lost", { missing: true, tags: ["RPG"] }),
      game(5, "Mystery", { system: null }),
    ];
    Object.assign(state, { filter: { kind: "all", value: null }, search: "", sort: "title" });
  });
  const shown = (o: { filter?: Filter; search?: string; sort?: SortKey }) => { Object.assign(state, o); return visibleGames().map((g) => g.title); };

  it.each<[Filter, string[]]>([
    [{ kind: "all", value: null }, ["Aladdin", "Metroid", "Mystery", "Zelda"]],
    [{ kind: "missing", value: null }, ["Lost"]],
    [{ kind: "nowhere", value: null }, ["Aladdin", "Metroid", "Mystery"]],
    [{ kind: "device", value: 1 }, ["Zelda"]],
    [{ kind: "status", value: "beaten" }, ["Aladdin"]],
    [{ kind: "system", value: "Game Boy Advance" }, ["Metroid"]],
    [{ kind: "system", value: "" }, ["Mystery"]],
    [{ kind: "tag", value: "RPG" }, ["Zelda"]],
  ])("filters by %o", (filter, expected) => expect(shown({ filter })).toEqual(expected));

  it.each<[string, string[]]>([
    ["  ZEL ", ["Zelda"]], ["rpg", ["Zelda"]], ["1991", ["Zelda"]], ["platform", ["Metroid"]], [".sfc", ["Aladdin", "Metroid", "Mystery", "Zelda"]], ["nope", []],
  ])("searches for %j", (search, expected) => expect(shown({ search })).toEqual(expected));

  it("combines the search with the filter", () => {
    expect(shown({ filter: { kind: "status", value: "beaten" }, search: "zelda" })).toEqual([]);
  });

  it.each<[SortKey, string[]]>([
    ["title", ["Aladdin", "Metroid", "Mystery", "Zelda"]],
    ["rating", ["Aladdin", "Zelda", "Metroid", "Mystery"]],
    ["played", ["Aladdin", "Zelda", "Metroid", "Mystery"]],
    ["recent", ["Zelda", "Metroid", "Aladdin", "Mystery"]],
    ["added", ["Mystery", "Metroid", "Aladdin", "Zelda"]],
  ])("sorts by %s", (sort, expected) => expect(shown({ sort })).toEqual(expected));

  it("knows its sort keys", () => {
    expect(isSortKey("rating")).toBe(true);
    for (const bad of ["", "size", "toString", "constructor"]) expect(isSortKey(bad)).toBe(false);
  });
});

describe("faded covers", () => {
  const hist = (from: number, to: number) => Array.from({ length: 256 }, (_, i) => (i >= from && i <= to ? 10 : 0));
  /** What the browser does with the filter, for one grey level. */
  const apply = (css: string, v: number) => {
    const [, b, c] = css.match(/^brightness\((.+)\) contrast\((.+)\)$/)!.map(Number);
    return (v * b! - 127.5) * c! + 127.5;
  };

  it("leaves good and empty covers alone", () => {
    expect(levelsFilter(hist(0, 255))).toBe("");
    expect(levelsFilter(hist(10, 240))).toBe("");
    expect(levelsFilter(new Array<number>(256).fill(0))).toBe("");
  });
  it("takes grey most of the way to black and white", () => {
    const f = levelsFilter(hist(50, 230));
    expect(Math.abs(apply(f, 30))).toBeLessThan(2);
    expect(Math.abs(apply(f, 240) - 255)).toBeLessThan(2);
    expect(apply(f, 50)).toBeGreaterThan(15);
  });
  it("is careful with artwork that is meant to be bright or dark", () => {
    expect(Math.abs(apply(levelsFilter(hist(150, 255)), 30))).toBeLessThan(2);
    expect(Math.abs(apply(levelsFilter(hist(0, 60)), 237) - 255)).toBeLessThan(2);
  });
});

it.each([
  ["states/SNES/Chrono.sfc.3.bmp", "Slot 3"], ["states/SNES/Chrono.sfc.auto.bmp", "Auto"],
  ["states/GBA/Quest.state.png", "Slot 0"], ["states/GBA/Quest.state2.png", "Slot 2"], ["states/GBA/Quest.state.auto.png", "Auto"],
  ["states/NDS/Pocket_4.dss.bmp", "Slot 4"], ["states/SNES/picture.png", "State"],
  ["states/SNES/Chrono.sfc.3.state", null], ["saves/Chrono.png", null],
  ["states/PSP/UCES00422_1.00_2.jpg", "Slot 2"],
  ["saves/PSP/UCES00422DATA00/PIC1.jpg", null],
])("labels the state picture %s as %s", (path, label) => expect(shotLabel(path)).toBe(label));

it("formats sizes and play time", () => {
  expect([fmtSize(1), fmtSize(2048), fmtSize(5 * 2 ** 20), fmtSize(3 * 2 ** 30)]).toEqual(["1 KB", "2 KB", "5.0 MB", "3.0 GB"]);
  expect([fmtDuration(0), fmtDuration(90), fmtDuration(3600), fmtDuration(7260)]).toEqual(["—", "2 min", "1 h 0 min", "2 h 1 min"]);
  expect(fmtDuration(3599)).toBe("1 h 0 min");
});

describe("backend calls", () => {
  beforeEach(() => { document.body.innerHTML = '<div id="toasts"></div><dialog open><p class="msg"></p></dialog>'; });

  it("passes arguments and results through", async () => {
    mockIPC((cmd, args) => [cmd, args]);
    expect(await invoke("set_cover", { id: 7, src: "" })).toEqual(["set_cover", { id: 7, src: "" }]);
  });
  it("shows an error, also in the open dialog, and passes it on", async () => {
    mockIPC(() => { throw "Wrong PIN"; });
    await expect(call("console_refresh")).rejects.toBe("Wrong PIN");
    expect(document.querySelector(".toast.err")?.textContent).toBe("Wrong PIN");
    expect(document.querySelector("dialog .msg")?.textContent).toBe("Wrong PIN");
  });
  it("leaves errors of invoke() to the caller", async () => {
    mockIPC(() => { throw "no"; });
    await expect(invoke("console_refresh")).rejects.toBe("no");
    expect(document.querySelector(".toast")).toBeNull();
  });
  it("builds picture addresses the Rust side understands", () => {
    mockConvertFileSrc("windows");
    expect(coverSrc(12)).toBe("http://cover.localhost/12");
    expect(saveShotSrc(3, 1)).toBe("http://saveshot.localhost/3/1");
  });
});

it.each([
  ["com.retroarch.aarch64", "emulator"], ["org.ppsspp.ppssppgold", "emulator"], ["com.dsemu.drastic", "emulator"],
  ["io.github.lime3ds.android", "emulator"], ["io.github.rfandango.azahar", "emulator"], ["com.rfandango.haku_x", "emulator"],
  ["com.limelight.unofficialA", "streaming"], ["com.retrohrai.launcher", "launcher"],
  ["io.github.sergeshack.descent2ds", null], ["io.github.kyannon.gbads", null], ["com.retroarchive", null],
])("knows what is not a game: %s", (pkg, kind) => {
  expect(notAGame(pkg)).toBe(kind);
});

describe("time left", () => {
  it("comes from the speed of late, and only when that says something", () => {
    const eta = new Eta();
    expect(eta.left(0, 100, 0)).toBe("");
    expect(eta.left(2, 100, 2_000)).toBe("");
    expect(eta.left(4, 100, 4_000)).toBe("about 2 min left");
    // Ten times faster from here on: the slow start is forgotten.
    for (let s = 5; s <= 8; s++) eta.left(4 + (s - 4) * 10, 1000, s * 1000);
    for (let s = 9; s <= 45; s++) eta.left(44 + (s - 8) * 10, 1000, s * 1000);
    expect(eta.left(424, 1000, 46_000)).toBe("about 1 min left");
    expect(eta.left(1000, 1000, 100_000)).toBe("");
    // Something else begins.
    expect(eta.left(0, 50, 101_000)).toBe("");
  });

  it("says nothing while nothing moves", () => {
    const eta = new Eta();
    eta.left(5, 10, 0);
    expect(eta.left(5, 10, 60_000)).toBe("");
  });

  it("is rounded", () => {
    expect([1_000, 21_000, 58_000, 150_000, 3_700_000, 9_000_000].map(fmtLeft)).toEqual(
      ["about 5 s left", "about 25 s left", "about 1 min left", "about 3 min left", "about 1 h left", "about 2 h 30 min left"]);
  });
});
