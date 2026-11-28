//! Model checker for Soma state machines
//! Implements bounded verification: reachability, deadlocks, liveness, cycles.

use crate::ast::*;
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug)]
pub struct VerifyResult {
    pub machine_name: String,
    pub states: Vec<String>,
    pub initial: String,
    pub transitions: Vec<(String, String)>,  // (from, to)
    pub terminal_states: Vec<String>,
    pub checks: Vec<VerifyCheck>,
}

#[derive(Debug)]
pub enum VerifyCheck {
    Pass(String),
    /// Enforced at run time BY DESIGN (a rule between slots): not a proof,
    /// not a downgrade either — `--strict` does not fail on it.
    Note(String),
    Warning(String),
    Fail(String, Option<Vec<String>>), // message, optional trace
}

impl VerifyResult {
    pub fn has_failures(&self) -> bool {
        self.checks.iter().any(|c| matches!(c, VerifyCheck::Fail(_, _)))
    }
}

/// Verify all state machines in a program
pub fn verify_program(program: &Program) -> Vec<VerifyResult> {
    // interpolation / UFCS / pipe calls made explicit for every proof
    // …and the face's `requires` as the leading `require` it is at run
    // time: a guard the contract already establishes is proven, not
    // "runtime-checked — put a require before the transition()"
    let analysis = super::desugar::expose_for_analysis(&super::contracts::inline_requires(program));
    let program = &analysis;
    // (of the program the proofs read: `analysis` lives to the end of this function)
    let _facts = super::termination::program_scope(program);
    let mut results = Vec::new();
    PROGRAM_CELLS.with(|c| *c.borrow_mut() = super::desugar::program_names(program).1);
    PROGRAM_HANDLERS.with(|c| *c.borrow_mut() = super::desugar::program_names(program).0);
    super::refinement::set_program_names(super::desugar::program_names(program));
    super::effects::set_program(program);

    // interior cells too: a machine, an invariant or a loop inside
    // `interior { }` was never proven — verify said OK on a statically
    // violated invariant
    let all_cells = super::names::collect_cells(program);
    // counted once: it was recomputed for every machine of every cell
    let machine_cells = all_cells.iter().filter(|c| c.sections.iter().any(|s| matches!(s.node, Section::State(_)))).count();
    for cell in all_cells.iter().copied() {
        if !matches!(cell.kind, CellKind::Cell | CellKind::Agent) { continue; }
        for section in &cell.sections {
            if let Section::State(ref sm) = section.node {
                let mut result = verify_state_machine(sm, &cell);
                // several machines: name the CELL too (two `s` blocks could
                // not be told apart)
                if machine_cells > 1 { result.machine_name = format!("{}.{}", cell.name, sm.name); }
                // ── V1.3: refinement check ─────────────────────────────
                // The CTL checker proves properties about the *picture* of
                // the state machine. The refinement check proves the
                // *handler bodies* don't lie to the picture: every
                // transition() call targets a declared state, every
                // declared transition is reached by some handler, and we
                // surface a per-handler effect summary so the reader can
                // see the proof at a glance.
                // scheduler blocks (`every 1s { … }`, `after 5s { … }`) are
                // handler bodies too: an undeclared transition target in one
                // used to pass verify and raise every tick under serve
                // one name per block (`every 1s #2`): two blocks of the same
                // interval shared `every@1000ms` and only the first was proven
                let scheduled: Vec<OnSection> = cell.sections.iter().enumerate().filter_map(|(i, s)| match &s.node {
                    Section::Every(e) => Some(OnSection { signal_name: format!("every@{}ms#{}", e.interval_ms, i), params: vec![], body: e.body.clone(), properties: vec![] }),
                    Section::After(e) => Some(OnSection { signal_name: format!("after@{}ms#{}", e.interval_ms, i), params: vec![], body: e.body.clone(), properties: vec![] }),
                    _ => None,
                }).collect();
                // the every / after ticks of machine-less cells move the
                // program's only machine too (`every 1s { transition("t3",
                // "bogus5") }` in a Sweeper cell passed verify, raised every tick)
                let machine_count = program.cells.iter().filter(|c| c.node.sections.iter().any(|s| matches!(s.node, Section::State(_)))).count();
                let foreign_scheduled: Vec<(OnSection, Span)> = if machine_count == 1 {
                    program.cells.iter().filter(|c| matches!(c.node.kind, CellKind::Cell | CellKind::Agent) && !c.node.sections.iter().any(|s| matches!(s.node, Section::State(_))))
                        .flat_map(|c| c.node.sections.iter().enumerate().filter_map(move |(i, s)| match &s.node {
                            Section::Every(e) => Some((OnSection { signal_name: format!("{}.every@{}ms#{}", c.node.name, e.interval_ms, i), params: vec![], body: e.body.clone(), properties: vec![] }, s.span)),
                            Section::After(e) => Some((OnSection { signal_name: format!("{}.after@{}ms#{}", c.node.name, e.interval_ms, i), params: vec![], body: e.body.clone(), properties: vec![] }, s.span)),
                            _ => None,
                        })).collect()
                } else { Vec::new() };
                let mut handlers: Vec<(&OnSection, Span)> = cell.sections.iter()
                    .filter_map(|s| if let Section::OnSignal(ref on) = s.node { Some((on, s.span)) } else { None })
                    .collect();
                // the only machine of the program is also moved by the
                // transition() calls of cells without one (they escaped
                // refinement, think-isolation and the literal-target check)
                // keyed by (cell, handler): `Force.appr` beside this cell's
                // own `appr` was dropped, and its unguarded transition()
                // escaped the guard and refinement proofs
                let mut foreign_handlers: Vec<(OnSection, Span)> = Vec::new();
                // the handlers of OTHER cells (kept under their own name when
                // it is free): a guard reading a slot is not theirs to prove
                let mut foreign_names: HashSet<String> = HashSet::new();
                // the only machine of the program as `soma run`/`serve` see it
                // (top-level cells) or as the interior runtime sees it (every
                // cell): either way the machine-less cells' transition()s move it
                let top_machines = program.cells.iter().filter(|c| c.node.sections.iter().any(|s| matches!(s.node, Section::State(_)))).count();
                if top_machines == 1 || machine_cells == 1 {
                    for other in all_cells.iter().copied().filter(|c| matches!(c.kind, CellKind::Cell | CellKind::Agent) && !c.sections.iter().any(|s| matches!(s.node, Section::State(_)))) {
                        for s in &other.sections {
                            if let Section::OnSignal(ref on) = s.node {
                                if handlers.iter().all(|(h, _)| h.signal_name != on.signal_name) {
                                    foreign_names.insert(on.signal_name.clone());
                                    handlers.push((on, s.span));
                                } else {
                                    let mut named = on.clone();
                                    named.signal_name = format!("{}.{}", other.name, on.signal_name);
                                    foreign_handlers.push((named, s.span));
                                }
                            }
                        }
                    }
                }
                for (on, sp) in &foreign_handlers { handlers.push((on, *sp)); }
                for (i, s) in cell.sections.iter().enumerate() {
                    if matches!(s.node, Section::Every(_) | Section::After(_)) {
                        let idx = cell.sections[..i].iter().filter(|x| matches!(x.node, Section::Every(_) | Section::After(_))).count();
                        handlers.push((&scheduled[idx], s.span));
                    }
                }
                for (on, sp) in &foreign_scheduled { handlers.push((on, *sp)); }
                let findings = super::refinement::check_refinement(sm, &handlers);

                // ── V1.4: think-isolation check ────────────────────────
                // If all transition targets are literal (no DynamicTarget),
                // then CTL safety properties hold regardless of what
                // think() / any LLM builtin returns. See isolation.rs.
                let isolation = super::isolation::check_isolation(
                    &cell.name, &cell, &findings);
                // holes anywhere: a body to come may compute its target (its
                // frame then says `moves * -> *`) — not a fact yet
                let program_holes = super::flesh::holes(program);
                let is_hole_name = |h: &str| program_holes.iter().any(|(c, n)| n == h || format!("{}.{}", c, n) == h);
                match &isolation {
                    super::isolation::IsolationFinding::ThinkIsolated { .. } if !program_holes.is_empty() => {
                        result.checks.push(VerifyCheck::Note(format!(
                            "think-isolated: judged when the {} hole{} of the program {} a body", program_holes.len(),
                            if program_holes.len() == 1 { "" } else { "s" }, if program_holes.len() == 1 { "has" } else { "have" })));
                    }
                    super::isolation::IsolationFinding::ThinkIsolated { n_handlers, n_transitions, .. } => {
                        result.checks.push(VerifyCheck::Pass(
                            format!(
                                "think-isolated: CTL safety properties hold regardless of LLM output ({} handlers, {} literal transitions, 0 dynamic)",
                                n_handlers, n_transitions
                            )
                        ));
                    }
                    super::isolation::IsolationFinding::NotIsolated { reasons, .. } => {
                        result.checks.push(VerifyCheck::Warning(
                            format!(
                                "dynamic transition targets: {} — the state these handlers move to is computed at run time (from input or an LLM answer), so the machine's safety is checked at run time for them, not proven",
                                reasons.join("; ")
                            )
                        ));
                    }
                    super::isolation::IsolationFinding::NoStateMachine => {
                        // No state machine → no isolation finding
                    }
                }

                // ── V1.4: handler termination check ──────────────
                // a hole has no body to judge: it is left out, and said so
                let n_holes = cell.sections.iter().filter(|s| matches!(&s.node, Section::OnSignal(on) if super::flesh::is_hole(on))).count();
                let written = if n_holes == 0 { None } else {
                    let mut c = (*cell).clone();
                    c.sections.retain(|s| !matches!(&s.node, Section::OnSignal(on) if super::flesh::is_hole(on)));
                    Some(c)
                };
                let term_findings = super::termination::check_cell_termination(written.as_ref().unwrap_or(cell), program);
                if n_holes > 0 {
                    result.checks.push(VerifyCheck::Note(format!(
                        "termination: {} hole{} — judged when {} a body", n_holes, if n_holes == 1 { "" } else { "s" }, if n_holes == 1 { "it has" } else { "they have" })));
                }
                let all_terminate = term_findings.iter().all(|f|
                    matches!(f, super::termination::TerminationFinding::Terminates { .. }));
                if all_terminate && !term_findings.is_empty() {
                    result.checks.push(VerifyCheck::Pass(
                        format!("termination: all {} handlers structurally terminate", term_findings.len())
                    ));
                } else {
                    for tf in &term_findings {
                        if let super::termination::TerminationFinding::MayNotTerminate { handler, reasons } = tf {
                            for reason in reasons {
                                result.checks.push(VerifyCheck::Warning(reason.clone()));
                            }
                        }
                    }
                }

                // Detect whether any handler has a dynamic transition target.
                let has_any_dynamic = findings.iter().any(|f|
                    matches!(f, super::refinement::RefinementFinding::DynamicTarget { .. }));
                let refinement_label = if has_any_dynamic {
                    "refinement (partial — dynamic targets fall back to runtime check)"
                } else {
                    "refinement"
                };

                // a handler with an undeclared target gets its ✗, not also a ✓
                let refused: std::collections::HashSet<String> = findings.iter().filter_map(|f| match f {
                    super::refinement::RefinementFinding::UndeclaredTarget { handler, .. }
                    | super::refinement::RefinementFinding::IllegalEdge { handler, .. } => Some(handler.clone()),
                    _ => None,
                }).collect();
                for f in findings.clone() {
                    use super::refinement::RefinementFinding::*;
                    match f {
                        UndeclaredTarget { handler, target, path, span } => {
                            let path_text = if path.is_empty() {
                                String::new()
                            } else {
                                format!("  [{}]", path.join(" ∧ "))
                            };
                            result.checks.push(VerifyCheck::Fail(
                                format!(
                                    "{}: handler `{}` calls transition(_, \"{}\") but \"{}\" is not in state machine `{}`{}",
                                    refinement_label, handler, target, target, sm.name, path_text
                                ),
                                { let _ = span; None },
                            ));
                        }
                        IllegalEdge { handler, from, to, path, span } => {
                            let path_text = if path.is_empty() { String::new() } else { format!("  [{}]", path.join(" ∧ ")) };
                            let leaving: Vec<String> = sm.transitions.iter()
                                .filter(|t| t.node.from == from || (t.node.from == "*" && sm.wildcard_applies(&t.node, &from)))
                                .map(|t| t.node.to.clone()).collect();
                            result.checks.push(VerifyCheck::Fail(
                                format!(
                                    "{}: handler `{}` moves an instance it knows is `{}` to `{}`, and `state {}` declares no edge {} → {} (from `{}`: [{}]) — that call always raises invalid_transition; declare the edge or fix the handler{}",
                                    refinement_label, handler, from, to, sm.name, from, to, from, leaving.join(", "), path_text
                                ),
                                { let _ = span; None },
                            ));
                        }
                        DynamicTarget { handler, span: _ } => {
                            result.checks.push(VerifyCheck::Warning(
                                format!(
                                    "{}: handler `{}` calls transition() with a computed target — which edge it takes is checked at run time (invalid_transition), not proven; write the target as a literal state to have it verified",
                                    refinement_label, handler
                                ),
                            ));
                        }
                        DeadTransition { from, to } => {
                            // a skeleton's edge whose signal has no body yet
                            // is not stale: its hole declares it
                            let message = match super::flesh::hole_claiming(program, &cell.name, &sm.name, &from, &to) {
                                Some(hole) => format!(
                                    "{}: transition `{} → {}` waits for a hole — `{}` declares it and has no body yet",
                                    refinement_label, from, to, hole),
                                None => format!(
                                    "{}: declared transition `{} → {}` is never reached by any handler — spec may be aspirational or stale",
                                    refinement_label, from, to),
                            };
                            result.checks.push(VerifyCheck::Warning(message));
                        }
                        HandlerEffect { handler, targets, has_dynamic } => {
                            if targets.is_empty() && !has_dynamic { continue; }
                            if refused.contains(&handler) { continue; }
                            let target_strs: Vec<String> = targets.iter().map(|c| {
                                let edge = match (&c.source, c.inferred.is_empty()) {
                                    (Some(s), _) => format!("{} → {}", s, c.target),
                                    // the source the handler established itself
                                    (None, false) => format!("{} → {}", c.inferred.join("|"), c.target),
                                    (None, true) => c.target.clone(),
                                };
                                if c.path.is_empty() {
                                    edge
                                } else {
                                    format!("{} [{}]", edge, c.path.join(" ∧ "))
                                }
                            }).collect();
                            let mut summary = if target_strs.is_empty() {
                                String::new()
                            } else {
                                format!("{{{}}}", target_strs.join(", "))
                            };
                            if has_dynamic {
                                if !summary.is_empty() { summary.push_str(" + "); }
                                summary.push_str("<dynamic>");
                            }
                            if is_hole_name(&handler) {
                                // not a proof about a body: what its frame allows
                                result.checks.push(VerifyCheck::Note(
                                    format!("{}: `{}` is a hole — its frame allows {}", refinement_label, handler, summary.replace(" [while ? ∧ if ?]", "").replace(" [if ?]", ""))));
                            } else {
                                result.checks.push(VerifyCheck::Pass(
                                    format!("{}: handler `{}` ⟶ {}", refinement_label, handler, summary)
                                ));
                            }
                        }
                    }
                }
                // the source of a transition: `transition(id, target)` moves
                // from wherever the instance is (the runtime refuses an
                // illegal move, but the proof does not see the start);
                // `transition(id, from, to)` declares it
                {
                    let mut blind: Vec<String> = Vec::new();
                    for f in &findings {
                        if let super::refinement::RefinementFinding::HandlerEffect { handler, targets, .. } = f {
                            if targets.iter().any(|c| c.source.is_none() && c.inferred.is_empty()) && !blind.contains(handler) { blind.push(handler.clone()); }
                        }
                    }
                    if !blind.is_empty() {
                        result.checks.push(VerifyCheck::Note(format!(
                            "transition sources: {} call{} transition(id, target) without declaring the source — the runtime refuses a move the graph forbids, but the proof does not see where the handler starts; `transition(id, from, to)` names the edge (checked by `soma check`, refused at run time from any other state)",
                            blind.iter().map(|h| format!("`{}`", h)).collect::<Vec<_>>().join(", "),
                            if blind.len() == 1 { "s" } else { "" }
                        )));
                    }
                }
                // guards: proven from the calling handler's `require`s (and
                // enclosing `if`s), or runtime-checked
                for check in prove_guards(sm, &handlers, &findings, &foreign_names) {
                    result.checks.push(check);
                }
                // V1.6: effect summary for think() in each handler.
                for eff in super::effects::check_cell(&cell) {
                    // a hole: what its frame allows, not what a body does
                    if cell.sections.iter().any(|s| matches!(&s.node, Section::OnSignal(on) if on.signal_name == eff.handler && super::flesh::is_hole(on))) {
                        result.checks.push(VerifyCheck::Note(format!("effects: `{}` is a hole — its frame allows think()", eff.handler)));
                        continue;
                    }
                    let tools: Vec<String> = eff.think_tools.iter().cloned().collect();
                    let summary = if tools.is_empty() {
                        "no tools available".to_string()
                    } else {
                        format!("can dispatch [{}]", tools.join(", "))
                    };
                    result.checks.push(VerifyCheck::Pass(
                        format!("effects: handler `{}` calls think() at {} site{} (the cost line counts loop rounds) — {}",
                                eff.handler, eff.think_sites, if eff.think_sites == 1 { "" } else { "s" }, summary)
                    ));
                }

                results.push(result);
            }
        }
        // Verify scale section if present
        if let Some(scale_result) = verify_scale(&cell) {
            results.push(scale_result);
        }

        // ── V1.4: composition check for interior cells ────────
        // For each interior block, verify that every emitted signal
        // has a matching handler and every handler has a signal source.
        for section in &cell.sections {
            if let Section::Interior(ref interior) = section.node {
                let comp = super::composition::check_composition(
                    &interior.cells, &cell);
                if !comp.pairs.is_empty() || !comp.undelivered.is_empty() || !comp.orphans.is_empty() {
                    let mut comp_result = VerifyResult {
                        machine_name: format!("{}/composition", cell.name),
                        states: vec![],
                        initial: String::new(),
                        terminal_states: vec![],
                        transitions: vec![],
                        checks: vec![],
                    };
                    if comp.undelivered.is_empty() && comp.orphans.is_empty() {
                        comp_result.checks.push(VerifyCheck::Pass(
                            format!("composition: {} signal pairs verified, 0 undelivered, 0 orphans",
                                comp.pairs.len())
                        ));
                    } else {
                        if !comp.pairs.is_empty() {
                            comp_result.checks.push(VerifyCheck::Pass(
                                format!("composition: {} signal pairs matched", comp.pairs.len())
                            ));
                        }
                        for (emitter, sig) in &comp.undelivered {
                            comp_result.checks.push(VerifyCheck::Warning(
                                format!("composition: cell '{}' emits signal '{}' but no sibling cell takes it (none handles it, or not with that number of arguments — a `cell type` hears no event)",
                                    emitter, sig)
                            ));
                        }
                        for (handler, sig) in &comp.orphans {
                            comp_result.checks.push(VerifyCheck::Warning(
                                format!("composition: cell '{}' handles signal '{}' but no sibling emits it and parent face doesn't expose it",
                                    handler, sig)
                            ));
                        }
                    }
                    results.push(comp_result);
                }
            }
        }
    }

    // V1.7: cross-machine composition lint — a handler that advances
    // its own machine and then calls another cell's fallible handler
    // leaves the first machine advanced with no compensation if the
    // callee refuses. Warning-only: per-cell proofs still hold.
    {
        let cross = super::cross_machine::check_program(program);
        let mut by_cell: HashMap<String, Vec<&super::cross_machine::CrossMachineWarning>> =
            HashMap::new();
        let mut cell_order: Vec<String> = Vec::new();
        for w in &cross {
            if !by_cell.contains_key(&w.cell) {
                cell_order.push(w.cell.clone());
            }
            by_cell.entry(w.cell.clone()).or_default().push(w);
        }
        for cell_name in cell_order {
            let mut comp_result = VerifyResult {
                machine_name: format!("{}/composition", cell_name),
                states: vec![],
                initial: String::new(),
                terminal_states: vec![],
                transitions: vec![],
                checks: vec![],
            };
            for w in &by_cell[&cell_name] {
                comp_result.checks.push(VerifyCheck::Warning(w.message()));
            }
            results.push(comp_result);
        }
    }

    // V1.8: memory-invariant proof pass — one result block per cell
    // that declares invariants. Writes of statically-known values are
    // proven (or failed) against constant bounds; computed writes are
    // reported as runtime-checked.
    results.extend(super::invariants::verify_program_invariants(program));
    // 3.0: face contracts — each `requires` at its call sites, each
    // `ensures` at the handler's returns
    results.extend(super::invariants::verify_contracts(program));
    // 3.0: durable waits — where a handler rests, and what else moves it on
    results.extend(super::waits::verify_waits(program));

    // termination in cells WITHOUT a state machine (it was only analysed
    // next to one: `while true` in a plain cell passed `--strict` silently)
    // (interior cells too, as for the cells with a machine)
    for cell in super::names::collect_cells(program) {
        if !matches!(cell.kind, CellKind::Cell | CellKind::Agent) { continue; }
        if cell.sections.iter().any(|s| matches!(s.node, Section::State(_))) { continue; }
        let findings = super::termination::check_cell_termination(cell, program);
        let warnings: Vec<String> = findings.iter().filter_map(|f| match f {
            super::termination::TerminationFinding::MayNotTerminate { reasons, .. } => Some(reasons.clone()),
            _ => None,
        }).flatten().collect();
        if !warnings.is_empty() {
            results.push(VerifyResult {
                machine_name: format!("{}/termination", cell.name),
                states: vec![],
                initial: String::new(),
                terminal_states: vec![],
                transitions: vec![],
                checks: warnings.into_iter().map(VerifyCheck::Warning).collect(),
            });
        }
    }

    // V1.6: protocol verification — one result block per protocol.
    if !program.protocols.is_empty() {
        let findings = super::protocol::check_program(program);
        let mut by_protocol: std::collections::HashMap<String, Vec<&super::protocol::ProtocolFinding>>
            = std::collections::HashMap::new();
        for f in &findings {
            let key = match f {
                super::protocol::ProtocolFinding::Ok { protocol, .. } => protocol.clone(),
                super::protocol::ProtocolFinding::UnknownRole { protocol, .. } => protocol.clone(),
                super::protocol::ProtocolFinding::MissingHandler { protocol, .. } => protocol.clone(),
                super::protocol::ProtocolFinding::ParamCountMismatch { protocol, .. } => protocol.clone(),
            };
            by_protocol.entry(key).or_default().push(f);
        }
        for p in &program.protocols {
            let mut pr = VerifyResult {
                machine_name: format!("protocol/{}", p.node.name),
                states: vec![],
                initial: String::new(),
                terminal_states: vec![],
                transitions: vec![],
                checks: vec![],
            };
            if let Some(fs) = by_protocol.get(&p.node.name) {
                for f in fs {
                    match f {
                        super::protocol::ProtocolFinding::Ok { .. } =>
                            pr.checks.push(VerifyCheck::Pass(f.to_string())),
                        _ => pr.checks.push(VerifyCheck::Fail(f.to_string(), None)),
                    }
                }
            }
            results.push(pr);
        }
    }

    results
}

