import { defineConfig } from "vite";

export default defineConfig({
  clearScreen: false,
  // The Rust side has its own build: Vite mustn't watch it (locked build files crash the watcher).
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  build: { target: "chrome110" },
});
