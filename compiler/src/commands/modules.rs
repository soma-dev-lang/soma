//! RFC 0008 — a module is a law. `soma law <project> --modules`: the level of
//! the law alone — what each law owns, exports and uses, an order of work,
//! and what the laws get wrong. No skeleton is read.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::checker::law;

/// The project of a path: a folder that holds soma.toml, or the folder of a program.
pub fn root_of(path: &Path) -> PathBuf {
    if path.is_dir() { return path.to_path_buf(); }
    if path.file_name().is_some_and(|n| n == "soma.toml") { return path.parent().map(|p| if p.as_os_str().is_empty() { PathBuf::from(".") } else { p.to_path_buf() }).unwrap_or_else(|| PathBuf::from(".")); }
    crate::project::root(path)
}

pub fn load(path: &Path) -> (law::Loaded, PathBuf) {
    let root = root_of(path);
    let manifest = crate::pkg::manifest::Manifest::load(&root.join("soma.toml")).ok();
    (law::load(manifest.as_ref(), &root), root)
}

pub fn cmd_modules(path: &PathBuf, json: bool) {
    let (loaded, _) = load(path);
    if loaded.laws.is_empty() && loaded.errors.is_empty() {
        eprintln!("this project is under no law — name its laws in soma.toml:\n\n[law]\nfiles = [\"lois/account.law\", \"lois/invoice.law\"]\n\nA module is a law: `uses` says which laws it leans on, `export` what it lets them name  (`soma docs modules`).");
        std::process::exit(1);
    }
    let order = law::order(&loaded.laws);
    let errors: Vec<(String, String)> = loaded.errors.iter().map(|m| ("law_file".to_string(), m.clone()))
        .chain(loaded.formal_errors.iter().map(|(k, m)| (k.to_string(), m.clone()))).collect();
    if json {
        let laws: Vec<serde_json::Value> = loaded.laws.iter().map(|l| {
            let mut owns: Vec<serde_json::Value> = Vec::new();
            for t in &l.entities { owns.push(serde_json::json!({"name": t.name, "kind": "entity", "exported": l.exported.contains(&t.name)})); }
            for s in &l.states { owns.push(serde_json::json!({"name": s.name, "kind": "state", "exported": l.exported.contains(&s.name)})); }
            for t in &l.terms { owns.push(serde_json::json!({"name": t.name, "kind": "term", "exported": l.exported.contains(&t.name)})); }
            for a in &l.actions { owns.push(serde_json::json!({"name": a.name, "kind": "action", "exported": false})); }
            serde_json::json!({
                "name": l.name, "file": l.file, "rules": l.rules.len(), "owns": owns,
                "uses": l.uses.iter().map(|(u, _)| u.clone()).collect::<Vec<_>>(),
                "below": law::below(&loaded.laws, &l.name),
                "above": loaded.laws.iter().filter(|o| law::below(&loaded.laws, &o.name).contains(&l.name)).map(|o| o.name.clone()).collect::<Vec<_>>(),
            })
        }).collect();
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({
            "schema": "soma.law.modules/1", "chosen": loaded.modules, "laws": laws, "order": order,
            "errors": errors.iter().map(|(k, m)| serde_json::json!({"kind": k, "code": crate::checker::codes::error_code(k), "message": m})).collect::<Vec<_>>(),
            "warnings": loaded.warnings.iter().map(|m| m.trim_end_matches(law::NEXT_EDITION)).collect::<Vec<_>>(),
        })).unwrap_or_default());
    } else {
        println!("the modules of this project — a module is a law; nothing here reads a skeleton  (`soma docs modules`)\n");
        if !loaded.modules {
            println!("no law says `uses` or `export`: the project is ONE implicit module. What follows is each law taken alone.\n");
        }
        let wide = loaded.laws.iter().map(|l| l.name.chars().count()).max().unwrap_or(0);
        for name in &order {
            let Some(l) = loaded.laws.iter().find(|l| &l.name == name) else { continue };
            let owned = l.entities.len() + l.states.len() + l.terms.len() + l.actions.len();
            let mut exported: Vec<String> = l.exported.iter().cloned().collect();
            exported.sort();
            println!("  {:<wide$}  {:>3} rule{}  owns {:>3} ({} entit{}, {} state{}, {} term{}, {} action{})", l.name, l.rules.len(), if l.rules.len() == 1 { " " } else { "s" }, owned,
                l.entities.len(), if l.entities.len() == 1 { "y" } else { "ies" }, l.states.len(), if l.states.len() == 1 { "" } else { "s" },
                l.terms.len(), if l.terms.len() == 1 { "" } else { "s" }, l.actions.len(), if l.actions.len() == 1 { "" } else { "s" }, wide = wide);
            println!("  {:<wide$}  exports: {}", "", if exported.is_empty() { "—".to_string() } else { exported.join(", ") }, wide = wide);
            println!("  {:<wide$}  uses: {}   ({})", "", if l.uses.is_empty() { "—".to_string() } else { l.uses.iter().map(|(u, _)| u.clone()).collect::<Vec<_>>().join(", ") }, l.file, wide = wide);
        }
        println!("\nan order of work — a law after the laws it uses:\n");
        for (i, name) in order.iter().enumerate() { println!("  {:>2}. {}", i + 1, name); }
        println!();
        if errors.is_empty() && loaded.warnings.is_empty() { println!("the laws: no defect."); }
        for (k, m) in &errors { println!("error[{}]: {}", crate::checker::codes::error_code(k), m); }
        for m in &loaded.warnings { println!("warning: {}", m); }
        if !errors.is_empty() { println!("\n{} defect{} of the laws — a law is changed by the person who owns it, then `soma law <file> --lock` records it", errors.len(), if errors.len() == 1 { "" } else { "s" }); }
    }
    if !errors.is_empty() { std::process::exit(1); }
}