/// Validate declarations, without inventing a distributed proof from them.
fn verify_scale(cell: &CellDef) -> Option<VerifyResult> {
    let scale = cell.sections.iter().find_map(|s| {
        if let Section::Scale(sc) = &s.node { Some(sc) } else { None }
    })?;
    let mut result = VerifyResult {
        machine_name: format!("{}/scale", cell.name), states: vec![], initial: String::new(),
        transitions: vec![], terminal_states: vec![], checks: Vec::new(),
    };
    if scale.replicas == 0 {
        result.checks.push(VerifyCheck::Fail("replicas must be > 0".into(), None));
    } else {
        result.checks.push(VerifyCheck::Pass(format!("replicas: {} requested (serve does not provision instances)", scale.replicas)));
    }
    if scale.tolerance >= scale.replicas {
        result.checks.push(VerifyCheck::Fail("tolerance must be less than replicas".into(), None));
    } else {
        result.checks.push(VerifyCheck::Note(format!("tolerance: {} declared; no fault-tolerance proof or quorum enforcement", scale.tolerance)));
    }
    if let Some(shard) = &scale.shard {
        let found = cell.sections.iter().find_map(|s| {
            let Section::Memory(mem) = &s.node else { return None; };
            mem.slots.iter().find(|slot| slot.node.name == *shard).map(|slot| (mem, &slot.node))
        });
        match found {
            None => result.checks.push(VerifyCheck::Fail(format!("shard '{shard}' is not a declared memory slot"), None)),
            Some((mem, slot)) => {
                let is_map = matches!(&slot.ty.node, TypeExpr::Generic { name, .. } | TypeExpr::Simple(name) if name == "Map");
                if !is_map || !mem.invariants.is_empty() || slot.properties.iter().any(|p| p.node.name() == "immutable") {
                    result.checks.push(VerifyCheck::Fail("cluster supports only mutable Map slots without memory invariants; global invariants and distributed List operations are not implemented".into(), None));
                }
                if scale.consistency != ScaleConsistency::Eventual {
                    result.checks.push(VerifyCheck::Fail(format!("consistency: {} is not implemented by the cluster runtime (no consensus, causal protocol or quorum); serve refuses this declaration", scale.consistency), None));
                } else {
                    result.checks.push(VerifyCheck::Warning(format!("UNPROVEN distributed behavior: '{shard}' uses eventual full replication with per-key logical versions and tombstones; local reads can be stale, concurrent writes can overwrite each other")));
                }
                if slot.properties.iter().any(|p| p.node.name() == "persistent") {
                    result.checks.push(VerifyCheck::Note("local data and replication versions share SQLite transactions; durability still depends on the surviving data files".into()));
                } else {
                    result.checks.push(VerifyCheck::Warning("ephemeral replica data and tombstones are lost on process restart".into()));
                }
            }
        }
        if cell.sections.iter().any(|s| matches!(s.node, Section::Every(_))) {
            result.checks.push(VerifyCheck::Warning("scheduler leadership follows live membership; partitions may produce multiple leaders, with no fencing or exactly-once guarantee".into()));
        }
    } else {
        result.checks.push(VerifyCheck::Note("no shard declared: memory remains local; scale alone does not replicate storage".into()));
    }
    Some(result)
}

