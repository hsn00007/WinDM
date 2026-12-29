// Vitest (fix round item 5, owner 2026-12-27 evening): a dev tool only, nothing of it is in the shipped app.
// `npm test` runs test/*.test.ts(x) in jsdom, with Tauri's bridge replaced by test/setup.ts.
import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import { fileURLToPath, URL } from "node:url";

export default defineConfig({
  plugins: [react()],
  resolve: { alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) } },
  test: { environment: "jsdom", include: ["test/**/*.test.{ts,tsx}"], setupFiles: ["test/setup.ts"], css: false },
});
