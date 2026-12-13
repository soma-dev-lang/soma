pub mod embed;
pub mod tools;
pub mod run;
pub mod check_cache;
pub mod serve;
pub mod check;
pub mod fix;
pub mod test_cmd;
pub mod build;
pub mod init;
pub mod props;
pub mod repl;
pub mod provider;
pub mod describe;
pub mod skeleton;
pub mod law;
pub mod mirror;
pub mod native_report;
pub mod scope;
pub mod modules;
pub mod review;
pub mod agent_setup;
pub mod fill;
pub mod prove;
pub mod law_prove;
pub mod lean;
pub mod refute;
pub mod refs;
pub mod docs;
pub mod explain;
pub mod fmt;
pub mod attest;
pub mod lsp;
pub mod eval;
pub mod example;
pub mod deploy;
pub mod lint;
pub mod replay;
pub mod dashboard;

use std::fs;
use std::path::{Path, PathBuf};
use std::process;

use crate::ast;
use crate::lexer;
use crate::parser;
use crate::registry::{self, Registry};

// ── Shared utility functions ─────────────────────────────────────────

pub fn find_stdlib() -> PathBuf {
    let mut candidates = vec![
        PathBuf::from("stdlib"),
        PathBuf::from("../stdlib"),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            candidates.push(parent.join("../stdlib"));
            candidates.push(parent.join("stdlib"));
        }
    }
    candidates.push(PathBuf::from(".soma_env/stdlib"));
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(PathBuf::from(home).join(".soma/stdlib"));
    }

    // An EMPTY stdlib directory must not win: `.soma_env/stdlib` created by
    // an older `soma init` hid ~/.soma/stdlib and made `persistent` unknown.
    for candidate in &candidates {
        if crate::pkg::env::dir_has_cells(candidate) {
            return candidate.clone();
        }
    }

    // Nothing on disk: materialize the copy embedded in the binary.
    if let Some(home) = std::env::var_os("HOME") {
        let dir = PathBuf::from(home).join(".soma/stdlib");
        if crate::pkg::env::write_embedded_stdlib(&dir).is_ok() {
            return dir;
        }
    }
    let dir = std::env::temp_dir().join("soma-stdlib");
    let _ = crate::pkg::env::write_embedded_stdlib(&dir);
    dir
}

/// A soma.toml beside the program that does not parse is a hard error.
/// Every consumer used to swallow the failure (`.ok()`), so a manifest with
/// a typo — or, before 2.5, just without `[package]` — silently lost its
/// `[verify]` properties and `[agent]` settings while `soma verify` went on
/// printing "passed".
fn validate_manifest_beside(path: &PathBuf) {
    let toml_path = crate::project::manifest(path);
    // present but unreadable (not UTF-8, a directory, a dangling link):
    // its [verify] properties were dropped and verify said OK — fail closed
    if fs::symlink_metadata(&toml_path).is_err() { return; }
    let content = match fs::read_to_string(&toml_path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {} cannot be read ({}) — its [verify] properties and [agent] settings would be ignored; save it as UTF-8 text", toml_path.display(), e);
            fatal_exit();
        }
    };
    if let Ok(m) = toml::from_str::<crate::pkg::manifest::Manifest>(&content) {
        if !m.peers.is_empty() { HAS_PEERS.store(true, std::sync::atomic::Ordering::Relaxed); }
    }
    if let Err(e) = toml::from_str::<crate::pkg::manifest::Manifest>(&content) {
        eprintln!("error: {} does not parse — its [verify] properties and [agent] settings would be ignored", toml_path.display());
        for line in e.to_string().lines() {
            eprintln!("  {}", line);
        }
        // the [verify] key list is for a [verify] error: printed under a
        // `[cluster]` or `[package]` typo it only pointed the wrong way
        let msg = e.to_string();
        // an untagged enum reports only that no variant matched, so the
        // mistyped key is never named: say what a dependency may hold
        if msg.contains("untagged enum Dependency") {
            eprintln!("  a dependency is a version string (`lib = \"1.0\"`) or a table with git, path, version, branch or subdir");
        }
        if msg.contains("verify") || msg.contains("deadlock_free") || msg.contains("requires_all") {
            eprintln!("  valid [verify] keys: cells, deadlock_free, eventually, never, always, [verify.after.<state>] with eventually / never, [verify.before.<state>] with requires / requires_all");
        }
        fatal_exit();
    }
}