fn verify_state_machine(sm: &StateMachineSection, cell: &CellDef) -> VerifyResult {
    let mut result = VerifyResult {
        machine_name: sm.name.clone(),
        states: Vec::new(),
        initial: sm.initial.clone(),
        transitions: Vec::new(),
        terminal_states: Vec::new(),
        checks: Vec::new(),
    };

    // 1. Collect all states and transitions
    // declaration order: every list derived from it (terminal, deadlocked,
    // unreachable states) prints the same on every run
    let mut states: indexmap::IndexSet<String> = indexmap::IndexSet::new();
    states.insert(sm.initial.clone());

    let mut edges: Vec<(String, String, bool)> = Vec::new(); // (from, to, has_guard)
    let mut wildcard_targets: Vec<String> = Vec::new();
    let mut wildcard_edges: Vec<&Transition> = Vec::new();

    for t in &sm.transitions {
        let from = &t.node.from;
        let to = &t.node.to;
        let has_guard = t.node.guard.is_some();

        if from == "*" {
            wildcard_targets.push(to.clone());
            wildcard_edges.push(&t.node);
        } else {
            states.insert(from.clone());
            edges.push((from.clone(), to.clone(), has_guard));
        }
        states.insert(to.clone());
    }

    // Expand wildcards: * -> X means every state can go to X
    // States that would be final without the wildcards — to report the ones
    // a wildcard un-terminates.
    let final_without_wildcards: Vec<String> = states
        .iter()
        .filter(|s| !edges.iter().any(|(f, _, _)| f == *s))
        .cloned()
        .collect();
    let mut unterminated: Vec<(String, String)> = Vec::new();
    for w in &wildcard_edges {
        for state in &states.clone() {
            if sm.wildcard_applies(w, state) {
                edges.push((state.clone(), w.to.clone(), false));
                if final_without_wildcards.contains(state) && !wildcard_targets.contains(state) {
                    unterminated.push((state.clone(), w.to.clone()));
                }
            }
        }
    }

    let states_vec: Vec<String> = {
        let mut v: Vec<String> = states.iter().cloned().collect();
        v.sort();
        v
    };
    result.states = states_vec.clone();

    for (from, to, _) in &edges {
        result.transitions.push((from.clone(), to.clone()));
    }

    let n_states = states.len();
    let n_transitions = edges.len();
    result.checks.push(VerifyCheck::Pass(
        format!("{} states, {} transitions", n_states, n_transitions)
    ));

    // 2. Build adjacency map
    let mut adj: HashMap<String, Vec<String>> = HashMap::new();
    for state in &states {
        adj.insert(state.clone(), Vec::new());
    }
    for (from, to, _) in &edges {
        adj.entry(from.clone()).or_default().push(to.clone());
    }

    // 3. Reachability: BFS from initial state
    let reachable = bfs(&sm.initial, &adj);

    let unreachable: Vec<&String> = states.iter()
        .filter(|s| !reachable.contains(*s))
        .collect();

    if unreachable.is_empty() {
        result.checks.push(VerifyCheck::Pass(
            format!("all states reachable from '{}'", sm.initial)
        ));
    } else {
        let names: Vec<String> = unreachable.iter().map(|s| s.to_string()).collect();
        result.checks.push(VerifyCheck::Fail(
            format!("unreachable states: [{}]", names.join(", ")),
            None,
        ));
    }

    // 4. Terminal states (no outgoing transitions)
    // a self-loop (`paid -> paid`) does not make a state non-terminal
    let terminals: Vec<String> = states.iter()
        .filter(|s| adj.get(*s).map_or(true, |v| v.iter().all(|t| t == *s)))
        .cloned()
        .collect();

    result.terminal_states = terminals.clone();
    // a REACTIVE machine (pump, traffic light, interlock): no terminal state
    // by design, and every reachable state can come back to the initial one
    // — nothing is stuck; it passed no --strict gate before
    let returns_home: bool = {
        let mut rev: HashMap<String, Vec<String>> = HashMap::new();
        for (from, to, _) in &edges { rev.entry(to.clone()).or_default().push(from.clone()); }
        let mut back: HashSet<String> = [sm.initial.clone()].into_iter().collect();
        let mut q: VecDeque<String> = [sm.initial.clone()].into_iter().collect();
        while let Some(st) = q.pop_front() {
            if let Some(ps) = rev.get(&st) { for p in ps { if back.insert(p.clone()) { q.push_back(p.clone()); } } }
        }
        reachable.iter().all(|s| back.contains(s))
    };
    let reactive = terminals.is_empty() && returns_home && reachable.len() > 1;
    if reactive {
        result.checks.push(VerifyCheck::Pass(
            format!("reactive machine: no terminal state, and every reachable state can return to '{}'", sm.initial)
        ));
    } else if terminals.is_empty() {
        result.checks.push(VerifyCheck::Warning(
            "no terminal states — all states have outgoing transitions (possible infinite loop)".to_string()
        ));
    } else {
        result.checks.push(VerifyCheck::Pass(
            format!("terminal states: [{}]", terminals.join(", "))
        ));
    }

    // 5. Deadlock: non-terminal state with no outgoing (shouldn't happen after wildcard expansion,
    //    but check reachable non-terminal states)
    let deadlocks: Vec<String> = states.iter().filter(|s| reachable.contains(*s))
        .filter(|s| {
            let outs = adj.get(*s).map_or(0, |v| v.len());
            outs == 0 && !terminals.contains(s)
        })
        .cloned()
        .collect();

    if deadlocks.is_empty() {
        result.checks.push(VerifyCheck::Pass(
            "no deadlocks".to_string()
        ));
    } else {
        result.checks.push(VerifyCheck::Fail(
            format!("deadlock states: [{}] — stuck with no transitions", deadlocks.join(", ")),
            None,
        ));
    }

    // 6. Liveness: every reachable non-terminal state can reach a terminal state
    let mut can_terminate: HashSet<String> = terminals.iter().cloned().collect();
    // Backward BFS: from terminals, find all states that can reach them
    let mut rev_adj: HashMap<String, Vec<String>> = HashMap::new();
    for (from, to, _) in &edges {
        rev_adj.entry(to.clone()).or_default().push(from.clone());
    }
    let mut queue: VecDeque<String> = terminals.iter().cloned().collect();
    while let Some(state) = queue.pop_front() {
        if let Some(parents) = rev_adj.get(&state) {
            for parent in parents {
                if can_terminate.insert(parent.clone()) {
                    queue.push_back(parent.clone());
                }
            }
        }
    }

    let stuck: Vec<String> = states.iter().filter(|s| reachable.contains(*s))
        .filter(|s| !can_terminate.contains(*s))
        .cloned()
        .collect();

    if stuck.is_empty() {
        // what the proof rests on: with two terminal states or more, the states
        // that can reach ONE of them and no other. Liveness holds for them
        // through that state alone — give it a way out and it fails for all of
        // them. A proof that rests on an error state passes all the same, so it is said.
        let mut rests = String::new();
        if terminals.len() >= 2 {
            let mut alone: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
            for st in states.iter().filter(|st| reachable.contains(*st) && !terminals.contains(*st)) {
                let mut seen: HashSet<String> = HashSet::new();
                let mut todo = vec![st.clone()];
                let mut ends: Vec<String> = Vec::new();
                while let Some(x) = todo.pop() {
                    if !seen.insert(x.clone()) { continue; }
                    if terminals.contains(&x) { ends.push(x); continue; }
                    for (from, to, _) in &edges { if from == &x { todo.push(to.clone()); } }
                }
                if ends.len() == 1 { alone.entry(ends.remove(0)).or_default().push(st.clone()); }
            }
            let parts: Vec<String> = alone.into_iter().map(|(t, mut sts)| {
                sts.sort();
                format!("on `{}` alone for {} state{} ({}{})", t, sts.len(), if sts.len() == 1 { "" } else { "s" },
                    sts.iter().take(6).cloned().collect::<Vec<_>>().join(", "), if sts.len() > 6 { ", …" } else { "" })
            }).collect();
            if !parts.is_empty() { rests = format!(" — it rests {}: no other terminal state is reachable from there", parts.join("; ")); }
        }
        result.checks.push(VerifyCheck::Pass(
            format!("liveness: every state can eventually reach a terminal state{}", rests)
        ));
    } else if reactive {
        result.checks.push(VerifyCheck::Pass(
            format!("liveness: every reachable state can return to '{}' (reactive machine)", sm.initial)
        ));
    } else if terminals.is_empty() {
        // No terminal states at all: a deliberately cyclic/reactive machine
        // (traffic light, reopenable workflow). Liveness-to-terminal is not
        // applicable — warn instead of failing the gate.
        result.checks.push(VerifyCheck::Warning(
            "liveness: machine has no terminal states (reactive/cyclic system) — liveness-to-terminal not applicable".to_string()
        ));
    } else {
        // Find a cycle that doesn't lead to termination
        let cycle = find_cycle(&stuck, &adj);
        result.checks.push(VerifyCheck::Fail(
            format!("liveness violation: states [{}] cannot reach any terminal state", stuck.join(", ")),
            cycle,
        ));
    }

    // 7. Guards analysis
    let guarded: Vec<(&str, &str)> = sm.transitions.iter()
        .filter(|t| t.node.guard.is_some())
        .map(|t| (t.node.from.as_str(), t.node.to.as_str()))
        .collect();

    if !guarded.is_empty() {
        // the model checker treats a guarded edge as always enabled (an
        // over-approximation, so safety results still hold); whether each
        // guard is PROVEN by its callers' `require`s is reported per guard
        // by prove_guards() in verify_program
        let guards_str: Vec<String> = guarded.iter()
            .map(|(f, t)| format!("{} -> {}", f, t))
            .collect();
        result.checks.push(VerifyCheck::Note(
            format!("guarded edges kept in the model (liveness and `eventually` above assume they can pass): {}", guards_str.join(", "))
        ));
    }

    // (No warning for unguarded transitions: an unguarded edge is the normal
    // case, and the nag pushed authors toward guards they did not need.)

    // 8. Wildcard analysis
    if !wildcard_targets.is_empty() {
        result.checks.push(VerifyCheck::Pass(
            format!("wildcard transitions: * -> [{}]", wildcard_targets.join(", "))
        ));
    }
    // `*` means every state, so `* -> failed` also adds `paid -> failed`:
    // `paid` is no longer final. Right for `* -> deleted`; rarely what is
    // meant by `* -> failed`. Say so, with the way to keep states final.
    if !unterminated.is_empty() {
        let mut by_target: Vec<(String, Vec<String>)> = Vec::new();
        for (state, target) in &unterminated {
            match by_target.iter_mut().find(|(t, _)| t == target) {
                Some((_, v)) => v.push(state.clone()),
                None => by_target.push((target.clone(), vec![state.clone()])),
            }
        }
        for (target, mut from) in by_target {
            from.sort();
            let edges: Vec<String> = from.iter().map(|s| format!("{} -> {}", s, target)).collect();
            result.checks.push(VerifyCheck::Warning(format!(
                "`* -> {target}` also adds {} — so {} {} not final. If {} should stay final, write \
                 `* -> {target} except [{}]`",
                edges.join(", "),
                from.join(", "),
                if from.len() == 1 { "is" } else { "are" },
                if from.len() == 1 { "it" } else { "they" },
                from.join(", ")
            )));
        }
    }

    // (No per-terminal path warning: "approved cannot reach rejected" is a
    // design decision, not a defect. Liveness — every state reaches SOME
    // terminal — is check 5 above.)

    result
}

