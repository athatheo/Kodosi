import { readdirSync, readFileSync, statSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { defineConfig, type Plugin } from "vite";

const LICENSES = "licenses.md";

// pdf.js loads these by name at run time, so they keep their names under pdfjs/: the CMaps of
// Chinese, Japanese and Korean text, the Symbol and Dingbats fonts that it never takes from the
// system, the WebAssembly decoders of JBIG2, CCITT and JPEG 2000 images, qcms for ICC colour
// profiles, and the profile of untagged CMYK colours. Lockdown Mode on Apple's systems turns
// WebAssembly off, so the decoders' JavaScript versions come along for pdf.js to fall back to.
// Their licenses go into the licenses that the apps show.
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

// Bun leaves out a patch whose version no longer matches, so an update of pdf.js would quietly drop
// the PDF view's patch of it. The build stops instead, until `bun patch pdfjs-dist` makes the patch
// again for the new version, or the patch goes once pdf.js does the same itself.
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
      // Runs after Vite has written the licenses of the bundled packages.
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
  build: {
    outDir: "../dist",
    emptyOutDir: true,
    license: { fileName: LICENSES },
    target: "es2023",
    chunkSizeWarningLimit: 16_000,
  },
});
