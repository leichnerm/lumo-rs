import { defineConfig } from "vite";

export default defineConfig({
  build: {
    // Serve fonts as local files so the application's CSP can keep font loading same-origin.
    assetsInlineLimit: (path) => /\.woff2?$/i.test(path) ? false : undefined,
  },
});