/// BFS: return all reachable states from start
fn bfs(start: &str, adj: &HashMap<String, Vec<String>>) -> HashSet<String> {
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    visited.insert(start.to_string());
    queue.push_back(start.to_string());

    while let Some(state) = queue.pop_front() {
        if let Some(neighbors) = adj.get(&state) {
            for next in neighbors {
                if visited.insert(next.clone()) {
                    queue.push_back(next.clone());
                }
            }
        }
    }

    visited
}

/// Find a cycle in a set of states
fn find_cycle(states: &[String], adj: &HashMap<String, Vec<String>>) -> Option<Vec<String>> {
    let state_set: HashSet<&String> = states.iter().collect();

    for start in states {
        let mut visited = HashSet::new();
        let mut path = Vec::new();
        let mut closer: Option<String> = None;
        if dfs_cycle(start, &state_set, adj, &mut visited, &mut path, &mut closer) {
            // the trace is the cycle itself: from the node that closed it
            // (it used to be printed from the DFS start, showing an edge
            // that does not exist)
            let node = closer.unwrap_or_else(|| start.clone());
            let from = path.iter().position(|p| *p == node).unwrap_or(0);
            let mut cycle: Vec<String> = path[from..].to_vec();
            cycle.push(node);
            return Some(cycle);
        }
    }
    None
}

fn dfs_cycle(
    current: &str,
    valid: &HashSet<&String>,
    adj: &HashMap<String, Vec<String>>,
    visited: &mut HashSet<String>,
    path: &mut Vec<String>,
    closer: &mut Option<String>,
) -> bool {
    if !visited.insert(current.to_string()) {
        if path.contains(&current.to_string()) {
            *closer = Some(current.to_string());
            return true;
        }
        return false;
    }
    path.push(current.to_string());

    if let Some(neighbors) = adj.get(current) {
        for next in neighbors {
            if valid.contains(next) {
                if dfs_cycle(next, valid, adj, visited, path, closer) {
                    return true;
                }
            }
        }
    }

    path.pop();
    false
}

/// Format verification results for display
pub fn format_results(results: &[VerifyResult]) -> String {
    let mut output = String::new();

    for result in results {
        // Synthetic check groups (composition lint, protocol checks) are
        // not state machines — print a plain header, not "0 states".
        if result.states.is_empty() && result.initial.is_empty() {
            output.push_str(&format!("\n{}:\n\n", result.machine_name));
        } else {
            output.push_str(&format!("\nState machine '{}': {} states, initial '{}'\n",
                result.machine_name, result.states.len(), result.initial));
            output.push_str(&format!("  States: [{}]\n", result.states.join(", ")));
            output.push_str("\n");
        }

        // colour only for a person at a terminal: `soma verify | tee` used
        // to get escape codes in the file
        let tty = std::io::IsTerminal::is_terminal(&std::io::stderr()) && std::env::var_os("NO_COLOR").is_none();
        let paint = |code: &str, mark: &str| if tty { format!("\x1b[{}m{}\x1b[0m", code, mark) } else { mark.to_string() };
        for check in &result.checks {
            match check {
                VerifyCheck::Pass(msg) => {
                    output.push_str(&format!("  {} {}\n", paint("32", "✓"), msg));
                }
                VerifyCheck::Note(msg) => {
                    output.push_str(&format!("  {} {}\n", paint("36", "·"), msg));
                }
                VerifyCheck::Warning(msg) => {
                    output.push_str(&format!("  {} {}\n", paint("33", "⚠"), msg));
                }
                VerifyCheck::Fail(msg, trace) => {
                    output.push_str(&format!("  {} {}\n", paint("31", "✗"), msg));
                    if let Some(trace) = trace {
                        output.push_str(&format!("    trace: {}\n", trace.join(" → ")));
                    }
                }
            }
        }
    }

    let total_pass = results.iter().flat_map(|r| &r.checks).filter(|c| matches!(c, VerifyCheck::Pass(_))).count();
    let total_warn = results.iter().flat_map(|r| &r.checks).filter(|c| matches!(c, VerifyCheck::Warning(_))).count();
    let total_fail = results.iter().flat_map(|r| &r.checks).filter(|c| matches!(c, VerifyCheck::Fail(_, _))).count();

    output.push_str(&format!("\n{} passed, {} warnings, {} failures\n", total_pass, total_warn, total_fail));

    output
}


