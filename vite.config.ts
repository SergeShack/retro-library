import { defineConfig } from "vitest/config";

export default defineConfig({
  root: "ui",
  clearScreen: false, // keep Rust errors visible in `npm run dev`
  server: { host: "localhost", port: 1420, strictPort: true },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    target: ["chrome111", "safari16"], // WebView2, and WKWebView on macOS 13
    assetsInlineLimit: 0,
  },
  test: {
    environment: "jsdom",
    include: ["test/**/*.test.ts"],
    setupFiles: ["test/setup.ts"],
    restoreMocks: true,
  },
});
