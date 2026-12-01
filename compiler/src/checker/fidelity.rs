//! What a verdict did not judge (RFC 0006, part A).
//!
//! `soma check` and `soma verify` establish that a program keeps to its
//! frames and to the formal rules of its law. They do not establish that it
//! is faithful to what was meant, and a line that reads "all good" lets
//! whoever reads it — an agent first — believe that it is. For a program
//! under a law or with a skeleton, the last line says both: what holds, and
//! what was not judged.
//!
//! Two kinds of numbers, kept apart:
//!   - what no tool can judge: the rules in sentences, the `silent` signals,
//!     the signals that say neither `entry` nor `internal`;
//!   - what is computed on the frames, with no body, and that makes fidelity
//!     impossible: a signal nobody calls, an event nobody hears, a slot read
//!     only by its writers.

use std::collections::BTreeSet;
use std::path::Path;

use crate::ast::*;
use crate::checker::frame;

#[derive(Debug, Default, Clone)]
pub struct NotJudged {
    /// the program is under a law
    pub under_law: bool,
    /// rules of the law with no formal reading: no tool reads them
    pub sentence_rules: usize,
    /// signals that write under the law and say they are no action of it
    pub silent: Vec<String>,
    /// signals of a skeleton that say neither `entry` nor `internal`
    pub undeclared: Vec<String>,
    /// signals in no `calls` and heard by no `emits`
    pub uncalled: Vec<String>,
    /// events emitted that no signal of the program is named after
    pub unheard: Vec<String>,
    /// slots written, and read by no other signal, no `maps`, no invariant
    pub writer_only: Vec<String>,
    /// slots written only by listeners of another cell's events: a copy of
    /// what the emitter knows. With the reason, after ` — `.
    pub kept_by_hand: Vec<String>,
    /// `entry` signals that take an entity the law guards and neither realize
    /// an action on it nor call a signal that does. `None`: no signal says
    /// `entry`, so nothing could be computed.
    pub second_paths: Option<Vec<String>>,
    /// signals that write a source of a `held` slot and neither are its
    /// holder nor call it. `None`: no slot is declared `held`.
    pub stale_held: Option<Vec<String>>,
    /// signals of a skeleton that serve, owe and are exempt from no rule of
    /// any law: nobody owes them anything, so nothing holds them to a rule.
    /// `None`: the program is under no law, or this is the perimeter of one.
    pub under_no_law: Option<Vec<String>>,
    /// signals that say `realizes "ID"`: they owe ONE rule, and the rules
    /// they do not name are nobody's to check (RFC 0007). `None`: no law.
    pub one_rule: Option<Vec<String>>,
    /// RFC 0008: the modules of the program and what was measured between
    /// them. `None`: the program is under no law.
    pub modules: Option<crate::checker::modules::Measure>,
    /// a law says `uses` or `export`
    pub laws_chosen: bool,
    /// for each second path, the parameters it is one for: (`Cell.signal`, [`name: Entity`])
    pub second_path_params: std::collections::BTreeMap<String, Vec<String>>,
}

/// A finding on the declarations of RFC 0006.
pub struct Issue {
    pub kind: &'static str,
    pub warning: bool,
    pub message: String,
    pub span: Span,
}

/// `Cell.signal` for a name in a `calls` clause of `cell`.
fn qualified(cell: &str, name: &str) -> String {
    if name.contains('.') { name.to_string() } else { format!("{}.{}", cell, name) }
}

/// The type of a parameter as it is written (a nominal type is erased before the program is read here).
fn written(p: &Param) -> String {
    crate::checker::nominal::shown(p.ty.span).unwrap_or_else(|| crate::commands::describe::format_type(&p.ty.node))
}

/// `name` as a whole word of `text`.
fn names(text: &str, name: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(name).any(|(i, _)| {
        !text[..i].chars().next_back().is_some_and(word) && !text[i + name.len()..].chars().next().is_some_and(word)
    })
}