/// Handlers that transition their own machine AND act on another cell: the
/// rule between the two machines is outside what verify proves (it is
/// per-cell). Listed by name so the gap is concrete, not a footnote.
pub fn cross_cell_notes(program: &Program) -> Vec<String> {
    // the cells whose handlers CHANGE something (a transition or a slot
    // write): calling a pure helper of a cell that happens to have a
    // machine is not a rule between lifecycles
    let mut changes: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();
    for c in &program.cells {
        let slots: std::collections::HashSet<String> = c.node.sections.iter().filter_map(|s| match &s.node {
            Section::Memory(m) => Some(m.slots.iter().map(|sl| sl.node.name.clone()).collect::<Vec<_>>()), _ => None }).flatten().collect();
        for sec in &c.node.sections {
            let Section::OnSignal(on) = &sec.node else { continue };
            // a handler that TOUCHES its cell's lifecycle or data: it
            // transitions, writes a slot, or reads either (a pure `double(n)`
            // does none of that, and calling it is no cross-cell rule)
            let mut acts = false;
            crate::checker::literals::for_each_expr(&on.body, &mut |e| match e {
                Expr::FnCall { name, .. } if matches!(name.as_str(), "transition" | "get_status" | "has_state" | "valid_transitions") => acts = true,
                Expr::MethodCall { target, .. } => if let Expr::Ident(t) = &target.node { if slots.contains(t) { acts = true; } },
                Expr::Index { target, .. } => if let Expr::Ident(t) = &target.node { if slots.contains(t) { acts = true; } },
                Expr::Ident(t) if slots.contains(t) => acts = true,
                _ => {}
            });
            crate::checker::literals::for_each_stmt_deep(&on.body, &mut |st| match st {
                Statement::MethodCall { target, method, .. } if slots.contains(target) && matches!(method.as_str(), "set" | "push" | "delete" | "remove" | "put") => acts = true,
                Statement::IndexSet { name, .. } if slots.contains(name) => acts = true,
                _ => {}
            });
            if acts { changes.insert((c.node.name.clone(), on.signal_name.clone())); }
        }
    }
    let bodies: std::collections::HashMap<(String, String), &Vec<Spanned<Statement>>> = program.cells.iter()
        .flat_map(|c| c.node.sections.iter().filter_map(move |s| match &s.node {
            Section::OnSignal(on) => Some(((c.node.name.clone(), on.signal_name.clone()), &on.body)), _ => None }))
        .collect();
    let machines: std::collections::HashSet<String> = program.cells.iter()
        .filter(|c| c.node.sections.iter().any(|s| matches!(s.node, Section::State(_))))
        .map(|c| c.node.name.clone()).collect();
    // what a handler reaches, through its own cell's helpers and emits
    fn reached(start: (String, String), bodies: &std::collections::HashMap<(String, String), &Vec<Spanned<Statement>>>,
               cells: &std::collections::HashSet<String>) -> (bool, Vec<(String, String)>) {
        let (mut transitions, mut others): (bool, Vec<(String, String)>) = (false, Vec::new());
        let mut seen: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();
        let mut stack = vec![start.clone()];
        while let Some(key) = stack.pop() {
            if !seen.insert(key.clone()) { continue; }
            let Some(body) = bodies.get(&key) else { continue };
            let me = key.0.clone();
            crate::checker::literals::for_each_expr(body, &mut |e| match e {
                Expr::FnCall { name, args } => {
                    if name == "transition" && me == start.0 { transitions = true; }
                    if name == "delegate" {
                        if let (Some(Expr::Literal(crate::ast::Literal::String(c))), Some(Expr::Literal(crate::ast::Literal::String(h)))) =
                            (args.first().map(|a| &a.node), args.get(1).map(|a| &a.node)) {
                            if *c != start.0 && cells.contains(c) { others.push((c.clone(), h.clone())); } else if *c == me { stack.push((c.clone(), h.clone())); }
                        }
                    }
                    // a helper of the same cell: follow it
                    if bodies.contains_key(&(me.clone(), name.clone())) { stack.push((me.clone(), name.clone())); }
                }
                Expr::MethodCall { target, method, .. } => if let Expr::Ident(c) = &target.node {
                    if *c != start.0 && cells.contains(c) { others.push((c.clone(), method.clone())); }
                    else if *c == me { stack.push((c.clone(), method.clone())); }
                },
                _ => {}
            });
            crate::checker::literals::for_each_stmt_deep(body, &mut |st| match st {
                Statement::MethodCall { target, method, .. } => {
                    if *target != start.0 && cells.contains(target) { others.push((target.clone(), method.clone())); }
                    else if *target == me { stack.push((target.clone(), method.clone())); }
                }
                // an emit runs every listener of the program
                Statement::Emit { signal_name, .. } => for (c, h) in bodies.keys() {
                    if h == signal_name { stack.push((c.clone(), h.clone())); if *c != start.0 && cells.contains(c) { others.push((c.clone(), h.clone())); } }
                },
                _ => {}
            });
        }
        others.sort(); others.dedup();
        (transitions, others)
    }
    let mut out = Vec::new();
    for cell in &program.cells {
        if !matches!(cell.node.kind, crate::ast::CellKind::Cell | crate::ast::CellKind::Agent) { continue; }
        if !machines.contains(&cell.node.name) { continue; }
        for sec in &cell.node.sections {
            let Section::OnSignal(on) = &sec.node else { continue };
            let (transitions, others) = reached((cell.node.name.clone(), on.signal_name.clone()), &bodies, &machines);
            // …and only cells whose called handlers CHANGE something
            let mut others: Vec<String> = others.into_iter().filter(|k| changes.contains(k)).map(|(c, _)| c).collect();
            others.sort(); others.dedup();
            if transitions && !others.is_empty() {
                out.push(format!("cross-cell: `{}.{}` transitions its own machine and acts on {} — a rule BETWEEN the two cells' machines (\"not while the subject is withdrawn\") is not verified unless soma.toml states it (`[verify.before.\"Cell.state\"] requires = [\"Other.state\"]`); enforce it with a `require` reading the other cell",
                    cell.node.name, on.signal_name, others.iter().map(|c| format!("`{}`", c)).collect::<Vec<_>>().join(", ")));
            }
        }
    }
    out
}


// ── Guard proofs ────────────────────────────────────────────────────
//
// A guard `guard { amount < 1000 }` reads the locals of the handler that
// calls transition(). It is PROVEN for a handler when that handler narrows
// every variable the guard reads with a `require` (or an enclosing `if`)
// that implies the guard before the call, and never reassigns it in
// between. Anything else is honestly runtime-checked (a ⚠, so
// `verify --strict` refuses a green that depends on the runtime).

#[derive(Clone, Default, Debug)]
struct Bound {
    lo: Option<(f64, bool)>, // (value, inclusive)
    hi: Option<(f64, bool)>,
    eq: Option<String>,      // a literal the variable is known to equal
    ne: Vec<String>,         // literals it is known to differ from
}

/// What a handler has established: numeric bounds per variable, plus the
/// exact comparisons it required (`amount <= order.amount`), each with the
/// names it reads (a reassignment of any of them forgets the fact).
#[derive(Clone, Default, Debug)]
struct Facts {
    bounds: HashMap<String, Bound>,
    /// (comparison text, names it reads, reads state: a slot, a call)
    exact: Vec<(String, HashSet<String>, bool)>,
    /// Names that cannot hold NaN (Int parameters): only they are narrowed
    /// by a NEGATED comparison — `!(x < 0)` is true for NaN
    nan_free: HashSet<String>,
}

impl Facts {
    fn forget(&mut self, name: &str) {
        // `cap.max = 0` / `xs[0] = v` change what `cap` / `xs` hold
        let name = name.split(|c| c == '.' || c == '[').next().unwrap_or(name);
        self.bounds.remove(name);
        self.exact.retain(|(_, idents, _)| !idents.contains(name));
        // `amount = sqrt(-1.0)`: an Int parameter reassigned may be NaN
        self.nan_free.remove(name);
    }
    /// After a write, a call or a pause: a fact over state no longer holds.
    fn forget_state(&mut self) {
        self.exact.retain(|(_, _, state)| !state);
    }
}

/// (never a fact, reads state)
fn fact_kind(e: &Expr) -> (bool, bool) {
    let (mut never, mut state) = (false, false);
    super::literals::for_each_in_expr(e, &mut |x| match x {
        // time, randomness (sample_row too), the network, the model: never a fact
        Expr::FnCall { name, .. } if super::names::unstable_builtin(name) => never = true,
        Expr::FnCall { .. } | Expr::MethodCall { .. } | Expr::Index { .. } | Expr::FieldAccess { .. } => state = true,
        _ => {}
    });
    (never, state)
}

thread_local! {
    /// The cell names of the program under verification: `helper.poke(k)`
    /// is a call into a cell whatever the case of its name.
    static PROGRAM_CELLS: std::cell::RefCell<HashSet<String>> = std::cell::RefCell::new(HashSet::new());
    /// …and its handler names: `sum(id)` is the cell's own handler `sum`
    /// when there is one, not the builtin.
    static PROGRAM_HANDLERS: std::cell::RefCell<HashSet<String>> = std::cell::RefCell::new(HashSet::new());
}

fn is_handler(name: &str) -> bool {
    PROGRAM_HANDLERS.with(|c| c.borrow().contains(name))
}

fn is_cell(name: &str) -> bool {
    PROGRAM_CELLS.with(|c| c.borrow().contains(name))
}

