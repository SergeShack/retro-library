// Small DOM helpers.

/** An element of index.html; a wrong selector is a bug, so it fails loudly. */
export function $<T extends HTMLElement = HTMLElement>(selector: string, root: ParentNode = document): T {
  const e = root.querySelector<T>(selector);
  if (!e) throw new Error(`No element for ${selector}`);
  return e;
}

type AttrValue = string | number | boolean | null | undefined;
type AttrName =
  | "alt" | "autocomplete" | "checked" | "crossorigin" | "data-pkg" | "disabled" | "height" | "hidden" | "id" | "list"
  | "loading" | "placeholder" | "selected" | "src" | "style" | "title" | "type" | "value" | "width";

/** Attributes plus `class`, `text` and `on<event>` handlers. null, undefined and false leave an attribute out. */
export type Props = { [A in AttrName]?: AttrValue } & {
  class?: string;
  text?: string;
} & { [E in keyof HTMLElementEventMap as `on${E}`]?: (e: HTMLElementEventMap[E]) => unknown };

export type Child = Node | string | null | undefined;

export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K, props: Props = {}, ...children: (Child | Child[])[]
): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === "class") e.className = String(v);
    else if (k === "text") e.textContent = v === undefined ? null : String(v);
    else if (typeof v === "function") e.addEventListener(k.slice(2), v as EventListener);
    else if (v !== undefined && v !== null && v !== false) e.setAttribute(k, v === true ? "" : String(v));
  }
  for (const c of children.flat()) if (c != null) e.append(c);
  return e;
}

export const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

/** For filter(): drops null and undefined and tells the compiler so. */
export const present = <T>(x: T | null | undefined): x is T => x != null;

/** Disables a button and shows what it is busy with while `fn` runs. */
export async function withButton(btn: HTMLButtonElement, busyText: string, fn: () => Promise<void>): Promise<void> {
  const lbl = btn.querySelector(".lbl") ?? btn;
  const old = lbl.textContent;
  btn.disabled = true; lbl.textContent = busyText;
  try { await fn(); } finally { btn.disabled = false; lbl.textContent = old; }
}

/** Click handler for a button of index.html that stays busy until `fn` is done. */
export function onBusyClick(selector: string, busyText: string, fn: () => Promise<void>): void {
  const btn = $<HTMLButtonElement>(selector);
  btn.addEventListener("click", () => withButton(btn, busyText, fn));
}

export function onEnter(input: HTMLInputElement, fn: () => void): void {
  input.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); fn(); } });
}
