// The page itself: what is drawn and which commands the buttons send.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Device, OnlyThere, OnlyThereGame, SaveBackup, TransferPlan } from "../src/types";
import type { Backend } from "./app";
import { $, BRICK, cardOf, click, connect, DUO, emit, game, settle, startApp, texts, titles, type } from "./app";

const library = () => [
  game(1, "Zelda", { rating: 4, status: "beaten", tags: ["RPG"], devices: [1], year: "1991" }),
  game(2, "Aladdin", { cover: "C:\\covers\\2.png" }),
  game(3, "Metroid", { system: "Game Boy Advance" }),
  game(4, "Pocket Game", { system: "Android", path: "android://com.game" }),
];

const backup = (id: number, device: typeof BRICK, more: Partial<SaveBackup> = {}): SaveBackup =>
  ({ id, created_at: 1_766_000_000 + id, device: device.name, device_id: device.id, files: ["saves/Zelda.srm"], bytes: 8192, note: "", same: [], changed: null, identical: false, ...more });

const menuRow = (label: string): HTMLElement => {
  const row = [...document.querySelectorAll<HTMLElement>("#ctx .mi")].find((m) => m.querySelector(".mi-l")?.textContent === label);
  if (!row) throw new Error(`No "${label}" in the menu: ${texts("#ctx .mi-l").join(", ")}`);
  return row;
};
const openMenu = (title: string) => cardOf(title).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));

describe("grid", () => {
  it("opens the panel on a click, not with the menu", async () => {
    await startApp(library());
    openMenu("Zelda");
    expect([$("#details").hidden, cardOf("Zelda").classList.contains("sel"), $("#ctx").hidden]).toEqual([true, true, false]);
    await click(cardOf("Zelda"));
    expect($("#details").hidden).toBe(false);
    openMenu("Metroid");
    expect($<HTMLTextAreaElement>("#details .title-input").value).toBe("Metroid");
    // A menu left open would take the Escape of the next test.
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect($("#ctx").hidden).toBe(true);
  });

  it("shows the version", async () => {
    await startApp(library());
    expect($("#version").textContent).toBe("vtest");
  });

  it("draws the library and the sidebar", async () => {
    await startApp(library());
    expect(titles()).toEqual(["Aladdin", "Metroid", "Pocket Game", "Zelda"]);
    expect($("#count").textContent).toBe("4 games");
    expect(cardOf("Zelda").textContent).toContain("✓ Beaten");
    expect(cardOf("Zelda").getAttribute("title")).toBe(`Zelda\n${library()[0]!.file_name}`);
    expect(cardOf("Zelda").querySelector(".stars")?.textContent).toBe("★★★★");
    expect(cardOf("Aladdin").querySelector<HTMLImageElement>("img.fg")?.src).toMatch(/^http:\/\/cover\.localhost\/2\?/);
    expect(texts("#nav-systems a")).toEqual(["SNES2", "Game Boy Advance1", "Android1"]);
    expect(document.querySelector("#boot")).toBeNull();
  });

  it("tells games of one name apart", async () => {
    await startApp([
      game(1, "Final Fantasy V", { file_name: "Final Fantasy V (J) [T-Rus10].smc" }),
      game(2, "Final Fantasy V", { file_name: "Final Fantasy V (J) [T-Eng].smc" }),
      game(3, "Road Rash", { file_name: "Road Rash (USA).cue", path: "E:\\Redump\\Road Rash (USA).cue" }),
      game(4, "Road Rash", { file_name: "Road Rash (USA).cue", path: "E:\\Copied\\Road Rash (USA).cue" }),
      game(5, "Road Rash", { file_name: "Road Rash (USA).gba", system: "Game Boy Advance" }),
      game(6, "Metroid", { file_name: "Metroid (USA).smc" }),
    ]);
    expect(texts("#grid .g").sort()).toEqual(["(J) [T-Eng] · SNES", "(J) [T-Rus10] · SNES", "(USA) · Copied · SNES", "(USA) · Redump · SNES", "Game Boy Advance", "SNES"]);
  });

  it("shows the games with saves", async () => {
    await startApp(library().map((g) => ({ ...g, has_saves: g.id === 3 })));
    expect(texts("#nav-main a")).toEqual(["All games4", "With saves1"]);
    await click($("#nav-main a:nth-child(2)"));
    await settle();
    expect(titles()).toEqual(["Metroid"]);
  });

  it("invites to add a folder when empty", async () => {
    await startApp([]);
    expect([$("#empty").hidden, $("#grid").hidden]).toEqual([false, true]);
  });

  it("filters from the sidebar, searches and remembers the sorting", async () => {
    const app = await startApp(library());
    await click([...document.querySelectorAll("#nav-tags a")][0]!);
    expect(titles()).toEqual(["Zelda"]);
    await click($("#nav-main a"));
    await type("#search", "metr");
    expect(titles()).toEqual(["Metroid"]);
    await type("#search", "");
    await type("#sort", "rating", "change");
    expect(titles()[0]).toBe("Zelda");
    expect(app.sent("set_setting")).toEqual([{ key: "sort", value: "rating" }]);
  });

  it("marks a clicked card without building the others again", async () => {
    await startApp(library());
    const before = [...document.querySelectorAll(".card")];
    await click(cardOf("Zelda"));
    await click(cardOf("Metroid"));
    expect([...document.querySelectorAll(".card")]).toEqual(before);
    expect([...document.querySelectorAll(".card")].every((c, i) => c === before[i])).toBe(true);
    expect([...document.querySelectorAll(".card.sel .t")].map((e) => e.textContent)).toEqual(["Metroid"]);
  });

  it("selects with Ctrl and Shift", async () => {
    await startApp(library());
    await click(cardOf("Aladdin"));
    await click(cardOf("Pocket Game"), { shiftKey: true });
    expect($("#sel-info").textContent).toBe("3 selected");
    await click(cardOf("Metroid"), { ctrlKey: true });
    expect($("#sel-info").textContent).toBe("2 selected");
    expect([...document.querySelectorAll(".card.sel .t")].map((e) => e.textContent)).toEqual(["Aladdin", "Pocket Game"]);
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect([$("#sel-info").textContent, $("#details").hidden]).toEqual(["", true]);
  });
});

