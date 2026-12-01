import { readdirSync, readFileSync, statSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { defineConfig, type Plugin } from "vite";

// pdf.js loads these by name at run time, so they keep their names under pdfjs/: the CMaps of
// Chinese, Japanese and Korean text, the Symbol and Dingbats fonts that it never takes from the
// system, and the JavaScript decoders of JBIG2, CCITT and JPEG 2000 images, with their licenses.
const PDFJS_DATA = [
  "cmaps",
  "standard_fonts/FoxitDingbats.pfb",
  "standard_fonts/FoxitSymbol.pfb",
  "standard_fonts/LICENSE_FOXIT",
  "wasm/jbig2_nowasm_fallback.js",
  "wasm/LICENSE_JBIG2",
  "wasm/LICENSE_PDFJS_JBIG2",
  "wasm/openjpeg_nowasm_fallback.js",
  "wasm/LICENSE_OPENJPEG",
  "wasm/LICENSE_PDFJS_OPENJPEG",
];

function pdfjsData(): Plugin {
  const pdfjs = createRequire(new URL("pdf/package.json", import.meta.url));
  const root = dirname(pdfjs.resolve("pdfjs-dist/package.json"));
  return {
    name: "pdfjs-data",
    generateBundle() {
      for (const entry of PDFJS_DATA) {
        const files = statSync(join(root, entry)).isDirectory()
          ? readdirSync(join(root, entry)).map((name) => `${entry}/${name}`)
          : [entry];
        for (const file of files) {
          this.emitFile({
            type: "asset",
            fileName: `pdfjs/${file}`,
            source: readFileSync(join(root, file)),
          });
        }
      }
    },
  };
}

export default defineConfig({
  root: "kit",
  base: "./",
  plugins: [pdfjsData()],
  build: {
    outDir: "../dist",
    emptyOutDir: true,
    license: { fileName: "licenses.md" },
    target: "es2023",
    chunkSizeWarningLimit: 16_000,
  },
});
