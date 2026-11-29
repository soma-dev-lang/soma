//! What a call can set off (RFC 0010): the signals it calls, the events it
//! emits and the signals that hear them, theirs in turn — with, at each
//! node, its module, whether it is a query, a command or a listener, and
//! the refusals it can raise. Computed on the frames, which are closed; a
//! body, when there is one, adds what the frames cannot say: which calls
//! are made under `try`, which are made in a loop, and whether an event is
//! emitted before the last effect of its emitter.
//!
//! This is not a proof: a body need not do all its frame allows.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::*;
use crate::checker::frame;

#[derive(Debug, Clone, serde::Serialize)]
pub struct Node {
    /// `Cell.signal`
    pub who: String,
    pub module: Option<String>,
    /// "query" | "command" | "listener"
    pub kind: &'static str,
    /// how it is reached: "" for the root, "calls", "emits <event>"
    pub via: String,
    /// what it can refuse: `guard OVD-E02`, `require under "SUB-R01"`, `require else Tag`, `requires (contract)`
    pub refusals: Vec<String>,
    /// the call is made under `try` in its caller's body: a refusal stops there
    pub caught: bool,
    /// the call is made, or the event emitted, in a loop of its caller's body
    pub repeated: bool,
    /// events this signal emits before a later effect of its body (a write, a move, a call that changes something)
    pub emitted_early: Vec<String>,
    /// no body yet: what it refuses beyond its frame and guards, what it catches, is not known
    pub hole: bool,
    /// already shown higher in the tree
    pub seen: bool,
    pub children: Vec<Node>,
}

/// What one body does, in source order.
#[derive(Debug, Clone)]
enum Effect { Call(String), Emit(String), Write, Move, Require(Option<String>, String) }

#[derive(Debug, Clone)]
struct Step { effect: Effect, in_loop: bool, in_try: bool }

const WRITES: [&str; 8] = ["set", "delete", "push", "clear", "remove", "insert", "append", "update"];

fn calls_of(e: &Expr, out: &mut Vec<String>) { crate::checker::dispatch::collect_calls_expr_pub(e, out); }

fn expr_steps(e: &Expr, cell: &str, slots: &BTreeSet<String>, in_loop: bool, in_try: bool, out: &mut Vec<Step>) {
    if let Expr::Try(inner) = e { return expr_steps(&inner.node, cell, slots, in_loop, true, out); }
    let mut names = Vec::new();
    calls_of(e, &mut names);
    // `Other.signal(x)`: a call on a cell's name
    let text = format!("{:?}", e);
    for part in text.split("MethodCall { target: Spanned { node: Ident(\"").skip(1) {
        let owner = part.split('"').next().unwrap_or("");
        if !owner.chars().next().is_some_and(|c| c.is_uppercase()) { continue; }
        let Some(rest) = part.split_once("} }, method: \"").map(|(_, r)| r) else { continue };
        names.push(format!("{}.{}", owner, rest.split('"').next().unwrap_or("")));
    }
    for n in names {
        let effect = if n == "transition" { Effect::Move } else { Effect::Call(n) };
        out.push(Step { effect, in_loop, in_try });
    }
    // `slot.set(…)` inside an expression
    for m in WRITES {
        for s in slots { if text.contains(&format!("node: Ident(\"{}\")", s)) && text.contains(&format!("method: \"{}\"", m)) { out.push(Step { effect: Effect::Write, in_loop, in_try }); } }
    }
    let _ = cell;
}

fn steps(stmts: &[Spanned<Statement>], cell: &str, slots: &BTreeSet<String>, in_loop: bool, out: &mut Vec<Step>) {
    for s in stmts {
        match &s.node {
            Statement::Let { value, .. } | Statement::Assign { value, .. } | Statement::Return { value } => expr_steps(&value.node, cell, slots, in_loop, false, out),
            Statement::ExprStmt { expr } => expr_steps(&expr.node, cell, slots, in_loop, false, out),
            Statement::If { condition, then_body, else_body } => {
                expr_steps(&condition.node, cell, slots, in_loop, false, out);
                steps(then_body, cell, slots, in_loop, out);
                steps(else_body, cell, slots, in_loop, out);
            }
            Statement::For { iter, body, .. } => { expr_steps(&iter.node, cell, slots, in_loop, false, out); steps(body, cell, slots, true, out); }
            Statement::While { condition, body, .. } => { expr_steps(&condition.node, cell, slots, true, false, out); steps(body, cell, slots, true, out); }
            Statement::Emit { signal_name, args } => {
                for a in args { expr_steps(&a.node, cell, slots, in_loop, false, out); }
                out.push(Step { effect: Effect::Emit(signal_name.clone()), in_loop, in_try: false });
            }
            // `under "ID"` alone marks the branch that handles a rule: it never refuses
            Statement::Require { else_signal, .. } if else_signal == crate::checker::law::LAW_HANDLED => {}
            Statement::Require { under, else_signal, .. } => {
                // `else Tag "detail"`: the tag, without its detail
                let tag = else_signal.split('\u{1f}').next().unwrap_or(else_signal).to_string();
                out.push(Step { effect: Effect::Require(under.clone(), tag), in_loop, in_try: false })
            }
            Statement::MethodCall { target, method, args } => {
                for a in args { expr_steps(&a.node, cell, slots, in_loop, false, out); }
                if slots.contains(target) && WRITES.contains(&method.as_str()) { out.push(Step { effect: Effect::Write, in_loop, in_try: false }); }
                else if target.chars().next().is_some_and(|c| c.is_uppercase()) { out.push(Step { effect: Effect::Call(format!("{}.{}", target, method)), in_loop, in_try: false }); }
            }
            Statement::IndexSet { index, value, .. } => { expr_steps(&index.node, cell, slots, in_loop, false, out); expr_steps(&value.node, cell, slots, in_loop, false, out); }
            Statement::Ensure { .. } | Statement::Break | Statement::Continue => {}
        }
    }
}

