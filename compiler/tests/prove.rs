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
    assert!(out.contains("3 obligation(s): 3 proved, 0 not proved, 0 unknown; 0 signal(s) owe none"), "{out}");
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
    assert!(out.contains("3 obligation(s): 2 proved, 0 not proved, 1 unknown") && out.contains("NOT PROVEN as a whole: 1 obligation(s) unknown"), "{out}");
    let (json, _) = soma(&p, &["prove", "app.cell", "--json"], true);
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["proven"], false, "{json}");
    assert_eq!(v["counts"], serde_json::json!({ "obligations": 3, "proved": 2, "not_proved": 0, "unknown": 1, "rules_not_stated": 0, "no_obligation": 0 }), "{json}");
    assert!(v["obligations"].as_array().unwrap().iter().any(|o| o["signal"] == "Shop.capture" && o["verdict"] == "unknown" && o["why"].as_str().unwrap().contains("a loop")), "{json}");
}

/// The game of site/try/nim/, in a folder of its own.
fn nim(name: &str) -> std::path::PathBuf {
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../site/try/nim/src");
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
    // the honest game: one signal is translated; the two that call another are unknown, rule by rule;
    // the strategy writes nothing, its frame says so, and it owes no proof
    let p = nim("honest");
    let (out, code) = soma(&p, &["prove", "app.cell"], true);
    // both rules are proved for the bot's move. NIM-05 is the one the solver did not carry over
    // the write by itself: it is proved with the frame facts, which are asserted and proved
    assert!(out.contains("✓ Table.bot_take keeps \"NIM-07\": proved") && out.contains("✓ Table.bot_take keeps \"NIM-05\": proved"), "{out}");
    assert!(out.contains("with the frame facts Soma states after each write") && out.contains("none assumed"), "{out}");
    for (s, r) in [("take", "NIM-05"), ("take", "NIM-07"), ("quick", "NIM-05"), ("quick", "NIM-07")] {
        assert!(out.contains(&format!("? Table.{} keeps \"{}\": unknown — not translated: a call of", s, r)), "{out}");
    }
    assert!(out.contains("· Table.choose — not translated: a division") && out.contains("it owes no proof"), "{out}");
    assert!(out.contains("6 obligation(s): 2 proved, 0 not proved, 4 unknown; 1 signal(s) owe none"), "{out}");
    assert_eq!(code, 3, "{out}");
    // the frame facts prove nothing that is false: a bot that removes one match more than it
    // takes keeps neither rule, and neither is proved
    let p = nim("one_more");
    rewrite(&p, "lib/bot.cell", "    on bot_take(g, n) {\n        let rest = remaining(g) - n\n", "    on bot_take(g, n) {\n        let rest = remaining(g) - n - 1\n");
    let (out, code) = soma(&p, &["prove", "app.cell", "--emit", "dfy"], true);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("✗ Table.bot_take keeps \"NIM-05\": not proved") && out.contains("✗ Table.bot_take keeps \"NIM-07\": not proved"), "{out}");
    // …and the model kept is the one that was judged: no frame fact in it, since they gained nothing
    assert!(!out.contains("with the frame facts"), "{out}");
    assert!(!std::fs::read_to_string(p.join("dfy/Program.dfy")).unwrap().contains("// frame:"), "{out}");
    // the cheat: the bot says it takes n and removes n + 1 — its body calls `max` and is not
    // translated any more. This printed "0 of 0 obligation(s) proved" and left with 0.
    let p = nim("t7");
    rewrite(&p, "lib/bot.cell", "    on bot_take(g, n) {\n        let rest = remaining(g) - n\n", "    on bot_take(g, n) {\n        let rest = max(0, remaining(g) - n - 1)\n");
    let (out, code) = soma(&p, &["prove", "app.cell"], true);
    assert_eq!(code, 3, "{out}");
    assert!(out.contains("? Table.bot_take keeps \"NIM-07\": unknown — not translated: a call of `max`, which this translation does not model"), "{out}");
    assert!(out.contains("6 obligation(s): 0 proved, 0 not proved, 6 unknown") && out.contains("NOT PROVEN as a whole: 6 obligation(s) unknown"), "{out}");
    assert!(!out.contains("0 obligation(s)"), "{out}");
    // a signal that writes nothing itself and calls one that does is not "without obligation"
    assert!(out.contains("? Table.quick keeps \"NIM-07\": unknown") && !out.contains("· Table.quick"), "{out}");
    let (json, code) = soma(&p, &["prove", "app.cell", "--json"], true);
    assert_eq!(code, 3, "{json}");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["proven"], false, "{json}");
    assert_eq!(v["counts"]["unknown"], 6, "{json}");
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