// ── the skeleton against the modules ─────────────────────────────────

use crate::checker::{frame, modules};
use crate::ast::*;

/// A program, its laws, and what its skeletons are against the modules of the law.
pub struct Opened {
    pub program: Program,
    pub source: String,
    pub root: PathBuf,
    pub loaded: law::Loaded,
    pub analysis: modules::Analysis,
}

pub fn open(path: &PathBuf) -> Opened {
    let source = super::read_source(path);
    let file_str = path.display().to_string();
    let tokens = super::lex_with_location(&source, Some(&file_str));
    let mut program = super::parse_with_location(tokens, Some(&source), Some(&file_str));
    super::resolve_imports(&mut program, path);
    let root = crate::project::root(path);
    law::derive(&mut program, &root);
    let manifest = crate::pkg::manifest::Manifest::load(&root.join("soma.toml")).ok();
    let loaded = law::load(manifest.as_ref(), &root);
    let analysis = modules::analyse(&program, &loaded);
    Opened { program, source, root, loaded, analysis }
}

/// The law a name designates: its `law Name`, or its file (`lois/invoice.law`, `invoice`).
pub fn law_named<'a>(loaded: &'a law::Loaded, name: &str) -> Option<&'a law::Law> {
    loaded.laws.iter().find(|l| l.name == name)
        .or_else(|| loaded.laws.iter().find(|l| l.file == name || Path::new(&l.file).file_stem().is_some_and(|s| s.to_string_lossy() == name) || Path::new(&l.file).file_name().is_some_and(|s| s.to_string_lossy() == name)))
}

fn law_or_exit<'a>(loaded: &'a law::Loaded, name: &str) -> &'a law::Law {
    law_named(loaded, name).unwrap_or_else(|| {
        eprintln!("error: no law `{}` in this project — the laws are {}", name, loaded.laws.iter().map(|l| l.name.clone()).collect::<Vec<_>>().join(", "));
        std::process::exit(4)
    })
}

/// The contract of a signal, as another module sees it: its signature, its
/// frame, its comment, the guards the law derives on it. Never its body.
pub(crate) fn contract(o: &Opened, all: &[frame::CellSkeleton], who: &str, indent: &str) -> Vec<String> {
    let (cell, name) = who.split_once('.').unwrap_or(("", who));
    let Some(sk) = all.iter().find(|s| s.cell.name == cell) else { return Vec::new() };
    let Some(b) = sk.bones.iter().find(|b| b.name == name) else { return Vec::new() };
    let mut out = vec![format!("{}{}.{}", indent, cell, super::skeleton::bone_head(b).replacen("signal ", "", 1).replacen("tool ", "", 1))];
    for line in super::skeleton::intent_of(b.decl_span, &o.source, true) { out.push(format!("{}    // {}", indent, line)); }
    let inline = super::skeleton::frame_inline(&b.frame);
    out.push(format!("{}    {}", indent, if inline.is_empty() { "(a frame that touches nothing)".to_string() } else { inline }));
    for g in sk.cell.law_guards.iter().filter(|g| g.signal == name) { out.push(format!("{}    refuses unless {}   — rule \"{}\" ({})", indent, g.shown, g.rule, g.sentence)); }
    for r in b.requires { out.push(format!("{}    requires {}", indent, crate::ast::render_expr(&r.node))); }
    if b.hole { out.push(format!("{}    (no body yet)", indent)); }
    out
}