/// Set by main when `--json` was asked: fatal errors then also go to
/// stdout as one JSON object, so a machine reader never sees an empty
/// stdout with exit 1.
pub static JSON_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// soma.toml beside the program lists [peers]: an `emit` nobody handles
/// here is meant for another process (not a lost event)
pub static HAS_PEERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Remember the requested checks even if loading the program fails before
/// the verifier can build a certificate.
pub struct VerifyMode {
    pub lean: bool,
}
pub static VERIFY_MODE: std::sync::OnceLock<VerifyMode> = std::sync::OnceLock::new();

/// The message of the error that stops a program from loading (for the
/// `--json` object: a parse error printed nothing on stdout).
pub static FATAL_MSG: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// Every syntax error of the file, as JSON objects (the `errors` array of
/// the `--json` document when the program does not parse).
pub static FATAL_ERRORS: std::sync::Mutex<Vec<serde_json::Value>> = std::sync::Mutex::new(Vec::new());
static JSON_DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_fatal(msg: String) {
    if let Ok(mut m) = FATAL_MSG.lock() { if m.is_none() { *m = Some(msg); } }
}

/// Set by `soma test`: a load failure under --json is printed in the test
/// report's schema (`passed` is a COUNT there, not a Bool).
pub static TEST_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The file `soma test` is loading (for that report's `file` key).
pub static TEST_FILE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// `soma verify --json`: ONE schema for every outcome (proof, vacuous, check
/// failure, load failure) —
/// `{"ok": Bool, "passed": Bool (== ok), "verdict": String,
///   "state_machines": [..], "temporal": [..], "hordes": [..],
///   "check_errors": [String], "errors": [{"level", "kind", "message"}],
///   "cells": [String], "note": String | null}`.
/// A caller fills in what it has; the keys are always there.
pub fn verify_json(ok: bool, verdict: &str) -> serde_json::Value {
    serde_json::json!({
        "ok": ok, "passed": ok, "verdict": verdict,
        "state_machines": [], "temporal": [], "hordes": [],
        "check_errors": [], "errors": [], "cells": [], "note": null,
    })
}

/// `soma test --json` for ONE file: the same keys for every outcome (a
/// pass, a failure, a check failure, no test cells, a load failure) —
/// `{"file", "total", "passed" (a count), "failed", "ok", "results",
///   "error": String | null, "errors": [{level, kind, message}],
///   "check_errors": [String]}`.
pub fn test_json(file: &str, total: usize, passed: usize, failed: usize, ok: bool, results: serde_json::Value, error: Option<&str>) -> serde_json::Value {
    serde_json::json!({
        "file": file, "total": total, "passed": passed, "failed": failed, "ok": ok,
        "results": results, "error": error, "errors": [], "check_errors": [],
    })
}

/// Which command's schema a `--json` load failure is printed in, for the
/// commands with their own (`lint`, `describe`, `fix`); "" = check's.
pub static JSON_SCHEMA: std::sync::Mutex<&'static str> = std::sync::Mutex::new("");
/// The file the command was given (for `describe`'s `file` key).
pub static JSON_FILE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// `soma lint --json`: `{"lints": [..], "error": String | null, "errors":
/// [{level, kind, message}]}` (the load error, when the file does not load).
pub fn lint_json(lints: serde_json::Value, error: Option<&str>) -> serde_json::Value {
    serde_json::json!({ "lints": lints, "error": error, "errors": [] })
}

/// `soma fix --json`: `{"fixes": [{description}], "fix_count", "passed",
/// "remaining_errors", "skipped": [String], "note": String | null,
/// "parse_error": String | null, "error": String | null}` — every key,
/// every outcome.
pub fn fix_json(fixes: serde_json::Value, passed: bool, remaining_errors: usize, skipped: serde_json::Value) -> serde_json::Value {
    let n = fixes.as_array().map_or(0, |a| a.len());
    serde_json::json!({
        "fixes": fixes, "fix_count": n, "passed": passed, "remaining_errors": remaining_errors,
        "skipped": skipped, "note": null, "parse_error": null, "error": null,
    })
}

/// The one JSON document for a program that does not load, in the schema
/// of the command that was running (`check`'s by default).
fn load_failure_json(kind: &str, message: &str, fix: Option<&str>) -> serde_json::Value {
    let mut err = serde_json::json!({"level": "error", "kind": kind, "code": crate::checker::codes::error_code(kind), "message": message});
    if let Some(f) = fix { err["fix"] = serde_json::json!(f); }
    // syntax errors come structured, all of them
    let collected = FATAL_ERRORS.lock().map(|m| m.clone()).unwrap_or_default();
    let errs = if collected.is_empty() { vec![err] } else { collected };
    if let Some(mode) = VERIFY_MODE.get() {
        let mut doc = verify_json(false, "VERIFY FAILED — the program does not load");
        doc["errors"] = serde_json::json!(errs);
        if mode.lean { doc["lean"] = lean::Certificate::default().report(true, None, None); }
        doc
    } else if TEST_MODE.load(std::sync::atomic::Ordering::Relaxed) {
        // `soma test --json`: the report's one schema (test_json)
        let file = TEST_FILE.lock().map(|f| f.clone()).unwrap_or_default();
        let mut doc = test_json(&file, 0, 0, 0, false, serde_json::json!([]), Some(message));
        doc["errors"] = serde_json::json!(errs);
        doc
    } else if *JSON_SCHEMA.lock().unwrap_or_else(|e| e.into_inner()) == "lint" {
        let mut doc = lint_json(serde_json::json!([]), Some(message));
        doc["errors"] = serde_json::json!(errs);
        doc
    } else if *JSON_SCHEMA.lock().unwrap_or_else(|e| e.into_inner()) == "describe" {
        let file = JSON_FILE.lock().map(|f| f.clone()).unwrap_or_default();
        serde_json::json!({
            "file": file, "imports": [], "types": [], "cells": [],
            "error": message, "errors": errs,
        })
    } else if *JSON_SCHEMA.lock().unwrap_or_else(|e| e.into_inner()) == "fix" {
        let mut doc = fix_json(serde_json::json!([]), false, 1, serde_json::json!([]));
        doc["error"] = serde_json::json!(message);
        doc
    } else {
        let n = errs.len();
        serde_json::json!({
            "errors": errs,
            "warnings": [], "notes": [], "error_count": n, "warning_count": 0, "passed": false
        })
    }
}

pub fn fatal_exit() -> ! {
    if VERIFY_MODE.get().is_some() && !JSON_MODE.load(std::sync::atomic::Ordering::Relaxed) {
        println!("VERIFY FAILED — the program does not load (fix the error above, then verify)");
    }
    if JSON_MODE.load(std::sync::atomic::Ordering::Relaxed) && !JSON_DONE.load(std::sync::atomic::Ordering::Relaxed) {
        let msg = FATAL_MSG.lock().ok().and_then(|m| m.clone()).unwrap_or_else(|| "the program does not load (details on stderr)".to_string());
        println!("{}", load_failure_json("load", &msg, None));
    }
    process::exit(1)
}

pub fn read_source(path: &PathBuf) -> String {
    validate_manifest_beside(path);
    match fs::read_to_string(path) {
        // a UTF-8 BOM (some editors on Windows) used to be "unexpected
        // character" at 1:1 — an invisible one
        Ok(source) => source.strip_prefix('\u{feff}').map(|s| s.to_string()).unwrap_or(source),
        Err(e) => {
            eprintln!("error: cannot read '{}': {}", path.display(), e);
            if JSON_MODE.load(std::sync::atomic::Ordering::Relaxed) {
                println!("{}", load_failure_json("io", &format!("cannot read '{}': {}", path.display(), e), Some("check the path")));
                JSON_DONE.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            fatal_exit();
        }
    }
}

pub(crate) fn lex_error_position(e: &lexer::LexError) -> Option<usize> {
    match e {
        lexer::LexError::UnexpectedChar { pos, .. } => Some(*pos),
        lexer::LexError::UnterminatedString { pos } => Some(*pos),
        lexer::LexError::UnterminatedComment { pos } => Some(*pos),
        lexer::LexError::InvalidNumber { pos } => Some(*pos),
        lexer::LexError::FloatOverflow { pos, .. } => Some(*pos),
        lexer::LexError::InvalidEscape { pos, .. } => Some(*pos),
        lexer::LexError::UnknownUnit { pos, .. } => Some(*pos),
        lexer::LexError::InexactDuration { pos, .. } => Some(*pos),
    }
}

pub fn lex(source: &str) -> Vec<lexer::SpannedToken> {
    lex_with_location(source, None)
}

/// A hint for syntax carried over from Python / TypeScript / Rust. The
/// parser reports what it expected; this says what Soma writes instead.
/// Matched on the offending source line, so it is cheap and never wrong
/// about the grammar — at worst it stays silent.
fn foreign_syntax_hint(message: &str, source: &str, offset: usize) -> Option<String> {
    let (line_no, col) = crate::interpreter::span_to_location(source, offset);
    let line = source.split('\n').nth(line_no.saturating_sub(1)).unwrap_or("");
    let t = line.trim();
    let at: String = line.chars().skip(col.saturating_sub(1)).collect();
    let at = at.trim_start();
    let has = |needle: &str| t.contains(needle);

    let hint = if message.contains("unexpected character '@'") {
        "annotations go after the parameter list: `on f(n: Int) [native] { … }`"
    } else if message.contains("unexpected character ';'") || (t.ends_with(';') && message.contains("';'")) {
        "Soma has no semicolons — one statement per line"
    } else if t.starts_with("for (") || t.starts_with("for(") {
        "iterate a map with `for k in keys(m) { let v = m[k] }` or `for e in entries(m) { e.key  e.value }`; \
         a list with `for x in xs { }`"
    } else if t.starts_with("def ") || t.starts_with("fn ") || t.starts_with("function ") || t.starts_with("func ") {
        "Soma has no `def` / `fn` / `function` — a function is a handler inside a cell: `on name(x: Int) { return x + 1 }` \
         (its return type goes on `signal name(x: Int) -> Int` in `face { }`)"
    } else if (t.starts_with("const ") || t.starts_with("var ")) && !message.contains("a cell has no constants") {
        "bindings are `let x = …`; reassign with `x = …`"
    } else if t.starts_with("elif ") || has("} elif ") || has("} elsif ") {
        "write `else if`"
    } else if t.starts_with("cell test {") || t.starts_with("cell test{") {
        "a test cell needs a name and a rules block: `cell test MyTests { rules { assert f(1) == 2 } }`"
    } else if message.contains("expected ']'") && at.starts_with(':') {
        "no slice syntax — `slice(xs, start, end)` (end exclusive; negative indexes count from the end, \
         `slice(xs, -2)` = last two)"
    } else if message.contains("expected ')'") && at.starts_with(',') && has("=>") {
        "a lambda's parameters are plain names: `x => …` or `(a, b) => a + b` (no defaults, types or patterns)"
    } else if message.contains("expected expression") && at.starts_with('{') {
        "Soma has no `{k: v}` literal — a map is `map(\"k\", v)` (empty: `map()`), a record is `Name { k: v }`"
    } else if at.starts_with("=>") && has("match") || (message.contains("'=>'") && has("->") == false && has("match")) {
        "match arms use `->`; `=>` is for lambdas"
    } else if quote_inside_interpolation(t) && message.contains("expected") {
        "an unescaped `\"` inside `{…}` ends the string: escape it (`\"{pad_left(s, 4, \\\"0\\\")}\"`) or bind the value first (`let v = …`, then `\"{v}\"`)"
    } else if message.contains("found 'on'") && (t.contains("->") || t.contains("initial")) {
        "`on` is a keyword (it starts a handler) — name the state differently (`on_shift`, `active`)"
    } else if has("forall") && message.contains("expected ensures") {
        "a property takes ONE variable: encode pairs in it (`forall n: Int in 0..10000 ensures f(idiv(n, 100), n % 100) …`)"
    } else if has("**") {
        "no `**` operator — `pow(a, b)` is the Float power, `ipow(a, b)` the exact Int power"
    } else if has("===") || has("!==") {
        "no `===` — Soma's `==` is already structural (`!=` for not-equal)"
    } else if t.starts_with("throw ") || has(" throw ") {
        "no `throw` — raise with `fail(\"kind\", \"detail\")`; catch with `let r = try { … }` and read `r.kind` / `r.detail`"
    } else if t.starts_with("new ") || has(" new ") || t.starts_with("class ") {
        "no classes or `new` — a `cell` is a singleton service: its fields are `memory` slots, its methods are `on` handlers, a constructor is a `configure(…)` handler writing a `config` slot"
    } else if has(" ? ") && has(" : ") && message.contains("expected") {
        "no ternary — `if` is an expression: `let x = if cond { a } else { b }`"
    } else if (has(" and ") || has(" or ") || t.starts_with("not ") || has(" not ")) && message.contains("expected") {
        "boolean operators are `&&`, `||`, `!`"
    } else {
        return None;
    };
    Some(format!("  hint: {}", hint))
}

pub fn lex_with_location(source: &str, file: Option<&str>) -> Vec<lexer::SpannedToken> {
    let mut lex = lexer::Lexer::new(source);
    match lex.tokenize() {
        Ok(tokens) => tokens,
        Err(e) => {
            if let Some(pos) = lex_error_position(&e) {
                let (line, col) = crate::interpreter::span_to_location(source, pos);
                let location = if let Some(f) = file {
                    format!("  --> {}:{}:{}", f, line, col)
                } else {
                    format!("  --> {}:{}", line, col)
                };
                let context = crate::interpreter::format_error_context(source, pos);
                eprintln!("error: {}\n{}\n{}", e, location, context);
                let hint = foreign_syntax_hint(&e.to_string(), source, pos);
                if let Some(h) = &hint {
                    eprintln!("{}", h);
                }
                let code = crate::checker::codes::lexical_code();
                eprintln!("  = code: {}", code);
                // the same fields a syntax error carries
                let message = e.to_string();
                let mut v = serde_json::json!({"level": "error", "kind": "syntax", "code": code, "message": message, "line": line, "col": col});
                if let Some(f) = file { v["file"] = serde_json::json!(f); }
                if let Some(l) = source.split('\n').nth(line - 1) { v["source_line"] = serde_json::json!(l.trim_end()); }
                v["fix"] = serde_json::json!(hint.map(|h| h.trim_start().trim_start_matches("hint: ").to_string()).unwrap_or_else(|| message.clone()));
                set_fatal(format!("{} ({})", message, location.trim_start_matches("  --> ")));
                if let Ok(mut m) = FATAL_ERRORS.lock() { *m = vec![v]; }
            } else {
                eprintln!("error: {}", e);
            }
            fatal_exit();
        }
    }
}

pub fn parse(tokens: Vec<lexer::SpannedToken>) -> ast::Program {
    parse_with_location(tokens, None, None)
}

/// One syntax error, ready for both reports: the text block for stderr and
/// the JSON object (`kind: "syntax"`, file / line / col / source_line / fix —
/// the fields a semantic error carries).
fn syntax_error_reports(e: &parser::ParseError, source: Option<&str>, file: Option<&str>) -> (String, String, serde_json::Value) {
    let message = e.to_string();
    let mut v = serde_json::json!({"level": "error", "kind": "syntax", "code": crate::checker::codes::syntax_code(&message), "message": message});
    match (e.span(), source) {
        (Some(span), Some(src)) => {
            let (line, col) = crate::interpreter::span_to_location(src, span.start);
            let location = if let Some(f) = file {
                format!("{}:{}:{}", f, line, col)
            } else {
                format!("{}:{}", line, col)
            };
            let context = crate::interpreter::format_error_context(src, span.start);
            let mut text = format!("error: {}\n  --> {}\n{}", message, location, context);
            let hint = foreign_syntax_hint(&message, src, span.start);
            if !text.ends_with('\n') { text.push('\n'); }
            if let Some(h) = &hint {
                text.push_str(h);
                text.push('\n');
            }
            text.push_str(&format!("  = code: {}", v["code"].as_str().unwrap_or("")));
            if let Some(f) = file { v["file"] = serde_json::json!(f); }
            v["line"] = serde_json::json!(line);
            v["col"] = serde_json::json!(col);
            if let Some(l) = src.split('\n').nth(line - 1) { v["source_line"] = serde_json::json!(l.trim_end()); }
            // the fix: the hint, else the clause after the dash, else the message (it IS the fix)
            let fix = hint.map(|h| h.trim_start().trim_start_matches("hint: ").to_string())
                .or_else(|| message.split(" — ").nth(1).map(|f| f.to_string()))
                .unwrap_or_else(|| message.clone());
            v["fix"] = serde_json::json!(fix);
            (text, format!("{} ({})", message, location), v)
        }
        _ => (format!("error: {}", message), message.clone(), v),
    }
}

/// Parse reporting EVERY syntax error of the file (the parser resumes at the
/// next statement / section / cell). `Ok` carries the errors that left the
/// AST complete (`=>` in a match arm, `-> T` on a handler): `soma check`
/// reports them beside the semantic ones. Any other error is fatal here.
pub fn parse_collecting(tokens: Vec<lexer::SpannedToken>, source: Option<&str>, file: Option<&str>) -> (ast::Program, Vec<parser::ParseError>) {
    let mut p = parser::Parser::new(tokens);
    let (program, errors, complete) = p.parse_program_recovering();
    if errors.is_empty() || complete {
        return (program, errors);
    }
    let mut all = Vec::new();
    for e in &errors {
        let (text, fatal, json) = syntax_error_reports(e, source, file);
        eprintln!("{}", text);
        set_fatal(fatal);
        all.push(json);
    }
    if errors.len() > 1 {
        eprintln!("✗ {} syntax error(s).", errors.len());
    }
    if let Ok(mut m) = FATAL_ERRORS.lock() { *m = all; }
    fatal_exit();
}

pub fn parse_with_location(tokens: Vec<lexer::SpannedToken>, source: Option<&str>, file: Option<&str>) -> ast::Program {
    let (program, errors) = parse_collecting(tokens, source, file);
    if errors.is_empty() {
        return program;
    }
    // only `soma check` goes on with a program that has syntax errors
    let mut all = Vec::new();
    for e in &errors {
        let (text, fatal, json) = syntax_error_reports(e, source, file);
        eprintln!("{}", text);
        set_fatal(fatal);
        all.push(json);
    }
    if let Ok(mut m) = FATAL_ERRORS.lock() { *m = all; }
    fatal_exit();
}

thread_local! {
    /// files already brought in by this program's `use` graph: an import
    /// cycle (`a` uses `b` uses `a`, or `use self`) recursed until the stack
    /// overflowed, and a diamond (`b` and `c` both use `d`) defined D twice
    static IMPORTED: std::cell::RefCell<std::collections::HashSet<PathBuf>> = std::cell::RefCell::new(std::collections::HashSet::new());
    static IMPORT_DEPTH: std::cell::Cell<usize> = std::cell::Cell::new(0);
    /// directory of the file that started the `use` graph: `use lib::x`
    /// inside lib/scoring.cell names the PROJECT's lib/x, not lib/lib/x
    static ROOT_DIR: std::cell::RefCell<PathBuf> = std::cell::RefCell::new(PathBuf::from("."));
}

/// Where a `use` path is looked up, in order: beside the importing file, at
/// the project root (the entry file's directory), then at the nearest
/// ancestor holding a soma.toml (a lib file checked on its own).
fn import_roots(base_dir: &Path) -> Vec<PathBuf> {
    let mut roots = vec![base_dir.to_path_buf(), ROOT_DIR.with(|r| r.borrow().clone())];
    // absolute: `.` (or the empty parent of a bare file name) has no parent to walk up to
    let mut dir = canonical(if base_dir.as_os_str().is_empty() { Path::new(".") } else { base_dir });
    for _ in 0..6 {
        if dir.join("soma.toml").exists() { roots.push(dir.clone()); break; }
        match dir.parent() { Some(p) if p != dir => dir = p.to_path_buf(), _ => break }
    }
    let mut seen = std::collections::HashSet::new();
    roots.retain(|r| seen.insert(canonical(r)));
    roots
}

fn canonical(p: &Path) -> PathBuf { fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()) }

/// The files the last program loaded is made of: its entry and what its
/// `use` lines reach (canonical paths).
pub fn loaded_files() -> std::collections::HashSet<PathBuf> { IMPORTED.with(|s| s.borrow().clone()) }

pub fn resolve_imports(program: &mut ast::Program, base_path: &PathBuf) {
    let base_dir = base_path.parent().unwrap_or(Path::new("."));
    if IMPORT_DEPTH.with(|d| d.get()) == 0 {
        IMPORTED.with(|s| { let mut s = s.borrow_mut(); s.clear(); s.insert(canonical(base_path)); });
        ROOT_DIR.with(|r| *r.borrow_mut() = base_dir.to_path_buf());
    }

    for import_path in &program.imports.clone() {
        let full_path = if import_path.starts_with("pkg:") {
            let pkg_name = &import_path[4..];
            resolve_pkg_path(base_dir, pkg_name)
        } else if import_path.starts_with("std:") {
            let mod_name = &import_path[4..];
            let candidates = [
                base_dir.join(".soma_env/stdlib").join(format!("{}.cell", mod_name)),
                base_dir.join("stdlib").join(format!("{}.cell", mod_name)),
                PathBuf::from("stdlib").join(format!("{}.cell", mod_name)),
            ];
            candidates.into_iter().find(|p| p.exists())
                .unwrap_or_else(|| {
                    eprintln!("error: stdlib module '{}' not found", mod_name);
                    fatal_exit();
                })
        } else if import_path.starts_with("lib:") {
            let mod_name = &import_path[4..];
            import_roots(base_dir).iter()
                .flat_map(|root| [root.join("lib").join(format!("{}.cell", mod_name)), root.join("lib").join(mod_name)])
                .find(|p| p.exists())
                .unwrap_or_else(|| base_dir.join("lib").join(format!("{}.cell", mod_name)))
        } else {
            let with_ext = if !import_path.ends_with(".cell") {
                format!("{}.cell", import_path)
            } else {
                import_path.clone()
            };
            import_roots(base_dir).iter()
                .flat_map(|root| [root.join(&with_ext), root.join(import_path)])
                .find(|p| p.exists())
                .unwrap_or_else(|| base_dir.join(&with_ext))
        };

        if full_path.is_dir() {
            if let Ok(entries) = fs::read_dir(&full_path) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().map_or(false, |e| e == "cell") {
                        import_file(program, &path);
                    }
                }
            }
        } else {
            import_file(program, &full_path);
        }
    }
    // a `flesh` one file declares for a `skeleton` of another
    crate::checker::flesh::attach(program);
    // the whole program is here: check its nominal types, then erase them
    if IMPORT_DEPTH.with(|d| d.get()) == 0 {
        crate::checker::nominal::prepare(program);
        // the law (RFC 0003): the guards its formal rules give the signals
        // bound to their actions — for every command that loads the program
        crate::checker::law::derive(program, &crate::project::root(base_path));
    }
}

