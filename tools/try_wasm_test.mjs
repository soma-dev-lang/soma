// The playground's WASI host (site/try/wasi.js) run under Node on the
// browser build of the compiler: what the "Try it" page does, without a
// browser.   node tools/try_wasm_test.mjs [path/to/soma.wasm]
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { MemFS, run } from "../site/try/wasi.js";

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const wasm = process.argv[2] ?? path.join(root, "site/try/soma.wasm");
const module = new WebAssembly.Module(fs.readFileSync(wasm));
const examples = JSON.parse(fs.readFileSync(path.join(root, "site/try/examples.json"), "utf8"));

let failed = 0;
function soma(mem, line) {
  const chunks = [];
  const t = Date.now();
  const r = run(module, {
    // quotes as the page reads them: 'the cat' is one argument
    args: ["soma", ...[...line.matchAll(/'([^']*)'|"([^"]*)"|(\S+)/g)].map((m) => m[1] ?? m[2] ?? m[3])],
    env: { SOMA_INNER: "1", NO_COLOR: "1", HOME: "/" },
    fs: mem,
    out: (_fd, b) => chunks.push(Buffer.from(b)),
  });
  return { ...r, text: Buffer.concat(chunks).toString("utf8"), ms: Date.now() - t };
}
for (const ex of examples) {
  const mem = new MemFS({ "/main.cell": ex.code });
  for (const step of ex.steps) {
    const r = soma(mem, step.run);
    const ok = r.code === step.exit && !r.trap && step.shows.every((s) => r.text.includes(s));
    if (!ok) failed++;
    console.log(`${ok ? "ok  " : "FAIL"} ${ex.id}: soma ${step.run}  (exit ${r.code}, ${r.ms} ms)`);
    if (!ok || process.env.SHOW) console.log(r.trap ?? "", r.text.split("\n").map((l) => "     | " + l).join("\n"));
  }
}
console.log(failed ? `${failed} step(s) failed` : "all steps as expected");
process.exit(failed ? 1 : 0);
