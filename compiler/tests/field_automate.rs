//! What the agents of a second field project (a trading automaton: 4 laws,
//! 75 signals, 3,140 assertions) met in the tools: each test is a thing the
//! tool said or did that was false.

use std::process::{Command, Stdio};

fn shop(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("soma_fielda_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let (out, code) = soma(&d, &["init", "--law", "shop"]);
    assert_eq!(code, 0, "{out}");
    d.join("shop")
}

fn soma(d: &std::path::Path, args: &[&str]) -> (String, i32) { soma_in(d, args, "") }

fn soma_in(d: &std::path::Path, args: &[&str], stdin: &str) -> (String, i32) {
    use std::io::Write;
    let mut c = Command::new(env!("CARGO_BIN_EXE_soma")).args(args).current_dir(d).env("NO_COLOR", "1").env_remove("SOMA_ROLE")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let o = c.wait_with_output().unwrap();
    (format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), o.status.code().unwrap_or(-1))
}

#[test]
fn fill_writes_in_the_flesh_the_program_reads_not_in_a_copy_kept_beside() {
    let p = shop("archive");
    // a copy of the flesh, kept in the project: the program does not read it
    std::fs::create_dir_all(p.join("archives/lib")).unwrap();
    std::fs::copy(p.join("lib/shop.cell"), p.join("archives/lib/shop.cell")).unwrap();
    let kept = std::fs::read_to_string(p.join("archives/lib/shop.cell")).unwrap();
    let (out, code) = soma_in(&p, &["fill", "app.cell", "Shop.refundable"], "return 7\n");
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("in lib/shop.cell"), "{out}");
    assert_eq!(std::fs::read_to_string(p.join("archives/lib/shop.cell")).unwrap(), kept, "the copy was written");
    assert!(std::fs::read_to_string(p.join("lib/shop.cell")).unwrap().contains("return 7"));
}

#[cfg(unix)]
#[test]
fn a_program_reached_through_a_link_keeps_the_guards_of_its_law() {
    let p = shop("link");
    let elsewhere = p.parent().unwrap().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::os::unix::fs::symlink(p.join("app.cell"), elsewhere.join("app.cell")).unwrap();
    std::os::unix::fs::symlink(p.join("lib"), elsewhere.join("lib")).unwrap();
    // the tests of the starter name the rules that refuse: without the law, three fail
    let (out, _) = soma(&elsewhere, &["test", "app.cell"]);
    assert!(out.contains("11 passed, 0 failed"), "{out}");
}

#[test]
fn a_signal_that_calls_itself_is_not_told_it_never_does() {
    let p = shop("self");
    let app = std::fs::read_to_string(p.join("app.cell")).unwrap();
    std::fs::write(p.join("app.cell"), app.replace("            reads taken, back\n    }", "            reads taken, back\n\n        // Counts down from `n`.\n        signal down(n: Int) -> Int\n            entry\n            calls down\n    }")).unwrap();
    let (out, code) = soma_in(&p, &["fill", "app.cell", "Shop.down"], "if n <= 0 { return 0 }\nreturn down(n - 1)\n");
    assert_eq!(code, 0, "{out}");
    let (out, _) = soma(&p, &["check", "app.cell"]);
    assert!(!out.contains("the body never calls it"), "{out}");
}

#[test]
fn an_invariant_over_the_elements_of_a_list_holds_on_an_empty_list() {
    let d = std::env::temp_dir().join(format!("soma_fielda_{}_empty", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("a.cell"), "cell Agenda {\n    memory {\n        due: Map<String, List<Int>> [persistent]\n        invariant due >= 1\n    }\n    on set(s: String, ds: List<Int>) { due.set(s, ds)  return len(ds) }\n}\ncell test T {\n    rules {\n        assert Agenda.set(\"a\", [3, 4]) == 2\n        assert Agenda.set(\"a\", []) == 0\n        assert_fails Agenda.set(\"b\", [0, 5]) matching \"memory invariant violated\"\n    }\n}\n").unwrap();
    let (out, _) = soma(&d, &["test", "a.cell"]);
    assert!(out.contains("3 passed, 0 failed"), "{out}");
}

#[test]
fn the_verdict_of_a_search_in_a_role_is_its_verdict_in_json_too() {
    let p = shop("refute");
    let (out, _) = soma(&p, &["--role", "refutateur", "refute", "app.cell", "--search", "--json"]);
    let v: serde_json::Value = serde_json::Deserializer::from_str(&out[out.find("{\n").unwrap()..]).into_iter().next().unwrap().unwrap();
    assert_eq!(v["verdict"], "not refuted", "{out}");
    assert!(v["text"].is_null() || !v["text"].as_str().unwrap_or("").contains("\"schema\""), "{out}");
}

#[test]
fn a_trace_that_does_not_refute_is_not_said_to_have_once_refuted() {
    let p = shop("trace");
    std::fs::create_dir_all(p.join("refutations")).unwrap();
    std::fs::write(p.join("refutations/pay03.trace"), "# PAY-03\nShop.capture(\"o1\", 500)\nShop.refund(\"o1\", 100, \"x\")\n").unwrap();
    let (out, _) = soma(&p, &["law", "app.cell"]);
    assert!(!out.contains("no longer refutes"), "{out}");
}

#[test]
fn a_file_of_tests_that_did_not_run_is_the_first_thing_said() {
    let p = shop("broken");
    std::fs::create_dir_all(p.join("tests")).unwrap();
    std::fs::write(p.join("tests/good.cell"), "use app\ncell test Good {\n    rules { assert Shop.capture(\"z1\", 5) == 5 }\n}\n").unwrap();
    std::fs::write(p.join("tests/bad.cell"), "use app\ncell test Bad {\n    rules { assert Shop.capture(\"z1\", 5) == nothing_named_so }\n}\n").unwrap();
    let (out, code) = soma(&p, &["--role", "chair", "test", "tests"]);
    assert_ne!(code, 0, "{out}");
    let first = out.lines().find(|l| l.contains("assertion")).unwrap_or("");
    assert!(first.contains("test: 1 file did not run") && first.contains("not counted"), "{out}");
}

#[test]
fn fill_says_a_helper_is_handed_in_by_its_own_fill() {
    let p = shop("helper");
    let (out, code) = soma_in(&p, &["fill", "app.cell", "Shop.refundable"], "on refundable(o) {\n    return _left(o)\n}\n\non _left(o: String) {\n    return 0\n}\n");
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("2 handlers") && out.contains("soma fill app.cell Shop._left"), "{out}");
    let (docs, _) = soma(&p, &["docs", "flesh"]);
    assert!(docs.contains("its own `soma fill`"), "the guide shows a helper after a handler without saying how it is handed in");
}

