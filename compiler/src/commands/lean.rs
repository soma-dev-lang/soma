//! Optional kernel replay of the interpreter's dispatch rows and the graphs
//! passed to temporal::check_property. Rust proposes discovery orders, closed
//! sets and rankings. Lean checks the witnesses and lifts each graph theorem
//! to the corresponding claim about successful moves.
mod guards;
use crate::ast::{CellDef, StateMachineSection};
use crate::checker::temporal::{Property, StateMachineGraph, StatePredicate};
pub use guards::Conditional;
use std::collections::{BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

const THEORY: &str = include_str!("../../lean/Temporal.lean");
pub const SCOPE: &str = "Lean checks top-level dispatch, reachability and single-machine temporal clauses. The status model handles interleaved ids and rollback of sequential batches. Guards use supplied Int, Bool, String, Unit and map values plus the move's id, source and destination. Conditional precedence assumes the premise only on committed moves selecting the excluded guards. Progress requires successful moves until a terminal state. External guards, handler code, storage backends, deadlock classification, cross-machine rules and data invariants remain outside this proof.";

/// Source text is escaped in comments. Names and strings in Lean terms
/// use UTF-8 bytes, so source text never becomes Lean code.
#[derive(Default)]
pub struct Certificate {
    body: String,
    pub machines: usize,
    transitions: usize,
    pub modeled: usize,
    pub external: Vec<String>,
    pub properties: Vec<String>,
    errors: Vec<String>,
}

struct Graph {
    names: Vec<String>,
    rows: Vec<Vec<usize>>,
    root: usize,
}

impl Graph {
    fn new(g: &StateMachineGraph) -> Self {
        let mut names: Vec<_> = g.states.iter().cloned().collect();
        names.sort();
        let id = |s: &String| names.binary_search(s).unwrap();
        let root = id(&g.initial);
        let rows = names
            .iter()
            .map(|s| {
                let mut row: Vec<_> = g.adj[s].iter().map(|(target, _)| id(target)).collect();
                row.sort_unstable();
                row.dedup();
                row
            })
            .collect();
        Self { names, rows, root }
    }

    /// Keep three independent views. The parser supplies the unexpanded
    /// declarations, the interpreter supplies ordered candidate rows and
    /// the temporal checker supplies the unordered adjacency graph.
    fn dispatch(&self, sm: &StateMachineSection) -> Result<String, String> {
        let mut declared = BTreeSet::from([sm.initial.as_str()]);
        for item in &sm.transitions {
            let t = &item.node;
            if t.from != "*" {
                declared.insert(t.from.as_str());
            }
            declared.insert(t.to.as_str());
        }
        if self.names[self.root] != sm.initial
            || !declared
                .into_iter()
                .eq(self.names.iter().map(String::as_str))
        {
            return Err(
                "graph and declaration disagree on the initial state or state names".into(),
            );
        }
        let id = |s: &String| {
            self.names
                .binary_search(s)
                .map_err(|_| format!("undeclared state {s:?} in a transition"))
        };
        let mut rules = Vec::new();
        for item in &sm.transitions {
            let t = &item.node;
            let source = if t.from == "*" {
                "none".into()
            } else {
                format!("some {}", id(&t.from)?)
            };
            let except = t.except.iter().map(id).collect::<Result<Vec<_>, _>>()?;
            rules.push(format!("⟨{source}, {}, {except:?}⟩", id(&t.to)?));
        }
        let candidates = |state: &str| {
            sm.outgoing(state)
                .map(|(index, edge)| Ok((id(&edge.to)?, index)))
                .collect::<Result<Vec<_>, String>>()
        };
        let rows = self
            .names
            .iter()
            .map(|s| candidates(s))
            .collect::<Result<Vec<_>, _>>()?;
        // "*" is outside the numbered state table. Query the actual iterator
        // on this input too, so treating the wildcard as a literal fails replay.
        let star = candidates("*")?;
        Ok(format!(
            r#"def declarations : List Rule := [{}]
def dispatch : Dispatch := {rows:?}
def literalStar : Row := {star:?}
theorem literalStarRejected : literalStar = [] := by decide +kernel
theorem correspondence : Agreement graph declarations dispatch :=
  dispatch_sound graph declarations dispatch (by decide +kernel)
theorem runtimePaths {{start : Nat}} {{skip : List Nat}} {{s : Nat}} :
    Execution dispatch start skip s → Path graph start skip s :=
  execution_sound correspondence"#,
            rules.join(", ")
        ))
    }

    /// Reverse discovery order also witnesses a closed set for paths
    /// avoiding a list of required states.
    fn discover(&self, root: usize, skip: &[usize]) -> Vec<usize> {
        let mut seen = vec![false; self.rows.len()];
        for &s in skip {
            seen[s] = true;
        }
        let mut queue = VecDeque::from([root]);
        let mut order = Vec::new();
        while let Some(s) = queue.pop_front() {
            if std::mem::replace(&mut seen[s], true) {
                continue;
            }
            order.push(s);
            queue.extend(&self.rows[s]);
        }
        order.reverse();
        order
    }

    /// Backward fixed point. A non-goal is admitted only once all its
    /// successors are admitted. A dead end is never admitted by accident.
    fn ranks(&self, goal: &[usize]) -> Vec<usize> {
        let mut order = goal.to_vec();
        let mut done = vec![false; self.rows.len()];
        for &s in goal {
            done[s] = true;
        }
        loop {
            let before = order.len();
            for (s, row) in self.rows.iter().enumerate() {
                if !done[s] && !row.is_empty() && row.iter().all(|&t| done[t]) {
                    done[s] = true;
                    order.push(s);
                }
            }
            if before == order.len() {
                break;
            }
        }
        order.reverse();
        order
    }

    fn claim(&self, p: &Property, index: usize) -> Result<Option<String>, String> {
        use Property::*;
        use StatePredicate::*;
        // The CLI applies each manifest clause to every targeted machine.
        // A clause entirely about another machine doesn't belong here.
        let (kind, states): (&str, Vec<&String>) = match p {
            DeadlockFree => return Ok(None),
            Always(InSet(xs)) => ("always", xs.iter().collect()),
            Never(InState(x)) => ("never", vec![x]),
            Eventually(InSet(xs)) => ("eventually", xs.iter().collect()),
            After(t, InSet(xs)) => ("after eventually", std::iter::once(t).chain(xs).collect()),
            AfterNever(t, x) => ("after never", vec![t, x]),
            Requires(t, xs) => ("requires", std::iter::once(t).chain(xs).collect()),
            _ => return Err(format!("unsupported temporal property {p:?}")),
        };
        let ids: Vec<_> = states
            .iter()
            .filter_map(|s| self.names.binary_search(s).ok())
            .collect();
        if ids.is_empty() && !states.is_empty() {
            return Ok(None);
        }
        if ids.len() != states.len() || ids.is_empty() {
            return Err(format!("cannot certify {kind} {states:?} on one machine"));
        }
        let root = self.root;
        let name = format!("property{index}");
        let (statement, proof, runtime, transfer, committed) = match p {
            Always(_) => (
                format!("∀ s, Reach graph {root} s → s ∈ ({ids:?} : List Nat)"),
                format!("alwaysIn graph {root} {ids:?} (by decide +kernel)"),
                format!("∀ s, Execution dispatch {root} [] s → s ∈ ({ids:?} : List Nat)"),
                format!("fun s trace => {name} s (runtimePaths trace)"),
                format!("(batches : List Batch) (id : Key) :\n    machine.status batches id ∈ ({ids:?} : List Nat) :=\n  runtimeProperty{index} _ (machine.executed batches id)"),
            ),
            Never(_) | Requires(..) => {
                let target = ids[0];
                let via = &ids[1..];
                let inv = self.discover(root, via);
                (
                    format!("¬ Path graph {root} {via:?} {target}"),
                    format!("excluded graph {root} {target} {via:?} {inv:?} (by decide +kernel) (by decide +kernel)"),
                    format!("¬ Execution dispatch {root} {via:?} {target}"),
                    format!("fun trace => {name} (runtimePaths trace)"),
                    if via.is_empty() {
                        format!("(batches : List Batch) (id : Key) : machine.status batches id ≠ {target} :=\n  fun eq => runtimeProperty{index} (eq ▸ machine.executed batches id)")
                    } else {
                        format!("(batches : List Batch) (id : Key) (atTarget : machine.status batches id = {target}) :\n    machine.visited {via:?} (machine.history batches id) = true :=\n  machine.required runtimeProperty{index} batches id atTarget")
                    },
                )
            }
            AfterNever(..) => {
                let (trigger, banned) = (ids[0], ids[1]);
                let inv = self.discover(trigger, &[]);
                (
                    format!("∀ s, Reach graph {trigger} s → {banned} ∉ next graph s"),
                    format!("afterNever graph {trigger} {banned} {inv:?} (by decide +kernel) (by decide +kernel)"),
                    format!("∀ s, Execution dispatch {trigger} [] s → ∀ expected allow, accepts dispatch s {banned} expected allow ≠ true"),
                    format!("fun s trace _ _ ok => {name} s (runtimePaths trace) (step_sound correspondence ok).2"),
                    format!("{{batches : List Batch}} {{id : Key}} {{c : Call}} {{later h : List Call}}\n    (cut : machine.history batches id = later ++ (c :: h)) (hit : machine.visited [{trigger}] h = true) :\n    c.target ≠ {banned} := machine.afterNever runtimeProperty{index} cut hit"),
                )
            }
            Eventually(_) | After(..) => {
                let (start, goal) = if matches!(p, After(..)) {
                    (ids[0], &ids[1..])
                } else {
                    (root, ids.as_slice())
                };
                let order = self.ranks(goal);
                (
                    format!("Eventually graph {start} {goal:?}"),
                    format!("inevitable graph {start} {goal:?} {order:?} (by decide +kernel) (by decide +kernel)"),
                    format!("∀ r, Progressing dispatch r → r 0 = {start} → ∃ i, r i ∈ ({goal:?} : List Nat)"),
                    format!("fun r moves => {name} r (progress_sound correspondence moves)"),
                    String::new(),
                )
            }
            _ => unreachable!(),
        };
        let mut claim = format!(
            "theorem {name} : {statement} :=\n  {proof}\ntheorem runtimeProperty{index} : {runtime} :=\n  {transfer}"
        );
        if !committed.is_empty() {
            write!(claim, "\ntheorem committedProperty{index} {committed}").unwrap();
        }
        Ok(Some(claim))
    }
}

impl Certificate {
    pub fn report(
        &self,
        skipped: bool,
        error: Option<&str>,
        export: Option<&Path>,
    ) -> serde_json::Value {
        let status = if skipped {
            "skipped"
        } else if error.is_some() {
            "failed"
        } else {
            "checked"
        };
        serde_json::json!({
            "status": status, "scope": SCOPE,
            "machines": self.machines, "transition_declarations": self.transitions,
            "guards": { "modeled": self.modeled, "external": self.external },
            "properties": self.properties, "error": error,
            "artifact": export.filter(|_| status == "checked"),
        })
    }

    pub fn add(
        &mut self,
        cell: &CellDef,
        sm: &StateMachineSection,
        machine: &StateMachineGraph,
        props: &[Property],
        conditional: Vec<Conditional<'_>>,
    ) {
        let g = Graph::new(machine);
        let label = format!("{}.{}", cell.name, sm.name);
        self.machines += 1;
        self.transitions += sm.transitions.len();
        let n = self.machines;
        let root = g.root;
        let order = g.discover(root, &[]);
        let out = &mut self.body;
        writeln!(out, "\nnamespace Machine{n}\n-- {}", label.escape_default()).unwrap();
        for (i, name) in g.names.iter().enumerate() {
            writeln!(out, "-- {i} = {}", name.escape_default()).unwrap();
        }
        writeln!(out, "def graph : Graph := {:?}", g.rows).unwrap();
        match g.dispatch(sm) {
            Ok(proof) => writeln!(out, "{proof}").unwrap(),
            Err(error) => self.errors.push(format!("{label}: {error}")),
        }
        writeln!(out, "theorem reachable : ∀ s, Reach graph {root} s ↔ s < graph.length :=\n  exactReach graph {root} {order:?} (by decide +kernel) (by decide +kernel) (by decide +kernel)").unwrap();
        if let Err(e) = self.guards(&label, cell, sm, &g, conditional) {
            self.errors.push(format!("{label}: {e}"));
        }
        // Manifest tables are hash maps. Keep the replay byte-stable.
        let mut clauses: Vec<_> = props
            .iter()
            .map(|p| (format!("{label}: {p:?}"), p))
            .collect();
        clauses.sort_by(|a, b| a.0.cmp(&b.0));
        let mut index = 1;
        for (name, p) in clauses {
            match g.claim(p, index) {
                Ok(Some(claim)) => {
                    writeln!(self.body, "-- {}\n{claim}", name.escape_default()).unwrap();
                    self.properties.push(name);
                    index += 1;
                }
                Ok(None) => {}
                Err(e) => self.errors.push(format!("{label}: {e}")),
            }
        }
        writeln!(self.body, "end Machine{n}").unwrap();
    }

    fn source(&self) -> String {
        format!("{THEORY}\nopen Soma\nset_option maxRecDepth 8192\nset_option maxHeartbeats 4000000\n{}\n#check Machine{}.reachable\n", self.body, self.machines)
    }

    pub fn check(&self, export: Option<&Path>) -> Result<(), String> {
        if self.machines == 0 {
            return Err("no top-level state machine to certify".into());
        }
        if !self.errors.is_empty() {
            return Err(self.errors.join("\n"));
        }
        let source = self.source();
        let lean = std::env::var_os("SOMA_LEAN").unwrap_or_else(|| "lean".into());
        let mut child = Command::new(&lean)
            .args(["-DwarningAsError=true", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                format!(
                    "cannot start {lean:?}: {e}. Install Lean 4 or set SOMA_LEAN to its executable"
                )
            })?;
        // A large certificate and diagnostics can both exceed pipe capacity.
        // While Lean is reading, drain stdout and stderr independently.
        let mut input = child.stdin.take().unwrap();
        let bytes = source.as_bytes();
        let (result, sent) = std::thread::scope(|scope| {
            let sender = scope.spawn(move || input.write_all(bytes));
            (child.wait_with_output(), sender.join().unwrap())
        });
        let result = result.map_err(|e| format!("waiting for Lean: {e}"))?;
        let stdout = String::from_utf8_lossy(&result.stdout);
        let checked = format!("Machine{}.reachable ", self.machines);
        if !result.status.success() || !stdout.lines().any(|line| line.starts_with(&checked)) {
            let diagnostic = format!("{}{}", stdout, String::from_utf8_lossy(&result.stderr));
            return Err(format!(
                "certificate not confirmed by Lean ({}): {}",
                result.status,
                diagnostic.trim()
            ));
        }
        sent.map_err(|e| format!("sending proof to Lean: {e}"))?;
        if let Some(path) = export {
            let mut file = std::fs::File::create_new(path).map_err(|e| {
                format!("cannot create {}: {e} (choose a new path)", path.display())
            })?;
            file.write_all(source.as_bytes())
                .map_err(|e| format!("writing {}: {e}", path.display()))?;
        }
        Ok(())
    }
}