describe("details", () => {
  it("keeps the game in view when the panel opens or the game is renamed", async () => {
    await startApp(library());
    const scroll = vi.spyOn(Element.prototype, "scrollIntoView");
    await click(cardOf("Zelda"));
    expect(scroll.mock.contexts).toEqual([cardOf("Zelda")]); // the panel opened
    await click(cardOf("Metroid"));
    await click(cardOf("Zelda"));
    expect(scroll).toHaveBeenCalledTimes(1); // it was open already
    scroll.mockClear();
    await type("#details .two select", "playing", "change");
    expect(scroll).not.toHaveBeenCalled();
    await type("#details .title-input", "A Link to the Past", "change");
    expect(titles()[0]).toBe("A Link to the Past");
    expect(scroll.mock.contexts).toEqual([cardOf("A Link to the Past")]);
    scroll.mockRestore();
  });

  it("edits the rating, status, title and tags", async () => {
    const app = await startApp(library());
    await click(cardOf("Zelda"));
    const stars = () => [...document.querySelectorAll("#details .rating span")];
    await click(stars()[3]!); // the current star clears
    await click(stars()[1]!);
    await type("#details .two select", "playing", "change");
    await type("#details .title-input", "Zelda\n3", "change");
    expect($("#details .title-input").dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", cancelable: true }))).toBe(false);
    expect(app.sent("update_game")).toEqual([{ rating: 0 }, { rating: 2 }, { status: "playing" }, { title: "Zelda 3" }].map((patch) => ({ id: 1, patch })));
    expect(titles()).toContain("Zelda 3");
    const tag = $<HTMLInputElement>("#details .chips input");
    tag.value = "co-op, RPG";
    tag.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await settle();
    expect(app.sent("set_game_tags")).toEqual([{ id: 1, tags: ["RPG", "co-op"] }]);
    expect(texts("#nav-tags a")).toEqual(["# RPG1", "# co-op1"]);
  });

  it("offers an Android game no console buttons", async () => {
    await startApp(library());
    await connect();
    await click(cardOf("Pocket Game"));
    expect(texts("#details button")).not.toContain("To console");
    expect(document.querySelector("#details .saves")).toBeNull();
  });

  it("lists backups with their pictures and deletes one only after a yes", async () => {
    const rows = [backup(1, BRICK, { files: ["saves/Zelda.srm", "states/SNES/Zelda.sfc.2.bmp", "states/SNES/Zelda.sfc.2.state", "states/SNES/Zelda.sfc.auto.bmp"] })];
    const answers = { list_save_backups: () => rows, delete_save_backup: () => null };
    const no = await startApp(library(), answers, "Cancel");
    await click(cardOf("Zelda"));
    expect($("#details .when span").textContent).toBe("Brick · 1 save, 1 state · 8 KB");
    expect(texts("#details .shot span")).toEqual(["Auto", "Slot 2"]);
    await click('#details button[title="Delete this backup"]');
    expect(no.sent("delete_save_backup")).toEqual([]);
    const yes = await startApp(library(), answers, "Delete");
    await click(cardOf("Zelda"));
    await click('#details button[title="Delete this backup"]');
    expect(yes.sent("delete_save_backup")).toEqual([{ backupId: 1 }]);
  });

  it("shows only what differs between backups", async () => {
    const files = ["saves/Zelda.srm", "states/SNES/Zelda.sfc.2.bmp", "states/SNES/Zelda.sfc.2.state", "states/SNES/Zelda.sfc.auto.bmp", "states/SNES/Zelda.sfc.auto.state"];
    const rows = [
      backup(3, BRICK, { files, changed: [], identical: true }),
      backup(2, BRICK, { files, changed: [4, 3], same: [0, 1, 2, 3, 4] }),
      backup(1, BRICK, { files, same: [0, 1, 2] }),
    ];
    await startApp(library(), { list_save_backups: () => rows });
    await click(cardOf("Zelda"));
    const items = () => [...document.querySelectorAll("#details .save-item")].map((x) => [...x.querySelectorAll(".shot span")].map((s) => s.textContent).join());
    expect(items()).toEqual(["Auto,Slot 2", "", "Auto"]);
    expect(texts("#details .changes")).toEqual(["nothing changed since the backup before", "changed: Auto"]);
    await click([...document.querySelectorAll("#details .shots-same")].at(-1)!);
    expect(items()[2]).toBe("Auto,Slot 2");
  });

  it("says since when nothing has changed", async () => {
    await startApp(library(), { backup_saves: () => ({ saved: 0, unchanged: 1, unchanged_since: 1_766_000_000, empty: 0, files: 0, bytes: 0, other_files: 0, notes: [] }) });
    await connect();
    await click(cardOf("Zelda"));
    await click("#details .save-tools button");
    expect($("#toasts").textContent).toContain("Nothing changed since the backup from");
  });
});

describe("manuals", () => {
  it("downloads the manual of a game, then opens it", async () => {
    const app = await startApp(library(), {
      download_manuals: async ({ ids }) => {
        await emit("manual-progress", { done: 0, total: 1, title: "Zelda", game_id: null, found: false });
        Object.assign(app.games[0]!, { manual: "C:\\games\\manuals\\Zelda.pdf" });
        return { total: ids.length, found: 1, had: 0, not_found: [], no_manual: [], errors: [], stopped: null };
      },
      open_manual: () => null,
    });
    await click(cardOf("Zelda"));
    expect(texts("#details button")).not.toContain("Open manual");
    await click($('#details button[title="Download the manual (ScreenScraper)"]'));
    expect(app.sent("download_manuals")).toEqual([{ ids: [1] }]);
    expect($("#toasts").textContent).toContain('The manual of "Zelda" is downloaded.');
    expect(document.querySelector('#details button[title="Download the manual (ScreenScraper)"]')).toBeNull();
    await click([...document.querySelectorAll("#details .manual-row button")][0]!);
    expect(app.sent("open_manual")).toEqual([{ id: 1 }]);
  });

  it("tells when ScreenScraper has none and offers a search in the menu", async () => {
    const app = await startApp(library(), {
      download_manuals: () => ({ total: 1, found: 0, had: 0, not_found: [], no_manual: ["Metroid"], errors: [], stopped: null }),
    });
    openMenu("Metroid");
    await click(menuRow("Download manual"));
    expect(app.sent("download_manuals")).toEqual([{ ids: [3] }]);
    expect($("#toasts").textContent).toContain('ScreenScraper has no manual for "Metroid"');
    openMenu("Metroid");
    await click(menuRow("Search manual online"));
    const open = app.calls.find((c) => c.cmd === "plugin:opener|open_url");
    expect(String(open?.args["url"])).toBe("https://archive.org/search?query=Metroid%20Game%20Boy%20Advance%20manual");
  });

  it("keeps saved passwords that were not typed again", async () => {
    const app = await startApp(library(), {
      get_screenscraper: () => ({ dev_id: "me", has_dev_password: true, user: "", has_password: false }),
      set_screenscraper: ({ devId, user }) => ({ dev_id: devId, has_dev_password: true, user, has_password: true }),
    });
    await click("#btn-settings");
    expect($<HTMLInputElement>("#ss-devid").value).toBe("me");
    expect($<HTMLInputElement>("#ss-devpass").placeholder).toBe("Saved (type to change)");
    await type("#ss-user", "player");
    await type("#ss-pass", "pw");
    await click("#ss-save");
    expect(app.sent("set_screenscraper")).toEqual([{ devId: "me", devPassword: null, user: "player", password: "pw" }]);
    expect($("#ss-state").textContent).toBe("Manuals can be downloaded.");
  });
});

describe("walkthroughs", () => {
  const opened = (app: Awaited<ReturnType<typeof startApp>>) => app.calls.filter((c) => c.cmd === "plugin:opener|open_url").map((c) => String(c.args["url"]));
  const button = () => $('#details button[title^="Walkthrough:"]');

  it("opens the page of the game or a search", async () => {
    const app = await startApp(library(), {
      find_walkthrough: ({ id }) => ({ url: `https://strategywiki.org/${id}`, found: id === 1 }),
    });
    await click(cardOf("Zelda"));
    await click(button());
    await click(menuRow("StrategyWiki"));
    expect($("#toasts").textContent).toBe("");
    await click(button());
    await click(menuRow("Search GameFAQs"));
    await click(button());
    await click(menuRow("Search archive.org"));
    openMenu("Metroid");
    await click(menuRow("StrategyWiki"));
    expect($("#toasts").textContent).toContain('No StrategyWiki page was found for "Metroid"');
    expect(opened(app)).toEqual(["https://strategywiki.org/1", "https://gamefaqs.gamespot.com/search?game=Zelda",
      "https://archive.org/search?query=Zelda%20guide", "https://strategywiki.org/3"]);
  });

  it("keeps the user's own file", async () => {
    const set = (id: number, walkthrough: string | null) => structuredClone(Object.assign(app.games[id - 1]!, { walkthrough }));
    const app: Awaited<ReturnType<typeof startApp>> = await startApp(library(), {
      attach_walkthrough: ({ id, src }) => set(id, src),
      open_walkthrough: () => null,
      remove_walkthrough: ({ id }) => set(id, null),
    }, "Remove");
    await click(cardOf("Zelda"));
    expect(texts("#details button")).not.toContain("Open walkthrough");
    await click(button());
    await click(menuRow("Attach a PDF or TXT file…"));
    expect(app.sent("attach_walkthrough")).toEqual([{ id: 1, src: "Remove" }]); // what the made-up dialog answers
    await click($("#details .manual-row .grow"));
    expect(app.sent("open_walkthrough")).toEqual([{ id: 1 }]);
    await click(button());
    expect(texts("#ctx .mi-l")).not.toContain("Attach a PDF or TXT file…");
    await click($('#details button[title="Remove the walkthrough…"]'));
    expect(app.sent("remove_walkthrough")).toEqual([{ id: 1 }]);
    expect(document.querySelector("#details .manual-row")).toBeNull();
  });

  it("asks before it removes, and has only links for Android games", async () => {
    const app = await startApp([game(1, "Zelda", { walkthrough: "C:\\w\\Zelda.txt" }), ...library().slice(3)]);
    await click(cardOf("Zelda"));
    await click($('#details button[title="Remove the walkthrough…"]'));
    expect(app.sent("remove_walkthrough")).toEqual([]);
    await click(cardOf("Pocket Game"));
    await click(button());
    expect(texts("#ctx .mi-l")).toEqual(["StrategyWiki", "Search GameFAQs", "Search archive.org"]);
  });
});

describe("Nintendo 3DS", () => {
  it("warns about an encrypted file and counts a save folder as one save", async () => {
    const files = ["saves/3DS/00040000001BFB00/00000001.metadata", "saves/3DS/00040000001BFB00/00000001/a/b.sav", "states/3DS/00040000001BFB00.01.cst"];
    await startApp([game(1, "Metroid", { system: "3DS", title_id: "00040000001BFB00", encrypted: true })], {
      list_save_backups: () => [{ id: 5, created_at: 1_790_000_000, device: "Duo", device_id: 2, files, bytes: 100, note: "", same: [], changed: null, identical: false }],
    });
    await click(cardOf("Metroid"));
    await settle();
    expect($("#details").textContent).toContain("Encrypted file");
    expect($(".save-item .when span").textContent).toContain("1 save, 1 state");
  });
});

describe("context menu", () => {
  it("changes every selected game", async () => {
    const app = await startApp(library());
    await click(cardOf("Zelda"));
    await click(cardOf("Aladdin"), { ctrlKey: true });
    openMenu("Aladdin");
    expect($("#ctx .mhead").textContent).toBe("2 games");
    expect(menuRow("Send to console").className).toContain("off");
    await click(menuRow("★★★☆☆"));
    expect(app.sent("update_game").map((a) => [a.id, a.patch])).toEqual([[1, { rating: 3 }], [2, { rating: 3 }]]);
    expect($("#ctx").hidden).toBe(true);
  });

  it("copies titles without touching the web clipboard, which can ask to read it", async () => {
    const web = vi.fn();
    Object.defineProperty(navigator, "clipboard", { value: { writeText: web, readText: web, read: web, write: web }, configurable: true });
    const app = await startApp(library());
    await click(cardOf("Zelda"));
    openMenu("Zelda");
    await click(menuRow("Copy title"));
    expect(app.calls.filter((c) => c.cmd.includes("clipboard")).map((c) => [c.cmd, c.args["text"]])).toEqual([["plugin:clipboard-manager|write_text", "Zelda"]]);
    expect(web).not.toHaveBeenCalled();
    expect(texts(".toast")).toEqual(["Copied"]);
  });

  it("selects the game under the pointer and closes on Escape", async () => {
    await startApp(library());
    await click(cardOf("Zelda"));
    openMenu("Metroid");
    expect($("#ctx .mhead").textContent).toBe("Metroid");
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    expect($("#ctx").hidden).toBe(true);
    expect($<HTMLInputElement>("#details .title-input").value).toBe("Metroid");
  });
});

describe("room on the consoles", () => {
  const GB = 1 << 30;
  const duo = (free: number, more = {}): Device => ({ ...DUO, space: { at: Date.now() / 1000, volumes: [{ name: "SD card", free: free * GB, total: 400 * GB }, { name: "Internal storage", free: 40 * GB, total: 100 * GB }],
    used: [{ volume: 0, folder: "SNES", bytes: 60 * GB }, { volume: 0, folder: "Game Boy Advance", bytes: 90 * GB }], ...more } });
  const later = () => new Promise((r) => setTimeout(r, 200));

  it("shows it under each console, also from the last time", async () => {
    const brick = { ...BRICK, space: { at: Date.now() / 1000 - 2 * 86400, volumes: [{ name: "Card", free: 187 * GB, total: 0 }], used: [] } };
    await startApp(library(), { list_devices: () => [brick, duo(5), { ...BRICK, id: 3, name: "Old" }] });
    expect(texts(".gauge-text")).toEqual(["187 GB free2 days ago", "5.0 GB freetoday"]);
    // No strip without the size of the card. Red when it is nearly full.
    expect([...document.querySelectorAll(".gauge")].map((g) => [g.className, !!g.querySelector(".tube")])).toEqual([["gauge old", false], ["gauge low old", true]]);
  });

  it("shows what takes it up, and foretells what is left", async () => {
    const app = await startApp(library(), {
      list_devices: () => [duo(200)], console_connect: () => ({ device: duo(200), base: "http://10.0.0.6", rom_folders: ["SNES"] }), send_size: () => 3 * GB,
      send_to_console: ({ ids }) => ids.map((id) => ({ id, title: "", ok: true, error: null, note: null })),
    });
    await connect();
    expect(texts(".gauge-text")).toEqual(["200 GB freeof 400 GB"]);
    expect(texts(".store-head")).toEqual(["SD card200 GB free of 400 GB", "Internal storage40 GB free of 100 GB"]);
    expect(texts(".legend span")).toEqual(["Game Boy Advance 90 GB", "SNES 60 GB", "Everything else 50 GB", "Everything else 60 GB"]);
    const [a, b] = document.querySelectorAll<HTMLElement>(".card");
    a!.click();
    b!.dispatchEvent(new MouseEvent("click", { bubbles: true, ctrlKey: true }));
    await later();
    expect(app.sent("send_size")).toHaveLength(1);
    expect($("#sel-space").textContent).toBe("3.0 GB, 197 GB left");
    await click("#btn-send-selected");
    expect(app.sent("send_to_console")).toHaveLength(1);
  });

  it("asks before it sends more than fits", async () => {
    const app = await startApp(library(), {
      list_devices: () => [duo(1)], console_connect: () => ({ device: duo(1), base: "http://10.0.0.6", rom_folders: [] }), send_size: () => 3 * GB });
    await connect();
    await click(cardOf("Zelda"));
    await click("#details button.primary");
    expect(app.sent("send_to_console")).toEqual([]);
  });
});

describe("console", () => {
  it("connects, sends with progress, and deletes only after a yes", async () => {
    let finish = () => {};
    const app = await startApp(library(), {
      send_to_console: ({ ids }) => new Promise((r) => { finish = () => r(ids.map((id) => ({ id, title: "Zelda", ok: true, error: null, note: "Now install it in Azahar" }))); }),
      remove_from_console: () => ({ removed: 1, files: 1, errors: [] }),
      console_disconnect: () => null,
    }, "Delete");
    await connect();
    expect(app.sent("console_connect")).toEqual([{ deviceId: 1, name: "", host: "10.0.0.5", usbHost: "", pin: "1234" }]);
    expect($("#btn-console").textContent).toBe("● Brick");
    await click(cardOf("Zelda"));
    await click("#details button.primary");
    await emit("upload-progress", { game_id: 1, title: "Zelda", file: "Zelda.sfc", sent: 512, total: 1024, index: 0, count: 1 });
    expect([$(".hud-count").textContent, $(".hud-sub").textContent, document.querySelectorAll(".leds .on").length]).toEqual(["50%", "Zelda.sfc — 1 KB of 1 KB", 18]);
    finish();
    await settle();
    expect(app.sent("send_to_console")).toEqual([{ ids: [1] }]);
    expect($("#progress").hidden).toBe(true);
    expect($("#toasts").textContent).toContain('"Zelda": Now install it in Azahar');
    await click("#details button.danger");
    expect(app.sent("remove_from_console")).toEqual([{ ids: [1] }]);
    await click("#c-disconnect");
    expect($("#btn-console").textContent).toBe("● Console sync");
  });

  it("connects with the cable address alone and keeps an address for each way", async () => {
    const app = await startApp(library());
    await click("#btn-console");
    await type("#c-device", String(DUO.id), "change");
    expect([$<HTMLInputElement>("#c-host").value, $<HTMLInputElement>("#c-usb").value]).toEqual(["10.0.0.6", "10.42.0.1"]);
    await type("#c-host", "");
    await type("#c-pin", "1234");
    await click("#c-connect");
    expect(app.sent("console_connect")).toEqual([{ deviceId: 2, name: "", host: "", usbHost: "10.42.0.1", pin: "1234" }]);
  });

  it("says when another entry of the same handheld was meant", async () => {
    await startApp(library(), { console_connect: () => ({ device: DUO, base: "http://10.0.0.5", rom_folders: [] }) });
    await click("#btn-console");
    expect(texts("#c-device option")).toEqual(["Brick · TortOS", "Duo · Android", "＋ New network console…"]);
    await type("#c-pin", "1234");
    await click("#c-connect");
    expect($("#btn-console").textContent).toBe("● Duo");
    expect($("#toasts").textContent).toContain("Connected: Duo, because Android is running there");
  });

  it("asks for the PIN and shows why a login failed", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const app = await startApp(library(), { console_connect: () => { throw "Wrong PIN"; } });
    await click("#btn-console");
    await click("#c-connect");
    expect([$("#c-msg").textContent, app.sent("console_connect").length]).toEqual(["Enter an address and the PIN", 0]);
    await type("#c-pin", "9999");
    await click("#c-connect");
    expect([$("#c-msg").textContent, $("#c-connect").textContent, $<HTMLButtonElement>("#c-connect").disabled]).toEqual(["Wrong PIN", "Connect", false]);
  });

  it("adds the ticked Android games", async () => {
    const app = await startApp(library(), {
      console_apps: () => [
        { package: "org.ppsspp.ppsspp", label: "PPSSPP", game: true, version: "1", in_library: false },
        { package: "com.a", label: "A", game: true, version: "1", in_library: false },
        { package: "com.b", label: "B", game: true, version: "1", in_library: true },
        { package: "com.mail", label: "Mail", game: false, version: "1", in_library: false }],
      console_app_icon: () => null,
      import_console_apps: ({ packages }) => packages.length,
    });
    await connect(DUO);
    await click("#c-apps");
    expect(texts("#apps-list .app-name")).toEqual(["A", "B", "PPSSPP"]);
    expect(texts("#apps-list .app-pkg")[2]).toBe("emulator · org.ppsspp.ppsspp");
    await click("#apps-import");
    expect(app.sent("import_console_apps")).toEqual([{ packages: ["com.a"] }]);
  });
});

