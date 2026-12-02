//! `soma test` — run the assertions declared in `cell test` blocks.
//!
//! Test isolation: every memory slot of every cell is rebound to a fresh
//! in-memory backend (`MemoryBackend`) before any assertion runs — see
//! the slot-binding loop in `cmd_test`. Persistent storage configured on
//! the slots (`[persistent]`, providers, .soma_data) is never read or
//! written, so every `soma test` run starts from a clean slate and
//! leaves no state behind for the next run.
//!
//! Assertion forms:
//!   assert expr            — passes when expr is true
//!   assert_fails expr      — passes when evaluating expr produces a
//!                            runtime error (pin negative paths, e.g.
//!                            invalid state transitions MUST fail)
//!   property "n" forall …  — randomized property over an Int range

use std::path::PathBuf;
use std::process;

/// print now (text mode) or keep for the JSON report
macro_rules! say {
    ($buf:expr, $json:expr, $($arg:tt)*) => {{
        let line = format!($($arg)*);
        if !$json { println!("{}", line); }
        $buf.push(line);
    }};
}

use crate::ast;
use crate::interpreter;
use crate::registry::Registry;
use crate::runtime;
use super::{read_source, lex_with_location, parse_with_location, resolve_imports, load_meta_cells_from_program};

pub fn cmd_test(path: &PathBuf, json: bool, registry: &mut Registry) {
    crate::interpreter::set_edition_beside(path);
    crate::interpreter::IN_TEST.store(true, std::sync::atomic::Ordering::Relaxed);
    // `--json` schema, every outcome (load failure, check failure, no test
    // cell, a run): {"file", "total", "passed" (a COUNT), "failed", "ok"
    // (Bool), "results", and "error" / "errors" / "check_errors" when it
    // did not run}
    super::TEST_MODE.store(true, std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut f) = super::TEST_FILE.lock() { *f = path.display().to_string(); }
    // every line the runner would print, kept for --json
    let mut out_lines: Vec<String> = Vec::new();
    let source = read_source(path);
    let file_str = path.display().to_string();
    let tokens = lex_with_location(&source, Some(&file_str));
    let mut program = parse_with_location(tokens, Some(&source), Some(&file_str));
    resolve_imports(&mut program, path);
    load_meta_cells_from_program(&program, registry, path);

    // Tests of a program that fails `soma check` mislead: a duplicate handler
    // or a non-exhaustive match used to run anyway ("last definition wins").
    {
        let mut chk = crate::checker::Checker::new(registry);
        chk.source = Some((file_str.clone(), source.clone()));
        chk.check(&program);
        if chk.has_errors() {
            eprintln!("{} fails `soma check` — fix these before running its tests:", path.display());
            // whole error blocks only: a warning's `-->` / caret lines used
            // to be printed without the warning itself
            let mut lines: Vec<String> = Vec::new();
            let mut in_error = false;
            for l in chk.report().lines() {
                if l.starts_with("error") { in_error = true; }
                else if l.starts_with("warning") || l.starts_with("advisory") || l.starts_with("✓") || l.starts_with("✗") || l.starts_with("note") { in_error = false; }
                if in_error { lines.push(l.to_string()); }
            }
            for line in &lines { eprintln!("  {}", line); }
            if json {
                // stdout stays machine-readable even when nothing ran
                let mut doc = super::test_json(&file_str, 0, 0, 0, false, serde_json::json!([]), Some("the program fails `soma check`"));
                doc["check_errors"] = serde_json::json!(lines.iter().filter(|l| l.starts_with("error")).collect::<Vec<_>>());
                println!("{}", serde_json::to_string_pretty(&doc).unwrap());
            }
            process::exit(1);
        }
    }

    let test_cells: Vec<&ast::CellDef> = program.cells.iter()
        .filter(|c| c.node.kind == ast::CellKind::Test)
        .map(|c| &c.node)
        // RFC 0008: `soma test --module` runs the tests of one module — the names it wants
        .filter(|c| std::env::var("SOMA_TEST_ONLY").map_or(true, |only| only.split(',').any(|n| n == c.name)))
        .collect();

    if test_cells.is_empty() {
        eprintln!("no test cells found (use `cell test MyTests {{ ... }}`)");
        if json {
            println!("{}", serde_json::to_string_pretty(&super::test_json(&file_str, 0, 0, 0, false, serde_json::json!([]), Some("no test cells found"))).unwrap());
        }
        process::exit(1);
    }

    // Assertions are reported with their exact source text and file:line —
    // spans count characters (the lexer walks a Vec<char>).
    let src_chars: Vec<char> = source.chars().collect();
    let text_of = |span: ast::Span, fallback: String| -> String {
        if span.end > span.start && span.end <= src_chars.len() {
            let raw: String = src_chars[span.start..span.end].iter().collect();
            // collapse whitespace OUTSIDE string literals only — an assertion
            // about padding must be echoed with its padding
            let mut out = String::new();
            let mut in_str = false;
            let mut prev_space = false;
            let mut chars = raw.chars().peekable();
            while let Some(c) = chars.next() {
                if in_str {
                    out.push(c);
                    if c == '\\' { if let Some(n) = chars.next() { out.push(n); } }
                    else if c == '"' { in_str = false; }
                    prev_space = false;
                } else if c == '"' {
                    in_str = true; out.push(c); prev_space = false;
                } else if c.is_whitespace() {
                    if !prev_space && !out.is_empty() { out.push(' '); }
                    prev_space = true;
                } else {
                    out.push(c); prev_space = false;
                }
            }
            out.trim_end().to_string()
        } else {
            fallback
        }
    };
    let line_of = |span: ast::Span| -> usize { interpreter::span_to_location(&source, span.start).0 };
    let file_name = path.file_name().and_then(|f| f.to_str()).unwrap_or("").to_string();
    // where a failure was raised, when not on the rule's own line: the
    // line, and the file when it is an imported one (a flesh in lib/)
    let raised_at = |sp: ast::Span, rule_line: usize| -> String {
        match interpreter::resolve_import_pos(sp.start) {
            Some((file, text, pos)) => format!(" (raised at {}:{})", file, interpreter::span_to_location(&text, pos).0),
            None => { let l = line_of(sp); if l == rule_line { String::new() } else { format!(" (raised at line {})", l) } }
        }
    };

    let mut interp = interpreter::Interpreter::new(&program);

    // Read agent config from soma.toml [agent] / [models.*], like `soma run`
    // — otherwise `mock = "..."` and per-cell models are inert under test.
    {
        let soma_toml = crate::project::manifest(path);
        if let Ok(content) = std::fs::read_to_string(&soma_toml) {
            if let Ok(manifest) = toml::from_str::<crate::pkg::manifest::Manifest>(&content) {
                interp.agent_config = Some(manifest.agent);
                interp.agent_models = manifest.models;
            }
        }
    }

    for cell in &program.cells {
        if matches!(cell.node.kind, ast::CellKind::Cell | ast::CellKind::Agent) {
            for section in &cell.node.sections {
                if let ast::Section::Memory(ref mem) = section.node {
                    let mut slots = std::collections::HashMap::new();
                    for slot in &mem.slots {
                        let backend: std::sync::Arc<dyn runtime::storage::StorageBackend> =
                            std::sync::Arc::new(runtime::storage::MemoryBackend::new());
                        slots.insert(slot.node.name.clone(), backend);
                    }
                    interp.set_storage(&cell.node.name, &slots);
                }
            }
        }
    }
    // State machines need their instance storage even when the cell has
    // no memory section (a kill switch with no slots is still a machine).
    interp.ensure_state_machine_storage();

    let mut total = 0;
    let mut passed = 0;
    let mut failed = 0;

    interp.test_auto_mock = true;

    // [native] handlers run natively under test too — otherwise an assertion
    // comparing a native handler with its interpreted twin compares the
    // interpreter with itself and proves nothing about the compiled code.
    let parallel_config = crate::codegen::native::ParallelConfig::default();
    match interpreter::native_ffi::compile_and_load_natives_with_config(&program, &parallel_config) {
        Ok(natives) => { interp.native_handlers = natives; interp.jit_handlers = interpreter::jit::compile_program(&program); }
        Err(e) => {
            // a green test run must not be the interpreter standing in for
            // native code that does not compile
            eprintln!("error: [native] handlers do not compile — the tests cannot vouch for them:");
            for line in e.lines().take(40) {
                eprintln!("  {}", line);
            }
            process::exit(1);
        }
    }

    for (cell_idx, test_cell) in test_cells.iter().enumerate() {
        say!(out_lines, json, "test {} ...", test_cell.name);
        interp.current_test_cell = Some(test_cell.name.clone());
        // `let` rules bind here; every later rule of the cell sees them
        let mut test_env: std::collections::HashMap<String, interpreter::Value> = std::collections::HashMap::new();
        // every test cell starts clean: fresh slots and state-machine
        // instances, no leftover mock or frozen clock from the cell before
        interp.mock_queue.clear();
        interp.approve_queue.clear();
        interp.handler_stubs.clear(); interp.handler_expects.clear();
        interp.frozen_now = None;
        // and an empty LLM trace / conversation (trace() carried over)
        interp.agent_trace.clear();
        interp.agent_conversation.clear();
        interp.agent_conversations.clear();
        // remember() memory and next_id counters are per test cell too
        interp.storage.retain(|k, _| !k.ends_with(".__agent_memory") && !k.ends_with(".__counters") && !k.ends_with(".__waits"));
        // …and the hordes the cell before started
        interpreter::horde::reset_for_test_cell();
        if cell_idx > 0 {
            for cell in &program.cells {
                if matches!(cell.node.kind, ast::CellKind::Cell | ast::CellKind::Agent) {
                    for section in &cell.node.sections {
                        if let ast::Section::Memory(ref mem) = section.node {
                            let mut slots = std::collections::HashMap::new();
                            for slot in &mem.slots {
                                let backend: std::sync::Arc<dyn runtime::storage::StorageBackend> =
                                    std::sync::Arc::new(runtime::storage::MemoryBackend::new());
                                slots.insert(slot.node.name.clone(), backend);
                            }
                            interp.set_storage(&cell.node.name, &slots);
                        }
                    }
                }
            }
            interp.reset_state_machine_storage();
        }

        for section in &test_cell.sections {
            if let ast::Section::Rules(ref rules) = section.node {
                for rule in &rules.rules {
                    let failed_before = failed;
                    // each rule is one top-level call, like one HTTP request
                    // under serve: a `set_budget` does not outlive it
                    interp.agent_token_budget = 0;
                    interp.agent_tokens_used = 0;
                    interp.last_span = None;
                    match &rule.node {
                        ast::Rule::Let { name, value } => {
                            match eval_test_expr(&mut interp, &value.node, &test_env) {
                                Ok(v) => {
                                    test_env.insert(name.clone(), v);
                                }
                                Err(e) => {
                                    total += 1;
                                    failed += 1;
                                    let at = interp.last_span.map(|sp| raised_at(sp, line_of(rule.span))).unwrap_or_default();
                                    say!(out_lines, json, "  ✗ {}:{}  let {} = … — ERROR: {}{}", file_name, line_of(rule.span), name, e, at);
                                }
                            }
                        }
                        ast::Rule::MockThink { reply, is_error } => {
                            match eval_test_expr(&mut interp, &reply.node, &test_env) {
                                Ok(interpreter::Value::List(items)) => {
                                    for it in items {
                                        let text = format!("{}", it);
                                        interp.mock_queue.push_back(if *is_error { Err(text) } else { Ok(text) });
                                    }
                                }
                                Ok(v) => {
                                    let text = format!("{}", v);
                                    interp.mock_queue.push_back(if *is_error { Err(text) } else { Ok(text) });
                                }
                                Err(e) => {
                                    total += 1;
                                    failed += 1;
                                    say!(out_lines, json, "  ✗ {}:{}  mock think … — ERROR: {}", file_name, line_of(rule.span), e);
                                }
                            }
                        }
                        ast::Rule::MockHandler { name, reply, is_error, .. } if name == "now" || name == "now_ms" => {
                            // the clock is kept in milliseconds: `mock now 1700000000.25`
                            // and `mock now_ms 1700000000250` are the same instant
                            let scale = if name == "now_ms" { 1.0 } else { 1000.0 };
                            match eval_test_expr(&mut interp, &reply.node, &test_env) {
                                Ok(v @ (interpreter::Value::Int(_) | interpreter::Value::Float(_))) => {
                                    let millis = match &v {
                                        interpreter::Value::Int(t) => t.to_i64().and_then(|n| n.checked_mul(scale as i64)),
                                        interpreter::Value::Float(f) => {
                                            let n = (f * scale).round();
                                            if n.is_finite() && n >= i64::MIN as f64 && n < 9223372036854775808.0 { Some(n as i64) } else { None }
                                        }
                                        _ => unreachable!(),
                                    };
                                    if let Some(ms) = millis { interp.frozen_now = Some(ms); }
                                    else {
                                        total += 1; failed += 1;
                                        say!(out_lines, json, "  ✗ {}:{}  mock {} … — ERROR: clock out of range for signed 64-bit milliseconds: {}", file_name, line_of(rule.span), name, v);
                                    }
                                }
                                Ok(other) => {
                                    total += 1; failed += 1;
                                    say!(out_lines, json, "  ✗ {}:{}  mock {} … — ERROR: mock now takes unix seconds (mock now_ms: milliseconds), got {}", file_name, line_of(rule.span), name, other);
                                }
                                Err(e) => {
                                    total += 1; failed += 1;
                                    say!(out_lines, json, "  ✗ {}:{}  mock now … — ERROR: {}", file_name, line_of(rule.span), e);
                                }
                            }
                        }
                        ast::Rule::MockHandler { name, reply, is_error, expects } => {
                            // what the call must be made with (RFC 0007)
                            let want: Result<Option<Vec<Option<interpreter::Value>>>, String> = match expects {
                                None => Ok(None),
                                Some(args) => args.iter().map(|a| match a { None => Ok(None), Some(e) => eval_test_expr(&mut interp, &e.node, &test_env).map(Some) })
                                    .collect::<Result<Vec<_>, String>>().map(Some),
                            };
                            match want.and_then(|w| eval_test_expr(&mut interp, &reply.node, &test_env).map(|v| (w, v))) {
                                Ok((want, v)) => {
                                    let answers: Vec<Result<interpreter::Value, String>> = match (&v, *is_error) {
                                        (interpreter::Value::List(items), false) => items.iter().cloned().map(Ok).collect(),
                                        (_, false) => vec![Ok(v)],
                                        (_, true) => vec![Err(format!("{}", v))],
                                    };
                                    interp.handler_expects.entry(name.clone()).or_default().extend(answers.iter().map(|_| want.clone()));
                                    interp.handler_stubs.entry(name.clone()).or_default().extend(answers);
                                }
                                Err(e) => {
                                    total += 1;
                                    failed += 1;
                                    say!(out_lines, json, "  ✗ {}:{}  mock {} … — ERROR: {}", file_name, line_of(rule.span), name, e);
                                }
                            }
                        }
                        ast::Rule::MockApprove { reply } => {
                            // an answer is a Bool: `mock approve "false"` approved
                            // (a non-empty String is truthy)
                            let answers = match eval_test_expr(&mut interp, &reply.node, &test_env) {
                                Ok(interpreter::Value::List(items)) => Ok(items.take()),
                                Ok(v) => Ok(vec![v]),
                                Err(e) => Err(e),
                            }.and_then(|items| items.into_iter().map(|it| match it {
                                interpreter::Value::Bool(b) => Ok(b),
                                other => Err(format!("mock approve takes true / false (or a list of them), got {} {}", interpreter::value_type_name(&other), other)),
                            }).collect::<Result<Vec<bool>, String>>());
                            match answers {
                                Ok(bs) => interp.approve_queue.extend(bs),
                                Err(e) => {
                                    total += 1;
                                    failed += 1;
                                    say!(out_lines, json, "  ✗ {}:{}  mock approve … — ERROR: {}", file_name, line_of(rule.span), e);
                                }
                            }
                        }
                        ast::Rule::Assert(expr) => {
                            total += 1;

                            let shown = text_of(expr.span, format_expr(&expr.node));
                            match eval_test_assertion(&mut interp, &expr.node, &test_env) {
                                Ok((true, _)) => {
                                    passed += 1;
                                    say!(out_lines, json, "  ✓ assert {}", shown);
                                }
                                Ok((false, detail)) => {
                                    failed += 1;
                                    say!(out_lines, json, "  ✗ {}:{}  assert {} — FAILED", file_name, line_of(expr.span), shown);
                                    for line in detail {
                                        say!(out_lines, json, "         {}", line);
                                    }
                                }
                                Err(e) => {
                                    failed += 1;
                                    let at = interp.last_span.map(|sp| raised_at(sp, line_of(expr.span))).unwrap_or_default();
                                    say!(out_lines, json, "  ✗ {}:{}  assert {} — ERROR: {}{}", file_name, line_of(expr.span), shown, e, at);
                                }
                            }
                        }
                        ast::Rule::AssertFails(_) | ast::Rule::AssertFailsMatching(..) => {
                            total += 1;
                            let (expr, wanted) = match &rule.node {
                                ast::Rule::AssertFails(e) => (e, None),
                                ast::Rule::AssertFailsMatching(e, t) => (e, Some(t.as_str())),
                                _ => unreachable!(),
                            };
                            let shown = text_of(expr.span, format_expr(&expr.node));
                            let at = format!("{}:{}", file_name, line_of(expr.span));

                            // `matching "text"` matches the message OR the error kind
                            // (`matching "not_found"` on a `fail("not_found", "no such id")`)
                            let outcome = interp.eval_expr_with_env(&expr.node, &test_env, "", "").map_err(|e| {
                                let kind = match &e { interpreter::ExecError::Runtime(r) => r.kind(), _ => String::new() };
                                (describe_error(&e), kind)
                            });
                            match outcome {
                                // A typo'd name is NOT the failure under test —
                                // a vacuously green assert_fails would hide it
                                // forever. Undefined functions and variables
                                // are bugs (`soma check` reports both), never
                                // the domain error a test means to prove.
                                Err((e, _)) if e.starts_with("undefined function") || e.starts_with("undefined variable") => {
                                    failed += 1;
                                    say!(out_lines, json, "  ✗ {}  assert_fails {} — FAILED: it raised {}, a bug rather than the failure under test (run `soma check`)",
                                             at, shown, e);
                                }
                                Err((e, kind)) => match wanted {
                                    Some(text) if !e.contains(text) && kind != text => {
                                        failed += 1;
                                        say!(out_lines, json, "  ✗ {}  assert_fails {} matching \"{}\" — FAILED: it raised kind `{}` with message {:?} — neither the kind equals nor the message contains \"{}\"",
                                                 at, shown, text, kind, e, text);
                                    }
                                    _ => {
                                        passed += 1;
                                        match wanted {
                                            Some(text) => say!(out_lines, json, "  ✓ assert_fails {} matching \"{}\" — raised {}", shown, text, e),
                                            None => say!(out_lines, json, "  ✓ assert_fails {} — raised {}", shown, e),
                                        }
                                    }
                                },
                                Ok(v) => {
                                    failed += 1;
                                    say!(out_lines, json, "  ✗ {}  assert_fails {} — FAILED: expected a runtime error, but it succeeded with {}",
                                             at, shown, v);
                                }
                            }
                        }
                        ast::Rule::Property { name, var, ty, lo, hi, count, body } => {
                            total += 1;
                            match run_property(&mut interp, name, var, ty, *lo, *hi, *count, &body.node, &test_env) {
                                Ok((None, cov)) => {
                                    passed += 1;
                                    say!(out_lines, json, "  ✓ property \"{}\" (forall {} in {}..{}: {})",
                                             name, var, lo, hi, cov);
                                }
                                Ok((Some(cex), _)) => {
                                    failed += 1;
                                    say!(out_lines, json, "  ✗ property \"{}\" — FAILED with counter-example {} = {}",
                                             name, var, cex);
                                }
                                Err(e) => {
                                    failed += 1;
                                    say!(out_lines, json, "  ✗ property \"{}\" — ERROR: {}", name, e);
                                }
                            }
                        }
                        _ => {}
                    }
                    // A mock queued for THIS rule but never reached (the call
                    // failed earlier) used to leak into the next rule's call
                    // and script the wrong answer. Discard it, and say so.
                    // only when this rule RAISED (an assert_fails that fired,
                    // an assert/let that errored): a queue like `mock think
                    // ["a", "b"]` legitimately spans the next two rules
                    let raised = matches!(rule.node, ast::Rule::AssertFails(_) | ast::Rule::AssertFailsMatching(..))
                        || (matches!(rule.node, ast::Rule::Assert(_) | ast::Rule::Let { .. }) && failed > failed_before);
                    if raised {
                        let mut left: Vec<String> = Vec::new();
                        if !interp.mock_queue.is_empty() { left.push(format!("{} mock think", interp.mock_queue.len())); }
                        if !interp.approve_queue.is_empty() { left.push(format!("{} mock approve", interp.approve_queue.len())); }
                        for (h, q) in &interp.handler_stubs {
                            if !q.is_empty() { left.push(format!("{} mock {}", q.len(), h)); }
                        }
                        if !left.is_empty() {
                            say!(out_lines, json, "  note: {} unused after line {} — discarded (a mock scripts the NEXT call of the rule it precedes)", left.join(", "), line_of(rule.span));
                            interp.mock_queue.clear();
                            interp.approve_queue.clear();
                            interp.handler_stubs.clear(); interp.handler_expects.clear();
                        }
                    }
                }
            }
        }
    }

    say!(out_lines, json, "\n{} tests: {} passed, {} failed", total, passed, failed);
    // test cells that assert nothing prove nothing: not a pass
    let empty = total == 0;
    if empty { say!(out_lines, json, "  note: the test cells hold no assert / assert_fails / property — nothing was tested"); }

    if json {
        let mut cell = String::new();
        let mut records: Vec<serde_json::Value> = Vec::new();
        for line in &out_lines {
            let t = line.trim_start_matches('\n');
            if let Some(name) = t.strip_prefix("test ").and_then(|r| r.strip_suffix(" ...")) {
                cell = name.to_string();
            } else if let Some(rest) = t.strip_prefix("  ✓ ") {
                let (rule, message) = split_rule(rest);
                records.push(serde_json::json!({"cell": cell, "status": "pass", "rule": rule, "message": message}));
            } else if let Some(rest) = t.strip_prefix("  ✗ ") {
                let (loc, msg) = rest.split_once("  ").unwrap_or(("", rest));
                let line_no = loc.rsplit(':').next().and_then(|n| n.parse::<usize>().ok());
                // "assert x == y — FAILED" / "assert f() — ERROR: <message>":
                // the rule, what went wrong, and whether the rule RAISED
                let (rule, message) = split_rule(msg);
                // an assert_fails that FAILED raised only if its message says
                // so ("expected a runtime error, but it succeeded" did not)
                let raised = message.starts_with("ERROR") || (rule.starts_with("assert_fails") && message.starts_with("FAILED: it raised"));
                let message = message.strip_prefix("ERROR: ").unwrap_or(message);
                records.push(serde_json::json!({"cell": cell, "status": "fail", "line": line_no, "rule": rule, "message": message, "raised": raised}));
            } else if let Some(detail) = t.strip_prefix("         ") {
                // left:/right:/note: lines belong to the failure above
                if let Some(last) = records.last_mut() {
                    if let Some((k, v)) = detail.split_once(':') {
                        if matches!(k, "left" | "right" | "note") {
                            last[k] = serde_json::Value::String(v.trim().to_string());
                        }
                    }
                }
            } else if let Some(rest) = t.strip_prefix("  note: ") {
                records.push(serde_json::json!({"cell": cell, "status": "note", "rule": rest}));
            }
        }
        println!("{}", serde_json::to_string_pretty(&super::test_json(&file_name, total, passed, failed, failed == 0 && !empty, serde_json::json!(records), None)).unwrap());
    }

    if failed > 0 || empty {
        process::exit(1);
    }
}

