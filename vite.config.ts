import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { existsSync, readFileSync } from "node:fs";

// a personal head form (render/headForm.ts) kept outside git in personal/: built in only when asked
// for (CHIMERA_PERSONAL_HEAD=1, private builds), never into the repository, its public mirror or a
// build that is passed on
const HEAD_FILE = new URL("./personal/head-form.json", import.meta.url);
const builtinHead = process.env.CHIMERA_PERSONAL_HEAD === "1" && existsSync(HEAD_FILE) ? readFileSync(HEAD_FILE, "utf8") : null;

export default defineConfig({
  plugins: [react()],
  define: { __BUILTIN_HEAD__: JSON.stringify(builtinHead) },
  worker: { format: "es" },
  // safari15: the plugin's page runs in the system WebKit, which on macOS 12 has no class static
  // blocks (`static {`, three.js): the 3D view stayed black there
  build: { target: ["es2022", "safari15"], sourcemap: true },
  // (personal/ is never served: Vite's own denials kept, the head form added)
  server: { host: "127.0.0.1", port: 5317, strictPort: true, allowedHosts: true, fs: { deny: [".env", ".env.*", "*.{crt,pem}", "**/.git/**", "**/personal/**"] } },
  preview: { host: "127.0.0.1", port: 5318, strictPort: true, allowedHosts: true },
});
