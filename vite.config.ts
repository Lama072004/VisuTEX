import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
// @ts-expect-error type error without @types/node package
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [react()],

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri` und alle Cargo-Ausgaben (`addons/**/target`,
      //    `docs/addon-beispiel/*/target` – gesperrte .pdb-Dateien ließen den Beobachter sonst abstürzen)
      ignored: ["**/src-tauri/**", "**/target/**"],
    },
  },
  // Windows nutzt WebView2 (Chromium), macOS/Linux WebKit (WKWebView/WebKitGTK):
  // Code für die jeweilige Engine transpilieren (Empfehlung von Tauri).
  envPrefix: ["VITE_", "TAURI_ENV_*"],
  build: {
    target: process.env.TAURI_ENV_PLATFORM === "windows" ? "chrome105" : "safari15",
    minify: !process.env.TAURI_ENV_DEBUG,
    sourcemap: Boolean(process.env.TAURI_ENV_DEBUG),
    chunkSizeWarningLimit: 4000,
  },
}));
