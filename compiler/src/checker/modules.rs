//! RFC 0008 — a module is a law; here, the skeleton against the modules of
//! the law: `skeleton Invoices of Invoice`. What a cell may map, owe, call
//! and hear is what its law allows; what the frames show and nothing refuses
//! (a flow that comes back, a listener that can fail, a copy) is measured.
//!
//! Everything is read on the frames: no body is looked at.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::*;
use crate::checker::{frame, law};

pub struct Issue {
    pub kind: &'static str,
    pub warning: bool,
    pub message: String,
    pub span: Span,
}

/// Something of a module another module leans on: a signal it calls, an event it hears.
#[derive(Debug, Clone)]
pub struct Frontier {
    /// "signal" | "event"
    pub what: &'static str,
    /// `Cell.signal`, or the event's name
    pub name: String,
    /// the modules that call or hear it
    pub users: BTreeSet<String>,
}

#[derive(Debug, Default, Clone)]
pub struct Measure {
    /// the laws of the program
    pub modules: usize,
    /// a skeleton says `of`: the links are judged
    pub chosen: bool,
    /// links between two modules the law does not allow
    pub links: Vec<String>,
    /// sets of modules a flow of calls and events leaves and comes back to
    pub reentrant: Vec<String>,
    /// listeners of another module's event that reach a guarded signal
    pub fallible: Vec<String>,
    /// slots that hold what another module owns
    pub copies: Vec<String>,
    /// rules in sentences that name no symbol of another law: their support is a lower bound
    pub lower_support: usize,
}

#[derive(Default)]
pub struct Analysis {
    /// cell -> the law it realizes
    pub of: BTreeMap<String, String>,
    pub issues: Vec<Issue>,
    pub measure: Measure,
    /// module -> what other modules use of it
    pub frontier: BTreeMap<String, Vec<Frontier>>,
    /// (from module, to module) -> the links observed: `Cell.a calls Cell.b`, `Cell.a hears e of Cell.b`
    pub observed: BTreeMap<(String, String), Vec<String>>,
}

fn qualified(cell: &str, name: &str) -> String {
    if name.contains('.') { name.to_string() } else { format!("{}.{}", cell, name) }
}

fn list(items: &[String], most: usize) -> String {
    let shown: Vec<String> = items.iter().take(most).map(|x| format!("`{}`", x)).collect();
    if items.len() > most { format!("{}, and {} more", shown.join(", "), items.len() - most) } else { shown.join(", ") }
}

