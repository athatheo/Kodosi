import { readFileSync } from "node:fs";
import { defineConfig } from "vite";

// Only the Highlights engine and our two palettes are used. Dynamic imports
// otherwise put every Shiki language and theme in the offline installation.
export default defineConfig({
  base: "./",
  resolve: { conditions: ["pierre-trees-minimal", "module", "browser", "production"] },
  plugins: [
    {
      name: "code-library",
      enforce: "pre",
      resolveId(id, importer) {
        if (!importer?.includes("/@pierre/diffs/")) return;
        if (
          [
            "./backends/shiki.js",
            "shiki/langs",
            "@pierre/highlights/themes/loader",
            "@pierre/theming/themes",
            "shiki/core",
          ].includes(id)
        )
          return "\0unbundled:" + id;
      },
      load(id) {
        if (id.startsWith("\0unbundled:")) return 'throw Error("Unavailable syntax backend")';
      },
      generateBundle: {
        order: "post",
        handler(_, files) {
          const licenses = files["licenses.md"];
          if (!licenses || licenses.type !== "asset") this.error("Missing code library notices");
          licenses.source +=
            "\n## Adapted Diffs selection and filename changes from T3 Code\n\n" +
            readFileSync("patches/T3_LICENSE.txt", "utf8") +
            "\n" +
            readFileSync("node_modules/@pierre/trees/NOTICE.md", "utf8");
        },
      },
    },
  ],
  build: { target: "es2023", license: { fileName: "licenses.md" }, chunkSizeWarningLimit: 700 },
});