describe("games only on the console", () => {
  const there = (title: string, system: string, more: Partial<OnlyThereGame> = {}): OnlyThereGame =>
    ({ path: `${system}/${title}.rom`, title, file_name: `${title}.rom`, system, discs: 0, size: 1 << 21, like: null, lacks: null, ...more });
  const found = (more: Partial<OnlyThere> = {}): OnlyThere => ({
    games: [there("Fusion", "Game Boy Advance"), there("Zelda (EU)", "SNES", { like: "Zelda.sfc" }), there("F-Zero", "SNES"), there("Half", "SNES", { lacks: "SNES/Half.bin" })],
    places: { SNES: { path: "C:\\games\\snes", free: 5 * (1 << 30) } }, roots: [{ path: "C:\\games", free: 5 * (1 << 30) }, { path: "D:\\more", free: 1 << 20 }], problems: [], since: null, ...more,
  });
  const boxes = () => [...document.querySelectorAll<HTMLInputElement>("#only-list .app-row:not(.only-head) input")];
  const tick = async (b: HTMLInputElement, on: boolean) => { b.checked = on; b.dispatchEvent(new Event("change", { bubbles: true })); await settle(); };

  it("takes a folder that is not in the list for new systems", async () => {
    const answers = (dir: string): [Backend, string] => [{
      console_only: () => found({ roots: [{ path: "C:\\games", free: 5 * (1 << 30) }] }),
      folder_info: ({ path }) => ({ path, free: 1 << 20 }),
      download_from_console: ({ paths }) => ({ ids: [2], downloaded: paths.length, bytes: 1, errors: [], stopped: false }),
    }, dir];
    const to = () => texts("#only-list .only-head .app-pkg")[0];
    let app = await startApp(library(), ...answers("E:\\"));
    await connect();
    await click("#c-only");
    expect([$("#only-root-wrap").hidden, $("#only-root-new").hidden, to()]).toEqual([false, true, "to C:\\games\\Game Boy Advance"]);
    await click("#only-root-pick");
    expect([$("#only-root-new").hidden, to()]).toEqual([false, "to E:\\Game Boy Advance"]);
    expect($("#only-total").classList.contains("short")).toBe(true);
    await click("#only-root-pick");
    expect(texts("#only-root option")).toEqual(["C:\\games", "E:\\"]);
    await click("#only-go");
    expect(app.sent("download_from_console")[0]!.root).toBe("E:\\");
    // One inside a library folder is in the library already.
    app = await startApp(library(), ...answers("C:\\games\\new"));
    await connect();
    await click("#c-only");
    await click("#only-root-pick");
    expect([$("#only-root-new").hidden, to()]).toEqual([true, "to C:\\games\\new\\Game Boy Advance"]);
  });

  it("tells about them after connecting, then downloads the ticked ones", async () => {
    let finish = () => {};
    const app = await startApp(library(), {
      console_only: () => found(),
      download_from_console: ({ paths }) => new Promise((r) => { finish = () => r({ ids: [2], downloaded: paths.length, bytes: 1 << 22, errors: [], stopped: false }); }),
      cancel_download: () => null,
    });
    await connect();
    expect($("#toasts").textContent).toContain("3 games only on this console");
    expect($("#c-only").textContent).toBe("Games only on this console (3)…");
    await click("#c-only");
    expect($<HTMLDialogElement>("#only-dlg").open).toBe(true);
    expect(boxes().map((b) => [b.checked, b.disabled])).toEqual([[true, false], [false, false], [true, false], [false, true]]);
    expect(texts("#only-list .only-note")).toEqual(['Looks like "Zelda.sfc", which is in the library', "Not complete, the console has no SNES/Half.bin"]);
    expect(texts("#only-list .only-head .app-pkg")).toEqual(["to C:\\games\\Game Boy Advance", "to C:\\games\\snes"]);
    expect($<HTMLInputElement>("#only-saves").checked).toBe(false);
    expect($("#only-total").textContent).toBe("2 games, 4.0 MB. Free on the disk: 5.0 GB.");

    await type("#only-root", "D:\\more", "change");
    expect(texts("#only-list .only-head .app-pkg")[0]).toBe("to D:\\more\\Game Boy Advance");
    expect($("#only-total").classList.contains("short")).toBe(true);
    expect($("#only-root-new").hidden).toBe(false); // the test's library is only C:\\games
    await tick($<HTMLInputElement>("#only-list .only-head input"), false);
    expect(boxes().map((b) => b.checked)).toEqual([false, false, true, false]);
    await tick(boxes()[1]!, true);
    await click("#only-go");
    expect(app.sent("download_from_console")).toEqual([{ paths: ["SNES/Zelda (EU).rom", "SNES/F-Zero.rom"], root: "D:\\more" }]);
    await emit("download-progress", { game_id: 0, title: "F-Zero", file: "F-Zero.rom", sent: 1 << 20, total: 1 << 22, index: 1, count: 2 });
    expect([$(".hud-count").textContent, $(".hud-text").textContent]).toEqual(["25%", "[2/2] F-Zero"]);
    await emit("download-progress", { game_id: 0, title: "F-Zero", file: "F-Zero.rom", sent: (1 << 22) - 1, total: 1 << 22, index: 1, count: 2 });
    expect($(".hud-count").textContent).toBe("99%");
    // What follows does not fill the bar again.
    await emit("scan-progress", { phase: "index", done: 1, total: 2, label: "F-Zero", found: 1 });
    await emit("cover-progress", { done: 1, total: 2, title: "F-Zero" });
    expect([$(".hud-count").textContent, $("#progress").classList.contains("sweep"), $(".hud-sub").textContent]).toEqual(["", true, "Getting the covers from the console, 2 of 2"]);
    await click(".hud-stop");
    expect(app.sent("cancel_download").length).toBe(1);
    finish(); await settle();
    expect($("#toasts").textContent).toContain("Downloaded 2 games, 4.0 MB.");
    expect($("#progress").hidden).toBe(true);
    expect(app.sent("backup_saves")).toEqual([]);
  });

  it("backs up the saves of what was downloaded if asked", async () => {
    const app = await startApp(library(), {
      console_only: () => found(),
      download_from_console: () => ({ ids: [7, 8], downloaded: 2, bytes: 1, errors: ["Fusion: not enough space"], stopped: false }),
      backup_saves: () => ({ saved: 1, unchanged: 0, unchanged_since: null, empty: 1, files: 1, bytes: 1, other_files: 0, notes: [] }),
    });
    await connect();
    await click("#c-only");
    $<HTMLInputElement>("#only-saves").checked = true;
    await click("#only-go");
    await settle();
    expect(app.sent("backup_saves")).toEqual([{ ids: [7, 8] }]);
    expect($("#toasts").textContent).toContain("Fusion: not enough space");
  });

  it("shows the list of the last connection while the console is being looked at", async () => {
    let finish = () => {}, fail = () => {};
    const app = await startApp(library(), {
      console_refresh: () => new Promise((r, no) => { finish = () => r({ found: 1, incomplete: [], loose: [], unknown: [] }); fail = () => no("gone"); }),
      console_only_saved: () => found({ since: 1_700_000_000 }),
      backup_saves: () => ({ saved: 1, unchanged: 0, unchanged_since: null, empty: 0, files: 1, bytes: 1, other_files: 0, notes: [] }),
      console_only: () => found({ games: [there("Fusion", "Game Boy Advance"), there("New", "SNES"), there("F-Zero", "SNES")] }),
      download_from_console: ({ paths }) => ({ ids: [2], downloaded: paths.length, bytes: 1, errors: [], stopped: false }),
    });
    await connect();
    const go = () => $<HTMLButtonElement>("#only-go").disabled;
    expect([$("#c-only").textContent, $<HTMLButtonElement>("#c-only").disabled, $<HTMLButtonElement>("#c-refresh").disabled]).toEqual(["Games only on this console (3)…", false, true]);
    await click("#c-only");
    expect(app.sent("console_only").length).toBe(0);
    expect([boxes().length, go(), $("#only-since").hidden]).toEqual([4, true, false]);
    expect($("#only-since").textContent).toContain("being checked now");
    // What is chosen in the old list stays chosen in the new one.
    await tick(boxes()[2]!, false);
    $<HTMLInputElement>("#only-saves").checked = true;
    finish(); await settle();
    expect($<HTMLDialogElement>("#only-dlg").open).toBe(true);
    expect(boxes().map((b) => [b.value, b.checked])).toEqual([["Game Boy Advance/Fusion.rom", true], ["SNES/New.rom", true], ["SNES/F-Zero.rom", false]]);
    expect([go(), $("#only-since").hidden, $<HTMLInputElement>("#only-saves").checked]).toEqual([false, true, true]);
    await click("#only-go");
    expect(app.sent("download_from_console")[0]!.paths).toEqual(["Game Boy Advance/Fusion.rom", "SNES/New.rom"]);
    // The next look does not work.
    await click("#c-refresh");
    await click("#c-only");
    fail(); await settle();
    expect([go(), $("#only-since").textContent!.includes("could not be checked")]).toEqual([true, true]);
  });

  it("says when there are none", async () => {
    await startApp(library());
    await connect();
    await click("#c-only");
    expect($<HTMLDialogElement>("#only-dlg").open).toBe(false);
    expect($("#toasts").textContent).toContain('Every game on "Brick" is in the library.');
  });
});