pub fn analyse(program: &Program, loaded: &law::Loaded) -> Analysis {
    let mut out = Analysis::default();
    let laws = &loaded.laws;
    out.measure.modules = laws.len().max(1);
    out.measure.lower_support = laws.iter().flat_map(|l| l.rules.iter()).filter(|r| law::support(laws, r).1).count();
    if laws.is_empty() { return out; }
    let all = frame::build(program);
    let skeletons: Vec<&frame::CellSkeleton> = all.iter().filter(|s| s.cell.skeleton).collect();
    let mut spans: BTreeMap<String, Span> = BTreeMap::new();
    fn collect(cells: &[Spanned<CellDef>], spans: &mut BTreeMap<String, Span>) {
        for c in cells {
            if c.node.skeleton { spans.entry(c.node.name.clone()).or_insert(c.span); }
            for s in &c.node.sections { if let Section::Interior(i) = &s.node { collect(&i.cells, spans); } }
        }
    }
    collect(&program.cells, &mut spans);
    let span_of = |cell: &str| spans.get(cell).copied().unwrap_or(Span { start: 0, end: 0 });
    out.measure.chosen = skeletons.iter().any(|s| s.cell.of.is_some());
    if !out.measure.chosen {
        if loaded.modules && !skeletons.is_empty() {
            let first = skeletons[0];
            out.issues.push(Issue { kind: "module_missing", warning: true, span: span_of(&first.cell.name),
                message: format!("the laws say `uses` and `export`, and no skeleton says which law it realizes: the links between modules are not judged — write `skeleton {} of <Law> {{ … }}` (the laws: {})", first.cell.name, laws.iter().map(|l| l.name.clone()).collect::<Vec<_>>().join(", ")) });
        }
        return out;
    }
    // one cell, one law
    for sk in &skeletons {
        match &sk.cell.of {
            None => out.issues.push(Issue { kind: "module_missing", warning: false, span: span_of(&sk.cell.name),
                message: format!("`skeleton {}` does not say which law it realizes, and other skeletons of the program do — a cell belongs to one module: write `skeleton {} of <Law> {{ … }}` (the laws: {})", sk.cell.name, sk.cell.name, laws.iter().map(|l| l.name.clone()).collect::<Vec<_>>().join(", ")) }),
            Some(l) if !laws.iter().any(|x| &x.name == l) => out.issues.push(Issue { kind: "module_unknown", warning: false, span: span_of(&sk.cell.name),
                message: format!("`skeleton {} of {}`: no law of the project is named `{}` — the laws are {} (a law is named by its `law Name` line)", sk.cell.name, l, l, laws.iter().map(|x| x.name.clone()).collect::<Vec<_>>().join(", ")) }),
            Some(l) => { out.of.insert(sk.cell.name.clone(), l.clone()); }
        }
    }
    let module = |cell: &str| -> Option<&String> { out.of.get(cell) };
    let uses = |m: &str, other: &str| laws.iter().any(|l| l.name == m && l.uses.iter().any(|(u, _)| u == other));

    // every signal of the program, by `Cell.signal`
    let mut frames: BTreeMap<String, (&frame::Frame, Span, bool)> = BTreeMap::new();
    for sk in &all {
        for b in &sk.bones { frames.insert(format!("{}.{}", sk.cell.name, b.name), (&b.frame, b.decl_span, !b.requires.is_empty())); }
    }
    let calls_of = |who: &str| -> Vec<String> {
        let cell = who.split('.').next().unwrap_or("");
        frames.get(who).map(|(f, _, _)| f.calls.iter().map(|c| qualified(cell, c)).filter(|c| frames.contains_key(c)).collect()).unwrap_or_default()
    };
    // a query: writes nothing, emits nothing, moves nothing, calls queries only
    let mut query: BTreeSet<String> = frames.iter().filter(|(_, (f, _, _))| f.writes.is_empty() && f.emits.is_empty() && f.moves.is_empty() && !f.dynamic_moves).map(|(w, _)| w.clone()).collect();
    loop {
        let drop: Vec<String> = query.iter().filter(|q| calls_of(q).iter().any(|c| !query.contains(c))).cloned().collect();
        if drop.is_empty() { break; }
        for q in drop { query.remove(&q); }
    }
    // who hears an event: every signal named after it
    let mut listeners: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let emitted: BTreeSet<String> = frames.values().flat_map(|(f, _, _)| f.emits.iter().cloned()).collect();
    for who in frames.keys() {
        let name = who.split('.').nth(1).unwrap_or("");
        if emitted.contains(name) { listeners.entry(name.to_string()).or_default().push(who.clone()); }
    }

    // the states: mapped in the module that owns them, read through queries of what the law uses
    for (cell, state, span, read) in law::maps_reading(program) {
        let Some(m) = module(&cell) else { continue };
        if let Some((owner, "state")) = law::owner_of(laws, &state) {
            if &owner.name != m {
                out.issues.push(Issue { kind: "module_maps_outside", warning: false, span,
                    message: format!("`maps {}` stands in `{}`, a cell of the module `{}`, and the state `{}` belongs to the law `{}` — a state is defined in a cell of the law that owns it: move the `maps` to a skeleton `of {}`, or have the owner of the laws move the state to `{}`", state, cell, m, state, owner.name, owner.name, m) });
            }
        }
        for who in read {
            let other = who.split('.').next().unwrap_or("");
            if other == cell { continue; }
            let Some(t) = module(other) else { continue };
            if t != m && !uses(m, t) {
                out.issues.push(Issue { kind: "module_maps_reads", warning: false, span,
                    message: format!("`maps {}` in `{}` reads through `{}`, a signal of the module `{}`, which the law `{}` does not use — a state is read from its own module or from a module its law uses: have the owner of the law add `uses {}` to `{}`, or read something else", state, cell, who, t, m, t, m) });
            } else if !query.contains(&who) {
                out.issues.push(Issue { kind: "module_maps_reads", warning: false, span,
                    message: format!("`maps {}` in `{}` reads through `{}`, which is not a query — outside its cell a `maps` reads through a signal whose frame writes nothing, emits nothing, moves nothing and calls queries only", state, cell, who) });
            }
        }
    }

    // the debts: a signal owes its own law only
    let rule_law: BTreeMap<&str, &str> = laws.iter().flat_map(|l| l.rules.iter().map(move |r| (r.id.as_str(), l.name.as_str()))).collect();
    for sk in &skeletons {
        let Some(m) = module(&sk.cell.name) else { continue };
        for b in sk.bones.iter().filter(|b| b.in_face) {
            let who = format!("{}.{}", sk.cell.name, b.name);
            let mut foreign: Vec<(String, String)> = Vec::new();
            for t in &b.frame.realizes {
                if let Some(id) = t.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
                    if let Some(l) = rule_law.get(id) { if *l != m.as_str() { foreign.push((format!("the rule {}", t), l.to_string())); } }
                } else if let Some((owner, kind)) = law::owner_of(laws, t) {
                    if &owner.name != m { foreign.push((format!("`{}`, {} {}", t, if kind.starts_with(['a', 'e']) { "an" } else { "a" }, kind), owner.name.clone())); }
                }
            }
            for id in &b.frame.under {
                if let Some(l) = rule_law.get(id.as_str()) { if *l != m.as_str() { foreign.push((format!("the rule \"{}\" (`under`)", id), l.to_string())); } }
            }
            foreign.dedup();
            for (what, l) in foreign {
                out.issues.push(Issue { kind: "module_foreign_debt", warning: false, span: b.decl_span,
                    message: format!("`{}` is a signal of the module `{}` and realizes {} of the law `{}` — a signal owes the rules of its own law: realize something of `{}` (one rule of it: `realizes \"ID\"`), or have the owner of the laws split the rule, one part in each law", who, m, what, l, m) });
            }
        }
    }

    // a test under a rule belongs to the module of the rule: it mocks its own
    // module, or the frontier of a module its law uses
    for cell in program.cells.iter().filter(|c| matches!(c.node.kind, CellKind::Test) && !c.node.under.is_empty()) {
        let mine: BTreeSet<&str> = cell.node.under.iter().filter_map(|id| rule_law.get(id.as_str()).copied()).collect();
        if mine.is_empty() { continue; }
        for section in &cell.node.sections {
            let Section::Rules(rules) = &section.node else { continue };
            for rule in &rules.rules {
                let Rule::MockHandler { name, .. } = &rule.node else { continue };
                let Some((target, _)) = name.split_once('.') else { continue };
                let Some(t) = module(target) else { continue };
                if mine.iter().any(|m| *m == t.as_str() || uses(m, t)) { continue; }
                out.issues.push(Issue { kind: "module_flow", warning: true, span: rule.span,
                    message: format!("the test `{}` is under a rule of the module {} and mocks `{}`, a signal of the module `{}`, which {} not use — a test of a module mocks its own module or the frontier of a module its law uses: what it replaces here is something its module may not reach", cell.node.name, mine.iter().map(|m| format!("`{}`", m)).collect::<Vec<_>>().join(", "), name, t, if mine.len() == 1 { "its law does" } else { "their laws do" }) });
            }
        }
    }

    // the links: a call goes down, an event goes up
    let mut outside: BTreeMap<(String, String, &'static str), Vec<(String, Span)>> = BTreeMap::new();
    let mut flow: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut flow_by: BTreeMap<(String, String), String> = BTreeMap::new();
    for (who, (f, span, _)) in &frames {
        let cell = who.split('.').next().unwrap_or("");
        let Some(m) = module(cell) else { continue };
        for c in calls_of(who) {
            let Some(t) = module(c.split('.').next().unwrap_or("")) else { continue };
            if t == m { continue; }
            let said = format!("{} calls {}", who, c);
            out.observed.entry((m.clone(), t.clone())).or_default().push(said.clone());
            let item = out.frontier.entry(t.clone()).or_default();
            match item.iter_mut().find(|x| x.what == "signal" && x.name == c) { Some(x) => { x.users.insert(m.clone()); } None => item.push(Frontier { what: "signal", name: c.clone(), users: BTreeSet::from([m.clone()]) }) }
            if !uses(m, t) { outside.entry((m.clone(), t.clone(), "calls")).or_default().push((format!("{} → {}", who, c), *span)); }
            // what can trigger what: not a query, not a signal that calls and emits nothing
            let leaf = frames.get(&c).is_some_and(|(tf, _, _)| tf.calls.iter().all(|x| !frames.contains_key(&qualified(c.split('.').next().unwrap_or(""), x))) && tf.emits.is_empty());
            if !query.contains(&c) && !leaf {
                flow.entry(m.clone()).or_default().insert(t.clone());
                flow_by.entry((m.clone(), t.clone())).or_insert(said);
            }
        }
        for e in &f.emits {
            for l in listeners.get(e).into_iter().flatten() {
                let Some(t) = module(l.split('.').next().unwrap_or("")) else { continue };
                if t == m { continue; }
                let said = format!("{} hears {} of {}", l, e, who);
                out.observed.entry((t.clone(), m.clone())).or_default().push(said.clone());
                let item = out.frontier.entry(m.clone()).or_default();
                match item.iter_mut().find(|x| x.what == "event" && &x.name == e) { Some(x) => { x.users.insert(t.clone()); } None => item.push(Frontier { what: "event", name: e.clone(), users: BTreeSet::from([t.clone()]) }) }
                if !uses(t, m) { outside.entry((t.clone(), m.clone(), "hears")).or_default().push((format!("{} hears {} of {}", l, e, who), frames.get(l).map(|x| x.1).unwrap_or(*span))); }
                flow.entry(m.clone()).or_default().insert(t.clone());
                flow_by.entry((m.clone(), t.clone())).or_insert(said);
            }
        }
    }
    for ((a, b, verb), sites) in &outside {
        let names: Vec<String> = sites.iter().map(|(s, _)| s.clone()).collect();
        out.measure.links.push(format!("{} {} {}", a, verb, b));
        out.issues.push(Issue { kind: "module_link", warning: false, span: sites[0].1,
            message: if *verb == "calls" {
                format!("the module `{}` calls the module `{}`, which the law `{}` does not use ({} link{}: {}) — a call goes to a module the law uses: remove the call, or have the owner of the law add `uses {}` to `{}` (what `{}` must tell a module above it, it says by an event)", a, b, a, sites.len(), if sites.len() == 1 { "" } else { "s" }, list(&names, 4), b, a, a)
            } else {
                format!("the module `{}` hears an event of the module `{}`, which the law `{}` does not use ({} link{}: {}) — an event is heard by a module that uses its emitter: remove the listener, or have the owner of the law add `uses {}` to `{}`", a, b, a, sites.len(), if sites.len() == 1 { "" } else { "s" }, list(&names, 4), b, a)
            } });
    }

    // measured, not refused: a flow that leaves a module and comes back
    let names: Vec<String> = laws.iter().map(|l| l.name.clone()).collect();
    let reach = |from: &str| -> BTreeSet<String> {
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut todo: Vec<String> = flow.get(from).into_iter().flatten().cloned().collect();
        while let Some(x) = todo.pop() { if seen.insert(x.clone()) { todo.extend(flow.get(&x).into_iter().flatten().cloned()); } }
        seen
    };
    let mut placed: BTreeSet<String> = BTreeSet::new();
    for n in &names {
        if placed.contains(n) { continue; }
        let r = reach(n);
        if !r.contains(n) { continue; }
        // the modules it reaches that reach it back: one knot
        let knot: Vec<String> = names.iter().filter(|x| *x == n || (r.contains(*x) && reach(x).contains(n))).cloned().collect();
        for x in &knot { placed.insert(x.clone()); }
        let example = flow_by.iter().find(|((a, b), _)| knot.contains(a) && knot.contains(b)).map(|(_, s)| s.clone()).unwrap_or_default();
        out.measure.reentrant.push(format!("{} (e.g. {})", knot.join(" ↔ "), example));
        out.issues.push(Issue { kind: "module_flow", warning: true, span: Span { start: 0, end: 0 },
            message: format!("a re-entrant flow: calls and events leave {} and come back while a call is still running ({} module{}: {}; e.g. `{}`) — an invariant of one of these modules is not established where another reads it. Not refused: measured (`soma docs modules`)", if knot.len() == 1 { "this module" } else { "these modules" }, knot.len(), if knot.len() == 1 { "" } else { "s" }, knot.join(" ↔ "), example) });
    }
    // …a listener that can fail, and its emitter with it
    let guarded_actions: BTreeSet<&str> = laws.iter().flat_map(|l| l.rules.iter()).filter_map(|r| r.requires.as_ref().map(|f| f.action.as_str())).collect();
    let guarded = |who: &str| frames.get(who).is_some_and(|(f, _, contract)| *contract || f.bindings.iter().any(|(a, _)| guarded_actions.contains(a.as_str())));
    for (e, ls) in &listeners {
        let emitters: Vec<&String> = frames.iter().filter(|(_, (f, _, _))| f.emits.contains(e)).map(|(w, _)| w).collect();
        for l in ls {
            let Some(m) = module(l.split('.').next().unwrap_or("")) else { continue };
            if !emitters.iter().any(|w| module(w.split('.').next().unwrap_or("")).is_some_and(|x| x != m)) { continue; }
            let mut seen: BTreeSet<String> = BTreeSet::from([l.clone()]);
            let mut todo = vec![l.clone()];
            while let Some(x) = todo.pop() { for c in calls_of(&x) { if seen.insert(c.clone()) { todo.push(c); } } }
            let hit: Vec<String> = seen.iter().filter(|x| guarded(x)).cloned().collect();
            if hit.is_empty() { continue; }
            out.measure.fallible.push(l.clone());
            out.issues.push(Issue { kind: "module_flow", warning: true, span: frames.get(l).map(|x| x.1).unwrap_or(Span { start: 0, end: 0 }),
                message: format!("`{}` hears `{}`, an event of another module, and reaches {} the law or a contract guards ({}): when the guard refuses, the listener fails and the signal that emitted `{}` fails with it. Not refused: measured", l, e, if hit.len() == 1 { "a signal".to_string() } else { format!("{} signals", hit.len()) }, list(&hit, 3), e) });
        }
    }
    // …and a copy: a slot of one module that holds what another owns
    let below = |m: &str| law::below(laws, m);
    for sk in &skeletons {
        let Some(m) = module(&sk.cell.name) else { continue };
        let mut copies: BTreeMap<String, String> = BTreeMap::new();
        for section in &sk.cell.sections {
            let Section::Memory(mem) = &section.node else { continue };
            for h in &mem.held {
                for src in &h.node.sources {
                    let Some((c, _)) = src.split_once('.') else { continue };
                    if module(c).is_some_and(|t| t != m) { copies.entry(h.node.slot.clone()).or_insert(format!("`held` from `{}`", src)); }
                }
            }
        }
        // a slot written by a signal that calls and emits nothing, which a module below calls
        for b in &sk.bones {
            if b.frame.writes.is_empty() || !b.frame.emits.is_empty() || b.frame.calls.iter().any(|c| frames.contains_key(&qualified(&sk.cell.name, c))) { continue; }
            let me = format!("{}.{}", sk.cell.name, b.name);
            let feeder = frames.keys().find(|w| module(w.split('.').next().unwrap_or("")).is_some_and(|t| t != m && below(m).contains(t)) && calls_of(w).contains(&me));
            if let Some(f) = feeder {
                for w in &b.frame.writes { copies.entry(w.clone()).or_insert(format!("written by `{}`, which `{}` calls from below", me, f)); }
            }
        }
        for (slot, how) in copies {
            out.measure.copies.push(format!("{}.{}", sk.cell.name, slot));
            out.issues.push(Issue { kind: "module_flow", warning: true, span: span_of(&sk.cell.name),
                message: format!("`{}.{}` holds a copy of what another module owns ({}): nothing proves it equal to its original. Read the original where it is needed — a `maps` may read a query of a module the law uses — or keep the copy and say so. Not refused: measured", sk.cell.name, slot, how) });
        }
    }
    out
}
