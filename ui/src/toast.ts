import { invoke } from "./api";
import { $, el } from "./dom";

export function toast(msg: string, isErr = false): void {
  if (isErr) void invoke("log_shown", { text: msg }).catch(() => undefined);
  // Toasts sit under a modal dialog, so mirror errors into the open dialog.
  const m = document.querySelector("dialog[open]")?.querySelector(".msg");
  if (m) m.textContent = isErr ? msg : "";
  const t = el("div", { class: "toast" + (isErr ? " err" : ""), text: msg });
  $("#toasts").append(t);
  setTimeout(() => t.remove(), isErr ? 20000 : 4500);
}