/// `soma skeleton app.cell --frontier [Law]`: what other modules use of each module.
pub fn cmd_frontier(path: &PathBuf, only: &str, json: bool) {
    let o = open(path);
    let all = frame::build(&o.program);
    if !o.analysis.measure.chosen {
        eprintln!("no skeleton of this program says which law it realizes (`skeleton Name of Law {{ … }}`): there is one module, and no frontier  (`soma docs modules`)");
        std::process::exit(1);
    }
    let wanted: Option<String> = if only.is_empty() { None } else { Some(law_or_exit(&o.loaded, only).name.clone()) };
    // RFC 0010: what each element of a frontier sets off, on one line
    let casc = crate::checker::cascade::Program::new(&o.program, &all);
    let cascade_of = |who: &str| crate::checker::cascade::summary(&casc.tree(who, 64));
    let mut doc: Vec<serde_json::Value> = Vec::new();
    if !json { println!("the frontier of each module — what other modules call or hear of it. Computed on the frames; skeleton.lock holds it with them.\n"); }
    for name in law::order(&o.loaded.laws) {
        if wanted.as_ref().is_some_and(|w| w != &name) { continue; }
        let items = o.analysis.frontier.get(&name).cloned().unwrap_or_default();
        let users: BTreeSet<String> = items.iter().flat_map(|i| i.users.iter().cloned()).collect();
        let exported: Vec<String> = o.loaded.laws.iter().find(|l| l.name == name).map(|l| l.exported.iter().cloned().collect()).unwrap_or_default();
        if json {
            doc.push(serde_json::json!({ "module": name, "exports": exported, "used_by": users,
                "signals": items.iter().filter(|i| i.what == "signal").map(|i| serde_json::json!({"signal": i.name, "called_by": i.users, "contract": contract(&o, &all, &i.name, "").iter().map(|l| l.trim().to_string()).collect::<Vec<_>>(), "cascade": cascade_of(&i.name)})).collect::<Vec<_>>(),
                "events": items.iter().filter(|i| i.what == "event").map(|i| serde_json::json!({"event": i.name, "heard_by": i.users})).collect::<Vec<_>>() }));
            continue;
        }
        println!("{} — {}", name, if users.is_empty() { "used by no other module".to_string() } else { format!("used by {}", users.iter().cloned().collect::<Vec<_>>().join(", ")) });
        println!("  the law exports: {}", if exported.is_empty() { "—".to_string() } else { exported.join(", ") });
        for i in items.iter().filter(|i| i.what == "signal") {
            println!("  signal, called by {}:", i.users.iter().cloned().collect::<Vec<_>>().join(", "));
            for l in contract(&o, &all, &i.name, "    ") { println!("{}", l); }
            println!("    cascade: {}", cascade_of(&i.name));
        }
        for i in items.iter().filter(|i| i.what == "event") {
            let emitters: Vec<String> = all.iter().filter(|s| o.analysis.of.get(&s.cell.name) == Some(&name)).flat_map(|s| s.bones.iter().filter(|b| b.frame.emits.contains(&i.name)).map(move |b| format!("{}.{}", s.cell.name, b.name))).collect();
            let heard: Vec<String> = all.iter().filter(|s| o.analysis.of.get(&s.cell.name).is_some_and(|m| i.users.contains(m))).flat_map(|s| s.bones.iter().filter(|b| b.name == i.name).map(move |b| format!("{}.{}", s.cell.name, super::skeleton::bone_head(b).replacen("signal ", "", 1)))).collect();
            println!("  event `{}`, emitted by {} — heard by {}: {}", i.name, emitters.join(", "), i.users.iter().cloned().collect::<Vec<_>>().join(", "), heard.join(", "));
            for h in all.iter().filter(|s| o.analysis.of.get(&s.cell.name).is_some_and(|m| i.users.contains(m))).flat_map(|s| s.bones.iter().filter(|b| b.name == i.name).map(move |b| format!("{}.{}", s.cell.name, b.name))) {
                println!("    {} — {}", h, cascade_of(&h));
            }
        }
        println!();
    }
    if json { println!("{}", serde_json::to_string_pretty(&serde_json::json!({"schema": "soma.module.frontier/1", "modules": doc})).unwrap_or_default()); }
}

/// The declaration of each signal in the text a lock entry holds: name -> its lines.
fn signal_blocks(text: &str) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    let mut at: Option<String> = None;
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with("//~") { at = None; continue; }
        if let Some(rest) = t.strip_prefix("signal ").or_else(|| t.strip_prefix("tool ")) {
            let name = rest.split('(').next().unwrap_or("").trim().to_string();
            out.insert(name.clone(), format!("{}\n", t));
            at = Some(name);
        } else if t.starts_with('}') || t.starts_with("promise ") || t.starts_with("//") { at = None; }
        else if let Some(n) = &at { if let Some(b) = out.get_mut(n) { b.push_str(t); b.push('\n'); } }
    }
    out
}

