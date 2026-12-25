import { defineConfig } from "vitest/config";
import vue from "@vitejs/plugin-vue";
import tailwindcss from "@tailwindcss/vite";
import { fileURLToPath, URL } from "node:url";

// In production the SPA is embedded in the Rust binary and served from the same origin;
// the proxy only matters for `make dev-frontend` (backend from `make dev-server` on :3000).
const BACKEND = "http://localhost:3000";

export default defineConfig({
  plugins: [vue(), tailwindcss()],
  resolve: {
    alias: {
      "@": fileURLToPath(new URL("./src", import.meta.url)),
    },
  },
  // vue-i18n's esm-bundler feature flags (silences its "configure your bundler" warning).
  define: {
    __VUE_I18N_FULL_INSTALL__: true,
    __VUE_I18N_LEGACY_API__: false,
    __INTLIFY_PROD_DEVTOOLS__: false,
  },
  // Dev runs on http://analysis.localhost:5173 with spaces at http://{slug}.analysis.localhost:5173:
  // the session cookie needs a parent domain shared by all of them, and browsers reject `Domain=localhost`.
  // The port is fixed: ANALYSIS__PUBLIC_URL (and the OIDC redirect URI) name it.
  server: {
    port: 5173,
    strictPort: true,
    // Vite's Host check; the leading dot also admits every space subdomain.
    allowedHosts: [".analysis.localhost"],
    // `src/mcp.test.ts` reads `../docs/api/mcp.md?raw`: outside the root, which Vite refuses otherwise.
    fs: { allow: [".", "../docs"] },
    // changeOrigin false: the backend tells the base host and spaces apart by the Host header.
    proxy: {
      "/api": { target: BACKEND, changeOrigin: false },
      // The digest feeds (`docs/api/feeds.md`) only: `/feeds` itself is the SPA's RSS feeds page.
      "^/feeds/[^/]+/(digests\\.atom|widget\\.json)": { target: BACKEND, changeOrigin: false },
    },
  },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    // The tiptap editor is one ~500 kB chunk, loaded only when an edit form opens (MarkdownEditor's dynamic import).
    chunkSizeWarningLimit: 600,
  },
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.ts"],
    // Above `LAZY_ROUTE_MS` (src/test/forms.ts): a lazy route chunk may load slowly on a busy machine.
    testTimeout: 30_000,
  },
});