/// Does the statement write state, call a handler, emit or pause?
fn stmt_has_effect(st: &Spanned<Statement>) -> bool {
    let write = |m: &str| matches!(m, "set" | "put" | "delete" | "remove" | "push" | "append" | "clear");
    let mut hit = false;
    super::literals::for_each_stmt_deep(std::slice::from_ref(st), &mut |x| match x {
        Statement::MethodCall { method, .. } if write(method) => hit = true,
        Statement::MethodCall { target, .. } if target.chars().next().map_or(false, |c| c.is_ascii_uppercase()) || is_cell(target) => hit = true,
        Statement::IndexSet { .. } | Statement::Emit { .. } => hit = true,
        Statement::Assign { name, .. } if name.contains('.') || name.contains('[') => hit = true,
        _ => {}
    });
    super::literals::for_each_expr(std::slice::from_ref(st), &mut |x| match x {
        Expr::MethodCall { method, .. } if write(method) => hit = true,
        Expr::MethodCall { target, .. } if matches!(&target.node, Expr::Ident(n) if n.chars().next().map_or(false, |c| c.is_ascii_uppercase()) || is_cell(n)) => hit = true,
        // a builtin that applies a lambda it is HANDED (`xs.map(f)`, `any(xs, f)`):
        // what `f` does is not written here
        Expr::MethodCall { method: name, args, .. } | Expr::FnCall { name, args }
            if matches!(name.as_str(), "map" | "filter" | "find" | "any" | "all" | "count" | "reduce" | "sort_by" | "group_by" | "min_by" | "max_by" | "sum_by" | "each" | "flat_map")
                && args.iter().any(|a| matches!(a.node, Expr::Ident(_) | Expr::Index { .. } | Expr::FieldAccess { .. } | Expr::FnCall { .. } | Expr::MethodCall { .. })) => hit = true,
        // a handler of the program, or an effect builtin (sleep, think…)
        Expr::FnCall { name, .. } if name != "transition" && (!super::names::builtin_names().contains(name.as_str())
            || super::names::EFFECT_BUILTINS.contains(&name.as_str()) || is_handler(name)) => hit = true,
        Expr::MethodCall { method, .. } if is_handler(method) => hit = true,
        _ => {}
    });
    hit
}

/// One guard atom: a variable against a literal (interval reasoning), or
/// any other comparison taken as text (proven by an identical `require`).
#[derive(Clone, Debug, PartialEq)]
enum Atom {
    Numeric(String, CmpOp, String, Option<f64>),
    Exact(String),
}

