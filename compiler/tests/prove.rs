//! RFC 0012 — `soma prove` (`soma verify --rules`): what the law says
//! always holds, proven for every sequence of calls. The statement is
//! derived from the law and the skeleton; Dafny judges; what is not
//! translated is named and never counted as proven.

use std::process::{Command, Stdio};

fn shop(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("soma_prove_t_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let (out, code) = soma(&d, &["init", "--law", "shop"], true);
    assert_eq!(code, 0, "{out}");
    d.join("shop")
}

fn soma(d: &std::path::Path, args: &[&str], with_dafny: bool) -> (String, i32) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_soma"));
    c.args(args).current_dir(d).env("NO_COLOR", "1").env_remove("SOMA_ROLE").stdin(Stdio::null());
    // without Dafny: a PATH where it is not
    if !with_dafny { c.env("PATH", "/nonexistent"); }
    let o = c.output().unwrap();
    (format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), o.status.code().unwrap_or(-1))
}

fn dafny() -> bool { Command::new("dafny").arg("--version").output().is_ok_and(|o| o.status.success()) }

fn rewrite(p: &std::path::Path, file: &str, from: &str, to: &str) {
    let s = std::fs::read_to_string(p.join(file)).unwrap();
    assert!(s.contains(from), "{file} has no `{from}`");
    std::fs::write(p.join(file), s.replace(from, to)).unwrap();
}

const KEEPS: &str = "        require n <= refundable(o) else TooMuch \"order {o}: {n} is more than what is left to refund\"\n";

#[test]
fn the_statement_is_derived_from_the_law_and_the_skeleton() {
    let p = shop("model");
    let (out, code) = soma(&p, &["prove", "app.cell", "--emit", "dfy"], false);
    // no Dafny here: nothing is judged, and it is said (exit 2), with the model written
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("not judged: `dafny` is not installed"), "{out}");
    let m = std::fs::read_to_string(p.join("dfy/Program.dfy")).unwrap();
    // the rule, in the words of the law, over the states where the skeleton says they live
    assert!(m.contains("// PAY-03 — A refund never exceeds what was captured"), "{m}");
    assert!(m.contains("forall o: string :: (st_refunded(Shop_back, o) <= st_captured(Shop_taken, o))"), "{m}");
    // one method per signal that writes; the guards derived from the law are what it may assume
    assert!(m.contains("method Shop_refund(o: string, n: int, reason: string)") && m.contains("// PAY-01: not closed(o)"), "{m}");
    assert!(m.contains("ensures Rule_PAY_03(Shop_back, Shop_taken)"), "{m}");
    // a refusal writes nothing
    assert!(m.contains("// a refusal: nothing is written"), "{m}");
}

#[test]
fn every_signal_keeps_the_rule_and_a_body_that_does_not_is_not_proved() {
    if !dafny() { eprintln!("skipped: dafny is not installed"); return; }
    let p = shop("judged");
    let (out, code) = soma(&p, &["prove", "app.cell"], true);
    assert_eq!(code, 0, "{out}");
    for s in ["Desk.close", "Shop.capture", "Shop.refund"] { assert!(out.contains(&format!("✓ {} keeps \"PAY-03\": proved", s)), "{out}"); }
    assert!(out.contains("12 obligation(s): 12 proved, 0 not proved, 0 unknown; 0 signal(s) owe none"), "{out}");
    assert!(!out.contains("NOT PROVEN"), "{out}");
    // the body no longer keeps the rule
    rewrite(&p, "lib/shop.cell", KEEPS, "");
    let (out, code) = soma(&p, &["prove", "app.cell", "PAY-03"], true);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("✗ Shop.refund keeps \"PAY-03\": not proved") && out.contains("✓ Shop.capture keeps"), "{out}");
    let (json, _) = soma(&p, &["prove", "app.cell", "--json"], true);
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["schema"], "soma.prove/1");
    assert!(v["obligations"].as_array().unwrap().iter().any(|o| o["signal"] == "Shop.refund" && o["verdict"] == "not proved"), "{json}");
}

