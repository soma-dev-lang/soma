//! The perimeter of a law (RFC 0006, part C): `--law lois/x.law`.
//!
//! A large program does not fit in what an agent can read; a law does. The
//! perimeter of a law is its rules, the signals that serve, owe or are
//! exempt from one of them, their cells, the types they name — and its
//! frontier, both ways: what those signals call outside, and what the
//! outside must call inside for a held state to stay right.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::ast::*;
use crate::checker::{frame, law};
use super::{lex_with_location, parse_with_location, read_source, resolve_imports};

pub struct Scope {
    /// the law file, as soma.toml names it
    pub file: String,
    pub law: String,
    pub rules: Vec<String>,
    pub formal: usize,
    /// `Cell.signal`
    pub signals: BTreeSet<String>,
    pub cells: BTreeSet<String>,
    /// what the perimeter calls outside: (`Cell.signal`, its signature, it has a body)
    pub frontier: Vec<(String, String, bool)>,
    /// signals outside that write a source of a slot held inside: (`Cell.signal`, the held slot)
    pub held_from_outside: Vec<(String, String)>,
}

impl Scope {
    /// Does this text speak of the perimeter — one of its signals, or one of its rules?
    pub fn names(&self, text: &str) -> bool {
        self.signals.iter().any(|s| text.contains(s.as_str())) || self.rules.iter().any(|r| text.contains(&format!("\"{}\"", r)))
    }
    pub fn has_signal(&self, who: &str) -> bool { self.signals.contains(who) }
}

fn load(path: &PathBuf) -> (Program, String) {
    let source = read_source(path);
    let file_str = path.display().to_string();
    let tokens = lex_with_location(&source, Some(&file_str));
    let mut program = parse_with_location(tokens, Some(&source), Some(&file_str));
    resolve_imports(&mut program, path);
    (program, source)
}