/// What an amendment does to the frontiers (RFC 0008): for each module one
/// of whose skeletons changed, either the modules to verify again, or that
/// the change stays inside.
pub fn frontier_note(o: &Opened, old: &crate::checker::lock::Lock, now: &[crate::checker::lock::Entry]) -> Vec<String> {
    let mut out = Vec::new();
    if !o.analysis.measure.chosen { return out; }
    let all = frame::build(&o.program);
    let mut touched: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)> = BTreeMap::new();   // module -> (what of its frontier changed, who uses that)
    for new in now {
        let Some(m) = o.analysis.of.get(&new.name) else { continue };
        let was = old.entries.iter().find(|e| e.name == new.name);
        if was.is_some_and(|w| w.hash == new.hash) { continue; }
        let entry = touched.entry(m.clone()).or_default();
        let (before, after) = (was.map(|w| signal_blocks(&w.text)).unwrap_or_default(), signal_blocks(&new.text));
        let changed: BTreeSet<String> = before.keys().chain(after.keys()).filter(|n| before.get(*n) != after.get(*n)).cloned().collect();
        for item in o.analysis.frontier.get(m).into_iter().flatten() {
            let hit = match item.what {
                "signal" => item.name.split_once('.').is_some_and(|(c, n)| c == new.name && changed.contains(n)),
                _ => all.iter().filter(|s| s.cell.name == new.name).any(|s| s.bones.iter().any(|b| changed.contains(&b.name) && b.frame.emits.contains(&item.name))),
            };
            if hit { entry.0.insert(if item.what == "signal" { format!("`{}`", item.name) } else { format!("the event `{}`", item.name) }); entry.1.extend(item.users.iter().cloned()); }
        }
    }
    // a skeleton the lock held and the program no longer has
    for gone in old.entries.iter().filter(|e| e.name != crate::checker::lock::VERIFY_ENTRY && !now.iter().any(|n| n.name == e.name)) {
        out.push(format!("`{}` is gone: whatever module used it is to be verified again", gone.name));
    }
    for (m, (what, users)) in touched {
        if what.is_empty() { out.push(format!("frontier of {} unchanged: the change stays inside the module", m)); }
        else { out.push(format!("frontier of {} changed ({}): {} to verify again", m, what.into_iter().collect::<Vec<_>>().join(", "), users.into_iter().collect::<Vec<_>>().join(", "))); }
    }
    out
}

/// `soma test app.cell --module Law` / `--affected Law`: the tests under the
/// rules of one module — and, for `--affected`, of every module above it
/// (what a change in it can break).
pub fn cmd_test_module(path: &PathBuf, name: &str, above: bool, json: bool) -> ! {
    let (loaded, root) = load(path);
    let the_law = law_or_exit(&loaded, name).name.clone();
    let mut laws: Vec<String> = vec![the_law.clone()];
    if above { laws.extend(loaded.laws.iter().filter(|l| law::below(&loaded.laws, &l.name).contains(&the_law)).map(|l| l.name.clone())); }
    let rules: BTreeSet<&str> = loaded.laws.iter().filter(|l| laws.contains(&l.name)).flat_map(|l| l.rules.iter().map(|r| r.id.as_str())).collect();
    let beside = law::tests_beside(&root);
    let wanted: BTreeSet<String> = beside.iter().filter(|(rule, _)| rules.contains(rule.as_str())).flat_map(|(_, tests)| tests.iter().cloned()).collect();
    let said = if above && laws.len() > 1 { format!("the module {} and the modules above it ({})", the_law, laws[1..].join(", ")) } else { format!("the module {}", the_law) };
    if wanted.is_empty() {
        eprintln!("no test under a rule of {} — a test says which rules it shows at work: `cell test Name under \"ID\" {{ … }}`", said);
        if json { println!("{}", serde_json::json!({"modules": laws, "tests": [], "files": [], "ok": false, "note": "no test under a rule of these modules"})); }
        std::process::exit(1);
    }
    let mut files: Vec<PathBuf> = Vec::new();
    for dir in [root.clone(), root.join("tests")] {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut found: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "cell")).collect();
        found.sort();
        for f in found {
            let Ok(text) = std::fs::read_to_string(&f) else { continue };
            if wanted.iter().any(|t| text.contains(&format!("cell test {} ", t)) || text.contains(&format!("cell test {}{{", t))) { files.push(f); }
        }
    }
    if !json { println!("the tests of {}: {} test cell{} under {} rule{}, in {} file{}\n", said, wanted.len(), if wanted.len() == 1 { "" } else { "s" }, rules.len(), if rules.len() == 1 { "" } else { "s" }, files.len(), if files.len() == 1 { "" } else { "s" }); }
    let me = std::env::current_exe().unwrap_or_else(|e| { eprintln!("error: cannot locate the soma binary: {e}"); std::process::exit(1) });
    let only = wanted.iter().cloned().collect::<Vec<_>>().join(",");
    let mut failed = 0;
    let mut docs: Vec<serde_json::Value> = Vec::new();
    for f in &files {
        let mut cmd = std::process::Command::new(&me);
        cmd.arg("test").arg(f).env("SOMA_TEST_ONLY", &only);
        if json {
            let out = cmd.arg("--json").output().ok();
            let text = out.as_ref().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
            let doc: serde_json::Value = text.find('{').and_then(|i| serde_json::from_str(&text[i..]).ok()).unwrap_or(serde_json::json!({"file": f.display().to_string(), "ok": false, "error": "no answer"}));
            if doc["ok"] != true { failed += 1; }
            docs.push(doc);
        } else {
            println!("── {}", f.strip_prefix(&root).unwrap_or(f).display());
            if !cmd.status().is_ok_and(|s| s.success()) { failed += 1; }
        }
    }
    if json { println!("{}", serde_json::to_string_pretty(&serde_json::json!({"modules": laws, "tests": wanted, "files": docs, "ok": failed == 0})).unwrap_or_default()); }
    else { println!("\n{} — {} of {} file{} with a failing test", said, failed, files.len(), if files.len() == 1 { "" } else { "s" }); }
    std::process::exit(if failed == 0 { 0 } else { 1 })
}

