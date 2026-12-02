// The compiler, off the page's thread. One message in — { files, remove,
// args, forget } — and back: { out: [fd, text] } as it prints, then { exit }.
// The file system lives here, so stored data lasts as long as the worker.
// "?v=…": the build's stamp, passed on to the files asked for from here.
const STAMP = self.location.search;
const { MemFS, run } = await import("./wasi.js" + STAMP);

const fs = new MemFS();
const wasm = new URL("./soma.wasm" + STAMP, import.meta.url);
const compiled = WebAssembly.compileStreaming(fetch(wasm))
  .catch(async () => WebAssembly.compile(await (await fetch(wasm)).arrayBuffer()));

compiled.then(() => postMessage({ ready: true }), (e) => postMessage({ failed: String(e.message ?? e) }));

onmessage = async ({ data }) => {
  const module = await compiled;
  // forget: stored data, and every file a command wrote (`soma init demo`)
  if (data.forget) fs.clear();
  for (const [name, text] of Object.entries(data.files ?? {})) fs.write("/" + name, text);
  for (const name of data.remove ?? []) fs.remove("/" + name);
  const stored = () => [...fs.nodes.keys()].some((p) => p !== "/" && p !== "/main.cell");
  if (!data.args) return postMessage({ exit: 0, ms: 0, stored: stored() });
  const decoders = { 1: new TextDecoder(), 2: new TextDecoder() };
  const started = performance.now();
  const result = run(module, {
    args: ["soma", ...data.args],
    // SOMA_INNER: the commands themselves, without the layer that starts
    // the binary a second time (there is no process to start here)
    // SOMA_JIT=0: `[native]` handlers interpreted, not compiled to WebAssembly
    env: { SOMA_INNER: "1", NO_COLOR: "1", HOME: "/", ...(data.jit === false ? { SOMA_JIT: "0" } : {}) },
    fs,
    out: (fd, bytes) => postMessage({ out: [fd, decoders[fd].decode(bytes, { stream: true })] }),
  });
  postMessage({ exit: result.code, trap: result.trap, ms: Math.round(performance.now() - started), stored: stored() });
};
