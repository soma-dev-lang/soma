// The "Try it" page: an editor, a command line, and the Soma compiler as
// WebAssembly in a worker (worker.js, wasi.js). Nothing leaves the browser.

const $ = (id) => document.getElementById(id);
const code = $("try-code"), cmd = $("try-cmd"), out = $("try-out"), status = $("try-status");
const select = $("try-example"), note = $("try-note"), steps = $("try-steps");
const runButton = $("try-run"), stopButton = $("try-stop");

// Commands that need what a browser tab does not have.
const NOT_HERE = {
  serve: "starts an HTTP server", dashboard: "starts an HTTP server", lsp: "talks to an editor over stdin",
  mcp: "talks to an agent over stdin", repl: "reads the terminal", deploy: "reaches other machines",
  build: "needs a Rust toolchain", eval: "starts the binary again", next: "starts the binary again",
  law: "starts the binary again", attest: "starts the binary again",
};

// "?v=…": the build's stamp of the page's files (tools/build_pages.py). Every
// file is asked for with it, so each can be cached for good and a new build
// is never mixed with files of the one before.
const STAMP = new URL(import.meta.url).search;

let worker, ready, busy = false, queue = Promise.resolve(), current = null;

function start() {
  worker = new Worker(new URL("./worker.js" + STAMP, import.meta.url), { type: "module" });
  ready = new Promise((resolve, reject) => {
    worker.onmessage = ({ data }) => {
      if (data.ready) resolve();
      else if (data.failed) reject(new Error(data.failed));
      else if (current) current(data);
    };
    worker.onerror = (e) => reject(new Error(e.message || "the worker could not start"));
  });
  ready.then(async () => {
    let version = "";
    await call(["--version"], {}, (text) => { version += text; });
    status.textContent = `${version.trim()} — WebAssembly, running in this page`;
    runButton.disabled = false;
  }, (e) => {
    status.textContent = `The compiler could not be loaded: ${e.message}`;
  });
}

/** One command, after the ones before it. Resolves with { exit, trap, ms, stored }. */
function call(args, extra, onOut) {
  const result = queue.then(() => ready).then(() => new Promise((resolve) => {
    current = (data) => {
      if (data.out) onOut(data.out[1], data.out[0]);
      else if ("exit" in data) { current = null; resolve(data); }
    };
    worker.postMessage({ args, ...extra });
  }));
  queue = result.catch(() => {});
  return result;
}

/** Words of a command line: spaces separate, quotes group. */
function words(line) {
  const found = [];
  let word = null, quote = null;
  for (const c of line) {
    if (quote) {
      if (c === quote) quote = null; else word += c;
    } else if (c === '"' || c === "'") {
      quote = c; word ??= "";
    } else if (/\s/.test(c)) {
      if (word !== null) { found.push(word); word = null; }
    } else word = (word ?? "") + c;
  }
  if (word !== null) found.push(word);
  return found;
}

function print(text, kind) {
  const span = document.createElement("span");
  if (kind) span.className = kind;
  span.textContent = text;
  out.append(span);
  out.scrollTop = out.scrollHeight;
}

async function runLine(line) {
  const args = words(line.replace(/^\s*soma\s+/, ""));
  if (!args.length || busy) return;
  // the line as typed: its quotes are part of it (`consume 'ana maria' 10`)
  print(`$ soma ${line.trim().replace(/^soma\s+/, "")}\n`, "cmd");
  if (NOT_HERE[args[0]]) {
    print(`soma ${args[0]} ${NOT_HERE[args[0]]}: it is not available in a browser tab. Install Soma to use it — see the home page.\n\n`, "end bad");
    return;
  }
  busy = true;
  runButton.hidden = true;
  stopButton.hidden = false;
  const result = await call(args, { files: { "main.cell": code.value }, jit: $("try-jit").checked }, (text) => print(text));
  busy = false;
  runButton.hidden = false;
  stopButton.hidden = true;
  if (!result) return;
  if (result.trap) print(`the program stopped: ${result.trap}\n`, "bad");
  if (out.lastChild && !out.lastChild.textContent.endsWith("\n")) print("\n");
  print(`exit ${result.exit} · ${result.ms} ms\n\n`, result.exit === 0 ? "end" : "end bad");
  $("try-forget").disabled = !result.stored;
}