describe("save transfer", () => {
  const plan = (more: Partial<TransferPlan> = {}): TransferPlan => ({
    writes: [{ from: "saves/Zelda.srm", to: "saves/SNES/Zelda.srm", shown: "/sd/RetroArch/Zelda.srm", app: "RetroArch", replaces: true }],
    remove: ["states/SNES/Zelda.state.auto"], notes: ["A note."], states_possible: true, title: "Zelda", same_console: false, ...more,
  });

  it("shows the plan and copies exactly that", async () => {
    const app = await startApp(library(), { list_save_backups: () => [backup(7, BRICK)], plan_transfer: () => plan(), apply_transfer: () => 1 });
    await connect(DUO);
    await click(cardOf("Zelda"));
    await click('#details button[title="Put on \\"Duo\\""]');
    expect($("#xfer-title").textContent).toBe("Put saves on Duo");
    expect(texts("#xfer-list .xfer-tag")).toEqual(["replace", "remove"]);
    expect(app.sent("apply_transfer")).toEqual([]);
    $<HTMLInputElement>("#xfer-states").checked = true;
    $("#xfer-states").dispatchEvent(new Event("change"));
    await settle();
    await click("#xfer-go");
    expect(app.sent("plan_transfer").map((a) => a.withStates)).toEqual([false, true]);
    expect(app.sent("apply_transfer")).toEqual([{ backupId: 7, withStates: true, writes: ["/sd/RetroArch/Zelda.srm"], remove: ["states/SNES/Zelda.state.auto"] }]);
    expect(texts(".toast").at(-1)).toBe('Copied 1 file to "Duo".');
  });

  it("takes the latest backup of another console and warns about a newer one", async () => {
    const rows = [backup(9, DUO), backup(8, BRICK, { note: "before restore" }), backup(7, BRICK), backup(6, BRICK)];
    const app = await startApp(library(), { list_save_backups: ({ gameId }) => (gameId === 1 ? rows : []), plan_transfer: () => plan() });
    await connect(DUO);
    await click(cardOf("Zelda"));
    await click(cardOf("Aladdin"), { ctrlKey: true });
    openMenu("Zelda");
    await click(menuRow("Put latest saves on Duo (2)"));
    expect(app.sent("plan_transfer").map((a) => a.backupId)).toEqual([7]);
    expect($("#xfer-list").textContent).toContain('"Duo" has a newer backup of its own');
    expect($("#xfer-list").textContent).toContain("No backup from another console: Aladdin.");
  });

  it("puts back this console's own backup of one game if there is no other", async () => {
    const rows = [backup(8, DUO, { note: "before restore" }), backup(7, DUO)];
    const app = await startApp(library(), { list_save_backups: ({ gameId }) => (gameId === 1 ? rows : []), plan_transfer: () => plan() });
    await connect(DUO);
    openMenu("Zelda");
    await click(menuRow("Put latest saves on Duo"));
    expect(app.sent("plan_transfer").map((a) => a.backupId)).toEqual([7]);
    $<HTMLDialogElement>("#xfer-dlg").close();
    openMenu("Aladdin");
    await click(menuRow("Put latest saves on Duo"));
    expect(texts(".toast").at(-1)).toContain("No backups of this game yet");
  });

  it("cannot copy when nothing can be planned", async () => {
    await startApp(library(), { list_save_backups: () => [backup(7, BRICK)], plan_transfer: () => { throw "The save in this backup is empty."; } });
    await connect(DUO);
    await click(cardOf("Zelda"));
    await click('#details button[title="Put on \\"Duo\\""]');
    expect($("#xfer-list .xfer-err").textContent).toBe("The save in this backup is empty.");
    expect($<HTMLButtonElement>("#xfer-go").disabled).toBe(true);
  });
});

