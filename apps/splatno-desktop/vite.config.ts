import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// Tauri loads the built files from dist/ and, in development, this dev
// server. The port is fixed because tauri.conf.json points at it.
export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    host: "127.0.0.1",
    // The UI uses the PDF template's font files from splatno-core.
    fs: { allow: [".", "../../crates/splatno-core/assets/fonts"] },
  },
  build: {
    target: ["es2022", "safari16"],
    outDir: "dist",
    emptyOutDir: true,
    sourcemap: false,
    // Keep every asset a file so the CSP never needs data: for scripts or styles.
    assetsInlineLimit: 0,
  },
});
