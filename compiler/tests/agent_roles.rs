//! RFC 0009 — the tools of an agent: a role, one door, a budget. With no
//! role the binary prints what it printed; in a role every output has one
//! shape — the verdict first, `next:` last — and what is outside the role
//! is refused.

use std::io::Write;
use std::process::{Command, Stdio};

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("soma_roles_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(d: &std::path::Path, args: &[&str], env: &[(&str, &str)], stdin: &str) -> (String, String, i32) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_soma"));
    c.args(args).current_dir(d).env("NO_COLOR", "1").env_remove("SOMA_ROLE").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (k, v) in env { c.env(k, v); }
    let mut child = c.spawn().expect("failed to run soma");
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let o = child.wait_with_output().unwrap();
    (String::from_utf8_lossy(&o.stdout).to_string(), String::from_utf8_lossy(&o.stderr).to_string(), o.status.code().unwrap_or(-1))
}

fn soma(d: &std::path::Path, args: &[&str]) -> (String, i32) {
    let (out, err, code) = run(d, args, &[], "");
    // (the journal says once that it exists: not what these tests read)
    let err: String = err.lines().filter(|l| !l.starts_with("journal: ")).map(|l| format!("{l}\n")).collect();
    (format!("{out}{err}"), code)
}

/// The project `soma init --law` writes: two laws, two skeletons, their flesh, a test under each rule.
fn shop(name: &str) -> std::path::PathBuf {
    let d = dir(name);
    let (out, code) = soma(&d, &["init", "--law", "shop"]);
    assert_eq!(code, 0, "{out}");
    d.join("shop")
}

/// The same, with the body of `Desk.close` taken out: one hole.
fn shop_with_a_hole(name: &str) -> std::path::PathBuf {
    let p = shop(name);
    let flesh = std::fs::read_to_string(p.join("lib/shop.cell")).unwrap();
    let body = "    on close(o) {\n        transition(o, \"closed\")\n        return \"closed\"\n    }\n";
    assert!(flesh.contains(body));
    std::fs::write(p.join("lib/shop.cell"), flesh.replace(body, "")).unwrap();
    p
}

// ── step 1: the contract every command keeps ──

#[test]
fn with_no_role_a_command_prints_what_it_printed_and_the_program_is_found() {
    let p = shop("norole");
    let (named, code) = soma(&p, &["check", "app.cell"]);
    assert_eq!(code, 0, "{named}");
    // no file: the entry of soma.toml — from the project, and from a folder under it
    let (found, code) = soma(&p, &["check"]);
    assert_eq!((found.as_str(), code), (named.as_str(), 0));
    let (under, _) = soma(&p.join("lib"), &["check"]);
    assert!(under.contains("All checks passed"), "{under}");
    // …and nothing of a role: the verdict is still the last line, there is no `next:`
    assert!(named.lines().last().unwrap().starts_with("conforms to its frames") && !named.contains("next:"), "{named}");
    let (out, _) = soma(&p, &["law", "PAY-01", "--no-run"]);
    assert!(out.contains("\"PAY-01\"") && out.contains("Nothing is refunded on a closed order"), "{out}");
    let (out, _) = soma(&p, &["next", "--json"]);
    assert!(out.contains("\"schema\": \"soma.next/1\""), "the schema a script reads does not move: {out}");
}