#[test]
fn what_is_not_translated_is_named_and_not_counted_as_proven() {
    let p = shop("left_out");
    // a loop: this translation states no invariant for it
    rewrite(&p, "lib/shop.cell", "        taken.set(o, (taken.get(o) ?? 0) + n)\n", "        for i in range(0, 1) { taken.set(o, (taken.get(o) ?? 0) + n) }\n");
    let (out, _) = soma(&p, &["prove", "app.cell", "--emit", "dfy"], false);
    // …and `capture` writes: what it owed is an obligation still, unknown — not a line left out
    assert!(out.contains("? Shop.capture keeps \"PAY-03\": unknown — not translated: a loop"), "{out}");
    let m = std::fs::read_to_string(p.join("dfy/Program.dfy")).unwrap();
    assert!(!m.contains("method Shop_capture"), "{m}");
    if !dafny() { eprintln!("the verdict is skipped: dafny is not installed"); return; }
    // the others are proved, and the whole is not: exit 3, which is not a success
    let (out, code) = soma(&p, &["prove", "app.cell"], true);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("12 obligation(s): 9 proved, 0 not proved, 3 unknown") && out.contains("NOT PROVEN as a whole: 3 obligation(s) unknown"), "{out}");
    let (json, _) = soma(&p, &["prove", "app.cell", "--json"], true);
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["proven"], false, "{json}");
    assert_eq!(v["counts"], serde_json::json!({ "obligations": 12, "proved": 9, "not_proved": 0, "unknown": 3, "rules_not_stated": 0, "no_obligation": 0 }), "{json}");
    assert!(v["obligations"].as_array().unwrap().iter().any(|o| o["signal"] == "Shop.capture" && o["verdict"] == "unknown" && o["why"].as_str().unwrap().contains("a loop")), "{json}");
}