fn eval_test_assertion(
    interp: &mut interpreter::Interpreter,
    expr: &ast::Expr,
    env: &std::collections::HashMap<String, interpreter::Value>,
) -> Result<(bool, Vec<String>), String> {
    match expr {
        ast::Expr::CmpOp { left, op, right } => {
            let (left_val, left_note) = eval_side(interp, &left.node, env)?;
            let (right_val, right_note) = eval_side(interp, &right.node, env)?;

            // a comparison the interpreter refuses (`5 != "5"`, `[1] == "x"`)
            // used to read as `false`: `assert x != "done"` FAILED with
            // identical-looking sides, and `assert_fails` on it passed for
            // the wrong reason. Report the refusal like any handler error.
            let result = interp.eval_cmpop_values(&left_val, op.clone(), &right_val)
                .map_err(|e| format!(
                    "{} — left: {} {}, right: {} {}",
                    e, interpreter::value_type_name(&left_val), left_val,
                    interpreter::value_type_name(&right_val), right_val
                ))?;

            let mut detail = Vec::new();
            if !result {
                detail.push(format!("left:  {}", left_val));
                detail.push(format!("right: {}", right_val));
                detail.extend(left_note);
                detail.extend(right_note);
            }

            Ok((result, detail))
        }
        _ => {
            let val = eval_test_expr(interp, expr, env)?;
            // `assert "false"` and `assert some_map` used to pass (truthy):
            // an assertion is a Bool or it is a mistake.
            match val {
                interpreter::Value::Bool(b) => Ok((b, Vec::new())),
                other => Err(format!(
                    "assert needs a Bool, got {} {} — compare it: `assert x == …`",
                    interpreter::value_type_name(&other), other
                )),
            }
        }
    }
}