function stop() {
  worker.terminate();
  if (current) { const done = current; current = null; done({ exit: 130, ms: 0 }); }
  print("stopped — the compiler is reloaded, and what the program had stored is gone\n", "bad");
  queue = Promise.resolve();
  $("try-forget").disabled = true;
  start();
}

// ── examples ─────────────────────────────────────────────────────────

let examples = [];

function show(example, keepCode) {
  if (!keepCode) code.value = example.code;
  note.textContent = example.note;
  steps.replaceChildren(...example.steps.map((step) => {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = step.run;
    b.title = `soma ${step.run}`;
    b.onclick = () => { cmd.value = step.run; runLine(step.run); };
    return b;
  }));
  cmd.value = example.steps[0].run;
}

async function loadExamples() {
  examples = await (await fetch(new URL("./examples.json" + STAMP, import.meta.url))).json();
  select.replaceChildren(...examples.map((e) => new Option(e.title, e.id)));
  const shared = fromHash();
  if (shared) {
    code.value = shared.code;
    cmd.value = shared.cmd || "check main.cell";
    select.prepend(new Option("(shared program)", ""));
    select.value = "";
    note.textContent = "A program opened from a link.";
    steps.replaceChildren();
  } else show(examples[0]);
}

select.onchange = () => {
  const example = examples.find((e) => e.id === select.value);
  if (!example) return;
  // a new example starts from an empty disk
  call(null, { forget: true }, () => {});
  $("try-forget").disabled = true;
  out.replaceChildren();
  show(example);
};

// ── a link that holds the program ────────────────────────────────────

function toHash() {
  const bytes = new TextEncoder().encode(JSON.stringify({ code: code.value, cmd: cmd.value }));
  let s = "";
  for (const b of bytes) s += String.fromCharCode(b);
  return "#p=" + btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function fromHash() {
  const m = location.hash.match(/^#p=([\w-]+)$/);
  if (!m) return null;
  try {
    const s = atob(m[1].replace(/-/g, "+").replace(/_/g, "/"));
    const shared = JSON.parse(new TextDecoder().decode(Uint8Array.from(s, (c) => c.charCodeAt(0))));
    return typeof shared.code === "string" ? { code: shared.code, cmd: String(shared.cmd ?? "") } : null;
  } catch {
    return null;
  }
}

$("try-share").onclick = async () => {
  history.replaceState(null, "", toHash());
  try {
    await navigator.clipboard.writeText(location.href);
    $("try-share").textContent = "Link copied";
  } catch {
    $("try-share").textContent = "Link is in the address bar";
  }
  setTimeout(() => { $("try-share").textContent = "Copy a link to this program"; }, 2500);
};

// ── the controls ─────────────────────────────────────────────────────

$("try-form").onsubmit = (e) => { e.preventDefault(); runLine(cmd.value); };
stopButton.onclick = stop;
$("try-clear").onclick = () => out.replaceChildren();
$("try-forget").onclick = async () => {
  await call(null, { forget: true }, () => {});
  $("try-forget").disabled = true;
  print("everything the commands had written is forgotten\n\n", "end");
};

code.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
    e.preventDefault();
    runLine(cmd.value);
  } else if (e.key === "Tab" && !e.shiftKey && !e.altKey && !e.ctrlKey && !e.metaKey) {
    // four spaces, as the examples are written (Escape then Tab leaves the editor)
    if (code.dataset.escaped) { delete code.dataset.escaped; return; }
    e.preventDefault();
    code.setRangeText("    ", code.selectionStart, code.selectionEnd, "end");
  } else if (e.key === "Escape") {
    code.dataset.escaped = "1";
  }
});

status.textContent = "Loading the compiler (about 5 MB)…";
start();
loadExamples();
