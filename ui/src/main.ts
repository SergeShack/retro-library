import { call } from "./api";
import { initCatalog } from "./catalog";
import { initConsole } from "./console";
import { initDiscs } from "./discs";
import { $ } from "./dom";
import { doorsSwap, openBootDoors } from "./doors";
import { addRootAndScan, scan, scrapeGames, sendGames } from "./games";
import { isSortKey, renderGrid } from "./grid";
import { initIcons } from "./icons";
import { initMenu } from "./menu";
import { initNearby } from "./nearby";
import { reload, render } from "./render";
import { initSaves } from "./saves";
import { initSettings } from "./settings";
import { state } from "./state";
import { initUpdates, lookForUpdate } from "./updates";

function initTopBar(): void {
  $("#btn-folder-empty").addEventListener("click", addRootAndScan);
  $("#btn-scan").addEventListener("click", () => (state.roots.length ? scan() : addRootAndScan()));
  $("#btn-scrape").addEventListener("click", () => scrapeGames([], false));
  $("#btn-send-selected").addEventListener("click", () => sendGames([...state.selected]));
  const search = $<HTMLInputElement>("#search");
  search.addEventListener("input", () => { state.search = search.value; renderGrid(); });
  const sort = $<HTMLSelectElement>("#sort");
  sort.addEventListener("change", () => {
    if (!isSortKey(sort.value)) return;
    state.sort = sort.value;
    void call("set_setting", { key: "sort", value: state.sort });
    void doorsSwap(() => { renderGrid(); $("#grid").scrollTop = 0; });
  });
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && document.activeElement === document.body) { state.selected.clear(); state.focus = null; render(); }
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") { e.preventDefault(); search.focus(); }
  });
}

async function start(): Promise<void> {
  state.info = await call("app_info");
  $("#version").textContent = `v${state.info.version}`;
  state.settings = await call("get_settings");
  const { sort } = state.settings;
  if (sort && isSortKey(sort)) { state.sort = sort; $<HTMLSelectElement>("#sort").value = sort; }
  try { await reload(); }
  finally { await openBootDoors(); }
  void lookForUpdate();
}

initIcons();
initTopBar();
initConsole();
initNearby();
initSettings();
initCatalog();
initSaves();
initMenu();
initDiscs();
initUpdates();
void start();
