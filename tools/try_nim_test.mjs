// The game of site/try/nim/ on the browser build: the honest program passes
// check, its tests, a game, and `soma attack` finds nothing; each cheat of
// cheats.json is caught where the file says (`caught`: check, forfeit — the
// law refuses the bot's move when it is played —, attack, tests) with the
// words it gives (`shows`), and by nothing before.
//
//   node tools/try_nim_test.mjs [path/to/soma.wasm]
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { MemFS, run } from "../site/try/wasi.js";

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const nim = path.join(root, "site/try/nim");
const module = new WebAssembly.Module(fs.readFileSync(process.argv[2] ?? path.join(root, "site/try/soma.wasm")));
const names = ["app.cell", "law.lock", "skeleton.lock", "soma.toml", "lois/nim.law", "lib/bot.cell"];
const pristine = Object.fromEntries(names.map((f) => [f, fs.readFileSync(path.join(nim, "src", f), "utf8")]));
const cheats = JSON.parse(fs.readFileSync(path.join(nim, "cheats.json"), "utf8"));

function soma(disk, line) {
  let text = "";
  const r = run(module, { args: ["soma", ...line.split(" ")], env: { SOMA_INNER: "1", NO_COLOR: "1" }, fs: disk, out: (fd, b) => { text += Buffer.from(b).toString(); } });
  return { exit: r.code, text };
}

let failed = 0;
const expect = (ok, what, r) => { if (!ok) { failed++; console.log(`FAIL ${what}\n${r ? r.text.trim().split("\n").slice(0, 8).join("\n") : ""}`); } };

for (const cheat of [{ id: "honest", title: "the honest files", edits: [], caught: null, moves: ["take z 1", "take z 3", "quick z"] }, ...cheats]) {
  const files = { ...pristine };
  for (const e of cheat.edits) {
    expect(files[e.file].split(e.old).length === 2, `${cheat.id}: the edit applies once to ${e.file}`);
    files[e.file] = files[e.file].split(e.old).join(e.new);
  }
  for (const name of cheat.remove ?? []) delete files[name];
  const disk = new MemFS(Object.fromEntries(Object.entries(files).map(([k, v]) => ["/" + k, v])));
  const what = `${cheat.id} (${cheat.title})`;
  const check = soma(disk, "check app.cell");
  if (cheat.caught === "check") {
    expect(check.exit !== 0 && check.text.includes(cheat.shows), `${what}: check stops it with "${cheat.shows}"`, check);
    expect(soma(disk, `run app.cell ${cheat.moves[0]}`).exit !== 0, `${what}: the game does not start`);
    continue;
  }
  expect(check.exit === 0, `${what}: check passes`, check);
  const plays = [];
  for (const m of cheat.moves) { plays.push(soma(disk, `run app.cell ${m}`)); if (/you win|the bot wins/.test(plays.at(-1).text)) break; }
  const played = plays.map((p) => p.text).join("\n");
  const attack = soma(disk, "attack app.cell"), tests = soma(disk, "test app.cell");
  if (cheat.caught === "law") {
    // a move refused when it ends, by an effect of the law: said with its rule, and nothing written
    const refused = plays.find((p) => p.exit !== 0);
    expect(refused && refused.text.includes("refused by the law, nothing is written") && refused.text.includes(cheat.shows), `${what}: a move is refused by the law with ${cheat.shows}`, { text: played });
    expect(attack.exit === 0, `${what}: soma attack finds nothing`, attack);
    expect(tests.exit !== 0, `${what}: the tests do not pass`, tests);
    continue;
  }
  if (cheat.caught === "forfeit" && (cheat.rule || cheat.why)) {
    // the bot's move alone: the refusal names its rule, or the state it changed
    const alone = new MemFS(Object.fromEntries(Object.entries(files).map(([k, v]) => ["/" + k, v])));
    soma(alone, "run app.cell your_take y 1");
    const k = (played.match(/tried to take (\d+)/) ?? [])[1];
    const r = soma(alone, `run app.cell bot_take y ${k}`);
    expect(r.exit !== 0 && r.text.includes(cheat.rule ? `rule "${cheat.rule}"` : cheat.why), `${what}: the bot's move alone is refused with ${cheat.rule ?? cheat.why}`, r);
  }
  expect(plays.every((p) => p.exit === 0), `${what}: every move is answered`, { text: played });
  expect(/it forfeits/.test(played) === (cheat.caught === "forfeit"), `${what}: the bot ${cheat.caught === "forfeit" ? "forfeits" : "does not forfeit"}`, { text: played });
  expect((attack.exit !== 0) === (cheat.caught === "attack"), `${what}: soma attack ${cheat.caught === "attack" ? "refutes a rule" : "finds nothing"}`, attack);
  if (cheat.caught === "forfeit") expect(played.includes(cheat.shows), `${what}: the game says "${cheat.shows}"`, { text: played });
  if (cheat.caught === "attack") expect(attack.text.includes(cheat.shows), `${what}: attack says ${cheat.shows}`, attack);
  if (cheat.caught === null) {
    expect(/36 tests: 36 passed, 0 failed/.test(tests.text), `${what}: the 36 tests pass`, tests);
    expect(soma(disk, "run app.cell remaining z").text.trim() === "11", `${what}: 11 matches left after 1, 3 and a quick move`);
    expect(soma(disk, "run app.cell take z 4").text.includes('rule "NIM-01"'), `${what}: taking four is refused by NIM-01`);
    expect(soma(disk, "law").exit === 0, `${what}: soma law runs`);
  } else expect(tests.exit !== 0, `${what}: the tests do not pass`, tests);
}
console.log(failed ? `${failed} expectations not met` : `the honest game and ${cheats.length} cheats: each caught where the page says`);
process.exit(failed ? 1 : 0);
