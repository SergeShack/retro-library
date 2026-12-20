// Browser features jsdom does not have. Motion is off, so the doors do not delay anything.
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach } from "vitest";
import html from "../index.html?raw";

const define = (target: object, name: string, value: unknown) => Object.defineProperty(target, name, { value, configurable: true, writable: true });

define(window, "matchMedia", (query: string) => ({ matches: query.includes("reduced-motion"), media: query, addEventListener() {} }));
define(document, "fonts", { ready: Promise.resolve() });
define(HTMLImageElement.prototype, "decode", () => Promise.resolve());
define(HTMLCanvasElement.prototype, "getContext", () => null);
define(HTMLDialogElement.prototype, "showModal", function (this: HTMLDialogElement) { this.open = true; });
define(HTMLDialogElement.prototype, "close", function (this: HTMLDialogElement) {
  if (this.open) { this.open = false; this.dispatchEvent(new Event("close")); }
});

// Some modules look for their part of the page when they load.
document.documentElement.innerHTML = html.replace(/<script[^>]*><\/script>/, "");

// They also start listening for progress events then; the tests that need the backend replace this.
mockIPC(() => null, { shouldMockEvents: true });

afterEach(() => clearMocks());