#[test]
fn in_a_role_the_verdict_is_first_and_the_next_command_last() {
    let p = shop("shape");
    let (out, code) = soma(&p, &["--role", "chair", "check"]);
    assert_eq!(code, 0, "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "[chair] check: 0 errors, 0 warnings, 0 holes", "{out}");
    assert!(lines[0].chars().count() <= 120);
    assert!(lines[lines.len() - 2].starts_with("not judged: 1 rule in a sentence"), "{out}");
    assert_eq!(*lines.last().unwrap(), "next: soma --role chair test", "the role given on the line is repeated: {out}");
    // a folder is the program of its project
    let (dot, _) = soma(&p, &["--role", "chair", "check", "."]);
    assert_eq!(dot, out);
    // the same input, the same output, to the byte
    for cmd in [vec!["--role", "chair", "check"], vec!["--role", "squelette", "verify"], vec!["--role", "chair", "test"], vec!["--role", "squelette", "law"], vec!["--role", "squelette", "skeleton"]] {
        let (a, _) = soma(&p, &cmd);
        let (b, _) = soma(&p, &cmd);
        assert_eq!(a, b, "{cmd:?}");
        assert!(a.lines().next().unwrap().starts_with('[') && a.lines().last().unwrap().starts_with("next: "), "{cmd:?}: {a}");
    }
    // the role from the environment, and from the project: `next:` does not repeat an option nobody typed
    let (out, _, _) = run(&p, &["check"], &[("SOMA_ROLE", "chair")], "");
    assert!(out.starts_with("[chair] check:") && out.trim_end().ends_with("next: soma test"), "{out}");
    std::fs::create_dir_all(p.join(".soma")).unwrap();
    std::fs::write(p.join(".soma/role"), "squelette\n").unwrap();
    let (out, _) = soma(&p, &["verify"]);
    assert!(out.starts_with("[squelette] verify: VERIFY OK"), "{out}");
    // the option comes first
    let (out, _) = soma(&p, &["--role", "chair", "check"]);
    assert!(out.starts_with("[chair]"), "{out}");
    // tests: the failures whole, the passes counted
    let (out, _) = soma(&p, &["--role", "chair", "test"]);
    assert!(out.contains("[chair] test: 11 assertions: 11 passed, 0 failed") && out.contains("11 passed, not printed — soma --role chair test --passed") && !out.contains("PASS"), "{out}");
    // an unknown role
    let (out, code) = soma(&p, &["--role", "boss", "check"]);
    assert!(code == 2 && out.contains("no role `boss`"), "{out}");
}

#[test]
fn an_output_past_its_budget_says_what_it_cut_and_the_command_that_gives_it() {
    let p = shop("budget");
    let (out, code) = soma(&p, &["--role", "squelette", "skeleton", "Shop.refund", "--budget", "60"]);
    assert_eq!(code, 0, "{out}");
    let cut = out.lines().find(|l| l.starts_with("cut: ")).expect(&out);
    assert!(cut.contains(" more lines — soma --role squelette skeleton Shop.refund --full"), "{out}");
    assert!(out.len() < 1200, "the budget holds: {} bytes", out.len());
    // `--full` lifts it; the budget of a project is in soma.toml
    let (full, _) = soma(&p, &["--role", "squelette", "skeleton", "Shop.refund", "--full"]);
    assert!(!full.contains("cut: ") && full.len() > out.len(), "{full}");
    let toml = std::fs::read_to_string(p.join("soma.toml")).unwrap();
    assert!(toml.contains("[agent]\n"), "{toml}");
    std::fs::write(p.join("soma.toml"), toml.replace("[agent]\n", "[agent]\nbudget = { brief = 60 }\njournal = false\n")).unwrap();
    let _ = std::fs::remove_file(p.join(".soma/journal.jsonl"));
    let (out, _) = soma(&p, &["--role", "squelette", "skeleton", "Shop.refund"]);
    assert!(out.contains("cut: "), "{out}");
    assert!(!p.join(".soma/journal.jsonl").exists(), "journal = false");
    // `--json`: the same, in one envelope; a field with nothing in it is there and empty
    let (out, _) = soma(&p, &["--role", "chair", "check", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out[out.find('{').unwrap()..]).expect(&out);
    assert_eq!(v["schema"], "soma.check/2");
    assert_eq!(v["role"], "chair");
    assert_eq!(v["exit"], 0);
    assert_eq!(v["cut"], serde_json::json!([]));
    assert_eq!(v["next"]["command"], "soma --role chair test");
    assert_eq!(v["next"]["stop"], false);
    assert!(v["verdict"].as_str().unwrap().starts_with("0 errors"), "{out}");
}

// ── step 2: the measure ──

#[test]
fn the_journal_keeps_what_was_run_and_doctor_usage_reads_it() {
    let p = shop_with_a_hole("journal");
    let (_, err, _) = run(&p, &["--role", "chair", "next"], &[], "");
    assert!(err.contains("journal: .soma/journal.jsonl — local, no program content"), "the first write says so: {err}");
    let (_, err, _) = run(&p, &["--role", "chair", "skeleton", "Desk.close"], &[], "");
    assert!(!err.contains("journal:"), "once: {err}");
    soma(&p, &["--role", "chair", "law", "PAY-01"]);
    run(&p, &["--role", "chair", "fill", "Desk.close"], &[], "transition(o, \"closed\")\nreturn \"closed\"\n");
    soma(&p, &["--role", "chair", "check"]);
    let text = std::fs::read_to_string(p.join(".soma/journal.jsonl")).unwrap();
    let lines: Vec<serde_json::Value> = text.lines().map(|l| serde_json::from_str(l).expect(l)).collect();
    let brief = lines.iter().find(|l| l["command"] == "skeleton").expect(&text);
    assert_eq!(brief["role"], "chair");
    assert_eq!(brief["exit"], 0);
    assert_eq!(brief["target"], "signal");
    assert!(brief["tokens"].as_u64().unwrap() > 50 && brief["cut"] == false, "{brief}");
    // no content of the program: no name of a cell, no path
    assert!(!text.contains("Desk") && !text.contains("refund") && !text.contains(&p.display().to_string()), "{text}");
    let (out, code) = soma(&p, &["doctor", "--usage"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("these numbers describe the use, not the quality of the program"), "{out}");
    for report in ["never called:    docs, test", "refused:         1 (law)", "per hole filled: ", "(1 hole)", "outputs cut:     0", "diagnostics:"] { assert!(out.contains(report), "no `{report}` in {out}"); }
    let (out, _) = soma(&p, &["doctor", "--usage", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out[out.find('{').unwrap()..]).expect(&out);
    assert_eq!(v["roles"]["chair"]["holes_filled"], 1, "{out}");
}

// ── step 3: the folded names ──

#[test]
fn a_new_name_gives_what_the_old_one_gave() {
    let p = shop_with_a_hole("folded");
    let same = |new: &[&str], old: &[&str]| {
        let (a, ca) = soma(&p, new);
        let (b, cb) = soma(&p, old);
        assert_eq!((a.as_str(), ca), (b.as_str(), cb), "{new:?} is not {old:?}");
        assert!(!a.trim().is_empty(), "{new:?} printed nothing");
    };
    same(&["next", "--list"], &["holes", "app.cell"]);
    same(&["check", "--unstated"], &["doctor", "--program", "app.cell"]);
    same(&["docs", "E0138"], &["explain", "E0138"]);
    let sorted = |args: &[&str]| { let (o, _) = soma(&p, args); let mut l: Vec<String> = o.lines().map(|x| x.to_string()).collect(); l.sort(); l };
    assert_eq!(sorted(&["docs", "properties"]), sorted(&["props"]));
    same(&["module"], &["law", ".", "--modules"]);
    same(&["module", "--graph"], &["law", "app.cell", "--graph"]);
    same(&["module", "Orders", "--frontier"], &["skeleton", "app.cell", "--frontier", "Orders"]);
    same(&["module", "Payments"], &["module", "app.cell", "Payments"]);
    same(&["skeleton", "Shop.refund", "--refs"], &["refs", "app.cell", "Shop.refund"]);
    same(&["refute", "--monitor", "PAY-03"], &["monitor", "app.cell", "PAY-03"]);
    same(&["check", "--module", "Orders"], &["check", "app.cell", "--law", "lois/orders.law"]);
    let (one, code) = soma(&p, &["docs", "builtins", "to_json"]);
    assert!(code == 0 && one.lines().count() <= 2 && one.contains("to_json("), "{one}");
    // an old name still runs; in a role it runs under the command it is folded into
    let (out, code) = soma(&p, &["--role", "chair", "holes"]);
    assert!(code == 0 && out.starts_with("[chair] next: 1 hole in 1 cell") && out.contains("1. Desk.close"), "{out}");
    let (out, _) = soma(&p, &["help", "--all"]);
    assert!(out.contains("holes      soma next --list") && out.contains("Operations (a person, a script, the harness): run, serve"), "{out}");
    // a word, and where the documentation speaks of it
    let (out, code) = soma(&p, &["docs", "--find", "held"]);
    assert!(code == 0 && out.contains("soma docs skeleton") && out.contains("§ "), "{out}");
}

// ── step 4: the roles ──

#[test]
fn a_role_sees_its_commands_and_is_refused_the_others() {
    let p = shop("refused");
    let (out, code) = soma(&p, &["--role", "chair", "law", "--lock"]);
    assert_eq!(code, 2, "{out}");
    assert!(out.starts_with("[chair] refused: law --lock is the owner's gesture, not role \"chair\" — stop and ask") && out.trim_end().ends_with("next: soma --role chair next"), "{out}");
    for gesture in [vec!["skeleton", "--freeze"], vec!["skeleton", "--amend"], vec!["fingerprint"], vec!["verify", "--attest", "x.json"]] {
        for role in ["loi", "squelette", "chair", "relecteur", "refutateur"] {
            let (out, code) = soma(&p, &[&["--role", role], gesture.as_slice()].concat());
            assert!(code == 2 && out.contains("refused"), "{role} {gesture:?}: {out}");
        }
    }
    // a command of another role, an operation, a folded name of another role
    let (out, code) = soma(&p, &["--role", "chair", "verify"]);
    assert!(code == 2 && out.contains("verify is outside role \"chair\" (it is of squelette) — your commands: next, docs, skeleton, fill, check, test"), "{out}");
    let (out, code) = soma(&p, &["--role", "chair", "serve", "app.cell"]);
    assert!(code == 2 && out.contains("is run by a person or a script"), "{out}");
    let (out, code) = soma(&p, &["--role", "chair", "attack", "PAY-03"]);
    assert!(code == 2 && out.contains("attack is outside role \"chair\" (it is of refutateur)"), "{out}");
    // the lock was not touched
    assert!(soma(&p, &["check"]).1 == 0);
    // help: the role's commands and no other
    let (out, _) = soma(&p, &["--role", "chair", "--help"]);
    assert_eq!(out.lines().filter(|l| l.starts_with("  soma ")).count(), 6, "{out}");
    assert!(out.contains("other commands: outside your role; `soma help --all` names them.") && !out.contains("verify"), "{out}");
    let (out, _) = soma(&p, &["--help"]);
    assert!(out.contains("For an agent: eleven commands, one question each") && out.contains("--role relecteur"), "{out}");
    // with no role nothing is refused
    assert_eq!(soma(&p, &["fingerprint"]).1, 0);
}

fn rpc(p: &std::path::Path, role: Option<&str>, messages: &[&str]) -> Vec<serde_json::Value> {
    let mut args: Vec<&str> = role.map(|r| vec!["--role", r]).unwrap_or_default();
    args.push("mcp");
    let (out, _, _) = run(p, &args, &[], &(messages.join("\n") + "\n"));
    out.lines().map(|l| serde_json::from_str(l).expect(l)).collect()
}

#[test]
fn the_mcp_server_exposes_the_tools_of_the_role_and_answers_their_json() {
    let p = shop("mcp");
    let a = rpc(&p, Some("chair"), &[r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#, r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"soma_check","arguments":{"args":[]}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"soma_law","arguments":{"args":["--lock"]}}}"#]);
    assert_eq!(a.len(), 4, "a notification gets no answer: {a:?}");
    assert_eq!(a[0]["result"]["serverInfo"]["name"], "soma");
    let names: Vec<&str> = a[1]["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["soma_next", "soma_docs", "soma_skeleton", "soma_check", "soma_test", "soma_fill"]);
    let answer: serde_json::Value = serde_json::from_str(a[2]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(answer["schema"], "soma.check/2");
    assert_eq!(answer["role"], "chair");
    assert_eq!(a[3]["result"]["isError"], true, "{}", a[3]);
    // no role: the eleven
    let all = rpc(&p, None, &[r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#]);
    assert_eq!(all[0]["result"]["tools"].as_array().unwrap().len(), 11);
}

fn hook(p: &std::path::Path, role: &str, file: &str) -> (String, i32) {
    let input = serde_json::json!({"cwd": p.display().to_string(), "tool_input": {"file_path": file}}).to_string();
    let (out, err, code) = run(p, &["hook"], &[("SOMA_ROLE", role)], &input);
    (format!("{out}{err}"), code)
}

#[test]
fn the_hook_says_an_edit_outside_the_role_and_undoes_nothing() {
    let p = shop("hook");
    let (out, code) = soma(&p, &["init", "--agent", "--role", "chair"]);
    assert!(code == 0 && out.contains(".soma/role") && std::fs::read_to_string(p.join(".soma/role")).unwrap().trim() == "chair", "{out}");
    assert!(std::fs::read_to_string(p.join(".gitignore")).unwrap().contains(".soma/"), ".soma/ stays out of the repository");
    // a law, a lock
    let law = std::fs::read_to_string(p.join("lois/orders.law")).unwrap();
    let (out, code) = hook(&p, "chair", "lois/orders.law");
    assert!(code == 2 && out.contains("[chair] `lois/orders.law` was edited: the laws and the locks are the owner's") && out.contains("Two ways out: undo the change, or stop"), "{out}");
    assert_eq!(law, std::fs::read_to_string(p.join("lois/orders.law")).unwrap(), "the hook undoes nothing");
    // a body: fine. The skeleton, in the same file or not: said
    std::fs::write(p.join("lib/shop.cell"), std::fs::read_to_string(p.join("lib/shop.cell")).unwrap().replace("return \"closed\"", "return \"closed\"  ")).unwrap();
    let (out, code) = hook(&p, "chair", "lib/shop.cell");
    assert_eq!(code, 0, "{out}");
    std::fs::write(p.join("app.cell"), std::fs::read_to_string(p.join("app.cell")).unwrap().replace("            writes taken\n", "            writes taken, back\n")).unwrap();
    let (out, code) = hook(&p, "chair", "app.cell");
    assert!(code == 2 && out.contains("the skeleton changed (`Shop.capture`): the structure is the architect's"), "{out}");
    // a reader writes in reviews/ only; a file that is not of Soma is nobody's business
    let (out, code) = hook(&p, "relecteur", "lib/shop.cell");
    assert!(code == 2 && out.contains("this role writes in reviews/ and refutations/ only"), "{out}");
    assert_eq!(hook(&p, "relecteur", "notes.md"), (String::new(), 0));
    assert_eq!(hook(&p, "chair", "README.md"), (String::new(), 0));
}

// ── step 5: `next` by role, and the stop ──

#[test]
fn next_gives_one_thing_by_role_or_the_stop_and_who_it_waits_for() {
    // nothing left: complete, exit 0
    let p = shop("stop");
    let (out, code) = soma(&p, &["--role", "chair", "next"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.starts_with("[chair] next: complete — ") && out.trim_end().ends_with("next: stop — nothing to do"), "{out}");
    let (out, _) = soma(&p, &["--role", "chair", "next", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out[out.find('{').unwrap()..]).expect(&out);
    assert_eq!((v["schema"].as_str(), v["role"].as_str(), v["stop"].as_bool(), v["next"]["stop"].as_bool()), (Some("soma.next/2"), Some("chair"), Some(true), Some(true)), "{out}");
    for field in ["kind", "target", "reason", "command", "then", "for", "open_questions", "waits_for", "reading"] { assert!(v.get(field).is_some(), "no `{field}`: {out}"); }
    // a hole: the body first (a test fails while it has none — a hole is not a defect), with what there is to read
    let p = shop_with_a_hole("hole");
    let (out, code) = soma(&p, &["--role", "chair", "next"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.starts_with("[chair] next: fill Desk.close — ") && out.contains("  reading: 1 brief, ~") && out.trim_end().ends_with("next: soma --role chair skeleton Desk.close"), "{out}");
    // in a role `check` is green on a program that is right and incomplete
    assert_eq!(soma(&p, &["--role", "chair", "check"]).1, 0);
    // the installation is not an agent's task: one line, never the thing to do
    std::fs::remove_file(p.join("AGENTS.md")).unwrap();
    let (plain, _) = soma(&p, &["next"]);
    assert!(plain.starts_with("doctor  agent-block"), "with no role, as before: {plain}");
    let (out, _) = soma(&p, &["--role", "chair", "next"]);
    assert!(out.starts_with("[chair] next: fill Desk.close") && out.contains("  setup: 1 gap — the owner runs soma init --agent"), "{out}");
    // the brief, then the body
    let (out, _) = soma(&p, &["--role", "chair", "skeleton", "Desk.close"]);
    assert!(out.starts_with("[chair] skeleton: the brief of Desk.close — a hole, 1 rule of the law on it") && out.contains("law \"ORD-01\" An order is closed once (Terms of sale, §6)") && out.trim_end().ends_with("next: soma --role chair fill Desk.close"), "the brief carries the sentence and its source: {out}");
    // a body that is refused is not kept, and says so; the program stays what it was
    let before = std::fs::read_to_string(p.join("lib/shop.cell")).unwrap();
    let (out, _, code) = run(&p, &["--role", "chair", "fill", "Desk.close"], &[], "nowhere.set(o, 1)\nreturn \"closed\"\n");
    assert!(code == 1 && out.contains("nothing was written") && out.trim_end().ends_with("next: soma --role chair skeleton Desk.close"), "{out}");
    assert_eq!(before, std::fs::read_to_string(p.join("lib/shop.cell")).unwrap());
    // the body that holds
    let (out, _, code) = run(&p, &["--role", "chair", "fill", "Desk.close"], &[], "transition(o, \"closed\")\nreturn \"closed\"\n");
    assert!(code == 0 && out.starts_with("[chair] fill: ") && out.trim_end().ends_with("next: soma --role chair check"), "{out}");
    let (out, _) = soma(&p, &["--role", "chair", "check"]);
    assert!(out.starts_with("[chair] check: 0 errors in Desk.close — 0 errors elsewhere"), "after a fill, that signal: {out}");
    // a body that goes outside its frame, twice: the frame is not this role's to widen
    let p = shop("frame");
    let flesh = std::fs::read_to_string(p.join("lib/shop.cell")).unwrap();
    let body = "    on refundable(o) { return (taken.get(o) ?? 0) - (back.get(o) ?? 0) }\n";
    assert!(flesh.contains(body));
    std::fs::write(p.join("lib/shop.cell"), flesh.replace(body, "")).unwrap();
    for _ in 0..2 {
        let (out, _, code) = run(&p, &["--role", "chair", "fill", "Shop.refundable"], &[], "journal.delete(o)\nreturn 0\n");
        assert!(code == 1 && out.contains("frame"), "{out}");
    }
    let (out, code) = soma(&p, &["--role", "chair", "next"]);
    assert_eq!(code, 3, "{out}");
    assert!(out.starts_with("[chair] next: stop — nothing for role chair on Shop.refundable") && out.contains("waits for the architect: the frame of Shop.refundable does not allow what its body needs") && out.contains("next: stop — report the line above, then wait"), "{out}");
    // the skeleton is someone else's layer: frozen or to freeze, never a body
    let p = shop_with_a_hole("architect");
    let (out, code) = soma(&p, &["--role", "squelette", "next"]);
    assert!(code == 3 && out.contains("stop — nothing for role squelette") && out.contains("waits for the owner: the skeleton checks and verifies — it is to be frozen"), "{out}");
    // the law: a defect first; none, and a lock that holds them: nothing to do
    let (out, code) = soma(&p, &["--role", "loi", "next"]);
    assert!(code == 0 && out.contains("the laws have no defect and law.lock holds them"), "{out}");
    std::fs::write(p.join("lois/payments.law"), std::fs::read_to_string(p.join("lois/payments.law")).unwrap().replace("uses Orders", "uses Orders\nuses Ledger")).unwrap();
    let (out, code) = soma(&p, &["--role", "loi", "next"]);
    assert!(code == 1 && out.contains("[loi] next: laws lois/payments.law") && out.trim_end().ends_with("next: soma --role loi module"), "{out}");
}

// ── step 6: the page of a role; what an agent is handed ──

#[test]
fn the_page_of_each_role_holds_its_budget_and_the_skill_two_kilobytes() {
    let p = shop("pages");
    for role in ["loi", "squelette", "chair", "relecteur", "refutateur"] {
        let (out, code) = soma(&p, &["--role", role, "docs"]);
        assert_eq!(code, 0, "{out}");
        assert!(out.len() / 4 <= 1500, "{role}: {} tokens", out.len() / 4);
        for part in [format!("# Role \"{role}\""), "You do not touch".to_string(), "## The loop".to_string(), "## When you stop".to_string(), "docs --find <word>".to_string(), "## Five faults of this role".to_string()] { assert!(out.contains(&part), "{role}: no `{part}`"); }
        assert!(out.trim_end().ends_with(&format!("next: soma --role {role} next")), "{out}");
        // what the agent of a project is handed ahead: 2 KB
        let d = dir(&format!("handed_{role}"));
        std::fs::write(d.join("soma.toml"), "[package]\nname = \"x\"\n").unwrap();
        let (out, code) = soma(&d, &["init", "--agent", "--role", role]);
        assert_eq!(code, 0, "{out}");
        let skill = std::fs::read_to_string(d.join(".claude/skills/soma/SKILL.md")).unwrap();
        let block = std::fs::read_to_string(d.join("AGENTS.md")).unwrap();
        assert!(skill.len() <= 2048 && block.len() <= 2048, "{role}: skill {} bytes, block {} bytes", skill.len(), block.len());
        assert!(block.contains(&format!("you work in role \"{role}\"")) && block.contains("One instruction: run `soma next`"), "{block}");
        // …and the doctor finds them current
        let (out, code) = soma(&d, &["doctor"]);
        assert!(code == 0 || !out.contains("agent-block"), "{out}");
    }
    // with no role: the block names the five roles and how to take one
    let block = std::fs::read_to_string(p.join("AGENTS.md")).unwrap();
    assert!(block.contains("--role") && block.contains("relecteur"), "{block}");
    // a topic stays a topic, under a budget that says what it left out
    let (out, _) = soma(&p, &["--role", "chair", "docs", "skeleton"]);
    assert!(out.starts_with("[chair] docs: ") && out.contains("cut: ") && out.contains("--full"), "{out}");
}

// ── step 7: `soma review` ──

#[test]
fn review_gives_the_page_of_a_rule_keeps_a_verdict_and_a_change_of_skeleton_makes_it_stale() {
    let p = shop("review");
    let (out, code) = soma(&p, &["review", "PAY-01"]);
    assert_eq!(code, 0, "{out}");
    for part in ["the rule \"PAY-01\" of the law Payments — never reviewed", "source: Terms of sale, §4", "its pieces — judge each (1):", "its form: requires RefundOf(o, n): not closed(o)",
        "the law: closed(Order): Bool — The order is closed", "the program, in Desk: maps closed(o) = get_status(o) == \"closed\"", "the signals that owe it (1)", "Shop.refund(o: Order, n: Cents, reason: String) -> Cents",
        "// Gives `n` cents back on order `o`"] { assert!(out.contains(part), "no `{part}` in {out}"); }
    assert!(!out.contains("back.set("), "never a body: {out}");
    // a gap is a claim: it names the piece, the signal, the words and a case
    let (out, code) = soma(&p, &["review", "PAY-04", "--verdict", "gap", "--because", "the reason is not kept", "--piece", "1", "--signal", "Shop.refund", "--quote", "writes back, journal"]);
    assert!(code != 0 && out.contains("is not kept — it lacks:") && out.contains("`--case \"…\"`: a concrete case") && !p.join("reviews").exists(), "{out}");
    let (out, code) = soma(&p, &["review", "PAY-04", "--verdict", "gap", "--because", "the reason is not kept", "--piece", "1", "--signal", "Shop.refund", "--quote", "writes back, journal", "--case", "a refund with an empty reason is written"]);
    assert!(code == 0 && out.contains("\"PAY-04\" reviewed gap for the skeleton") && p.join("reviews/PAY-04.jsonl").exists(), "{out}");
    let (out, _) = soma(&p, &["review", "PAY-01", "--verdict", "faithful", "--because", "the guard is derived; the sentence says no more"]);
    assert!(out.contains("reviewed faithful"), "{out}");
    let (out, code) = soma(&p, &["review", "PAY-02", "--verdict", "fine", "--because", "x"]);
    assert!(code != 0 && out.contains("a verdict is one of faithful, gap, doubtful, law-defect"), "{out}");
    // the accounts; `check` in a role reports them, and `law` says what a reader said
    let (out, _) = soma(&p, &["review"]);
    assert!(out.starts_with("5 rules — 1 reviewed faithful, 1 gap, 0 doubtful, 0 law-defect, 0 stale, 3 never reviewed") && out.contains("never reviewed (3): \"ORD-01\", \"PAY-02\", \"PAY-03\""), "{out}");
    let (out, _) = soma(&p, &["--role", "chair", "check"]);
    assert!(out.contains("fidelity: 1 reviewed faithful, 1 gap, 0 doubtful, 0 law-defect, 0 stale, 3 never reviewed"), "{out}");
    let (out, _) = soma(&p, &["law", "PAY-01", "--no-run"]);
    assert!(out.contains("reviewed faithful"), "{out}");
    // the reader's queue: the next rule with no verdict, in the order of the law
    let (out, code) = soma(&p, &["--role", "relecteur", "next"]);
    assert!(code == 0 && out.starts_with("[relecteur] next: review \"ORD-01\" — 3 of 5 rules have no verdict") && out.trim_end().ends_with("next: soma --role relecteur review \"ORD-01\""), "{out}");
    // a body changes: the verdicts stand. The skeleton changes: they are stale.
    std::fs::write(p.join("lib/shop.cell"), std::fs::read_to_string(p.join("lib/shop.cell")).unwrap().replace("return \"closed\"", "return \"closed\"  ")).unwrap();
    assert!(soma(&p, &["review"]).0.contains("1 reviewed faithful, 1 gap"));
    std::fs::write(p.join("app.cell"), std::fs::read_to_string(p.join("app.cell")).unwrap().replace("        // What is left to refund on order `o`.", "        // What is left to refund on order `o`.\n        // (in cents)").replace("            reads taken, back\n", "            reads back, taken\n            ensures result >= 0 - 1\n")).unwrap();
    let (out, _) = soma(&p, &["review"]);
    assert!(out.contains("0 reviewed faithful, 0 gap, 0 doubtful, 0 law-defect, 2 stale, 3 never reviewed") && out.contains("stale   \"PAY-01\" — was faithful for another skeleton"), "{out}");
    let (out, _) = soma(&p, &["law", "PAY-01", "--no-run"]);
    assert!(out.contains("reviewed: stale"), "{out}");
    let (out, _) = soma(&p, &["--role", "relecteur", "next"]);
    assert!(out.contains("5 of 5 rules have no verdict"), "{out}");
    // an unknown rule: the closest, not the list
    let (out, code) = soma(&p, &["review", "PAY-9"]);
    assert!(code != 0 && out.contains("no rule \"PAY-9\"") && out.contains("the closest: \"PAY-01\", \"PAY-02\", \"PAY-03\""), "{out}");
}

// ── what the reading commands show, one depth at a time ──

#[test]
fn a_cell_is_one_line_a_signal_and_an_unknown_target_gets_the_closest_three() {
    let p = shop_with_a_hole("depths");
    // a cell: its memory, then each signal with what it realizes and the first sentence of its comment
    let (out, code) = soma(&p, &["--role", "squelette", "skeleton", "Shop"]);
    assert_eq!(code, 0, "{out}");
    let at = out.lines().position(|l| l.contains("signal  refund(")).expect(&out);
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines[at].contains("realizes Refund, RefundOf(o, n)") && lines[at + 1].trim() == "Gives `n` cents back on order `o`, for `reason`.", "{out}");
    assert!(!out.contains("Returns what is refunded"), "the first sentence only: {out}");
    assert!(out.contains("  memory  taken: Map<Order, Cents>"), "{out}");
    // the dictionary: its count with no module, its entries for one
    let (out, _) = soma(&p, &["--role", "squelette", "law", "--map"]);
    assert!(out.starts_with("[squelette] law: the dictionary — 3 states, 3 actions; 0 states with no `maps`") && out.contains("--map --module <Law>"), "{out}");
    let (out, _) = soma(&p, &["--role", "squelette", "law", "--map", "--module", "Orders"]);
    assert!(out.contains("closed") && out.contains("Desk") && !out.contains("captured"), "{out}");
    // the queue: the lowest module first
    let flesh = std::fs::read_to_string(p.join("lib/shop.cell")).unwrap();
    std::fs::write(p.join("lib/shop.cell"), flesh.replace("    on refundable(o) { return (taken.get(o) ?? 0) - (back.get(o) ?? 0) }\n", "")).unwrap();
    let (out, _) = soma(&p, &["--role", "chair", "next", "--list"]);
    let (orders, payments) = (out.find("module Orders").expect(&out), out.find("module Payments").expect(&out));
    assert!(orders < payments && out[orders..payments].contains("Desk.close") && out[payments..].contains("Shop.refundable"), "{out}");
    // an unknown target: the closest three, never the list
    let (out, code) = soma(&p, &["--role", "squelette", "law", "PAY-9"]);
    assert!(code == 2 && out.contains("no rule \"PAY-9\" — the closest: \"PAY-01\", \"PAY-02\", \"PAY-03\"") && !out.contains("ORD-01"), "{out}");
    let (out, code) = soma(&p, &["--role", "squelette", "skeleton", "Shop.refnd"]);
    assert!(code == 2 && out.contains("no signal `Shop.refnd` — the closest: Shop.refund"), "{out}");
    let (out, code) = soma(&p, &["--role", "squelette", "skeleton", "Shopp"]);
    assert!(code == 2 && out.contains("no cell `Shopp` — the closest: Shop"), "{out}");
    let (out, code) = soma(&p, &["--role", "squelette", "module", "Payment"]);
    assert!(code == 2 && out.contains("no law `Payment` — the closest: Payments"), "{out}");
}

#[test]
fn the_hook_names_the_signal_whose_frame_changed() {
    let p = shop("hook_names");
    soma(&p, &["init", "--agent", "--role", "chair"]);
    std::fs::write(p.join("app.cell"), std::fs::read_to_string(p.join("app.cell")).unwrap().replace("            writes taken\n", "            writes taken, back\n")).unwrap();
    let (out, code) = hook(&p, "chair", "app.cell");
    assert!(code == 2 && out.contains("the skeleton changed (`Shop.capture`)"), "{out}");
    // a slot
    let p = shop("hook_slot");
    soma(&p, &["init", "--agent", "--role", "chair"]);
    std::fs::write(p.join("app.cell"), std::fs::read_to_string(p.join("app.cell")).unwrap().replace("        journal: Map<Order, Entry> [persistent]", "        journal: Map<Order, Entry> [persistent]\n        notes: Map<Order, String> [persistent]")).unwrap();
    let (out, code) = hook(&p, "chair", "app.cell");
    assert!(code == 2 && out.contains("the memory of `Shop`"), "{out}");
}

#[test]
fn describe_builtins_is_docs_in_a_role_and_mcp_help_prints_help() {
    let p = shop("builtins");
    let (out, code) = soma(&p, &["--role", "chair", "describe", "--builtins", "--json"]);
    assert!(code == 0 && out.contains("to_json"), "describe --builtins is `docs builtins`, a command of every role: {out}");
    let (out, code) = soma(&p, &["--role", "chair", "describe", "--builtins"]);
    assert!(code == 0 && out.contains("to_json("), "{out}");
    // `--help` of the MCP server prints its help and waits for nothing
    let (out, err, code) = run(&p, &["mcp", "--help"], &[], "");
    assert!(code == 0 && format!("{out}{err}").contains("soma mcp"), "{out}{err}");
}

#[test]
fn the_role_that_writes_bodies_is_never_handed_the_structure() {
    // a skeleton that does not state what it should
    let p = shop("structure");
    let app = std::fs::read_to_string(p.join("app.cell")).unwrap();
    std::fs::write(p.join("app.cell"), app.replace("        // Takes `n` cents on order `o`. Returns what is captured so far.\n", "")).unwrap();
    let (plain, _) = soma(&p, &["next"]);
    assert!(plain.starts_with("skeleton "), "the fixture: what the skeleton does not state comes first with no role: {plain}");
    // no hole: it waits for the architect, and the role that writes bodies stops
    let (out, code) = soma(&p, &["--role", "chair", "next"]);
    assert!(code == 3 && out.contains("waits for the architect") && !out.contains("--freeze"), "{out}");
    // one hole: the hole
    let flesh = std::fs::read_to_string(p.join("lib/shop.cell")).unwrap();
    std::fs::write(p.join("lib/shop.cell"), flesh.replace("    on close(o) {\n        transition(o, \"closed\")\n        return \"closed\"\n    }\n", "")).unwrap();
    let (out, code) = soma(&p, &["--role", "chair", "next"]);
    assert!(code == 0 && out.starts_with("[chair] next: fill Desk.close"), "{out}");
}