fn resolve_pkg_path(base_dir: &Path, pkg_name: &str) -> PathBuf {
    let candidates = [
        base_dir.join(".soma_env/packages").join(pkg_name),
        PathBuf::from(".soma_env/packages").join(pkg_name),
        base_dir.join("packages").join(pkg_name),
    ];
    for (i, c) in candidates.iter().enumerate() {
        if c.exists() {
            // an installed package must be what soma.lock pinned (a
            // tampered .soma_env copy ran; the lock's hash was decorative)
            if i < 2 {
                let lock_path = base_dir.join("soma.lock");
                if let Ok(lock) = crate::pkg::lock::LockFile::load(&lock_path) {
                    // the name as the lock knows it: `use MATHX` opened the same
                    // files on a case-insensitive disk and skipped the check
                    let entry = lock.get(pkg_name).or_else(|| lock.packages.values().find(|l| l.name.eq_ignore_ascii_case(pkg_name)));
                    if lock_path.exists() && entry.is_none() {
                        eprintln!("error: package '{}' is installed in {} but not in soma.lock — run `soma install`", pkg_name, c.display());
                        fatal_exit();
                    }
                    if let Some(want) = entry.and_then(|l| l.content_sha256.clone().map(|h| (h, l.files.clone()))) {
                        let got = crate::pkg::resolver::content_sha256(c, &want.1);
                        let mut listed = want.1.clone();
                        listed.sort();
                        let present = crate::pkg::resolver::installed_cell_files(c);
                        if present != listed {
                            eprintln!("error: package '{}' in {} holds files soma.lock does not list ({}) — run `soma install` to restore it",
                                pkg_name, c.display(), present.iter().filter(|f| !listed.contains(f)).cloned().collect::<Vec<_>>().join(", "));
                            fatal_exit();
                        }
                        if got != want.0 {
                            eprintln!("error: package '{}' in {} differs from soma.lock (sha256 {}… recorded, {}… on disk) — it was modified after `soma install`; run `soma install` to restore it, or re-lock on purpose",
                                pkg_name, c.display(), &want.0[..12.min(want.0.len())], &got[..12]);
                            fatal_exit();
                        }
                    }
                }
            }
            return c.clone();
        }
    }
    // `use helper` with helper.cell beside the program — or in the folders
    // above, up to the project's soma.toml: a test in tests/ uses the program
    if let Some(found) = import_roots(base_dir).iter().map(|root| root.join(format!("{}.cell", pkg_name))).find(|p| p.exists()) { return found; }
    eprintln!("error: `use {}` — no file {}.cell beside the program, no lib/{}.cell (`use lib::{}`), and no installed package '{}' (`soma install`)",
        pkg_name, pkg_name, pkg_name, pkg_name, pkg_name);
    fatal_exit();
}

