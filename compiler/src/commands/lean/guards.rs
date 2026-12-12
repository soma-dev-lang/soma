//! Encode guard expressions by declaration index. The ordinary verifier proposes
//! edges to remove under an assumption. Lean checks every removal and checks
//! the precedence invariant over the surviving candidates.
use super::{Certificate, Graph};
use crate::ast::{BinOp, CellDef, CmpOp, Expr, Literal, StateMachineSection};
use crate::checker::{frame, product};
use crate::interpreter::soma_int::SomaInt;
use std::collections::HashSet;
use std::fmt::Write as _;

pub struct Conditional<'a> {
    pub target: &'a str,
    pub text: &'a str,
    pub assumption: Expr,
    pub requirements: Vec<Vec<String>>,
}

fn term(expr: &Expr, slots: &HashSet<String>) -> Result<String, &'static str> {
    let encode = |e| term(e, slots);
    Ok(match expr {
        Expr::Ident(name) => format!("(.var {:?})", name.as_bytes()),
        Expr::Literal(lit) => {
            let value = match lit {
                Literal::Bool(b) => format!(".flag {b}"),
                Literal::Unit => ".unit".into(),
                Literal::Int(n) => format!(".num ({n})"),
                Literal::BigInt(s) => {
                    let n = s.parse::<rug::Integer>().map_err(|_| "invalid integer")?;
                    format!(".num ({n})")
                }
                Literal::Duration(d) => format!(".num ({})", d.ms),
                Literal::String(s) if !s.contains('{') => format!(".text {:?}", s.as_bytes()),
                Literal::String(_) => return Err("interpolated string"),
                _ => return Err("floating-point literal"),
            };
            format!("(.lit ({value}))")
        }
        Expr::Not(x) => format!("(.neg {})", encode(&x.node)?),
        Expr::FieldAccess { target, field } => {
            // A bare slot's dot access invokes a storage method. Some field
            // names also resolve to computed properties on maps and strings.
            if matches!(&target.node, Expr::Ident(n) if slots.contains(n)) {
                return Err("memory slot access");
            }
            if matches!(
                field.as_str(),
                "keys" | "values" | "length" | "len" | "size"
            ) {
                return Err("collection property");
            }
            format!("(.field {} {:?})", encode(&target.node)?, field.as_bytes())
        }
        Expr::FnCall { name, args } if name == "_coalesce" && args.len() == 2 => {
            format!(
                "(.coalesce {} {})",
                encode(&args[0].node)?,
                encode(&args[1].node)?
            )
        }
        Expr::IfExpr {
            condition,
            then_body,
            then_result,
            else_body,
            else_result,
        } if then_body.is_empty() && else_body.is_empty() => {
            format!(
                "(.branch {} {} {})",
                encode(&condition.node)?,
                encode(&then_result.node)?,
                encode(&else_result.node)?
            )
        }
        Expr::BinaryOp { left, op, right } => {
            let op = match op {
                BinOp::And => "both",
                BinOp::Or => "either",
                BinOp::Add => "add",
                BinOp::Sub => "sub",
                BinOp::Mul => {
                    return Ok(format!(
                        "(.mul {} {} {})",
                        SomaInt::MAX_BITS,
                        encode(&left.node)?,
                        encode(&right.node)?
                    ))
                }
                BinOp::Mod => "rem",
                BinOp::Div => return Err("division can return a floating-point value"),
            };
            format!("(.{op} {} {})", encode(&left.node)?, encode(&right.node)?)
        }
        Expr::CmpOp { left, op, right } => {
            let op = match op {
                CmpOp::Lt => "lt",
                CmpOp::Le => "le",
                CmpOp::Gt => "gt",
                CmpOp::Ge => "ge",
                CmpOp::Eq => "eq",
                CmpOp::Ne => "ne",
            };
            format!(
                "(.cmp .{op} {} {})",
                encode(&left.node)?,
                encode(&right.node)?
            )
        }
        _ => return Err("unsupported guard expression"),
    })
}

