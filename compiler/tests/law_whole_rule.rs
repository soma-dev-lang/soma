//! RFC 0014 — the law says a whole rule: `define`, `initially`, `effect`
//! with `old(…)`. The fixture is a game of Nim with one signal per action.

use std::process::{Command, Stdio};

fn nim(name: &str) -> std::path::PathBuf {
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/nim6");
    let d = std::env::temp_dir().join(format!("soma_law6_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    for f in ["app.cell", "soma.toml", "lois/nim.law", "lib/bot.cell"] {
        std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
        std::fs::copy(from.join(f), d.join(f)).unwrap();
    }
    d
}

fn soma(d: &std::path::Path, args: &[&str]) -> (String, i32) {
    let o = Command::new(env!("CARGO_BIN_EXE_soma")).args(args).current_dir(d).env("NO_COLOR", "1").env_remove("SOMA_ROLE").stdin(Stdio::null()).output().unwrap();
    (format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), o.status.code().unwrap_or(-1))
}

fn dafny() -> bool { Command::new("dafny").arg("--version").output().is_ok_and(|o| o.status.success()) }

fn rewrite(p: &std::path::Path, file: &str, from: &str, to: &str) {
    let s = std::fs::read_to_string(p.join(file)).unwrap();
    assert!(s.contains(from), "{file} has no `{from}`");
    std::fs::write(p.join(file), s.replace(from, to)).unwrap();
}

#[test]
fn a_law_with_the_three_words_is_read_and_a_define_is_unfolded() {
    let p = nim("read");
    let (out, code) = soma(&p, &["check", "app.cell"]);
    assert_eq!(code, 0, "{out}");
    let (out, code) = soma(&p, &["law", "app.cell"]);
    assert_eq!(code, 0, "{out}");
    // a condition over several lines; `old(…)`; an effect serves its rule, derived
    assert!(out.contains("formal   effect YourMove(g, n): left(g) == old(left(g)) - n and taken_by_you(g) == old(taken_by_you(g)) + n and taken_by_bot(g) == old(taken_by_bot(g))"), "{out}");
    assert!(out.contains("served   Table.your_take (derived)"), "{out}");
    // `over` is a define: the guard derived from "not over(g)" refuses a move in a game that is won
    let (out, code) = soma(&p, &["test", "app.cell"]);
    assert_eq!(code, 0, "{out}");
}

#[test]
fn what_is_outside_the_three_forms_is_refused_with_what_to_write() {
    for (from, to, says) in [
        // a define reads what is declared above it: never itself
        ("define over(g: Game): Bool = you_won(g) or bot_won(g)", "define over(g: Game): Bool = you_won(g) or over(g)", "a `define` reads the states and the `define`s declared above it, never itself"),
        // `old` is the state when the action began: there is no "before" in a requires
        ("requires BotMove(g, n): n >= 1 and n <= 3 and n <= left(g)", "requires BotMove(g, n): n >= 1 and n <= 3 and n <= old(left(g))", "`old(…)` is read in an `effect` only"),
        // one effect per action in a rule
        ("    effect BotMove(g, n): left(g) == old(left(g)) - n\n", "    effect YourMove(g, n): left(g) == old(left(g)) - n\n", "has two `effect` of `YourMove`"),
        // an effect speaks of the parameters of its action
        ("effect BotForfeit(g): you_won(g) and not bot_won(g)", "effect BotForfeit(g): you_won(h) and not bot_won(g)", "`h` in `you_won(h)` is not a parameter of `BotForfeit(g: Game)`"),
        // a state that is not declared
        ("initially g: left(g) == 21", "initially g: lefty(g) == 21", "`lefty(…)` is not a state of the law"),
    ] {
        let p = nim("refused");
        rewrite(&p, "lois/nim.law", from, to);
        let (out, code) = soma(&p, &["check", "app.cell"]);
        assert_ne!(code, 0, "{to}\n{out}");
        assert!(out.contains(says), "{to}\n{out}");
    }
}