describe("setup", () => {
  it("adds a console and turns off cover enhancement", async () => {
    const app = await startApp(library(), { save_device: ({ device }) => ({ space: null, ...device, id: 3 }) });
    await click("#btn-settings");
    await type("#d-name", "  Miyoo ");
    await click("#d-add");
    expect(app.sent("save_device")).toEqual([{ device: { id: 0, name: "Miyoo", kind: "other", host: "", usb_host: "", os: "" } }]);
    await type("#d-name", "Duo");
    await type("#d-kind", "android", "change");
    await click("#d-add");
    expect(app.sent("save_device")[1]).toEqual({ device: { id: 0, name: "Duo", kind: "tortos", host: "", usb_host: "", os: "android" } });
    await click("#s-enhance");
    expect(app.sent("set_setting")).toEqual([{ key: "enhance_covers", value: "0" }]);
  });
});

describe("disc images", () => {
  const item = (id: number, file: string, more = {}) => ({ id, path: `E:/${file}`, file, tracks: 2, bytes: 1 << 20, kind: "join" as const, old_files: 3, old_bytes: 1 << 20, ...more });

  it("converts the ticked discs, shows progress and can be stopped", async () => {
    let finish = () => {};
    const app = await startApp(library(), {
      join_plan: () => ({ items: [item(1, "Zero (Disc 1).cue"), item(2, "Zero (Disc 2).ccd", { tracks: 1 }), item(3, "Doom_mixed.cue", { kind: "fix", bytes: 0 })], already: 4, skipped: ["Bad.cue: x.bin is missing"] }),
      join_tracks: () => new Promise((r) => { finish = () => r({ done: 1, deleted_files: 0, deleted_bytes: 0, cancelled: true, problems: [] }); }),
      cancel_join: () => null,
    });
    await click("#s-join");
    expect(app.sent("join_plan")).toEqual([{ ids: [] }]);
    expect(texts("#join-list .app-name")).toEqual(["Zero (Disc 1)", "Zero (Disc 2)", "Doom_mixed"]);
    expect(texts("#join-list .app-pkg")).toEqual(["2 tracks · 1 MB", "CloneCD · 1 track · 1 MB", "correct track marks"].map((t) => t.replace("1 MB", "1024 KB")));
    expect($("#join-skipped").textContent).toContain("Bad.cue: x.bin is missing");
    await click(document.querySelectorAll("#join-list input")[1]!);
    expect($("#join-total").textContent).toMatch(/^2 of 3 chosen/);
    await click("#join-go");
    expect(app.sent("join_tracks")).toEqual([{ items: [{ id: 1, path: "E:/Zero (Disc 1).cue" }, { id: 3, path: "E:/Doom_mixed.cue" }], oldTracks: "keep" }]);
    await emit("join-progress", { checking: false, file: "Zero (Disc 1).cue", done: 50, total: 100, index: 0, count: 2 });
    expect([$(".hud-count").textContent, $(".hud-text").textContent]).toEqual(["50%", "[1/2] Zero (Disc 1).cue"]);
    await click(".hud-stop");
    expect(app.sent("cancel_join").length).toBe(1);
    finish();
    await settle();
    expect($("#toasts").textContent).toContain("Stopped. Ready: 1 of 2.");
  });

  it("deletes old tracks, also of discs joined earlier, only after a confirmation", async () => {
    const answers = {
      join_plan: () => ({ items: [item(1, "Zero.cue"), item(2, "Doom_mixed.cue", { kind: "tracks", bytes: 0, old_files: 20 }), item(3, "Bug_mixed.cue", { kind: "tracks", bytes: 0, old_files: 1, old_bytes: 0 })], already: 2, skipped: [] }),
      join_tracks: () => ({ done: 2, cancelled: false, deleted_files: 23, deleted_bytes: 4 << 20, problems: [] }),
      set_setting: () => null,
    };
    let app = await startApp(library(), answers);
    await click("#s-join");
    expect(texts("#join-list .app-name")).toEqual(["Zero"]);
    expect($("#join-old-hint").textContent).toContain("2 discs were converted earlier");
    await type("#join-old", "delete", "change");
    expect(app.sent("set_setting")).toContainEqual({ key: "join_old", value: "delete" });
    expect(texts("#join-list .app-name")).toEqual(["Zero", "Doom_mixed", "Bug_mixed"]);
    expect(texts("#join-list .app-pkg")[2]).toBe("converted earlier · old .cue");
    expect($("#join-total").textContent).toContain("24 files to delete");
    await click("#join-go");
    expect(app.sent("join_tracks")).toEqual([]);

    app = await startApp(library(), { ...answers, get_settings: () => ({ join_old: "delete" }) }, "Delete");
    await click("#s-join");
    expect($<HTMLSelectElement>("#join-old").value).toBe("delete");
    await click("#join-go");
    expect(app.sent("join_tracks")).toEqual([{ items: [[1, "Zero"], [2, "Doom_mixed"], [3, "Bug_mixed"]].map(([id, f]) => ({ id, path: `E:/${f}.cue` })), oldTracks: "delete" }]);
    expect($("#toasts").textContent).toContain("Moved to the Recycle Bin: 23 files");

    vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)");
    app = await startApp(library(), { ...answers, get_settings: () => ({ join_old: "delete" }) }, "Delete");
    await click("#s-join");
    expect(texts("#join-old option")[2]).toBe("Delete (to the Trash)");
    await click("#join-go");
    expect($("#toasts").textContent).toContain("Moved to the Trash: 23 files");
  });

  it("offers it in the menu only for .cue, .ccd and .m3u games", async () => {
    const app = await startApp([...library(), game(5, "Saturn Game", { file_name: "Saturn Game.cue" }), game(6, "Clone", { file_name: "Clone.CCD" })], { join_plan: () => ({ items: [], already: 1, skipped: [] }) });
    openMenu("Zelda");
    expect(texts("#ctx .mi-l").some((t) => t.startsWith("Convert disc"))).toBe(false);
    openMenu("Saturn Game");
    await click(menuRow("Convert disc to _mixed (.bin + .cue)…"));
    expect(app.sent("join_plan")).toEqual([{ ids: [5] }]);
    expect($("#toasts").textContent).toContain("every disc is already one file");
    openMenu("Clone");
    await click(menuRow("Convert disc to _mixed (.bin + .cue)…"));
    expect(app.sent("join_plan")[1]).toEqual({ ids: [6] });
  });
});