/// The game of site/try/nim/, in a folder of its own.
fn nim(name: &str) -> std::path::PathBuf {
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/nim5");
    let d = std::env::temp_dir().join(format!("soma_prove_t_{}_nim_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    for f in ["app.cell", "law.lock", "skeleton.lock", "soma.toml", "lois/nim.law", "lib/bot.cell"] {
        std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
        std::fs::copy(from.join(f), d.join(f)).unwrap();
    }
    d
}

#[test]
fn a_body_that_is_no_longer_translated_is_unknown_and_never_nothing_to_prove() {
    if !dafny() { eprintln!("skipped: dafny is not installed"); return; }
    // the honest game: every signal that may change a state keeps both rules; the strategy writes
    // nothing, its frame says so, and it owes no proof
    let p = nim("honest");
    let (out, code) = soma(&p, &["prove", "app.cell"], true);
    // both rules are proved for the bot's move. NIM-05 is the one the solver did not carry over
    // the write by itself: it is proved with the frame facts, which are asserted and proved
    assert!(out.contains("✓ Table.bot_take keeps \"NIM-07\": proved") && out.contains("✓ Table.bot_take keeps \"NIM-05\": proved"), "{out}");
    assert!(out.contains("· Table.choose — not translated: a division") && out.contains("it owes no proof"), "{out}");
    assert!(out.contains("20 obligation(s): 20 proved, 0 not proved, 0 unknown; 1 signal(s) owe none"), "{out}");
    assert_eq!(code, 0, "{out}");
    // the memory invariants of the skeleton are obligations too: a hand never holds more than 21
    // because table and hands make 21 — proved with the rule of the law, which intervals cannot do
    assert!(out.contains("✓ Table.take keeps \"invariant mine >= 0 && mine <= 21\": proved"), "{out}");
    // asked for one rule, the statement is that rule alone; NIM-05 is then the one the solver does
    // not carry over the write by itself: proved with the frame facts, asserted and proved
    let (out, code) = soma(&p, &["prove", "app.cell", "NIM-05"], true);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("4 obligation(s): 4 proved") && out.contains("with the frame facts Soma states after each write") && out.contains("none assumed"), "{out}");
    // the base of the induction: the rules hold of the memory before any call…
    assert!(out.contains("✓ the memory before any call holds \"NIM-05\": proved"), "{out}");
    // …and a default that starts the table at 20 matches breaks it there: 20 + 0 + 0 is not 21
    let p = nim("starts_at_20");
    rewrite(&p, "app.cell", "maps left(g) = heap.get(g) ?? 21", "maps left(g) = heap.get(g) ?? 20");
    std::fs::remove_file(p.join("skeleton.lock")).unwrap();
    let (out, code) = soma(&p, &["prove", "app.cell"], true);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("✗ the memory before any call holds \"NIM-07\": not proved — the rule does not hold where the program starts"), "{out}");
    assert!(out.contains("✓ the memory before any call holds \"NIM-05\": proved"), "{out}");
    // an invariant that does not hold is not proved: nothing says your hand stops at 20
    let p = nim("hand_20");
    rewrite(&p, "app.cell", "invariant mine >= 0 && mine <= 21", "invariant mine >= 0 && mine <= 20");
    std::fs::remove_file(p.join("skeleton.lock")).unwrap();
    let (out, code) = soma(&p, &["prove", "app.cell"], true);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("✗ Table.take keeps \"invariant mine >= 0 && mine <= 20\": not proved"), "{out}");
    assert!(out.contains("✓ Table.take keeps \"invariant heap >= 0 && heap <= 21\": proved") && out.contains("✓ Table.bot_take keeps \"invariant mine >= 0 && mine <= 20\": proved"), "{out}");
    // the frame facts prove nothing that is false: a bot that removes one match more than it
    // takes keeps neither rule, and neither is proved
    let p = nim("one_more");
    rewrite(&p, "lib/bot.cell", "    on bot_take(g, n) {\n        let rest = remaining(g) - n\n", "    on bot_take(g, n) {\n        let rest = remaining(g) - n - 1\n");
    let (out, code) = soma(&p, &["prove", "app.cell", "--emit", "dfy"], true);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("✗ Table.bot_take keeps \"NIM-05\": not proved") && out.contains("✗ Table.bot_take keeps \"NIM-07\": not proved"), "{out}");
    // …and no signal that calls it is proved: a proof that leans on what is not proved is none
    assert!(out.contains("✗ Table.take keeps \"NIM-05\": not proved — it calls `Table.bot_take`, which is not proved to keep the rules"), "{out}");
    assert!(out.contains("✗ Table.quick keeps \"NIM-07\": not proved — it calls `Table.take`, which is not proved to keep the rules"), "{out}");
    assert!(out.contains("20 obligation(s): 5 proved, 15 not proved, 0 unknown"), "{out}");
    // past an obligation that failed, the solver goes on as if it held: `heap >= 0` after a
    // failed NIM-05 would be a ✓ that leans on what was not proved
    assert!(out.contains("✗ Table.bot_take keeps \"invariant heap >= 0 && heap <= 21\": not proved — not judged apart"), "{out}");
    // the cheat: the bot says it takes n and removes n + 1 — its body calls `max` and is not
    // translated any more. This printed "0 of 0 obligation(s) proved" and left with 0.
    let p = nim("t7");
    rewrite(&p, "lib/bot.cell", "    on bot_take(g, n) {\n        let rest = remaining(g) - n\n", "    on bot_take(g, n) {\n        let rest = max(0, remaining(g) - n - 1)\n");
    let (out, code) = soma(&p, &["prove", "app.cell"], true);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("? Table.bot_take keeps \"NIM-07\": unknown — not translated: a call of `max`, which this translation does not model"), "{out}");
    assert!(out.contains("20 obligation(s): 5 proved, 0 not proved, 15 unknown") && out.contains("NOT PROVEN as a whole: 15 obligation(s) unknown"), "{out}");
    assert!(!out.lines().any(|l| l.starts_with("0 obligation(s)")), "{out}");
    // a signal that writes nothing itself and calls one that does is not "without obligation"
    assert!(out.contains("? Table.quick keeps \"NIM-07\": unknown") && !out.contains("· Table.quick"), "{out}");
    let (json, code) = soma(&p, &["prove", "app.cell", "--json"], true);
    assert_eq!(code, 3, "{json}");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["proven"], false, "{json}");
    assert_eq!(v["counts"]["unknown"], 15, "{json}");
    // every obligation carries one of the verdicts, and they are never mixed
    for o in v["obligations"].as_array().unwrap() { assert!(["proved", "not proved", "unknown"].contains(&o["verdict"].as_str().unwrap()), "{json}"); }
    // in a role the answer is the same, and so is the way out
    let (out, code) = soma(&p, &["--role", "squelette", "verify", "--rules"], true);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("NOT PROVEN as a whole"), "{out}");
}

