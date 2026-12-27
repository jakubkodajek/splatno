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
    // On macOS the window uses the web view of the system. Safari 16.1 is the
    // first Safari of macOS 13; macOS 11 and 12 got Safari 16 only as an
    // update (Apple, Safari 16 and 16.1 release notes). That is why
    // tauri.conf.json sets minimumSystemVersion 13.0; Tauri's default is
    // 10.13. Change the two together.
    target: ["es2022", "safari16"],
    outDir: "dist",
    emptyOutDir: true,
    sourcemap: false,
    // Keep every asset a file so the CSP never needs data: for scripts or styles.
    assetsInlineLimit: 0,
  },
});