fn comparison_text(left: &Expr, op: CmpOp, right: &Expr) -> String {
    let text = format!("{} {} {}", crate::ast::render_expr(left), op, crate::ast::render_expr(right));
    // `if vip { … } else { … } > 0` is the text of every such comparison,
    // whatever the branches hold: it matches none (a guard "proven" by a
    // `require` on other branches)
    let interpolated = |e: &Expr| { let mut hit = false; super::literals::for_each_in_expr(e, &mut |x| if let Expr::Literal(Literal::String(t)) = x { if !super::desugar::segments(t).is_empty() { hit = true; } }); hit };
    // (…nor one that builds a string from the locals of the moment: `tier == "{want}"`)
    if text.contains('…') || interpolated(left) || interpolated(right) {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        return format!("{} \u{1f}{}", text, N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    }
    text
}

fn idents_of(e: &Expr) -> HashSet<String> {
    let mut out = HashSet::new();
    // (a function it calls is a name it reads too: `let len = z => 0` after
    // `require len(k) > 0` is another `len`)
    super::literals::for_each_in_expr(e, &mut |x| match x {
        Expr::Ident(n) | Expr::FnCall { name: n, .. } => { out.insert(n.clone()); }
        _ => {}
    });
    out
}

fn literal_text(e: &Expr) -> Option<(String, Option<f64>)> {
    match e {
        // an Int past 2^53 has no exact f64: 9007199254740992 and …993 were
        // the same bound (`> …992` proved `> …993`)
        Expr::Literal(Literal::Int(n)) => Some((n.to_string(), if n.unsigned_abs() <= 1u64 << 53 { Some(*n as f64) } else { None })),
        Expr::Literal(Literal::Float(f)) => Some((f.to_string(), Some(*f))),
        Expr::Literal(Literal::BigInt(s)) => Some((s.clone(), None)),
        // quoted: `code == "5"` is not `code == 5`
        // (`"{want}"` is built from the locals of the moment: no constant)
        Expr::Literal(Literal::String(s)) if super::desugar::segments(s).is_empty() => Some((format!("{:?}", s), None)),
        Expr::Literal(Literal::String(_)) => None,
        Expr::Literal(Literal::Bool(b)) => Some((b.to_string(), None)),
        _ => None,
    }
}

fn flip(op: CmpOp) -> CmpOp {
    match op { CmpOp::Lt => CmpOp::Gt, CmpOp::Gt => CmpOp::Lt, CmpOp::Le => CmpOp::Ge, CmpOp::Ge => CmpOp::Le, o => o }
}

/// `x op lit` from either side, as (variable, op, literal text, numeric value).
fn atom(left: &Expr, op: CmpOp, right: &Expr) -> Option<(String, CmpOp, String, Option<f64>)> {
    match (left, right) {
        (Expr::Ident(v), lit) => literal_text(lit).map(|(t, n)| (v.clone(), op, t, n)),
        (lit, Expr::Ident(v)) => literal_text(lit).map(|(t, n)| (v.clone(), flip(op), t, n)),
        _ => None,
    }
}

fn narrow(facts: &mut Facts, var: &str, op: CmpOp, text: &str, num: Option<f64>) {
    let b = facts.bounds.entry(var.to_string()).or_default();
    match (op, num) {
        (CmpOp::Lt, Some(c)) => if b.hi.map_or(true, |(h, _)| c <= h) { b.hi = Some((c, false)); },
        (CmpOp::Le, Some(c)) => if b.hi.map_or(true, |(h, i)| c < h || (c == h && i)) { b.hi = Some((c, true)); },
        (CmpOp::Gt, Some(c)) => if b.lo.map_or(true, |(l, _)| c >= l) { b.lo = Some((c, false)); },
        (CmpOp::Ge, Some(c)) => if b.lo.map_or(true, |(l, i)| c > l || (c == l && i)) { b.lo = Some((c, true)); },
        (CmpOp::Eq, Some(c)) => { b.lo = Some((c, true)); b.hi = Some((c, true)); b.eq = Some(text.to_string()); }
        (CmpOp::Eq, None) => b.eq = Some(text.to_string()),
        (CmpOp::Ne, _) => b.ne.push(text.to_string()),
        _ => {}
    }
}

/// One established comparison: a bound when one side is a literal, an
/// exact fact otherwise.
fn learn_comparison(facts: &mut Facts, left: &Expr, op: CmpOp, right: &Expr) {
    learn_comparison_as(facts, left, op, right, false)
}

/// `negated`: the comparison is the negation of what was written, false
/// for NaN operands — learned only over names that cannot be NaN.
fn learn_comparison_as(facts: &mut Facts, left: &Expr, op: CmpOp, right: &Expr, negated: bool) {
    // `_from` / `_to` / `_id` in a guard are the machine's, not a local of
    // that name (`let _from = "pending"  require _from != "paid"` proved it)
    let mut names = idents_of(left);
    names.extend(idents_of(right));
    if names.iter().any(|n| matches!(n.as_str(), "_from" | "_to" | "_id")) { return; }
    if negated {
        let mut names = idents_of(left);
        names.extend(idents_of(right));
        let (_, state) = fact_kind(&Expr::CmpOp { left: Box::new(Spanned::new(left.clone(), Span::new(0, 0))), op, right: Box::new(Spanned::new(right.clone(), Span::new(0, 0))) });
        if state || !names.iter().all(|n| facts.nan_free.contains(n)) { return; }
    }
    match atom(left, op, right) {
        Some((v, op, t, n)) => narrow(facts, &v, op, &t, n),
        None => {
            let (never_l, state_l) = fact_kind(left);
            let (never_r, state_r) = fact_kind(right);
            // `require now() <= expires` then `sleep(…)`: not the same value
            if never_l || never_r { return; }
            let mut idents = idents_of(left);
            idents.extend(idents_of(right));
            let state = state_l || state_r;
            facts.exact.push((comparison_text(left, op, right), idents.clone(), state));
            facts.exact.push((comparison_text(right, flip(op), left), idents, state));
        }
    }
}

/// Add what a `require` constraint establishes (conjunctions only).
fn narrow_constraint(facts: &mut Facts, c: &Constraint) {
    match c {
        // the parser reads `require a > 0 && b < 9` as ONE expression
        // compared to `true`: narrow from the expression itself
        Constraint::Comparison { left, op: CmpOp::Eq, right } if matches!(right.node, Expr::Literal(Literal::Bool(true))) => {
            narrow_expr(facts, &left.node);
        }
        Constraint::Comparison { left, op, right } => learn_comparison(facts, &left.node, *op, &right.node),
        Constraint::And(a, b) => { narrow_constraint(facts, &a.node); narrow_constraint(facts, &b.node); }
        // `require !(n < 0)` establishes `n >= 0`
        Constraint::Not(inner) => match &inner.node {
            Constraint::Comparison { left, op: CmpOp::Eq, right } if matches!(right.node, Expr::Literal(Literal::Bool(true))) => {
                narrow_expr(facts, &Expr::Not(Box::new(left.clone())));
            }
            Constraint::Comparison { left, op, right } => learn_comparison_as(facts, &left.node, negate_cmp(*op), &right.node, true),
            Constraint::Not(back) => narrow_constraint(facts, &back.node),
            _ => {}
        },
        _ => {}
    }
}

/// Add what a boolean expression establishes when it is true.
fn narrow_expr(facts: &mut Facts, e: &Expr) {
    match e {
        Expr::CmpOp { left, op, right } => learn_comparison(facts, &left.node, *op, &right.node),
        Expr::BinaryOp { left, op: BinOp::And, right } => { narrow_expr(facts, &left.node); narrow_expr(facts, &right.node); }
        // `require !(n < 0)` establishes `n >= 0`; `!(a || b)` establishes both negations
        Expr::Not(inner) => match &inner.node {
            Expr::CmpOp { left, op, right } => learn_comparison_as(facts, &left.node, negate_cmp(*op), &right.node, true),
            Expr::BinaryOp { left, op: BinOp::Or, right } => {
                narrow_expr(facts, &Expr::Not(left.clone()));
                narrow_expr(facts, &Expr::Not(right.clone()));
            }
            Expr::Not(back) => narrow_expr(facts, &back.node),
            _ => {}
        },
        _ => {}
    }
}

fn negate_cmp(op: CmpOp) -> CmpOp {
    match op { CmpOp::Lt => CmpOp::Ge, CmpOp::Ge => CmpOp::Lt, CmpOp::Gt => CmpOp::Le, CmpOp::Le => CmpOp::Gt, CmpOp::Eq => CmpOp::Ne, CmpOp::Ne => CmpOp::Eq }
}

fn atom_implied(facts: &Facts, a: &Atom) -> bool {
    match a {
        Atom::Numeric(var, op, text, num) => implied(&facts.bounds, var, *op, text, *num),
        Atom::Exact(text) => facts.exact.iter().any(|(t, _, _)| t == text),
    }
}

/// A guard holds when one of its disjuncts has every atom implied.
fn guard_implied(facts: &Facts, guard: &[Vec<Atom>]) -> bool {
    guard.iter().any(|conj| conj.iter().all(|a| atom_implied(facts, a)))
}

/// Does what is known about the variables imply the guard atom?
fn implied(bounds: &HashMap<String, Bound>, var: &str, op: CmpOp, text: &str, num: Option<f64>) -> bool {
    let Some(b) = bounds.get(var) else { return false };
    match (op, num) {
        (CmpOp::Lt, Some(c)) => b.hi.map_or(false, |(h, i)| h < c || (h == c && !i)),
        (CmpOp::Le, Some(c)) => b.hi.map_or(false, |(h, _)| h <= c),
        (CmpOp::Gt, Some(c)) => b.lo.map_or(false, |(l, i)| l > c || (l == c && !i)),
        (CmpOp::Ge, Some(c)) => b.lo.map_or(false, |(l, _)| l >= c),
        (CmpOp::Eq, Some(c)) => b.eq.as_deref() == Some(text) || (b.lo == Some((c, true)) && b.hi == Some((c, true))),
        (CmpOp::Eq, None) => b.eq.as_deref() == Some(text),
        // a known value differs from c by VALUE, not by text (`-0` and `0`
        // are two texts of one number: `amount == -0.0` proved `amount != 0`)
        (CmpOp::Ne, Some(c)) => b.ne.iter().any(|t| t == text)
            || b.eq.as_ref().map_or(false, |e| match e.parse::<f64>() { Ok(v) => v != c, Err(_) => false })
            || b.hi.map_or(false, |(h, i)| h < c || (h == c && !i))
            || b.lo.map_or(false, |(l, i)| l > c || (l == c && !i)),
        (CmpOp::Ne, None) => b.ne.iter().any(|t| t == text) || b.eq.as_ref().map_or(false, |e| e != text),
        _ => false,
    }
}

/// The guard in disjunctive normal form (`a && b || c`: [[a, b], [c]]);
/// `true` is the empty conjunction (always proven), `false` has no
/// disjunct (never). None when it has a shape this prover does not read.
fn guard_atoms(g: &Expr) -> Option<Vec<Vec<Atom>>> {
    match g {
        Expr::Literal(Literal::Bool(true)) => Some(vec![vec![]]),
        Expr::Literal(Literal::Bool(false)) => Some(vec![]),
        Expr::CmpOp { left, op, right } => Some(vec![vec![match atom(&left.node, *op, &right.node) {
            Some((v, op, t, n)) => Atom::Numeric(v, op, t, n),
            None => Atom::Exact(comparison_text(&left.node, *op, &right.node)),
        }]]),
        Expr::BinaryOp { left, op: BinOp::And, right } => {
            let (a, b) = (guard_atoms(&left.node)?, guard_atoms(&right.node)?);
            let mut out = Vec::new();
            for x in &a { for y in &b { let mut c = x.clone(); c.extend(y.iter().cloned()); out.push(c); } }
            Some(out)
        }
        Expr::BinaryOp { left, op: BinOp::Or, right } => {
            let (mut a, b) = (guard_atoms(&left.node)?, guard_atoms(&right.node)?);
            a.extend(b);
            Some(a)
        }
        // `!(n < 0)` is `n >= 0`
        Expr::Not(inner) => match &inner.node {
            Expr::CmpOp { left, op, right } => guard_atoms(&Expr::CmpOp { left: left.clone(), op: negate_cmp(*op), right: right.clone() }),
            Expr::Not(back) => guard_atoms(&back.node),
            _ => None,
        },
        _ => None,
    }
}

fn expr_calls_transition_to(e: &Expr, to: &str, from: &str) -> bool {
    let mut hit = false;
    super::literals::for_each_in_expr(e, &mut |x| {
        if let Expr::FnCall { name, args } = x {
            if name == "transition" {
                let lit = |e: &Expr| match e {
                    Expr::Literal(Literal::String(s)) => Some(s.clone()),
                    Expr::Ident(n) if n.chars().next().map_or(false, |c| c.is_ascii_uppercase()) => Some(n.clone()),
                    _ => None,
                };
                let (src, tgt) = if args.len() >= 3 { (args.get(1).and_then(|a| lit(&a.node)), args.get(2).and_then(|a| lit(&a.node))) }
                    else { (None, args.get(1).and_then(|a| lit(&a.node))) };
                if tgt.as_deref() == Some(to) && src.as_deref().map_or(true, |s| s == from || from == "*") { hit = true; }
            }
        }
    });
    hit
}

/// The names a statement may rebind or shadow before a transition() nested
/// in it runs: an assignment inside an expression block (`try { amount = 0 -
/// 5 }`, a match arm), a lambda parameter, a match binding, a loop variable.
/// Only the statement's own top-level `let`/`=` used to be forgotten, so a
/// guard narrowed by `require` read as proven through any of these.
fn rebound_within(stmts: &[Spanned<Statement>]) -> HashSet<String> {
    let mut out = HashSet::new();
    super::invariants::collect_binders_stmts(stmts, &mut out);
    super::literals::for_each_stmt_deep(stmts, &mut |x| match x {
        Statement::Let { name, .. } | Statement::Assign { name, .. } => { out.insert(name.clone()); }
        Statement::For { var, .. } => { out.insert(var.clone()); }
        _ => {}
    });
    out
}

fn rebound_within_expr(e: &Expr) -> HashSet<String> {
    let mut out = HashSet::new();
    super::invariants::collect_binders_expr(e, &mut out);
    super::literals::for_each_stmt_in_expr(e, &mut |x| match x {
        Statement::Let { name, .. } | Statement::Assign { name, .. } => { out.insert(name.clone()); }
        Statement::For { var, .. } => { out.insert(var.clone()); }
        _ => {}
    });
    out
}

/// The guard judged at a transition() nested in a statement: with what
/// the statement itself may rebind forgotten.
fn implied_past(facts: &Facts, rebound: &HashSet<String>, guard: &[Vec<Atom>]) -> bool {
    if rebound.is_empty() { return guard_implied(facts, guard); }
    let mut f = facts.clone();
    for n in rebound { f.forget(n); }
    guard_implied(&f, guard)
}

thread_local! {
    /// The names the handler under proof assigns anywhere (for a stored
    /// lambda, called at an unknown later point).
    static ASSIGNED_ANYWHERE: std::cell::RefCell<HashSet<String>> = std::cell::RefCell::new(HashSet::new());
}

/// Walk a handler body with the facts established so far; at every call of
/// transition() to the edge, record whether the guard atoms are implied.
fn walk_guard(stmts: &[Spanned<Statement>], facts: &mut Facts, to: &str, from: &str,
              guard: &[Vec<Atom>], out: &mut Vec<bool>) {
    for (at, st) in stmts.iter().enumerate() {
        // a call hoisted out of a string stands BEFORE the statement that holds
        // the string, yet runs somewhere inside it: what that statement assigns
        // or does may come first (`[try { amount = 0 - 5 }, "{transition(…)}"]`)
        if let (Statement::ExprStmt { .. }, Some(host)) = (&st.node, stmts.get(at + 1)) {
            if host.span.start <= st.span.start && st.span.end <= host.span.end && host.span != st.span {
                super::literals::for_each_stmt_deep(std::slice::from_ref(host), &mut |x| if let Statement::Assign { name, .. } = x { facts.forget(name); });
                super::literals::for_each_expr(std::slice::from_ref(host), &mut |e| super::literals::for_each_stmt_in_expr(e, &mut |x| if let Statement::Assign { name, .. } = x { facts.forget(name); }));
                if stmt_has_effect(host) { facts.forget_state(); }
            }
        }
        // an assignment inside an expression block (`let r = try { amount =
        // 0 - 5 }`) outlives the statement: what follows no longer knows it
        let mut leaked: Vec<&str> = Vec::new();
        if !matches!(st.node, Statement::If { .. } | Statement::While { .. } | Statement::For { .. }) {
            super::literals::for_each_stmt_deep(std::slice::from_ref(st), &mut |x| if let Statement::Assign { name, .. } = x { leaked.push(name); });
            // (a `require`'s constraint is walked by expressions only)
            super::literals::for_each_expr(std::slice::from_ref(st), &mut |e| super::literals::for_each_stmt_in_expr(e, &mut |x| if let Statement::Assign { name, .. } = x { leaked.push(name); }));
        }
        // …and one inside an if / while condition or a for iterator
        // (`if len(try { amount = 0 - 5 }) >= 0 { … }`)
        let head = match &st.node {
            Statement::If { condition, .. } | Statement::While { condition, .. } => Some(&condition.node),
            Statement::For { iter, .. } => Some(&iter.node),
            _ => None,
        };
        if let Some(h) = head {
            for n in rebound_within_expr(h) { facts.forget(&n); }
        }
        // an effect in this very statement (or in the condition that leads
        // into the block) may run before its transition(): `transition(_zero(id),
        // "a", "b")` was judged with what the `require` above had said of state
        let early = match head {
            Some(h) => stmt_has_effect(&Spanned::new(Statement::ExprStmt { expr: Spanned::new(h.clone(), st.span) }, st.span)),
            None => stmt_has_effect(st),
        };
        if early { facts.forget_state(); }
        match &st.node {
            Statement::Require { constraint, .. } => narrow_constraint(facts, &constraint.node),
            Statement::Let { name, value } | Statement::Assign { name, value } => {
                // a lambda stored in a name runs when it is CALLED, later:
                // `let go = x => transition(…)  amount = amount - 10  go(1)`
                // was judged with the facts of its definition
                if matches!(value.node, Expr::Lambda { .. } | Expr::LambdaBlock { .. }) && expr_calls_transition_to(&value.node, to, from) {
                    let mut later = facts.clone();
                    later.forget_state();
                    ASSIGNED_ANYWHERE.with(|a| for n in a.borrow().iter() { later.forget(n); });
                    out.push(implied_past(&later, &rebound_within(std::slice::from_ref(st)), guard));
                } else if expr_calls_transition_to(&value.node, to, from) {
                    out.push(implied_past(facts, &rebound_within(std::slice::from_ref(st)), guard));
                }
                facts.forget(name);
            }
            Statement::Return { value } | Statement::ExprStmt { expr: value } => {
                if expr_calls_transition_to(&value.node, to, from) {
                    out.push(implied_past(facts, &rebound_within(std::slice::from_ref(st)), guard));
                }
            }
            Statement::If { condition, then_body, else_body } => {
                if expr_calls_transition_to(&condition.node, to, from) {
                    out.push(implied_past(facts, &rebound_within_expr(&condition.node), guard));
                }
                let mut then_facts = facts.clone();
                narrow_expr(&mut then_facts, &condition.node);
                // the condition may undo what it just said: `cap > 0 && zero(k) == 0`,
                // `amount > 0 && len(try { amount = 0 - 5 }) >= 0`
                for n in rebound_within_expr(&condition.node) { then_facts.forget(&n); }
                if early { then_facts.forget_state(); }
                walk_guard(then_body, &mut then_facts, to, from, guard, out);
                let mut else_facts = facts.clone();
                walk_guard(else_body, &mut else_facts, to, from, guard, out);
                // facts established inside a branch do not survive it; a
                // variable assigned inside one is unknown after it
                for body in [then_body, else_body] {
                    super::literals::for_each_stmt_deep(body, &mut |x| if let Statement::Assign { name, .. } | Statement::Let { name, .. } = x { facts.forget(name); });
                }
            }
            Statement::While { body, .. } | Statement::For { body, .. } => {
                // a for iterator runs once, before the body
                if let Statement::For { iter, .. } = &st.node {
                    if expr_calls_transition_to(&iter.node, to, from) { out.push(guard_implied(facts, guard)); }
                }
                // the body runs again after its own assignments, and the
                // loop variable is rebound on every pass
                let mut rebound = rebound_within(body);
                if let Statement::For { var, .. } = &st.node { rebound.insert(var.clone()); }
                for n in &rebound { facts.forget(n); }
                if body.iter().any(stmt_has_effect) { facts.forget_state(); }
                // a while condition runs again after each pass
                if let Statement::While { condition, .. } = &st.node {
                    if expr_calls_transition_to(&condition.node, to, from) { out.push(guard_implied(facts, guard)); }
                }
                let mut inner = facts.clone();
                walk_guard(body, &mut inner, to, from, guard, out);
            }
            _ => {
                // a transition() nested anywhere else (a match arm, an emit
                // argument…): counted with the facts known here
                let mut found = false;
                super::literals::for_each_expr(std::slice::from_ref(st), &mut |e| {
                    if !found && matches!(e, Expr::FnCall { name, .. } if name == "transition") && expr_calls_transition_to(e, to, from) {
                        found = true;
                    }
                });
                if found {
                    out.push(implied_past(facts, &rebound_within(std::slice::from_ref(st)), guard));
                }
            }
        }
        for n in leaked { facts.forget(n); }
        // a slot write, a handler call, an emit or a pause: what a
        // `require` said about state no longer holds after it
        let mut moved = false;
        super::literals::for_each_expr(std::slice::from_ref(st), &mut |e| if matches!(e, Expr::FnCall { name, .. } if name == "transition") { moved = true; });
        if stmt_has_effect(st) || moved { facts.forget_state(); }
        // a slot written here is another value from here on, also where a fact
        // read it by its bare name (`require len(tags) > 0  tags.push(x)`)
        let write = |m: &str| matches!(m, "set" | "put" | "delete" | "remove" | "push" | "append");
        let mut written: Vec<String> = Vec::new();
        super::literals::for_each_stmt_deep(std::slice::from_ref(st), &mut |x| match x {
            Statement::MethodCall { target, method, .. } if write(method) => written.push(target.clone()),
            Statement::IndexSet { name, .. } => written.push(name.clone()),
            _ => {}
        });
        super::literals::for_each_expr(std::slice::from_ref(st), &mut |e| if let Expr::MethodCall { target, method, .. } = e {
            if let (Expr::Ident(t), true) = (&target.node, write(method)) { written.push(t.clone()); }
        });
        for w in written { facts.forget(&w); }
    }
}

fn prove_guards(sm: &StateMachineSection, handlers: &[(&OnSection, Span)], findings: &[super::refinement::RefinementFinding], foreign: &HashSet<String>) -> Vec<VerifyCheck> {
    let mut out = Vec::new();
    // handlers that transition to each edge (literal targets), from refinement
    let callers_of = |from: &str, to: &str| -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for f in findings {
            if let super::refinement::RefinementFinding::HandlerEffect { handler, targets, .. } = f {
                if targets.iter().any(|c| c.target == to && c.source.as_deref().map_or(true, |s| s == from || from == "*")) && !v.contains(handler) {
                    v.push(handler.clone());
                }
            }
        }
        v
    };
    for t in &sm.transitions {
        let Some(guard) = &t.node.guard else { continue };
        let (from, to) = (t.node.from.as_str(), t.node.to.as_str());
        let text = crate::ast::render_expr(&guard.node);
        let Some(atoms) = guard_atoms(&guard.node) else {
            out.push(VerifyCheck::Warning(format!(
                "guard `{}` on {} -> {}: runtime-checked — the prover reads comparisons joined by && and ||; this guard has another shape", text, from, to)));
            continue;
        };
        if atoms == vec![Vec::<Atom>::new()] {
            out.push(VerifyCheck::Pass(format!("guard `{}` on {} -> {}: trivially true", text, from, to)));
            continue;
        }
        let callers = callers_of(from, to);
        if callers.is_empty() {
            out.push(VerifyCheck::Warning(format!(
                "guard `{}` on {} -> {}: runtime-checked — no handler of this cell calls transition() to '{}' with a literal target", text, from, to, to)));
            continue;
        }
        let (mut proven, mut open): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
        // a computed target (`transition(id, t)`, `id.transition(t)`) may be
        // this edge: its handler narrows nothing here
        for f in findings {
            if let super::refinement::RefinementFinding::DynamicTarget { handler, .. } = f {
                if !open.contains(handler) { open.push(handler.clone()); }
            }
        }
        for (h, _) in handlers {
            let mut method_form = false;
            super::literals::for_each_expr(&h.body, &mut |e| if matches!(e, Expr::MethodCall { method, .. } if method == "transition") { method_form = true; });
            if method_form && !open.contains(&h.signal_name) { open.push(h.signal_name.clone()); }
        }
        // a guard reading a slot (`cap.get("x")`) reads the MACHINE cell's
        // slot at run time: a caller of another cell (`Force.go`) whose
        // `require` read its own `cap` proved nothing about it
        let mut reads_state = false;
        super::literals::for_each_in_expr(&guard.node, &mut |e| if matches!(e, Expr::MethodCall { .. } | Expr::Index { .. } | Expr::FieldAccess { .. }) { reads_state = true; });
        for name in &callers {
            if open.contains(name) { continue; }
            if reads_state && (name.contains('.') || foreign.contains(name)) { open.push(name.clone()); continue; }
            let Some((on, _)) = handlers.iter().find(|(h, _)| &h.signal_name == name) else { continue };
            // a hole has no body yet: whatever its contract says on entry, the
            // body to come may change the variable before its transition()
            if on.properties.iter().any(|p| p == crate::ast::HOLE) { open.push(name.clone()); continue; }
            let mut facts = Facts::default();
            let mut verdicts: Vec<bool> = Vec::new();
            let mut assigned: HashSet<String> = HashSet::new();
            // an Int parameter reassigned or shadowed anywhere (`amount =
            // sqrt(-1.0)`, `let amount = …`, a lambda / match binding) is
            // no longer known NaN-free: a negated require passes NaN
            let mut rebound: HashSet<String> = HashSet::new();
            super::literals::for_each_stmt_deep(&on.body, &mut |x| match x {
                Statement::Assign { name, .. } | Statement::IndexSet { name, .. } => {
                    assigned.insert(name.clone());
                    rebound.insert(name.split(|c| c == '.' || c == '[').next().unwrap_or(name).to_string());
                }
                Statement::Let { name, .. } => { rebound.insert(name.clone()); }
                Statement::For { var, .. } => { rebound.insert(var.clone()); }
                _ => {}
            });
            super::invariants::collect_binders_stmts(&on.body, &mut rebound);
            facts.nan_free = on.params.iter().filter(|p| matches!(&p.ty.node, TypeExpr::Simple(t) if t == "Int") && !rebound.contains(&p.name)).map(|p| p.name.clone()).collect();
            ASSIGNED_ANYWHERE.with(|a| *a.borrow_mut() = assigned);
            walk_guard(&on.body, &mut facts, to, from, &atoms, &mut verdicts);
            if !verdicts.is_empty() && verdicts.iter().all(|v| *v) { proven.push(name.clone()); } else { open.push(name.clone()); }
        }
        let list = |v: &Vec<String>| v.iter().map(|h| format!("`{}`", h)).collect::<Vec<_>>().join(", ");
        if open.is_empty() {
            out.push(VerifyCheck::Pass(format!("guard `{}` on {} -> {}: proven — every caller narrows it with require before transition() ({})", text, from, to, list(&proven))));
        } else {
            let vars: Vec<String> = {
                let mut v: Vec<String> = atoms.iter().flatten().filter_map(|a| match a { Atom::Numeric(v, ..) => Some(v.clone()), Atom::Exact(_) => None }).collect();
                v.sort(); v.dedup(); v
            };
            let narrows = if vars.is_empty() { "the same comparison".to_string() } else { vars.join(", ") };
            out.push(VerifyCheck::Warning(format!(
                "guard `{}` on {} -> {}: runtime-checked in {} — put `require {} else Tag` before the transition() (no require or if establishes {} there){}",
                text, from, to, list(&open), text, narrows,
                if proven.is_empty() { String::new() } else { format!("; proven in {}", list(&proven)) })));
        }
    }
    out
}
