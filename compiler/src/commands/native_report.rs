//! `soma check app.cell --target native`: what a strict native build would
//! compile, route by route, and what stops it.
//!
//! A route is served natively only if EVERY handler it reaches compiles: no
//! path of its call graph may fall back on the interpreter. So the report is
//! per route — the handlers reached, and for each one that does not compile
//! the first construct that blocks it, with the path of calls from the route.
//! A percentage of lines compiled would say nothing of that.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use crate::ast::*;
use crate::checker::{frame, native};
use super::{lex_with_location, parse_with_location, read_source, resolve_imports};

struct Handler<'a> {
    cell: &'a str,
    on: &'a OnSection,
    calls: Vec<String>,
    hole: bool,
}

/// Why this handler does not compile natively, or `None` when it does.
fn blocked(h: &Handler, siblings: &native::NativeSiblings) -> Option<String> {
    if h.hole { return Some("it has no body yet (a hole of the skeleton)".to_string()); }
    native::check_native_handler(&h.on.signal_name, &h.on.params, &h.on.body, siblings).err().map(|e| {
        // the reason is written for a handler marked [native]: keep the construct, drop the advice about the marker
        let r = e.reason.split(" (a [native] handler").next().unwrap_or(&e.reason).to_string();
        r.replace("calls '_coalesce', which is not a [native] handler of this cell", "uses `??`, which the native vocabulary does not have")
            .replace(", which is not a [native] handler of this cell", ", which the native vocabulary does not have")
            .replace(" (not allowed in native handlers)", ", which the native vocabulary does not have")
    })
}

pub fn cmd_native_report(path: &PathBuf, json: bool) {
    let source = read_source(path);
    let file_str = path.display().to_string();
    let tokens = lex_with_location(&source, Some(&file_str));
    let mut program = parse_with_location(tokens, Some(&source), Some(&file_str));
    resolve_imports(&mut program, path);
    let skeletons = frame::build(&program);

    // every handler of the program, by `Cell.handler`
    let mut handlers: BTreeMap<String, Handler> = BTreeMap::new();
    let mut routes: Vec<String> = Vec::new();
    // signals of a skeleton with no body yet: nothing to compile, and not a route that passes
    let mut holes: Vec<String> = Vec::new();
    let any_entry = skeletons.iter().any(|sk| sk.bones.iter().any(|b| b.frame.entry));
    for sk in &skeletons {
        if matches!(sk.cell.kind, CellKind::Test | CellKind::Type) { continue; }
        let names: BTreeSet<&str> = sk.cell.sections.iter().filter_map(|s| match &s.node { Section::OnSignal(o) => Some(o.signal_name.as_str()), _ => None }).collect();
        // every handler, helpers included (a helper is no bone: its effects are in the frame of who calls it)
        for on in sk.cell.sections.iter().filter_map(|s| match &s.node { Section::OnSignal(o) => Some(o), _ => None }) {
            let who = format!("{}.{}", sk.cell.name, on.signal_name);
            if handlers.contains_key(&who) { continue; }
            let mut called = Vec::new();
            crate::checker::dispatch::collect_calls(&on.body, &mut called);
            let mut calls: Vec<String> = called.iter().filter(|c| names.contains(c.as_str()) && **c != on.signal_name).map(|c| format!("{}.{}", sk.cell.name, c)).collect();
            let bone = sk.bones.iter().find(|b| b.name == on.signal_name);
            if let Some(b) = bone {
                let frame = b.inferred.as_ref().unwrap_or(&b.frame);
                calls.extend(frame.calls.iter().chain(b.frame.calls.iter()).map(|c| if c.contains('.') { c.clone() } else { format!("{}.{}", sk.cell.name, c) }));
            }
            calls.sort(); calls.dedup();
            handlers.insert(who, Handler { cell: &sk.cell.name, on, calls, hole: false });
        }
        for b in &sk.bones {
            let who = format!("{}.{}", sk.cell.name, b.name);
            if let Some(h) = handlers.get_mut(&who) { h.hole = b.hole; } else if b.hole { holes.push(who.clone()); }
            // a route: what is called from outside — the signals that say `entry`,
            // or, in a program that declares none, every public handler
            let public = !b.name.starts_with('_');
            if handlers.contains_key(&who) && ((any_entry && b.frame.entry) || (!any_entry && public && (b.in_face || !sk.cell.skeleton))) { routes.push(who); }
        }
    }
    // in a native build every handler of a cell is a sibling of the others
    let mut siblings_of: BTreeMap<&str, native::NativeSiblings> = BTreeMap::new();
    for h in handlers.values() { siblings_of.entry(h.cell).or_default().insert(h.on.signal_name.clone()); }
    let reasons: BTreeMap<&String, Option<String>> = handlers.iter().map(|(who, h)| (who, blocked(h, &siblings_of[h.cell]))).collect();

    // per route: what it reaches, by the shortest path of calls
    let mut report = Vec::new();
    for route in &routes {
        let mut path_to: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut queue = std::collections::VecDeque::from([route.clone()]);
        path_to.insert(route.clone(), vec![route.clone()]);
        while let Some(who) = queue.pop_front() {
            let Some(h) = handlers.get(&who) else { continue };
            let here = path_to[&who].clone();
            for c in &h.calls {
                if !handlers.contains_key(c) || path_to.contains_key(c) { continue; }
                let mut p = here.clone();
                p.push(c.clone());
                path_to.insert(c.clone(), p);
                queue.push_back(c.clone());
            }
        }
        let reached: BTreeSet<&String> = path_to.keys().collect();
        let blocking: Vec<(Vec<String>, String)> = path_to.iter().filter_map(|(who, p)| reasons.get(who).and_then(|r| r.clone()).map(|r| (p.clone(), r))).collect();
        report.push((route.clone(), reached.len(), blocking));
    }
    let servable = report.iter().filter(|(_, _, b)| b.is_empty()).count();

    if json {
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({
            "schema": "soma.native.report/1", "program": file_str, "routes": report.len(), "servable_natively": servable, "holes": holes,
            "report": report.iter().map(|(route, reached, blocking)| serde_json::json!({
                "route": route, "handlers_reached": reached, "compiles": blocking.is_empty(),
                "blocked_by": blocking.iter().map(|(p, r)| serde_json::json!({ "path": p, "handler": p.last(), "reason": r })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })).unwrap_or_default());
    } else {
        println!("native target, strict — {}: a route is served natively only if every handler it reaches compiles\n", file_str);
        for (route, reached, blocking) in &report {
            if blocking.is_empty() {
                println!("  ✓ {} — {} handler{} reached, all compile", route, reached, if *reached == 1 { "" } else { "s" });
                continue;
            }
            println!("  ✗ {} — {} handler{} reached, {} do{} not compile", route, reached, if *reached == 1 { "" } else { "s" }, blocking.len(), if blocking.len() == 1 { "es" } else { "" });
            for (p, reason) in blocking { println!("      {}: {}", p.join(" → "), reason); }
        }
        println!("\n{} of {} route{} can be served natively today{}", servable, report.len(), if report.len() == 1 { "" } else { "s" },
            if servable < report.len() { " — a strict native build of this program stops here; the interpreter serves it" } else { "" });
        if !holes.is_empty() { println!("{} signal{} with no body yet, so nothing to compile: {}", holes.len(), if holes.len() == 1 { "" } else { "s" }, holes.join(", ")); }
        if !any_entry { println!("(no signal says `entry`: every public handler was taken as a route)"); }
    }
    if servable < report.len() || !holes.is_empty() { std::process::exit(1); }
}