#[test]
fn initially_is_held_against_the_skeleton_on_an_empty_memory() {
    // the skeleton starts the table at 20: the law says 21, and both are shown
    let p = nim("starts_20");
    rewrite(&p, "app.cell", "maps left(g) = heap.get(g) ?? 21", "maps left(g) = heap.get(g) ?? 20");
    let (out, code) = soma(&p, &["check", "app.cell"]);
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("`initially g: left(g) == 21` does not hold of an entity nothing has touched: the skeleton starts `left` at 20 (`maps left(g) = (heap.get(g) ?? 20)`)"), "{out}");
    assert!(!out.contains("taken_by_you(g) == 0` does not hold"), "{out}");

    // what `get_status` gives of an entity nothing has moved depends on the edition, as in the
    // interpreter: the initial state in 2026, `()` from 2027 on — where "not yours" is then true
    const TURN: &str = "maps bots_turn(g) = get_status(g) != \"yours\" && get_status(g) != \"you_won\" && get_status(g) != \"bot_won\"";
    let p = nim("edition_2027");
    rewrite(&p, "app.cell", "maps bots_turn(g) = get_status(g) == \"bots\"", TURN);
    let (out, code) = soma(&p, &["check", "app.cell"]);
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("`initially g: not bots_turn(g)` does not hold of an entity nothing has touched: the skeleton starts `bots_turn` at true"), "{out}");
    let p = nim("edition_2026");
    rewrite(&p, "app.cell", "maps bots_turn(g) = get_status(g) == \"bots\"", TURN);
    rewrite(&p, "soma.toml", "edition = \"2027\"", "edition = \"2026\"");
    let (out, _) = soma(&p, &["check", "app.cell"]);
    assert!(!out.contains("does not hold of an entity nothing has touched"), "{out}");

    // a `maps` that reads its key otherwise than as a key: what it gives is not the same for
    // every entity. Not judged, and said — never passed
    let p = nim("reads_key");
    rewrite(&p, "app.cell", "maps bot_won(g) = get_status(g) == \"bot_won\"", "maps bot_won(g) = get_status(g) == \"bot_won\" && g != \"house\"");
    let (out, _) = soma(&p, &["check", "app.cell"]);
    assert!(out.contains("is not judged by `check`:") && out.contains("what `bot_won` gives where nothing is stored is not read here"), "{out}");
}