pub struct Program<'a> {
    frames: BTreeMap<String, (&'a frame::Frame, bool)>,
    of: BTreeMap<String, String>,
    guards: BTreeMap<String, Vec<String>>,
    bodies: BTreeMap<String, Vec<Step>>,
    holes: BTreeSet<String>,
    listeners: BTreeMap<String, Vec<String>>,
    query: BTreeSet<String>,
}

fn qualified(cell: &str, name: &str) -> String { if name.contains('.') { name.to_string() } else { format!("{}.{}", cell, name) } }

impl<'a> Program<'a> {
    pub fn new(program: &'a crate::ast::Program, all: &'a [frame::CellSkeleton<'a>]) -> Program<'a> {
        let mut frames = BTreeMap::new();
        let mut holes = BTreeSet::new();
        let mut of = BTreeMap::new();
        for sk in all {
            if let Some(l) = &sk.cell.of { of.insert(sk.cell.name.clone(), l.clone()); }
            for b in &sk.bones {
                let who = format!("{}.{}", sk.cell.name, b.name);
                frames.insert(who.clone(), (&b.frame, !b.requires.is_empty()));
                if b.hole { holes.insert(who); }
            }
        }
        // the guards the law derives on each signal
        let mut guards: BTreeMap<String, Vec<String>> = BTreeMap::new();
        fn walk(cells: &[Spanned<CellDef>], guards: &mut BTreeMap<String, Vec<String>>) {
            for c in cells {
                for g in &c.node.law_guards { let e = guards.entry(format!("{}.{}", c.node.name, g.signal)).or_default(); if !e.contains(&g.rule) { e.push(g.rule.clone()); } }
                for s in &c.node.sections { if let Section::Interior(i) = &s.node { walk(&i.cells, guards); } }
            }
        }
        walk(&program.cells, &mut guards);
        // the bodies, in source order
        let mut slots_of: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for sk in all { for s in &sk.cell.sections { if let Section::Memory(m) = &s.node { slots_of.entry(sk.cell.name.clone()).or_default().extend(m.slots.iter().map(|x| x.node.name.clone())); } } }
        let mut bodies = BTreeMap::new();
        fn bodies_of<'b>(cells: &'b [Spanned<CellDef>], out: &mut Vec<(&'b str, &'b OnSection)>) {
            for c in cells {
                for s in &c.node.sections {
                    match &s.node { Section::OnSignal(on) => out.push((c.node.name.as_str(), on)), Section::Interior(i) => bodies_of(&i.cells, out), _ => {} }
                }
            }
        }
        let mut found = Vec::new();
        bodies_of(&program.cells, &mut found);
        let empty = BTreeSet::new();
        for (cell, on) in found {
            let who = format!("{}.{}", cell, on.signal_name);
            if holes.contains(&who) || crate::checker::flesh::is_hole(on) { continue; }
            let mut out = Vec::new();
            steps(&on.body, cell, slots_of.get(cell).unwrap_or(&empty), false, &mut out);
            // a call of a signal of the same cell is written bare
            for s in out.iter_mut() { if let Effect::Call(n) = &mut s.effect { if !n.contains('.') && frames.contains_key(&format!("{}.{}", cell, n)) { *n = format!("{}.{}", cell, n); } } }
            bodies.insert(who, out);
        }
        // who hears an event: the signals named after it
        let mut listeners: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let emitted: BTreeSet<String> = frames.values().flat_map(|(f, _)| f.emits.iter().cloned()).collect();
        for who in frames.keys() {
            let name = who.split('.').nth(1).unwrap_or("");
            if emitted.contains(name) { listeners.entry(name.to_string()).or_default().push(who.clone()); }
        }
        // a query: writes nothing, emits nothing, moves nothing, calls queries only
        let calls = |who: &str| -> Vec<String> { let cell = who.split('.').next().unwrap_or(""); frames.get(who).map(|(f, _)| f.calls.iter().map(|c| qualified(cell, c)).filter(|c| frames.contains_key(c)).collect()).unwrap_or_default() };
        let mut query: BTreeSet<String> = frames.iter().filter(|(_, (f, _))| f.writes.is_empty() && f.emits.is_empty() && f.moves.is_empty() && !f.dynamic_moves).map(|(w, _)| w.clone()).collect();
        loop {
            let drop: Vec<String> = query.iter().filter(|q| calls(q).iter().any(|c| !query.contains(c))).cloned().collect();
            if drop.is_empty() { break; }
            for q in drop { query.remove(&q); }
        }
        Program { frames, of, guards, bodies, holes, listeners, query }
    }

    pub fn has(&self, who: &str) -> bool { self.frames.contains_key(who) }

    fn refusals(&self, who: &str) -> Vec<String> {
        let mut out: Vec<String> = self.guards.get(who).into_iter().flatten().map(|r| format!("guard {}", r)).collect();
        if self.frames.get(who).is_some_and(|(_, c)| *c) { out.push("requires (contract)".to_string()); }
        for s in self.bodies.get(who).into_iter().flatten() {
            if let Effect::Require(under, tag) = &s.effect {
                let r = match under { Some(id) => format!("require under \"{}\"", id), None => format!("require else {}", tag) };
                if !out.contains(&r) { out.push(r); }
            }
        }
        out
    }

    /// How `parent`'s body makes the call or the emit: (under try, in a loop). Unknown body: (false, false).
    fn how(&self, parent: &str, child: &Effect) -> (bool, bool) {
        let mut caught = None;
        let mut repeated = false;
        for s in self.bodies.get(parent).into_iter().flatten() {
            let same = match (&s.effect, child) { (Effect::Call(a), Effect::Call(b)) => a == b, (Effect::Emit(a), Effect::Emit(b)) => a == b, _ => false };
            if same { caught = Some(caught.unwrap_or(true) && s.in_try); repeated |= s.in_loop; }
        }
        (caught.unwrap_or(false), repeated)
    }

    /// Events emitted before a later effect of the same body.
    fn early(&self, who: &str) -> Vec<String> {
        let Some(steps) = self.bodies.get(who) else { return Vec::new() };
        let mut out = Vec::new();
        for (i, s) in steps.iter().enumerate() {
            let Effect::Emit(ev) = &s.effect else { continue };
            let later = steps[i + 1..].iter().any(|t| match &t.effect { Effect::Write | Effect::Move => true, Effect::Call(c) => !self.query.contains(c) && self.frames.contains_key(c), _ => false });
            if later && !out.contains(ev) { out.push(ev.clone()); }
        }
        out
    }

    pub fn tree(&self, root: &str, depth: usize) -> Node {
        let mut seen = BTreeSet::new();
        self.node(root, "", "command", false, false, depth, &mut seen)
    }

    fn node(&self, who: &str, via: &str, kind: &'static str, caught: bool, repeated: bool, depth: usize, seen: &mut BTreeSet<String>) -> Node {
        let cell = who.split('.').next().unwrap_or("");
        let kind = if kind == "listener" { "listener" } else if self.query.contains(who) { "query" } else { "command" };
        let mut n = Node { who: who.to_string(), module: self.of.get(cell).cloned(), kind, via: via.to_string(), refusals: self.refusals(who), caught, repeated,
            emitted_early: self.early(who), hole: self.holes.contains(who), seen: false, children: Vec::new() };
        if !seen.insert(who.to_string()) { n.seen = true; return n; }
        if depth == 0 { return n; }
        let Some((f, _)) = self.frames.get(who) else { return n };
        for c in &f.calls {
            let target = qualified(cell, c);
            if !self.frames.contains_key(&target) { continue; }
            let (caught, repeated) = self.how(who, &Effect::Call(target.clone()));
            n.children.push(self.node(&target, "calls", "command", caught, repeated, depth - 1, seen));
        }
        for ev in &f.emits {
            let (_, repeated) = self.how(who, &Effect::Emit(ev.clone()));
            for l in self.listeners.get(ev).into_iter().flatten() {
                let mut child = self.node(l, &format!("emits {}", ev), "listener", false, repeated, depth - 1, seen);
                child.repeated = repeated;
                n.children.push(child);
            }
        }
        n
    }
}

/// The refusals that reach the root: not stopped by a `try` on the way. (rule or tag, the path to it, under a listener)
pub fn escaping(n: &Node) -> Vec<(String, Vec<String>, bool)> {
    let mut out = Vec::new();
    fn go(n: &Node, path: &mut Vec<String>, listener: bool, out: &mut Vec<(String, Vec<String>, bool)>) {
        if n.caught { return; }
        path.push(n.who.clone());
        let listener = listener || n.kind == "listener";
        for r in &n.refusals { out.push((r.clone(), path.clone(), listener)); }
        for c in &n.children { if !c.seen { go(c, path, listener, out); } }
        path.pop();
    }
    go(n, &mut Vec::new(), false, &mut out);
    out
}

pub fn modules_crossed(n: &Node) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    fn go(n: &Node, out: &mut BTreeSet<String>) { if let Some(m) = &n.module { out.insert(m.clone()); } for c in &n.children { go(c, out); } }
    go(n, &mut out);
    out
}

