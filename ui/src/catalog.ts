// Picking a cover from the libretro catalog.
import { call, invoke } from "./api";
import { $, el, onEnter } from "./dom";
import { reload } from "./render";
import { sysByFolder } from "./state";
import { toast } from "./toast";
import type { CatalogHit, Game } from "./types";

let timer: number | undefined;
let target: { system: string; ids: number[] } = { system: "", ids: [] };

const query = () => $<HTMLInputElement>("#cat-q");
const hint = (text: string) => $("#cat-results").replaceChildren(el("div", { class: "hint", text }));

export function openCatalog(g: Game, ids: number[]): void {
  target = { system: g.system ?? "", ids };
  $("#cat-for").textContent = (ids.length > 1 ? `For ${ids.length} selected games. ` : "") +
    `System: ${sysByFolder(g.system)?.name ?? g.system}. Click a cover to use it.`;
  // Start from the title's first words: "Policenauts_SegaSat_D1" -> "Policenauts".
  query().value = g.title.replace(/[_\-].*$/, "").trim() || g.title;
  $("#catalog-dlg .msg").textContent = "";
  $<HTMLDialogElement>("#catalog-dlg").showModal();
  query().select();
  void search();
}

async function search(): Promise<void> {
  const q = query().value.trim();
  if (q.length < 2) { hint("Type at least 2 letters"); return; }
  hint("Searching…");
  let hits: CatalogHit[];
  try { hits = await invoke("catalog_search", { system: target.system, query: q }); }
  catch (e) { hint(String(e)); return; }
  if (q !== query().value.trim()) return; // a newer search is on its way
  if (!hits.length) { hint("Nothing found. Try a single word from the title."); return; }
  $("#cat-results").replaceChildren(...hits.map((h) => {
    const img = el("img", { src: h.url, loading: "lazy", alt: "" });
    img.addEventListener("error", () => { if (img.src !== h.mirror_url) img.src = h.mirror_url; });
    return el("div", { class: "cat-item", title: h.name, onclick: () => apply(h) },
      el("div", { class: "pic" }, img), el("div", { class: "nm", text: h.name }));
  }));
}

async function apply(h: CatalogHit): Promise<void> {
  const results = $("#cat-results");
  $("#catalog-dlg .msg").textContent = "";
  results.style.opacity = ".5";
  try {
    await call("apply_catalog_cover", { ids: target.ids, remote: h.remote, name: h.name });
    $<HTMLDialogElement>("#catalog-dlg").close();
    toast(`Cover: ${h.name}`);
    await reload();
  } finally {
    results.style.opacity = "";
  }
}

export function initCatalog(): void {
  query().addEventListener("input", () => { clearTimeout(timer); timer = window.setTimeout(search, 300); });
  onEnter(query(), () => { clearTimeout(timer); void search(); });
}