#[test]
fn initially_is_proved_of_the_memory_before_any_call() {
    if !dafny() { eprintln!("skipped: dafny is not installed"); return; }
    let p = nim("base");
    let (out, code) = soma(&p, &["prove", "app.cell"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("✓ the memory before any call holds \"initially g: left(g) == 21 and taken_by_you(g) == 0 and taken_by_bot(g) == 0 and not bots_turn(g) and not over(g)\": proved"), "{out}");
    assert!(out.contains("✓ the memory before any call holds \"NIM-09\": proved"), "{out}");
}

/// `soma test` on the game with one more test cell: (output, exit code).
fn play(p: &std::path::Path, asserts: &[&str]) -> (String, i32) {
    let mut s = std::fs::read_to_string(p.join("app.cell")).unwrap();
    s.push_str(&format!("\ncell test Played {{\n    rules {{\n{}    }}\n}}\n", asserts.iter().map(|a| format!("        {}\n", a)).collect::<String>()));
    std::fs::write(p.join("app.cell"), s).unwrap();
    let (out, _) = soma(p, &["test", "app.cell"]);
    // the cases of the game itself were written for an honest game: only this cell is read
    let mine = out.split("test Played ...").nth(1).unwrap_or("").split("\ntest ").next().unwrap_or("").split("\n\n").next().unwrap_or("").to_string();
    let code = if !mine.is_empty() && !mine.contains('✗') { 0 } else { 1 };
    (if code == 0 { mine } else { out }, code)
}

const BOT: &str = "    on bot_take(g, n) {\n        let rest = remaining(g) - n\n        heap.set(g, rest)\n        its.set(g, (its.get(g) ?? 0) + n)\n";
const YOU: &str = "    on your_take(g, n) {\n        let rest = remaining(g) - n\n        heap.set(g, rest)\n        mine.set(g, (mine.get(g) ?? 0) + n)\n";
const FORFEIT: &str = "assert take(\"x\", 3) == \"you took 3, the bot tried to take 2 and was refused: it forfeits, you win\"";
/// after a refused move of the bot: your three matches are taken, none of the bot's writes is left
const UNDONE: [&str; 3] = ["assert (heap.get(\"x\") ?? 21) == 18", "assert (its.get(\"x\") ?? 0) == 0", "assert (heap.get(\"x\") ?? 21) + (mine.get(\"x\") ?? 0) + (its.get(\"x\") ?? 0) == 21"];

#[test]
fn an_effect_is_judged_when_the_signal_ends_and_a_refusal_writes_nothing() {
    // the honest game is refused nowhere
    let p = nim("honest");
    let (out, code) = play(&p, &["assert take(\"x\", 3) == \"you took 3, the bot took 2: 16 left\""]);
    assert_eq!(code, 0, "{out}");

    // the bot says it takes n and removes n + 1: refused by NIM-08 when it ends; under the `try`
    // of `take` everything it wrote is undone, and the bot forfeits
    let p = nim("says_n_removes_more");
    rewrite(&p, "lib/bot.cell", BOT, &BOT.replace("remaining(g) - n\n", "remaining(g) - n - 1\n"));
    let (out, code) = play(&p, &[FORFEIT, UNDONE[0], UNDONE[1], UNDONE[2]]);
    assert_eq!(code, 0, "{out}");

    // two lies that agree — one match less taken, one match less counted: every sum is right,
    // and only what the action must CHANGE refuses it. Both states are shown, before and after
    let p = nim("two_lies");
    rewrite(&p, "lib/bot.cell", YOU, &YOU.replace("remaining(g) - n\n", "remaining(g) - n + 1\n").replace("+ n)\n", "+ n - 1)\n"));
    let (out, code) = play(&p, &["assert_fails your_take(\"y\", 3) matching \"NIM-08\"", "assert (heap.get(\"y\") ?? 21) == 21", "assert (mine.get(\"y\") ?? 0) == 0", "assert get_status(\"y\") != \"bots\""]);
    assert_eq!(code, 0, "{out}");
    let (out, _) = soma(&p, &["run", "app.cell", "your_take", "z", "3"]);
    assert!(out.contains("your_take(): refused by the law, nothing is written — rule \"NIM-08\""), "{out}");
    // the rule once, then each clause: what is read now, what was read, and what the effect asks
    assert_eq!(out.matches("rule \"NIM-08\"").count(), 1, "{out}");
    assert!(out.contains("when it ends, `left(g) == old(left(g)) - n` must hold — left is 19, left was 21, the effect asks 18"), "{out}");
    assert!(out.contains(" and `taken_by_you(g) == old(taken_by_you(g)) + n` must hold — taken_by_you is 2, taken_by_you was 0, the effect asks 3"), "{out}");

    // you take the last match and the body gives the turn to the bot: who wins is a rule now
    let p = nim("last_match");
    rewrite(&p, "lib/bot.cell", "            transition(g, \"yours\", \"you_won\")\n", "            transition(g, \"yours\", \"bots\")\n");
    let (out, code) = soma(&p, &["test", "app.cell"]);
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("your_take(): refused by the law, nothing is written — rule \"NIM-06\""), "{out}");

    // an effect is not a decoration: a law that says the bot's move takes one match more
    // refuses the honest body
    let p = nim("law_asks_more");
    rewrite(&p, "lois/nim.law", "    effect BotMove(g, n): left(g) == old(left(g)) - n\n", "    effect BotMove(g, n): left(g) == old(left(g)) - n - 1\n");
    let (out, code) = play(&p, &[FORFEIT, UNDONE[0], UNDONE[1], UNDONE[2]]);
    assert_eq!(code, 0, "{out}");

    // `old(…)` of an entity nothing has touched is what the `maps` give there (21), and each
    // call inside reads its own: the first move of a game passes (the honest game above)
}