#[test]
fn in_a_role_the_proof_is_asked_of_verify() {
    let p = shop("role");
    // the role that asks "what is proven?" asks `verify`: the program is found, the answer keeps the shape of a role
    let (out, _) = soma(&p, &["--role", "squelette", "verify", "--rules", "--emit", "dfy"], false);
    assert!(out.contains("not judged: `dafny` is not installed") && out.lines().any(|l| l.starts_with("next:")), "{out}");
    assert!(p.join("dfy/Program.dfy").exists());
    // the roles keep the commands they had: no role gained one
    let (out, code) = soma(&p, &["--role", "chair", "verify", "--rules"], false);
    assert_eq!(code, 2, "{out}");
}

#[test]
fn the_frame_facts_hold_over_several_writes_on_different_keys() {
    if !dafny() { eprintln!("skipped: dafny is not installed"); return; }
    const HEAD: &str = "    on bot_take(g, n) {\n        let rest = remaining(g) - n\n";
    // a second key of the same slot is written before the move, with what it held: the rules
    // speak of every game, and both writes — on `g` and on "bank", which may be the same key —
    // keep them
    let p = nim("two_keys");
    rewrite(&p, "lib/bot.cell", HEAD, "    on bot_take(g, n) {\n        heap.set(\"bank\", remaining(\"bank\"))\n        let rest = remaining(g) - n\n");
    let (out, code) = soma(&p, &["prove", "app.cell"], true);
    assert!(out.contains("✓ Table.bot_take keeps \"NIM-05\": proved") && out.contains("✓ Table.bot_take keeps \"NIM-07\": proved"), "{out}");
    assert_eq!(code, 0, "{out}");
    let (out, code) = soma(&p, &["prove", "app.cell", "NIM-05", "--emit", "dfy"], true);
    assert_eq!(code, 0, "{out}");
    // one frame fact per write and per state that reads the slot written, each on its own key
    let m = std::fs::read_to_string(p.join("dfy/Program.dfy")).unwrap();
    assert!(m.matches("// frame:").count() >= 3 && m.matches("ghost var key_").count() >= 3, "{m}");
    // …and the other key written with one match less: the game "bank" breaks both rules
    let p = nim("two_keys_wrong");
    rewrite(&p, "lib/bot.cell", HEAD, "    on bot_take(g, n) {\n        heap.set(\"bank\", remaining(\"bank\") - 1)\n        let rest = remaining(g) - n\n");
    let (out, code) = soma(&p, &["prove", "app.cell"], true);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("✗ Table.bot_take keeps \"NIM-05\": not proved") && out.contains("✗ Table.bot_take keeps \"NIM-07\": not proved"), "{out}");
    // the write on the other key AFTER the move, reading what the move left: kept too
    let p = nim("two_keys_after");
    rewrite(&p, "lib/bot.cell", "        its.set(g, (its.get(g) ?? 0) + n)\n        if rest == 0 {\n            under \"NIM-06\"\n            transition(g, \"bots\", \"bot_won\")",
        "        its.set(g, (its.get(g) ?? 0) + n)\n        heap.set(\"bank\", remaining(\"bank\"))\n        its.set(\"bank\", its.get(\"bank\") ?? 0)\n        if rest == 0 {\n            under \"NIM-06\"\n            transition(g, \"bots\", \"bot_won\")");
    let (out, _) = soma(&p, &["prove", "app.cell"], true);
    assert!(out.contains("✓ Table.bot_take keeps \"NIM-05\": proved") && out.contains("✓ Table.bot_take keeps \"NIM-07\": proved"), "{out}");
}