describe("games on several discs", () => {
  const discs = () => [...library(), game(5, "xeno rus2", { system: "PlayStation", file_name: "xeno_rus2.CUE" }), game(6, "xeno rus", { system: "PlayStation", file_name: "xeno_rus.CUE" })];
  const pick = async (...names: string[]) => { for (const [i, n] of names.entries()) await click(cardOf(n), { ctrlKey: i > 0 }); };

  it("combines chosen discs in the chosen order", async () => {
    const app = await startApp(discs(), { combine_discs: ({ ids, name }) => {
      if (name === "bad") throw new Error("choose another name");
      app.games.splice(app.games.findIndex((g) => g.id === ids[1]), 1);
      Object.assign(app.games.find((g) => g.id === ids[0])!, { title: name, file_name: `${name}.m3u`, discs: 2, combined: true });
      return null;
    } });
    await pick("xeno rus2", "xeno rus");
    openMenu("xeno rus");
    await click(menuRow("Combine into one game (2)…"));
    expect($<HTMLInputElement>("#combine-name").value).toBe("xeno rus");
    expect(texts("#combine-list .app-name")).toEqual(["xeno_rus.CUE", "xeno_rus2.CUE"]);
    await click(document.querySelector('#combine-list button[title="Move down"]')!);
    expect(texts("#combine-list .app-name")).toEqual(["xeno_rus2.CUE", "xeno_rus.CUE"]);
    await click(document.querySelectorAll('#combine-list button[title="Move up"]')[1]!);
    await type("#combine-name", "bad");
    await click("#combine-go");
    expect([$<HTMLDialogElement>("#combine-dlg").open, $("#toasts").textContent]).toEqual([true, expect.stringContaining("choose another name")]);
    await type("#combine-name", "Xeno");
    await click("#combine-go");
    expect(app.sent("combine_discs")[1]).toEqual({ ids: [6, 5], name: "Xeno" });
    expect($<HTMLDialogElement>("#combine-dlg").open).toBe(false);
    expect(titles()).toEqual(["Aladdin", "Metroid", "Pocket Game", "Xeno", "Zelda"]);
    expect([cardOf("Xeno").querySelector(".discs")?.textContent, cardOf("Zelda").querySelector(".discs")]).toEqual(["2", null]);
  });

  it("splits only what was combined by hand, after a confirmation", async () => {
    const games = () => [game(1, "Hand", { file_name: "Hand.m3u", discs: 2, combined: true }), game(2, "Auto", { file_name: "Auto.m3u", discs: 2 })];
    let app = await startApp(games(), { split_discs: () => null });
    openMenu("Auto");
    expect(texts("#ctx .mi-l").some((t) => t.startsWith("Split"))).toBe(false);
    openMenu("Hand");
    await click(menuRow("Split into separate discs…"));
    expect(app.sent("split_discs")).toEqual([]);
    app = await startApp(games(), { split_discs: () => null }, "Split");
    openMenu("Hand");
    await click(menuRow("Split into separate discs…"));
    expect(app.sent("split_discs")).toEqual([{ id: 1 }]);
  });

  it("offers it only for discs of one system", async () => {
    await startApp([...discs(), game(7, "Blue", { system: "Saturn", file_name: "Blue.cue" })]);
    for (const names of [["Zelda", "Aladdin"], ["xeno rus", "Blue"], ["xeno rus"]]) {
      await pick(...names);
      openMenu(names[0]!);
      expect(texts("#ctx .mi-l").some((t) => t.startsWith("Combine")), names.join()).toBe(false);
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    }
  });

  it("suggests a name", async () => {
    const { commonTitle } = await import("../src/combine");
    expect([["xeno rus", "xeno rus2"], ["Policenauts SegaSat D1", "Policenauts SegaSat D2"], ["Alpha", "Beta"]].map(commonTitle)).toEqual(["xeno rus", "Policenauts SegaSat", "Alpha"]);
  });
});