fn import_file(program: &mut ast::Program, path: &PathBuf) {
    if !IMPORTED.with(|s| s.borrow_mut().insert(canonical(path))) { return; }
    let source = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: cannot import '{}': {}", path.display(), e);
            fatal_exit();
        }
    };
    let file_str = path.display().to_string();
    let mut tokens = lex_with_location(&source, Some(&file_str));
    // its spans point into ITS text (see IMPORT_SPAN_BASE)
    let base = crate::interpreter::register_import_source(&file_str, &source);
    for t in tokens.iter_mut() { t.span.start += base; t.span.end += base; }
    let mut imported = parse_with_location(tokens, Some(&source), Some(&file_str));
    IMPORT_DEPTH.with(|d| d.set(d.get() + 1));
    resolve_imports(&mut imported, path);
    IMPORT_DEPTH.with(|d| d.set(d.get() - 1));
    // an imported file's own test cells are ITS tests (`soma test lib/m.cell`):
    // run from the importer they reported the importer's file and lines
    imported.cells.retain(|c| !matches!(c.node.kind, ast::CellKind::Test));
    program.cells.extend(imported.cells);
}

/// Load meta-cells (property, checker, type) from the user's program into the registry.
pub fn load_meta_cells_from_program(program: &ast::Program, registry: &mut Registry, _path: &PathBuf) {
    for cell in &program.cells {
        match cell.node.kind {
            ast::CellKind::Property | ast::CellKind::Checker | ast::CellKind::Type
            | ast::CellKind::Backend | ast::CellKind::Builtin | ast::CellKind::Test => {
                if let Err(e) = register_cell_from_ast(registry, &cell.node) {
                    eprintln!("warning: failed to register {}: {}", cell.node.name, e);
                }
            }
            ast::CellKind::Cell | ast::CellKind::Agent | ast::CellKind::Flesh => {}
        }
    }
}