/// What was not judged, or `None` for a program with no law and no skeleton
/// (its verdict is the one it had).
pub fn not_judged(program: &Program, root: &Path) -> Option<NotJudged> {
    let manifest = crate::pkg::manifest::Manifest::load(&root.join("soma.toml")).ok();
    let loaded = crate::checker::law::load(manifest.as_ref(), root);
    let all = frame::build(program);
    let skeletons: Vec<&frame::CellSkeleton> = all.iter().filter(|s| s.cell.skeleton).collect();
    if loaded.laws.is_empty() && skeletons.is_empty() { return None; }

    let mut out = NotJudged {
        under_law: !loaded.laws.is_empty(),
        sentence_rules: loaded.laws.iter().flat_map(|l| l.rules.iter()).filter(|r| r.requires.is_none() && r.always.is_none()).count(),
        ..Default::default()
    };

    if out.under_law {
        out.modules = Some(crate::checker::modules::analyse(program, &loaded).measure);
        out.laws_chosen = loaded.modules;
    }
    // who is called, and what is heard: over every cell of the program
    let mut called: BTreeSet<String> = BTreeSet::new();
    let mut emitted: BTreeSet<String> = BTreeSet::new();
    for sk in &all {
        for b in &sk.bones {
            for c in &b.frame.calls {
                called.insert(if c.contains('.') { c.clone() } else { format!("{}.{}", sk.cell.name, c) });
            }
            emitted.extend(b.frame.emits.iter().cloned());
        }
        // a schedule calls too
        for s in &sk.schedules {
            for c in &s.frame.calls { called.insert(if c.contains('.') { c.clone() } else { format!("{}.{}", sk.cell.name, c) }); }
            emitted.extend(s.frame.emits.iter().cloned());
        }
    }
    let signal_names: BTreeSet<&str> = all.iter().flat_map(|sk| sk.bones.iter().map(|b| b.name.as_str())).collect();
    out.unheard = emitted.iter().filter(|e| !signal_names.contains(e.as_str())).cloned().collect();

    for sk in &skeletons {
        for b in sk.bones.iter().filter(|b| b.in_face) {
            let who = format!("{}.{}", sk.cell.name, b.name);
            if b.frame.silent.is_some() { out.silent.push(who.clone()); }
            if !b.frame.entry && b.frame.internal.is_none() { out.undeclared.push(who.clone()); }
            // an entry is called from outside: that nobody calls it inside says nothing
            if !b.frame.entry && !called.contains(&who) && !emitted.contains(&b.name) { out.uncalled.push(who); }
        }
        // the signals of this cell that only react to another cell's events:
        // a listener of an event emitted elsewhere, and what only such signals
        // call. Nothing outside calls them, no entry is among them.
        let mut drivers: std::collections::BTreeMap<&str, Vec<(bool, String, bool)>> = std::collections::BTreeMap::new(); // (same cell, who, by a call)
        let mut outside_emitters: BTreeSet<String> = BTreeSet::new();
        for b in &sk.bones {
            let me = format!("{}.{}", sk.cell.name, b.name);
            for other in &all {
                for x in &other.bones {
                    let same = other.cell.name == sk.cell.name;
                    if x.frame.calls.iter().any(|c| qualified(&other.cell.name, c) == me) { drivers.entry(b.name.as_str()).or_default().push((same, x.name.clone(), true)); }
                    if x.frame.emits.contains(&b.name) {
                        drivers.entry(b.name.as_str()).or_default().push((same, x.name.clone(), false));
                        if !same { outside_emitters.insert(format!("{}.{}", other.cell.name, x.name)); }
                    }
                }
            }
        }
        let mut reacting: BTreeSet<String> = sk.bones.iter().filter(|b| !b.frame.entry && drivers.contains_key(b.name.as_str())).map(|b| b.name.clone()).collect();
        loop {
            let out_now: Vec<String> = reacting.iter().filter(|n| drivers[n.as_str()].iter().any(|(same, who, call)|
                if *same { !reacting.contains(who) } else { *call })).cloned().collect();
            if out_now.is_empty() { break; }
            for n in out_now { reacting.remove(&n); }
        }
        // a ring of signals that call each other and hear nothing from outside reacts to nothing
        if !reacting.iter().any(|n| drivers[n.as_str()].iter().any(|(same, _, call)| !*same && !*call)) { reacting.clear(); }
        // slots: written by some signal, read by none but their writers
        for section in &sk.cell.sections {
            let Section::Memory(mem) = &section.node else { continue };
            let invariants: Vec<String> = mem.invariants.iter().map(|i| render_expr(&i.node)).collect();
            let maps: Vec<String> = sk.cell.maps.iter().map(|m| render_expr(&m.node.expr.node)).collect();
            for slot in &mem.slots {
                let name = &slot.node.name;
                let writers: Vec<&frame::Bone> = sk.bones.iter().filter(|b| b.frame.writes.contains(name)).collect();
                if writers.is_empty() { continue; }
                let read = sk.bones.iter().any(|b| b.frame.reads.contains(name))
                    || invariants.iter().any(|t| names(t, name)) || maps.iter().any(|t| names(t, name));
                if !read { out.writer_only.push(format!("{}.{}", sk.cell.name, name)); }
                // kept by hand? Every writer is a listener of another cell's
                // event and nothing inside the cell calls it: the slot is a copy
                // of what the emitter knows, kept in step by hand. (A slot many
                // signals write was tried as a second sign and dropped: on a
                // skeleton of 128 slots it named every log of facts.)
                if writers.iter().all(|b| reacting.contains(&b.name)) {
                    let from: BTreeSet<String> = outside_emitters.iter().cloned().collect();
                    out.kept_by_hand.push(format!("{}.{} — written only by listeners ({}) of what {} emit{}: a copy of what the emitter knows, kept in step by hand — read it there with a query, or declare the slot `held`",
                        sk.cell.name, name, writers.iter().map(|b| b.name.as_str()).collect::<Vec<_>>().join(", "), from.iter().cloned().collect::<Vec<_>>().join(", "), if from.len() == 1 { "s" } else { "" }));
                }
            }
        }
    }
    // the signals no law claims
    if !loaded.laws.is_empty() {
        let report = crate::checker::law::analyse(program, &loaded.laws, &std::collections::BTreeMap::new());
        let mut claimed: BTreeSet<String> = BTreeSet::new();
        for r in &report.rules {
            for (who, _) in &r.served { claimed.insert(who.clone()); }
            for who in &r.missing { claimed.insert(who.clone()); }
            for (who, _) in &r.exempt { claimed.insert(who.clone()); }
        }
        out.under_no_law = Some(skeletons.iter().flat_map(|sk| sk.bones.iter().filter(|b| b.in_face).map(move |b| format!("{}.{}", sk.cell.name, b.name)))
            .filter(|who| !claimed.contains(who)).collect());
        out.one_rule = Some(skeletons.iter().flat_map(|sk| sk.bones.iter().filter(|b| b.frame.realizes.iter().any(|t| t.starts_with('"')))
            .map(move |b| format!("{}.{}", sk.cell.name, b.name))).collect());
    }
    // what a signal reaches: through its calls, the calls of what it calls,
    // and the events it emits — an event `e` reaches every signal named `e`
    // that hears it. One call deep was not enough: a signal that reaches the
    // guarded signal through two others was said to be a second path, and a
    // source writer whose event the holder's cell hears, to leave the slot stale.
    let mut next: std::collections::BTreeMap<String, BTreeSet<String>> = std::collections::BTreeMap::new();
    for sk in &all {
        for b in &sk.bones {
            let who = format!("{}.{}", sk.cell.name, b.name);
            let to = next.entry(who).or_default();
            for f in std::iter::once(&b.frame).chain(b.inferred.iter()) {
                for c in &f.calls { to.insert(qualified(&sk.cell.name, c)); }
                for e in &f.emits {
                    for other in &all { if other.bones.iter().any(|x| &x.name == e) { to.insert(format!("{}.{}", other.cell.name, e)); } }
                }
            }
        }
    }
    let reaches = |from: &str| -> BTreeSet<String> {
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut todo: Vec<String> = next.get(from).into_iter().flatten().cloned().collect();
        while let Some(x) = todo.pop() {
            if !seen.insert(x.clone()) { continue; }
            todo.extend(next.get(&x).into_iter().flatten().cloned());
        }
        seen
    };
    // second paths: only where a signal says `entry`
    if skeletons.iter().any(|sk| sk.bones.iter().any(|b| b.frame.entry)) {
        // entity -> the signals that realize an action with a formal rule that takes it
        let guarded_actions: Vec<&crate::checker::law::ActionDecl> = loaded.laws.iter().flat_map(|l| l.actions.iter())
            .filter(|a| loaded.laws.iter().flat_map(|l| l.rules.iter()).any(|r| r.requires.as_ref().is_some_and(|f| f.action == a.name))).collect();
        let entities: BTreeSet<&str> = guarded_actions.iter().flat_map(|a| a.params.iter().map(|(_, t)| t.as_str()))
            .filter(|t| loaded.laws.iter().any(|l| l.entities.iter().any(|e| e.name == *t))).collect();
        let guards = |entity: &str| -> BTreeSet<String> {
            all.iter().flat_map(|sk| sk.bones.iter().filter(|b| b.frame.bindings.iter().any(|(act, _)|
                guarded_actions.iter().any(|a| &a.name == act && a.params.iter().any(|(_, t)| t == entity))))
                .map(move |b| format!("{}.{}", sk.cell.name, b.name))).collect()
        };
        let mut found = Vec::new();
        for sk in &skeletons {
            for b in sk.bones.iter().filter(|b| b.in_face && b.frame.entry) {
                // EVERY parameter that is an entity the law guards, not the first one only
                let mut params = Vec::new();
                for p in b.params {
                    let ty = written(p);
                    if !entities.contains(ty.as_str()) { continue; }
                    let bound = b.frame.bindings.iter().any(|(_, args)| args.iter().any(|a| a == &p.name || a.starts_with(&format!("{} via ", p.name))));
                    let reached = reaches(&format!("{}.{}", sk.cell.name, b.name));
                    let through = guards(&ty).iter().any(|g| reached.contains(g));
                    if !bound && !through { params.push(format!("{}: {}", p.name, ty)); }
                }
                if !params.is_empty() {
                    let who = format!("{}.{}", sk.cell.name, b.name);
                    out.second_path_params.insert(who.clone(), params);
                    found.push(who);
                }
            }
        }
        out.second_paths = Some(found);
    }

    // held states: only where a slot is declared held
    let held: Vec<(&str, &HeldDecl)> = skeletons.iter().flat_map(|sk| sk.cell.sections.iter().filter_map(move |s| match &s.node {
        Section::Memory(m) => Some(m.held.iter().map(move |h| (sk.cell.name.as_str(), &h.node))), _ => None }).flatten()).collect();
    if !held.is_empty() {
        let mut found = Vec::new();
        for (cell, h) in &held {
            let holder = format!("{}.{}", cell, h.by);
            for src in &h.sources {
                let (src_cell, src_slot) = src.split_once('.').unwrap_or((cell, src.as_str()));
                for sk in all.iter().filter(|sk| sk.cell.name == src_cell) {
                    for b in sk.bones.iter().filter(|b| b.frame.writes.contains(src_slot)) {
                        let who = format!("{}.{}", sk.cell.name, b.name);
                        if who == holder || reaches(&who).contains(&holder) { continue; }
                        if !found.contains(&who) { found.push(who); }
                    }
                }
            }
        }
        out.stale_held = Some(found);
    }
    Some(out)
}