describe("log", () => {
  it("records the errors that were shown and opens the file", async () => {
    const app = await startApp(library(), { log_path: () => "C:\\data\\logs\\retro-library.log", console_connect: () => { throw new Error("disk gone"); } });
    await connect();
    expect(app.sent("log_shown").map((a) => a.text).join()).toContain("disk gone");
    await click("#s-log");
    expect(app.sent("log_path").length).toBe(1);
    expect(app.calls.some((c) => c.cmd.includes("reveal_item_in_dir"))).toBe(true);
  });

  const FORM = "https://github.com/SergeShack/retro-library/issues/new?template=bug_report.yml&version=test";
  const opened = (app: Awaited<ReturnType<typeof startApp>>) =>
    app.calls.filter((c) => c.cmd.startsWith("plugin:opener|")).map((c) => c.args["url"] ?? c.args["paths"]);

  it("shows the copy for a report and opens the form", async () => {
    const copy = "C:\\data\\logs\\retro-library-report.log";
    const app = await startApp(library(), { log_report: () => copy });
    await click("#btn-settings");
    await click("#s-report");
    expect(opened(app)).toEqual([[copy], FORM]);
  });

  it("opens the form even if the copy cannot be saved", async () => {
    const app = await startApp(library(), { log_report: () => { throw new Error("disk full"); } });
    await click("#btn-settings");
    await click("#s-report");
    expect(opened(app)).toEqual([FORM]);
    expect($("#settings-dlg .msg").textContent).toContain("disk full");
  });
});