/// `soma module app.cell Law`: what one reads to work in a module, in one
/// stream — its law; its cells and signals, with frames and comments; of
/// each law it uses, what that law exports and the signals this module
/// calls there, by their contract. Never the inside of a neighbour.
pub fn cmd_module(path: &PathBuf, name: &str, json: bool) {
    let o = open(path);
    let the_law = law_or_exit(&o.loaded, name);
    let all = frame::build(&o.program);
    let mut text = String::new();
    let law_text = o.loaded.files.iter().find(|(f, _)| f == &the_law.file).map(|(_, t)| t.clone()).unwrap_or_default();
    text.push_str(&format!("══ the module {} — its law ({})\n\n{}\n", the_law.name, the_law.file, law_text.trim_end()));
    let mine: Vec<&frame::CellSkeleton> = all.iter().filter(|s| s.cell.skeleton && o.analysis.of.get(&s.cell.name) == Some(&the_law.name)).collect();
    let mut signals = 0;
    text.push_str(&format!("\n\n══ its cells ({})\n", if mine.is_empty() { "none says `of` this law yet".to_string() } else { mine.iter().map(|s| s.cell.name.clone()).collect::<Vec<_>>().join(", ") }));
    for sk in &mine {
        signals += sk.bones.iter().filter(|b| b.in_face).count();
        text.push_str(&format!("\n{}", super::skeleton::render_cell_view(&o.program, &o.source, &all, sk)));
    }
    let mut frontier = 0;
    for (u, _) in &the_law.uses {
        let Some(other) = o.loaded.laws.iter().find(|l| &l.name == u) else { continue };
        text.push_str(&format!("\n══ the frontier of {}, which this law uses — what it exports, and what this module calls there\n\n", u));
        for t in other.entities.iter().filter(|t| other.exported.contains(&t.name)) { text.push_str(&format!("  export entity {} \"{}\"\n", t.name, t.definition)); frontier += 1; }
        for s in other.states.iter().filter(|s| other.exported.contains(&s.name)) { text.push_str(&format!("  export state  {}({}): {} \"{}\"\n", s.name, s.entity, s.ty, s.definition)); frontier += 1; }
        for t in other.terms.iter().filter(|t| other.exported.contains(&t.name)) { text.push_str(&format!("  export term   {} \"{}\"\n", t.name, t.definition)); frontier += 1; }
        let called: Vec<&modules::Frontier> = o.analysis.frontier.get(u).into_iter().flatten().filter(|i| i.users.contains(&the_law.name)).collect();
        for i in &called {
            frontier += 1;
            if i.what == "signal" { text.push('\n'); for l in contract(&o, &all, &i.name, "  ") { text.push_str(&l); text.push('\n'); } }
            else { text.push_str(&format!("\n  event `{}`, heard here\n", i.name)); }
        }
    }
    // a link the law does not allow is shown for what it is: the module reads it today
    let outside: Vec<String> = o.analysis.observed.iter().filter(|((a, b), _)| a == &the_law.name && !the_law.uses.iter().any(|(u, _)| u == b)).map(|((_, b), sites)| format!("{} ({} link{})", b, sites.len(), if sites.len() == 1 { "" } else { "s" })).collect();
    if !outside.is_empty() { text.push_str(&format!("\n══ links the law does not allow — not part of what this module may read: {}\n", outside.join(", "))); }
    let tokens = text.chars().count() / 4;
    let manifest = crate::pkg::manifest::Manifest::load(&o.root.join("soma.toml")).ok();
    let budget = manifest.as_ref().and_then(|m| m.modules.reading_tokens);
    let last = format!("{} rule{}, {} signal{}, {} element{} of frontier, about {} tokens to read{}", the_law.rules.len(), if the_law.rules.len() == 1 { "" } else { "s" }, signals, if signals == 1 { "" } else { "s" },
        frontier, if frontier == 1 { "" } else { "s" }, tokens,
        match budget { Some(b) if tokens > b => format!(" — past the reading budget of {} (`[modules] reading_tokens` in soma.toml)", b), Some(b) => format!(" (budget: {})", b), None => String::new() });
    if json {
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({ "schema": "soma.module/1", "module": the_law.name, "law": the_law.file,
            "cells": mine.iter().map(|s| s.cell.name.clone()).collect::<Vec<_>>(), "uses": the_law.uses.iter().map(|(u, _)| u.clone()).collect::<Vec<_>>(),
            "rules": the_law.rules.len(), "signals": signals, "frontier": frontier, "tokens": tokens, "budget": budget, "text": text })).unwrap_or_default());
    } else {
        print!("{}", text);
        println!("\n{}", last);
    }
}

