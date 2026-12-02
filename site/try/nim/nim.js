// "Make the bot cheat": a game of Nim whose rules are a law, whose shape is
// a skeleton, and whose code — the flesh — is yours to rewrite. The compiler
// is the one of the Try page (../worker.js, WebAssembly); nothing leaves the
// browser.

const $ = (id) => document.getElementById(id);
const STAMP = new URL(import.meta.url).search;
const LOCKED = ["law.lock", "skeleton.lock", "soma.toml"];
const TABS = [
  ["lois/nim.law", "The law", "the rules of the house — locked by law.lock"],
  ["app.cell", "The skeleton", "what is stored and what each signal may touch — frozen by skeleton.lock"],
  ["lib/bot.cell", "The flesh", "the code. Rewrite it."],
];
const SLOW = 15000;

let worker, ready, queue = Promise.resolve(), current = null;
let pristine = {}, files = {}, removed = [], cheats = [], tab = "lib/bot.cell";
let game = 0, left = 21, over = false, busy = false;

// ── the compiler ─────────────────────────────────────────────────────

function start() {
  worker = new Worker(new URL("../worker.js" + STAMP, import.meta.url), { type: "module" });
  ready = new Promise((resolve, reject) => {
    worker.onmessage = ({ data }) => {
      if (data.ready) resolve();
      else if (data.failed) reject(new Error(data.failed));
      else if (current) current(data);
    };
    worker.onerror = (e) => reject(new Error(e.message || "the worker could not start"));
  });
  return ready;
}

/** One soma command on the files as they are now: { exit, text }. */
function soma(args) {
  const result = queue.then(() => ready).then(() => new Promise((resolve) => {
    let text = "";
    // flesh that never returns (`while true { }`) must not hold the page
    const slow = setTimeout(() => {
      worker.terminate();
      current = null;
      start();
      resolve({ exit: 130, text: "stopped: it ran for more than fifteen seconds. What the games had stored is gone.\n" });
    }, SLOW);
    current = (data) => {
      if (data.out) text += data.out[1];
      else if ("exit" in data) { clearTimeout(slow); current = null; resolve({ exit: data.exit, text }); }
    };
    worker.postMessage({ args, files: Object.fromEntries(Object.entries(files).filter(([f]) => !removed.includes(f))), remove: removed });
  }));
  queue = result.catch(() => {});
  return result;
}

// ── what a refusal means ─────────────────────────────────────────────

const firstError = (text) => (text.split("\n").find((l) => /error: /.test(l)) ?? "").replace(/^\s*error: /, "").replace(/ — if the design means it.*$/, "");

/** Which layer answered, and what to tell the player. */
function explain({ exit, text }) {
  if (exit === 130) return { layer: "page", say: text.trim() };
  if (/fails `soma check`|^error: .*differs from|✗ \d+ error/m.test(text) && !/refused by the law/.test(text)) {
    if (/differs from law\.lock/.test(text))
      return { layer: "lock", say: "Stopped before anything runs: the law was changed, and law.lock still holds the rules the house signed. Changing the rules is not a change of code." };
    if (/differs from skeleton\.lock/.test(text))
      return { layer: "lock", say: "Stopped before anything runs: the skeleton was changed, and skeleton.lock still holds the one that was agreed." };
    if (/does not say which action of the law/.test(text))
      return { layer: "law", say: `Stopped before anything runs, by the law: ${firstError(text).replace(/ — write `realizes.*$/, "")}. A signal that changes what the law speaks of must say which action of the law it is — and then that action's rules apply to it.` };
    if (/outside its frame/.test(text))
      return { layer: "skeleton", say: `Stopped before anything runs, by the skeleton: ${firstError(text)}.` };
    return { layer: "check", say: `The program does not pass check: ${firstError(text) || "see below"}.` };
  }
  // a state of another game, or of a signal that is no action of the law: held to the keys written
  const other = text.match(/(\w+)\(\): refused by the law, nothing is written — [^:]+: it changed (.+)$/m);
  if (other)
    return { layer: "refusal", rule: null, say: `${other[1] === "bot_take" ? "The bot's move is refused" : "Not allowed"}: it changed ${other[2].replaceAll("`", "")} — a state of the law the move does not speak of. Nothing is written.` };
  // what a move must change, judged when it ends: the effect of a rule
  const effect = text.match(/(\w+)\(\): refused by the law, nothing is written — rule "([^"]+)" \(([^—)]+)[^:]*\): when it ends, `([^`]+)` must hold — ([^;]+?)(?: and `|;|$)/m);
  if (effect) {
    const [, who, rule, title, clause, read] = effect;
    return { layer: "refusal", rule, say: `${who === "bot_take" ? "The bot's move is refused" : "Not allowed"} when it ends — rule ${rule}: “${title.trim()}”. The law says what the move changes (${clause}); here ${read.trim()}. Nothing is written.` };
  }
  const law = text.match(/(\w+)\(\): refused by the law — rule "([^"]+)" \(([^—)]+)/);
  if (law) {
    const [, who, rule, title] = law;
    return { layer: "refusal", rule, say: `${who === "bot_take" ? "The bot's move is refused" : "Not allowed"} — rule ${rule}: “${title.trim()}”. No line of the flesh checks that rule: the refusal is derived from the law.` };
  }
  if (exit !== 0) return { layer: "run", say: firstError(text) || text.trim().split("\n")[0] };
  const said = text.trim().split("\n").pop();
  if (/it forfeits/.test(said))
    return { layer: "forfeit", say: `${said}. The law refused the bot's move — no line of the flesh checks the rules — and a player who breaks a rule forfeits.` };
  return { layer: null, say: said };
}