fn deepest(n: &Node) -> usize { 1 + n.children.iter().map(deepest).max().unwrap_or(0) }

/// One line: what a call of this signal can set off.
pub fn summary(n: &Node) -> String {
    let esc = escaping(n);
    let mut rules: Vec<String> = esc.iter().map(|(r, _, _)| r.clone()).collect();
    rules.dedup();
    let rules: Vec<String> = { let mut seen = BTreeSet::new(); rules.into_iter().filter(|r| seen.insert(r.clone())).collect() };
    let under_listener = esc.iter().filter(|(_, _, l)| *l).map(|(r, _, _)| r.clone()).collect::<BTreeSet<_>>().len();
    let mut repeated = Vec::new();
    let mut early = Vec::new();
    fn go(n: &Node, repeated: &mut Vec<String>, early: &mut Vec<String>) {
        if n.repeated && !n.via.is_empty() {
            // what hears an event under it hears it once per turn
            let mut heard = Vec::new();
            fn listeners(n: &Node, out: &mut Vec<String>) { for c in &n.children { if c.kind == "listener" && !out.contains(&c.who) { out.push(c.who.clone()); } listeners(c, out); } }
            if n.kind == "listener" { heard.push(n.who.clone()); }
            listeners(n, &mut heard);
            let s = format!("{} ({}){}", n.who, n.via, if heard.is_empty() { String::new() } else { format!(" — heard once per turn by {}", heard.join(", ")) });
            if !repeated.contains(&s) { repeated.push(s); }
        }
        for e in &n.emitted_early { let s = format!("{} emits {}", n.who, e); if !early.contains(&s) { early.push(s); } }
        for c in &n.children { go(c, repeated, early); }
    }
    go(n, &mut repeated, &mut early);
    let mut out = format!("refusals that can reach the caller: {}{}; modules crossed: {}; depth: {}",
        rules.len(), if rules.is_empty() { String::new() } else { format!(" ({}){}", rules.join(", "), if under_listener > 0 { format!(" — {} under a listener", under_listener) } else { String::new() }) },
        modules_crossed(n).len(), deepest(n));
    if !repeated.is_empty() { out.push_str(&format!("; in a loop: {}", repeated.join(", "))); }
    if !early.is_empty() { out.push_str(&format!("; emitted before the last effect: {}", early.join(", "))); }
    out
}