/// The perimeter of the law `wanted` (a path as soma.toml writes it, or its file name).
pub fn scope(path: &PathBuf, wanted: &str) -> Result<Scope, String> {
    let (program, _) = load(path);
    let root = crate::project::root(path);
    let manifest = crate::pkg::manifest::Manifest::load(&root.join("soma.toml")).ok();
    let loaded = law::load(manifest.as_ref(), &root);
    let base = |f: &str| Path::new(f).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    // (RFC 0008: a law is named by its file or by its `law Name` — `--module Name`)
    let Some(the_law) = loaded.laws.iter().find(|l| l.file == wanted || base(&l.file) == base(wanted)).or_else(|| super::modules::law_named(&loaded, wanted)) else {
        return Err(format!("`{}` is not a law of this program — its laws (soma.toml `[law] files`): {}", wanted,
            if loaded.laws.is_empty() { "none".to_string() } else { loaded.laws.iter().map(|l| l.file.clone()).collect::<Vec<_>>().join(", ") }));
    };
    let report = law::analyse(&program, &loaded.laws, &law::tests_beside(&root));
    let mut signals: BTreeSet<String> = BTreeSet::new();
    let mut rules = Vec::new();
    let mut formal = 0;
    for s in report.rules.iter().filter(|s| s.rule.law == the_law.name) {
        rules.push(s.rule.id.clone());
        if s.rule.requires.is_some() || s.rule.always.is_some() { formal += 1; }
        // who serves it, owes it, or is exempt from it
        for (who, _) in &s.served { if who.contains('.') && !who.contains(' ') { signals.insert(who.clone()); } }
        for who in &s.missing { if who.contains('.') && !who.contains(' ') { signals.insert(who.clone()); } }
        for (who, _) in &s.exempt { signals.insert(who.clone()); }
    }
    let all = frame::build(&program);
    // RFC 0008: every signal of a cell `of` this law is of its perimeter, debt or not
    for sk in all.iter().filter(|sk| sk.cell.of.as_ref() == Some(&the_law.name)) {
        for b in sk.bones.iter().filter(|b| b.in_face) { signals.insert(format!("{}.{}", sk.cell.name, b.name)); }
    }
    let cells: BTreeSet<String> = signals.iter().filter_map(|s| s.split_once('.').map(|(c, _)| c.to_string())).collect();
    // the frontier: what the perimeter calls and is not of it
    let mut frontier: Vec<(String, String, bool)> = Vec::new();
    for sk in &all {
        for b in &sk.bones {
            if !signals.contains(&format!("{}.{}", sk.cell.name, b.name)) { continue; }
            for c in &b.frame.calls {
                let who = if c.contains('.') { c.clone() } else { format!("{}.{}", sk.cell.name, c) };
                if signals.contains(&who) || frontier.iter().any(|(w, _, _)| w == &who) { continue; }
                let (cell, name) = who.split_once('.').unwrap_or(("", ""));
                // (a builtin in `calls` is no signal: it is not of the frontier)
                let Some(callee) = all.iter().find(|o| o.cell.name == cell).and_then(|o| o.bones.iter().find(|x| x.name == name)) else { continue };
                let ret = callee.return_type.map(|t| format!(" -> {}", crate::checker::nominal::shown(t.span).unwrap_or_else(|| crate::commands::describe::format_type(&t.node)))).unwrap_or_default();
                let params: Vec<String> = callee.params.iter().map(|p| format!("{}: {}", p.name, crate::checker::nominal::shown(p.ty.span).unwrap_or_else(|| crate::commands::describe::format_type(&p.ty.node)))).collect();
                frontier.push((who.clone(), format!("{}({}){}", who, params.join(", "), ret), !callee.hole && !callee.no_handler));
            }
        }
    }
    // the other way: a slot held inside whose source is written outside
    let mut held_from_outside = Vec::new();
    for sk in all.iter().filter(|sk| cells.contains(&sk.cell.name)) {
        for sec in &sk.cell.sections {
            let Section::Memory(mem) = &sec.node else { continue };
            for h in &mem.held {
                for src in &h.node.sources {
                    let (c, slot) = src.split_once('.').unwrap_or((sk.cell.name.as_str(), src.as_str()));
                    for o in all.iter().filter(|o| o.cell.name == c) {
                        for b in o.bones.iter().filter(|b| b.frame.writes.contains(slot)) {
                            let who = format!("{}.{}", o.cell.name, b.name);
                            if !signals.contains(&who) && !held_from_outside.iter().any(|(w, _)| w == &who) {
                                held_from_outside.push((who, format!("{}.{}", sk.cell.name, h.node.slot)));
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(Scope { file: the_law.file.clone(), law: the_law.name.clone(), rules, formal, signals, cells, frontier, held_from_outside })
}

/// The perimeter, or the refusal said and exit 4: a perimeter that does not exist restricts nothing.
pub fn scope_or_exit(path: &PathBuf, wanted: &str) -> Scope {
    match scope(path, wanted) {
        Ok(s) => s,
        Err(m) => { eprintln!("error: {}", m); std::process::exit(4); }
    }
}

/// `soma skeleton app.cell --index --law lois/x.law`: the perimeter, on one screen.
pub fn cmd_index(path: &PathBuf, wanted: &str, json: bool) {
    let s = scope_or_exit(path, wanted);
    let frontier_cells: BTreeSet<&str> = s.frontier.iter().filter_map(|(w, _, _)| w.split_once('.').map(|(c, _)| c)).filter(|c| !s.cells.contains(*c)).collect();
    if json {
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({
            "schema": "soma.scope/1", "law": s.law, "file": s.file, "rules": s.rules, "formal_rules": s.formal,
            "signals": s.signals, "cells": s.cells,
            "frontier": s.frontier.iter().map(|(w, sig, body)| serde_json::json!({ "signal": w, "signature": sig, "body": body })).collect::<Vec<_>>(),
            "frontier_cells": frontier_cells,
            "held_from_outside": s.held_from_outside.iter().map(|(w, slot)| serde_json::json!({ "signal": w, "slot": slot })).collect::<Vec<_>>(),
        })).unwrap_or_default());
        return;
    }
    println!("the perimeter of the law {} ({}): {} rule{} ({} formal), {} signal{} in {} cell{}\n", s.law, s.file,
        s.rules.len(), if s.rules.len() == 1 { "" } else { "s" }, s.formal,
        s.signals.len(), if s.signals.len() == 1 { "" } else { "s" }, s.cells.len(), if s.cells.len() == 1 { "" } else { "s" });
    for cell in &s.cells {
        let of: Vec<&str> = s.signals.iter().filter_map(|w| w.strip_prefix(&format!("{}.", cell))).collect();
        println!("  {:<22} {}", cell, of.join(", "));
    }
    if s.frontier.is_empty() {
        println!("\nfrontier: none — these signals call nothing outside the perimeter");
    } else {
        println!("\nfrontier: {} signal{} called outside the perimeter, in {} other cell{}", s.frontier.len(), if s.frontier.len() == 1 { "" } else { "s" },
            frontier_cells.len(), if frontier_cells.len() == 1 { "" } else { "s" });
        for (_, sig, body) in &s.frontier { println!("  {}   [{}]", sig, if *body { "body" } else { "hole" }); }
    }
    if !s.held_from_outside.is_empty() {
        println!("\nheld from outside: a slot of the perimeter is rebuilt from what these signals write — they must call its holder");
        for (w, slot) in &s.held_from_outside { println!("  {}   (writes a source of {})", w, slot); }
    }
    println!("\nEvery command takes the same perimeter: `soma check | verify | law | next | doctor --program {} --law {}`", path.display(), s.file);
}

/// What the verdict does not judge, for the perimeter alone.
pub fn not_judged(path: &PathBuf, s: &Scope) -> Option<crate::checker::fidelity::NotJudged> {
    let (program, _) = load(path);
    let root = crate::project::root(path);
    let whole = crate::checker::fidelity::not_judged(&program, &root)?;
    let sentences = s.rules.len() - s.formal;
    Some(crate::checker::fidelity::restrict(&whole, sentences, &s.signals, &s.cells))
}

// ── the graph of the laws ────────────────────────────────────────────

/// What `soma law --graph` computes: the perimeter of each law, what each
/// depends on, an order of work, and the signals under no law.
pub struct Graph {
    /// in the order of soma.toml
    pub laws: Vec<Scope>,
    /// law (file) -> the laws its frontier belongs to
    pub depends: Vec<(String, Vec<String>)>,
    /// the order of work: each block is one law, or the laws of a cycle
    pub order: Vec<Vec<String>>,
    /// signals of a skeleton that are of no law: (`Cell.signal`, the laws that call it)
    pub under_no_law: Vec<(String, Vec<String>)>,
    pub signals: usize,
}

pub fn graph(path: &PathBuf) -> Graph {
    let (program, _) = load(path);
    let root = crate::project::root(path);
    let manifest = crate::pkg::manifest::Manifest::load(&root.join("soma.toml")).ok();
    let loaded = law::load(manifest.as_ref(), &root);
    let laws: Vec<Scope> = loaded.laws.iter().filter_map(|l| scope(path, &l.file).ok()).collect();
    let owners = |who: &str| -> Vec<String> { laws.iter().filter(|l| l.signals.contains(who)).map(|l| l.file.clone()).collect() };
    let depends: Vec<(String, Vec<String>)> = laws.iter().map(|l| {
        let mut on: Vec<String> = l.frontier.iter().flat_map(|(w, _, _)| owners(w)).filter(|f| f != &l.file).collect();
        on.sort(); on.dedup();
        (l.file.clone(), on)
    }).collect();
    // RFC 0008: once a skeleton says `of`, what a law depends on is what it
    // DECLARES (`uses`) — the order of work and of freezing comes from the
    // law, and what the skeleton shows is compared to it, not followed
    let depends = if frame::build(&program).iter().any(|sk| sk.cell.of.is_some()) {
        loaded.laws.iter().map(|l| {
            let mut on: Vec<String> = l.uses.iter().filter_map(|(u, _)| loaded.laws.iter().find(|o| &o.name == u).map(|o| o.file.clone())).collect();
            on.sort();
            (l.file.clone(), on)
        }).filter(|(f, _)| laws.iter().any(|x| &x.file == f)).collect()
    } else { depends };
    // an order of work: a law after the laws it depends on. A law is ready when
    // all it depends on is placed; when none is ready, what is left holds a
    // cycle — the smallest set of laws that depend only on each other and on
    // what is placed is played together.
    let mut order: Vec<Vec<String>> = Vec::new();
    let mut placed: BTreeSet<String> = BTreeSet::new();
    while placed.len() < depends.len() {
        let ready: Vec<String> = depends.iter().filter(|(l, on)| !placed.contains(l) && on.iter().all(|d| placed.contains(d))).map(|(l, _)| l.clone()).collect();
        if !ready.is_empty() {
            for l in ready { placed.insert(l.clone()); order.push(vec![l]); }
            continue;
        }
        // the closure of each remaining law over what is not placed; the smallest one is a cycle with nothing before it
        let mut best: Option<Vec<String>> = None;
        for (l, _) in depends.iter().filter(|(l, _)| !placed.contains(l)) {
            let mut seen: BTreeSet<String> = BTreeSet::new();
            let mut todo = vec![l.clone()];
            while let Some(x) = todo.pop() {
                if placed.contains(&x) || !seen.insert(x.clone()) { continue; }
                if let Some((_, on)) = depends.iter().find(|(n, _)| n == &x) { todo.extend(on.iter().cloned()); }
            }
            let block: Vec<String> = seen.into_iter().collect();
            if best.as_ref().is_none_or(|b| block.len() < b.len()) { best = Some(block); }
        }
        let block = best.unwrap_or_default();
        if block.is_empty() { break; }
        for l in &block { placed.insert(l.clone()); }
        order.push(block);
    }
    // the signals of the skeletons that no law claims, and who calls them
    let all = frame::build(&program);
    let mut under_no_law = Vec::new();
    let mut signals = 0;
    for sk in all.iter().filter(|s| s.cell.skeleton) {
        for b in sk.bones.iter().filter(|b| b.in_face) {
            signals += 1;
            let who = format!("{}.{}", sk.cell.name, b.name);
            if !owners(&who).is_empty() { continue; }
            let callers: Vec<String> = laws.iter().filter(|l| l.frontier.iter().any(|(w, _, _)| w == &who)).map(|l| l.file.clone()).collect();
            under_no_law.push((who, callers));
        }
    }
    Graph { laws, depends, order, under_no_law, signals }
}

fn stem(file: &str) -> String {
    Path::new(file).file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| file.to_string())
}

/// `soma law app.cell --graph [--json]`: the laws of a program, what each
/// depends on, the order to work in, and the signals under no law.
pub fn cmd_graph(path: &PathBuf, json: bool) {
    let g = graph(path);
    if g.laws.is_empty() {
        eprintln!("this program is under no law — name its laws in soma.toml `[law] files`");
        std::process::exit(1);
    }
    // RFC 0008: what the laws declare, beside what the skeleton shows
    let (declared_lines, declared_doc) = super::modules::graphs(&super::modules::open(path));
    if json {
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({
            "schema": "soma.law.graph/1",
            "modules": declared_doc,
            "laws": g.laws.iter().map(|l| serde_json::json!({
                "file": l.file, "law": l.law, "rules": l.rules.len(), "signals": l.signals.len(), "frontier": l.frontier.len(),
                "depends_on": g.depends.iter().find(|(f, _)| f == &l.file).map(|(_, on)| on.clone()).unwrap_or_default(),
            })).collect::<Vec<_>>(),
            "order": g.order,
            "cycles": g.order.iter().filter(|b| b.len() > 1).collect::<Vec<_>>(),
            "signals": g.signals,
            "signals_under_no_law": g.under_no_law.iter().map(|(w, by)| serde_json::json!({ "signal": w, "called_by": by })).collect::<Vec<_>>(),
        })).unwrap_or_default());
        return;
    }
    for l in &declared_lines { println!("{}", l); }
    let width = g.laws.iter().map(|l| stem(&l.file).len()).max().unwrap_or(0);
    println!("the laws of {} and what each depends on — {}\n", path.display(), if declared_lines.is_empty() || declared_lines.iter().any(|l| l.starts_with("no skeleton says")) { "through the signals its own signals call" } else { "as the laws declare it (`uses`)" });
    for l in &g.laws {
        let on = g.depends.iter().find(|(f, _)| f == &l.file).map(|(_, on)| on.iter().map(|d| stem(d)).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        println!("  {:<width$}  {:>3} rule{}  {:>3} signal{}  frontier {:>3}   depends on: {}", stem(&l.file), l.rules.len(), if l.rules.len() == 1 { " " } else { "s" }, l.signals.len(), if l.signals.len() == 1 { " " } else { "s" }, l.frontier.len(),
            if on.is_empty() { "—".to_string() } else { on }, width = width);
    }
    println!("\nan order of work — a law after the laws it depends on; the laws of a cycle are played together:\n");
    for (i, block) in g.order.iter().enumerate() {
        if block.len() == 1 { println!("  {:>2}. {}", i + 1, stem(&block[0])); }
        else { println!("  {:>2}. {}   — a cycle: each depends on another of them", i + 1, block.iter().map(|b| stem(b)).collect::<Vec<_>>().join(" + ")); }
    }
    let called: Vec<&(String, Vec<String>)> = g.under_no_law.iter().filter(|(_, by)| !by.is_empty()).collect();
    println!("\nsignals under no law: {} of {} — no rule is owed by them, so nothing holds them to one", g.under_no_law.len(), g.signals);
    if !called.is_empty() {
        println!("  called by a law ({}): {}", called.len(), called.iter().take(24).map(|(w, by)| format!("{} ({})", w, by.iter().map(|b| stem(b)).collect::<Vec<_>>().join(", "))).collect::<Vec<_>>().join("; ")
            + if called.len() > 24 { "; …" } else { "" });
    }
    let alone: Vec<&str> = g.under_no_law.iter().filter(|(_, by)| by.is_empty()).map(|(w, _)| w.as_str()).collect();
    if !alone.is_empty() {
        println!("  called by no law ({}): {}{}", alone.len(), alone.iter().take(24).cloned().collect::<Vec<_>>().join(", "), if alone.len() > 24 { ", …" } else { "" });
    }
    println!("\n(`soma skeleton {} --index --law <file>` shows one law and its frontier; `--json` here lists every signal)", path.display());
}
