import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  worker: { format: "es" },
  // safari15: the plugin's page runs in the system WebKit, which on macOS 12 has no class static
  // blocks (`static {`, three.js): the 3D view stayed black there
  build: { target: ["es2022", "safari15"], sourcemap: true },
  server: { host: "127.0.0.1", port: 5317, strictPort: true, allowedHosts: true },
  preview: { host: "127.0.0.1", port: 5318, strictPort: true, allowedHosts: true },
});