/// What the declarations themselves get wrong (errors), and what they show (warnings).
pub fn issues(program: &Program, root: &Path) -> Vec<Issue> {
    let all = frame::build(program);
    let mut out = Vec::new();
    let Some(n) = not_judged(program, root) else { return out };
    for sk in all.iter().filter(|s| s.cell.skeleton) {
        let cell = &sk.cell.name;
        for b in sk.bones.iter().filter(|b| b.in_face) {
            let who = format!("{}.{}", cell, b.name);
            if b.frame.entry && b.frame.internal.is_some() {
                out.push(Issue { kind: "frame_entry_internal", warning: false, span: b.decl_span,
                    message: format!("`{}` says both `entry` and `internal`: a signal is called from outside the program, or only by its signals — keep one (a signal both use is an `entry`: it must take nothing for granted)", who) });
            }
            if b.frame.internal.as_deref().is_some_and(|w| w.trim().is_empty()) {
                out.push(Issue { kind: "internal_reason", warning: false, span: b.decl_span,
                    message: format!("`{}` is `internal` without a reason — say what its callers already hold: `internal \"the caller holds the account\"`", who) });
            }
            if b.frame.internal.is_some() && n.uncalled.contains(&who) {
                out.push(Issue { kind: "fidelity", warning: true, span: b.decl_span,
                    message: format!("`{}` is `internal` and no signal of the program has it in its `calls` (nor emits `{}`): nothing reaches it — add it to the `calls` of the signal that needs it, say `entry` if it is called from outside, or remove it", who, b.name) });
            }
            if n.second_paths.as_ref().is_some_and(|p| p.contains(&who)) {
                out.push(Issue { kind: "fidelity", warning: true, span: b.decl_span,
                    message: format!("`{}` is an `entry` that takes an entity the law guards ({}), and neither `realizes` an action of the law on it nor reaches a signal that does through its `calls` (and theirs): a second path — whoever calls it reaches the entity without the rules that guard it. Realize the action, or call the guarded signal first", who,
                        n.second_path_params.get(&who).map(|p| p.iter().map(|x| format!("`{}`", x)).collect::<Vec<_>>().join(", ")).unwrap_or_default()) });
            }
            if n.stale_held.as_ref().is_some_and(|p| p.contains(&who)) {
                out.push(Issue { kind: "fidelity", warning: true, span: b.decl_span,
                    message: format!("`{}` writes a source of a `held` slot and does not reach its holder — through its `calls`, theirs, or an event it emits that a signal of that name hears: the held slot goes stale. Add the holder to its `calls` (the frame allows the call; the body must make it)", who) });
            }
        }
        for section in &sk.cell.sections {
            let Section::Memory(mem) = &section.node else { continue };
            let slots: BTreeSet<&str> = mem.slots.iter().map(|s| s.node.name.as_str()).collect();
            for h in &mem.held {
                let d = &h.node;
                let mut wrong: Vec<String> = Vec::new();
                if !slots.contains(d.slot.as_str()) { wrong.push(format!("`{}` is not a slot of `{}`", d.slot, cell)); }
                if d.sources.is_empty() { wrong.push("it names no source (`from a, b`)".to_string()); }
                for src in &d.sources {
                    let ok = match src.split_once('.') {
                        Some((c, s)) => all.iter().any(|o| o.cell.name == c && o.cell.sections.iter().any(|x| matches!(&x.node, Section::Memory(m) if m.slots.iter().any(|sl| sl.node.name == s)))),
                        None => slots.contains(src.as_str()),
                    };
                    if !ok { wrong.push(format!("`{}` is not a slot{}", src, if src.contains('.') { " of that cell" } else { " of this cell (a slot of another is `Cell.slot`)" })); }
                }
                match sk.bones.iter().find(|b| b.name == d.by) {
                    None if d.by.is_empty() => wrong.push("it names no holder (`by signal`)".to_string()),
                    None => wrong.push(format!("`{}` is not a signal of `{}`", d.by, cell)),
                    Some(b) if !b.frame.writes.contains(&d.slot) => wrong.push(format!("`{}` does not have `{}` in its `writes`: it cannot rebuild it", d.by, d.slot)),
                    Some(_) => {}
                }
                if !wrong.is_empty() {
                    out.push(Issue { kind: "held_unknown", warning: false, span: h.span,
                        message: format!("`held {} from {} by {}` in `{}`: {} — the form is `held <slot> from <sources> by <signal>`: the signal rebuilds the slot from the sources", d.slot, d.sources.join(", "), d.by, cell, wrong.join("; ")) });
                    continue;
                }
                // a signal other than the holder writes the held slot
                for b in sk.bones.iter().filter(|b| b.name != d.by && b.frame.writes.contains(&d.slot)) {
                    out.push(Issue { kind: "fidelity", warning: true, span: b.decl_span,
                        message: format!("`{}.{}` writes `{}`, which is `held … by {}`: a held slot has one writer, the signal that rebuilds it — call `{}` instead, or the slot is not held", cell, b.name, d.slot, d.by, d.by) });
                }
            }
        }
    }
    // an invariant of the law whose two sides read the same slots: what it
    // compares may be equal by definition — then no trace refutes it, and a
    // body that forgets a write is not seen (found by hand six times on a
    // field project, each time with every tool green)
    let manifest = crate::pkg::manifest::Manifest::load(&root.join("soma.toml")).ok();
    let loaded = crate::checker::law::load(manifest.as_ref(), root);
    let cells: BTreeSet<&str> = program.cells.iter().map(|c| c.node.name.as_str()).collect();
    // the slots a state reads through its `maps` — `None`: through a signal, not known here
    let reads = |state: &str| -> Option<(BTreeSet<String>, Span)> {
        let (cell, m) = program.cells.iter().find_map(|c| c.node.maps.iter().find(|m| m.node.state == state).map(|m| (&c.node, m)))?;
        let mut calls = false;
        crate::checker::desugar::for_each_deep(&m.node.expr.node, &mut |x| match x {
            Expr::FnCall { name, .. } if all.iter().any(|sk| sk.bones.iter().any(|b| &b.name == name)) => calls = true,
            Expr::MethodCall { target, .. } if matches!(&target.node, Expr::Ident(n) if cells.contains(n.as_str())) => calls = true,
            _ => {}
        });
        if calls { return None; }
        let slots = frame::slots_of(cell);
        // a record read by one field (`counts.get(s).kept`) is that field: two
        // counters kept in one record are two things written apart
        let mut fields: std::collections::BTreeMap<String, BTreeSet<String>> = std::collections::BTreeMap::new();
        crate::checker::desugar::for_each_deep(&m.node.expr.node, &mut |x| {
            if let Expr::FieldAccess { target, field } = x {
                if let Expr::MethodCall { target: slot, method, .. } = &target.node {
                    if let (Expr::Ident(n), "get") = (&slot.node, method.as_str()) { if slots.contains(n) { fields.entry(n.clone()).or_default().insert(field.clone()); } }
                }
            }
        });
        let mut read: BTreeSet<String> = BTreeSet::new();
        for n in crate::checker::invariants::deep_idents(&m.node.expr.node).into_iter().filter(|n| slots.contains(n)) {
            match fields.get(&n) {
                Some(fs) => read.extend(fs.iter().map(|f| format!("{}.{}.{}", cell.name, n, f))),
                None => { read.insert(format!("{}.{}", cell.name, n)); }
            }
        }
        Some((read, m.span))
    };
    fn comparisons<'c>(c: &'c crate::checker::law::Cond, out: &mut Vec<(&'c crate::checker::law::Operand, &'c crate::checker::law::Operand)>) {
        use crate::checker::law::Cond;
        match c {
            Cond::Not(a) => comparisons(a, out),
            Cond::And(a, b) | Cond::Or(a, b) => { comparisons(a, out); comparisons(b, out); }
            Cond::Cmp(l, _, r) => out.push((l, r)),
            Cond::Holds(..) => {}
        }
    }
    for rule in loaded.laws.iter().flat_map(|l| l.rules.iter()) {
        let Some(always) = &rule.always else { continue };
        let mut pairs = Vec::new();
        comparisons(&always.cond, &mut pairs);
        for (l, r) in pairs {
            let side = |o: &crate::checker::law::Operand| -> Option<(BTreeSet<String>, Option<Span>)> {
                let mut slots = BTreeSet::new();
                let mut at = None;
                for leaf in o.leaves() {
                    if let crate::checker::law::Operand::State(name, _) = leaf {
                        let (s, span) = reads(name)?;
                        slots.extend(s);
                        at.get_or_insert(span);
                    }
                }
                Some((slots, at))
            };
            let (Some((left, Some(at))), Some((right, Some(_)))) = (side(l), side(r)) else { continue };
            if left.is_empty() || left != right { continue; }
            if out.iter().any(|i: &Issue| i.message.starts_with(&format!("the rule \"{}\" says", rule.id))) { continue; }
            out.push(Issue { kind: "fidelity", warning: true, span: at,
                message: format!("the rule \"{}\" says `{}` always holds, and its two sides read the same {} ({}) through their `maps`: what it compares may be equal by definition — then no trace can refute it, and it sees no body that forgets a write. Show a body that makes it false, or state it between two things written apart",
                    rule.id, always.text, if left.len() == 1 { "slot" } else { "slots" }, left.iter().map(|s| format!("`{}`", s)).collect::<Vec<_>>().join(", ")) });
        }
    }
    out
}

