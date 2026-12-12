//! The shape of an output in a role (RFC 0009): the verdict first, the body
//! under a budget, what was cut and the command that gives it, what was not
//! judged, and last the command to run next — or `stop`.
//!
//! Each command is run as it always was (`front::inner`), preferably with
//! `--json`, and what it answered is laid out here. Nothing is judged
//! here: a number on a first line is the number the command gave.

use std::collections::{BTreeMap, BTreeSet};
use serde_json::{json, Value};

use crate::front::{self, budget_of, inner, tokens, Ctx};

pub enum Next {
    /// what follows `soma`, and why
    Run(String, String),
    /// what waits, and for whom
    Stop(String),
}

pub struct Out {
    pub verdict: String,
    /// printed in this order while the budget lasts
    pub blocks: Vec<String>,
    /// printed whatever the budget: counts, one line each
    pub always: Vec<String>,
    /// what was left out on purpose: (what, how many, the command that gives it)
    pub cuts: Vec<(String, usize, String)>,
    /// what the blocks are, for the line that says how many the budget cut
    pub unit: &'static str,
    /// the command that gives what the budget cut
    pub more: String,
    pub not_judged: String,
    pub next: Next,
    pub exit: i32,
    /// the command's own fields, for `--json`
    pub data: Value,
    /// the key of its budget
    pub key: &'static str,
}

impl Out {
    fn new(key: &'static str, verdict: String) -> Out {
        Out { verdict, blocks: Vec::new(), always: Vec::new(), cuts: Vec::new(), unit: "lines", more: String::new(), not_judged: String::new(), next: Next::Run("next".to_string(), String::new()), exit: 0, data: json!({}), key }
    }
}

fn clip(s: &str, max: usize) -> String {
    let one = s.lines().next().unwrap_or("").trim();
    if one.chars().count() <= max { one.to_string() } else { format!("{}…", one.chars().take(max - 1).collect::<String>()) }
}

fn strip(line: &[String], flags: &[&str], valued: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < line.len() {
        if flags.contains(&line[i].as_str()) { i += 1; continue; }
        if valued.contains(&line[i].as_str()) { i += 2; continue; }
        out.push(line[i].clone());
        i += 1;
    }
    out
}

fn opt(rest: &[String], name: &str) -> Option<String> { rest.iter().position(|a| a == name).and_then(|i| rest.get(i + 1).cloned()) }
fn flag(rest: &[String], name: &str) -> bool { rest.iter().any(|a| a == name) }
fn parse(out: &str) -> Option<Value> { out.find(['{', '[']).and_then(|i| serde_json::from_str(&out[i..]).ok()) }
/// The three names closest to one that does not exist: a shared beginning first, then a shared part.
fn closest(target: &str, names: &[String]) -> Vec<String> {
    let t = target.to_lowercase();
    let score = |n: &String| {
        let l = n.to_lowercase();
        let prefix = l.chars().zip(t.chars()).take_while(|(a, b)| a == b).count();
        let inside = if l.contains(&t) || t.contains(&l) { 2 } else { 0 };
        (prefix + inside, std::cmp::Reverse((l.len() as i64 - t.len() as i64).abs()))
    };
    let mut ranked: Vec<&String> = names.iter().filter(|n| score(n).0 > 0).collect();
    ranked.sort_by(|a, b| score(b).cmp(&score(a)).then(a.cmp(b)));
    ranked.dedup();
    ranked.into_iter().take(3).cloned().collect()
}

fn unknown(key: &'static str, what: &str, target: &str, names: &[String], quote: bool) -> Out {
    let near = closest(target, names);
    let shown = |n: &String| if quote { format!("\"{}\"", n) } else { n.clone() };
    let mut out = Out::new(key, format!("no {} {} — {}", what, if quote { format!("\"{}\"", target) } else { format!("`{}`", target) },
        if near.is_empty() { "nothing close to it".to_string() } else { format!("the closest: {}", near.iter().map(shown).collect::<Vec<_>>().join(", ")) }));
    out.exit = 2;
    out
}

fn plural(n: usize, one: &str, many: &str) -> String { format!("{} {}", n, if n == 1 { one } else { many }) }
/// The targets of a line: what is neither an option, its value, nor the program.
fn targets(ctx: &Ctx, rest: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let a = &rest[i];
        if a.starts_with("--") { if ["--law", "--module", "--cell", "--code", "--verdict", "--because", "--piece", "--signal", "--quote", "--case", "--depth", "--trace", "--expect", "--body-file", "--affected"].contains(&a.as_str()) { i += 1; } }
        else if a != &ctx.file && a != "." && !a.ends_with(".cell") { out.push(a.clone()); }
        i += 1;
    }
    out
}

