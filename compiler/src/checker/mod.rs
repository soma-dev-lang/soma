mod properties;
mod signals;
pub mod verify;
pub mod bodies;
pub mod desugar;
pub mod temporal;
pub mod native;
pub mod refinement;
pub mod budget;
pub mod isolation;
pub mod termination;
pub mod composition;
pub mod sum_types;
pub mod determinism;
pub mod capabilities;
pub mod cost;
pub mod effects;
pub mod frame;
pub mod fidelity;
pub mod flesh;
pub mod conform;
pub mod lock;
pub mod protocol;
pub mod names;
pub mod literals;
pub mod interpolation_check;
pub mod invariants;
pub mod dispatch;
pub mod dead_code;
pub mod guards;
pub mod habits;
pub mod law;
pub mod modules;
pub mod cascade;
pub mod routes;
pub mod cross_machine;
pub mod runtime_section;
pub mod codes;
pub mod types;
pub mod taint;
pub mod contracts;
pub mod waits;
pub mod product;
pub mod nominal;
pub mod witness;

pub use properties::PropertyChecker;
pub use signals::SignalChecker;

use crate::ast::*;
use crate::registry::Registry;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum CheckError {
    #[error("contradictory memory properties on '{slot}': {a} and {b} cannot coexist")]
    PropertyContradiction {
        slot: String,
        a: String,
        b: String,
        span: Span,
    },

    #[error("invalid property combination on '{slot}': {reason}")]
    InvalidPropertyCombination {
        slot: String,
        reason: String,
        span: Span,
    },

    #[error("unmatched await: cell '{cell}' awaits signal '{signal}' but no sibling emits it")]
    UnmatchedAwait {
        cell: String,
        signal: String,
        span: Span,
    },

    #[error("unmatched handler: cell '{cell}' handles signal '{signal}' but no sibling emits it")]
    UnmatchedHandler {
        cell: String,
        signal: String,
        span: Span,
    },

    #[error("signal type mismatch: signal '{signal}' has incompatible parameter types between emitter and handler")]
    SignalTypeMismatch {
        signal: String,
        span: Span,
    },

    #[error("duplicate cell name '{name}' in same scope")]
    DuplicateCellName {
        name: String,
        span: Span,
    },

    #[error("duplicate memory slot '{name}' in cell '{cell}'")]
    DuplicateSlot {
        cell: String,
        name: String,
        span: Span,
    },

    #[error("duplicate signal '{name}' in cell '{cell}'")]
    DuplicateSignal {
        cell: String,
        name: String,
        span: Span,
    },

    #[error("face contract: signal '{signal}' declared in cell '{cell}' has no handler")]
    MissingHandler {
        cell: String,
        signal: String,
        span: Span,
    },

    #[error("face contract: signal '{signal}' in cell '{cell}' declares {expected} params, handler has {actual}")]
    ParamCountMismatch {
        cell: String,
        signal: String,
        expected: usize,
        actual: usize,
        span: Span,
    },

    #[error("checker '{checker}' failed: {reason}")]
    CustomCheckerFailed {
        checker: String,
        reason: String,
        span: Span,
    },

    #[error("scale: shard '{slot}' is not a declared memory slot in cell '{cell}'")]
    ScaleShardNotFound {
        cell: String,
        slot: String,
        span: Span,
    },

    #[error("{message}")]
    SumTypeIssue {
        message: String,
        span: Span,
    },

    /// V1.6: a `[deterministic]` handler made a call that breaks determinism.
    #[error("{message}")]
    DeterminismViolation {
        message: String,
        span: Span,
    },

    /// V1.6: a `think(..., map("requires", [...]))` asks for a capability
    /// not declared by the configured model.
    #[error("{message}")]
    ModelCapabilityMissing {
        message: String,
        span: Span,
    },

    /// V1.6: cost-budget proof obligation failed.
    #[error("{message}")]
    CostExceeded {
        message: String,
        span: Span,
    },

    #[error("scale: shard '{slot}' uses [{prop}] but scale declares consistency: {consistency} — contradictory")]
    ScaleConsistencyMismatch {
        slot: String,
        prop: String,
        consistency: String,
        span: Span,
    },

    #[error("structural promise violated in cell '{cell}': promise '{promise}' is not satisfied")]
    PromiseViolation {
        cell: String,
        promise: String,
        span: Span,
    },

    /// Memory-budget proof failure: the cell's statically computed bound
    /// exceeds the declared `scale { memory: ... }` budget.
    #[error("budget exceeded in cell '{cell}': proven peak {proven} > declared budget {budget}")]
    BudgetExceeded {
        cell: String,
        proven: String,
        budget: String,
        breakdown: String,
        span: Span,
    },

    /// V1.7: a string literal interpolates an identifier that is
    /// provably unknown at that point in the handler.
    #[error("{message}")]
    InterpolationUndefined {
        message: String,
        span: Span,
    },
    /// A static error whose message already names its fix (the part
    /// after " — "); `kind` is the stable machine-readable class.
    #[error("{message}")]
    Static {
        kind: &'static str,
        message: String,
        span: Span,
    },

    /// V1.7: static dispatch resolution failed — undefined function or
    /// ambiguous cross-cell call.
    #[error("{message}")]
    DispatchIssue {
        message: String,
        span: Span,
    },

    /// V1.8: a memory invariant expression is itself invalid (unknown
    /// name, non-builtin call) — it would fail at every runtime check.
    #[error("{message}")]
    InvariantIssue {
        message: String,
        span: Span,
    },

    /// A habit from another language the runtime would reject.
    #[error("{message}")]
    Habit {
        message: String,
        span: Span,
    },

    /// A transition guard reads a name its calling handler never binds.
    #[error("{message}")]
    GuardScope {
        message: String,
        span: Span,
    },

    /// A statement that can never run and changes the result — e.g. the
    /// second half of `return "a" "b"`.
    #[error("{message}")]
    DeadCode {
        message: String,
        span: Span,
    },
}

#[derive(Debug)]
pub enum CheckWarning {
    UnhandledSignal {
        cell: String,
        signal: String,
        span: Span,
    },
    PropertyImplication {
        slot: String,
        flag: String,
        implied: String,
        span: Span,
    },
    UnknownProperty {
        slot: String,
        property: String,
        /// the known property it is one or two letters away from, when there
        /// is one: `[persistant]` silently kept nothing across a restart
        near: Option<String>,
        span: Span,
    },
    /// `implies [persistant]` inside a `cell property`: the name resolves to
    /// nothing, so the implication (or the contradiction it was meant to
    /// forbid) never applies
    UnknownPropertyRef {
        property: String,
        in_property: String,
        rule: &'static str,
        near: Option<String>,
        span: Span,
    },
    UnverifiablePromise {
        cell: String,
        promise: String,
        span: Span,
    },
    AwaitWithoutHandler {
        cell: String,
        signal: String,
        span: Span,
    },
    ScaleEventualConsistency {
        cell: String,
        slot: String,
        span: Span,
    },
    AgentMissingStateMachine {
        cell: String,
        span: Span,
    },
    /// Memory-budget proof obligation: the cell DOES have a declared
    /// `scale { memory: ... }` budget but the static analyser cannot
    /// produce a closed-form bound because some handler calls a builtin
    /// classified as unbounded (think, from_json, http_get, …). The
    /// declared budget is left as an advisory rather than a proof.
    BudgetAdvisory {
        cell: String,
        budget: String,
        bounded_portion: String,
        unbounded_reasons: Vec<String>,
    },
    /// Memory-budget proof success: the cell's statically computed
    /// bound fits within the declared budget. Emitted as an info-level
    /// note so the user can see the proven number.
    BudgetOk {
        cell: String,
        proven: String,
        budget: String,
        breakdown: String,
    },
    /// V1.6: a cost axis (tokens/latency/usd) is advisory because of
    /// an unbounded think() or unknown model.
    CostAdvisory {
        message: String,
        span: Span,
    },
    /// V1.6: a cost axis was proven within budget.
    CostProven {
        message: String,
        span: Span,
    },
    /// V1.7: a call resolves to the caller's own handler while another
    /// cell defines a handler with the same name — the silent-shadowing
    /// trap.
    DispatchShadow {
        message: String,
        span: Span,
    },
    /// A [native] handler whose result depends on the backend.
    NativeSemantics {
        message: String,
        span: Span,
    },
    /// 3.0: a type the next edition refuses (checker/types.rs).
    TypeAdvisory {
        message: String,
        span: Span,
    },
    /// A skeleton that says more, or less, than the program does: a frame
    /// wider than its body, an edge or a slot no frame touches.
    FrameWarning {
        message: String,
        span: Span,
    },
    /// The law (RFC 0002): a rule that is served but has no test.
    LawWarning {
        message: String,
        span: Span,
    },
    /// A habit from another language that silently does the wrong thing.
    HabitWarning {
        message: String,
        span: Span,
    },
    /// Statements after return/break/continue in the same block.
    Unreachable {
        message: String,
        span: Span,
    },
    /// V1.7: an interpolation issue inside `try { }` — the error is
    /// catchable by design, so it warns instead of failing the gate.
    InterpolationRecoverable {
        message: String,
        span: Span,
    },
}

impl CheckWarning {
    /// True for informational notes (BudgetOk) that should not be
    /// counted as warnings in the human-readable tally.
    pub fn is_note(&self) -> bool {
        // a descriptive promise is documentation by design: a note, not a
        // warning that nags on every check
        // …and an implied property ('immutable' implies 'consistent'):
        // "7 warnings" was 1 warning and 6 of these
        matches!(self, CheckWarning::BudgetOk { .. } | CheckWarning::CostProven { .. } | CheckWarning::UnverifiablePromise { .. } | CheckWarning::PropertyImplication { .. })
    }
}

impl std::fmt::Display for CheckWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnhandledSignal { cell, signal, .. } => {
                write!(f, "warning: signal '{signal}' emitted by '{cell}' has no handler (signal will be lost)")
            }
            Self::PropertyImplication { slot, flag, implied, .. } => {
                write!(f, "note: '{flag}' on '{slot}' implies '{implied}' (added automatically)")
            }
            Self::UnknownProperty { slot, property, near, .. } => {
                match near {
                    Some(n) => write!(f, "warning: unknown property '{property}' on '{slot}' — did you mean '{n}'? (it is not defined in any loaded cell property, so it does nothing)"),
                    None => write!(f, "warning: unknown property '{property}' on '{slot}' (not defined in any loaded cell property)"),
                }
            }
            Self::UnknownPropertyRef { property, in_property, rule, near, .. } => {
                match near {
                    Some(n) => write!(f, "warning: `cell property {in_property}` {rule} '{property}', which no loaded cell property defines — did you mean '{n}'? (as written the rule never applies)"),
                    None => write!(f, "warning: `cell property {in_property}` {rule} '{property}', which no loaded cell property defines — as written the rule never applies"),
                }
            }
            Self::UnverifiablePromise { cell, promise, .. } => {
                write!(f, "note: promise on '{cell}' is documentation (not machine-verifiable): \"{promise}\"")
            }
            Self::AwaitWithoutHandler { cell, signal, .. } => {
                write!(f, "warning: cell '{cell}' declares await '{signal}' but has no handler for it (will it be delivered via bus?)")
            }
            Self::ScaleEventualConsistency { cell, slot, .. } => {
                write!(f, "warning: cell '{cell}' uses eventual consistency on shard '{slot}' — reads after writes may return stale data")
            }
            Self::AgentMissingStateMachine { cell, .. } => {
                write!(f, "warning: agent cell '{cell}' has no state machine — add a state section for verified behavior")
            }
            Self::BudgetAdvisory { cell, budget, bounded_portion, unbounded_reasons } => {
                let reasons = unbounded_reasons.iter()
                    .take(3)
                    .map(|r| format!("\n      → {r}"))
                    .collect::<String>();
                let more = if unbounded_reasons.len() > 3 {
                    format!("\n      → … ({} more)", unbounded_reasons.len() - 3)
                } else {
                    String::new()
                };
                write!(
                    f,
                    "advisory: cell '{cell}' declares budget {budget}; bounded portion is {bounded_portion}, but these handler allocations have no bound, so the proof is incomplete:{reasons}{more}"
                )
            }
            Self::BudgetOk { cell, proven, budget, breakdown } => {
                // the slot sizes are ASSUMED (their annotations, else 10 000
                // entries × 4 KiB): nothing enforces them at run time, and a
                // 214 MB process read "peak ≤ 66 MiB ≤ 128 MiB, proven"
                write!(f, "✓ budget holds for cell '{cell}' while its slots stay within their assumed sizes: peak ≤ {proven} ≤ declared {budget}\n    breakdown: {breakdown}\n    assumed: each slot within [capacity(N)] / [max_key_bytes(N)] / [max_value_bytes(N)] (else 10 000 entries of 256-byte keys and 4 KiB values) — not enforced at run time")
            }
            Self::CostAdvisory { message, .. } => write!(f, "advisory: {message}"),
            Self::CostProven { message, .. } => write!(f, "✓ {message}"),
            Self::DispatchShadow { message, .. } => write!(f, "warning: {message}"),
            Self::Unreachable { message, .. } => write!(f, "warning: {message}"),
            Self::HabitWarning { message, .. } => write!(f, "warning: {message}"),
            Self::FrameWarning { message, .. } => write!(f, "warning: {message}"),
            Self::LawWarning { message, .. } => write!(f, "warning: {message}"),
            Self::TypeAdvisory { message, .. } => write!(f, "warning: {message}"),
            Self::NativeSemantics { message, .. } => write!(f, "warning: {message}"),
            Self::InterpolationRecoverable { message, .. } => {
                write!(f, "warning: {message} (recoverable here — inside try {{ }}, or in a handler a test expects to fail — so not an error)")
            }
        }
    }
}

impl CheckError {
    /// Where in the source this diagnostic points, when it points somewhere.
    pub fn span(&self) -> Option<Span> {
        match self {
            Self::PropertyContradiction { span, .. }
            | Self::InvalidPropertyCombination { span, .. }
            | Self::UnmatchedAwait { span, .. }
            | Self::UnmatchedHandler { span, .. }
            | Self::SignalTypeMismatch { span, .. }
            | Self::DuplicateCellName { span, .. }
            | Self::DuplicateSlot { span, .. }
            | Self::DuplicateSignal { span, .. }
            | Self::MissingHandler { span, .. }
            | Self::ParamCountMismatch { span, .. }
            | Self::CustomCheckerFailed { span, .. }
            | Self::ScaleShardNotFound { span, .. }
            | Self::SumTypeIssue { span, .. }
            | Self::DeterminismViolation { span, .. }
            | Self::ModelCapabilityMissing { span, .. }
            | Self::CostExceeded { span, .. }
            | Self::ScaleConsistencyMismatch { span, .. }
            | Self::PromiseViolation { span, .. }
            | Self::BudgetExceeded { span, .. }
            | Self::InterpolationUndefined { span, .. }
            | Self::Static { span, .. }
            | Self::DispatchIssue { span, .. }
            | Self::InvariantIssue { span, .. }
            | Self::DeadCode { span, .. }
            | Self::GuardScope { span, .. }
            | Self::Habit { span, .. } => Some(*span),
        }
    }
}

impl CheckWarning {
    /// Where in the source this diagnostic points, when it points somewhere.
    pub fn span(&self) -> Option<Span> {
        match self {
            Self::UnhandledSignal { span, .. }
            | Self::PropertyImplication { span, .. }
            | Self::UnknownProperty { span, .. }
            | Self::UnknownPropertyRef { span, .. }
            | Self::UnverifiablePromise { span, .. }
            | Self::AwaitWithoutHandler { span, .. }
            | Self::ScaleEventualConsistency { span, .. }
            | Self::AgentMissingStateMachine { span, .. }
            | Self::CostAdvisory { span, .. }
            | Self::CostProven { span, .. }
            | Self::DispatchShadow { span, .. }
            | Self::NativeSemantics { span, .. }
            | Self::Unreachable { span, .. }
            | Self::HabitWarning { span, .. }
            | Self::FrameWarning { span, .. }
            | Self::LawWarning { span, .. }
            | Self::TypeAdvisory { span, .. }
            | Self::InterpolationRecoverable { span, .. } => Some(*span),
            Self::BudgetAdvisory { .. }
            | Self::BudgetOk { .. } => None,
        }
    }
}

/// Top-level checker that runs all verification passes.
/// Uses the Registry for data-driven property checking.
pub struct Checker<'a> {
    /// The program under check, for the one rule that reads past its cell:
    /// which `[native]` handlers the dynamic mode compiles (it follows
    /// their calls and reads the program's variants).
    native_program: Option<Program>,
    /// (file name, source text) — lets reports point at file:line:col.
    pub source: Option<(String, String)>,
    /// how deep in interiors the cell being checked is
    pub interior_depth: usize,
    pub registry: &'a Registry,
    pub manifest: Option<&'a crate::pkg::manifest::Manifest>,
    pub errors: Vec<CheckError>,
    pub warnings: Vec<CheckWarning>,
    /// cell name → (handler name → body), every top-level cell
    pub all_handlers: cost::AllHandlers,
    /// cells with interpolation / UFCS / pipe calls made explicit (desugar)
    analysis_cells: std::collections::HashMap<String, CellDef>,
    /// (handler names, cell names) of every cell, interior ones included —
    /// what the desugaring of one handler needs
    analysis_names: (std::collections::HashSet<String>, std::collections::HashSet<String>),
    /// holes of the program whose frame has a `calls` clause
    calling_holes: usize,
    /// this checker reads the `maps` of a program as bodies (see `law::maps_as_handlers`)
    maps_pass: bool,
    /// rules of the law that are served and have no test
    pub law_untested: usize,
}

/// Every predicate name a checker constraint mentions that no structural
/// promise implements, with the span of its `require`.
fn collect_unknown_predicates(c: &Constraint, span: Span, checker: &str, out: &mut Vec<(String, String, Span)>) {
    match c {
        Constraint::Predicate { name, .. } => {
            if !STRUCTURAL_PROMISES.contains(&name.as_str()) {
                out.push((checker.to_string(), name.clone(), span));
            }
        }
        Constraint::Not(inner) => collect_unknown_predicates(&inner.node, span, checker, out),
        Constraint::And(a, b) | Constraint::Or(a, b) => {
            collect_unknown_predicates(&a.node, span, checker, out);
            collect_unknown_predicates(&b.node, span, checker, out);
        }
        _ => {}
    }
}

/// The promise predicates `face { promise <name> }` can name. One that is not
/// here is a typo or an invention: it is refused, never silently true.
const STRUCTURAL_PROMISES: &[&str] = &[
    "all_persistent", "all_encrypted", "all_consistent",
    "has_memory", "has_face", "has_signals", "has_auth",
];

