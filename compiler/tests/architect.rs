//! RFC 0010 — the tools of the architect: what a call can set off (the
//! cascade), and handing work to agents of a role (`next --wave`,
//! `--claim`, `--for`). No new command: options of `skeleton` and `next`,
//! and what `check`, `module` and `review` already print, made exact.

use std::process::{Command, Stdio};

fn project(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("soma_architect_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("lois")).unwrap();
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cascade");
    for f in ["soma.toml", "app.cell", "lois/account.law", "lois/invoice.law", "lois/late.law"] { std::fs::copy(src.join(f), d.join(f)).unwrap(); }
    soma(&d, &["law", "app.cell", "--lock"]);
    d
}

fn soma(d: &std::path::Path, args: &[&str]) -> (String, i32) {
    let o = Command::new(env!("CARGO_BIN_EXE_soma")).args(args).current_dir(d).env("NO_COLOR", "1").env_remove("SOMA_ROLE").stdin(Stdio::null()).output().expect("soma");
    let err: String = String::from_utf8_lossy(&o.stderr).lines().filter(|l| !l.starts_with("journal: ")).map(|l| format!("{l}\n")).collect();
    (format!("{}{}", String::from_utf8_lossy(&o.stdout), err), o.status.code().unwrap_or(-1))
}

#[test]
fn the_cascade_of_a_call_shows_modules_refusals_listeners_loops_and_an_early_emit() {
    let d = project("tree");
    let (out, code) = soma(&d, &["skeleton", "app.cell", "Invoices.validate", "--cascade"]);
    assert_eq!(code, 0, "{out}");
    // the root: its module, its own refusal, and an event emitted before its last write
    assert!(out.starts_with("Invoices.validate   [Invoice]  command  REFUSES: require under \"I-1\"  emits invoice_changed BEFORE its last effect"), "{out}");
    // a call in a loop, whose event is heard by another module, whose call is caught under try
    assert!(out.contains("calls Invoices.adjust   [Invoice]  command  IN A LOOP  REFUSES: require under \"I-2\""), "{out}");
    assert!(out.contains("emits invoice_changed ─► Late.invoice_changed   [Late]  listener"), "{out}");
    assert!(out.contains("calls Late.judge   [Late]  command  under try  REFUSES: require under \"L-1\""), "{out}");
    assert!(out.contains("calls Accounts.close   [Account]  command  REFUSES: guard A-1"), "{out}");
    // what reaches the caller: not what a try stops
    let summary = out.lines().find(|l| l.starts_with("refusals that can reach the caller")).expect(&out);
    assert!(summary.starts_with("refusals that can reach the caller: 2 (require under \"I-1\", require under \"I-2\"); modules crossed: 3; depth: 5"), "{summary}");
    assert!(summary.contains("in a loop: Invoices.adjust (calls) — heard once per turn by Late.invoice_changed") && summary.contains("emitted before the last effect: Invoices.validate emits invoice_changed"), "{summary}");
    // --depth, --json
    let (out, _) = soma(&d, &["skeleton", "app.cell", "Invoices.validate", "--cascade", "--depth", "1"]);
    assert!(!out.contains("Late.judge"), "{out}");
    let (out, _) = soma(&d, &["skeleton", "app.cell", "Invoices.validate", "--cascade", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out[out.find('{').unwrap()..]).expect(&out);
    assert_eq!(v["schema"], "soma.cascade/1");
    assert_eq!(v["reaching_the_caller"].as_array().unwrap().len(), 2, "{out}");
    // an unknown signal
    let (out, code) = soma(&d, &["skeleton", "app.cell", "Invoices.valid", "--cascade"]);
    assert!(code != 0 && out.contains("no signal `Invoices.valid`"), "{out}");
}

#[test]
fn a_listener_is_fallible_only_for_what_it_does_not_catch_and_check_says_the_path() {
    let d = project("fallible");
    // the listener catches its call under try: it is not fallible
    let (out, _) = soma(&d, &["check", "app.cell"]);
    assert!(out.contains("0 fallible listeners") && !out.contains("hears `invoice_changed`"), "{out}");
    // without the try, it is — and the warning names the path and the rule
    let app = std::fs::read_to_string(d.join("app.cell")).unwrap().replace("let r = try { judge(f) }", "judge(f)");
    std::fs::write(d.join("app.cell"), app).unwrap();
    let (out, _) = soma(&d, &["check", "app.cell"]);
    assert!(out.contains("1 fallible listener"), "{out}");
    let w = out.lines().find(|l| l.contains("hears `invoice_changed`")).expect(&out);
    assert!(w.contains("can refuse (`require under \"L-1\"`, `guard A-1`)") && w.contains("`Late.invoice_changed → Late.judge` — require under \"L-1\""), "{w}");
}

#[test]
fn a_try_says_which_rule_refused() {
    let d = project("rule");
    std::fs::write(d.join("t.cell"), "use app\ncell test Rules {\n    rules {\n        assert Accounts.close(\"a\") == true\n        let r = try { Accounts.close(\"a\") }\n        assert r.rule == \"A-1\"\n        let s = try { Invoices.adjust(\"x\") }\n        assert s.rule == \"I-2\"\n        assert s.kind == \"NoLine\" || s.kind != \"\"\n        let n = try { to_int(\"4\") + 1 }\n        assert n.rule == ()\n    }\n}\n").unwrap();
    let (out, code) = soma(&d, &["test", "t.cell"]);
    assert!(code == 0 && out.contains("passed, 0 failed"), "a derived guard and a `require … under` both give their rule: {out}");
}

#[test]
fn the_frontier_the_graph_and_the_review_page_carry_the_cascade() {
    let d = project("carried");
    let (out, _) = soma(&d, &["module", "app.cell", "Invoice", "--frontier"]);
    assert!(out.contains("Late.invoice_changed — refusals that can reach the caller: 0; modules crossed: 2"), "{out}");
    let (out, _) = soma(&d, &["module", "app.cell", "Account", "--frontier"]);
    assert!(out.contains("cascade: refusals that can reach the caller: 1 (guard A-1)"), "{out}");
    let (out, _) = soma(&d, &["law", "app.cell", "--graph"]);
    assert!(out.contains("the events between modules (2)") && out.contains("Late ← Invoice: Late.invoice_changed hears invoice_changed of Invoices.validate"), "{out}");
    let (out, _) = soma(&d, &["review", "app.cell", "I-2"]);
    assert!(out.contains("└─ emits invoice_changed ─► Late.invoice_changed") && out.contains("cascade: refusals that can reach the caller: 1"), "{out}");
}

#[test]
fn the_architect_hands_holes_and_rules_to_agents_and_no_two_take_the_same() {
    let d = project("wave");
    let flesh_of = |cell: &str, sig: &str| -> String {
        let app = std::fs::read_to_string(d.join("app.cell")).unwrap();
        let at = app.find(&format!("flesh {cell} {{")).unwrap();
        let from = app[at..].find(&format!("    on {sig}(")).unwrap() + at;
        let mut depth = 0; let mut end = from;
        for (i, ch) in app[from..].char_indices() { if ch == '{' { depth += 1; } if ch == '}' { depth -= 1; if depth == 0 { end = from + i + 2; break; } } }
        app[from..end].to_string()
    };
    // three holes: Accounts.close, Invoices.adjust (called by validate), Late.judge
    let mut app = std::fs::read_to_string(d.join("app.cell")).unwrap();
    for (c, s) in [("Accounts", "close"), ("Invoices", "adjust"), ("Late", "judge")] { let b = flesh_of(c, s); app = app.replace(&b, ""); }
    std::fs::write(d.join("app.cell"), &app).unwrap();
    // the architect reads the queue of the role that writes bodies: what can be done at once, and the line to hand out
    let (out, code) = soma(&d, &["--role", "squelette", "next", "--for", "chair", "--wave"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("can be done at once by agents of role chair (3 holes open in all)"), "{out}");
    assert!(out.contains("soma --role chair next --claim <name>") && out.trim_end().ends_with("next: soma --role chair next --claim <name>"), "{out}");
    // Late.judge calls Accounts.close, a hole: not in the wave yet
    let wave: Vec<&str> = out.lines().filter(|l| l.starts_with("  ") && l.trim().contains('.') && !l.contains(' ') || l.trim().split_whitespace().count() == 1 && l.contains('.')).collect();
    assert!(out.contains("  Accounts.close") && out.contains("  Invoices.adjust") && !out.contains("  Late.judge\n"), "{out} {wave:?}");
    // two agents, two different holes; the same agent keeps its own
    let (a, _) = soma(&d, &["--role", "chair", "next", "--claim", "ana"]);
    let (b, _) = soma(&d, &["--role", "chair", "next", "--claim", "bob"]);
    let (a2, _) = soma(&d, &["--role", "chair", "next", "--claim", "ana"]);
    let first = |s: &str| s.lines().next().unwrap().to_string();
    assert!(first(&a).contains("— yours (ana)") && first(&b).contains("— yours (bob)") && first(&a) != first(&b).replace("bob", "ana"), "{a}\n{b}");
    assert_eq!(first(&a), first(&a2));
    // a third finds nothing free, and is told to stop, not to look elsewhere
    let (c, code) = soma(&d, &["--role", "chair", "next", "--claim", "cid"]);
    assert!((code == 0 || code == 3) && c.contains("stop — no hole free for cid") && c.contains("next: stop"), "{c}");
    // readers: a wave of rules
    let (out, _) = soma(&d, &["--role", "squelette", "next", "--for", "relecteur", "--wave"]);
    assert!(out.contains("can be done at once by agents of role relecteur (") && out.contains("soma --role relecteur next --claim <name>"), "{out}");
    let (r1, _) = soma(&d, &["--role", "relecteur", "next", "--claim", "ana"]);
    let (r2, _) = soma(&d, &["--role", "relecteur", "next", "--claim", "bob"]);
    assert!(first(&r1) != first(&r2), "{r1}\n{r2}");
    // a wave for a role that has one queue
    let (out, code) = soma(&d, &["--role", "squelette", "next", "--wave"]);
    assert!(code == 2 && out.contains("a wave is handed to agents of role chair or relecteur"), "{out}");
}

#[test]
fn the_architect_has_no_more_commands_than_before() {
    let d = project("count");
    let (out, _) = soma(&d, &["--role", "squelette", "--help"]);
    assert_eq!(out.lines().filter(|l| l.starts_with("  soma ")).count(), 7, "{out}");
}

#[test]
fn a_branch_marked_under_a_rule_is_no_refusal_and_a_tag_is_shown_without_its_detail() {
    let d = std::env::temp_dir().join(format!("soma_architect_{}_marked", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let (out, code) = soma(&d, &["init", "--law", "shop"]);
    assert_eq!(code, 0, "{out}");
    let p = d.join("shop");
    let (out, _) = soma(&p, &["skeleton", "app.cell", "Shop.refund", "--cascade"]);
    // PAY-04 is handled in a branch (`under "PAY-04"`), not refused; TooMuch has a detail
    assert!(!out.contains("require under \"PAY-04\"") && out.contains("require else TooMuch") && !out.contains("TooMuchorder"), "{out}");
}

#[test]
fn a_slot_only_listeners_write_is_counted_as_a_copy() {
    let p = project("copy");
    // `seen` of Late is written by the listener of `invoice_changed` and by what only it calls
    let (out, _) = soma(&p, &["check", "app.cell"]);
    assert!(out.contains("1 slot that copies what a listener hears"), "{out}");
    let (json, _) = soma(&p, &["check", "app.cell", "--json"]);
    assert!(json.contains("Late.seen — written only by listeners (invoice_changed, judge) of what Invoices.adjust, Invoices.validate emit"), "{json}");
    // a slot its own cell's entries write is no copy
    assert!(!json.contains("Invoices.done —") && !json.contains("Accounts.ice —"), "{json}");
}