/// Runs the command of a role and prints it in its shape. Never returns.
pub fn run(ctx: &Ctx, agent: &str, typed: &str, line: &[String], rest: &[String]) -> ! {
    // a folded name, typed in a role: it runs, under the name of its command
    let out = match agent {
        "check" if typed == "check" && !flag(rest, "--unstated") && !flag(rest, "--fix") && !flag(rest, "--target") => check(ctx, line, rest),
        "verify" if !flag(rest, "--rules") => verify(ctx, line, rest),
        "test" => test(ctx, line, rest),
        "next" if typed == "next" && flag(rest, "--wave") => wave(ctx, rest),
        "next" if typed == "next" && !flag(rest, "--list") => next(ctx, rest),
        "next" => list(ctx, line),
        "law" if typed == "law" => law(ctx, line, rest),
        "skeleton" if typed == "skeleton" && !flag(rest, "--refs") => skeleton(ctx, line, rest),
        "fill" => fill(ctx, line, rest),
        "review" => review(ctx, line, rest),
        "refute" => { let mut o = text(ctx, "docs", line, false); o.exit = o.data["inner_exit"].as_i64().unwrap_or(0) as i32; o }
        "docs" => docs(ctx, line),
        "module" => {
            let mut o = text(ctx, "module", line, false);
            if let (Some(name), true) = (targets(ctx, rest).first(), o.verdict.contains("no law `")) {
                let (laws, _, _) = inner(&["law".to_string(), ctx.root.as_ref().map(|r| r.display().to_string()).unwrap_or_else(|| ".".to_string()), "--modules".to_string(), "--json".to_string()], false);
                let names: Vec<String> = parse(&laws).map(|v| v["laws"].as_array().into_iter().flatten().filter_map(|l| l["name"].as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
                o = unknown("module", "law", name, &names, false);
            }
            if !ctx.role.as_deref().is_some_and(|r| r == "loi") && o.exit == 1 { o.exit = 0; }
            o
        }
        _ => text(ctx, "docs", line, false),
    };
    emit(ctx, agent, rest, out)
}

fn emit(ctx: &Ctx, cmd: &str, rest: &[String], mut out: Out) -> ! {
    let budget = budget_of(ctx, out.key);
    let tag = ctx.role.as_ref().map(|r| format!("[{}] ", r)).unwrap_or_default();
    let first = format!("{}{}: {}", tag, cmd, clip(&out.verdict, 120usize.saturating_sub(tag.chars().count() + cmd.len() + 2)));
    let mut body: Vec<String> = Vec::new();
    let mut used = tokens(&first) + out.always.iter().map(|a| tokens(a)).sum::<usize>();
    let mut left = 0;
    for b in &out.blocks {
        if left == 0 && used + tokens(b) <= budget { used += tokens(b); body.push(b.clone()); } else { left += 1; }
    }
    if left > 0 {
        let more = if out.more.is_empty() { format!("{} {} --full", ctx.soma(), cmd) } else { out.more.clone() };
        out.cuts.insert(0, (out.unit.to_string(), left, more));
    }
    let (next_line, next_json) = match &out.next {
        Next::Run(c, why) => (format!("next: {} {}", ctx.soma(), c), json!({"command": format!("{} {}", ctx.soma(), c), "why": why, "stop": false})),
        Next::Stop(what) => (format!("next: stop — {}", what), json!({"command": Value::Null, "why": what, "stop": true})),
    };
    let size;
    if ctx.json {
        let mut doc = match out.data { Value::Object(m) => m, other => { let mut m = serde_json::Map::new(); m.insert("answer".to_string(), other); m } };
        doc.remove("inner_exit");
        doc.insert("schema".to_string(), json!(format!("soma.{}/2", cmd)));
        doc.insert("role".to_string(), json!(ctx.role));
        doc.insert("exit".to_string(), json!(out.exit));
        doc.insert("verdict".to_string(), json!(clip(&out.verdict, 200)));
        doc.insert("not_judged".to_string(), json!(out.not_judged));
        doc.insert("cut".to_string(), json!(out.cuts.iter().map(|(w, n, c)| json!({"what": w, "count": n, "command": c})).collect::<Vec<_>>()));
        doc.insert("next".to_string(), next_json);
        if !doc.contains_key("text") { doc.insert("text".to_string(), json!(body.join("\n"))); }
        let printed = serde_json::to_string_pretty(&Value::Object(doc)).unwrap_or_default();
        size = tokens(&printed);
        println!("{}", printed);
    } else {
        let mut lines = vec![first];
        lines.extend(body);
        lines.extend(out.always.iter().cloned());
        for (what, n, command) in &out.cuts { lines.push(format!("cut: {} more {} — {}", n, what, command)); }
        if !out.not_judged.is_empty() { lines.push(format!("not judged: {}", clip(&out.not_judged, 200))); }
        if ctx.role.is_some() { lines.push(next_line); }
        let printed = lines.join("\n");
        size = tokens(&printed);
        println!("{}", printed);
    }
    front::journal(ctx, cmd, rest, out.exit, size, !out.cuts.is_empty(), None);
    std::process::exit(out.exit)
}

/// A command whose text is kept as it is: its first line is the verdict, the rest goes under the budget.
fn text(ctx: &Ctx, key: &'static str, line: &[String], stdin: bool) -> Out {
    let line = strip(line, if line.first().is_some_and(|c| c == "skeleton") { &[] } else { &["--full"] }, &[]);
    let (stdout, stderr, code) = inner(&line, stdin);
    let all = if stdout.trim().is_empty() { stderr.clone() } else { stdout.clone() };
    let mut lines = all.lines().filter(|l| !l.trim().is_empty() || true);
    let verdict = lines.by_ref().find(|l| !l.trim().is_empty()).unwrap_or("(nothing printed)").trim().to_string();
    let mut out = Out::new(key, verdict);
    out.blocks = lines.map(|l| l.to_string()).collect();
    while out.blocks.last().is_some_and(|l| l.trim().is_empty()) { out.blocks.pop(); }
    // a usage error of the command itself (clap: 2; the binary's own: 4)
    out.exit = match code { 0 => 0, 2 | 4 => 2, 3 => 3, _ => 1 };
    out.data = if ctx.json { parse(&stdout).unwrap_or_else(|| json!({"text": all})) } else { json!({}) };
    // the command answered in JSON: its verdict is the one it gives there,
    // not the first line of its text (`{`)
    if let Some(v) = out.data.get("verdict").and_then(|v| v.as_str()).map(|v| v.to_string()) { out.verdict = v; out.blocks.clear(); }
    if let Value::Object(m) = &mut out.data { m.insert("inner_exit".to_string(), json!(code)); }
    out
}

// ── check ────────────────────────────────────────────────────────────

fn not_judged_of(v: &Value) -> String {
    let n = &v["not_judged"];
    if n.is_null() { return String::new(); }
    let mut parts = vec![plural(n["rules_in_sentences"].as_u64().unwrap_or(0) as usize, "rule in a sentence", "rules in sentences")];
    let silent = n["silent_signals"].as_array().map(|a| a.len()).unwrap_or(0);
    if silent > 0 { parts.push(plural(silent, "silent signal", "silent signals")); }
    if let Some(p) = n["second_paths"].as_array() { if !p.is_empty() { parts.push(plural(p.len(), "second path", "second paths")); } }
    if let Some(m) = n["modules"].as_object() {
        for (key, one, many) in [("reentrant_flows", "re-entrant flow", "re-entrant flows"), ("fallible_listeners", "fallible listener", "fallible listeners"), ("copies_between_modules", "copy between modules", "copies between modules")] {
            let k = m.get(key).and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
            if k > 0 { parts.push(plural(k, one, many)); }
        }
    }
    parts.join("; ")
}

fn cell_of(message: &str) -> Option<String> {
    let start = message.find('`')? + 1;
    let end = message[start..].find('`')? + start;
    let name = &message[start..end];
    let cell = name.split('.').next()?;
    if cell.chars().next().is_some_and(|c| c.is_uppercase()) && cell.chars().all(|c| c.is_alphanumeric() || c == '_') { Some(cell.to_string()) } else { None }
}

fn diagnostic(d: &Value) -> String {
    let message = d["message"].as_str().unwrap_or("").trim_start_matches("error: ").trim_start_matches("warning: ");
    let level = d["level"].as_str().unwrap_or("error");
    let at = match (d["file"].as_str(), d["line"].as_u64()) { (Some(f), Some(l)) => format!("\n  --> {}:{}", f, l), _ => String::new() };
    format!("{}[{}]: {}{}", level, d["code"].as_str().unwrap_or(""), message, at)
}

/// The signal the role `chair` filled last, while it still fails or was just written.
fn last_fill(ctx: &Ctx) -> Option<(String, String, usize)> {
    let text = std::fs::read_to_string(ctx.root.as_ref()?.join(".soma").join("last_fill")).ok()?;
    let mut p = text.trim().split('\t');
    Some((p.next()?.to_string(), p.next().unwrap_or("").to_string(), p.next().and_then(|n| n.parse().ok()).unwrap_or(0)))
}

fn check(ctx: &Ctx, line: &[String], rest: &[String]) -> Out {
    let mut args = strip(line, &["--warnings", "--full", "--json"], &["--code", "--cell"]);
    args.push("--json".to_string());
    let (stdout, stderr, code) = inner(&args, false);
    let Some(v) = parse(&stdout).filter(|v| v.get("error_count").is_some()) else {
        let mut out = Out::new("check", format!("the program does not load — {}", clip(stderr.lines().find(|l| l.starts_with("error")).unwrap_or(stderr.lines().next().unwrap_or("")), 80)));
        out.blocks = stderr.lines().map(|l| l.to_string()).collect();
        // a program that is not there is a usage error; one that does not parse is a defect to correct
        let missing = !ctx.file.is_empty() && !std::path::Path::new(&ctx.file).exists();
        out.exit = if code == 4 || missing { 2 } else { 1 };
        out.next = Next::Run("check".to_string(), "after correcting what is said above".to_string());
        return out;
    };
    let empty = Vec::new();
    let errors: Vec<&Value> = v["errors"].as_array().unwrap_or(&empty).iter().collect();
    // one judge of the text: what `lint` says enters here, under its own name
    let (linted, _, _) = inner(&["lint".to_string(), ctx.file.clone(), "--json".to_string()], false);
    let lints: Vec<Value> = parse(&linted).map(|l| l["lints"].as_array().cloned().unwrap_or_default()).unwrap_or_default().into_iter().map(|l| {
        let code = l["code"].as_str().or(l["rule"].as_str()).or(l["kind"].as_str()).or(l["id"].as_str()).unwrap_or("lint").to_string();
        json!({"level": "warning", "code": if code.starts_with("lint") { code } else { format!("lint:{}", code) }, "message": l["message"].as_str().map(|m| m.to_string()).unwrap_or_else(|| l.to_string()), "file": l["file"], "line": l["line"]})
    }).collect();
    let warnings: Vec<&Value> = v["warnings"].as_array().unwrap_or(&empty).iter().chain(lints.iter()).collect();
    let holes = v["holes"].as_array().map(|a| a.len()).unwrap_or(0);
    front::CODES.with(|c| { let mut set: BTreeSet<String> = errors.iter().chain(warnings.iter()).filter_map(|d| d["code"].as_str().map(|s| s.to_string())).collect(); c.borrow_mut().extend(std::mem::take(&mut set)); });
    let said = |d: &Value| d["message"].as_str().unwrap_or("").to_string();
    // the perimeter: `--cell`, a code, or — for the role that fills bodies — the signal it filled last
    let cell = opt(rest, "--cell");
    let only_code = opt(rest, "--code");
    let focus: Option<String> = cell.clone().or_else(|| if ctx.role.as_deref() == Some("chair") && only_code.is_none() && !flag(rest, "--warnings") { last_fill(ctx).map(|(s, _, _)| s) } else { None });
    let inside = |d: &&&Value| match (&focus, &only_code) {
        (_, Some(c)) => d["code"].as_str() == Some(c.as_str()),
        (Some(f), _) => said(d).contains(&format!("`{}", f)) || said(d).contains(&format!("{}.", f)) || said(d).contains(&format!("{}`", f)),
        _ => true,
    };
    let mine: Vec<&Value> = errors.iter().filter(inside).cloned().collect();
    let elsewhere = errors.len() - mine.len();
    let mut out = Out::new("check", match &focus {
        Some(f) if only_code.is_none() => format!("{} in {} — {} elsewhere, {}", plural(mine.len(), "error", "errors"), f, plural(elsewhere, "error", "errors"), plural(warnings.len(), "warning", "warnings")),
        _ => format!("{}, {}, {}", plural(errors.len(), "error", "errors"), plural(warnings.len(), "warning", "warnings"), plural(holes, "hole", "holes")),
    });
    for e in &mine { out.blocks.push(diagnostic(e)); }
    if elsewhere > 0 { out.always.push(format!("elsewhere: {} — {} next", plural(elsewhere, "error", "errors"), ctx.soma())); }
    // the warnings, by code
    let shown: Vec<&Value> = warnings.iter().filter(|d| only_code.as_ref().is_none_or(|c| d["code"].as_str() == Some(c.as_str())) && cell.as_ref().is_none_or(|c| cell_of(&said(d)).as_deref() == Some(c.as_str()))).cloned().collect();
    let mut by_code: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
    for w in &shown { by_code.entry(w["code"].as_str().unwrap_or("").to_string()).or_default().push(w); }
    if flag(rest, "--warnings") || only_code.is_some() {
        for (c, list) in &by_code {
            if only_code.is_none() { out.blocks.push(format!("{} — {}", c, plural(list.len(), "warning", "warnings"))); }
            for w in list { out.blocks.push(diagnostic(w)); }
        }
        out.unit = "diagnostics";
    } else if focus.is_none() {
        for (c, list) in &by_code {
            let cells: BTreeSet<String> = list.iter().filter_map(|w| cell_of(&said(w))).collect();
            out.blocks.push(if list.len() == 1 { diagnostic(list[0]) } else {
                format!("{}\n  … and {} more of {} in {} — {} check --code {}", diagnostic(list[0]), list.len() - 1, c, plural(cells.len().max(1), "cell", "cells"), ctx.soma(), c)
            });
        }
        out.unit = "diagnostics";
    } else if !warnings.is_empty() {
        out.cuts.push((format!("warnings of {}", plural(by_code.len().max(1), "code", "codes")), warnings.len(), format!("{} check --warnings", ctx.soma())));
    }
    out.more = format!("{} check --full", ctx.soma());
    if let Some(l) = crate::commands::review::line_for_check(ctx) { out.always.insert(0, l); }
    out.not_judged = not_judged_of(&v);
    out.exit = if errors.is_empty() { 0 } else { 1 };
    out.next = if !mine.is_empty() { Next::Run("check".to_string(), "after correcting the first error above".to_string()) }
        else if ctx.role.as_deref() == Some("chair") && errors.is_empty() { Next::Run("test".to_string(), "the text holds: see what passes when it runs".to_string()) }
        else { Next::Run("next".to_string(), String::new()) };
    out.data = json!({ "errors": mine, "errors_elsewhere": elsewhere, "warnings_by_code": by_code.iter().map(|(c, l)| (c.clone(), json!(l.len()))).collect::<serde_json::Map<_, _>>(), "holes": holes, "focus": focus });
    out
}

// ── verify ───────────────────────────────────────────────────────────

fn verify(ctx: &Ctx, line: &[String], rest: &[String]) -> Out {
    let long = flag(rest, "--full");
    let mut args = strip(line, &["--full", "--summary"], &["--cell"]);
    let lean = rest.iter().any(|arg| arg == "--lean" || arg.starts_with("--lean="));
    if !long && !lean && !flag(rest, "--json") { args.push("--summary".to_string()); }
    let (stdout, stderr, code) = inner(&args, false);
    if flag(rest, "--json") {
        let mut out = Out::new("verify", if code == 0 { "verified".to_string() } else { "not verified".to_string() });
        out.data = parse(&stdout).unwrap_or(json!({"text": stdout}));
        out.exit = if code == 0 { 0 } else { 1 };
        return out;
    }
    let all: Vec<&str> = stdout.lines().chain(stderr.lines()).filter(|l| !l.trim().is_empty()).collect();
    let last = all.iter().rev().find(|l| l.contains("VERIFY") || l.starts_with("error")).or(all.last()).cloned().unwrap_or("(nothing printed)");
    let (verdict, not_judged) = last.split_once(" — fidelity not judged: ").unwrap_or((last, ""));
    let mut out = Out::new("verify", verdict.to_string());
    let cell = opt(rest, "--cell");
    let keep = |l: &&&str| cell.as_ref().is_none_or(|c| l.contains(c.as_str()));
    let body: Vec<&&str> = all.iter().filter(|l| **l != last).filter(keep).collect();
    let proven = body.iter().filter(|l| l.contains('✓')).count();
    for mark in ['✗', '⚠'] { for l in body.iter().filter(|l| l.contains(mark)) { out.blocks.push(l.to_string()); } }
    for l in body.iter().filter(|l| !l.contains('✗') && !l.contains('⚠') && !l.contains('✓')) { out.blocks.push(l.to_string()); }
    if long { for l in body.iter().filter(|l| l.contains('✓')) { out.blocks.push(l.to_string()); } }
    else if proven > 0 { out.always.push(format!("{} proven (✓), not printed — {} verify --full", proven, ctx.soma())); }
    out.not_judged = not_judged.split(", ").take(3).collect::<Vec<_>>().join(", ");
    out.more = format!("{} verify --full", ctx.soma());
    out.exit = if code == 0 { 0 } else { 1 };
    out.next = if code == 0 { Next::Run("next".to_string(), String::new()) } else { Next::Run("verify".to_string(), "after correcting what the first ✗ says".to_string()) };
    out
}

// ── test ─────────────────────────────────────────────────────────────

fn test(ctx: &Ctx, line: &[String], rest: &[String]) -> Out {
    let mut args = strip(line, &["--passed", "--full", "--json"], &["--cell"]);
    args.push("--json".to_string());
    let (stdout, stderr, code) = inner(&args, false);
    let Some(v) = parse(&stdout) else {
        let mut out = Out::new("test", format!("the tests did not run — {}", clip(stderr.lines().next().unwrap_or(""), 80)));
        out.blocks = stderr.lines().map(|l| l.to_string()).collect();
        out.exit = 1;
        out.next = Next::Run("check".to_string(), "a program that fails `check` is not tested".to_string());
        return out;
    };
    // one file, or the files of a module (`--module`, `--affected`), or of a folder
    let files: Vec<&Value> = match v["files"].as_array() { Some(f) => f.iter().map(|x| if x["report"].is_object() { &x["report"] } else { x }).collect(), None => vec![&v] };
    let cell = opt(rest, "--cell");
    let mut records: Vec<&Value> = Vec::new();
    let mut broken: Vec<String> = Vec::new();
    for f in &files {
        if let Some(e) = f["error"].as_str() { if f["total"].as_u64().unwrap_or(0) == 0 && e != "no test cells found" { broken.push(format!("{}: {}", f["file"].as_str().unwrap_or(""), e)); } }
        for r in f["results"].as_array().into_iter().flatten() {
            if cell.as_ref().is_none_or(|c| r["rule"].as_str().unwrap_or("").contains(&format!("{}.", c))) { records.push(r); }
        }
    }
    let passed: Vec<&&Value> = records.iter().filter(|r| r["status"] == "pass").collect();
    let failed: Vec<&&Value> = records.iter().filter(|r| r["status"] == "fail").collect();
    // a file that did not run takes its tests out of the count: said first
    let mut out = Out::new("test", format!("{}{}: {} passed, {} failed", if broken.is_empty() { String::new() } else { format!("{} did not run, {} tests are not counted — of the rest, ", plural(broken.len(), "file", "files"), if broken.len() == 1 { "its" } else { "their" }) }, plural(passed.len() + failed.len(), "assertion", "assertions"), passed.len(), failed.len()));
    for b in &broken { out.blocks.push(format!("did not run — {}", b)); }
    for r in &failed {
        out.blocks.push(format!("FAIL {} — {}\n  {}{}", r["cell"].as_str().unwrap_or(""), r["rule"].as_str().unwrap_or(""), r["message"].as_str().unwrap_or(""), r["line"].as_u64().map(|l| format!("  (line {})", l)).unwrap_or_default()));
    }
    if flag(rest, "--passed") { for r in &passed { out.blocks.push(format!("pass {} — {}", r["cell"].as_str().unwrap_or(""), clip(r["rule"].as_str().unwrap_or(""), 110))); } }
    else if !passed.is_empty() { out.always.push(format!("{} passed, not printed — {} test --passed", passed.len(), ctx.soma())); }
    out.unit = "results";
    out.more = format!("{} test --full", ctx.soma());
    out.not_judged = "what no test exercises".to_string();
    out.exit = if failed.is_empty() && broken.is_empty() && (code == 0 || !records.is_empty() || files.len() > 1) { 0 } else { 1 };
    if failed.is_empty() && broken.is_empty() && records.is_empty() { out.verdict = "no test ran".to_string(); out.exit = if code == 0 { 0 } else { 1 }; }
    out.next = if out.exit == 0 { Next::Run("next".to_string(), String::new()) } else { Next::Run("test".to_string(), "after correcting the first failure above".to_string()) };
    out.data = json!({ "passed": passed.len(), "failed": failed.len(), "failures": failed, "did_not_run": broken });
    out
}

// ── next ─────────────────────────────────────────────────────────────

fn setup_gaps(ctx: &Ctx) -> usize {
    let dir = ctx.root.as_ref().map(|r| r.display().to_string()).unwrap_or_else(|| ".".to_string());
    let (stdout, _, _) = inner(&["doctor".to_string(), dir, "--json".to_string()], false);
    parse(&stdout).map(|v| v["checks"].as_array().map(|c| c.iter().filter(|x| x["ok"] == false && ["agent-block", "skill", "hook"].contains(&x["name"].as_str().unwrap_or(""))).count()).unwrap_or(0)).unwrap_or(0)
}

fn brief_size(ctx: &Ctx, signal: &str) -> usize {
    let (stdout, _, _) = inner(&["skeleton".to_string(), ctx.file.clone(), signal.to_string()], false);
    tokens(&stdout).min(budget_of(ctx, "brief"))
}

// ── handing work to agents (RFC 0010): claims and waves ──

fn claims_path(ctx: &Ctx) -> Option<std::path::PathBuf> { ctx.root.as_ref().map(|r| r.join(".soma").join("claims.json")) }

/// target -> the agent that took it
fn claims(ctx: &Ctx) -> BTreeMap<String, String> {
    claims_path(ctx).and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save_claims(ctx: &Ctx, c: &BTreeMap<String, String>) {
    if let Some(p) = claims_path(ctx) { let _ = std::fs::create_dir_all(p.parent().unwrap()); let _ = std::fs::write(p, serde_json::to_string_pretty(c).unwrap_or_default()); }
}

/// The holes that can be written at once: none of the holes it calls is still open, and one a cell
/// (a body is written into the flesh of its cell: two agents on one cell would write one file).
fn hole_wave(ctx: &Ctx) -> (Vec<String>, usize) {
    let (holes, _, _) = inner(&["holes".to_string(), ctx.file.clone(), "--json".to_string()], false);
    let v = parse(&holes).unwrap_or(json!({}));
    let all: Vec<&Value> = v["holes"].as_array().into_iter().flatten().collect();
    let open: BTreeSet<&str> = all.iter().filter_map(|h| h["signal"].as_str()).collect();
    let mut cells: BTreeSet<String> = BTreeSet::new();
    let mut out = Vec::new();
    for h in &all {
        let who = h["signal"].as_str().unwrap_or("");
        if h["after"].as_array().into_iter().flatten().any(|a| a.as_str().is_some_and(|a| open.contains(a) && a != who)) { continue; }
        if cells.insert(h["cell"].as_str().unwrap_or("").to_string()) { out.push(who.to_string()); }
    }
    (out, all.len())
}

/// The item an agent takes: the one it already holds if it is still open, else the first free one
/// of `candidates`; recorded. A claim on what is no longer open (done) is dropped.
fn take(ctx: &Ctx, name: &str, open: &[String], candidates: &[String]) -> Option<String> {
    let mut c = claims(ctx);
    c.retain(|t, _| open.contains(t));
    let mine = c.iter().find(|(_, n)| *n == name).map(|(t, _)| t.clone());
    let pick = mine.or_else(|| candidates.iter().find(|t| !c.contains_key(*t)).cloned());
    if let Some(t) = &pick { c.insert(t.clone(), name.to_string()); }
    save_claims(ctx, &c);
    pick
}

/// `soma next --wave`: what agents of a role can do at once, and the line to hand each of them.
fn wave(ctx: &Ctx, rest: &[String]) -> Out {
    let role = ctx.role.clone().unwrap_or_default();
    let taken = claims(ctx);
    let (items, total, what): (Vec<String>, usize, &str) = match role.as_str() {
        "chair" => { let (w, t) = hole_wave(ctx); (w, t, "holes") }
        "relecteur" => { let (rules, verdicts) = crate::commands::review::state(ctx); let open: Vec<String> = rules.iter().filter(|(id, _)| !verdicts.contains_key(id)).map(|(id, _)| id.clone()).collect(); let n = open.len(); (open, n, "rules with no verdict") }
        _ => {
            let mut out = Out::new("next", format!("a wave is handed to agents of role chair or relecteur — role {} has one queue, done in order", if role.is_empty() { "(none)" } else { &role }));
            out.always.push(format!("  the holes: {} next --for chair --wave; the rules to read: {} next --for relecteur --wave", ctx.soma().replace(&format!(" --role {}", role), ""), ctx.soma().replace(&format!(" --role {}", role), "")));
            out.exit = 2;
            out.next = Next::Run("next".to_string(), String::new());
            return out;
        }
    };
    let free: Vec<&String> = items.iter().filter(|t| !taken.contains_key(*t)).collect();
    let held = taken.keys().filter(|t| items.contains(t)).count();
    let mut out = Out::new("next", format!("{} can be done at once by agents of role {} ({} open in all{})", plural(free.len(), "item", "items"), role, plural(total, what.trim_end_matches('s'), what), if held == 0 { String::new() } else { format!(", {} taken", held) }));
    for t in &free { out.blocks.push(format!("  {}", t)); }
    if role == "chair" { out.always.push("  (no hole here calls a hole still open, and one a cell: each agent writes the flesh of its own cell)".to_string()); }
    let line = format!("soma --role {} next --claim <name>", role);
    out.always.push(format!("  hand each agent this line, with its own name: `{}` — it takes one item and keeps it until it is done; run again, it takes the next", line));
    out.data = json!({"role": role, "items": free, "open": total, "taken": taken, "command": line});
    out.unit = "items";
    out.next = if free.is_empty() { Next::Stop(format!("nothing to hand out now{}", if total > 0 { " — what is open waits for what it calls, or is taken" } else { "" })) }
        else { Next::Run("next --claim <name>".to_string(), format!("start {} agent(s) of role {}, each with its own name", free.len(), role)) };
    let _ = rest;
    out
}

fn stop(out: &mut Out, exit: i32, lines: Vec<String>, what: &str) {
    out.exit = exit;
    for l in lines { out.always.push(format!("  {}", l)); }
    out.next = Next::Stop(what.to_string());
}

thread_local! {
    /// `next --claim <name>`: the agent that takes what `next` hands out
    static CLAIM: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

fn next(ctx: &Ctx, rest: &[String]) -> Out {
    CLAIM.with(|c| *c.borrow_mut() = opt(rest, "--claim"));
    let role = ctx.role.clone().unwrap_or_default();
    let gaps = if ctx.role.is_some() { setup_gaps(ctx) } else { 0 };
    let setup = (gaps > 0).then(|| format!("setup: {} — the owner runs soma init --agent", plural(gaps, "gap", "gaps")));
    let mut out = match role.as_str() {
        "relecteur" => next_reader(ctx),
        "refutateur" => next_refuter(ctx),
        "loi" => next_law(ctx),
        _ => next_program(ctx, rest, &role),
    };
    if let Some(s) = setup {
        // the installation is not an agent's task: one line, and exit 3 only when nothing else is left
        out.always.push(format!("  {}", s));
        if matches!(out.next, Next::Stop(_)) && out.exit == 0 && out.verdict.starts_with("stop") { out.exit = 3; }
    }
    out.key = "next";
    out
}

/// The roles that write the program: the queue of `soma next`, read for the role.
fn next_program(ctx: &Ctx, rest: &[String], role: &str) -> Out {
    let mut args = vec!["next".to_string(), ctx.file.clone(), "--json".to_string()];
    for name in ["--cell", "--law", "--module"] { if let Some(v) = opt(rest, name) { args.push(if name == "--module" { "--law".to_string() } else { name.to_string() }); args.push(v); } }
    let me = std::env::current_exe().ok();
    let answer = me.and_then(|me| std::process::Command::new(me).args(&args).env("SOMA_INNER", "1").env("SOMA_NEXT_NO_SETUP", "1").env_remove("SOMA_ROLE").stdin(std::process::Stdio::null()).output().ok());
    let stdout = answer.as_ref().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    let Some(v) = parse(&stdout) else {
        let mut out = Out::new("next", "the program could not be read".to_string());
        out.blocks = answer.map(|o| String::from_utf8_lossy(&o.stderr).lines().map(|l| l.to_string()).collect()).unwrap_or_default();
        out.exit = 1;
        out.next = Next::Run("check".to_string(), "it says why".to_string());
        return out;
    };
    let (mut kind, mut target, mut reason) = (v["kind"].as_str().unwrap_or(""), v["target"].as_str().unwrap_or("").to_string(), v["reason"].as_str().unwrap_or("").to_string());
    // a test that fails while a signal has no body yet: the body first (a hole is not a defect)
    if role == "chair" && kind == "law" && reason.contains("fails") {
        let (holes, _, _) = inner(&["holes".to_string(), ctx.file.clone(), "--json".to_string()], false);
        if let Some(first) = parse(&holes).and_then(|h| h["holes"].as_array().and_then(|l| l.first().cloned())) {
            let total = parse(&holes).and_then(|h| h["total_holes"].as_u64()).unwrap_or(1);
            kind = "hole";
            target = first["signal"].as_str().unwrap_or("").to_string();
            reason = format!("the first of {} in the order they are written; a test fails while it has no body", plural(total as usize, "hole", "holes"));
        }
    }
    // what the law holds against the STRUCTURE (a binding, a `maps`, a term) is not role chair's: a hole first, else the architect
    // (and so is what the skeleton does not state, and what `verify` refuses: `verify` is not a command of role chair)
    if role == "chair" && ((kind == "law" && !reason.contains("test")) || kind == "skeleton" || kind == "verify") {
        let (holes, _, _) = inner(&["holes".to_string(), ctx.file.clone(), "--json".to_string()], false);
        match parse(&holes).and_then(|h| h["holes"].as_array().and_then(|l| l.first().cloned())) {
            Some(first) => { kind = "hole"; target = first["signal"].as_str().unwrap_or("").to_string(); reason = "the next hole in the order they are written".to_string(); }
            None => {
                let mut out = Out::new("next", "stop — nothing for role chair".to_string());
                let what = format!("waits for the architect: {}", clip(&reason, 200));
                out.data = json!({"kind": kind, "target": target, "reason": reason, "command": Value::Null, "then": Value::Null, "for": "architect", "open_questions": 0, "stop": true, "waits_for": {"who": "architect", "what": what}, "reading": Value::Null});
                stop(&mut out, 3, vec![what], "report the line above, then wait");
                return out;
            }
        }
    }
    // `--claim`: an agent among several takes a hole of its own, before what all of them would share
    if role == "chair" && opt(rest, "--claim").is_some() && !["load", "question", "laws"].contains(&kind) && !(kind == "check" && !reason.contains("hole")) {
        let (wave, total) = hole_wave(ctx);
        if total > 0 && !wave.is_empty() { kind = "hole"; }
    }
    // the bodies and their tests are role chair's: for the role that writes skeletons they are what is left for others
    if role == "squelette" && kind == "law" && (reason.contains("fails") || reason.contains("has no test") || reason.contains("no body")) { kind = "hole"; }
    let questions = v["open_questions"].as_u64().unwrap_or(0) as usize;
    let waiting = (questions > 0).then(|| format!("waits for the owner: {} on the law ({} law --questions)", plural(questions, "question", "questions"), "soma"));
    let mut out = Out::new("next", String::new());
    out.data = json!({ "kind": kind, "target": target, "reason": reason, "command": Value::Null, "then": v["then"], "for": v["for"], "open_questions": questions, "stop": false, "waits_for": Value::Null, "reading": Value::Null });
    let set = |out: &mut Out, key: &str, val: Value| { if let Value::Object(m) = &mut out.data { m.insert(key.to_string(), val); } };
    match kind {
        "complete" => {
            out.verdict = format!("complete — {}", clip(&reason, 100));
            stop(&mut out, 0, waiting.clone().into_iter().collect(), "nothing to do");
            set(&mut out, "stop", json!(true));
            if let Some(l) = crate::commands::review::line_for_check(ctx) { out.not_judged = l.trim_start_matches("fidelity: ").to_string(); }
        }
        "question" | "laws" => {
            out.verdict = format!("stop — nothing for role {}", if role.is_empty() { "an agent" } else { role });
            let what = if kind == "laws" { format!("waits for the owner of the law: {}", clip(&reason, 150)) } else { waiting.clone().unwrap_or_else(|| format!("waits for the owner: {}", clip(&reason, 150))) };
            set(&mut out, "waits_for", json!({"who": "owner", "what": what}));
            set(&mut out, "stop", json!(true));
            stop(&mut out, 3, vec![what], "report the line above, then wait");
        }
        "load" => {
            out.verdict = format!("the program does not load — {}", clip(&reason, 90));
            out.exit = 1;
            out.next = Next::Run("check".to_string(), "it says where".to_string());
        }
        "hole" if role == "squelette" => {
            // a body is not this role's: what is left for it is to hand the skeleton over
            let frozen = ctx.root.as_ref().is_some_and(|r| std::fs::read_to_string(r.join("skeleton.lock")).is_ok_and(|t| !t.lines().any(|l| l.starts_with("partial "))));
            out.verdict = format!("stop — nothing for role {}", role);
            set(&mut out, "stop", json!(true));
            if frozen { stop(&mut out, 0, vec!["the skeleton is frozen; the bodies are role chair's".to_string()], "nothing to do"); }
            else {
                set(&mut out, "waits_for", json!({"who": "owner", "what": "the skeleton is to be frozen"}));
                stop(&mut out, 3, vec!["waits for the owner: the skeleton checks and verifies — it is to be frozen (soma skeleton --freeze)".to_string()], "report the line above, then wait");
            }
        }
        "hole" if opt(rest, "--claim").is_some() => {
            let name = opt(rest, "--claim").unwrap_or_default();
            let (holes, _, _) = inner(&["holes".to_string(), ctx.file.clone(), "--json".to_string()], false);
            let open: Vec<String> = parse(&holes).map(|h| h["holes"].as_array().into_iter().flatten().filter_map(|x| x["signal"].as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
            let (wave, _) = hole_wave(ctx);
            match take(ctx, &name, &open, &wave) {
                Some(t) => {
                    let size = brief_size(ctx, &t);
                    out.verdict = format!("fill {} — yours ({}): no other agent takes it", t, name);
                    out.always.push(format!("  reading: 1 brief, ~{} tokens", size));
                    set(&mut out, "target", json!(t));
                    set(&mut out, "claimed_by", json!(name));
                    out.next = Next::Run(format!("skeleton {}", t), "its brief: all the body needs".to_string());
                }
                None => {
                    out.verdict = format!("stop — no hole free for {}", name);
                    set(&mut out, "stop", json!(true));
                    stop(&mut out, 0, vec![format!("{} open, all taken by other agents or waiting for a hole they call", plural(open.len(), "hole", "holes"))], "nothing for you now: report, and run `next --claim` again later");
                }
            }
        }
        "hole" => {
            // the same body refused twice for going outside its frame: the frame is not this role's to widen
            if let Some((signal, why, n)) = last_fill(ctx).filter(|(s, w, n)| s == &target && w.contains("frame") && *n >= 2) {
                out.verdict = format!("stop — nothing for role {} on {}", role, signal);
                let what = format!("waits for the architect: the frame of {} does not allow what its body needs ({} refused {} times: {})", signal, "fill", n, clip(&why, 90));
                set(&mut out, "waits_for", json!({"who": "architect", "what": what}));
                set(&mut out, "stop", json!(true));
                stop(&mut out, 3, vec![what], "report the line above, then wait");
                return out;
            }
            let size = brief_size(ctx, &target);
            out.verdict = format!("fill {} — {}", target, clip(&reason, 70));
            out.always.push(format!("  why:     {}", clip(&reason, 160)));
            out.always.push(format!("  reading: 1 brief, ~{} tokens", size));
            set(&mut out, "reading", json!({"what": "1 brief", "tokens": size}));
            out.next = Next::Run(format!("skeleton {}", target), "its brief: all the body needs".to_string());
        }
        _ => {
            // an error of `check`, a failing `verify`, a rule to serve or to test
            let command = v["command"].as_str().unwrap_or("").to_string();
            let mine = front::role_card(if role.is_empty() { "squelette" } else { role }).2;
            let verb = command.split_whitespace().nth(1).unwrap_or("check").to_string();
            let run = if role.is_empty() || mine.contains(&verb.as_str()) {
                // the command as given, without the program (the role's commands find it)
                command.split_whitespace().skip(1).filter(|a| *a != ctx.file).collect::<Vec<_>>().join(" ")
            } else if kind == "law" { "test".to_string() } else { "check".to_string() };
            out.verdict = format!("{} {} — {}", kind, target, clip(&reason, 70));
            out.always.push(format!("  why:     {}", clip(&reason, 200)));
            if let Some(t) = v["then"].as_str() { out.always.push(format!("  then:    {}", clip(t, 160))); }
            out.exit = 1;
            out.next = Next::Run(run, String::new());
        }
    }
    if let (Next::Run(c, _), Value::Object(m)) = (&out.next, &mut out.data) { m.insert("command".to_string(), json!(format!("{} {}", ctx.soma(), c))); }
    if let (Some(w), false) = (waiting, matches!(out.next, Next::Stop(_))) { out.always.push(format!("  ({}: what waits for an answer is not handed out)", w)); }
    out
}

fn next_law(ctx: &Ctx) -> Out {
    let dir = ctx.root.as_ref().map(|r| r.display().to_string()).unwrap_or_else(|| ".".to_string());
    let (stdout, _, _) = inner(&["law".to_string(), dir, "--modules".to_string(), "--json".to_string()], false);
    let v = parse(&stdout).unwrap_or(json!({}));
    let mut out = Out::new("next", String::new());
    out.data = json!({"kind": "", "target": "", "stop": false, "waits_for": Value::Null, "reading": Value::Null});
    if let Some(e) = v["errors"].as_array().and_then(|e| e.first()) {
        let m = e["message"].as_str().unwrap_or("");
        out.verdict = format!("laws {} — {}", m.split(": ").next().unwrap_or(""), clip(m.split_once(": ").map(|x| x.1).unwrap_or(m), 70));
        out.always.push(format!("  why:     {}", clip(m, 220)));
        out.exit = 1;
        out.next = Next::Run("module".to_string(), "the laws alone: what each owns, exports, uses, and every defect".to_string());
        return out;
    }
    if v["laws"].as_array().is_none_or(|l| l.is_empty()) {
        out.verdict = "no law yet — write the first one, and name it in soma.toml `[law] files`".to_string();
        out.exit = 1;
        out.next = Next::Run("docs law-brief".to_string(), "what a good law contains, on one screen".to_string());
        return out;
    }
    // the laws read; are they the ones the lock holds?
    let lock = ctx.root.as_ref().and_then(|r| std::fs::read_to_string(r.join("law.lock")).ok());
    let (check_out, _, _) = if ctx.file.is_empty() { (String::new(), String::new(), 0) } else { inner(&["check".to_string(), ctx.file.clone(), "--json".to_string()], false) };
    let differs = parse(&check_out).is_some_and(|c| c["errors"].as_array().is_some_and(|e| e.iter().any(|x| x["kind"] == "law_lock")));
    out.verdict = "stop — nothing for role loi".to_string();
    if let Value::Object(m) = &mut out.data { m.insert("stop".to_string(), json!(true)); }
    if lock.is_none() || differs {
        let what = "waits for the owner: the laws read and have no defect — they are to be locked (soma law --lock)".to_string();
        if let Value::Object(m) = &mut out.data { m.insert("waits_for".to_string(), json!({"who": "owner", "what": what})); }
        stop(&mut out, 3, vec![what], "report the line above, then wait");
    } else { stop(&mut out, 0, vec!["the laws have no defect and law.lock holds them".to_string()], "nothing to do"); }
    out
}

fn next_reader(ctx: &Ctx) -> Out {
    let (rules, verdicts) = crate::commands::review::state(ctx);
    let mut out = Out::new("next", String::new());
    let open: Vec<String> = rules.iter().filter(|(id, _)| !verdicts.contains_key(id)).map(|(id, _)| id.clone()).collect();
    // `--claim <name>`: a rule no other reader holds
    let claimed = CLAIM.with(|c| c.borrow().clone()).map(|name| take(ctx, &name, &open, &open));
    let pick = match &claimed { Some(t) => t.clone(), None => open.first().cloned() };
    match pick.and_then(|p| rules.iter().find(|(id, _)| id == &p)) {
        Some((id, sentence)) => {
            let done = rules.iter().filter(|(id, _)| verdicts.contains_key(id)).count();
            out.verdict = format!("review \"{}\" — {} of {} rules have no verdict for this skeleton", id, rules.len() - done, rules.len());
            out.always.push(format!("  why:     {}", clip(sentence, 160)));
            out.always.push(format!("  reading: 1 page, ~{} tokens at most", budget_of(ctx, "review")));
            out.next = Next::Run(format!("review \"{}\"", id), "the page of the rule".to_string());
            out.data = json!({"kind": "review", "target": id, "reason": sentence, "stop": false, "waits_for": Value::Null, "reading": {"what": "1 page", "tokens": budget_of(ctx, "review")}});
        }
        None => {
            out.verdict = format!("complete — {} of {} rules have a verdict for this skeleton", rules.len(), rules.len());
            out.data = json!({"kind": "complete", "stop": true, "waits_for": Value::Null, "reading": Value::Null});
            if let Some(l) = crate::commands::review::line_for_check(ctx) { out.always.push(format!("  {}", l)); }
            out.next = Next::Stop("everything is read".to_string());
        }
    }
    out
}

fn next_refuter(ctx: &Ctx) -> Out {
    let (stdout, _, _) = inner(&["law".to_string(), ctx.file.clone(), "--json".to_string(), "--no-run".to_string()], false);
    let v = parse(&stdout).unwrap_or(json!({}));
    let tried: String = ctx.root.as_ref().and_then(|r| std::fs::read_dir(r.join("refutations")).ok()).map(|d| d.flatten().map(|e| {
        let name = e.file_name().to_string_lossy().to_string();
        format!("{}\n{}", name, std::fs::read_to_string(e.path()).unwrap_or_default().lines().take(3).collect::<Vec<_>>().join("\n"))
    }).collect::<Vec<_>>().join("\n")).unwrap_or_default();
    let always: Vec<&Value> = v["rules"].as_array().into_iter().flatten().filter(|r| !r["always"].is_null()).collect();
    let mut out = Out::new("next", String::new());
    match always.iter().find(|r| !tried.contains(r["id"].as_str().unwrap_or("\u{0}"))) {
        Some(r) => {
            let id = r["id"].as_str().unwrap_or("");
            out.verdict = format!("refute \"{}\" — no attempt kept for it in refutations/", id);
            out.always.push(format!("  why:     {}", clip(r["text"].as_str().unwrap_or(""), 160)));
            out.next = Next::Run(format!("refute --monitor \"{}\"", id), "the predicate, before a trace is played".to_string());
            out.data = json!({"kind": "refute", "target": id, "stop": false, "waits_for": Value::Null, "reading": Value::Null});
        }
        None => {
            // an attempt plays something: a trace the program refuses at its
            // first step tried nothing (replayed here only, when every rule has a file)
            let mut names: Vec<String> = ctx.root.as_ref().and_then(|r| std::fs::read_dir(r.join("refutations")).ok()).map(|d| d.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".trace")).collect()).unwrap_or_default();
            names.sort();
            // (side by side: each replay is a process of its own that writes nothing)
            let turn = std::sync::atomic::AtomicUsize::new(0);
            let found: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());
            std::thread::scope(|sc| {
                for _ in 0..std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(names.len().max(1)) {
                    sc.spawn(|| loop {
                        let i = turn.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= names.len() { break; }
                        let shown = format!("refutations/{}", names[i]);
                        let (o, _, _) = inner(&["refute".to_string(), ctx.file.clone(), "--trace".to_string(), shown.clone(), "--json".to_string()], false);
                        if let Some(a) = parse(&o) {
                            if a["verdict"] == "rejected" && a["step"] == 1 { found.lock().unwrap().push((shown, a["error"].as_str().unwrap_or("").to_string())); }
                        }
                    });
                }
            });
            let mut refused = found.into_inner().unwrap();
            refused.sort();
            if let Some((first, why)) = refused.first() {
                out.verdict = format!("{} refused at {} first step: nothing was tried — {}", plural(refused.len(), "trace is", "traces are"), if refused.len() == 1 { "its" } else { "their" }, first);
                out.always.push(format!("  why:     {}", clip(why, 200)));
                for (t, _) in refused.iter().skip(1).take(9) { out.blocks.push(format!("  {}", t)); }
                out.next = Next::Run(format!("refute --trace {}", first), "after rewriting it from a state the program accepts".to_string());
                out.data = json!({"kind": "refute", "target": first, "stop": false, "waits_for": Value::Null, "reading": Value::Null, "refused_at_first_step": refused.iter().map(|(t, _)| t).collect::<Vec<_>>()});
                return out;
            }
            out.verdict = format!("complete — {} that say what always holds have an attempt", plural(always.len(), "rule", "rules"));
            out.data = json!({"kind": "complete", "stop": true, "waits_for": Value::Null, "reading": Value::Null});
            out.not_judged = "a rule no trace broke is not proven".to_string();
            out.next = Next::Stop("nothing to do".to_string());
        }
    }
    out
}

/// `soma next --list`: the queue of holes, lowest module first.
fn list(ctx: &Ctx, line: &[String]) -> Out {
    let mut args = strip(line, &["--full", "--json", "--wave"], &["--for", "--claim"]);
    args.push("--json".to_string());
    let (stdout, stderr, _) = inner(&args, false);
    let Some(v) = parse(&stdout) else { let mut o = Out::new("list", "the program could not be read".to_string()); o.blocks = stderr.lines().map(|l| l.to_string()).collect(); o.exit = 1; return o; };
    let holes: Vec<&Value> = v["holes"].as_array().into_iter().flatten().collect();
    let mut out = Out::new("list", format!("{} in {} of {} — in the order they are written", plural(holes.len(), "hole", "holes"), plural(holes.iter().filter_map(|h| h["cell"].as_str()).collect::<BTreeSet<_>>().len(), "cell", "cells"), plural(v["signals"].as_u64().unwrap_or(0) as usize, "signal", "signals")));
    // the lowest module first (RFC 0008: a law after the laws it uses); a program of one module: as written
    let (laws, _, _) = inner(&["law".to_string(), ctx.root.as_ref().map(|r| r.display().to_string()).unwrap_or_else(|| ".".to_string()), "--modules".to_string(), "--json".to_string()], false);
    let order: Vec<String> = parse(&laws).map(|l| l["order"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
    let entry = |h: &Value| { let after: Vec<&str> = h["after"].as_array().into_iter().flatten().filter_map(|a| a.as_str()).collect();
        format!("  {:>3}. {}{}", h["order"].as_u64().unwrap_or(0), h["signal"].as_str().unwrap_or(""), if after.is_empty() { String::new() } else { format!("   (after {})", after.join(", ")) }) };
    if holes.iter().any(|h| h["of"].is_string()) {
        for law in order.iter().map(|l| Some(l.as_str())).chain([None]) {
            let mine: Vec<&&Value> = holes.iter().filter(|h| h["of"].as_str() == law).collect();
            if mine.is_empty() { continue; }
            out.blocks.push(format!("module {} — {}", law.unwrap_or("(no law)"), plural(mine.len(), "hole", "holes")));
            for h in mine { out.blocks.push(entry(h)); }
        }
    } else { for h in &holes { out.blocks.push(entry(h)); } }
    out.unit = "holes";
    out.more = format!("{} next --list --full", ctx.soma());
    out.data = json!({"holes": holes.iter().map(|h| h["signal"].clone()).collect::<Vec<_>>(), "total": holes.len()});
    out.next = match holes.first() { Some(_) => Next::Run("next".to_string(), "the first of them, with its reason".to_string()), None => Next::Run("next".to_string(), String::new()) };
    out
}

// ── law, skeleton, docs ──────────────────────────────────────────────

fn law(ctx: &Ctx, line: &[String], rest: &[String]) -> Out {
    let wanted = targets(ctx, rest);
    if flag(rest, "--map") && !flag(rest, "--json") { return dictionary(ctx, rest); }
    if !wanted.is_empty() || ["--map", "--todo", "--questions", "--graph", "--modules"].iter().any(|o| flag(rest, o)) {
        let mut out = text(ctx, if wanted.is_empty() { "law" } else { "rule" }, line, false);
        // reading a rule that is not served is no defect of whoever reads it
        if out.exit == 1 { out.exit = 0; }
        if let (Some(id), true) = (wanted.first(), out.verdict.starts_with("no rule")) {
            // the rules the message lists: the closest three of them, not all
            let names: Vec<String> = out.verdict.split('"').skip(3).step_by(2).map(|x| x.to_string()).collect();
            return unknown("rule", "rule", id, &names, true);
        }
        if let Some(id) = wanted.first() {
            let status = out.blocks.iter().find(|l| l.trim_start().starts_with("status")).map(|l| l.trim().trim_start_matches("status").trim().to_string()).unwrap_or_default();
            if !status.is_empty() { out.blocks.insert(0, out.verdict.clone()); out.verdict = format!("\"{}\" — {}", id, status); }
            if let Some(l) = crate::commands::review::line_for_rule(ctx, id) { out.always.push(l); }
        }
        return out;
    }
    let mut args = strip(line, &["--full", "--json"], &[]);
    args.push("--json".to_string());
    let (stdout, stderr, _) = inner(&args, false);
    let Some(v) = parse(&stdout).filter(|v| v["rules"].is_array()) else { let mut o = Out::new("law", clip(stderr.lines().next().unwrap_or("this program is under no law"), 100)); o.blocks = stderr.lines().skip(1).map(|l| l.to_string()).collect(); o.exit = 2; return o; };
    let rules: Vec<&Value> = v["rules"].as_array().into_iter().flatten().collect();
    let mut by_status: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_law: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let defect = |s: &str| ["unserved", "incomplete", "failing", "refuted"].contains(&s);
    for r in &rules {
        let s = r["status"].as_str().unwrap_or("");
        *by_status.entry(s.to_string()).or_default() += 1;
        let e = by_law.entry(r["law"].as_str().unwrap_or("").to_string()).or_default();
        e.0 += 1;
        if defect(s) { e.1 += 1; }
    }
    let bad: Vec<&&Value> = rules.iter().filter(|r| defect(r["status"].as_str().unwrap_or(""))).collect();
    let mut out = Out::new("law", format!("{}: {}; {} in defect", plural(rules.len(), "rule", "rules"), by_status.iter().map(|(s, n)| format!("{} {}", n, s)).collect::<Vec<_>>().join(", "), bad.len()));
    if by_law.len() > 1 { for (l, (n, d)) in &by_law { out.always.push(format!("  {:<28} {:>3} rules, {} in defect", l, n, d)); } }
    for r in &bad {
        let missing: Vec<&str> = r["missing"].as_array().into_iter().flatten().filter_map(|m| m.as_str()).collect();
        out.blocks.push(format!("  \"{}\" {} — {}{}", r["id"].as_str().unwrap_or(""), r["status"].as_str().unwrap_or(""), clip(r["text"].as_str().unwrap_or(""), 110), if missing.is_empty() { String::new() } else { format!("\n      missing in: {}", missing.join(", ")) }));
    }
    out.unit = "rules";
    out.more = format!("{} law --module <Law>", ctx.soma());
    out.not_judged = format!("{} in sentences: no tool reads them", plural(rules.iter().filter(|r| r["requires"].is_null() && r["always"].is_null()).count(), "rule", "rules"));
    out.exit = if !bad.is_empty() && ["loi", "squelette"].contains(&ctx.role.as_deref().unwrap_or("")) { 1 } else { 0 };
    out.data = json!({"rules": rules.len(), "by_status": by_status, "in_defect": bad.iter().map(|r| r["id"].clone()).collect::<Vec<_>>(), "questions": v["questions"].as_array().map(|q| q.len()).unwrap_or(0)});
    out.next = match bad.first() { Some(r) => Next::Run(format!("law \"{}\"", r["id"].as_str().unwrap_or("")), "the first rule in defect".to_string()), None => Next::Run("next".to_string(), String::new()) };
    out
}

/// `soma law --map` in a role: the count with no module, the entries of one law with `--module`.
fn dictionary(ctx: &Ctx, rest: &[String]) -> Out {
    let (stdout, stderr, _) = inner(&["law".to_string(), ctx.file.clone(), "--map".to_string(), "--json".to_string()], false);
    let Some(v) = parse(&stdout).filter(|v| v["states"].is_array()) else { let mut o = Out::new("law", clip(stderr.lines().next().unwrap_or("this program is under no law"), 100)); o.exit = 2; return o; };
    let empty = Vec::new();
    let (states, actions) = (v["states"].as_array().unwrap_or(&empty), v["actions"].as_array().unwrap_or(&empty));
    let state = |s: &Value| format!("  state  {}({}): {} — {}\n      {}", s["name"].as_str().unwrap_or(""), s["entity"].as_str().unwrap_or(""), s["type"].as_str().unwrap_or(""), s["definition"].as_str().unwrap_or(""),
        if s["maps"].is_null() { "NO `maps`: the state is not defined in the program".to_string() } else { format!("in {}: maps {}({}) = {}", s["maps"]["cell"].as_str().unwrap_or(""), s["name"].as_str().unwrap_or(""), s["maps"]["param"].as_str().unwrap_or(""), s["maps"]["expression"].as_str().unwrap_or("")) });
    let unmapped: Vec<&Value> = states.iter().filter(|s| s["maps"].is_null()).collect();
    let Some(module) = opt(rest, "--module").or_else(|| opt(rest, "--law")) else {
        let mut out = Out::new("law", format!("the dictionary — {}, {}; {} with no `maps`", plural(states.len(), "state", "states"), plural(actions.len(), "action", "actions"), plural(unmapped.len(), "state", "states")));
        for s in &unmapped { out.blocks.push(state(s)); }
        out.always.push(format!("the entries of one law: {} law --map --module <Law>", ctx.soma()));
        out.exit = if unmapped.is_empty() || !ctx.role.as_deref().is_some_and(|r| r == "squelette") { 0 } else { 1 };
        out.data = json!({"states": states.len(), "actions": actions.len(), "unmapped": unmapped.iter().map(|s| s["name"].clone()).collect::<Vec<_>>()});
        return out;
    };
    let (laws, _, _) = inner(&["law".to_string(), ctx.root.as_ref().map(|r| r.display().to_string()).unwrap_or_else(|| ".".to_string()), "--modules".to_string(), "--json".to_string()], false);
    let all: Vec<Value> = parse(&laws).map(|l| l["laws"].as_array().cloned().unwrap_or_default()).unwrap_or_default();
    let Some(the_law) = all.iter().find(|l| l["name"] == module.as_str() || l["file"].as_str().is_some_and(|f| f == module || f.ends_with(&format!("/{}", module)) || f.ends_with(&format!("/{}.law", module)))) else {
        return unknown("law", "law", &module, &all.iter().filter_map(|l| l["name"].as_str().map(|s| s.to_string())).collect::<Vec<_>>(), false);
    };
    let owned: BTreeSet<&str> = the_law["owns"].as_array().into_iter().flatten().filter_map(|o| o["name"].as_str()).collect();
    let mine: Vec<&Value> = states.iter().filter(|s| owned.contains(s["name"].as_str().unwrap_or(""))).collect();
    let acts: Vec<&Value> = actions.iter().filter(|a| owned.contains(a["name"].as_str().unwrap_or(""))).collect();
    let mut out = Out::new("law", format!("the dictionary of {} — {}, {}", the_law["name"].as_str().unwrap_or(""), plural(mine.len(), "state", "states"), plural(acts.len(), "action", "actions")));
    for s in &mine { out.blocks.push(state(s)); }
    for a in &acts {
        let by: Vec<String> = a["realized_by"].as_array().into_iter().flatten().map(|r| format!("{}({})", r["signal"].as_str().unwrap_or(""), r["arguments"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))).collect();
        out.blocks.push(format!("  action {} — {}\n      {}{}", a["name"].as_str().unwrap_or(""), a["definition"].as_str().unwrap_or(""), if by.is_empty() { "realized by NO signal".to_string() } else { format!("realized by {}", by.join(", ")) },
            a["rules"].as_array().filter(|r| !r.is_empty()).map(|r| format!("\n      {}", r.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("; "))).unwrap_or_default()));
    }
    out.unit = "entries";
    out.more = format!("{} law --map --module {} --full", ctx.soma(), module);
    out.data = json!({"law": the_law["name"], "states": mine, "actions": acts});
    out
}

/// For each signal of a cell, from the text of its skeleton: (what it realizes, the first sentence of its comment).
fn said_of_signals(text: &str) -> BTreeMap<String, (Vec<String>, String)> {
    let mut out: BTreeMap<String, (Vec<String>, String)> = BTreeMap::new();
    let mut comment: Vec<String> = Vec::new();
    let mut at: Option<String> = None;
    for line in text.lines() {
        let t = line.trim();
        if let Some(c) = t.strip_prefix("//") { if at.is_some() { at = None; comment.clear(); } comment.push(c.trim().to_string()); continue; }
        if let Some(rest) = t.strip_prefix("signal ").or_else(|| t.strip_prefix("tool ")) {
            let name = rest.split('(').next().unwrap_or("").trim().to_string();
            let whole = comment.join(" ");
            let first = whole.find(". ").map(|i| whole[..=i].to_string()).unwrap_or(whole);
            out.insert(name.clone(), (Vec::new(), first));
            comment.clear();
            at = Some(name);
            continue;
        }
        match (&at, t.strip_prefix("realizes ")) {
            (Some(n), Some(what)) => { if let Some(e) = out.get_mut(n) { e.0.push(what.split("   //").next().unwrap_or(what).trim().to_string()); } }
            (Some(_), None) if t.starts_with('}') || t.is_empty() => { at = None; comment.clear(); }
            (None, _) => comment.clear(),
            _ => {}
        }
    }
    out
}

fn skeleton(ctx: &Ctx, line: &[String], rest: &[String]) -> Out {
    let wanted = targets(ctx, rest);
    let Some(target) = wanted.first() else {
        // no target: the index, never the whole
        if ["--split", "--frontier"].iter().any(|o| flag(rest, o)) { return text(ctx, "index", line, false); }
        let mut args = strip(line, &["--full", "--json", "--index"], &[]);
        args.insert(2.min(args.len()), "--index".to_string());
        let mut out = text(ctx, "index", &args, false);
        out.blocks.insert(0, out.verdict.clone());
        let cells = out.blocks.iter().filter(|l| l.chars().next().is_some_and(|c| c.is_uppercase()) && l.contains("signal")).count();
        out.verdict = format!("the index — {}, one line each", plural(cells, "cell", "cells"));
        out.more = format!("{} skeleton --module <Law>   (or a cell: {} skeleton <Cell>)", ctx.soma(), ctx.soma());
        return out;
    };
    if target.contains('.') && flag(rest, "--cascade") {
        // what a call of it can set off: the summary is the verdict, the tree under the budget
        let mut out = text(ctx, "brief", line, false);
        if out.exit == 0 {
            out.blocks.insert(0, out.verdict.clone());
            let at = out.blocks.iter().position(|l| l.starts_with("refusals that can reach the caller")).unwrap_or(0);
            out.verdict = format!("the cascade of {} — {}", target, out.blocks.get(at).cloned().unwrap_or_default());
            if at > 0 { let line = out.blocks.remove(at); out.always.push(line); }
            out.not_judged = "what a body does not do of what its frame allows: this is what CAN happen".to_string();
            out.blocks.retain(|l| !l.starts_with("(on the frames"));
        } else { out.exit = 2; }
        out.more = format!("{} skeleton {} --cascade --full", ctx.soma(), target);
        out.unit = "lines";
        return out;
    }
    if target.contains('.') {
        let mut out = text(ctx, "brief", line, false);
        out.more = format!("{} skeleton {} --full", ctx.soma(), target);
        if out.exit == 0 {
            out.blocks.insert(0, out.verdict.clone());
            let owed = out.blocks.iter().filter(|l| l.trim_start().starts_with("law \"")).count();
            out.verdict = format!("the brief of {} — {}, {}", target, if out.blocks.iter().any(|l| l.contains(", hole")) { "a hole" } else { "it has a body" }, plural(owed, "rule of the law on it", "rules of the law on it"));
            out.next = if ctx.role.as_deref() == Some("chair") { Next::Run(format!("fill {}", target), "write the body on stdin; it is checked".to_string()) } else { Next::Run("next".to_string(), String::new()) };
        } else if out.verdict.contains("no signal") || out.verdict.contains("not a signal") || out.blocks.iter().any(|l| l.contains("did you mean") || l.contains("signals:")) || out.verdict.contains("did you mean") {
            // an unknown target: the closest three, not the list of every signal
            let (index, _, _) = inner(&["skeleton".to_string(), ctx.file.clone(), "--json".to_string()], false);
            let names: Vec<String> = parse(&index).map(|m| m["cells"].as_array().into_iter().flatten().flat_map(|c| { let cell = c["name"].as_str().unwrap_or("").to_string(); c["signals"].as_array().into_iter().flatten().filter_map(move |sg| sg["name"].as_str().map(|n| format!("{}.{}", cell, n))).collect::<Vec<_>>() }).collect()).unwrap_or_default();
            return unknown("brief", "signal", target, &names, false);
        }
        return out;
    }
    // a cell: its memory, and one line a signal
    let mut args = strip(line, &["--full", "--json"], &[]);
    args.push("--json".to_string());
    let (stdout, stderr, code) = inner(&args, false);
    let _ = (stderr, code);
    let Some(v) = parse(&stdout).filter(|v| v["signals"].is_array()) else {
        let (index, _, _) = inner(&["skeleton".to_string(), ctx.file.clone(), "--json".to_string()], false);
        let cells: Vec<String> = parse(&index).map(|m| m["cells"].as_array().into_iter().flatten().filter_map(|c| c["name"].as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
        return unknown("cell", "cell", target, &cells, false);
    };
    let (shown, _, _) = inner(&["skeleton".to_string(), ctx.file.clone(), target.clone()], false);
    let said = said_of_signals(&shown);
    let signals: Vec<&Value> = v["signals"].as_array().into_iter().flatten().filter(|s| s["in_face"] != false).collect();
    let holes = signals.iter().filter(|s| s["hole"] == true).count();
    let mut out = Out::new("cell", format!("{} — {}, {}, {}", target, plural(v["memory"].as_array().map(|m| m.len()).unwrap_or(0), "slot", "slots"), plural(signals.len(), "signal", "signals"), plural(holes, "hole", "holes")));
    for m in v["memory"].as_array().into_iter().flatten() { out.blocks.push(format!("  memory  {}: {}", m["name"].as_str().unwrap_or(""), m["type"].as_str().unwrap_or(""))); }
    for m in v["machines"].as_array().into_iter().flatten() { out.blocks.push(format!("  machine {}", m["name"].as_str().unwrap_or(m.as_str().unwrap_or("")))); }
    for s in &signals {
        let params: Vec<String> = s["params"].as_array().into_iter().flatten().map(|p| format!("{}: {}", p["name"].as_str().unwrap_or(""), p["type"].as_str().unwrap_or(""))).collect();
        let f = &s["frame"];
        let part = |k: &str| { let l: Vec<&str> = f[k].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect(); if l.is_empty() { String::new() } else { format!(" {} {}", k, l.join(", ")) } };
        let (realizes, first) = said.get(s["name"].as_str().unwrap_or("")).cloned().unwrap_or_default();
        out.blocks.push(format!("  signal  {}({}){}{}  —{}{}{}{}{}", s["name"].as_str().unwrap_or(""), params.join(", "), s["returns"].as_str().map(|r| format!(" -> {}", r)).unwrap_or_default(), if s["hole"] == true { "  [hole]" } else { "" }, part("reads"), part("writes"), part("calls"),
            if realizes.is_empty() { String::new() } else { format!(" realizes {}", realizes.join(", ")) }, if first.is_empty() { String::new() } else { format!("\n          {}", first) }));
    }
    out.more = format!("{} skeleton {}.<signal>   (the brief of one signal)", ctx.soma(), target);
    out.unit = "lines";
    out.data = json!({"cell": target, "signals": signals.iter().map(|s| json!({"name": s["name"], "hole": s["hole"]})).collect::<Vec<_>>()});
    out
}

fn docs(ctx: &Ctx, line: &[String]) -> Out {
    let mut out = text(ctx, "docs", line, false);
    out.more = format!("{} {} --full", ctx.soma(), line.join(" "));
    // what the budget cuts of a page: its later sections, by their titles
    let budget = budget_of(ctx, "docs");
    let mut used = 0;
    let mut titles: Vec<String> = Vec::new();
    for b in &out.blocks { used += tokens(b); if used > budget && b.starts_with('#') { titles.push(b.trim_start_matches('#').trim().to_string()); } }
    if !titles.is_empty() { out.always.push(format!("sections not printed: {}", titles.iter().take(12).cloned().collect::<Vec<_>>().join("; "))); }
    out
}

// ── fill, review ─────────────────────────────────────────────────────

fn fill(ctx: &Ctx, line: &[String], rest: &[String]) -> Out {
    let signal = targets(ctx, rest).first().cloned().unwrap_or_default();
    // in a role a body that is refused is not kept: the program stays what it was
    let mut line: Vec<String> = line.to_vec();
    if ctx.role.is_some() && !flag(rest, "--reject-on-error") { line.push("--reject-on-error".to_string()); }
    let mut out = text(ctx, "brief", &line, true);
    let said = format!("{}\n{}", out.verdict, out.blocks.join("\n"));
    if let Some(root) = &ctx.root {
        let path = root.join(".soma").join("last_fill");
        let _ = std::fs::create_dir_all(root.join(".soma"));
        if out.exit == 0 {
            let _ = std::fs::write(&path, format!("{}\t\t0\n", signal));
            front::WORK.with(|w| *w.borrow_mut() = Some("hole".to_string()));
        } else {
            // what refused it, and how many times in a row for the same reason
            let why = said.lines().find(|l| l.starts_with("error")).unwrap_or("").replace('\t', " ");
            let kind = if why.contains("frame") { "frame" } else { "other" };
            let before = last_fill(ctx).filter(|(s, w, _)| s == &signal && w.starts_with(kind)).map(|(_, _, n)| n).unwrap_or(0);
            let _ = std::fs::write(&path, format!("{}\t{}: {}\t{}\n", signal, kind, clip(&why, 200), before + 1));
        }
    }
    out.next = if out.exit == 0 { Next::Run("check".to_string(), format!("what `check` says of {}", signal)) }
        else { Next::Run(format!("skeleton {}", signal), "the brief again: the body was refused, nothing was written".to_string()) };
    out
}

fn review(ctx: &Ctx, line: &[String], rest: &[String]) -> Out {
    let mut out = text(ctx, "review", line, false);
    if flag(rest, "--verdict") && out.exit == 0 { front::WORK.with(|w| *w.borrow_mut() = Some("rule".to_string())); }
    if out.exit == 1 { out.exit = 2; }
    out.not_judged = "the compiler does not judge fidelity: it keeps the accounts of those who do".to_string();
    out.next = match targets(ctx, rest).first() {
        Some(id) if !flag(rest, "--verdict") && out.exit == 0 => Next::Run(format!("review \"{}\" --verdict faithful|gap|doubtful|law-defect --because \"…\"", id), "your verdict on what you read".to_string()),
        _ => Next::Run("next".to_string(), String::new()),
    };
    out
}