/// The two graphs of `soma law --graph` (RFC 0008): what the laws declare,
/// what the skeleton shows, and where they differ.
pub fn graphs(o: &Opened) -> (Vec<String>, serde_json::Value) {
    let mut lines = Vec::new();
    let declared: Vec<(String, String)> = o.loaded.laws.iter().flat_map(|l| l.uses.iter().map(move |(u, _)| (l.name.clone(), u.clone()))).collect();
    if !o.loaded.modules && !o.analysis.measure.chosen { return (lines, serde_json::Value::Null); }
    let observed: BTreeSet<(String, String)> = o.analysis.observed.keys().cloned().collect();
    lines.push("the modules — what the laws declare (`uses`), and what the skeleton shows (calls, and events heard):\n".to_string());
    for l in &o.loaded.laws {
        let d: Vec<String> = l.uses.iter().map(|(u, _)| u.clone()).collect();
        let obs: Vec<String> = observed.iter().filter(|(a, _)| a == &l.name).map(|(_, b)| b.clone()).collect();
        lines.push(format!("  {:<28} declares: {:<32} observed: {}", l.name, if d.is_empty() { "—".to_string() } else { d.join(", ") }, if obs.is_empty() { "—".to_string() } else { obs.join(", ") }));
    }
    let undeclared: Vec<&(String, String)> = observed.iter().filter(|p| !declared.contains(p)).collect();
    let unobserved: Vec<&(String, String)> = declared.iter().filter(|p| !observed.contains::<(String, String)>(*p)).collect();
    lines.push(String::new());
    if !o.analysis.measure.chosen { lines.push("no skeleton says `of`: nothing is observed yet.".to_string()); }
    lines.push(format!("observed and not declared: {}", if undeclared.is_empty() { "none".to_string() } else { undeclared.iter().map(|(a, b)| format!("{} → {} ({})", a, b, o.analysis.observed.get(&(a.clone(), b.clone())).map(|s| s.len()).unwrap_or(0))).collect::<Vec<_>>().join(", ") }));
    lines.push(format!("declared and not observed: {}", if unobserved.is_empty() { "none".to_string() } else { unobserved.iter().map(|(a, b)| format!("{} → {}", a, b)).collect::<Vec<_>>().join(", ") }));
    // RFC 0010: the third graph — who emits, who hears, between modules
    let events: Vec<String> = o.analysis.observed.iter().flat_map(|((a, b), sites)| sites.iter().filter(|s| s.contains(" hears ")).map(move |s| format!("{} ← {}: {}", a, b, s))).collect();
    lines.push(format!("\nthe events between modules ({}) — a listener runs inside its emitter's call:", events.len()));
    for e in &events { lines.push(format!("  {}", e)); }
    lines.push(format!("\nan order of work, from what the laws declare — a law after the laws it uses:\n"));
    for (i, n) in law::order(&o.loaded.laws).iter().enumerate() { lines.push(format!("  {:>2}. {}", i + 1, n)); }
    lines.push(String::new());
    let doc = serde_json::json!({
        "declared": declared.iter().map(|(a, b)| serde_json::json!([a, b])).collect::<Vec<_>>(),
        "observed": observed.iter().map(|(a, b)| serde_json::json!({"from": a, "to": b, "links": o.analysis.observed.get(&(a.clone(), b.clone()))})).collect::<Vec<_>>(),
        "observed_not_declared": undeclared.iter().map(|(a, b)| serde_json::json!([a, b])).collect::<Vec<_>>(),
        "declared_not_observed": unobserved.iter().map(|(a, b)| serde_json::json!([a, b])).collect::<Vec<_>>(),
        "order": law::order(&o.loaded.laws),
    });
    (lines, doc)
}