/// The same, for the perimeter of one law: its rules in sentences, and of
/// each list what is of its signals or of its cells.
pub fn restrict(n: &NotJudged, sentence_rules: usize, signals: &BTreeSet<String>, cells: &BTreeSet<String>) -> NotJudged {
    let of = |v: &Vec<String>| -> Vec<String> { v.iter().filter(|w| signals.contains(*w)).cloned().collect() };
    NotJudged {
        under_law: n.under_law,
        sentence_rules,
        silent: of(&n.silent), undeclared: of(&n.undeclared), uncalled: of(&n.uncalled),
        // an event is heard or not by the whole program: said as it is
        unheard: n.unheard.clone(),
        writer_only: n.writer_only.iter().filter(|w| w.split_once('.').is_some_and(|(c, _)| cells.contains(c))).cloned().collect(),
        kept_by_hand: n.kept_by_hand.iter().filter(|w| w.split_once('.').is_some_and(|(c, _)| cells.contains(c))).cloned().collect(),
        second_paths: n.second_paths.as_ref().map(of),
        stale_held: n.stale_held.as_ref().map(of),
        under_no_law: None,
        // what is measured between modules is of the whole program: not said of one perimeter
        modules: None, laws_chosen: n.laws_chosen,
        one_rule: n.one_rule.as_ref().map(of),
        second_path_params: n.second_path_params.iter().filter(|(w, _)| signals.contains(*w)).map(|(w, p)| (w.clone(), p.clone())).collect(),
    }
}

