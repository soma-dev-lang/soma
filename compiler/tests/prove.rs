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
    assert!(out.contains("3 of 3 obligation(s) proved; 0 not proved; 0 signal(s) or state(s) not translated"), "{out}");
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
    assert!(out.contains("· Shop.capture — not translated: a loop"), "{out}");
    let m = std::fs::read_to_string(p.join("dfy/Program.dfy")).unwrap();
    assert!(!m.contains("method Shop_capture"), "{m}");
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