/// Evaluate one side of a comparison ONCE (handlers have side effects). For
/// `x.field` on a map that lacks the field, also explain the resulting `()`:
/// reading a missing key is not an error in Soma, so a wrong field name shows
/// up as a bare `null`. Naming the fields that exist is almost always the
/// whole fix (`.status` vs `._status`, `.url` on a try-result vs `.value.url`).
fn eval_side(
    interp: &mut interpreter::Interpreter,
    expr: &ast::Expr,
    env: &std::collections::HashMap<String, interpreter::Value>,
) -> Result<(interpreter::Value, Option<String>), String> {
    let ast::Expr::FieldAccess { target, field } = expr else {
        return Ok((eval_test_expr(interp, expr, env)?, None));
    };
    // matrices answer .T / .shape, variants have payload fields: let the
    // interpreter handle anything that is not a plain map
    if matches!(field.as_str(), "T" | "shape") {
        return Ok((eval_test_expr(interp, expr, env)?, None));
    }
    // a memory slot answers its own fields (`s.keys` of a Map<Int, V> slot
    // is Ints; read as a plain map here it was the text keys)
    if let ast::Expr::Ident(n) = &target.node {
        if !env.contains_key(n) && interp.slot_kind("", n).is_some() {
            return Ok((eval_test_expr(interp, expr, env)?, None));
        }
    }
    let base = eval_test_expr(interp, &target.node, env)?;
    let interpreter::Value::Map(entries) = &base else {
        let mut scope = env.clone();
        scope.insert("__test_base".to_string(), base);
        let rebuilt = ast::Expr::FieldAccess {
            target: Box::new(ast::Spanned::new(ast::Expr::Ident("__test_base".to_string()), target.span)),
            field: field.clone(),
        };
        return Ok((eval_test_expr(interp, &rebuilt, &scope)?, None));
    };
    if let Some(v) = entries.get(field) {
        return Ok((v.clone(), None));
    }
    // the map pseudo-fields (`m.keys`, `m.len`) answer here as anywhere else
    if matches!(field.as_str(), "keys" | "values" | "len" | "length" | "size") {
        let mut scope = env.clone();
        scope.insert("__test_base".to_string(), base.clone());
        let rebuilt = ast::Expr::FieldAccess {
            target: Box::new(ast::Spanned::new(ast::Expr::Ident("__test_base".to_string()), target.span)),
            field: field.clone(),
        };
        return Ok((eval_test_expr(interp, &rebuilt, &scope)?, None));
    }
    let keys: Vec<String> = entries.keys().cloned().collect();
    let near = keys
        .iter()
        .find(|k| k.trim_start_matches('_') == field.as_str())
        .map(|k| format!(" — did you mean '.{k}'?"))
        .unwrap_or_default();
    let note = format!("note:  '.{field}' is absent; the value has fields [{}]{near}", keys.join(", "));
    Ok((interpreter::Value::Unit, Some(note)))
}