impl Certificate {
    pub(super) fn guards(
        &mut self,
        label: &str,
        cell: &CellDef,
        sm: &StateMachineSection,
        g: &Graph,
        mut clauses: Vec<Conditional<'_>>,
    ) -> Result<(), String> {
        let slots = frame::slots_of(cell);
        let mut table = Vec::new();
        let mut tests = Vec::new();
        for (i, item) in sm.transitions.iter().enumerate() {
            let t = &item.node;
            let Some(guard) = &t.guard else {
                table.push(".free".to_string());
                continue;
            };
            match term(&guard.node, &slots) {
                Ok(term) => {
                    self.modeled += 1;
                    table.push(format!(".test test{i}"));
                    tests.push((i, term, &guard.node));
                }
                Err(reason) => {
                    self.external
                        .push(format!("{label} #{i} {} -> {} ({reason})", t.from, t.to));
                    table.push(".external".into());
                }
            }
        }
        clauses.sort_by_key(|c| c.target);
        let state_names: Vec<_> = g.names.iter().map(|name| name.as_bytes()).collect();
        let root = g.root;
        let out = &mut self.body;
        for (i, term, expr) in &tests {
            writeln!(
                out,
                "-- guard {i} = {}\ndef test{i} : Term := {term}",
                crate::ast::render_expr(expr).escape_default()
            )
            .unwrap();
        }
        writeln!(out, "def guards : List Guard := [{}]", table.join(", ")).unwrap();
        writeln!(out, "def stateNames : List (List Nat) := {state_names:?}").unwrap();
        writeln!(
            out,
            r#"def scope := transitionBindings stateNames
def machine : Machine := ⟨{root}, dispatch, guards, stateNames⟩
theorem guardCount : guards.length = declarations.length := by decide +kernel
theorem stateTable : stateNames.length = graph.length ∧ stateNames.Nodup := by decide +kernel
theorem committedReachable (batches : List Batch) (id : Key) :
    Reach graph {root} (machine.status batches id) := runtimePaths (machine.executed batches id)
theorem guardedPaths {{premise relevant start skip s}}
    (trace : GuardedTrace dispatch guards scope premise relevant start skip s) :
    Path graph start skip s := runtimePaths (forget_guards trace)"#
        )
        .unwrap();
        for (i, _, _) in &tests {
            writeln!(
                out,
                r#"theorem guard{i} {{s t expected frame other}}
    (chosen : selectEdge dispatch s t = some (t, {i}))
    (ok : accepts dispatch s t expected (allow guards (scope s t frame) other) = true) :
    Holds (scope s t frame) test{i} :=
  selected_guard chosen rfl ok"#
            )
            .unwrap();
            // Only a unique winning declaration can characterize a state.
            // Lean rechecks every source, including wildcard candidates.
            let target = &sm.transitions[*i].node.to;
            if target != &sm.initial
                && g.names.iter().all(|s| {
                    sm.outgoing(s)
                        .find(|(_, edge)| &edge.to == target)
                        .is_none_or(|(j, _)| j == *i)
                })
            {
                let t = g
                    .names
                    .binary_search(target)
                    .map_err(|_| format!("undeclared guarded target {target:?}"))?;
                writeln!(
                    out,
                    r#"theorem soleEntry{i} : soleEntry dispatch {t} {i} = true := by decide +kernel
theorem arrival{i} (batches : List Batch) (id : Key)
    (atTarget : machine.status batches id = {t}) :
    ∃ (s : Nat) (c : Call), (machine.history batches id).head? = some c ∧
      c.frame.id = id ∧ c.target = {t} ∧ machine.Took (machine.history batches id) s c {i} ∧
      Holds (scope s {t} c.frame) test{i} :=
  machine.arrival (by decide +kernel) soleEntry{i} rfl batches id atTarget
theorem visit{i} (batches : List Batch) (id : Key)
    (hit : machine.visited [{t}] (machine.history batches id) = true) :
    ∃ (s : Nat) (c : Call), c.frame.id = id ∧ c.target = {t} ∧
      machine.Took (machine.history batches id) s c {i} ∧ Holds (scope s {t} c.frame) test{i} :=
  machine.guardedVisit (by decide +kernel) soleEntry{i} rfl (machine.projection batches id).2 hit"#
                )
                .unwrap();
            }
        }
        for (j, clause) in clauses.iter().enumerate() {
            let term = term(&clause.assumption, &slots)?;
            let n = j + 1;
            let values = product::integer_witness(&clause.assumption)
                .ok_or_else(|| format!("no integer witness for assumption {:?}", clause.text))?;
            for name in ["_id", "_from", "_to"] {
                if values.contains_key(name) {
                    return Err(format!("no integer witness for assumption {:?}: {name} is a string supplied by the transition", clause.text));
                }
            }
            let mut witness: Vec<_> = values
                .iter()
                .map(|(name, &n)| (name.as_bytes(), n))
                .collect();
            witness.sort_unstable();
            // An unsupported guard stays in the graph even if the Rust
            // checker could rule it out from one of its conjuncts.
            let blocked: Vec<_> = tests
                .iter()
                .filter(|(_, _, e)| !product::guard_may_hold(e, &clause.assumption))
                .map(|(i, _, _)| *i)
                .collect();
            writeln!(
                out,
                r#"def assumption{n} : Term := {term}
theorem feasible{n} (s t : Nat) (id : List Nat) :
    ∃ frame, frame.id = id ∧ Holds (scope s t frame) assumption{n} := by
  refine ⟨{{id, locals := fun name =>
    (({witness:?} : List (List Nat × Int)).lookup name).map GuardValue.num}}, rfl, ?_⟩
  rfl
theorem impossible{n} : Impossible guards assumption{n} {blocked:?} := by"#
            )
            .unwrap();
            if blocked.is_empty() {
                writeln!(out, "  simp [Impossible]").unwrap();
            } else {
                let cases = vec!["rfl"; blocked.len()].join(" | ");
                writeln!(
                    out,
                    r#"  intro i hi env other premise permitted
  simp only [List.mem_cons, List.not_mem_nil, or_false] at hi
  rcases hi with {cases}
  all_goals
    have ha := necessary premise
    have hb := allowed_constraints permitted
    simp [guards, {definitions}, assumption{n}, constraints, compareInt] at ha hb
    omega"#,
                    definitions = blocked
                        .iter()
                        .map(|i| format!("test{i}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
                .unwrap();
            }
            let id = |s: &str| {
                g.names
                    .binary_search_by(|v| v.as_str().cmp(s))
                    .map_err(|_| format!("unknown state {s:?} in conditional precedence"))
            };
            // Retain every original index. Removing declarations from the
            // AST can otherwise renumber states or change wildcard expansion.
            let rows = g
                .names
                .iter()
                .map(|s| {
                    sm.outgoing(s)
                        .filter(|(i, _)| !blocked.contains(i))
                        .map(|(_, t)| id(&t.to))
                        .collect::<Result<Vec<_>, _>>()
                })
                .collect::<Result<Vec<_>, _>>()?;
            let reduced = Graph {
                names: g.names.clone(),
                rows,
                root,
            };
            let target = id(clause.target)?;
            for (k, required) in clause.requirements.iter().enumerate() {
                let via = required
                    .iter()
                    .map(|s| id(s))
                    .collect::<Result<Vec<_>, _>>()?;
                let inv = reduced.discover(root, &via);
                let name = format!(
                    "{label}: {} requires {required:?} assuming {}",
                    clause.target, clause.text
                );
                if inv.contains(&target) {
                    return Err(format!(
                        "cannot prove {name} with external guards left enabled"
                    ));
                }
                let suffix = format!("{n}_{}", k + 1);
                writeln!(
                    out,
                    r#"-- {}
theorem conditional{suffix} : ¬ GuardedTrace dispatch guards scope assumption{n} {blocked:?} {root} {via:?} {target} :=
  fun trace => excluded (remaining dispatch {blocked:?}) {root} {target} {via:?} {inv:?}
    (by decide +kernel) (by decide +kernel) (remaining_sound impossible{n} trace)
theorem committedConditional{suffix} (batches : List Batch) (id : Key)
    (ok : machine.respects assumption{n} {blocked:?} (machine.history batches id) = true)
    (atTarget : machine.status batches id = {target}) :
    machine.visited {via:?} (machine.history batches id) = true :=
  machine.conditional conditional{suffix} batches id ok atTarget
theorem bypass{suffix} (batches : List Batch) (id : Key)
    (atTarget : machine.status batches id = {target})
    (miss : machine.visited {via:?} (machine.history batches id) = false) :
    machine.Bypass (machine.history batches id) id assumption{n} {blocked:?} := by
  apply machine.bypass (machine.projection batches id).2
  intro ok
  have hit := committedConditional{suffix} batches id ok atTarget
  simp [miss] at hit"#,
                    name.escape_default()
                )
                .unwrap();
                self.properties.push(name);
            }
        }
        Ok(())
    }
}