describe("connection to the console", () => {
  const tick = () => { for (const f of timers) f(); return settle(); };
  let timers: (() => void)[] = [];
  beforeEach(() => {
    timers = [];
    vi.spyOn(globalThis, "setInterval").mockImplementation(((f: () => void, ms: number) => { if (ms === 10_000) timers.push(f); return 0; }) as never);
  });
  afterEach(() => { vi.restoreAllMocks(); });
  const pill = () => [$("#btn-console").textContent, $("#btn-console").className];

  it("tells what is on the console right after connecting", async () => {
    const app = await startApp(library(), { console_refresh: () => ({ found: 2, incomplete: ["Enemy Zero"], loose: ["Deep Fear"], unknown: ["Saturn/Doom.cue"] }) });
    await connect();
    expect(app.sent("console_refresh").length).toBe(1);
    expect($("#toasts").textContent).toContain('On "Brick": 2 library games.');
    expect($("#toasts").textContent).toContain("send again: Enemy Zero.");
    expect($("#toasts").textContent).toContain("only the disc list (.m3u) is missing: Deep Fear.");
  });

  it("shows how far the look at the console is", async () => {
    let finish = () => {};
    const app = await startApp(library(), {
      console_refresh: () => new Promise((r) => { finish = () => r({ found: 1, incomplete: [], loose: [], unknown: [] }); }),
    });
    await connect();
    const line = () => $("#c-progress .progress-text").textContent;
    const busy = () => [$("#c-progress").hidden, $<HTMLButtonElement>("#c-refresh").disabled, $<HTMLButtonElement>("#c-only").disabled];
    expect(busy()).toEqual([false, true, true]);
    expect(line()).toBe("Asking the console…");
    await emit("console-progress", { step: "folders", done: 1, total: 4, folder: "SNES", files: 12 });
    expect(line()).toBe("Looking at: SNES, 2 of 4");
    expect($("#c-progress .fill").style.width).toBe("25%");
    await emit("console-progress", { step: "sheets", done: 0, total: 9, folder: "SNES", files: 30 });
    expect(line()).toBe("Reading discs: SNES, 1 of 9");
    finish(); await settle();
    expect(busy()).toEqual([true, false, false]);
    // And again by hand.
    await click("#c-refresh");
    expect(line()).toBe("Asking the console…");
    finish(); await settle();
    expect(app.sent("console_refresh").length).toBe(2);
    expect(busy()).toEqual([true, false, false]);
  });

  it("goes off after two missed answers, not one", async () => {
    let health: "ok" | "offline" = "ok";
    const app = await startApp(library(), { console_check: () => health });
    await connect(); await tick();
    health = "offline"; await tick();
    health = "ok"; await tick();
    health = "offline"; await tick();
    expect(pill()).toEqual(["● Brick", "console-pill on"]);
    await tick();
    expect(pill()).toEqual(["● Console sync", "console-pill off lost"]);
    expect($("#btn-console").title).toContain("went offline");
    expect(app.sent("console_disconnect").length).toBe(1);
    expect($<HTMLDialogElement>("#console-dlg").open).toBe(false);
    const n = app.sent("console_check").length;
    await tick();
    expect(app.sent("console_check").length).toBe(n);
  });

  it("asks for the new PIN when the console was opened again", async () => {
    await startApp(library(), { console_check: () => "denied" });
    await connect(); await tick();
    expect(pill()[0]).toBe("● Console sync");
    expect($<HTMLDialogElement>("#console-dlg").open).toBe(true);
    expect($<HTMLInputElement>("#c-host").value).toBe("10.0.0.5");
    expect($<HTMLInputElement>("#c-pin").value).toBe("");
    expect($("#c-msg").textContent).toContain("new PIN");
  });

  it("does not ask during an upload, and checks right after a failed one", async () => {
    let finish = () => {};
    const app = await startApp(library(), {
      console_check: () => "offline",
      send_to_console: ({ ids }) => new Promise((r) => { finish = () => r(ids.map((id) => ({ id, title: "Zelda", ok: false, error: "the connection broke", note: null }))); }),
    });
    await connect();
    await click(cardOf("Zelda"), { ctrlKey: true });
    await click("#btn-send-selected");
    await tick(); await tick();
    expect(app.sent("console_check").length).toBe(0);
    finish(); await settle(); await settle();
    expect(app.sent("console_check").length).toBe(1);
    expect(pill()[0]).toBe("● Console sync");
  });
});

describe("open console", () => {
  const usb = { name: "USB", url: "http://10.42.0.1" }, brick = { name: "Brick", url: "http://10.0.0.5" };
  const opened = (app: { calls: { cmd: string; args: Record<string, unknown> }[] }) =>
    app.calls.filter((c) => c.cmd === "plugin:opener|open_url").map((c) => c.args["url"]);

  it("opens the connected console in its own window, not in the browser", async () => {
    const app = await startApp(library(), { open_console_page: () => true });
    await connect();
    await click("#btn-open-console");
    expect(app.sent("open_console_page").length).toBe(1);
    expect(app.sent("find_consoles").length).toBe(0);
    expect(opened(app)).toEqual([]);
  });

  it("looks for others when the connected one has no page", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    let pages = [usb];
    const app = await startApp(library(), { open_console_page: () => false, find_consoles: () => ({ cable: false, pages }) });
    await connect();
    await click("#btn-open-console");
    expect(opened(app)).toEqual([usb.url]);
    pages = [];
    await click("#btn-open-console");
    expect(app.sent("log_shown").at(-1)?.text).toContain('"Brick" has no page to open');
  });

  it("opens the only page at once", async () => {
    const app = await startApp(library(), { find_consoles: () => ({ cable: true, pages: [usb] }) });
    await click("#btn-open-console");
    expect(opened(app)).toEqual([usb.url]);
  });

  it("asks which one when there are several", async () => {
    const app = await startApp(library(), { find_consoles: () => ({ cable: false, pages: [usb, brick] }) });
    await click("#btn-open-console");
    expect(opened(app)).toEqual([]);
    await click([...document.querySelectorAll("#ctx .mi")].find((r) => r.textContent?.startsWith("Brick"))!);
    expect(opened(app)).toEqual([brick.url]);
    expect($("#ctx").hidden).toBe(true);
  });

  it("says what to do on the console when there is no page", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    let cable = true;
    const app = await startApp(library(), { find_consoles: () => ({ cable, pages: [] }) });
    await click("#btn-open-console");
    cable = false;
    await click("#btn-open-console");
    const [plugged, none] = app.sent("log_shown").map((a) => a.text);
    expect(plugged).toContain("on the USB cable, but its page is not open");
    expect(none).toContain("No TortOS console found");
    expect(opened(app)).toEqual([]);
  });
});

describe("updates", () => {
  const newer = { version: "1.3.0", size: 5 << 20, page: "https://example.test/v1.3.0" };

  it("shows nothing when this is the newest version", async () => {
    const app = await startApp(library());
    expect(app.sent("check_update")).toHaveLength(1);
    expect($("#btn-update").hidden).toBe(true);
    await click("#btn-settings");
    await click("#s-check");
    expect($("#s-update").textContent).toBe("This is the newest version.");
    expect($<HTMLDialogElement>("#update-dlg").open).toBe(false);
  });

  it("does not ask GitHub at the start when that is switched off, or complain without internet", async () => {
    const off = await startApp(library(), { get_settings: () => ({ check_updates: "0" }) });
    expect(off.sent("check_update")).toEqual([]);
    await click("#btn-settings");
    expect($<HTMLInputElement>("#s-updates").checked).toBe(false);
    await click("#s-updates");
    expect(off.sent("set_setting")).toEqual([{ key: "check_updates", value: "1" }]);
    const offline = await startApp(library(), { check_update: () => { throw new Error("no internet"); } });
    expect(offline.sent("log_shown")).toEqual([]);
    expect($("#btn-update").hidden).toBe(true);
  });

  it("installs only after a click, and stays open while it does", async () => {
    let fail = (_: Error): void => undefined;
    const app = await startApp(library(), { check_update: () => newer, install_update: () => new Promise((_, no) => { fail = no; }) });
    await click("#btn-update");
    expect([$("#btn-update").textContent, $("#up-title").textContent]).toEqual(["Update to 1.3.0", "Retro Library 1.3.0"]);
    expect($("#up-text").textContent).toContain("5.0 MB");
    expect(app.sent("install_update")).toEqual([]);

    $("#progress").hidden = false;
    await click("#up-go");
    expect(app.sent("install_update")).toEqual([]);
    expect($("#update-dlg .msg").textContent).toContain("Wait until the running task is done");
    $("#progress").hidden = true;

    await click("#up-go");
    await emit("update-progress", { done: 1, total: 4 });
    await settle();
    expect($("#up-bar .fill").style.width).toBe("25%");
    const escape = new Event("cancel", { cancelable: true });
    $("#update-dlg").dispatchEvent(escape);
    expect([escape.defaultPrevented, $<HTMLButtonElement>("#up-later").disabled]).toEqual([true, true]);

    fail(new Error("The download is damaged. Try again."));
    await settle();
    expect($("#update-dlg .msg").textContent).toContain("damaged");
    expect([$("#up-bar").hidden, $<HTMLButtonElement>("#up-go").disabled]).toEqual([true, false]);
  });
});
