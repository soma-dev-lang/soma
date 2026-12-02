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
