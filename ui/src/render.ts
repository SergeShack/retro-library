// Redraws the whole page from the state. The views call back into this module from their
// handlers; that import cycle is fine because nothing here runs while modules load.
import { call } from "./api";
import { renderDetails } from "./details";
import { renderGrid } from "./grid";
import { renderSidebar } from "./sidebar";
import { state } from "./state";

export function render(): void { renderSidebar(); renderGrid(); renderDetails(); }

/** Reads the library again and redraws. */
export async function reload(): Promise<void> {
  [state.games, state.tags, state.devices, state.roots] =
    await Promise.all([call("list_games"), call("list_tags"), call("list_devices"), call("list_roots")]);
  const ids = new Set(state.games.map((g) => g.id));
  for (const id of [...state.selected]) if (!ids.has(id)) state.selected.delete(id);
  if (state.focus && !ids.has(state.focus)) state.focus = null;
  render();
}