/// What the check did establish, in the words of the last line.
pub fn established(n: &NotJudged) -> &'static str {
    if n.under_law { "conforms to its frames and to the formal rules of its law" } else { "conforms to its frames" }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", n, if n == 1 { one } else { many })
}

/// The line: `fidelity not judged: …`. Every number is there, zero included:
/// a number left out reads as a thing that was looked at and found right.
pub fn line(n: &NotJudged) -> String {
    format!("fidelity not judged: {} (no tool reads them), {}, {}, {}, {}, {}",
        count(n.sentence_rules, "rule in a sentence", "rules in sentences"),
        count(n.silent.len(), "silent signal", "silent signals"),
        count(n.undeclared.len(), "signal neither entry nor internal", "signals neither entry nor internal"),
        count(n.uncalled.len(), "signal nobody calls", "signals nobody calls"),
        count(n.unheard.len(), "event nobody hears", "events nobody hears"),
        count(n.writer_only.len(), "slot read only by its writers", "slots read only by their writers"))
        + &format!(", {}", count(n.kept_by_hand.len(), "slot that copies what a listener hears", "slots that copy what a listener hears"))
        + &match &n.second_paths { Some(p) => format!(", {}", count(p.len(), "second path", "second paths")), None => ", second paths not computed (no signal says entry)".to_string() }
        + &match &n.stale_held { Some(p) => format!(", {}", count(p.len(), "held state that can go stale", "held states that can go stale")), None => ", held states not computed (no slot says held)".to_string() }
        + &match (&n.under_no_law, n.modules.as_ref().is_some_and(|m| m.chosen)) {
            // RFC 0008: in a module, a signal that owes nothing is not "under no law"
            (Some(p), true) => format!(", {}", count(p.len(), "signal with no debt", "signals with no debt")),
            (Some(p), false) => format!(", {}", count(p.len(), "signal under no law", "signals under no law")),
            (None, _) => String::new() }
        + &match &n.one_rule { Some(p) => format!(", {}", count(p.len(), "signal that realizes one rule, not a term", "signals that realize one rule, not a term")), None => String::new() }
        + &match &n.modules {
            Some(m) if m.chosen => format!(", {}, {}, {}, {}, {}, {}", count(m.modules, "module", "modules"),
                count(m.links.len(), "link outside the law", "links outside the law"), count(m.reentrant.len(), "re-entrant flow", "re-entrant flows"),
                count(m.fallible.len(), "fallible listener", "fallible listeners"), count(m.copies.len(), "copy between modules", "copies between modules"),
                count(m.lower_support, "rule in a sentence whose support is a lower bound", "rules in sentences whose support is a lower bound")),
            Some(m) if n.laws_chosen => format!(", {}, links between modules not judged (no skeleton says `of`)", count(m.modules, "module", "modules")),
            Some(_) => ", 1 module (no law says `uses`)".to_string(),
            None => String::new() }
}

pub fn json(n: &NotJudged) -> serde_json::Value {
    serde_json::json!({
        "rules_in_sentences": n.sentence_rules,
        "silent_signals": n.silent,
        "signals_neither_entry_nor_internal": n.undeclared.len(),
        "signals_nobody_calls": n.uncalled,
        "events_nobody_hears": n.unheard,
        "slots_read_only_by_their_writers": n.writer_only,
        "slots_that_copy_what_a_listener_hears": n.kept_by_hand,
        "second_paths": n.second_paths,
        "held_states_that_can_go_stale": n.stale_held,
        "signals_under_no_law": n.under_no_law,
        "signals_realizing_one_rule": n.one_rule,
        "modules": n.modules.as_ref().map(|m| serde_json::json!({
            "count": if m.chosen || n.laws_chosen { m.modules } else { 1 }, "judged": m.chosen,
            "links_outside_the_law": m.links, "reentrant_flows": m.reentrant, "fallible_listeners": m.fallible,
            "copies_between_modules": m.copies, "rules_in_sentences_with_lower_bound_support": m.lower_support })),
    })
}
