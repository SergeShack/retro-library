import { $, el } from "./dom";

export function toast(msg: string, isErr = false): void {
  // Toasts sit under a modal dialog, so mirror errors into the open dialog.
  const m = document.querySelector("dialog[open]")?.querySelector(".msg");
  if (m) m.textContent = isErr ? msg : "";
  const t = el("div", { class: "toast" + (isErr ? " err" : ""), text: msg });
  $("#toasts").append(t);
  setTimeout(() => t.remove(), isErr ? 8000 : 4500);
}
