import { defineConfig } from "vite";

export default defineConfig({
  root: "ui",
  clearScreen: false, // keep Rust errors visible in `npm run dev`
  server: { host: "localhost", port: 1420, strictPort: true },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    target: "chrome111", // WebView2
    assetsInlineLimit: 0,
  },
});