fn eval_test_expr(
    interp: &mut interpreter::Interpreter,
    expr: &ast::Expr,
    env: &std::collections::HashMap<String, interpreter::Value>,
) -> Result<interpreter::Value, String> {
    // Delegate to the real interpreter for full expression support
    // (pipes, lambdas, match, field access, method calls, etc.)
    // errors are shown the way the language words them, not as a Rust
    // Debug dump (`Runtime(RequireFailed("…"))`)
    interp.eval_expr_with_env(expr, env, "", "").map_err(|e| describe_error(&e))
}

/// V1.6: run a property-based test. Draw `count` random integers from
/// `[lo, hi]`, bind `var`, evaluate the postcondition, expect Bool(true).
/// Returns Ok(None) on universal pass, Ok(Some(cex)) on first failure.
/// How a `forall` property was evaluated, for the report line.
enum Coverage { Exhaustive(u64), Sampled(u32, u64) }

impl std::fmt::Display for Coverage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Coverage::Exhaustive(n) => write!(f, "all {} values, end exclusive", n),
            Coverage::Sampled(k, n) => write!(f, "{} of {} values sampled (first and last included), fixed seed — NOT a proof", k, n),
        }
    }
}

fn run_property(
    interp: &mut interpreter::Interpreter,
    _name: &str,
    var: &str,
    ty: &str,
    lo: i64,
    hi: i64,
    count: u32,
    body: &ast::Expr,
    fixtures: &std::collections::HashMap<String, interpreter::Value>,
) -> Result<(Option<String>, Coverage), String> {
    if ty != "Int" {
        return Err(format!("only Int properties supported in V1.6 (got {})", ty));
    }
    if hi <= lo { return Err(format!("range {}..{} is empty", lo, hi)); }
    let span = (hi - lo) as u64;
    // Every value when the range is small enough to walk: a universally
    // quantified claim over 100 values used to be 50 random draws that
    // could say ✓ on one run and ✗ on the next. Larger ranges are sampled
    // with a FIXED seed (same verdict on every run) and both bounds.
    const EXHAUSTIVE_MAX: u64 = 20_000;
    let exhaustive = span <= EXHAUSTIVE_MAX.max(count as u64);
    let values: Vec<i64> = if exhaustive {
        (lo..hi).collect()
    } else {
        let mut state: u64 = 0x5eed_0000_0000_0001 ^ (span.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut next = || -> u64 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            state >> 11
        };
        let mut v: Vec<i64> = vec![lo, hi - 1];
        while (v.len() as u32) < count.max(2) {
            v.push((next() % span) as i64 + lo);
        }
        v
    };
    let coverage = if exhaustive { Coverage::Exhaustive(span) } else { Coverage::Sampled(values.len() as u32, span) };
    for r in values {
        // the rules' `let` fixtures are in scope, like for any other rule
        let mut env = fixtures.clone();
        env.insert(var.to_string(), interpreter::Value::Int(interpreter::SomaInt::from_i64(r)));
        // the value that raised is named, as a counter-example is
        let v = interp.eval_expr_with_env(body, &env, "", "")
            .map_err(|e| format!("{} (for {} = {})", describe_error(&e), var, r))?;
        // a property is a Bool (a mask or "false" read as true)
        match v {
            interpreter::Value::Bool(true) => {}
            interpreter::Value::Bool(false) => return Ok((Some(r.to_string()), coverage)),
            other => return Err(format!("the property is not a Bool: {} for {} = {}", other, var, r)),
        }
    }
    Ok((None, coverage))
}

fn format_expr(expr: &ast::Expr) -> String {
    crate::ast::render_expr(expr)
}

/// An execution error in the language's own words.
fn describe_error(e: &interpreter::ExecError) -> String {
    match e {
        interpreter::ExecError::Runtime(r) => r.to_string(),
        other => format!("{:?}", other),
    }
}

/// "rule — message" at the first " — " OUTSIDE parentheses (a sampled
/// property's rule text holds one: "(… fixed seed — NOT a proof)") and
/// outside a string literal (`assert s() == "a — b"` was cut inside it)
fn split_rule(s: &str) -> (&str, &str) {
    let (mut depth, mut quoted, mut escaped) = (0i32, false, false);
    for (i, c) in s.char_indices() {
        if escaped { escaped = false; continue; }
        if quoted {
            match c { '\\' => escaped = true, '"' => quoted = false, _ => {} }
            continue;
        }
        match c {
            '"' => quoted = true,
            '(' => depth += 1,
            ')' => depth -= 1,
            ' ' if depth <= 0 && s[i..].starts_with(" — ") => return (&s[..i], &s[i + " — ".len()..]),
            _ => {}
        }
    }
    (s, "")
}