/// The tree, drawn.
pub fn render(n: &Node) -> String {
    let mut out = String::new();
    let label = |n: &Node| -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(m) = &n.module { parts.push(format!("[{}]", m)); }
        parts.push(n.kind.to_string());
        if n.hole { parts.push("no body yet".to_string()); }
        if n.caught { parts.push("under try".to_string()); }
        if n.repeated { parts.push("IN A LOOP".to_string()); }
        if !n.refusals.is_empty() { parts.push(format!("REFUSES: {}", n.refusals.join(", "))); }
        if !n.emitted_early.is_empty() { parts.push(format!("emits {} BEFORE its last effect", n.emitted_early.join(", "))); }
        if n.seen { parts.push("(above)".to_string()); }
        parts.join("  ")
    };
    out.push_str(&format!("{}   {}\n", n.who, label(n)));
    fn go(n: &Node, prefix: &str, out: &mut String, label: &dyn Fn(&Node) -> String) {
        for (i, c) in n.children.iter().enumerate() {
            let last = i + 1 == n.children.len();
            let via = if c.via == "calls" { "calls ".to_string() } else { format!("{} ─► ", c.via) };
            out.push_str(&format!("{}{}{}{}   {}\n", prefix, if last { "└─ " } else { "├─ " }, via, c.who, label(c)));
            go(c, &format!("{}{}", prefix, if last { "   " } else { "│  " }), out, label);
        }
    }
    go(n, "", &mut out, &label);
    out
}
