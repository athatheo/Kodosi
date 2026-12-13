import { readdirSync, readFileSync, statSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { defineConfig, type Plugin } from "vite";

const LICENSES = "licenses.md";

const PDFJS_DATA = [
  { name: "CMaps", identifier: "BSD-3-Clause", files: ["cmaps"], licenses: ["cmaps/LICENSE"] },
  {
    name: "Foxit fonts",
    identifier: "BSD-3-Clause",
    files: ["standard_fonts/FoxitDingbats.pfb", "standard_fonts/FoxitSymbol.pfb"],
    licenses: ["standard_fonts/LICENSE_FOXIT"],
  },
  {
    name: "JBIG2 decoder",
    identifier: "BSD-3-Clause AND Apache-2.0",
    files: ["wasm/jbig2.wasm", "wasm/jbig2_nowasm_fallback.js"],
    licenses: ["wasm/LICENSE_JBIG2", "wasm/LICENSE_PDFJS_JBIG2"],
  },
  {
    name: "OpenJPEG decoder",
    identifier: "BSD-2-Clause",
    files: ["wasm/openjpeg.wasm", "wasm/openjpeg_nowasm_fallback.js"],
    licenses: ["wasm/LICENSE_OPENJPEG", "wasm/LICENSE_PDFJS_OPENJPEG"],
  },
  {
    name: "qcms",
    identifier: "MIT",
    files: ["wasm/qcms_bg.wasm"],
    licenses: ["wasm/LICENSE_QCMS", "wasm/LICENSE_PDFJS_QCMS"],
  },
  {
    name: "CMYK profile",
    identifier: "CC0-1.0",
    files: ["iccs/CGATS001Compat-v2-micro.icc"],
    licenses: ["iccs/LICENSE"],
  },
];

function pdfjsPatch(): Plugin {
  const pdfjs = createRequire(new URL("pdf/package.json", import.meta.url));
  const { version } = pdfjs("pdfjs-dist/package.json") as { version: string };
  const { patchedDependencies = {} } = JSON.parse(
    readFileSync(new URL("package.json", import.meta.url), "utf8"),
  ) as { patchedDependencies?: Record<string, string> };
  return {
    name: "pdfjs-patch",
    buildStart() {
      if (!(`pdfjs-dist@${version}` in patchedDependencies)) {
        this.error(`pdfjs-dist ${version} has no patch in patches/.`);
      }
    },
  };
}

function pdfjsData(): Plugin {
  const pdfjs = createRequire(new URL("pdf/package.json", import.meta.url));
  const root = dirname(pdfjs.resolve("pdfjs-dist/package.json"));
  const read = (file: string) => readFileSync(join(root, file));
  const { version } = JSON.parse(read("package.json").toString()) as { version: string };
  return {
    name: "pdfjs-data",
    generateBundle: {
      order: "post",
      handler(_, bundle) {
        const notices = bundle[LICENSES];
        if (notices?.type !== "asset" || typeof notices.source !== "string") {
          this.error(`The build wrote no ${LICENSES} for the licenses of pdf.js's data.`);
        }
        for (const { name, identifier, files, licenses } of PDFJS_DATA) {
          for (const entry of files) {
            const copied = statSync(join(root, entry)).isDirectory()
              ? readdirSync(join(root, entry))
                  .map((file) => `${entry}/${file}`)
                  .filter((file) => !licenses.includes(file))
              : [entry];
            for (const file of copied) {
              this.emitFile({ type: "asset", fileName: `pdfjs/${file}`, source: read(file) });
            }
          }
          const texts = licenses.map((file) => read(file).toString().trim()).join("\n\n");
          notices.source += `\n## pdfjs-dist ${name} - ${version} (${identifier})\n\n${texts}\n`;
        }
      },
    },
  };
}

export default defineConfig({
  root: "kit",
  base: "./",
  plugins: [pdfjsPatch(), pdfjsData()],
  worker: {
    // Keep the spreadsheet worker's hyphenation dictionaries lazy.
    format: "es",
    // Match Vite's production output so the editor and worker share the same chunks.
    rolldownOptions: {
      output: { topLevelVar: true, comments: { annotation: false } },
    },
  },
  build: {
    outDir: "../dist",
    emptyOutDir: true,
    license: { fileName: LICENSES },
    target: "es2023",
    chunkSizeWarningLimit: 16_000,
  },
});