fn register_cell_from_ast(registry: &mut Registry, cell: &ast::CellDef) -> Result<(), String> {
    match cell.kind {
        ast::CellKind::Property => {
            let mut def = registry::PropertyDef {
                name: cell.name.clone(),
                contradicts: std::collections::HashSet::new(),
                implies: std::collections::HashSet::new(),
                requires: std::collections::HashSet::new(),
                mutex_group: None,
                has_params: false,
                promises: Vec::new(),
            };

            for section in &cell.sections {
                match &section.node {
                    ast::Section::Face(face) => {
                        for decl in &face.declarations {
                            match &decl.node {
                                ast::FaceDecl::Promise(p) => {
                                    if let ast::Constraint::Descriptive(s) = &p.constraint.node {
                                        def.promises.push(s.clone());
                                    }
                                }
                                ast::FaceDecl::Given(_) => {
                                    def.has_params = true;
                                }
                                _ => {}
                            }
                        }
                    }
                    ast::Section::Rules(rules) => {
                        for rule in &rules.rules {
                            match &rule.node {
                                ast::Rule::Contradicts(names) => {
                                    def.contradicts.extend(names.iter().cloned());
                                }
                                ast::Rule::Implies(names) => {
                                    def.implies.extend(names.iter().cloned());
                                }
                                ast::Rule::Requires(names) => {
                                    def.requires.extend(names.iter().cloned());
                                }
                                ast::Rule::MutexGroup(group) => {
                                    def.mutex_group = Some(group.clone());
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }

            if let Some(ref group) = def.mutex_group {
                registry
                    .mutex_groups
                    .entry(group.clone())
                    .or_default()
                    .push(def.name.clone());
            }

            let name = def.name.clone();
            let contradicts: Vec<String> = def.contradicts.iter().cloned().collect();
            registry.properties.insert(name.clone(), def);

            for other_name in &contradicts {
                if let Some(other_def) = registry.properties.get_mut(other_name) {
                    other_def.contradicts.insert(name.clone());
                }
            }

            Ok(())
        }
        ast::CellKind::Checker => {
            let mut def = registry::CheckerDef {
                name: cell.name.clone(),
                promises: Vec::new(),
                check_body: Vec::new(),
            };

            for section in &cell.sections {
                match &section.node {
                    ast::Section::Face(face) => {
                        for decl in &face.declarations {
                            if let ast::FaceDecl::Promise(p) = &decl.node {
                                if let ast::Constraint::Descriptive(s) = &p.constraint.node {
                                    def.promises.push(s.clone());
                                }
                            }
                        }
                    }
                    ast::Section::Rules(rules) => {
                        for rule in &rules.rules {
                            if let ast::Rule::Check(body) = &rule.node {
                                def.check_body = body.clone();
                            }
                        }
                    }
                    _ => {}
                }
            }

            registry.checkers.push(def);
            Ok(())
        }
        ast::CellKind::Backend => {
            let mut def = registry::BackendDef {
                name: cell.name.clone(),
                matches: Vec::new(),
                native_impl: None,
                promises: Vec::new(),
            };
            for section in &cell.sections {
                if let ast::Section::Rules(rules) = &section.node {
                    for rule in &rules.rules {
                        match &rule.node {
                            ast::Rule::Matches(props) => def.matches.push(props.clone()),
                            ast::Rule::Native(name) => def.native_impl = Some(name.clone()),
                            _ => {}
                        }
                    }
                }
            }
            registry.backends.push(def);
            Ok(())
        }
        ast::CellKind::Builtin => {
            let mut def = registry::BuiltinDef {
                name: cell.name.clone(),
                native_impl: None,
                promises: Vec::new(),
            };
            for section in &cell.sections {
                if let ast::Section::Rules(rules) = &section.node {
                    for rule in &rules.rules {
                        if let ast::Rule::Native(name) = &rule.node {
                            def.native_impl = Some(name.clone());
                        }
                    }
                }
            }
            registry.builtins.insert(def.name.clone(), def);
            Ok(())
        }
        _ => Ok(()),
    }
}

/// A `{` opened inside a string literal with a `"` before its `}`:
/// `"id-{pad_left(x, 4, "0")}"` — the inner quote ends the string.
fn quote_inside_interpolation(line: &str) -> bool {
    let b: Vec<char> = line.chars().collect();
    let mut in_str = false;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if in_str {
            if c == '\\' { i += 2; continue; }
            if c == '"' { in_str = false; }
            else if c == '{' {
                if let Some(close) = b[i..].iter().position(|&x| x == '}') {
                    if b[i..i + close].contains(&'"') { return true; }
                }
            }
        } else if c == '"' { in_str = true; }
        i += 1;
    }
    false
}