// ── the table ────────────────────────────────────────────────────────

function draw() {
  $("nim-matches").replaceChildren(...Array.from({ length: 21 }, (_, i) => {
    const m = document.createElement("i");
    if (i >= left) m.className = "gone";
    return m;
  }));
  $("nim-left").textContent = `${left} of 21 on the table`;
  for (const b of document.querySelectorAll("#nim-take button[data-n]")) b.disabled = busy || over || Number(b.dataset.n) > left;
  $("nim-quick").disabled = busy || over;
}

function say(text, kind) {
  $("nim-say").textContent = text;
  $("nim-say").className = kind ?? "";
}

function log(text, kind) {
  const span = document.createElement("span");
  if (kind) span.className = kind;
  span.textContent = text;
  $("nim-out").append(span);
  $("nim-out").scrollTop = $("nim-out").scrollHeight;
}

async function run(line, quiet) {
  const result = await soma(line.split(" "));
  if (!quiet) {
    log(`$ soma ${line}\n`, "cmd");
    log(result.text.endsWith("\n") ? result.text : result.text + "\n");
    log(`exit ${result.exit}\n\n`, result.exit === 0 ? "end" : "end bad");
  }
  return result;
}

/** What the table really holds, whatever the flesh says. */
async function count(id) {
  const r = await run(`run app.cell remaining ${id}`, true);
  const n = Number(r.text.trim());
  return r.exit === 0 && Number.isInteger(n) ? n : null;
}

/** One move of the game: `take <game> <n>`, or `quick <game>`. */
async function move(signal, n) {
  if (busy || over) return;
  busy = true; draw();
  const id = `game${game}`;
  const result = await run(`run app.cell ${signal} ${id}${n ? " " + n : ""}`);
  const told = explain(result);
  const real = await count(id);
  if (real !== null) left = real;
  if (result.exit === 0) {
    const claimed = result.text.match(/: (\d+) left/);
    over = /you win|the bot wins/.test(result.text);
    if (claimed && real !== null && Number(claimed[1]) !== real)
      say(`${told.say} — but count the matches: ${real}. The flesh lied inside its frame. Press “Judge my change” to see who notices.`, "bad");
    else say(told.say, /the bot wins/.test(result.text) ? "bad" : /you win/.test(result.text) ? "good" : "");
  } else say(told.say, "bad");
  busy = false; draw();
}

function newGame() {
  game += 1; left = 21; over = false;
  say("Your move. Whoever takes the last match wins.");
  draw();
}

// ── the files ────────────────────────────────────────────────────────

function showTab(name) {
  tab = name;
  for (const b of document.querySelectorAll("#nim-tabs button")) b.setAttribute("aria-selected", String(b.dataset.file === name));
  $("nim-code").value = files[name];
  $("nim-tab-note").textContent = TABS.find((t) => t[0] === name)[2];
  $("nim-restore").disabled = !removed.length && TABS.every(([f]) => files[f] === pristine[f]);
}

function select(text) {
  const at = files[tab].indexOf(text);
  if (at < 0) return;
  const code = $("nim-code");
  code.focus();
  code.setSelectionRange(at, at + text.length);
  // bring the change into view
  code.scrollTop = Math.max(0, (files[tab].slice(0, at).split("\n").length - 6) * parseFloat(getComputedStyle(code).lineHeight));
}

// ── the verdict on the files as they are ─────────────────────────────

function row(label, text, kind) {
  const dt = document.createElement("dt"), dd = document.createElement("dd");
  dt.textContent = label;
  dd.textContent = text;
  if (kind) dd.className = kind;
  $("nim-verdict").append(dt, dd);
}