/// `soma migrate --modules`: what `uses`, `export` and `of` a project
/// written before the modules would say — proposed, never written.
pub fn cmd_migrate(path: &PathBuf, json: bool) {
    let root = root_of(path);
    let manifest = crate::pkg::manifest::Manifest::load(&root.join("soma.toml")).ok();
    let loaded = law::load(manifest.as_ref(), &root);
    if loaded.laws.is_empty() { eprintln!("this project is under no law: there is nothing to turn into modules  (`soma docs modules`)"); std::process::exit(1); }
    // a symbol declared twice: the first law keeps it and exports it, the others use that law
    let mut exports: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut uses: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut drop: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut differ: Vec<String> = Vec::new();
    for (i, l) in loaded.laws.iter().enumerate() {
        let names: Vec<(String, String)> = l.entities.iter().map(|t| (t.name.clone(), format!("entity {}", t.definition)))
            .chain(l.states.iter().map(|s| (s.name.clone(), format!("state ({}): {} {}", s.entity, s.ty, s.definition))))
            .chain(l.terms.iter().map(|t| (t.name.clone(), format!("term {}", t.definition))))
            .chain(l.actions.iter().map(|a| (a.name.clone(), format!("action {:?} {}", a.params, a.definition)))).collect();
        for (n, written) in names {
            let Some(first) = loaded.laws[..i].iter().find(|o| law::owner_of(std::slice::from_ref(*o), &n).is_some()) else { continue };
            exports.entry(first.name.clone()).or_default().insert(n.clone());
            uses.entry(l.name.clone()).or_default().insert(first.name.clone());
            drop.entry(l.file.clone()).or_default().push(n.clone());
            let theirs = first.entities.iter().find(|t| t.name == n).map(|t| format!("entity {}", t.definition))
                .or_else(|| first.states.iter().find(|s| s.name == n).map(|s| format!("state ({}): {} {}", s.entity, s.ty, s.definition)))
                .or_else(|| first.terms.iter().find(|t| t.name == n).map(|t| format!("term {}", t.definition)))
                .or_else(|| first.actions.iter().find(|a| a.name == n).map(|a| format!("action {:?} {}", a.params, a.definition)));
            if theirs.as_deref() != Some(written.as_str()) { differ.push(format!("`{}`: {} and {} do not declare it in the same words — the owner of the laws says which is meant", n, first.file, l.file)); }
            if first.actions.iter().any(|a| a.name == n) { differ.push(format!("`{}` is an action declared by {} and {}: an action has one law, and is not exported", n, first.file, l.file)); }
        }
    }
    // the law of a cell: the one most of its debts are in
    let program_path = if path.is_file() && path.extension().is_some_and(|x| x == "cell") { Some(path.clone()) } else {
        manifest.as_ref().map(|m| root.join(&m.package.entry)).filter(|p| p.is_file()) };
    let mut of: Vec<(String, String, Vec<String>)> = Vec::new();
    if let Some(p) = &program_path {
        let o = open(p);
        let report = law::analyse(&o.program, &o.loaded.laws, &BTreeMap::new());
        let all = frame::build(&o.program);
        for sk in all.iter().filter(|s| s.cell.skeleton) {
            let mut count: BTreeMap<String, usize> = BTreeMap::new();
            for s in &report.rules {
                let here = s.served.iter().map(|(w, _)| w).chain(s.missing.iter()).chain(s.exempt.iter().map(|(w, _)| w)).filter(|w| w.split('.').next() == Some(sk.cell.name.as_str())).count();
                if here > 0 { *count.entry(s.rule.law.clone()).or_default() += here; }
            }
            for m in &sk.cell.maps { if let Some((l, _)) = law::owner_of(&o.loaded.laws, &m.node.state) { *count.entry(l.name.clone()).or_default() += 1; } }
            let mut ranked: Vec<(String, usize)> = count.into_iter().collect();
            ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            of.push((sk.cell.name.clone(), ranked.first().map(|(l, _)| l.clone()).unwrap_or_default(), ranked.iter().skip(1).map(|(l, n)| format!("{} ({})", l, n)).collect()));
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({ "schema": "soma.migrate.modules/1",
            "laws": loaded.laws.iter().map(|l| serde_json::json!({"name": l.name, "file": l.file, "uses": uses.get(&l.name), "export": exports.get(&l.name), "remove": drop.get(&l.file)})).collect::<Vec<_>>(),
            "cells": of.iter().map(|(c, l, others)| serde_json::json!({"cell": c, "of": l, "also_owes": others})).collect::<Vec<_>>(), "to_decide": differ })).unwrap_or_default());
        return;
    }
    println!("what this project would say with the modules (RFC 0008) — proposed from what it declares twice and from the debts of its cells. Nothing is written: a law is changed by the person who owns it.\n");
    for l in &loaded.laws {
        println!("{} — law {}", l.file, l.name);
        for u in uses.get(&l.name).into_iter().flatten() { println!("    add     uses {}", u); }
        for e in exports.get(&l.name).into_iter().flatten() { println!("    add     export   before the declaration of `{}`", e); }
        for d in drop.get(&l.file).into_iter().flatten() { println!("    remove  the declaration of `{}` (its owner exports it)", d); }
        if !uses.contains_key(&l.name) && !exports.contains_key(&l.name) { println!("    nothing: it shares no declaration with another law (what its SENTENCES lean on is not read here)"); }
    }
    if !of.is_empty() {
        println!("\nthe cells:");
        for (c, l, others) in &of {
            if l.is_empty() { println!("    skeleton {}   — owes nothing and maps nothing: its law is to be said by hand", c); }
            else { println!("    skeleton {} of {}{}", c, l, if others.is_empty() { String::new() } else { format!("   — it also owes rules of {}: refused until they move", others.join(", ")) }); }
        }
    }
    if !differ.is_empty() { println!("\nto decide first:"); for d in &differ { println!("    {}", d); } }
    println!("\nthen: `soma law . --modules` judges the laws alone; `soma check` the links between the cells.");
}

