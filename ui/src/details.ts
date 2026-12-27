// The panel of the focused game.
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { call } from "./api";
import { openCatalog } from "./catalog";
import { coverNode } from "./covers";
import { $, el, present, type Child } from "./dom";
import { fmtDate, fmtDuration, fmtSize, STATUS_ICONS, STATUS_LABELS } from "./format";
import { downloadManuals, openManual, pickCover, removeFromConsole, scrapeGames, sendGames, setCover } from "./games";
import { scrollToGame } from "./grid";
import { ibtn } from "./icons";
import { reload, render } from "./render";
import { savesBlock } from "./saves";
import { devColor, gameById, isApp, replaceGame, state } from "./state";
import { toast } from "./toast";
import type { Game, GamePatch, Status } from "./types";
import { openWalkthrough, removeWalkthrough, walkthroughMenu } from "./walkthroughs";

const field = (label: string, ...ctl: Child[]) => el("div", { class: "field" }, el("label", { text: label }), ...ctl);
const stat = (k: string, v: string) => el("div", { class: "cell" }, el("span", { text: k }), el("b", { text: v }));

export function renderDetails(): void {
  const box = $("#details");
  const g = gameById(state.focus);
  box.hidden = !g;
  if (!g) return;

  const save = async (patch: GamePatch) => {
    replaceGame(await call("update_game", { id: g.id, patch }));
    render();
  };

  // A textarea only so that a long title wraps: Enter saves it.
  const title = el("textarea", { class: "title-input", title: g.title });
  title.value = g.title;
  title.rows = 1;
  title.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); title.blur(); } });
  // For a WebKit without `field-sizing`: Safari before 26.
  if (!globalThis.CSS?.supports("field-sizing", "content")) {
    const fit = () => { title.style.height = "auto"; title.style.height = `${title.scrollHeight + title.offsetHeight - title.clientHeight}px`; };
    title.addEventListener("input", fit);
    requestAnimationFrame(fit);
  }
  title.addEventListener("change", async () => {
    await save({ title: title.value.replace(/\s*\n\s*/g, " ") });
    // The new name can move the card far away in the list. Not if another game was picked meanwhile.
    if (state.focus === g.id) scrollToGame(g.id);
  });

  const system = el("select", {},
    el("option", { value: "", text: "— unknown —" }),
    state.info.systems.map((s) => el("option", { value: s.folder, text: s.name, selected: s.folder === g.system })));
  system.addEventListener("change", () => save({ system: system.value }));

  const status = el("select", {}, state.info.statuses.map((s) =>
    el("option", { value: s, text: `${STATUS_ICONS[s]}  ${STATUS_LABELS[s]}`, selected: s === g.status })));
  status.addEventListener("change", () => save({ status: status.value as Status }));

  const rating = el("div", { class: "rating", title: "Click the current star to clear the rating" },
    [1, 2, 3, 4, 5].map((n) => el("span", {
      class: n <= g.rating ? "on" : "", text: "★",
      onclick: () => save({ rating: g.rating === n ? 0 : n }),
    })));

  const notes = el("textarea", { placeholder: "Notes: passwords, where you stopped…" });
  notes.value = g.notes;
  notes.rows = 3;
  notes.addEventListener("change", () => save({ notes: notes.value }));

  const multi = state.selected.size > 1 && state.selected.has(g.id);
  const ids = multi ? [...state.selected] : [g.id];

  box.replaceChildren(...[
    multi ? el("div", { class: "multi-note", text: `${state.selected.size} games selected. Consoles and buttons below apply to all of them.` }) : null,
    el("div", { class: "dhead" },
      coverNode(g, "dcover"),
      el("div", { class: "dinfo" },
        title,
        el("div", { class: "file", title: g.path, text: isApp(g) ? `Android app · ${g.file_name}` : `${g.file_name} · ${fmtSize(g.size)}${g.discs > 1 ? ` · ${g.discs} discs` : ""}${g.missing ? " · file not found" : ""}` }),
        g.encrypted ? el("div", { class: "file", text: "Encrypted file: Azahar cannot open it, a decrypted copy is needed." }) : null,
        metaRows(g),
        rating)),
    toolbar(g, ids, multi),
    g.manual && !multi ? manualRow(g, g.manual) : null,
    g.walkthrough && !multi ? walkthroughRow(g, g.walkthrough) : null,
    el("div", { class: "two" }, field("Status", status), field("System", system)),
    state.devices.length ? field("Installed on", deviceToggles(g, ids)) : null,
    field("Tags (Enter to add)", tagChips(g)),
    el("div", { class: "stats" },
      stat("Played", fmtDuration(g.play_seconds)),
      stat("Sessions", String(g.play_sessions || "—")),
      stat("Last played", fmtDate(g.last_played)),
      stat("Sent", fmtDate(g.last_sent_at))),
    field("Notes", notes),
    isApp(g) ? null : savesBlock(g, ids),
    g.description ? el("details", { class: "desc-box" }, el("summary", { text: "Description" }), el("div", { class: "desc", text: g.description })) : null,
  ].filter(present));
}