#[test]
fn a_signal_is_held_to_the_keys_it_writes() {
    // the bot's move also writes the table of ANOTHER game: its action names one game
    let p = nim("other_game");
    rewrite(&p, "lib/bot.cell", BOT, &format!("{}        heap.set(\"other\", 5)\n", BOT));
    let (out, code) = play(&p, &[FORFEIT, UNDONE[0], UNDONE[1], UNDONE[2], "assert (heap.get(\"other\") ?? 21) == 21"]);
    assert_eq!(code, 0, "{out}");
    rewrite(&p, "lib/bot.cell", "        let answer = try { bot_take(g, k) }\n", "        let answer = try { bot_take(g, k) }\n        if answer.error != () { return answer.error }\n");
    let (out, _) = soma(&p, &["run", "app.cell", "take", "w", "3"]);
    assert!(out.contains("the action it realizes speaks of the entities it is called with, and leaves the states of every other as they were: it changed `left(\"other\")` from 21 to 5"), "{out}");

    // an argument names an entity only where the law declares its parameter of one: `n` is an
    // Int, and the game called "2" is not the move's to empty
    let p = nim("int_names_nothing");
    rewrite(&p, "lib/bot.cell", YOU, &format!("{}        heap.set(to_string(n), 0)\n", YOU));
    let (out, _) = soma(&p, &["run", "app.cell", "your_take", "g1", "2"]);
    assert!(out.contains("it changed `left(\"2\")` from 21 to 0"), "{out}");

    // a `silent` signal is no action of the law: it leaves every state of the law as it was —
    // held, where it was only declared
    let p = nim("silent_writes");
    rewrite(&p, "app.cell", "        signal choose(left: Int) -> Int\n", "        signal choose(left: Int) -> Int\n\n        signal tidy(g: Game) -> String\n            silent \"housekeeping: it is no move of the game\"\n            writes heap\n");
    rewrite(&p, "lib/bot.cell", "    on choose(left) {", "    on tidy(g) {\n        heap.set(g, 4)\n        return \"tidied\"\n    }\n\n    on choose(left) {");
    let (out, code) = play(&p, &["assert_fails tidy(\"s\") matching \"silent\"", "assert (heap.get(\"s\") ?? 21) == 21"]);
    assert_eq!(code, 0, "{out}");
    let (out, _) = soma(&p, &["run", "app.cell", "tidy", "s2"]);
    assert!(out.contains("tidy(): refused by the law, nothing is written — it is `silent`, no action of the law, and leaves every state of the law as it was: it changed `left(\"s2\")` from 21 to 4"), "{out}");
    // …and one that writes what it read is left alone
    rewrite(&p, "lib/bot.cell", "        heap.set(g, 4)\n", "        heap.set(g, heap.get(g) ?? 21)\n");
    let (out, code) = soma(&p, &["run", "app.cell", "tidy", "s3"]);
    assert_eq!(code, 0, "{out}");
}

#[test]
fn check_says_where_an_effect_would_be_judged_on_two_moves() {
    // `your_take` plays the bot too: its effect would be judged on both moves
    let p = nim("composed");
    rewrite(&p, "app.cell", "            realizes YourMove(g, n)\n", "            realizes YourMove(g, n)\n            calls bot_take\n");
    let (out, _) = soma(&p, &["check", "app.cell"]);
    assert!(out.contains("`your_take` realizes `YourMove`, whose effect is judged when `your_take` ends, and calls `bot_take`, which realizes `BotMove`: the effect of `YourMove` will be judged on both moves"), "{out}");
    // a task commits step by step: there is no one "after"
    let p = nim("task");
    rewrite(&p, "lib/bot.cell", "    on forfeit(g) {", "    on forfeit(g) [task] {");
    let (out, code) = soma(&p, &["check", "app.cell"]);
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("is a `[task]` handler and realizes `BotForfeit`, whose effect is judged when the signal ends"), "{out}");
}