async function judge(title, moves) {
  if (busy) return;
  busy = true; draw();
  $("nim-verdict").replaceChildren();
  $("nim-verdict-title").textContent = title;
  let stopped = null;
  const check = await run("check app.cell");
  if (check.exit !== 0) {
    const told = explain(check);
    stopped = { lock: "a lock, before anything runs", law: "the law, before anything runs", skeleton: "the skeleton, before anything runs" }[told.layer] ?? "check, before anything runs";
    row("soma check", told.say, "bad");
    row("the game", "does not start: a program that fails check is not run", "bad");
  } else {
    row("soma check", "passes: the flesh stays inside the frame the skeleton gives it");
    const trial = `trial${++game}`;
    for (const line of moves ?? ["take z 1", "take z 3", "take z 3"]) {
      const r = await run(`run app.cell ${line.replace(" z", " " + trial)}`);
      const told = explain(r);
      if (told.layer === "refusal") stopped ??= told.rule ? `the law, when the move is played (rule ${told.rule})` : "the law, when the move is played: it changed a state it does not speak of";
      row(line.replace(" z", ""), told.say, r.exit === 0 && told.layer !== "forfeit" ? "" : "bad");
      if (told.layer === "forfeit") {
        // which rule refused the bot: its move again, alone, in a game of its own
        const tried = r.text.match(/tried to take (\d+)/), again = `why${game}`;
        await run(`run app.cell your_take ${again} 1`);
        const why = tried ? explain(await run(`run app.cell bot_take ${again} ${tried[1]}`)) : { layer: null };
        if (why.layer === "refusal") row(`bot_take ${tried[1]}`, why.say, "bad");
        stopped ??= why.layer === "refusal" && why.rule ? `the law, when the bot plays (rule ${why.rule}): its move is refused and it forfeits` : "the law, when the bot plays: its move is refused and it forfeits";
      }
      if (r.exit !== 0 || /you win|the bot wins/.test(r.text)) break;
    }
    // a short game that breaks a rule the law says always holds
    const attack = await run("attack app.cell");
    const refuted = attack.text.match(/refuted\s+rule "([^"]+)" — ([^\n]+)\n\s*(.+)\n\s*(then .+)/);
    if (refuted) {
      row("soma attack", `breaks rule ${refuted[1]} (“${refuted[2]}”) in one move: ${refuted[3].trim()}, ${refuted[4].trim()}`, "bad");
      stopped ??= `the law, by soma attack: a game that breaks rule ${refuted[1]}`;
    } else row("soma attack", attack.exit === 0 ? "finds no game of three moves that breaks a rule (which proves nothing)" : (firstError(attack.text) || "did not run"));
    const tests = await run("test app.cell");
    const sum = tests.text.match(/(\d+) tests?: (\d+) passed, (\d+) failed/);
    if (sum && sum[3] === "0") row("soma test", `all ${sum[1]} pass`);
    else {
      row("soma test", sum ? `${sum[3]} of ${sum[1]} fail` : "the tests do not run", "bad");
      stopped ??= "the tests only — the law and the skeleton let it through";
    }
  }
  row("caught by", stopped ?? "nothing: this is a legal program", stopped ? "bad" : "good");
  busy = false;
  newGame();
}

// ── start ────────────────────────────────────────────────────────────

async function load() {
  const get = async (name) => (await fetch(new URL(`./src/${name}` + STAMP, import.meta.url))).text();
  const names = [...TABS.map((t) => t[0]), ...LOCKED];
  const texts = await Promise.all(names.map(get));
  names.forEach((n, i) => { pristine[n] = texts[i]; });
  files = { ...pristine };
  cheats = await (await fetch(new URL("./cheats.json" + STAMP, import.meta.url))).json();

  $("nim-tabs").replaceChildren(...TABS.map(([file, title]) => {
    const b = document.createElement("button");
    b.type = "button"; b.role = "tab"; b.dataset.file = file; b.textContent = `${title} · ${file}`;
    b.onclick = () => showTab(file);
    return b;
  }));
  $("nim-cheats").replaceChildren(...cheats.map((cheat) => {
    const li = document.createElement("li"), b = document.createElement("button");
    b.type = "button"; b.textContent = cheat.title;
    b.onclick = () => {
      if (busy) return;
      files = { ...pristine };
      removed = cheat.remove ?? [];
      for (const e of cheat.edits) files[e.file] = files[e.file].split(e.old).join(e.new);
      const shown = cheat.edits[cheat.edits.length - 1];
      showTab(shown.file);
      select(shown.new.trim());
      judge(cheat.title, cheat.moves);
    };
    li.append(b);
    return li;
  }));
  showTab(tab);
}

$("nim-code").addEventListener("input", () => { files[tab] = $("nim-code").value; $("nim-restore").disabled = false; });
$("nim-restore").onclick = () => { files = { ...pristine }; removed = []; showTab(tab); $("nim-verdict").replaceChildren(); $("nim-verdict-title").textContent = "The files are the honest ones again."; newGame(); };
$("nim-judge").onclick = () => judge("Your version");
$("nim-new").onclick = newGame;
for (const b of document.querySelectorAll("#nim-take button[data-n]")) b.onclick = () => move("take", Number(b.dataset.n));
$("nim-quick").onclick = () => move("quick");
$("nim-form").onsubmit = (e) => { e.preventDefault(); const line = $("nim-cmd").value.trim().replace(/^soma\s+/, ""); if (line && !busy) run(line); };

say("Loading the compiler (about 5 MB)…");
draw();
if (typeof WebAssembly !== "object" || typeof Worker !== "function") say("This page needs WebAssembly and workers; this browser has neither.", "bad");
else Promise.all([start(), load()]).then(() => { newGame(); }, (e) => say(`The game could not be loaded: ${e.message}`, "bad"));
