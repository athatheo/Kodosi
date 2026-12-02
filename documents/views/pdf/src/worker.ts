// The view builds pdf.js's worker from its unminified module, which carries the patch in
// patches/; the minified worker that pdf.js ships doesn't.
import "pdfjs-dist/legacy/build/pdf.worker.mjs";