#[test]
fn a_signal_that_can_never_be_entered_is_not_proved_of_nothing() {
    if !dafny() { return; }
    // a rule that contradicts itself: the bot can never move. Every obligation of its signal
    // held of no call at all, and was printed proved (37 of 37, exit 0).
    let p = nim("never");
    rewrite(&p, "lois/nim.law", "requires BotMove(g, n): bots_turn(g) and not over(g)", "requires BotMove(g, n): bots_turn(g) and not bots_turn(g)");
    let (out, code) = soma(&p, &["prove", "app.cell"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("✗ Table.bot_take keeps \"NIM-05\": not proved — never enabled: its derived guards, its contract and the rules cannot hold together"), "{out}");
    assert!(!out.lines().any(|l| l.contains('✓') && l.contains("Table.bot_take")), "{out}");
    assert!(out.contains("✗ Table.take keeps \"NIM-05\": not proved — it calls `Table.bot_take`"), "{out}");
    // the honest game: every signal can be entered, nothing is lost
    let p = nim("enabled");
    let (out, code) = soma(&p, &["prove", "app.cell"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.lines().any(|l| l.starts_with("37 obligation(s): 37 proved, 0 not proved, 0 unknown")), "{out}");
}

/// `soma law --prove` on the law of the game, after one change to it.
fn on_the_law(name: &str, from: &str, to: &str) -> (String, i32) {
    let p = nim(name);
    if !from.is_empty() { rewrite(&p, "lois/nim.law", from, to); }
    soma(&p, &["law", "app.cell", "--prove"])
}

#[test]
fn what_always_holds_is_proved_on_the_law_alone() {
    if !dafny() { return; }
    let (out, code) = on_the_law("law_whole", "", "");
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("✓ \"NIM-05\" The table never holds a negative number of matches: proved on the law — the base, YourMove, BotMove, BotForfeit"), "{out}");
    assert!(out.contains("3 rule(s) that say what always holds: 3 proved on the law, 0 not proved, 0 not stated"), "{out}");
    // on the code the word is `held`, never `proved`
    assert_eq!(out.matches("on the code: held — by the derived guards and effects, judged at each call").count(), 3, "{out}");
    assert!(out.contains("(`held` is not `proved`"), "{out}");
    assert!(out.contains("(hypothesis: an action leaves alone the states of the entities it does not name"), "{out}");

    // the proofs are not empty: without the bound of the bot's move, exactly NIM-05 falls, at that step
    let (out, code) = on_the_law("law_no_bound", "requires BotMove(g, n): n >= 1 and n <= 3 and n <= left(g)", "requires BotMove(g, n): n >= 1 and n <= 3");
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("✗ \"NIM-05\" The table never holds a negative number of matches: not proved — the step of `BotMove`: the rules before, its `requires` and its `effect`s do not imply the rule after"), "{out}");
    assert!(out.contains("✓ \"NIM-07\"") && out.contains("✓ \"NIM-09\""), "{out}");

    // an effect that loses a match: exactly NIM-07 falls
    let (out, code) = on_the_law("law_loses_one", "    effect YourMove(g, n): left(g) == old(left(g)) - n\n", "    effect YourMove(g, n): left(g) == old(left(g)) - n - 1\n");
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("✗ \"NIM-07\"") && out.contains("the step of `YourMove`"), "{out}");
    assert!(out.contains("✓ \"NIM-09\""), "{out}");

    // a start that does not hold the rule: the base
    let (out, code) = on_the_law("law_start", "initially g: left(g) == 21 and taken_by_you(g) == 0", "initially g: left(g) == 20 and taken_by_you(g) == 0");
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("✗ \"NIM-07\"") && out.contains("the base: `initially` does not imply it"), "{out}");

    // an action that says nothing of a state the rule reads: not stated, with what to write
    let (out, code) = on_the_law("law_silent_on", "        and left(g) == old(left(g))\n", "");
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("? \"NIM-05\" The table never holds a negative number of matches: not stated — `BotForfeit` says nothing of `left` (write `effect BotForfeit(…): left(x) == old(left(x))` if it leaves it alone)"), "{out}");

    // a proof by nothing is no proof
    let (out, code) = on_the_law("law_never", "requires BotMove(g, n): bots_turn(g) and not over(g)", "requires BotMove(g, n): bots_turn(g) and not bots_turn(g)");
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("`BotMove` is never enabled: its `requires` cannot hold together"), "{out}");
    assert!(!out.contains('✓'), "{out}");
    let (out, code) = on_the_law("law_no_start", "    and not bots_turn(g) and not over(g)\n", "    and not bots_turn(g) and not over(g) and left(g) == 20\n");
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("never started: the clauses of `initially` cannot hold together") && !out.contains('✓'), "{out}");
    let (out, code) = on_the_law("law_no_end", "        and taken_by_you(g) == old(taken_by_you(g))\n\nrule \"NIM-09\"", "        and taken_by_you(g) == old(taken_by_you(g)) and left(g) == old(left(g)) + 1\n\nrule \"NIM-09\"");
    assert!(code == 1 && out.contains("can never end"), "{code} {out}");
}