#[test]
fn a_push_written_alone_in_an_arm_of_a_match_is_not_lost() {
    let d = std::env::temp_dir().join(format!("soma_fielda_{}_arm", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("a.cell"), "cell type V { variants { A { x: Int }  B } }\ncell K {\n    on run() {\n        let xs = [1]\n        for v in [A { x: 7 }, B, A { x: 9 }] {\n            match v {\n                A { x } -> { xs.push(x) }\n                B -> { }\n            }\n        }\n        return xs\n    }\n    on value() {\n        let xs = [1]\n        let ys = match A { x: 7 } { A { x } -> xs.push(x)  B -> [] }\n        return ys\n    }\n}\ncell test T {\n    rules {\n        assert K.run() == [1, 7, 9]\n        assert K.value() == [1, 7]\n    }\n}\n").unwrap();
    let (out, _) = soma(&d, &["test", "a.cell"]);
    assert!(out.contains("2 passed, 0 failed"), "{out}");
}

#[test]
fn a_trace_refused_at_its_first_step_is_not_an_attempt() {
    let p = shop("refused");
    std::fs::create_dir_all(p.join("refutations")).unwrap();
    std::fs::write(p.join("refutations/r1.trace"), "# PAY-03\nShop.capture(\"o1\", 0)\nShop.refund(\"o1\", 100, \"x\")\n").unwrap();
    let (out, _) = soma(&p, &["--role", "refutateur", "next"]);
    assert!(!out.contains("complete") && out.contains("refutations/r1.trace") && out.contains("refused at its first step"), "{out}");
    // a trace that plays is one
    std::fs::write(p.join("refutations/r1.trace"), "# PAY-03\nShop.capture(\"o1\", 500)\nShop.refund(\"o1\", 100, \"x\")\n").unwrap();
    let (out, _) = soma(&p, &["--role", "refutateur", "next"]);
    assert!(out.contains("complete"), "{out}");
}

#[test]
fn a_copy_held_to_the_lock_of_a_folder_above_is_told_which_lock() {
    let p = shop("above");
    let (out, code) = soma(&p, &["skeleton", "app.cell", "--freeze"]);
    assert_eq!(code, 0, "{out}");
    std::fs::create_dir_all(p.join("work/lib")).unwrap();
    std::fs::copy(p.join("lib/shop.cell"), p.join("work/lib/shop.cell")).unwrap();
    let app = std::fs::read_to_string(p.join("app.cell")).unwrap();
    std::fs::write(p.join("work/app.cell"), app.replace("            reads taken, back\n", "            reads taken, back, journal\n")).unwrap();
    let (out, code) = soma(&p.join("work"), &["check", "app.cell"]);
    assert!(code != 0 && out.contains("E0121"), "{out}");
    assert!(out.contains("skeleton.lock, in a folder above app.cell") && out.contains("a working copy belongs outside it"), "{out}");
}

#[test]
fn an_invariant_whose_two_sides_read_the_same_slots_is_told() {
    let p = shop("same");
    let (out, _) = soma(&p, &["check", "app.cell"]);
    assert!(!out.contains("read the same slot"), "{out}");
    // both states of PAY-03 (`refunded(o) <= captured(o)`) now read `taken`
    let app = std::fs::read_to_string(p.join("app.cell")).unwrap();
    std::fs::write(p.join("app.cell"), app.replace("maps refunded(o) = back.get(o) ?? 0", "maps refunded(o) = idiv(taken.get(o) ?? 0, 2)")).unwrap();
    let (out, _) = soma(&p, &["check", "app.cell"]);
    assert!(out.contains("warning: the rule \"PAY-03\"") && out.contains("read the same slot (`Shop.taken`)") && out.contains("no trace can refute it"), "{out}");
}