/// `soma skeleton app.cell Cell.signal --cascade`: what a call of it can set off (RFC 0010).
pub fn cmd_cascade(path: &PathBuf, target: &str, depth: Option<usize>, json: bool) {
    let o = open(path);
    let all = frame::build(&o.program);
    let c = crate::checker::cascade::Program::new(&o.program, &all);
    if target.is_empty() || !c.has(target) {
        let names: Vec<String> = all.iter().flat_map(|s| s.bones.iter().filter(|b| b.in_face).map(move |b| format!("{}.{}", s.cell.name, b.name))).collect();
        let t = target.to_lowercase();
        let mut near: Vec<&String> = names.iter().filter(|n| { let l = n.to_lowercase(); !t.is_empty() && (l.contains(&t) || t.contains(&l) || l.split('.').nth(1) == t.split('.').nth(1)) }).take(3).collect();
        if near.is_empty() { near = names.iter().filter(|n| n.split('.').next() == t.split('.').next().map(|x| x).filter(|x| !x.is_empty()).map(|_| target.split('.').next().unwrap_or("")) ).take(3).collect(); }
        eprintln!("{} — `soma skeleton app.cell Cell.signal --cascade`{}", if target.is_empty() { "the cascade is of one signal".to_string() } else { format!("no signal `{}`", target) },
            if near.is_empty() { String::new() } else { format!("; the closest: {}", near.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")) });
        std::process::exit(4);
    }
    let tree = c.tree(target, depth.unwrap_or(64));
    let line = crate::checker::cascade::summary(&tree);
    if json {
        let esc: Vec<serde_json::Value> = crate::checker::cascade::escaping(&tree).into_iter().map(|(r, p, l)| serde_json::json!({"refusal": r, "path": p, "under_a_listener": l})).collect();
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({"schema": "soma.cascade/1", "signal": target, "summary": line, "reaching_the_caller": esc,
            "modules": crate::checker::cascade::modules_crossed(&tree), "tree": tree})).unwrap_or_default());
        return;
    }
    print!("{}", crate::checker::cascade::render(&tree));
    println!("{}", line);
    println!("(on the frames, with what the bodies written so far show: a body may do less than its frame allows — this is what CAN happen)");
}