function metaRows(g: Game): HTMLElement {
  const rows: [string, string | null][] = [["Genre", g.genre], ["Year", g.year], ["Developer", g.developer],
    ["Publisher", g.publisher], ["Players", g.players]];
  const known = rows.filter(([, v]) => v);
  if (known.length) return el("div", { class: "meta-grid" }, known.flatMap(([k, v]) => [el("span", { text: k }), el("span", { text: v ?? "" })]));
  return el("div", { class: "hint", text: isApp(g) ? "Android game from the handheld. Pick a cover from disk if the icon is not enough."
    : g.scraped_at ? "No game info in the libretro database for this system."
    : "No info yet. Press the search button to look it up." });
}

function toolbar(g: Game, ids: number[], multi: boolean): HTMLElement {
  const walkthrough = multi ? null : ibtn("route", { title: "Walkthrough: StrategyWiki, GameFAQs, archive.org or your own file",
    onclick: (e: MouseEvent) => walkthroughMenu(g, e.currentTarget as HTMLElement) });
  const removeCover = g.cover ? ibtn("imageoff", { title: "Remove cover", onclick: () => setCover(g, "") }) : null;
  if (isApp(g)) return el("div", { class: "toolbar-row" },
    ibtn("image", { class: "grow", title: "Use a cover image from disk…", onclick: () => pickCover(g) }, "Cover from disk"),
    walkthrough, removeCover);
  const con = state.console?.device;
  return el("div", { class: "toolbar-row" },
    ibtn("upload", { class: "primary grow", disabled: state.sending || g.missing,
      title: con ? `Send to "${con.name}"` : "Connect a console first",
      onclick: () => sendGames(ids) }, multi ? `To console (${state.selected.size})` : "To console"),
    con && ids.some((id) => gameById(id)?.devices.includes(con.id))
      ? ibtn("trash", { class: "danger", title: `Delete from "${con.name}" (saves stay)`, onclick: () => removeFromConsole(ids) })
      : null,
    ibtn("search", { title: "Find cover and info (libretro)", disabled: state.scraping, onclick: () => scrapeGames(ids, true) }),
    multi || !g.manual ? ibtn("book", { title: multi ? "Download the manuals (ScreenScraper)" : "Download the manual (ScreenScraper)",
      disabled: state.manuals, onclick: () => downloadManuals(ids) }) : null,
    walkthrough,
    ibtn("catalog", { title: "Pick a cover from the libretro catalog…", disabled: !g.system, onclick: () => openCatalog(g, ids) }),
    ibtn("image", { title: "Use a cover image from disk…", onclick: () => pickCover(g) }),
    removeCover,
    ibtn("folder", { title: "Show file in folder",
      onclick: () => revealItemInDir(g.path).catch((e: unknown) => toast(String(e), true)) }));
}

function manualRow(g: Game, path: string): HTMLElement {
  return el("div", { class: "toolbar-row manual-row" },
    ibtn("book", { class: "grow", title: path, onclick: () => openManual(g) }, "Open manual"),
    ibtn("folder", { title: "Show the manual in its folder",
      onclick: () => revealItemInDir(path).catch((e: unknown) => toast(String(e), true)) }));
}

function walkthroughRow(g: Game, path: string): HTMLElement {
  return el("div", { class: "toolbar-row manual-row" },
    ibtn("route", { class: "grow", title: path, onclick: () => openWalkthrough(g) }, "Open walkthrough"),
    ibtn("folder", { title: "Show the walkthrough in its folder",
      onclick: () => revealItemInDir(path).catch((e: unknown) => toast(String(e), true)) }),
    ibtn("trash", { class: "danger", title: "Remove the walkthrough…", onclick: () => removeWalkthrough(g) }));
}

function deviceToggles(g: Game, ids: number[]): HTMLElement {
  return el("div", { class: "dev-toggles" }, state.devices.map((d) => {
    const on = g.devices.includes(d.id);
    return el("button", {
      class: on ? "on" : "", style: on ? `background:${devColor(d)};border-color:${devColor(d)}` : "",
      title: on ? "Unmark" : "Mark the game as installed on this console",
      text: (on ? "✓ " : "") + d.name,
      onclick: async () => {
        await call("set_on_device", { ids, device: d.id, on: !on });
        await reload();
      },
    });
  }));
}

function tagChips(g: Game): HTMLElement {
  const input = el("input", { placeholder: g.tags.length ? "" : "RPG, co-op, childhood…", list: "tag-list" });
  const setTags = async (tags: string[]) => {
    replaceGame(await call("set_game_tags", { id: g.id, tags }));
    state.tags = await call("list_tags");
    render();
    document.querySelector<HTMLInputElement>("#details input[list=tag-list]")?.focus();
  };
  input.addEventListener("keydown", (e) => {
    if ((e.key === "Enter" || e.key === ",") && input.value.trim()) {
      e.preventDefault();
      const add = input.value.split(",").map((t) => t.trim()).filter(Boolean);
      void setTags([...new Set([...g.tags, ...add])]);
    } else if (e.key === "Backspace" && !input.value && g.tags.length) {
      void setTags(g.tags.slice(0, -1));
    }
  });
  return el("div", { class: "chips", onclick: () => input.focus() },
    g.tags.map((t) => el("span", { class: "chip" }, t,
      el("b", { text: "×", title: "Remove tag", onclick: () => setTags(g.tags.filter((x) => x !== t)) }))),
    input,
    el("datalist", { id: "tag-list" }, state.tags.map(([t]) => el("option", { value: t }))));
}
