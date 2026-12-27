import { readFileSync } from "node:fs";
import { defineConfig, normalizePath } from "vite";

// Keep Highlights and our two palettes. Diffs also imports these optional
// backends and theme catalogs dynamically, so Vite would ship all of them.
const unavailable = "\0syntax-unavailable";
const unusedLoaders = new Set([
  "./backends/shiki.js",
  "shiki/langs",
  "shiki/core",
  "@pierre/highlights/themes/loader",
  "@pierre/theming/themes",
]);

export default defineConfig({
  base: "./",
  resolve: { conditions: ["pierre-trees-minimal", "module", "browser", "production"] },
  plugins: [
    {
      name: "code-library",
      enforce: "pre",
      resolveId(id, importer) {
        if (!importer || !normalizePath(importer).includes("/@pierre/diffs/")) return;
        // Diffs imports the same three functions from jsdiff and an optional WASM engine. Keep only jsdiff.
        if (id === "@pierre/patches") return this.resolve("diff", importer);
        if (unusedLoaders.has(id)) return unavailable;
      },
      load(id) {
        if (id === unavailable) return 'throw Error("Unavailable syntax backend")';
      },
      generateBundle: {
        order: "post",
        handler(_, files) {
          const licenses = files["licenses.md"];
          if (!licenses || licenses.type !== "asset") this.error("Missing code library notices");
          licenses.source +=
            "\n## Adapted Diffs selection, find and filename changes from T3 Code\n\n" +
            readFileSync("patches/T3_LICENSE.txt", "utf8") +
            "\n" +
            readFileSync("node_modules/@pierre/trees/NOTICE.md", "utf8");
        },
      },
    },
  ],
  build: { target: "es2023", license: { fileName: "licenses.md" }, chunkSizeWarningLimit: 700 },
});