#[test]
fn a_signal_that_calls_another_leans_on_what_the_other_is_proved_to_keep() {
    if !dafny() { eprintln!("skipped: dafny is not installed"); return; }
    // the honest game: `quick` calls `take`, which calls the bot's move under a `try` and reads
    // its refusal; the strategy is not translated and is given every value
    let p = nim("calls");
    let (out, code) = soma(&p, &["prove", "app.cell", "--emit", "dfy"], true);
    assert_eq!(code, 0, "{out}");
    for s in ["take", "quick", "bot_take"] { for r in ["NIM-05", "NIM-07"] { assert!(out.contains(&format!("✓ Table.{} keeps \"{}\": proved", s, r)), "{out}"); } }
    assert!(out.contains("a signal that calls another leans on what the other is proved to keep, and is not proved if the other is not"), "{out}");
    assert!(out.contains("given every value of its type, since it is not translated and its frame lets it change nothing: `Table.choose`"), "{out}");
    let m = std::fs::read_to_string(p.join("dfy/Program.dfy")).unwrap();
    // the call is refused where the guards of the callee do not hold; a refusal writes nothing, and that is an `ensures`
    assert!(m.contains("static predicate Pre_Table_bot_take(") && m.contains("if !Pre_Table_bot_take("), "{m}");
    assert!(m.contains("ensures refused ==> (Table_heap == old(Table_heap)"), "{m}");
    // nothing is assumed anywhere in the model
    assert!(!m.contains("assume"), "{m}");
    let (json, _) = soma(&p, &["prove", "app.cell", "--json"], true);
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["proven"], true, "{json}");
    let take = v["obligations"].as_array().unwrap().iter().find(|o| o["signal"] == "Table.take").unwrap();
    assert_eq!(take["calls"], serde_json::json!(["Table.bot_take"]), "{json}");
    assert_eq!(take["any_value_of"], serde_json::json!(["Table.choose"]), "{json}");

    // your move is given one match back before the bot answers: the rules do not hold where
    // `take` calls the bot, and nothing the bot keeps can be leaned on
    let p = nim("gives_back");
    rewrite(&p, "lib/bot.cell", "        transition(g, \"yours\", \"bots\")\n        let k = choose(rest)\n", "        transition(g, \"yours\", \"bots\")\n        heap.set(g, rest + 1)\n        let k = choose(rest)\n");
    let (out, code) = soma(&p, &["prove", "app.cell"], true);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("✗ Table.take keeps \"NIM-07\": not proved — inside its body") && out.contains("a precondition for this call could not be proved"), "{out}");
    assert!(out.contains("✗ Table.quick keeps \"NIM-05\": not proved — it calls `Table.take`"), "{out}");
    assert!(out.contains("✓ Table.bot_take keeps \"NIM-05\": proved") && out.contains("✓ Table.bot_take keeps \"NIM-07\": proved"), "{out}");

    // the refusal of the bot is read, and a match is taken off the table on that branch only
    let p = nim("after_refusal");
    rewrite(&p, "lib/bot.cell", "        if answer.error != () {\n            under \"NIM-06\"\n", "        if answer.error != () {\n            heap.set(g, rest - 1)\n            under \"NIM-06\"\n");
    let (out, code) = soma(&p, &["prove", "app.cell"], true);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("✗ Table.take keeps \"NIM-07\": not proved") && out.contains("✗ Table.quick keeps \"NIM-07\": not proved"), "{out}");
    assert!(out.contains("✓ Table.bot_take keeps \"NIM-07\": proved"), "{out}");

    // what the bot did when it was not refused is not known beyond the rules: a write that
    // would be right only if the bot had left the table as it was is not proved
    let p = nim("after_success");
    rewrite(&p, "lib/bot.cell", "        return \"you took {n}, \" + answer.value\n", "        heap.set(g, rest)\n        return \"you took {n}, \" + answer.value\n");
    let (out, code) = soma(&p, &["prove", "app.cell"], true);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("✗ Table.take keeps \"NIM-07\": not proved"), "{out}");

    // the callee is not translated any more: nothing is concluded of its callers
    let p = nim("callee_unknown");
    rewrite(&p, "lib/bot.cell", "    on bot_take(g, n) {\n        let rest = remaining(g) - n\n", "    on bot_take(g, n) {\n        let rest = max(0, remaining(g) - n)\n");
    let (out, code) = soma(&p, &["prove", "app.cell"], true);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("? Table.take keeps \"NIM-05\": unknown — not translated: a `try` around a call of `bot_take`, which is itself not translated"), "{out}");
    assert!(out.contains("? Table.quick keeps \"NIM-05\": unknown — not translated: a call of `Table.take`, which is itself not translated"), "{out}");
    assert!(out.contains("20 obligation(s): 5 proved, 0 not proved, 15 unknown"), "{out}");

    // a call of a signal that writes inside an expression is not read: its place among the reads matters
    let p = nim("inside");
    rewrite(&p, "lib/bot.cell", "    on quick(g) { return take(g, choose(remaining(g))) }", "    on quick(g) { return \"quick: \" + take(g, choose(remaining(g))) }");
    let (out, code) = soma(&p, &["prove", "app.cell"], true);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("? Table.quick keeps \"NIM-05\": unknown — not translated: a call of `Table.take`, which writes, inside an expression"), "{out}");
    assert!(out.contains("✓ Table.take keeps \"NIM-05\": proved"), "{out}");
}