impl<'a> Checker<'a> {
    pub fn new(registry: &'a Registry) -> Self {
        Self {
            source: None,
            interior_depth: 0,
            registry,
            manifest: None,
            native_program: None,
            errors: Vec::new(),
            warnings: Vec::new(),
            all_handlers: Default::default(),
            analysis_cells: Default::default(),
            analysis_names: Default::default(),
            calling_holes: 0,
            maps_pass: false,
            law_untested: 0,
        }
    }

    pub fn check(&mut self, program: &Program) {
        if program.cells.iter().any(|c| c.node.sections.iter().any(|s| matches!(&s.node, Section::OnSignal(h) if h.properties.iter().any(|p| p == "native")))) {
            self.native_program = Some(program.clone());
        }
        // once per program, not per cell: a checker rule naming a predicate
        // nothing implements is refused before it silently holds everywhere
        self.validate_checker_predicates();
        // `let q = a // b` is `let q = a` and a comment
        if let Some((_, text)) = &self.source {
            for (span, c) in crate::lexer::odd_escapes(text) {
                self.warnings.push(CheckWarning::HabitWarning {
                    message: format!("`\\{c}` is not an escape — the string keeps the backslash and the `{c}`; the escapes are \\n \\t \\r \\0 \\\\ \\\" \\u{{…}} (a literal backslash is `\\\\`)"),
                    span,
                });
            }
            for (span, operand) in crate::lexer::floor_div_comments(text) {
                self.warnings.push(CheckWarning::HabitWarning {
                    message: format!("`// {operand}` starts a comment, so the expression before it ends there — for floor division write floor_div(a, {operand})"),
                    span,
                });
            }
        }
        // Structure: something to check, one machine per cell with a start
        // state, unique cell names. Each of these used to pass silently
        // (the runtime kept the LAST machine / merged same-named cells).
        if program.cells.is_empty() {
            self.errors.push(CheckError::Static {
                kind: "empty_program",
                message: "no cell in this file — a program is at least `cell Name { on run() { … } }`".to_string(),
                span: Span { start: 0, end: 0 },
            });
        }
        for (message, span) in flesh::check(program) {
            self.errors.push(CheckError::Static { kind: "flesh", message, span });
        }
        // the skeletons are the ones skeleton.lock holds
        if let Some((file, text)) = &self.source {
            for message in lock::check(program, std::path::Path::new(file), text) {
                self.errors.push(CheckError::Static { kind: "skeleton_lock", message, span: Span { start: 0, end: 0 } });
            }
            // a comment is the brief: changed since the freeze, it is said (not refused)
            for who in lock::notes_changed(program, std::path::Path::new(file), text) {
                self.warnings.push(CheckWarning::FrameWarning {
                    message: format!("the comment of `{who}` changed since the freeze — it is the brief a body is written from: check the body still does what it says, and record the change with `soma skeleton {file} --amend`"),
                    span: Span { start: 0, end: 0 },
                });
            }
        }
        // a flesh does what its frame says, and nothing else
        if program.cells.iter().any(|c| c.node.kind != CellKind::Flesh) {
            let (frame_errors, frame_warnings) = conform::check(program);
            for f in frame_errors {
                self.errors.push(CheckError::Static { kind: "frame", message: f.message, span: f.span });
            }
            for f in frame_warnings {
                self.warnings.push(CheckWarning::FrameWarning { message: f.message, span: f.span });
            }
        }
        let mut seen_interior: Vec<(String, bool)> = Vec::new();
        let mut seen_cells: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for cell in program.cells.iter().filter(|c| c.node.kind != CellKind::Flesh) {
            if !seen_cells.insert(cell.node.name.as_str()) {
                self.errors.push(CheckError::Static {
                    kind: "duplicate_cell",
                    message: format!("cell '{}' is defined twice — rename one; same-named cells are not merged", cell.node.name),
                    span: cell.span,
                });
            }
            // an interior cell named like a skeleton (or an interior skeleton
            // named like another cell): interior cells may share a name —
            // their tables are qualified by the path — but a skeleton's
            // frames, its flesh and its lock are found by its name alone
            fn interior_cells<'a>(cell: &'a CellDef, out: &mut Vec<(&'a CellDef, Span)>) {
                for s in &cell.sections {
                    if let Section::Interior(i) = &s.node {
                        for child in &i.cells { out.push((&child.node, child.span)); interior_cells(&child.node, out); }
                    }
                }
            }
            let mut inner = Vec::new();
            interior_cells(&cell.node, &mut inner);
            for (child, span) in inner {
                let clash_skeleton_top = program.cells.iter().any(|c| c.node.kind != CellKind::Flesh && c.node.name == child.name && (c.node.skeleton || child.skeleton));
                let clash_inner = seen_interior.iter().any(|(n, sk)| n == &child.name && (*sk || child.skeleton));
                // …and a top-level cell of the same name: a cell is reached by its
                // name when it runs (`Log.ev`, an event's listeners) — the
                // interior one replaced the top-level one under `soma run`, while
                // `verify` kept them apart
                let clash_top = program.cells.iter().any(|c| matches!(c.node.kind, CellKind::Cell | CellKind::Agent) && c.node.name == child.name
                    && matches!(child.kind, CellKind::Cell | CellKind::Agent));
                if clash_skeleton_top || clash_inner {
                    self.errors.push(CheckError::Static {
                        kind: "duplicate_cell",
                        message: format!("interior cell '{}' shares its name with {} — rename one: a skeleton is found by its name alone (its frames, its flesh, its lock)", child.name,
                            if child.skeleton { "another cell, and it is a skeleton" } else { "a skeleton" }),
                        span,
                    });
                } else if clash_top {
                    self.errors.push(CheckError::Static {
                        kind: "duplicate_cell",
                        message: format!("interior cell '{}' has the name of a top-level cell — rename one: a running cell is found by its name (its events, its calls), so the two would be taken for each other", child.name),
                        span,
                    });
                }
                seen_interior.push((child.name.clone(), child.skeleton));
            }
            // a slot is a keyed store: `n: Int` was accepted and behaved as a
            // Map, contradicting every doc
            for section in &cell.node.sections {
                if let Section::Memory(ref mem) = section.node {
                    for slot in &mem.slots {
                        let ok = matches!(&slot.node.ty.node,
                            TypeExpr::Generic { name, .. } | TypeExpr::Simple(name) if matches!(name.as_str(), "Map" | "List" | "Log" | "Ledger"));
                        if !ok {
                            self.errors.push(CheckError::Static {
                                kind: "scalar_slot",
                                message: format!(
                                    "slot '{}' is declared as {} — a memory slot is a Map<K, V> or a List<T>; keep a single value as one entry: `{}: Map<String, {}>` and `{}.get(\"value\")`",
                                    slot.node.name, crate::commands::describe::format_type(&slot.node.ty.node),
                                    slot.node.name, crate::commands::describe::format_type(&slot.node.ty.node), slot.node.name
                                ),
                                span: slot.span,
                            });
                        }
                    }
                }
            }
            let machines: Vec<&Spanned<Section>> = cell.node.sections.iter()
                .filter(|s| matches!(s.node, Section::State(_)))
                .collect();
            if machines.len() > 1 {
                self.errors.push(CheckError::Static {
                    kind: "multiple_state_machines",
                    message: format!("cell '{}' declares {} state machines — a cell has one lifecycle; put the second machine in its own cell", cell.node.name, machines.len()),
                    span: machines[1].span,
                });
            }
            for m in machines {
                if let Section::State(ref sm) = m.node {
                    if sm.initial.is_empty() {
                        let first = sm.transitions.first().map(|t| t.node.from.clone()).unwrap_or_else(|| "state".to_string());
                        self.errors.push(CheckError::Static {
                            kind: "no_initial_state",
                            message: format!("state machine '{}' has no start state — add `initial: {}` as its first line", sm.name, first),
                            span: m.span,
                        });
                    }
                }
            }
        }
        // Program-wide sum-type checks (duplicate variants,
        // non-exhaustive matches).
        for issue in sum_types::check_program(program) {
            self.errors.push(CheckError::SumTypeIssue {
                message: issue.message,
                span: issue.span,
            });
        }
        // V1.7: static interpolation check — every string literal in
        // every handler body, scanned with the runtime's segmentation
        // rules. Catches "hello {customr}" before it 500s at runtime.
        // Issues inside try { } are recoverable by design → warnings.
        // edition 2027: a `let` named like a memory slot of its cell is an
        // error, as a parameter of that name already is (RFC 0001)
        let shadow_is_error = self.edition().as_str() >= "2027";
        for issue in interpolation_check::check_program(program) {
            if issue.habit && issue.kind == "local_shadows_slot" && shadow_is_error {
                self.errors.push(CheckError::Static { kind: "local_shadows_slot", message: format!("{} (edition 2027: an error)", issue.message), span: issue.span });
            } else if issue.habit && issue.kind == "local_shadows_slot" {
                self.warnings.push(CheckWarning::HabitWarning { message: format!("{} (an error in edition 2027)", issue.message), span: issue.span });
            } else if issue.habit {
                self.warnings.push(CheckWarning::HabitWarning { message: issue.message, span: issue.span });
            } else if issue.warning {
                self.warnings.push(CheckWarning::InterpolationRecoverable {
                    message: issue.message,
                    span: issue.span,
                });
            } else if issue.kind == "undefined_variable" || issue.kind == "undefined_function" {
                self.errors.push(CheckError::InterpolationUndefined {
                    message: issue.message,
                    span: issue.span,
                });
            } else {
                self.errors.push(CheckError::Static {
                    kind: issue.kind,
                    message: issue.message,
                    span: issue.span,
                });
            }
        }
        // V1.7: static dispatch resolution — unknown and ambiguous
        // bare-name calls, plus the recursive-shadowing trap.
        let (dispatch_errors, dispatch_warnings) = dispatch::check_program(program);
        for e in dispatch::std_calls(program) {
            self.errors.push(CheckError::DispatchIssue { message: e.message, span: e.span });
        }
        // edition 2027: a name the program gives a handler is that handler —
        // the builtin of the same name is `std.name(…)`, not an arity away
        let (dispatch_errors, dispatch_warnings) = if self.edition().as_str() >= "2027" {
            let (to_error, rest): (Vec<_>, Vec<_>) = dispatch_warnings.into_iter().partition(|w| w.message.contains("resolves to the BUILTIN"));
            let mut errors = dispatch_errors;
            errors.extend(to_error.into_iter().map(|mut w| { w.message = format!("{} (edition 2027: a bare call of a name the program defines is its handler)", w.message); w }));
            (errors, rest)
        } else { (dispatch_errors, dispatch_warnings) };
        for e in dispatch_errors {
            self.errors.push(CheckError::DispatchIssue {
                message: e.message,
                span: e.span,
            });
        }
        // V1.8: memory invariants must themselves be valid — an
        // invariant referencing an unknown name would reject every
        // write at runtime with an evaluation error.
        for issue in invariants::validate_program(program) {
            self.errors.push(CheckError::InvariantIssue {
                message: issue.message,
                span: issue.span,
            });
        }
        // 3.0: face contracts — what a `requires` / `ensures` may say
        for issue in contracts::check_program(program) {
            self.errors.push(CheckError::Static { kind: "contract", message: issue.message, span: issue.span });
        }
        // 3.0: tools bound to a server — soma.toml names it, soma.lock pins it
        {
            let dir = self.source.as_ref().map(|(file, _)| crate::project::root(std::path::Path::new(file)))
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            let manifest = crate::pkg::manifest::Manifest::load(&dir.join("soma.toml")).ok();
            for issue in crate::external::check_program(program, manifest.as_ref(), &dir) {
                self.errors.push(CheckError::Static { kind: "tool_binding", message: issue.message, span: issue.span });
            }
        }
        // the law (RFC 0002): the business rules soma.toml names, and the
        // program held to them — a rule nothing serves, a signal that
        // realizes a term of a rule and does not serve it
        {
            let dir = self.source.as_ref().map(|(file, _)| crate::project::root(std::path::Path::new(file)))
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            let manifest = crate::pkg::manifest::Manifest::load(&dir.join("soma.toml")).ok();
            let loaded = law::load(manifest.as_ref(), &dir);
            let nowhere = Span { start: 0, end: 0 };
            for message in &loaded.errors {
                self.errors.push(CheckError::Static { kind: "law_file", message: message.clone(), span: nowhere });
            }
            for (kind, message) in &loaded.formal_errors {
                self.errors.push(CheckError::Static { kind, message: message.clone(), span: nowhere });
            }
            for message in &loaded.warnings {
                self.warnings.push(CheckWarning::LawWarning { message: message.clone(), span: nowhere });
            }
            if let Some(message) = law::left_behind(&loaded, &dir) {
                self.errors.push(CheckError::Static { kind: "law_unlocked", message, span: nowhere });
            }
            if !loaded.laws.is_empty() {
                if let Ok(Some(message)) = law::against_lock(&loaded, &dir) {
                    self.errors.push(CheckError::Static { kind: "law_lock", message, span: nowhere });
                }
                let mut untested: Vec<law::Issue> = Vec::new();
                // RFC 0014: what `get_status` gives of an entity nothing has moved depends on the edition
                crate::interpreter::EDITION_2027.store(self.edition().as_str() >= "2027", std::sync::atomic::Ordering::Relaxed);
                for issue in law::analyse(program, &loaded.laws, &law::tests_beside(&dir)).issues {
                    if issue.warning && issue.message.contains(" has no test: `cell test Name under") { untested.push(issue); continue; }
                    // RFC 0008: what the next edition refuses
                    if issue.warning && issue.message.ends_with(law::NEXT_EDITION) && self.edition().as_str() >= "2028" {
                        self.errors.push(CheckError::Static { kind: issue.kind, message: issue.message.trim_end_matches(law::NEXT_EDITION).to_string(), span: issue.span });
                        continue;
                    }
                    if issue.warning { self.warnings.push(CheckWarning::LawWarning { message: issue.message, span: issue.span }); }
                    else { self.errors.push(CheckError::Static { kind: issue.kind, message: issue.message, span: issue.span }); }
                }
                // RFC 0008: the skeleton against the modules of the law
                for issue in modules::analyse(program, &loaded).issues {
                    if issue.warning { self.warnings.push(CheckWarning::LawWarning { message: issue.message, span: issue.span }); }
                    else { self.errors.push(CheckError::Static { kind: issue.kind, message: issue.message, span: issue.span }); }
                }
                // a few rules with no test are named; many are one line
                // (`soma law --todo` lists each)
                if untested.len() > 3 { self.law_untested = untested.len(); }
                else { for issue in untested { self.warnings.push(CheckWarning::LawWarning { message: issue.message, span: issue.span }); } }
                // a `maps` is an expression nobody runs until a guard needs it:
                // read each as a body, so that a field that does not exist, a
                // comparison that always raises, a wrong argument are said now
                if !self.maps_pass {
                    let (as_bodies, spans) = law::maps_as_handlers(program, &loaded.laws);
                    if !spans.is_empty() {
                        let mut sub = Checker::new(self.registry);
                        sub.manifest = self.manifest;
                        sub.source = self.source.clone();
                        sub.maps_pass = true;
                        sub.check(&as_bodies);
                        for e in sub.errors {
                            let Some(sp) = e.span() else { continue };
                            let Some((state, cell, _)) = spans.iter().find(|(_, _, m)| sp.start >= m.start && sp.start <= m.end) else { continue };
                            self.warnings.push(CheckWarning::LawWarning { span: sp,
                                message: format!("in `maps {}` of `{}`: {} — a guard derived from this state would not be judged (W0020 today; an error in the next edition)", state, cell, e.to_string().replace("__maps_", "maps ")) });
                        }
                        for w in sub.warnings {
                            let Some(sp) = w.span() else { continue };
                            let Some((state, cell, _)) = spans.iter().find(|(_, _, m)| sp.start >= m.start && sp.start <= m.end) else { continue };
                            self.warnings.push(CheckWarning::LawWarning { span: sp,
                                message: format!("in `maps {}` of `{}`: {}", state, cell, w.to_string().trim_start_matches("warning: ").replace("__maps_", "maps ")) });
                        }
                    }
                }
            }
        }
        // `Other.signal(42, "x")`: a literal of the wrong type, said before it
        // runs (the same on a handler of the cell itself is E0105)
        {
            let cells = names::collect_cells(program);
            let mut sigs: std::collections::HashMap<(String, String), Vec<String>> = std::collections::HashMap::new();
            for c in &cells {
                for s in &c.sections {
                    let Section::Face(face) = &s.node else { continue };
                    for d in &face.declarations {
                        if let FaceDecl::Signal(sig) = &d.node {
                            sigs.insert((c.name.clone(), sig.name.clone()), sig.params.iter().map(|p| crate::commands::describe::format_type(&p.ty.node)).collect());
                        }
                    }
                }
            }
            let mut found: Vec<(String, Span)> = Vec::new();
            for c in &cells {
                for s in &c.sections {
                    let Section::OnSignal(h) = &s.node else { continue };
                    literals::for_each_expr(&h.body, &mut |e| if let Expr::MethodCall { target, method, args } = e {
                        let Expr::Ident(owner) = &target.node else { return };
                        if owner == &c.name { return; }
                        let Some(types) = sigs.get(&(owner.clone(), method.clone())) else { return };
                        if args.len() != types.len() { return; }
                        for (i, (a, ty)) in args.iter().zip(types).enumerate() {
                            let got = match &a.node {
                                Expr::Literal(Literal::Int(_)) | Expr::Literal(Literal::BigInt(_)) => "Int",
                                Expr::Literal(Literal::Float(_)) => "Float",
                                Expr::Literal(Literal::String(_)) => "String",
                                Expr::Literal(Literal::Bool(_)) => "Bool",
                                _ => continue,
                            };
                            let ok = match (ty.as_str(), got) {
                                (t, g) if t == g => true,
                                ("Float" | "BigInt", "Int") => true,
                                ("Int" | "Float" | "String" | "Bool", _) => false,
                                _ => true,   // a type this pass does not know: said by nothing here
                            };
                            if !ok { found.push((format!("{}.{}(): argument {} is a {} literal and the signal declares it {} — fix the value or the parameter type (the call fails when it runs)", owner, method, i + 1, got, ty), a.span)); }
                        }
                    });
                }
            }
            for (message, span) in found { self.warnings.push(CheckWarning::HabitWarning { message, span }); }
        }
        // RFC 0006: `entry`, `internal`, `held` — what the declarations get
        // wrong, and what they show on the frames
        if !self.maps_pass {
            let dir = self.source.as_ref().map(|(file, _)| crate::project::root(std::path::Path::new(file)))
                .unwrap_or_else(|| std::path::PathBuf::from("."));
            for issue in fidelity::issues(program, &dir) {
                if issue.warning { self.warnings.push(CheckWarning::HabitWarning { message: issue.message, span: issue.span }); }
                else { self.errors.push(CheckError::Static { kind: issue.kind, message: issue.message, span: issue.span }); }
            }
        }
        // 3.0: durable waits — where an `await` may stand
        for issue in waits::check_program(program) {
            self.errors.push(CheckError::Static { kind: "await", message: issue.message, span: issue.span });
        }
        for (message, span) in native::int_division_warnings(program) {
            self.warnings.push(CheckWarning::NativeSemantics { message, span });
        }
        for (message, span) in routes::check_program(program) {
            self.warnings.push(CheckWarning::HabitWarning { message, span });
        }
        for w in invariants::lint_program(program) {
            self.warnings.push(CheckWarning::HabitWarning { message: w.message, span: w.span });
        }
        let (habit_errors, habit_warnings) = habits::check_program(program);
        for e in habit_errors {
            self.errors.push(CheckError::Habit { message: e.message, span: e.span });
        }
        // edition 2027: the two readings of `a ?? b + c` are not left to a
        // precedence rule — the expression must say which it means
        let edition_2027 = self.edition().as_str() >= "2027";
        for w in habit_warnings {
            // …and a statement that computes a value and drops it is an error
            if edition_2027 && w.message.contains("is discarded — ") {
                self.errors.push(CheckError::Habit { message: format!("{} (edition 2027: an error)", w.message), span: w.span });
                continue;
            }
            if edition_2027 && w.message.contains("`??` binds looser") {
                self.errors.push(CheckError::Habit { message: format!("{} (edition 2027: parentheses are required here)", w.message), span: w.span });
                continue;
            }
            self.warnings.push(CheckWarning::HabitWarning { message: w.message, span: w.span });
        }
        // on the desugared program: a transition in `"{…}"`, a UFCS
        // `id.transition("b")` or a `require` condition escaped the rule
        // a misspelled builtin type (`x: Integer`, `List<Strng>`) was read as
        // an unknown record type — Any — and every value passed
        {
            const BASE: &[&str] = &["Int", "Float", "String", "Bool", "List", "Map", "Any", "BigInt"];
            const SCALAR: &[&str] = &["Int", "Float", "String", "Bool", "BigInt"];
            let mut declared: std::collections::HashSet<String> = program.cells.iter().map(|c| c.node.name.clone()).collect();
            for c in crate::checker::names::collect_cells(program) {
                declared.insert(c.name.clone());
                // `cell type Ledger<T>`: T is a parameter, not a type to declare
                for t in &c.type_params { declared.insert(t.clone()); }
            }
            // the slot collections the runtime stores as a List
            for t in ["Log", "Ledger"] { declared.insert(t.to_string()); }
            // (names, and the `Int<lots>`s: a scalar takes no parameter)
            fn names_in(t: &TypeExpr, out: &mut Vec<String>, scalars: &mut Vec<String>) {
                match t {
                    // a flesh body's untyped parameter takes its signal's type
                    TypeExpr::Simple(n) if n == crate::ast::FLESH_PARAM_TYPE => {}
                    TypeExpr::Simple(n) => out.push(n.clone()),
                    TypeExpr::Generic { name, args } if SCALAR.contains(&name.as_str()) && !args.is_empty() => {
                        let shown: Vec<String> = args.iter().map(|a| match &a.node { TypeExpr::Simple(n) => n.clone(), TypeExpr::Generic { name, .. } => format!("{name}<…>"), _ => "…".to_string() }).collect();
                        scalars.push(format!("{}<{}>", name, shown.join(", ")));
                    }
                    TypeExpr::Generic { name, args } => { out.push(name.clone()); for a in args { names_in(&a.node, out, scalars); } }
                    _ => {}
                }
            }
            // edition 2027 refuses what 2026 only warns about: a type that
            // checks nothing (docs/NOMINAL_TYPES_DESIGN.md, phase 0)
            let refuse = self.edition().as_str() >= "2027";
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for cell in &program.cells {
                let mut types: Vec<(&TypeExpr, Span)> = Vec::new();
                for sec in &cell.node.sections {
                    match &sec.node {
                        Section::Memory(m) => for sl in &m.slots { types.push((&sl.node.ty.node, sl.span)); },
                        Section::OnSignal(on) => for p in &on.params { types.push((&p.ty.node, sec.span)); },
                        Section::Face(f) => for d in &f.declarations {
                            if let FaceDecl::Signal(sig) = &d.node {
                                for p in &sig.params { types.push((&p.ty.node, d.span)); }
                                if let Some(r) = &sig.return_type { types.push((&r.node, d.span)); }
                            }
                        },
                        _ => {}
                    }
                }
                for (t, span) in types {
                    let mut ns = Vec::new();
                    let mut scalars = Vec::new();
                    names_in(t, &mut ns, &mut scalars);
                    for sc in scalars {
                        if !seen.insert(sc.clone()) { continue; }
                        let base = sc.split('<').next().unwrap_or("Int").to_string();
                        let message = format!("`{sc}` — {base} takes no parameter, so this checks nothing and turns the {base} checks off: write `{base}`{}",
                            if refuse { "" } else { " (an error in edition 2027)" });
                        if refuse { self.errors.push(CheckError::Static { kind: "unknown_type", message, span }); }
                        else { self.warnings.push(CheckWarning::TypeAdvisory { message, span }); }
                    }
                    for n in ns {
                        if BASE.contains(&n.as_str()) || declared.contains(&n) || !seen.insert(n.clone()) { continue; }
                        let lower = n.to_lowercase();
                        let alias = match lower.as_str() {
                            "integer" | "int64" | "int32" | "i64" | "long" => Some("Int"),
                            "str" | "text" => Some("String"),
                            "boolean" => Some("Bool"),
                            "double" | "float64" | "f64" | "number" | "decimal" => Some("Float"),
                            "array" | "vec" => Some("List"),
                            "dict" | "object" | "hashmap" => Some("Map"),
                            "json" | "value" | "anything" | "dynamic" => Some("Any"),
                            _ => None,
                        };
                        let near = alias.map(|a| a.to_string()).or_else(|| { let base: Vec<String> = BASE.iter().map(|b| b.to_string()).collect(); names::suggest(&n, base.iter()).map(|x| x.to_string()) });
                        if let Some(fix) = near {
                            self.errors.push(CheckError::Static {
                                kind: "unknown_type",
                                message: format!("unknown type `{}` — did you mean `{}`? (an undeclared type name would accept any value)", n, fix),
                                span,
                            });
                        } else {
                            // `q: Lots` with no `cell type Lots`: read as Any,
                            // so `"hello"` passed where lots were meant
                            let message = format!("type `{n}` is declared nowhere, so it accepts any value (Any) — write the type it stands for (`Int`, `String`, …) or declare it: `cell type {n} {{ variants {{ … }} }}`{}",
                                if refuse { "" } else { " (an error in edition 2027)" });
                            if refuse { self.errors.push(CheckError::Static { kind: "unknown_type", message, span }); }
                            else { self.warnings.push(CheckWarning::TypeAdvisory { message, span }); }
                        }
                    }
                }
            }
        }
        // a transition's `effect { … }` is parsed and never run: its writes
        // were invisible to verify ("no handler writes") and never happened
        for cell in crate::checker::names::collect_cells(program) {
            for sec in &cell.sections {
                let Section::State(sm) = &sec.node else { continue };
                for t in &sm.transitions {
                    if let Some(first) = t.node.effect.first() {
                        self.errors.push(CheckError::Static { kind: "transition_effect", message: format!(
                            "the transition {} -> {} has an `effect {{ … }}` block, which this runtime does not run — do that work in the handler, right after its transition()",
                            t.node.from, t.node.to), span: first.span });
                    }
                }
            }
        }
        // `[ttl(d)]` and `[evict(lru)]` are accepted and combined by the
        // property rules, but no runtime code expires or evicts: an entry
        // was readable after its ttl and a `capacity(2), evict(lru)` slot
        // held 3 — say so, as for [encrypted]
        for cell in crate::checker::names::collect_cells(program) {
            for sec in &cell.sections {
                let Section::Memory(mem) = &sec.node else { continue };
                for slot in &mem.slots {
                    for prop in &slot.node.properties {
                        let what = match prop.node.name() {
                            "ttl" => "entries are NOT expired after the ttl — delete them yourself (an `every` handler)",
                            "evict" => "entries are NOT evicted at capacity — the capacity is a budget assumption, not a limit; delete old entries yourself",
                            _ => continue,
                        };
                        self.warnings.push(CheckWarning::HabitWarning {
                            message: format!("slot '{}' of '{}' is marked [{}]: {}", slot.node.name, cell.name, prop.node.name(), what),
                            span: prop.span,
                        });
                    }
                }
            }
        }
        // a builtin called with more arguments than any of its forms takes
        {
            let handler_names: std::collections::HashSet<String> = program.cells.iter().flat_map(|c| c.node.sections.iter().filter_map(|s| match &s.node {
                Section::OnSignal(on) => Some(on.signal_name.clone()), _ => None })).collect();
            let mut reported: std::collections::HashSet<String> = std::collections::HashSet::new();
            // interior cells too: a builtin called with too many arguments
            // was unchecked inside `interior { }`
            for cell in crate::checker::names::collect_cells(program) {
                // the handlers a method call on a value can reach: this cell's
                // (a handler named `split` in another cell skipped the check)
                let own_handlers: std::collections::HashSet<&str> = cell.sections.iter().filter_map(|s| match &s.node {
                    Section::OnSignal(on) => Some(on.signal_name.as_str()), _ => None }).collect();
                for sec in &cell.sections {
                    // a test cell's rules too (`assert split("a,b", ",", 1) == …` passed)
                    let rule_body: Vec<Spanned<Statement>>;
                    // `assert_fails len()` expects the raise: too few
                    // arguments there is the point of the test
                    let mut expects_raise: Vec<crate::ast::Span> = Vec::new();
                    if let Section::Rules(r) = &sec.node {
                        for ru in &r.rules {
                            if let Rule::AssertFails(e) | Rule::AssertFailsMatching(e, _) = &ru.node { expects_raise.push(e.span); }
                        }
                    }
                    let body = match &sec.node {
                        Section::OnSignal(on) => &on.body,
                        Section::Every(e) | Section::After(e) => &e.body,
                        Section::Rules(r) => {
                            rule_body = r.rules.iter().filter_map(|ru| match &ru.node {
                                Rule::Assert(e) | Rule::AssertFails(e) | Rule::AssertFailsMatching(e, _) | Rule::Let { value: e, .. } =>
                                    Some(Spanned::new(Statement::ExprStmt { expr: e.clone() }, e.span)),
                                _ => None,
                            }).collect();
                            &rule_body
                        }
                        _ => continue,
                    };
                    // a piped call (`xs |> f(a)` passes xs too), known by its
                    // span (an empty argument list has no address of its own)
                    let mut piped: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
                    literals::for_each_expr(body, &mut |e| if let Expr::Pipe { right, .. } = e {
                        if matches!(right.node, Expr::FnCall { .. }) { piped.insert((right.span.start, right.span.end)); }
                    });
                    // every call site, at its own line (they were reported
                    // at the handler's header, once per program)
                    // and so does `try { concat("a") }`, which catches it
                    literals::for_each_expr(body, &mut |e| if let Expr::Try(inner) | Expr::TryPropagate(inner) = e { expects_raise.push(inner.span); });
                    let mut bad: Vec<(String, crate::ast::Span)> = Vec::new();
                    literals::for_each_call(body, &mut |name, args, span| {
                        if handler_names.contains(name) { return; }
                        let n = args.len() + if piped.contains(&(span.start, span.end)) { 1 } else { 0 };
                        if let Some(max) = crate::interpreter::builtins::registry::max_arity(name) {
                            if n > max && reported.insert(format!("{}:{}:{}", name, n, span.start)) {
                                bad.push((format!("{}() takes at most {} argument{} ({} given) — the extra ones were silently ignored", name, max, if max == 1 { "" } else { "s" }, n), span));
                            }
                        }
                        let in_assert_fails_or_try = || expects_raise.iter().any(|r| r.start <= span.start && span.end <= r.end);
                        // `map("a")` / `map("a", 1, "b")`: key-value pairs
                        // (a piped `xs |> map(f)` is the list form)
                        if name == "map" && n % 2 == 1 && !piped.contains(&(span.start, span.end)) && !in_assert_fails_or_try()
                            && reported.insert(format!("map:{}:{}", n, span.start)) {
                            bad.push((format!("map() takes key-value pairs ({} argument{} given) — map(\"k1\", v1, \"k2\", v2)", n, if n == 1 { "" } else { "s" }), span));
                        }
                        // too few: `think()`, `pad_left("x")` failed only at run time
                        if let Some(min) = crate::interpreter::builtins::registry::min_arity(name) {
                            let in_assert_fails = expects_raise.iter().any(|r| r.start <= span.start && span.end <= r.end);
                            if n < min && !in_assert_fails && reported.insert(format!("{}:{}:{}", name, n, span.start)) {
                                let sig = crate::interpreter::builtins::registry::lookup(name).map(|b| b.signature).unwrap_or("");
                                bad.push((format!("{}() needs at least {} argument{} ({} given) — {}", name, min, if min == 1 { "" } else { "s" }, n, sig), span));
                            }
                        }
                    });
                    // the method form too: `n.max(1, 9)` is max(n, 1, 9), and
                    // `"a,b".split(",", 1)` ran with the extra argument dropped
                    // (not on a slot or a cell, whose methods are their own; not
                    // the methods a List / Map / String answers itself)
                    let slots: std::collections::HashSet<&str> = cell.sections.iter().flat_map(|s| match &s.node {
                        Section::Memory(m) => m.slots.iter().map(|sl| sl.node.name.as_str()).collect::<Vec<_>>(), _ => vec![] }).collect();
                    literals::for_each_expr(body, &mut |e| if let Expr::MethodCall { target, method, args } = e {
                        if let Expr::Ident(t) = &target.node {
                            if slots.contains(t.as_str()) || program.cells.iter().any(|c| &c.node.name == t) { return; }
                        }
                        // a builtin-named method runs the BUILTIN even when this
                        // cell has a handler of that name (`"x".pad_left(3, "0", "!")`
                        // dropped "!"); only get takes a default in method form
                        let _ = &own_handlers;
                        if method == "get" { return; }
                        let n = args.len() + 1;
                        if let Some(max) = crate::interpreter::builtins::registry::max_arity(method) {
                            if n > max && reported.insert(format!("{}:{}:{}", method, n, target.span.start)) {
                                bad.push((format!("{}() takes at most {} argument{} ({} given, the value before the dot counts) — the extra ones were silently ignored", method, max, if max == 1 { "" } else { "s" }, n), target.span));
                            }
                        }
                    });
                    for (m, span) in bad {
                        self.errors.push(CheckError::Static { kind: "builtin_arity", message: m, span });
                    }
                }
            }
        }
        // a variant literal (`Anon { id: 5, email: … }`) with a missing,
        // extra or literally mistyped field passed check and failed at run
        // time — its declaration is known here
        {
            let mut shapes: std::collections::HashMap<String, Vec<(String, TypeExpr)>> = std::collections::HashMap::new();
            for c in &program.cells {
                if !matches!(c.node.kind, CellKind::Type) { continue; }
                for sec in &c.node.sections {
                    if let Section::Variants(vs) = &sec.node {
                        for vd in &vs.variants {
                            if let VariantFields::Struct(fs) = &vd.node.fields {
                                shapes.insert(vd.node.name.clone(), fs.iter().map(|(n, t)| (n.clone(), t.node.clone())).collect());
                            }
                        }
                    }
                }
            }
            if !shapes.is_empty() {
                for cell in &program.cells {
                    for sec in &cell.node.sections {
                        let body = match &sec.node {
                            Section::OnSignal(on) => &on.body,
                            Section::Every(e) | Section::After(e) => &e.body,
                            _ => continue,
                        };
                        // (message, where: the field's value, else the first field's)
                        let mut bad: Vec<(String, Span)> = Vec::new();
                        literals::for_each_expr(body, &mut |e| if let Expr::Record { type_name, fields } = e {
                            let Some(decl) = shapes.get(type_name) else { return };
                            let at = fields.first().map_or(sec.span, |(_, v)| v.span);
                            for (n, _) in decl {
                                if !fields.iter().any(|(f, _)| f == n) { bad.push((format!("`{type_name} {{ … }}` is missing the field `{n}`"), at)); }
                            }
                            for (f, v) in fields {
                                match decl.iter().find(|(n, _)| n == f) {
                                    None => bad.push((format!("`{type_name} {{ … }}` has no field `{f}` (the variant declares {})", decl.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ")), v.span)),
                                    Some((_, TypeExpr::Simple(t))) => {
                                        let lit = match &v.node {
                                            Expr::Literal(Literal::Int(_)) | Expr::Literal(Literal::BigInt(_)) => Some("Int"),
                                            Expr::Literal(Literal::Float(_)) => Some("Float"),
                                            Expr::Literal(Literal::String(_)) => Some("String"),
                                            Expr::Literal(Literal::Bool(_)) => Some("Bool"),
                                            _ => None,
                                        };
                                        if let Some(l) = lit {
                                            let fits = l == t || (t == "Float" && l == "Int") || !matches!(t.as_str(), "Int" | "Float" | "String" | "Bool");
                                            if !fits { bad.push((format!("`{type_name} {{ {f}: … }}` is a {l} literal but the variant declares `{f}: {t}`"), v.span)); }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        });
                        bad.dedup();
                        for (m, span) in bad {
                            self.errors.push(CheckError::Static { kind: "variant_shape", message: m, span });
                        }
                    }
                }
            }
        }
        let exposed_for_guards = crate::checker::desugar::expose_for_analysis(program);
        for issue in guards::check_program(&exposed_for_guards) {
            self.errors.push(CheckError::GuardScope { message: issue.message, span: issue.span });
        }
        let (dead_errors, dead_warnings) = dead_code::check_program(program);
        for e in dead_errors {
            self.errors.push(CheckError::DeadCode { message: e.message, span: e.span });
        }
        for w in dead_warnings {
            self.warnings.push(CheckWarning::Unreachable { message: w.message, span: w.span });
        }
        for w in dispatch_warnings {
            self.warnings.push(CheckWarning::DispatchShadow {
                message: w.message,
                span: w.span,
            });
        }
        // handlers of every top-level cell, for cross-cell cost composition
        let analysis = desugar::expose_for_analysis(program);
        self.analysis_cells = analysis.cells.iter().map(|c| (c.node.name.clone(), c.node.clone())).collect();
        self.analysis_names = desugar::program_names(program);
        self.calling_holes = names::collect_cells(program).iter().map(|c| flesh::holes_of(c).into_iter()
            .filter(|h| flesh::declared_frame(c, h).map_or(false, |f| !f.calls.is_empty() || !f.emits.is_empty())).count()).sum();
        // (interior cells included: an event a parent raises is heard inside it)
        self.all_handlers = cost::all_handlers_of(&analysis);
        // `request`'s 4th / 5th parameters must say what they receive —
        // the rule `soma serve` refuses at start-up (`ast::request_extra_roles`)
        for c in &program.cells {
            for sec in &c.node.sections {
                if let Section::OnSignal(on) = &sec.node {
                    if on.signal_name == "request" {
                        if let Err(msg) = crate::ast::request_param_roles(&on.params) {
                            self.errors.push(CheckError::Static { kind: "request_signature", message: msg, span: sec.span });
                        }
                    }
                }
            }
        }
        // two cells with `request`: serve routes only the FIRST — say so
        {
            let routers: Vec<&Spanned<CellDef>> = program.cells.iter().filter(|c| matches!(c.node.kind, CellKind::Cell | CellKind::Agent)
                && c.node.sections.iter().any(|s| matches!(&s.node, Section::OnSignal(on) if on.signal_name == "request"))).collect();
            // the router (or `ws`) of an IMPORTED file: a dependency took the
            // HTTP surface — its public handlers became endpoints and the
            // program's own ones unreachable, with no word from check
            let base = crate::interpreter::IMPORT_SPAN_BASE;
            let main_has_router = routers.iter().any(|c| c.span.start < base);
            for c in program.cells.iter().filter(|c| c.span.start >= base && matches!(c.node.kind, CellKind::Cell | CellKind::Agent)) {
                // an imported `every` / `after` runs under soma serve too
                for sec in &c.node.sections {
                    if matches!(sec.node, Section::Every(_) | Section::After(_)) {
                        self.warnings.push(CheckWarning::DispatchShadow {
                            message: format!("imported cell `{}` declares an `every` / `after` job — it runs under soma serve like your own; if that is not intended, drop the import", c.node.name),
                            span: sec.span,
                        });
                        break;
                    }
                }
                for sec in &c.node.sections {
                    if let Section::OnSignal(on) = &sec.node {
                        if (on.signal_name == "request" && !main_has_router) || on.signal_name == "ws" {
                            self.warnings.push(CheckWarning::DispatchShadow {
                                message: format!("imported cell `{}` defines `{}` — under soma serve it owns {} (its public handlers become endpoints); if that is not intended, define `{}` in your own cell or drop the import",
                                    c.node.name, on.signal_name,
                                    if on.signal_name == "ws" { "the WebSocket port" } else { "HTTP routing, and your own cells' handlers are no longer routed" },
                                    on.signal_name),
                                span: sec.span,
                            });
                        }
                    }
                }
            }
            if routers.len() > 1 {
                self.warnings.push(CheckWarning::DispatchShadow {
                    message: format!("cells {} each define `request` — soma serve routes only the first ({}); merge the routes into one cell",
                        routers.iter().map(|c| c.node.name.as_str()).collect::<Vec<_>>().join(", "), routers[0].node.name),
                    span: routers[1].span,
                });
            }
        }
        // storage tables are named `<Cell>_<slot>` (and `<table>_log`,
        // `<Cell>__sm_<machine>`, `<Cell>__agent_memory`), case-insensitive
        // in SQLite: two names that meet share data (`acct`/`Acct`, cell
        // `User` slot `pass_hash` vs cell `User_pass` slot `hash`, a slot
        // `_sm_flow` rewriting machine instances)
        {
            let mut owners: std::collections::HashMap<String, (String, Span)> = std::collections::HashMap::new();
            let mut reported: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();
            for cell in &program.cells {
                if !matches!(cell.node.kind, CellKind::Cell | CellKind::Agent) { continue; }
                let c = &cell.node.name;
                let mut names: Vec<(String, String)> = vec![
                    (format!("{}__agent_memory", c), format!("{}'s agent memory", c)),
                    (format!("{}__counters", c), format!("{}'s next_id counter", c)),
                    (format!("{}__waits", c), format!("{}'s stored waits", c)),
                ];
                for sec in &cell.node.sections {
                    match &sec.node {
                        Section::Memory(m) => for sl in &m.slots {
                            let t = format!("{}_{}", c, sl.node.name);
                            names.push((t.clone(), format!("slot {}.{}", c, sl.node.name)));
                            names.push((format!("{}_log", t), format!("slot {}.{}", c, sl.node.name)));
                        },
                        Section::State(sm) => {
                            let t = format!("{}__sm_{}", c, sm.name);
                            names.push((t.clone(), format!("state machine {}.{}", c, sm.name)));
                            names.push((format!("{}_log", t), format!("state machine {}.{}", c, sm.name)));
                        }
                        _ => {}
                    }
                }
                for (t, what) in names {
                    let key = t.to_lowercase();
                    match owners.get(&key) {
                        Some((other, _)) if *other != what && reported.insert((other.clone(), what.clone())) => {
                            self.errors.push(CheckError::Static {
                                kind: "storage_collision",
                                message: format!("{} and {} would share the storage table \"{}\" (table names ignore case and `_` joins cell and slot names) — rename one of them", other, what, t),
                                span: cell.span,
                            });
                        }
                        Some(_) => {}
                        None => { owners.insert(key, (what, cell.span)); }
                    }
                }
            }
        }
        // …and a machine's instances under the key `__sm_<Cell>_<machine>`
        // (`__sm_<machine>` for data of an older version): cell `A` with
        // machine `B_m` and cell `A_B` with machine `m` shared their
        // instances — each verified alone, each moving the other's
        {
            let mut keys: std::collections::HashMap<String, (String, String)> = std::collections::HashMap::new();
            let mut machines: Vec<(String, String, Span)> = Vec::new();
            for cell in &program.cells {
                if !matches!(cell.node.kind, CellKind::Cell | CellKind::Agent) { continue; }
                for sec in &cell.node.sections {
                    if let Section::State(sm) = &sec.node { machines.push((cell.node.name.clone(), sm.name.clone(), cell.span)); }
                }
            }
            for (c, m, span) in &machines {
                let key = format!("__sm_{}_{}", c, m);
                if let Some((oc, om)) = keys.get(&key) {
                    self.errors.push(CheckError::Static {
                        kind: "storage_collision",
                        message: format!("state machines {}.{} and {}.{} would share their instances (both are kept under \"{}\": `_` joins the cell and the machine) — rename one of them", oc, om, c, m, key),
                        span: *span,
                    });
                } else { keys.insert(key, (c.clone(), m.clone())); }
            }
            for (c, m, span) in &machines {
                let legacy = format!("__sm_{}", m);
                if let Some((oc, om)) = keys.get(&legacy).filter(|(oc, om)| oc != c || om != m) {
                    self.errors.push(CheckError::Static {
                        kind: "storage_collision",
                        message: format!("state machine {}.{} reads the key \"{}\" for instances of an older version, and that is where {}.{} keeps its own — rename one of them", c, m, legacy, oc, om),
                        span: *span,
                    });
                }
            }
        }
        // the runtime keeps a machine's instances beside the slots, under
        // `__sm_<Cell>_<machine>`: a slot of that name wrote the state
        // without transition() — no edge, guard or `status` rule checked
        for cell in &program.cells {
            if !matches!(cell.node.kind, CellKind::Cell | CellKind::Agent) { continue; }
            for sec in &cell.node.sections {
                let Section::Memory(m) = &sec.node else { continue };
                for sl in m.slots.iter().filter(|sl| sl.node.name.starts_with("__")) {
                    self.errors.push(CheckError::Static {
                        kind: "storage_collision",
                        message: format!("slot {}.{}: a name starting with `__` is reserved for the runtime's own storage (state machine instances live under `__sm_…`) — rename the slot", cell.node.name, sl.node.name),
                        span: sl.span,
                    });
                }
            }
        }
        // `Store.config.get(k)` from another cell passed check and raised
        // "undefined variable: Store" at run time: a cell's memory is its own
        {
            let slots_of: std::collections::HashMap<String, Vec<String>> = program.cells.iter().map(|c| (c.node.name.clone(), c.node.sections.iter().filter_map(|s| match &s.node {
                Section::Memory(m) => Some(m.slots.iter().map(|sl| sl.node.name.clone()).collect::<Vec<_>>()),
                _ => None,
            }).flatten().collect())).collect();
            // a test rule naming `Store.config`: tests reach slots by their
            // bare name (it raised "undefined variable: Store" after check ✓)
            for cell in program.cells.iter().filter(|c| c.node.kind == CellKind::Test) {
                for sec in &cell.node.sections {
                    let Section::Rules(rules) = &sec.node else { continue };
                    for rule in &rules.rules {
                        let e = match &rule.node {
                            Rule::Assert(e) | Rule::AssertFails(e) | Rule::AssertFailsMatching(e, _) => e,
                            // a property's `ensures` body too (an undefined
                            // function there surfaced only at `soma test`)
                            Rule::Property { body, .. } => body,
                            Rule::Let { value, .. } => value,
                            _ => continue,
                        };
                        let mut hit: Option<(String, String)> = None;
                        literals::for_each_in_expr(&e.node, &mut |x| if let Expr::FieldAccess { target, field } = x {
                            if let Expr::Ident(c) = &target.node {
                                if slots_of.get(c).map_or(false, |v| v.contains(field)) { hit = Some((c.clone(), field.clone())); }
                            }
                        });
                        if let Some((c, f)) = hit {
                            self.errors.push(CheckError::Static {
                                kind: "foreign_slot",
                                message: format!("in a test cell a slot is named without its cell: write `{}` (not `{}.{}`) — test rules read every cell's slots by their bare name", f, c, f),
                                span: rule.span,
                            });
                        }
                    }
                }
            }
            // (interpolation segments exposed: `"{Store.secret}"` too)
            let exposed = crate::checker::desugar::expose_for_analysis(program);
            for cell in &exposed.cells {
                for sec in &cell.node.sections {
                    let body = match &sec.node {
                        Section::OnSignal(on) => &on.body,
                        Section::Every(e) | Section::After(e) => &e.body,
                        _ => continue,
                    };
                    let mut hits: Vec<(String, String)> = Vec::new();
                    literals::for_each_expr(body, &mut |e| {
                        let pair = match e {
                            Expr::FieldAccess { target, field } => match &target.node { Expr::Ident(c) => Some((c.clone(), field.clone())), _ => None },
                            // `Store["secret"]`
                            Expr::Index { target, index } => match (&target.node, &index.node) {
                                (Expr::Ident(c), Expr::Literal(Literal::String(f))) => Some((c.clone(), f.clone())),
                                _ => None,
                            },
                            _ => None,
                        };
                        if let Some((c, field)) = pair {
                            if c != cell.node.name && slots_of.get(&c).map_or(false, |v| v.contains(&field)) && !hits.contains(&(c.clone(), field.clone())) {
                                hits.push((c, field));
                            }
                        }
                    });
                    for (c, f) in hits {
                        let span = literals::stmt_with_expr(body, &mut |e| match e {
                            Expr::FieldAccess { target, field } => matches!(&target.node, Expr::Ident(x) if *x == c) && *field == f,
                            Expr::Index { target, index } => matches!((&target.node, &index.node), (Expr::Ident(x), Expr::Literal(Literal::String(y))) if *x == c && *y == f),
                            _ => false,
                        }).unwrap_or(sec.span);
                        self.errors.push(CheckError::Static {
                            kind: "foreign_slot",
                            message: format!("`{}.{}` reads the memory of another cell — a cell's slots are private to it (this raises \"undefined variable: {}\" at run time); add a handler to {} that returns what you need (`on get_{}(k: String) {{ return {}.get(k) }}`) and call `{}.get_{}(k)`", c, f, c, c, f, f, c, f),
                            span,
                        });
                    }
                }
            }
        }
        // a transition guard is a CONDITION: a think(), a slot write or a
        // handler call in it ran on every transition() and no analysis saw
        // it (false termination / cost / invariant proofs); an undefined
        // function in it passed check
        {
            let handlers: std::collections::HashSet<String> = program.cells.iter().flat_map(|c| c.node.sections.iter().filter_map(|s| match &s.node {
                Section::OnSignal(on) => Some(on.signal_name.clone()),
                _ => None,
            })).collect();
            let builtins = names::builtin_names();
            for cell in &program.cells {
                for sec in &cell.node.sections {
                    let Section::State(sm) = &sec.node else { continue };
                    for t in &sm.transitions {
                        let Some(g) = &t.node.guard else { continue };
                        let mut bad: Option<String> = None;
                        desugar::for_each_deep(&g.node, &mut |e| {
                            if bad.is_some() { return; }
                            match e {
                                Expr::FnCall { name, .. } if handlers.contains(name) => bad = Some(format!("calls the handler `{}`", name)),
                                Expr::FnCall { name, .. } if names::EFFECT_BUILTINS.contains(&name.as_str()) || names::IO_BUILTINS.contains(&name.as_str()) => bad = Some(format!("calls {}()", name)),
                                Expr::MethodCall { method, .. } if names::EFFECT_BUILTINS.contains(&method.as_str()) || names::IO_BUILTINS.contains(&method.as_str()) => bad = Some(format!("calls .{}()", method)),
                                Expr::FnCall { name, .. } if !builtins.contains(name.as_str()) && !name.starts_with(|c: char| c.is_uppercase()) => bad = Some(format!("calls `{}`, which is not a builtin (undefined function)", name)),
                                Expr::MethodCall { method, .. } if matches!(method.as_str(), "set" | "put" | "delete" | "remove" | "push" | "append" | "clear") || handlers.contains(method) =>
                                    bad = Some(format!("calls .{}()", method)),
                                _ => {}
                            }
                        });
                        // a statement in a block of the guard (`all(q => { hits["g"] = 9  true })`)
                        if bad.is_none() {
                            literals::for_each_stmt_in_expr(&g.node, &mut |st| if bad.is_none() {
                                match st {
                                    Statement::IndexSet { name, .. } => bad = Some(format!("writes `{}[…]`", name)),
                                    Statement::Assign { name, .. } if name.contains('.') => bad = Some(format!("assigns `{}`", name)),
                                    Statement::Emit { signal_name, .. } => bad = Some(format!("emits `{}`", signal_name)),
                                    Statement::MethodCall { target, method, .. } => bad = Some(format!("calls {}.{}()", target, method)),
                                    _ => {}
                                }
                            });
                        }
                        if let Some(what) = bad {
                            self.errors.push(CheckError::Static {
                                kind: "guard_effect",
                                message: format!("the guard of {} -> {} {} — a guard is a condition over the calling handler's locals: it cannot call handlers, think(), or write slots (it would run on every transition(), unseen by termination, cost and invariant proofs); compute the value in the handler before transition() and test that local in the guard", t.node.from, t.node.to, what),
                                span: g.span,
                            });
                        }
                    }
                }
            }
        }
        // `delegate("Nope", "x", 1)` with literal names passed check and
        // raised "no handler found" at run time (a bare call is checked)
        {
            let defs: std::collections::HashMap<String, Vec<String>> = program.cells.iter().map(|c| (c.node.name.clone(), c.node.sections.iter().filter_map(|s| match &s.node {
                Section::OnSignal(on) => Some(on.signal_name.clone()),
                _ => None,
            }).collect())).collect();
            // and the argument counts each accepts (`delegate("A", "h", 1)`
            // for `on h(x, y)` raised "expected 2 arguments" at run time)
            let arities: std::collections::HashMap<(String, String), Vec<usize>> = program.cells.iter().flat_map(|c| c.node.sections.iter().filter_map(move |s| match &s.node {
                Section::OnSignal(on) => Some(((c.node.name.clone(), on.signal_name.clone()), crate::ast::accepted_arities(&on.params).into_iter().collect::<Vec<usize>>())),
                _ => None,
            })).collect();
            for cell in &program.cells {
                for sec in &cell.node.sections {
                    let body = match &sec.node {
                        Section::OnSignal(on) => &on.body,
                        Section::Every(e) | Section::After(e) => &e.body,
                        _ => continue,
                    };
                    let mut bad: Vec<(bool, String)> = Vec::new();
                    let mut at: Vec<Span> = Vec::new();
                    literals::for_each_expr(body, &mut |e| if let Expr::FnCall { name, args } = e {
                        if name == "delegate" && args.len() >= 2 {
                            if let (Expr::Literal(Literal::String(c)), Expr::Literal(Literal::String(h))) = (&args[0].node, &args[1].node) {
                                // a cell of another file composed at run time
                                // is legitimate: a warning; a missing handler
                                // of a cell this program defines is an error
                                let msg = match defs.get(c) {
                                    // `"{c}"` is computed at run time: the proofs read it
                                    // as a fixed (missing) cell and proved what the call
                                    // broke — write the expression itself
                                    None if c.contains('{') => Some((true, format!("delegate(\"{}\", \"{}\", …): an interpolated cell name is computed at run time — pass the expression (`delegate(c, \"{}\", …)`) so the analyses treat it as a computed target", c, h, h))),
                                    None => Some((false, format!("delegate(\"{}\", \"{}\", …): no cell named {} in this program — it raises \"no handler found\" unless that cell is loaded beside it", c, h, c))),
                                    Some(hs) if !hs.contains(h) => Some((true, format!("delegate(\"{}\", \"{}\", …): cell {} has no handler '{}'", c, h, c, h))),
                                    _ => match arities.get(&(c.clone(), h.clone())) {
                                        Some(ok) if !ok.is_empty() && !ok.contains(&(args.len() - 2)) => Some((true, format!(
                                            "delegate(\"{}\", \"{}\", …) passes {} argument{}, but {}.{} takes {}",
                                            c, h, args.len() - 2, if args.len() == 3 { "" } else { "s" }, c, h,
                                            { let mut v = ok.clone(); v.sort(); v.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(" or ") }))),
                                        _ => None,
                                    },
                                };
                                if let Some(m) = msg { if !bad.contains(&m) { bad.push(m); at.push(args[0].span); } }
                            }
                        }
                    });
                    for ((err, m), span) in bad.into_iter().zip(at) {
                        if err { self.errors.push(CheckError::Static { kind: "undefined_delegate", message: m, span }); }
                        else { self.warnings.push(CheckWarning::HabitWarning { message: m, span }); }
                    }
                }
            }
        }
        // `think(p, map("schema", …))`: an unknown option in a literal map
        // passed check and raised at run time
        for cell in &program.cells {
            for sec in &cell.node.sections {
                let body = match &sec.node {
                    Section::OnSignal(on) => &on.body,
                    Section::Every(e) | Section::After(e) => &e.body,
                    _ => continue,
                };
                // (the option / tool name, the span of its literal)
                let mut bad: Vec<(String, Span)> = Vec::new();
                let tools: Vec<String> = cell.node.sections.iter().filter_map(|s| match &s.node {
                    Section::Face(f) => Some(f.declarations.iter().filter_map(|d| match &d.node { FaceDecl::Tool(t) => Some(t.name.clone()), _ => None }).collect::<Vec<_>>()),
                    _ => None,
                }).flatten().collect();
                let mut not_tools: Vec<(String, Span)> = Vec::new();
                literals::for_each_expr(body, &mut |e| if let Expr::FnCall { name, args } = e {
                    if matches!(name.as_str(), "think" | "think_json") {
                        for a in args {
                            if let Expr::FnCall { name: m, args: kv } = &a.node {
                                if m == "map" {
                                    for k in kv.iter().step_by(2) {
                                        let ksp = k.span;
                                        if let Expr::Literal(Literal::String(k)) = &k.node {
                                            // `as`: think_json's typed answer (3.0)
                                            let known = matches!(k.as_str(), "max_tokens" | "timeout" | "timeout_ms" | "max_rounds" | "tools_allowed" | "requires") || (k == "as" && name == "think_json");
                                            if !known && !bad.iter().any(|(b, _)| b == k) { bad.push((k.clone(), ksp)); }
                                        }
                                    }
                                    // `tools_allowed: ["admin"]` naming a handler that is
                                    // not a face tool allowed nothing, silently
                                    for pair in kv.chunks(2) {
                                        if let [k, v] = pair {
                                            if matches!(&k.node, Expr::Literal(Literal::String(k)) if k == "tools_allowed") {
                                                if let Expr::ListLiteral(items) = &v.node {
                                                    for it in items {
                                                        if let Expr::Literal(Literal::String(t)) = &it.node {
                                                            if !tools.contains(t) && !not_tools.iter().any(|(n, _)| n == t) { not_tools.push((t.clone(), it.span)); }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                });
                for (t, span) in not_tools {
                    self.errors.push(CheckError::Static { kind: "think_option", message: format!("tools_allowed names \"{}\", which is not a tool of {} — declare it in the face (`tool {}(…) -> … \"what it does\"`) or drop it", t, cell.node.name, t), span });
                }
                for (k, span) in bad {
                    self.errors.push(CheckError::Static { kind: "think_option", message: format!("\"{}\" is not a think() option — the options are max_tokens, max_rounds, timeout (ms), tools_allowed and requires; a typed answer is think_json(prompt, map(\"as\", \"TypeName\"))", k), span });
                }
            }
        }
        // a handler named `transition` / `approve` / `fail` … replaced the
        // builtin in EVERY cell (bare calls resolve to a handler first): an
        // imported `on transition(id, to) { log }` turned every interlock
        // into a no-op while verify still proved the edges
        // (the builtins a proof or a safety gate rests on)
        const RESERVED: &[&str] = &["transition", "approve", "fail", "get_status", "has_state", "valid_transitions",
            "think", "think_json", "set_budget", "tokens_used"];
        // (interior cells too: `on transition` in one hid every transition of the program from the proofs)
        let mut reserved_cells: Vec<(&CellDef, Span)> = Vec::new();
        fn gather<'p>(cells: &'p [Spanned<CellDef>], out: &mut Vec<(&'p CellDef, Span)>) {
            for c in cells {
                out.push((&c.node, c.span));
                for s in &c.node.sections { if let Section::Interior(i) = &s.node { gather(&i.cells, out); } }
            }
        }
        gather(&program.cells, &mut reserved_cells);
        for cell in reserved_cells.iter().map(|(c, sp)| Spanned::new((*c).clone(), *sp)) {
            let cell = &cell;
            for sec in &cell.node.sections {
                if let Section::OnSignal(on) = &sec.node {
                    if RESERVED.contains(&on.signal_name.as_str()) {
                        self.errors.push(CheckError::Static {
                            kind: "reserved_handler",
                            message: format!("a handler cannot be named `{}`: it would replace the builtin {}() for every bare call in the program (state machines, approvals and errors included) — rename it (`on {}_{}(…)`)", on.signal_name, on.signal_name, on.signal_name, cell.node.name.to_lowercase()),
                            span: sec.span,
                        });
                    }
                }
            }
        }
        // a `cell property` whose `implies` / `contradicts` / `requires`
        // names a property nothing defines: the rule silently never applies,
        // so `implies [persistant]` gave the slot no persistence at all
        {
            for cell in &program.cells {
                if cell.node.kind != CellKind::Property { continue }
                for sec in &cell.node.sections {
                    let Section::Rules(rules) = &sec.node else { continue };
                    for rule in &rules.rules {
                        let (verb, names) = match &rule.node {
                            Rule::Implies(n) => ("implies", n),
                            Rule::Contradicts(n) => ("contradicts", n),
                            Rule::Requires(n) => ("requires", n),
                            _ => continue,
                        };
                        for name in names {
                            if self.registry.is_known_property(name) { continue }
                            let known: Vec<String> = self.registry.properties.keys().cloned().collect();
                            self.warnings.push(CheckWarning::UnknownPropertyRef {
                                property: name.clone(),
                                in_property: cell.node.name.clone(),
                                rule: verb,
                                near: names::suggest(name, known.iter()),
                                span: rule.span,
                            });
                        }
                    }
                }
            }
        }
        // `buffer`, `hashmap`, `strbuf` and their operations exist only
        // inside a [native] handler, so a handler may carry one of those
        // names — and then the SAME call text means two things: inside
        // [native] it is the primitive, everywhere else it is the handler.
        // Both compiled, silently, and renaming a handler to `buffer` made
        // every native call stop reaching it.
        {
            let defined: std::collections::HashSet<String> = names::collect_cells(program)
                .iter()
                .flat_map(|c| c.sections.iter().filter_map(|s| match &s.node {
                    Section::OnSignal(on) => Some(on.signal_name.clone()),
                    _ => None,
                }))
                .collect();
            let native_only = names::native_only_names();
            for cell in names::collect_cells(program) {
                for sec in &cell.sections {
                    let Section::OnSignal(on) = &sec.node else { continue };
                    if !on.properties.iter().any(|p| p == "native") { continue }
                    let mut clash: Option<String> = None;
                    let body = &on.body;
                    literals::for_each_expr(&on.body, &mut |e| {
                        if let Expr::FnCall { name, .. } = e {
                            if clash.is_none()
                                && native_only.contains(name.as_str())
                                && defined.contains(name)
                            {
                                clash = Some(name.clone());
                            }
                        }
                    });
                    if let Some(name) = clash {
                        self.errors.push(CheckError::Static {
                            kind: "native_primitive_shadowed",
                            message: format!(
                                "`{name}(…)` in the [native] handler `{}` is the primitive, not the handler `{name}` this program defines — the same call in an interpreted handler goes to the handler, so one name means two things. Rename the handler (`on {name}_of(…)`)",
                                on.signal_name
                            ),
                            span: literals::call_site(body, &name).unwrap_or(sec.span),
                        });
                    }
                }
            }
        }
        // `transition()` in a cell with no state machine: it moved the
        // program's only machine unseen by refinement, think-isolation and
        // the guard rule (or raised at run time with several machines)
        {
            let has_machine = |c: &CellDef| c.sections.iter().any(|s| matches!(s.node, Section::State(_)));
            let machines = program.cells.iter().filter(|c| has_machine(&c.node)).count();
            let any_machine = machines > 0;
            // with exactly ONE machine the runtime moves it (and verify now
            // models those calls); with none or several it can only fail
            for cell in program.cells.iter().filter(|c| machines != 1 && matches!(c.node.kind, CellKind::Cell | CellKind::Agent) && !has_machine(&c.node)) {
                for sec in &cell.node.sections {
                    let body = match &sec.node {
                        Section::OnSignal(on) => &on.body,
                        Section::Every(e) | Section::After(e) => &e.body,
                        _ => continue,
                    };
                    // get_status / has_state / valid_transitions read the same
                    // machine and failed the same way ("no state machine found")
                    let mut hit: Option<String> = None;
                    literals::for_each_expr(body, &mut |e| if let Expr::FnCall { name, .. } = e {
                        if hit.is_none() && matches!(name.as_str(), "transition" | "get_status" | "has_state" | "valid_transitions") { hit = Some(name.clone()); }
                    });
                    if let Some(f) = hit {
                        self.errors.push(CheckError::Static {
                            kind: "transition_no_machine",
                            message: if any_machine {
                                format!("cell {} calls {}() but has no state machine, and the program has {} — it reads the machine of the CALLING cell: call a handler of the cell that owns the machine", cell.node.name, f, if machines > 1 { "several" } else { "none" })
                            } else {
                                format!("cell {} calls {}() but the program declares no state machine", cell.node.name, f)
                            },
                            span: literals::call_site(body, &f).unwrap_or(sec.span),
                        });
                    }
                }
            }
        }
        // an undefined function in a test rule passed check and failed only
        // when the test ran
        {
            let mut defined: std::collections::HashSet<String> = std::collections::HashSet::new();
            for c in &program.cells {
                for s in &c.node.sections {
                    if let Section::OnSignal(on) = &s.node { defined.insert(on.signal_name.clone()); }
                }
                // a state of the law is read from a test by its name (`maps`)
                for m in &c.node.maps { defined.insert(m.node.state.clone()); }
            }
            let builtins = names::builtin_names();
            for cell in program.cells.iter().filter(|c| c.node.kind == CellKind::Test) {
                for sec in &cell.node.sections {
                    let Section::Rules(rules) = &sec.node else { continue };
                    let mut lets: std::collections::HashSet<String> = std::collections::HashSet::new();
                    for rule in &rules.rules {
                        if let Rule::Let { name, .. } = &rule.node { lets.insert(name.clone()); }
                        let e = match &rule.node {
                            Rule::Assert(e) | Rule::AssertFails(e) | Rule::AssertFailsMatching(e, _) => e,
                            // a property's `ensures` body too (an undefined
                            // function there surfaced only at `soma test`)
                            Rule::Property { body, .. } => body,
                            Rule::Let { value, .. } => value,
                            _ => continue,
                        };
                        let mut params: std::collections::HashSet<String> = std::collections::HashSet::new();
                        literals::for_each_in_expr(&e.node, &mut |x| match x {
                            Expr::Lambda { param, .. } | Expr::LambdaBlock { param, .. } => { params.insert(param.clone()); }
                            _ => {}
                        });
                        let mut bad: Option<String> = None;
                        literals::for_each_in_expr(&e.node, &mut |x| if let Expr::FnCall { name, .. } = x {
                            if bad.is_none() && !defined.contains(name) && !builtins.contains(name.as_str()) && !lets.contains(name)
                                && !params.contains(name) && !name.starts_with(|c: char| c.is_uppercase()) && name != "_coalesce" {
                                bad = Some(name.clone());
                            }
                        });
                        if let Some(n) = bad {
                            let near = names::suggest(&n, defined.iter()).map(|s| format!(" (did you mean '{}'?)", s)).unwrap_or_default();
                            self.errors.push(CheckError::Static {
                                kind: "undefined_function",
                                message: format!("test rule calls undefined function '{}'{} — no cell defines a handler of that name and it is not a builtin", n, near),
                                span: rule.span,
                            });
                        }
                    }
                }
            }
        }
        // `assert_fails transition(id, "x")` in a program with several
        // machines raised "which machine?" (kind type) and passed for the
        // wrong reason; a test names the machine by calling its cell's handler
        {
            let machines = program.cells.iter().filter(|c| c.node.sections.iter().any(|s| matches!(s.node, Section::State(_)))).count();
            if machines > 1 {
                for cell in program.cells.iter().filter(|c| c.node.kind == CellKind::Test) {
                    for sec in &cell.node.sections {
                        let Section::Rules(rules) = &sec.node else { continue };
                        for rule in &rules.rules {
                            let e = match &rule.node {
                                Rule::Assert(e) | Rule::AssertFails(e) | Rule::AssertFailsMatching(e, _) => e,
                                Rule::Property { body, .. } => body,
                                Rule::Let { value, .. } => value,
                                _ => continue,
                            };
                            let mut hit = false;
                            literals::for_each_in_expr(&e.node, &mut |x| if let Expr::FnCall { name, .. } = x {
                                if matches!(name.as_str(), "transition" | "get_status" | "has_state" | "valid_transitions") { hit = true; }
                            });
                            if hit {
                                self.errors.push(CheckError::Static {
                                    kind: "test_machine_ambiguous",
                                    message: "a test rule calls transition() / get_status() directly, but the program has several state machines — it cannot tell which one (and `assert_fails` would pass on that error): call a handler of the cell that owns the machine, and write `assert_fails … matching \"invalid_transition\"`".to_string(),
                                    span: rule.span,
                                });
                            }
                        }
                    }
                }
            }
        }
        // `on ws` is served only from the cell that owns `request` (another
        // cell's ran never, port+1 was not even opened), and a frame is text
        {
            let owner = program.cells.iter().find(|c| c.node.sections.iter().any(|s| matches!(&s.node, Section::OnSignal(on) if on.signal_name == "request"))).map(|c| c.node.name.clone());
            for cell in program.cells.iter().filter(|c| matches!(c.node.kind, CellKind::Cell | CellKind::Agent)) {
                for sec in &cell.node.sections {
                    let Section::OnSignal(on) = &sec.node else { continue };
                    if on.signal_name != "ws" { continue; }
                    if let Some(o) = &owner {
                        if *o != cell.node.name {
                            self.errors.push(CheckError::Static { kind: "ws_placement", message: format!("`on ws` of cell {} never runs: `soma serve` serves the cell that owns `request` ({}) — move `on ws` there", cell.node.name, o), span: sec.span });
                        }
                    }
                    if let Some(p) = on.params.first() {
                        if !matches!(&p.ty.node, TypeExpr::Simple(t) if t == "String" || t == "Any") {
                            self.errors.push(CheckError::Static { kind: "ws_placement", message: "`on ws(msg: String)`: a WebSocket frame arrives as text — parse it with from_json(msg)".to_string(), span: sec.span });
                        }
                    }
                }
            }
        }
        // an invariant is a condition: `invariant vals` / `invariant vals - 3`
        // were truthiness (5 accepted, 0 refused) and verify suggested
        // `require v - 3 else …`, itself invalid
        for cell in &program.cells {
            for sec in &cell.node.sections {
                let Section::Memory(m) = &sec.node else { continue };
                for inv in &m.invariants {
                    let not_bool = match &inv.node {
                        Expr::Ident(_) | Expr::Literal(Literal::Int(_) | Literal::Float(_) | Literal::String(_) | Literal::BigInt(_)) => true,
                        Expr::BinaryOp { op, .. } => !matches!(op, BinOp::And | BinOp::Or),
                        _ => false,
                    };
                    if not_bool {
                        self.errors.push(CheckError::Static {
                            kind: "invariant_not_bool",
                            message: format!("invariant `{}` is not a condition — compare it (`{} >= 0`, `size <= 100`)", crate::ast::render_expr(&inv.node), crate::ast::render_expr(&inv.node)),
                            span: inv.span,
                        });
                    }
                }
            }
        }
        // `every 0ms` ran its body back to back (77,865 commits in 3 s)
        for cell in &program.cells {
            for sec in &cell.node.sections {
                if let Section::Every(e) = &sec.node {
                    if e.interval_ms == 0 {
                        self.errors.push(CheckError::Static {
                            kind: "every_zero",
                            message: "`every 0ms` would run its body back to back, forever — give it a period of at least 1ms".to_string(),
                            span: sec.span,
                        });
                    }
                }
            }
        }
        for cell in &program.cells {
            // `cell test T { }` ran "0 tests: 0 passed" and exited 0
            if cell.node.kind == CellKind::Test && !cell.node.sections.iter().any(|s| matches!(s.node, Section::Rules(_))) {
                self.errors.push(CheckError::Static {
                    kind: "empty_test_cell",
                    message: format!("test cell '{}' has no `rules {{ }}` block — it would run zero assertions and pass", cell.node.name),
                    span: cell.span,
                });
            }
            // Skip meta-cells (they define the language, not the program)
            if cell.node.kind != CellKind::Cell && cell.node.kind != CellKind::Agent {
                continue;
            }
            self.check_cell(&cell.node);
        }
        self.check_types(program);
    }

    /// 3.0: static types for expressions (checker/types.rs). An issue at a
    /// position another check already reported is not repeated.
    fn check_types(&mut self, program: &Program) {
        let edition = self.edition();
        if let Some(e) = self.manifest.and_then(|m| m.package.edition.as_ref()) {
            if !crate::pkg::manifest::EDITIONS.contains(&e.as_str()) {
                self.errors.push(CheckError::Static {
                    kind: "edition",
                    message: format!("soma.toml: edition = \"{}\" is not an edition this toolchain knows — the editions are {}", e,
                        crate::pkg::manifest::EDITIONS.iter().map(|x| format!("\"{x}\"")).collect::<Vec<_>>().join(", ")),
                    span: Span { start: 0, end: 0 },
                });
            }
        }
        // 3.0: an untrusted value (a model's answer, an HTTP reply) that
        // decides a state, a URL, a file or a budget without a check
        // (on the program with method / pipe / `std.` forms made explicit:
        // `q.think()` and `id.transition(d)` are the same source and sink)
        for issue in taint::check_program(&desugar::expose_for_analysis(program)) {
            if edition.as_str() >= "2027" {
                self.errors.push(CheckError::Static { kind: "untrusted_value", message: issue.message, span: issue.span });
            } else {
                self.warnings.push(CheckWarning::TypeAdvisory { message: format!("{} (an error in edition 2027)", issue.message), span: issue.span });
            }
        }
        // what the nominal pass found before the program was erased
        for i in &program.nominal_issues {
            if i.advisory {
                self.warnings.push(CheckWarning::TypeAdvisory { message: i.message.clone(), span: i.span });
            } else {
                self.errors.push(CheckError::Static { kind: "nominal_mismatch", message: i.message.clone(), span: i.span });
            }
        }
        let types = types::Program2::new(program, edition.as_str() >= "2027");
        for cell in &program.cells {
            for issue in types.check_cell(&cell.node) {
                let seen = self.errors.iter().any(|e| e.span().map_or(false, |s| s.start == issue.span.start));
                if seen { continue; }
                if issue.advisory {
                    self.warnings.push(CheckWarning::TypeAdvisory { message: issue.message, span: issue.span });
                } else {
                    self.errors.push(CheckError::Static { kind: issue.kind, message: issue.message, span: issue.span });
                }
            }
        }
    }

    fn check_cell(&mut self, cell: &CellDef) {
        // 1. Structural checks
        self.check_structure(cell);
        self.check_face_return_literals(cell);
        self.check_lambda_self_reference(cell);
        self.check_native_vocabulary(cell);
        for issue in literals::check_cell(cell) {
            self.errors.push(CheckError::Static { kind: issue.kind, message: issue.message, span: issue.span });
        }

        // 2. Property checks (data-driven from registry)
        let mut prop_checker = PropertyChecker::new(self.registry);
        for section in &cell.sections {
            if let Section::Memory(ref mem) = section.node {
                for slot in &mem.slots {
                    prop_checker.check_slot(&slot.node, slot.span);
                }
            }
        }
        for section in &cell.sections {
            if let Section::State(ref sm) = section.node {
                properties::check_state_machine_properties(sm, &mut prop_checker.errors);
            }
            // a `memory:` the budget parser cannot read was indistinguishable
            // from declaring none: the proof was silently skipped and `soma
            // check` said nothing, while deploy wrote the string out verbatim
            if let Section::Scale(ref sc) = section.node {
                if let Some(m) = sc.memory.as_ref() {
                    if budget::parse_budget_bytes(m).is_none() {
                        prop_checker.errors.push(CheckError::Static {
                            kind: "scale_memory",
                            message: format!(
                                "scale memory \"{}\" in cell '{}' is not a size — no budget is proven and deploy writes it out as it stands. Write a number with an optional unit: 512Mi, 8Gi, 1Ti, 256K, 2G or plain bytes",
                                m, cell.name
                            ),
                            span: section.span,
                        });
                    }
                }
            }
        }
        self.errors.extend(prop_checker.errors);
        self.warnings.extend(prop_checker.warnings);

        // interior timers (never scheduled) and the runtime section's
        // start / connect names and signal arguments
        for issue in runtime_section::check_cell(cell) {
            self.errors.push(CheckError::Static { kind: issue.kind, message: issue.message, span: issue.span });
        }

        // 3. Signal checks within interior
        for section in &cell.sections {
            if let Section::Interior(ref interior) = section.node {
                let mut sig_checker = SignalChecker::new();
                // (the interior of an interior cell is never started: its parent's
                // events reach nothing there — `soma run` starts the interior of
                // a top-level cell only)
                if self.interior_depth > 0 {
                    self.warnings.push(CheckWarning::FrameWarning { message: format!("the interior of `{}`, itself an interior cell, never runs — `soma run` starts the interior of a top-level cell only: move these cells up a level", cell.name), span: section.span });
                    sig_checker.check_interior(None, &interior.cells);
                } else {
                    sig_checker.check_interior(Some(cell), &interior.cells);
                }
                self.errors.extend(sig_checker.errors);
                self.warnings.extend(sig_checker.warnings);

                // 4. Recurse into children
                self.interior_depth += 1;
                for child in &interior.cells {
                    if child.node.kind == CellKind::Cell {
                        self.check_cell(&child.node);
                    }
                }
                self.interior_depth -= 1;
            }
        }

        // 4b. V1.6: enforce [deterministic] handler contracts.
        for section in &cell.sections {
            if let Section::OnSignal(ref handler) = section.node {
                if handler.properties.iter().any(|p| p == "deterministic") {
                    // on the analysis form: `"{random()}"`, `x.roll()` and
                    // `p.think()` call what they hide
                    let exposed = desugar::expose_handler(handler, cell, &self.analysis_names);
                    let errs = determinism::check_deterministic_handler(&exposed, cell, &self.analysis_cells);
                    for e in errs {
                        self.errors.push(CheckError::DeterminismViolation {
                            message: e.to_string(),
                            span: section.span,
                        });
                    }
                }
            }
        }

        // 4d. V1.6: cost-budget proof. Walks think()/http_*/loop sites
        // and proves peak ≤ declared. Advisory if any think() is unbounded.
        let analysis_cell = self.analysis_cells.get(&cell.name).cloned().unwrap_or_else(|| cell.clone());
        for finding in cost::check_cell(&analysis_cell, self.manifest, &self.all_handlers) {
            match finding {
                cost::CostFinding::Exceeded { .. } => {
                    self.errors.push(CheckError::CostExceeded {
                        message: finding.to_string(),
                        span: Span::new(0, 0),
                    });
                }
                cost::CostFinding::Advisory { .. } => {
                    // a DECLARED bound that cannot be proven is a failed
                    // promise, not a note: a CI gate on the exit code let
                    // an unbounded think() through
                    self.errors.push(CheckError::Static {
                        kind: "cost_unprovable",
                        message: format!("{} — give every think() a literal max_tokens and every loop around it a literal bound, or remove the cost declaration", finding),
                        span: Span::new(0, 0),
                    });
                }
                // …but not over holes that may call something: a body to
                // come may call think() as its frame allows, any number of times
                cost::CostFinding::Proven { .. } if self.calling_holes > 0 => {
                    self.warnings.push(CheckWarning::FrameWarning {
                        message: format!("cost: the bound of `{}` is not proven yet — {} hole{} of the program may call or emit, and a body to come spends what its frame allows. It is judged when they have bodies", cell.name, self.calling_holes, if self.calling_holes == 1 { "" } else { "s" }),
                        span: Span::new(0, 0),
                    });
                }
                cost::CostFinding::Proven { .. } => {
                    self.warnings.push(CheckWarning::CostProven {
                        message: finding.to_string(),
                        span: Span::new(0, 0),
                    });
                }
            }
        }

        // 4c. V1.6: model capability contracts on think(..., map("requires", [...])).
        // (on the cell with its hidden calls and its `runtime { }` made explicit)
        for e in capabilities::check_cell(&analysis_cell, self.manifest) {
            // Locate the span as the cell's first OnSignal section (best effort).
            let span = cell.sections.iter()
                .find_map(|s| match &s.node {
                    Section::OnSignal(h) if h.signal_name == e.handler_name => Some(s.span),
                    _ => None,
                })
                .unwrap_or(Span::new(0, 0));
            self.errors.push(CheckError::ModelCapabilityMissing {
                message: e.to_string(),
                span,
            });
        }

        // 5. Verify face contracts: signals have handlers, param counts match
        self.check_face_contracts(cell);

        // 6. Verify structural promises
        self.check_promises(cell);

        // 7. Run custom checkers from registry
        self.run_custom_checkers(cell);

        // 8. Verify scale section
        self.check_scale(cell);

        // 9. Agent-specific checks
        if cell.kind == CellKind::Agent {
            self.check_agent_contracts(cell);
        }

        // 10. Memory-budget proof obligation (V1.4).
        // If the cell declares scale { memory: "..." }, the budget
        // checker either proves the bound, fails, or downgrades to
        // an advisory if a handler calls an unbounded builtin.
        self.check_memory_budget(cell);

        // 11. Aggregate budget for interior children (V1.4).
        // Interior cells run in the same process as their parent.
        // The parent's declared budget must cover the sum of its own
        // peak plus all children's peaks. Children's own budgets are
        // sub-budgets within the parent's total.
        self.check_aggregate_budget(cell);
    }

    fn check_aggregate_budget(&mut self, cell: &CellDef) {
        // Only applies if the parent declares a budget AND has interior children.
        let parent_budget_bytes = cell.sections.iter().find_map(|s| {
            if let Section::Scale(ref sc) = s.node {
                sc.memory.as_ref().and_then(|m| budget::parse_budget_bytes(m))
            } else {
                None
            }
        });
        let parent_budget_bytes = match parent_budget_bytes {
            Some(b) => b,
            None => return,
        };

        let mut children: Vec<(String, budget::BudgetReport)> = Vec::new();
        for section in &cell.sections {
            if let Section::Interior(ref interior) = section.node {
                for child in &interior.cells {
                    if child.node.kind == CellKind::Cell || child.node.kind == CellKind::Agent {
                        let report = budget::check_cell(&child.node);
                        children.push((child.node.name.clone(), report));
                    }
                }
            }
        }

        if children.is_empty() {
            return;
        }

        let parent_report = budget::check_cell(cell);

        // Aggregate = parent's own peak + sum of children's peaks.
        let mut aggregate = parent_report.total.clone();
        let mut any_unbounded = false;
        let mut child_summaries = Vec::new();

        for (name, child_report) in &children {
            match &child_report.total {
                budget::Cost::Bounded(n) => {
                    child_summaries.push(format!("{}: {}", name, budget::format_bytes(*n)));
                    aggregate = aggregate.plus(budget::Cost::bytes(*n));
                }
                budget::Cost::Unbounded(reasons) => {
                    any_unbounded = true;
                    child_summaries.push(format!("{}: unbounded", name));
                    aggregate = aggregate.plus(budget::Cost::unbounded(
                        format!("interior cell '{}' is unbounded", name)
                    ));
                    let _ = reasons; // suppress unused
                }
            }
        }

        match &aggregate {
            budget::Cost::Bounded(total) => {
                if *total > parent_budget_bytes {
                    let span = cell.sections.iter()
                        .find(|s| matches!(s.node, Section::Scale(_)))
                        .map(|s| s.span)
                        .unwrap_or_else(|| Span::new(0, 0));
                    self.errors.push(CheckError::BudgetExceeded {
                        cell: cell.name.clone(),
                        proven: budget::format_bytes(*total),
                        budget: budget::format_bytes(parent_budget_bytes),
                        breakdown: format!(
                            "parent {} + interior children [{}]",
                            budget::format_cost(&parent_report.total),
                            child_summaries.join(", ")
                        ),
                        span,
                    });
                } else {
                    self.warnings.push(CheckWarning::BudgetOk {
                        cell: format!("{} (aggregate with interior)", cell.name),
                        proven: budget::format_bytes(*total),
                        budget: budget::format_bytes(parent_budget_bytes),
                        breakdown: format!(
                            "parent {} + interior [{}]",
                            budget::format_cost(&parent_report.total),
                            child_summaries.join(", ")
                        ),
                    });
                }
            }
            budget::Cost::Unbounded(reasons) => {
                if any_unbounded {
                    self.warnings.push(CheckWarning::BudgetAdvisory {
                        cell: format!("{} (aggregate)", cell.name),
                        budget: budget::format_bytes(parent_budget_bytes),
                        bounded_portion: budget::format_cost(&parent_report.total),
                        unbounded_reasons: reasons.clone(),
                    });
                }
            }
        }
    }

    fn check_memory_budget(&mut self, cell: &CellDef) {
        let report = budget::check_cell(cell);
        match report.verdict() {
            budget::BudgetVerdict::NoBudgetDeclared => { /* opt-in: silent */ }
            budget::BudgetVerdict::Pass => {
                let proven = budget::format_cost(&report.total);
                let budget_str = report
                    .budget
                    .map(budget::format_bytes)
                    .unwrap_or_else(|| "?".to_string());
                let breakdown = format!(
                    "slots {} + max-handler {} + state {} + runtime {}",
                    budget::format_cost(&report.slot_sum),
                    budget::format_cost(&report.handler_max),
                    budget::format_cost(&report.sm_bound),
                    budget::format_bytes(report.runtime),
                );
                self.warnings.push(CheckWarning::BudgetOk {
                    cell: cell.name.clone(),
                    proven,
                    budget: budget_str,
                    breakdown,
                });
            }
            budget::BudgetVerdict::Fail => {
                let proven = budget::format_cost(&report.total);
                let budget_str = report
                    .budget
                    .map(budget::format_bytes)
                    .unwrap_or_else(|| "?".to_string());
                let breakdown = format!(
                    "slots {} + max-handler {} + state {} + runtime {}",
                    budget::format_cost(&report.slot_sum),
                    budget::format_cost(&report.handler_max),
                    budget::format_cost(&report.sm_bound),
                    budget::format_bytes(report.runtime),
                );
                let span = cell
                    .sections
                    .iter()
                    .find(|s| matches!(s.node, Section::Scale(_)))
                    .map(|s| s.span)
                    .unwrap_or_else(|| Span::new(0, 0));
                self.errors.push(CheckError::BudgetExceeded {
                    cell: cell.name.clone(),
                    proven,
                    budget: budget_str,
                    breakdown,
                    span,
                });
            }
            budget::BudgetVerdict::Advisory => {
                // Total is Unbounded — collect the reasons.
                let reasons: Vec<String> = match &report.total {
                    budget::Cost::Unbounded(rs) => rs.clone(),
                    _ => vec![],
                };
                // Compute the bounded portion (slots + state + runtime;
                // skip handler_max which is the unbounded one).
                let bounded_only = report
                    .slot_sum
                    .clone()
                    .plus(report.sm_bound.clone())
                    .plus(budget::Cost::bytes(report.runtime));
                let bounded_str = budget::format_cost(&bounded_only);
                let budget_str = report
                    .budget
                    .map(budget::format_bytes)
                    .unwrap_or_else(|| "?".to_string());
                self.warnings.push(CheckWarning::BudgetAdvisory {
                    cell: cell.name.clone(),
                    budget: budget_str,
                    bounded_portion: bounded_str,
                    unbounded_reasons: reasons,
                });
            }
        }
    }

    /// Verify agent cells have required structure
    fn check_agent_contracts(&mut self, cell: &CellDef) {
        // Agent cells SHOULD have a state machine (warning, not error — for flexibility)
        let has_state = cell.sections.iter().any(|s| matches!(s.node, Section::State(_)));
        if !has_state {
            self.warnings.push(CheckWarning::AgentMissingStateMachine {
                cell: cell.name.clone(),
                span: Span { start: 0, end: 0 },
            });
        }

        // Every tool declaration MUST have a matching handler
        for section in &cell.sections {
            if let Section::Face(face) = &section.node {
                for decl in &face.declarations {
                    if let FaceDecl::Tool(tool) = &decl.node {
                        let has_handler = cell.sections.iter().any(|s| {
                            if let Section::OnSignal(on) = &s.node {
                                on.signal_name == tool.name
                            } else { false }
                        });
                        if !has_handler {
                            self.errors.push(CheckError::MissingHandler {
                                cell: cell.name.clone(),
                                signal: format!("{} (tool)", tool.name),
                                span: decl.span,
                            });
                        }
                    }
                }
            }
        }
    }

    /// Verify face contracts: every declared signal has a handler with matching params
    fn check_face_contracts(&mut self, cell: &CellDef) {
        // Collect face signal declarations
        let mut face_signals: Vec<(&SignalDecl, Span)> = Vec::new();
        let mut face_awaits: Vec<(&AwaitDecl, Span)> = Vec::new();

        for section in &cell.sections {
            if let Section::Face(ref face) = section.node {
                for decl in &face.declarations {
                    match &decl.node {
                        FaceDecl::Signal(sig) => face_signals.push((sig, decl.span)),
                        FaceDecl::Await(aw) => face_awaits.push((aw, decl.span)),
                        _ => {}
                    }
                }
            }
        }

        // Collect handlers
        let handlers: Vec<(&OnSection, Span)> = cell.sections.iter()
            .filter_map(|s| {
                if let Section::OnSignal(ref on) = s.node { Some((on, s.span)) } else { None }
            })
            .collect();

        // Check: every face signal has a handler
        for (sig, span) in &face_signals {
            let handler = handlers.iter().find(|(h, _)| h.signal_name == sig.name);
            match handler {
                None => {
                    self.errors.push(CheckError::MissingHandler {
                        cell: cell.name.clone(),
                        signal: sig.name.clone(),
                        span: *span,
                    });
                }
                Some((h, _)) => {
                    // Check param count matches
                    if h.params.len() != sig.params.len() {
                        self.errors.push(CheckError::ParamCountMismatch {
                            cell: cell.name.clone(),
                            signal: sig.name.clone(),
                            expected: sig.params.len(),
                            actual: h.params.len(),
                            span: *span,
                        });
                    } else {
                        // …and each one, in order: `signal setup(capacity: Int,
                        // name: String)` over `on setup(name, capacity)` was
                        // published by describe and failed every caller
                        for (i, (fp, hp)) in sig.params.iter().zip(h.params.iter()).enumerate() {
                            let (ft, ht) = (crate::commands::describe::format_type(&fp.ty.node), crate::commands::describe::format_type(&hp.ty.node));
                            // positional: the TYPE at each position must agree
                            // (a face parameter's name is documentation)
                            // the NAME matters too: an HTTP JSON body and
                            // `soma describe` follow the face, the handler
                            // reads its own parameter names
                            if fp.name != hp.name {
                                self.warnings.push(CheckWarning::HabitWarning {
                                    message: format!("parameter {} of `{}`: the face calls it `{}`, the handler `{}` — an HTTP JSON body is matched by NAME (the handler's), and `soma describe` publishes the face's: use one name", i + 1, sig.name, fp.name, hp.name),
                                    span: *span,
                                });
                            }
                            if ft != ht && ft != "Any" && ht != "Any" {
                                self.errors.push(CheckError::Static {
                                    kind: "face_mismatch",
                                    message: format!("parameter {} of `{}`: the face declares `{}: {}` but the handler takes `{}: {}` — callers follow the face (describe publishes it); make them agree", i + 1, sig.name, fp.name, ft, hp.name, ht),
                                    span: *span,
                                });
                                break;
                            }
                        }
                    }
                }
            }
        }

        // Check: every await has a handler (warning, not error — might come via bus)
        for (aw, span) in &face_awaits {
            let has_handler = handlers.iter().any(|(h, _)| h.signal_name == aw.name);
            if !has_handler {
                self.warnings.push(CheckWarning::AwaitWithoutHandler {
                    cell: cell.name.clone(),
                    signal: aw.name.clone(),
                    span: *span,
                });
            }
        }
    }

    /// A promise built from structural predicates with `&&`, `||` and `!`:
    /// Some(holds), or None once an error has been reported for a part no
    /// check backs (an unknown predicate, a comparison, a quoted note).
    fn eval_promise(&mut self, cell: &CellDef, c: &Spanned<Constraint>) -> Option<bool> {
        match &c.node {
            Constraint::Predicate { name, .. } => self.eval_promise_predicate(cell, name, c.span),
            Constraint::And(a, b) => {
                let (x, y) = (self.eval_promise(cell, a), self.eval_promise(cell, b));
                Some(x? && y?)
            }
            Constraint::Or(a, b) => {
                let (x, y) = (self.eval_promise(cell, a), self.eval_promise(cell, b));
                Some(x? || y?)
            }
            Constraint::Not(inner) => self.eval_promise(cell, inner).map(|v| !v),
            // `promise a && b` parses as the expression `a && b` == true
            Constraint::Comparison { left, op: CmpOp::Eq, right } if matches!(right.node, Expr::Literal(Literal::Bool(true))) => {
                self.eval_promise_expr(cell, &left.node, c.span)
            }
            _ => self.unchecked_promise(cell, &crate::commands::describe::format_constraint_pub(&c.node), c.span),
        }
    }

    fn eval_promise_expr(&mut self, cell: &CellDef, e: &Expr, span: Span) -> Option<bool> {
        match e {
            Expr::Ident(name) => self.eval_promise_predicate(cell, name, span),
            Expr::FnCall { name, args } if args.is_empty() => self.eval_promise_predicate(cell, name, span),
            Expr::BinaryOp { left, op: BinOp::And, right } => {
                let (x, y) = (self.eval_promise_expr(cell, &left.node, span), self.eval_promise_expr(cell, &right.node, span));
                Some(x? && y?)
            }
            Expr::BinaryOp { left, op: BinOp::Or, right } => {
                let (x, y) = (self.eval_promise_expr(cell, &left.node, span), self.eval_promise_expr(cell, &right.node, span));
                Some(x? || y?)
            }
            Expr::Not(inner) => self.eval_promise_expr(cell, &inner.node, span).map(|v| !v),
            other => self.unchecked_promise(cell, &crate::ast::render_expr(other), span),
        }
    }

    fn eval_promise_predicate(&mut self, cell: &CellDef, name: &str, span: Span) -> Option<bool> {
        // an unknown predicate used to pass silently, so a typo turned a
        // checked guarantee into a no-op (`promise all_persistemt` was green
        // on a cell with no persistent slot at all)
        if !STRUCTURAL_PROMISES.contains(&name) {
            let near = crate::checker::names::suggest(name, STRUCTURAL_PROMISES.iter().map(|s| s.to_string()).collect::<Vec<_>>().iter())
                .map(|s| format!(" (did you mean '{}'?)", s))
                .unwrap_or_default();
            self.errors.push(CheckError::Static {
                kind: "unknown_promise",
                message: format!(
                    "cell '{}' promises '{}'{}, which nothing checks — a promise no check backs proves nothing. The structural promises are: {}. For a note, quote it: `promise \"{}\"`",
                    cell.name, name, near, STRUCTURAL_PROMISES.join(", "), name),
                span,
            });
            return None;
        }
        Some(self.verify_structural_promise(cell, name))
    }

    fn unchecked_promise(&mut self, cell: &CellDef, text: &str, span: Span) -> Option<bool> {
        self.errors.push(CheckError::Static {
            kind: "unknown_promise",
            message: format!(
                "cell '{}' promises `{}`, which nothing checks — a face promise is structural ({}), combined with &&, || and !. A bound on stored values is an `invariant` in `memory`, a latency bound goes in `cost {{ latency: … }}`; for a note, quote it: `promise \"{}\"`",
                cell.name, text, STRUCTURAL_PROMISES.join(", "), text.replace('"', "'")),
            span,
        });
        None
    }

    /// Verify structural promises — promises that can be checked at compile time.
    /// Structural promises use known predicate names:
    ///   promise all_persistent   — every memory slot has [persistent]
    ///   promise all_encrypted    — every memory slot has [encrypted]
    ///   promise has_memory       — cell declares at least one memory slot
    ///   promise has_face         — cell has a face section
    /// Descriptive promises (strings) get a warning.
    fn check_promises(&mut self, cell: &CellDef) {
        for section in &cell.sections {
            if let Section::Face(ref face) = section.node {
                for decl in &face.declarations {
                    if let FaceDecl::Promise(ref p) = decl.node {
                        match &p.constraint.node {
                            Constraint::Descriptive(text) => {
                                self.warnings.push(CheckWarning::UnverifiablePromise {
                                    cell: cell.name.clone(),
                                    promise: text.clone(),
                                    span: p.constraint.span,
                                });
                            }
                            _ => {
                                // `[encrypted]` is a MARK: this runtime stores
                                // those slots in plaintext, so the promise
                                // checks the marks, not the storage
                                if crate::commands::describe::format_constraint_pub(&p.constraint.node).contains("all_encrypted") {
                                    self.warnings.push(CheckWarning::HabitWarning {
                                        message: format!("cell '{}' promises all_encrypted, which is NOT enforced: it only checks that every slot is marked [encrypted], and this runtime stores [encrypted] slots in plaintext — keep .soma_data on an encrypted volume", cell.name),
                                        span: p.constraint.span,
                                    });
                                }
                                // `promise all_persistent && has_auth` and
                                // `promise balance >= 0` were accepted and
                                // checked by nothing: a compound of structural
                                // promises is evaluated, a comparison refused
                                if self.eval_promise(cell, &p.constraint) == Some(false) {
                                    let promise = match &p.constraint.node {
                                        Constraint::Predicate { name, .. } => name.clone(),
                                        Constraint::Comparison { left, .. } => crate::ast::render_expr(&left.node),
                                        other => crate::commands::describe::format_constraint_pub(other),
                                    };
                                    self.errors.push(CheckError::PromiseViolation {
                                        cell: cell.name.clone(),
                                        promise,
                                        span: p.constraint.span,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Check a structural promise predicate against a cell's structure
    fn verify_structural_promise(&self, cell: &CellDef, predicate: &str) -> bool {
        debug_assert!(STRUCTURAL_PROMISES.contains(&predicate));
        match predicate {
            "all_persistent" => self.all_slots_have_property(cell, "persistent"),
            "all_encrypted" => self.all_slots_have_property(cell, "encrypted"),
            "all_consistent" => self.all_slots_have_property(cell, "consistent"),
            "has_memory" => cell.sections.iter().any(|s| matches!(s.node, Section::Memory(_))),
            "has_face" => cell.sections.iter().any(|s| matches!(s.node, Section::Face(_))),
            "has_signals" => self.cell_has_signals(cell),
            "has_auth" => self.cell_has_given(cell, "auth") || self.cell_has_given(cell, "token"),
            _ => true, // unreachable: check_promises refuses an unknown predicate
        }
    }

    fn all_slots_have_property(&self, cell: &CellDef, prop_name: &str) -> bool {
        for section in &cell.sections {
            if let Section::Memory(ref mem) = section.node {
                for slot in &mem.slots {
                    let has_prop = slot.node.properties.iter()
                        .any(|p| p.node.name() == prop_name);
                    if !has_prop {
                        return false;
                    }
                }
            }
        }
        // All slots checked (or none exist — vacuously true)
        true
    }

    /// Verify scale section: shard references valid memory, consistency matches properties
    fn check_scale(&mut self, cell: &CellDef) {
        // Collect memory slot names and their properties
        let mut slots: Vec<(String, Vec<String>, Span)> = Vec::new();
        for section in &cell.sections {
            if let Section::Memory(ref mem) = section.node {
                for slot in &mem.slots {
                    let props: Vec<String> = slot.node.properties.iter()
                        .map(|p| p.node.name().to_string())
                        .collect();
                    slots.push((slot.node.name.clone(), props, slot.span));
                }
            }
        }

        for section in &cell.sections {
            if let Section::Scale(ref scale) = section.node {
                // Check shard references a valid memory slot
                if let Some(ref shard_name) = scale.shard {
                    let slot = slots.iter().find(|(name, _, _)| name == shard_name);
                    match slot {
                        None => {
                            self.errors.push(CheckError::ScaleShardNotFound {
                                cell: cell.name.clone(),
                                slot: shard_name.clone(),
                                span: section.span,
                            });
                        }
                        Some((_, props, _slot_span)) => {
                            // Check consistency coherence
                            let has_consistent = props.iter().any(|p| p == "consistent");
                            let has_ephemeral = props.iter().any(|p| p == "ephemeral");

                            // [ephemeral] + strong consistency is contradictory
                            if has_ephemeral && scale.consistency == ScaleConsistency::Strong {
                                self.errors.push(CheckError::ScaleConsistencyMismatch {
                                    slot: shard_name.clone(),
                                    prop: "ephemeral".to_string(),
                                    consistency: "strong".to_string(),
                                    span: section.span,
                                });
                            }

                            // [consistent] + eventual is a warning (you declared consistent but accept stale reads)
                            if has_consistent && scale.consistency == ScaleConsistency::Eventual {
                                self.warnings.push(CheckWarning::ScaleEventualConsistency {
                                    cell: cell.name.clone(),
                                    slot: shard_name.clone(),
                                    span: section.span,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    /// Once per program: a `cell checker` rule naming a predicate nothing
    /// implements enforced nothing (`require has_auht` was silently true for
    /// every cell), and under a `!` it failed every cell instead.
    fn validate_checker_predicates(&mut self) {
        let mut bad: Vec<(String, String, Span)> = Vec::new();
        for def in &self.registry.checkers {
            for stmt in &def.check_body {
                if let Statement::Require { constraint, .. } = &stmt.node {
                    collect_unknown_predicates(&constraint.node, constraint.span, &def.name, &mut bad);
                }
            }
        }
        for (checker, name, span) in bad {
            let near = crate::checker::names::suggest(&name, STRUCTURAL_PROMISES.iter().map(|s| s.to_string()).collect::<Vec<_>>().iter())
                .map(|s| format!(" (did you mean '{}'?)", s))
                .unwrap_or_default();
            self.errors.push(CheckError::Static {
                kind: "unknown_checker_predicate",
                message: format!(
                    "checker '{}' requires '{}'{}, which nothing implements — the rule would hold for every cell (and fail every cell under `!`). The predicates are: {}",
                    checker, name, near, STRUCTURAL_PROMISES.join(", ")),
                span,
            });
        }
    }

    fn run_custom_checkers(&mut self, cell: &CellDef) {
        for checker_def in &self.registry.checkers {
            // For each checker, evaluate its check body against this cell
            // For now, we support a simple pattern: check statements that
            // look at the cell's face for specific patterns
            for stmt in &checker_def.check_body {
                if let Statement::Require { constraint, else_signal, .. } = &stmt.node {
                    // an unknown predicate is already an error of its own:
                    // do not ALSO fire this rule against every cell
                    let mut unknown = Vec::new();
                    collect_unknown_predicates(&constraint.node, constraint.span, &checker_def.name, &mut unknown);
                    if !unknown.is_empty() { continue; }
                    let satisfied = self.evaluate_checker_constraint(cell, &constraint.node);
                    if !satisfied {
                        self.errors.push(CheckError::CustomCheckerFailed {
                            checker: checker_def.name.clone(),
                            reason: format!(
                                "cell '{}' failed check '{}' ({})",
                                cell.name,
                                else_signal,
                                checker_def.promises.first().map(|s| s.as_str()).unwrap_or(""),
                            ),
                            span: constraint.span,
                        });
                    }
                }
            }
        }
    }

    /// Evaluate a checker constraint against a cell.
    /// This is a simplified interpreter — it supports predicate names
    /// that map to structural checks on the cell.
    fn evaluate_checker_constraint(&self, cell: &CellDef, constraint: &Constraint) -> bool {
        match constraint {
            // one vocabulary with `face { promise … }`: a checker could only
            // read four of the seven (`require all_persistent` was silently
            // true), and an unknown name passed — refused up front now, so
            // reaching here with one is impossible
            Constraint::Predicate { name, .. } if STRUCTURAL_PROMISES.contains(&name.as_str()) =>
                self.verify_structural_promise(cell, name),
            Constraint::Predicate { .. } => true,
            Constraint::Not(inner) => !self.evaluate_checker_constraint(cell, &inner.node),
            Constraint::And(a, b) => {
                self.evaluate_checker_constraint(cell, &a.node)
                    && self.evaluate_checker_constraint(cell, &b.node)
            }
            Constraint::Or(a, b) => {
                self.evaluate_checker_constraint(cell, &a.node)
                    || self.evaluate_checker_constraint(cell, &b.node)
            }
            _ => true, // Comparison/descriptive constraints pass
        }
    }

    fn cell_has_given(&self, cell: &CellDef, name: &str) -> bool {
        for section in &cell.sections {
            if let Section::Face(ref face) = section.node {
                for decl in &face.declarations {
                    if let FaceDecl::Given(ref g) = decl.node {
                        if g.name == name {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    fn cell_has_signals(&self, cell: &CellDef) -> bool {
        for section in &cell.sections {
            if let Section::Face(ref face) = section.node {
                for decl in &face.declarations {
                    if matches!(decl.node, FaceDecl::Signal(_)) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// `[native]` bodies use a restricted vocabulary: report every handler
    /// that steps outside it HERE, not one per `soma run` after a rustc
    /// round-trip.
    fn check_native_vocabulary(&mut self, cell: &CellDef) {
        let natives: Vec<&OnSection> = cell.sections.iter().filter_map(|s| match &s.node {
            Section::OnSignal(h) if h.properties.iter().any(|p| p == "native") => Some(h),
            _ => None,
        }).collect();
        if natives.is_empty() { return; }
        // a handler over lists, maps and strings is compiled in the dynamic
        // mode (codegen/native_dyn.rs), with the handlers it calls: the
        // numeric vocabulary below is not asked of it
        let natives: Vec<&OnSection> = match &self.native_program {
            Some(program) => {
                let (numeric, _) = crate::codegen::native_dyn::split_natives(cell, program);
                natives.into_iter().filter(|h| numeric.contains(&h.signal_name)).collect()
            }
            None => natives,
        };
        if natives.is_empty() { return; }
        let siblings: native::NativeSiblings = natives.iter().map(|h| h.signal_name.clone()).collect();
        let errors_before = self.errors.len();
        // (`f` and `f_fast` no longer collide: generated names derived from a
        // handler are length-prefixed, see codegen::native::derived_sym)
        for h in natives.iter().copied() {
            let kinds: std::collections::HashMap<String, char> = natives.iter()
                .filter_map(|o| native::return_kind(&o.params, &o.body).map(|k| (o.signal_name.clone(), k))).collect();
            if let Err(e) = native::check_native_handler_with(&h.signal_name, &h.params, &h.body, &siblings, &kinds) {
                let span = cell.sections.iter().find_map(|s| match &s.node {
                    Section::OnSignal(x) if x.signal_name == h.signal_name => Some(s.span),
                    _ => None,
                }).unwrap_or(Span { start: 0, end: 0 });
                // why the dynamic mode (lists, maps, strings) left it here
                let dynamic_reason = self.native_program.as_ref()
                    .and_then(|p| crate::codegen::native_dyn::accepts(cell, p, &h.signal_name).err())
                    .map(|why| format!(" [as a handler over lists, maps and strings it is not compiled either: it {}]", why)).unwrap_or_default();
                self.errors.push(CheckError::Static {
                    kind: "native_vocabulary",
                    message: format!("handler '{}' is marked [native] but {}{dynamic_reason} — the native vocabulary is numbers, buffer/hashmap/strbuf primitives and sibling [native] handlers (see `soma docs native`); drop [native] or move the rest out", h.signal_name, e.reason),
                    span,
                });
            }
        }
        // the vocabulary is fine: run the code generator itself (no rustc)
        // and report what IT refuses — a mixed Int/Float, an if-expression…
        // used to pass check and fail at `soma run` time
        if self.errors.len() == errors_before {
            let handlers: Vec<crate::codegen::native::NativeHandler> = natives.iter().map(|h| crate::codegen::native::NativeHandler {
                cell_name: cell.name.clone(),
                signal_name: h.signal_name.clone(),
                params: h.params.clone(),
                body: h.body.clone(),
                properties: h.properties.clone(),
            }).collect();
            let (src, _) = crate::codegen::native::generate_native_source(&handlers);
            let mut seen_msgs: std::collections::HashSet<String> = std::collections::HashSet::new();
            for line in src.lines() {
                if !seen_msgs.insert(line.trim().to_string()) { continue; }
                let Some(rest) = line.trim().strip_prefix("compile_error!(\"[soma codegen] ") else { continue };
                let msg = rest.trim_end_matches("\");").replace("\\\"", "\"").replace("\\\\", "\\");
                let (hname, text) = match msg.strip_prefix('[').and_then(|m| m.split_once("] ")) {
                    Some((h, t)) => (h.to_string(), t.to_string()),
                    None => (String::new(), msg.clone()),
                };
                let span = cell.sections.iter().find_map(|s| match &s.node {
                    Section::OnSignal(x) if x.signal_name == hname => Some(s.span),
                    _ => None,
                }).unwrap_or(Span { start: 0, end: 0 });
                self.errors.push(CheckError::Static {
                    kind: "native_vocabulary",
                    message: format!("handler '{}' is marked [native] but the native compiler refuses it: {} — drop [native] or rewrite that part", hname, text),
                    span,
                });
            }
        }
    }

    /// `signal f() -> Int` with `return "text"` (or a trailing literal of
    /// the wrong kind): the contract is checkable without running.
    /// A lambda captures the locals bound BEFORE it: `let fib = n => …
    /// fib(n - 1)` (or a call to a lambda bound later) passed check and
    /// raised "undefined function: fib" at run time.
    fn check_lambda_self_reference(&mut self, cell: &CellDef) {
        let handlers: std::collections::HashSet<&str> = cell.sections.iter().filter_map(|s| match &s.node {
            Section::OnSignal(o) => Some(o.signal_name.as_str()), _ => None }).collect();
        fn scan(stmts: &[Spanned<Statement>], handlers: &std::collections::HashSet<&str>, out: &mut Vec<(String, Span)>) {
            for (i, st) in stmts.iter().enumerate() {
                if let Statement::Let { name, value } = &st.node {
                    if matches!(value.node, Expr::Lambda { .. } | Expr::LambdaBlock { .. }) && !handlers.contains(name.as_str()) {
                        let mut called: Vec<String> = Vec::new();
                        literals::for_each_in_expr(&value.node, &mut |e| if let Expr::FnCall { name: n, .. } = e { called.push(n.clone()); });
                        // bound earlier in this block: captured, fine
                        let before: std::collections::HashSet<&str> = stmts[..i].iter().filter_map(|s| match &s.node {
                            Statement::Let { name, .. } => Some(name.as_str()), _ => None }).collect();
                        let later: std::collections::HashSet<&str> = stmts[i + 1..].iter().filter_map(|s| match &s.node {
                            Statement::Let { name, value } if matches!(value.node, Expr::Lambda { .. } | Expr::LambdaBlock { .. }) => Some(name.as_str()), _ => None }).collect();
                        for c in called {
                            if handlers.contains(c.as_str()) || before.contains(c.as_str()) { continue; }
                            if c == *name || later.contains(c.as_str()) {
                                out.push((format!("the lambda `{}` calls `{}`, which it cannot see: a lambda captures the locals bound before it — for recursion write a handler (`on {}(…)`){}", name, c, c,
                                    if c == *name { "" } else { ", or bind it first" }), value.span));
                            }
                        }
                    }
                }
            }
        }
        for section in &cell.sections {
            let body = match &section.node { Section::OnSignal(o) => &o.body, Section::Every(e) | Section::After(e) => &e.body, _ => continue };
            let mut found: Vec<(String, Span)> = Vec::new();
            scan(body, &handlers, &mut found);
            literals::for_each_stmt_deep(body, &mut |st| match st {
                Statement::If { then_body, else_body, .. } => { scan(then_body, &handlers, &mut found); scan(else_body, &handlers, &mut found); }
                Statement::For { body, .. } | Statement::While { body, .. } => scan(body, &handlers, &mut found),
                _ => {}
            });
            found.dedup();
            for (message, span) in found {
                self.errors.push(CheckError::Static { kind: "lambda_scope", message, span });
            }
        }
    }

    fn check_face_return_literals(&mut self, cell: &CellDef) {
        // (signal, outer type, scalar element type of a Map<K, V> / List<T>)
        let declared: Vec<(String, String, Option<String>)> = cell.sections.iter().flat_map(|s| match &s.node {
            Section::Face(face) => face.declarations.iter().filter_map(|d| match &d.node {
                FaceDecl::Signal(sig) => sig.return_type.as_ref().map(|t| {
                    let (outer, elem) = match &t.node {
                        TypeExpr::Simple(n) => (n.clone(), None),
                        TypeExpr::Generic { name: n, args } => (n.clone(), args.last().and_then(|a| match &a.node {
                            TypeExpr::Simple(e) if matches!(e.as_str(), "Int" | "Float" | "String" | "Bool") => Some(e.clone()),
                            _ => None,
                        })),
                        _ => ("Any".to_string(), None),
                    };
                    (sig.name.clone(), outer, elem)
                }),
                _ => None,
            }).collect::<Vec<_>>(),
            _ => Vec::new(),
        }).collect();
        if declared.is_empty() { return; }
        fn literal_kind(e: &Expr) -> Option<&'static str> {
            match e {
                Expr::Literal(Literal::Int(_)) | Expr::Literal(Literal::BigInt(_)) => Some("Int"),
                Expr::Literal(Literal::Float(_)) => Some("Float"),
                Expr::Literal(Literal::String(_)) => Some("String"),
                Expr::Literal(Literal::Bool(_)) => Some("Bool"),
                Expr::ListLiteral(_) => Some("List"),
                // `Rec { … }`: a value of a declared type (it was "a Map
                // literal" where the face names that very type)
                Expr::Record { .. } => Some("record"),
                Expr::FnCall { name, .. } if name == "map" => Some("Map"),
                Expr::FnCall { name, .. } if name == "list" => Some("List"),
                _ => None,
            }
        }
        fn compatible(declared: &str, got: &str) -> bool {
            declared == got || declared == "Any"
                || (got == "record" && !matches!(declared, "Int" | "Float" | "String" | "Bool" | "List"))
                || (declared == "Float" && got == "Int")
                || (declared == "Map" && got == "Map")
        }
        // the literal elements of a returned map(…) (its values) or list
        fn elements(e: &Expr) -> Vec<&Expr> {
            match e {
                Expr::FnCall { name, args } if name == "map" => args.iter().skip(1).step_by(2).map(|a| &a.node).collect(),
                Expr::FnCall { name, args } if name == "list" => args.iter().map(|a| &a.node).collect(),
                Expr::ListLiteral(items) => items.iter().map(|a| &a.node).collect(),
                _ => Vec::new(),
            }
        }
        fn walk<'e>(stmts: &'e [Spanned<Statement>], last_is_value: bool, out: &mut Vec<(Span, &'static str, &'e Expr)>) {
            let n = stmts.len();
            for (i, st) in stmts.iter().enumerate() {
                match &st.node {
                    Statement::Return { value } => {
                        if let Some(k) = literal_kind(&value.node) { out.push((value.span, k, &value.node)); }
                    }
                    Statement::ExprStmt { expr } if last_is_value && i + 1 == n => {
                        if let Some(k) = literal_kind(&expr.node) { out.push((expr.span, k, &expr.node)); }
                    }
                    Statement::If { then_body, else_body, .. } => {
                        walk(then_body, last_is_value && i + 1 == n, out);
                        walk(else_body, last_is_value && i + 1 == n, out);
                    }
                    _ => {}
                }
            }
        }
        for section in &cell.sections {
            if let Section::OnSignal(ref h) = section.node {
                if h.signal_name == "request" { continue; } // the router answers with whatever the route returns
                let Some((_, ty, elem)) = declared.iter().find(|(n, _, _)| n == &h.signal_name) else { continue };
                let mut found = Vec::new();
                walk(&h.body, true, &mut found);
                for (span, got, value) in found {
                    // `-> Map<String, Int>` returning map("status", "ok")
                    // passed check and failed every call
                    if let (Some(elem), true) = (elem, compatible(ty, got)) {
                        // `()` as an element too (`[1, ()]` for `-> List<Int>`)
                        if let Some(bad) = elements(value).into_iter()
                            .filter_map(|e| if matches!(e, Expr::Literal(Literal::Unit)) { Some("()") } else { literal_kind(e) })
                            .find(|k| !compatible(elem, k)) {
                            self.errors.push(CheckError::Static {
                                kind: "face_return_type",
                                message: format!(
                                    "handler '{}' returns a {} holding a {} literal but its face declares `-> {}` — fix the value or the face",
                                    h.signal_name, got, bad, if ty == "Map" { format!("Map<…, {}>", elem) } else { format!("{}<{}>", ty, elem) }
                                ),
                                span,
                            });
                            continue;
                        }
                    }
                    if !compatible(ty, got) {
                        self.errors.push(CheckError::Static {
                            kind: "face_return_type",
                            message: format!(
                                "handler '{}' returns a {} literal but its face declares `-> {}` — fix the value or the face",
                                h.signal_name, got, ty
                            ),
                            span,
                        });
                    }
                }
            }
        }
    }

    fn check_structure(&mut self, cell: &CellDef) {
        let mut signal_names: Vec<(String, Span)> = Vec::new();
        let mut slot_names: Vec<(String, Span)> = Vec::new();
        // two `on h` in one cell: the runtime keeps the last one, whatever
        // their parameters ("last definition wins" printed at run time only)
        let mut handler_names: Vec<String> = Vec::new();
        for section in &cell.sections {
            if let Section::OnSignal(on) = &section.node {
                if handler_names.contains(&on.signal_name) {
                    self.errors.push(CheckError::DuplicateSignal { cell: cell.name.clone(), name: on.signal_name.clone(), span: section.span });
                } else {
                    handler_names.push(on.signal_name.clone());
                }
            }
        }

        for section in &cell.sections {
            match &section.node {
                Section::Face(face) => {
                    for decl in &face.declarations {
                        let name = match &decl.node {
                            FaceDecl::Signal(s) => Some((&s.name, decl.span)),
                            FaceDecl::Await(a) => Some((&a.name, decl.span)),
                            _ => None,
                        };
                        if let Some((name, span)) = name {
                            if signal_names.iter().any(|(n, _)| n == name) {
                                self.errors.push(CheckError::DuplicateSignal {
                                    cell: cell.name.clone(),
                                    name: name.clone(),
                                    span,
                                });
                            } else {
                                signal_names.push((name.clone(), span));
                            }
                        }
                    }
                }
                // `assert` / `property` rules run under `soma test` for
                // `cell test` only: in an ordinary cell they never run
                Section::Rules(rules) if cell.kind == CellKind::Cell && !rules.rules.is_empty() => {
                    self.errors.push(CheckError::Static {
                        kind: "rules_outside_test",
                        message: format!(
                            "cell '{}' has {} test rule(s) (assert / property) but is not a test cell — they would never run: move them to `cell test {}Tests {{ rules {{ … }} }}`",
                            cell.name, rules.rules.len(), cell.name
                        ),
                        span: section.span,
                    });
                }
                Section::Memory(mem) => {
                    for slot in &mem.slots {
                        if slot_names.iter().any(|(n, _)| n == &slot.node.name) {
                            self.errors.push(CheckError::DuplicateSlot {
                                cell: cell.name.clone(),
                                name: slot.node.name.clone(),
                                span: slot.span,
                            });
                        } else {
                            slot_names.push((slot.node.name.clone(), slot.span));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// The program's edition: the manifest the command loaded, else the
    /// soma.toml beside the source (run, serve and test give only the source).
    pub fn edition(&self) -> String {
        if self.manifest.is_some() { return crate::pkg::manifest::Manifest::edition_of(self.manifest); }
        let beside = self.source.as_ref().map(|(file, _)| crate::project::manifest(std::path::Path::new(file)))
            .and_then(|toml| crate::pkg::manifest::Manifest::load(&toml).ok());
        crate::pkg::manifest::Manifest::edition_of(beside.as_ref())
    }

    pub fn has_errors(&self) -> bool {
        !self.errors.is_empty()
    }

    pub fn report(&self) -> String {
        let mut output = String::new();

        for warning in &self.warnings {
            output.push_str(&format!("{}\n", warning));
            output.push_str(&self.location_block(warning.span()));
        }

        for error in &self.errors {
            let (_, _, kind) = Self::error_with_fix(error);
            output.push_str(&format!("error: {}\n", error));
            output.push_str(&self.location_block(error.span()));
            let code = if kind == "syntax" { codes::syntax_code(&error.to_string()) } else { codes::error_code(kind) };
            output.push_str(&format!("  = code: {}\n", code));
        }

        // Tally only real warnings, not informational notes (BudgetOk).
        let note_count = self.warnings.iter().filter(|w| w.is_note()).count();
        let real_warning_count = self.warnings.len() - note_count;

        if self.errors.is_empty() && real_warning_count == 0 && note_count == 0 {
            output.push_str("✓ All checks passed.\n");
        } else if self.errors.is_empty() {
            if note_count > 0 && real_warning_count == 0 {
                output.push_str(&format!(
                    "✓ All checks passed ({} note{} above).\n",
                    note_count,
                    if note_count == 1 { "" } else { "s" }
                ));
            } else {
                output.push_str(&format!(
                    "✓ {} warning(s), no errors.\n",
                    real_warning_count
                ));
            }
        } else {
            output.push_str(&format!(
                "✗ {} error(s), {} warning(s).\n",
                self.errors.len(),
                real_warning_count
            ));
        }

        output
    }

    /// Machine-readable JSON report for agent consumption.
    /// Each error includes a `fix` field with a concrete repair suggestion.
    /// `  --> file:line:col` plus the source line and a caret, like runtime
    /// errors — empty when the diagnostic has no position or no source.
    fn location_block(&self, span: Option<Span>) -> String {
        let (Some((file, text)), Some(span)) = (&self.source, span) else { return String::new() };
        if span.start == 0 && span.end == 0 {
            return String::new();
        }
        let (line, col) = crate::interpreter::span_to_location(text, span.start);
        let (file, _, _) = crate::interpreter::locate_pos(file, text, span.start);
        let mut block = format!(
            "  --> {}:{}:{}\n{}",
            file,
            line,
            col,
            crate::interpreter::format_error_context(text, span.start)
        );
        if !block.ends_with('\n') {
            block.push('\n');
        }
        block
    }

    /// file / line / col / source line for the JSON report.
    fn location_json(&self, span: Option<Span>, v: &mut serde_json::Value) {
        let (Some((file, text)), Some(span)) = (&self.source, span) else { return };
        if span.start == 0 && span.end == 0 {
            return;
        }
        let (line, col) = crate::interpreter::span_to_location(text, span.start);
        let (file, text, _) = crate::interpreter::locate_pos(file, text, span.start);
        v["file"] = serde_json::json!(file);
        v["line"] = serde_json::json!(line);
        v["col"] = serde_json::json!(col);
        if let Some(src) = text.split('\n').nth(line - 1) {
            v["source_line"] = serde_json::json!(src.trim_end());
        }
    }

    pub fn report_json(&self) -> String {
        let errors: Vec<serde_json::Value> = self.errors.iter().map(|e| {
            let (msg, fix, kind) = Self::error_with_fix(e);
            let mut v = serde_json::json!({
                "level": "error",
                "kind": kind,
                "code": if kind == "syntax" { codes::syntax_code(&msg) } else { codes::error_code(kind) },
                "message": msg,
                "fix": fix,
            });
            self.location_json(e.span(), &mut v);
            v
        }).collect();

        // A proven bound ("✓ cost: 'tokens' bound proven …") is good news,
        // not a warning to act on: it goes under "notes".
        let warnings: Vec<serde_json::Value> = self.warnings.iter().filter(|w| !w.is_note()).map(|w| {
            let (msg, fix) = Self::warning_with_fix(w);
            let mut v = serde_json::json!({
                "level": "warning",
                "kind": Self::warning_kind(w),
                "code": codes::warning_code(&Self::warning_kind(w)),
                "message": msg,
                "fix": fix,
            });
            self.location_json(w.span(), &mut v);
            v
        }).collect();
        let notes: Vec<serde_json::Value> = self.warnings.iter().filter(|w| w.is_note()).map(|w| {
            serde_json::json!({ "level": "note", "message": format!("{}", w) })
        }).collect();

        let output = serde_json::json!({
            "passed": self.errors.is_empty(),
            "errors": errors,
            "warnings": warnings,
            "notes": notes,
            "error_count": self.errors.len(),
            "warning_count": self.warnings.iter().filter(|w| !w.is_note()).count(),
        });

        serde_json::to_string_pretty(&output).unwrap()
    }

    /// Generate error message + concrete fix suggestion for each error type
    fn error_with_fix(err: &CheckError) -> (String, String, &'static str) {
        match err {
            CheckError::PropertyContradiction { slot, a, b, .. } => (
                format!("{}", err),
                format!("Remove either [{a}] or [{b}] from memory slot '{slot}'. These properties are mutually exclusive."),
                "property_contradiction",
            ),
            CheckError::InvalidPropertyCombination { slot, reason, .. } => (
                format!("{}", err),
                format!("Fix the property combination on '{slot}': {reason}"),
                "invalid_properties",
            ),
            CheckError::MissingHandler { cell, signal, .. } => (
                format!("{}", err),
                format!("Add a handler to cell '{cell}':\n\n    on {signal}() {{\n        // TODO: implement\n        return map(\"status\", \"ok\")\n    }}"),
                "missing_handler",
            ),
            CheckError::ParamCountMismatch { cell, signal, expected, actual, .. } => (
                format!("{}", err),
                format!("Change the handler 'on {signal}(...)' in cell '{cell}' to accept {expected} parameter(s) (currently has {actual})."),
                "param_mismatch",
            ),
            CheckError::DuplicateCellName { name, .. } => (
                format!("{}", err),
                format!("Rename one of the duplicate cells named '{name}' to a unique name."),
                "duplicate_cell",
            ),
            CheckError::DuplicateSlot { cell, name, .. } => (
                format!("{}", err),
                format!("Remove the duplicate memory slot '{name}' in cell '{cell}'."),
                "duplicate_slot",
            ),
            CheckError::DuplicateSignal { cell, name, .. } => (
                format!("{}", err),
                format!("Remove the duplicate handler 'on {name}()' in cell '{cell}'."),
                "duplicate_signal",
            ),
            CheckError::ScaleShardNotFound { cell, slot, .. } => (
                format!("{}", err),
                format!("Either add a memory slot named '{slot}' to cell '{cell}', or change the shard target in the scale section to match an existing slot."),
                "shard_not_found",
            ),
            CheckError::ScaleConsistencyMismatch { slot, prop, consistency, .. } => (
                format!("{}", err),
                format!("Memory slot '{slot}' uses [{prop}] but scale declares consistency: {consistency}. Change either the memory property or the scale consistency level."),
                "consistency_mismatch",
            ),
            CheckError::PromiseViolation { cell, promise, .. } => (
                format!("{}", err),
                format!("Cell '{cell}' violates promise '{promise}'. Either satisfy the constraint or remove the promise from the face section."),
                "promise_violation",
            ),
            CheckError::InterpolationUndefined { .. } => (
                format!("{}", err),
                "Bind the name before it is used or fix its spelling — inside a string, escape the braces as '{{...}}' if the text is literal.".to_string(),
                "interpolation_undefined",
            ),
            CheckError::DispatchIssue { .. } => (
                format!("{}", err),
                "Define the missing handler, fix the spelling, or rename one of the colliding handlers so the call resolves to exactly one cell.".to_string(),
                "dispatch",
            ),
            CheckError::Static { kind, message, .. } => {
                // the fix is the clause after the dash, when the message has one
                let fix = message.split(" — ").nth(1).map(|f| f.to_string())
                    .unwrap_or_else(|| message.clone());
                (message.clone(), fix, kind)
            }
            other => {
                // every remaining variant: a stable snake_case kind from its
                // name; the message names its own fix
                let name = format!("{:?}", other);
                let variant = name.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("error");
                let snake = variant.chars().fold(String::new(), |mut acc, c| {
                    if c.is_uppercase() && !acc.is_empty() { acc.push('_'); }
                    acc.push(c.to_ascii_lowercase()); acc
                });
                (format!("{}", err), format!("{}", err), Box::leak(snake.into_boxed_str()))
            }
        }
    }

    /// The warning's class: its variant name in snake_case.
    fn warning_kind(warn: &CheckWarning) -> String {
        let name = format!("{:?}", warn);
        let variant = name.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("warning");
        variant.chars().fold(String::new(), |mut acc, c| {
            if c.is_uppercase() && !acc.is_empty() { acc.push('_'); }
            acc.push(c.to_ascii_lowercase()); acc
        })
    }

    /// Generate warning message + suggestion
    fn warning_with_fix(warn: &CheckWarning) -> (String, String) {
        match warn {
            CheckWarning::UnhandledSignal { cell, signal, .. } => (
                format!("{}", warn),
                format!("Add a handler 'on {signal}(...)' to cell '{cell}', or remove the emit if it's unused."),
            ),
            CheckWarning::UnknownProperty { slot, property, near, .. } => (
                format!("{}", warn),
                match near {
                    Some(n) => format!("Write '{n}' on slot '{slot}', or, if '{property}' is a property of your own, define it with 'cell property {property} {{ }}'."),
                    None => format!("Check spelling of property '{property}' on slot '{slot}'. Define it with 'cell property {property} {{ }}' or remove it."),
                },
            ),
            CheckWarning::UnknownPropertyRef { property, in_property, near, .. } => (
                format!("{}", warn),
                match near {
                    Some(n) => format!("Write '{n}' in `cell property {in_property}`, or define '{property}' with 'cell property {property} {{ }}'."),
                    None => format!("Define '{property}' with 'cell property {property} {{ }}', or remove it from `cell property {in_property}`."),
                },
            ),
            CheckWarning::UnverifiablePromise { promise, .. } => (
                format!("{}", warn),
                format!("Replace the descriptive promise \"{promise}\" with a machine-verifiable constraint, or accept this as documentation."),
            ),
            CheckWarning::DispatchShadow { .. } => (
                format!("{}", warn),
                "Rename one of the colliding handlers so the bare-name call is unambiguous.".to_string(),
            ),
            CheckWarning::AgentMissingStateMachine { cell, .. } => (
                format!("{}", warn),
                format!("Add a state machine to agent cell '{}' to enable verified behavior:\n\n    state workflow {{\n        initial: idle\n        idle -> active\n        active -> done\n        * -> failed\n    }}", cell),
            ),
            _ => (
                format!("{}", warn),
                "Review and address the reported warning.".to_string(),
            ),
        }
    }
}
