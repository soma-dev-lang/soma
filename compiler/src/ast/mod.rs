use std::fmt;

/// Source location for error reporting
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub fn merge(self, other: Span) -> Span {
        Span {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

/// A node with source location
#[derive(Debug, Clone)]
pub struct Spanned<T> {
    pub node: T,
    pub span: Span,
}

impl<T> Spanned<T> {
    pub fn new(node: T, span: Span) -> Self {
        Self { node, span }
    }
}

// ── Program ──────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct Program {
    /// What the nominal-type pass found before the program was erased
    /// (checker/nominal.rs): `soma check` reports these.
    pub nominal_issues: Vec<NominalIssue>,
    pub imports: Vec<String>,
    pub cells: Vec<Spanned<CellDef>>,
    /// V1.6: top-level `protocol Name { Client -> Server: msg(args) ... }` definitions.
    /// Used by the composition checker to verify each step has a handler.
    pub protocols: Vec<Spanned<ProtocolDef>>,
}

/// V1.6: a multi-agent protocol — a sequence of typed messages between
/// two roles. The checker verifies that for every `From -> To: msg(args)`
/// step, the cell aliased to `To` has a handler for `msg`.
#[derive(Debug, Clone)]
pub struct ProtocolDef {
    pub name: String,
    /// Role bindings: role_name → cell_name.
    pub roles: Vec<(String, String)>,
    pub steps: Vec<ProtocolStep>,
}

#[derive(Debug, Clone)]
pub struct ProtocolStep {
    pub from: String,
    pub to: String,
    pub message: String,
    pub args: Vec<String>,
}

// ── Cell ─────────────────────────────────────────────────────────────

/// What kind of cell is this?
/// The language grows by defining new kinds of cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CellKind {
    /// Regular cell: `cell Foo { ... }`
    Cell,
    /// Property definition: `cell property persistent { ... }`
    Property,
    /// Type definition: `cell type Log<T> { ... }`
    Type,
    /// Checker rule: `cell checker auth_required { ... }`
    Checker,
    /// Storage backend: `cell backend sqlite { ... }`
    Backend,
    /// Built-in function: `cell builtin print { ... }`
    Builtin,
    /// Test cell: `cell test MyTests { assert expr == expected }`
    Test,
    /// AI Agent cell: `cell agent Researcher { ... }` — has think() and tool declarations
    Agent,
    /// `flesh Name { on … }`: handler bodies for `skeleton Name`. The parser
    /// (and the import resolver) attach them to their skeleton; a flesh cell
    /// still in the program is one that could not be attached — a check error.
    Flesh,
}

#[derive(Debug, Clone)]
pub struct CellDef {
    pub kind: CellKind,
    pub name: String,
    /// Generic type parameters for `cell type` definitions
    pub type_params: Vec<String>,
    pub sections: Vec<Spanned<Section>>,
    /// Agent model reference: [model: opus] → looks up [models.opus] in soma.toml
    pub agent_model: Option<String>,
    /// Agent skill file: [skill: "skills/researcher.md"] → system prompt
    pub agent_skill: Option<String>,
    /// Declared `skeleton Name { … }`: structure and frames, its handler
    /// bodies come from `flesh Name { … }`. A face signal without a body is
    /// a hole: a handler with the property `hole` that fails when called.
    pub skeleton: bool,
    /// `cell type Lots = Int`: a nominal type over this base (Int, Float or
    /// String). Checked by the type pass, then erased to its base
    /// (checker/nominal.rs) before anything else sees the program.
    pub nominal: Option<String>,
    /// `cell type Lots = Int where value >= 0 && value <= 50`: the bound,
    /// over `value` (checker/nominal.rs turns it into contracts and invariants)
    pub nominal_where: Option<Spanned<Expr>>,
    /// `cell test T under "SAN-02" { … }`: the rules of the law this test
    /// shows at work (checker/law.rs).
    pub under: Vec<String>,
    /// `maps frozen(h) = …` in a skeleton: a state of the law, defined from
    /// the program (RFC 0003).
    pub maps: Vec<Spanned<MapsDecl>>,
    /// The guards derived from the law for the signals of this cell (RFC
    /// 0003): set when the program is loaded, never written in the source.
    pub law_guards: Vec<LawGuard>,
    /// RFC 0014: the controls derived from the `effect`s of the law — one per
    /// clause, judged when the signal ends. A state named `old …` is read
    /// when the signal is entered.
    pub law_effects: Vec<LawGuard>,
    /// RFC 0014: the entities a signal names — (signal, entity of the law,
    /// the argument of its action whose parameter is of that entity)
    pub law_named: Vec<(String, String, GuardOperand)>,
    /// RFC 0014: (state, entity) for the states this cell maps
    pub law_states: Vec<(String, String)>,
    /// `skeleton Invoices of Invoice { … }` (RFC 0008): the law — the module —
    /// this cell realizes.
    pub of: Option<String>,
}

/// A precondition of a signal, derived from a rule of the law that has a
/// formal reading and from the `maps` of the states it speaks of.
#[derive(Debug, Clone)]
pub struct LawGuard {
    pub signal: String,
    pub rule: String,
    pub sentence: String,
    pub source: String,
    /// the condition over the signal's own names: `not frozen(holder)`
    pub shown: String,
    pub cond: GuardCond,
}

#[derive(Debug, Clone)]
pub enum GuardCond {
    Not(Box<GuardCond>),
    And(Box<GuardCond>, Box<GuardCond>),
    Or(Box<GuardCond>, Box<GuardCond>),
    Holds(GuardOperand),
    Cmp(GuardOperand, String, GuardOperand),
}

#[derive(Debug, Clone)]
pub enum GuardOperand {
    /// a parameter of the signal
    Param(String),
    Int(i64),
    Str(String),
    /// a state of the law: its `maps` expression, read in the cell that
    /// defines it, with `param` bound to `arg`
    /// `name`: the state of the law, as the law names it
    State { name: String, cell: String, param: String, expr: Spanned<Expr>, arg: Box<GuardOperand> },
    /// RFC 0011: a sum of the above — `(true, x)` is subtracted
    Sum(Vec<(bool, GuardOperand)>),
}

/// `maps state(param) = expression` (RFC 0003): the correspondence from the
/// program's memory to one state of the law.
#[derive(Debug, Clone)]
pub struct MapsDecl {
    pub state: String,
    pub param: String,
    pub expr: Spanned<Expr>,
}

/// A finding of the nominal-type pass, kept on the program until `check`.
#[derive(Debug, Clone)]
pub struct NominalIssue {
    /// a warning (a value of unknown type meeting a nominal one), not an error
    pub advisory: bool,
    pub message: String,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum Section {
    Face(FaceSection),
    Memory(MemorySection),
    Interior(InteriorSection),
    OnSignal(OnSection),
    /// Rules section for meta-cells (properties, checkers)
    Rules(RulesSection),
    /// Runtime section: how this cell executes
    Runtime(RuntimeSection),
    /// State machine section
    State(StateMachineSection),
    /// Scheduled execution: every 30s { ... }
    Every(EverySection),
    /// One-shot delayed execution: after 5s { ... }
    After(EverySection),
    /// Orchestration: scale { replicas: 100, shard: data, ... }
    Scale(ScaleSection),
    Cost(CostSection),
    /// Variants of a `cell type` sum type.
    Variants(VariantsSection),
}

/// Sum-type variants.  Lives inside a `cell type Foo { variants { … } }`.
#[derive(Debug, Clone)]
pub struct VariantsSection {
    pub variants: Vec<Spanned<VariantDecl>>,
}

#[derive(Debug, Clone)]
pub struct VariantDecl {
    pub name: String,
    pub fields: VariantFields,
}

#[derive(Debug, Clone)]
pub enum VariantFields {
    /// `Pending`  — no payload
    Unit,
    /// `Up(Int)` / `Move(Int, Int)`
    Tuple(Vec<Spanned<TypeExpr>>),
    /// `Accepted { order_id: String, exec_price: Float }`
    Struct(Vec<(String, Spanned<TypeExpr>)>),
}

#[derive(Debug, Clone)]
pub struct EverySection {
    pub interval_ms: u64,
    pub body: Vec<Spanned<Statement>>,
    /// `every 5s [task] { … }`: the tick runs as `[task]` steps (a think()
    /// in it, or in a handler it calls, waits outside the lock)
    pub task: bool,
}

// ── Cost (V1.6) ─────────────────────────────────────────────────────

/// Cell-level cost budget. `soma check` walks every `think()` call,
/// sums the declared `max_tokens` across handlers, computes latency
/// from `timeout`, and estimates USD from a per-model price table —
/// then refuses to build if the cell exceeds its declared budget.
#[derive(Debug, Clone, Default)]
pub struct CostSection {
    pub tokens: Option<i64>,
    pub latency_ms: Option<i64>,
    /// Whole USD * 1000 (i.e. milli-USD). 0.10 USD → 100.
    pub usd_milli: Option<i64>,
}

// ── Scale (Orchestration) ───────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct ScaleSection {
    pub replicas: u64,
    pub shard: Option<String>,
    pub consistency: ScaleConsistency,
    pub tolerance: u64,
    // Resources per instance
    pub cpu: Option<u64>,           // cores
    pub memory: Option<String>,     // "8Gi", "512Mi"
    pub disk: Option<String>,       // "100Gi", "1Ti"
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScaleConsistency {
    Strong,
    Causal,
    Eventual,
}

impl std::fmt::Display for ScaleConsistency {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScaleConsistency::Strong => write!(f, "strong"),
            ScaleConsistency::Causal => write!(f, "causal"),
            ScaleConsistency::Eventual => write!(f, "eventual"),
        }
    }
}

// ── Face (Contract) ──────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct FaceSection {
    pub declarations: Vec<Spanned<FaceDecl>>,
}

#[derive(Debug, Clone)]
pub enum FaceDecl {
    Given(GivenDecl),
    Promise(PromiseDecl),
    Signal(SignalDecl),
    Await(AwaitDecl),
    /// Tool declaration: `tool search(query: String) -> List` — exposed to LLM in agent cells
    Tool(ToolDecl),
}

#[derive(Debug, Clone)]
pub struct ToolDecl {
    pub name: String,
    pub description: Option<String>,
    pub params: Vec<Param>,
    pub return_type: Option<Spanned<TypeExpr>>,
    /// V1.6: declared capabilities for this tool. Each entry is a scoped
    /// prefix like `net:https://wikipedia.org/*`, `fs:read:/tmp/`,
    /// `db:read`, etc. The runtime refuses any I/O that doesn't match
    /// at least one declared capability. Empty = unrestricted (legacy).
    pub capabilities: Vec<String>,
    /// 3.0: the tool runs OUTSIDE the program — `[mcp: "server"]` or
    /// `[openapi: "server/operationId"]`, `server` being a `[tools.<name>]`
    /// table of soma.toml. Such a tool has no handler.
    pub binding: Option<ToolBinding>,
    /// The frame the tool declares, like a signal's.
    pub frame: Option<FrameDecl>,
}

/// Where an external tool runs.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolBinding {
    /// "mcp" or "openapi"
    pub kind: String,
    /// the `[tools.<server>]` table of soma.toml
    pub server: String,
    /// the tool's name on the server / the operationId (default: the tool's own name)
    pub remote: String,
}

#[derive(Debug, Clone)]
pub struct GivenDecl {
    pub name: String,
    pub ty: Spanned<TypeExpr>,
    pub where_clause: Option<Vec<Spanned<Constraint>>>,
}

#[derive(Debug, Clone)]
pub struct PromiseDecl {
    pub constraint: Spanned<Constraint>,
}

#[derive(Debug, Clone)]
pub struct SignalDecl {
    pub name: String,
    pub params: Vec<Param>,
    pub return_type: Option<Spanned<TypeExpr>>,
    /// 3.0: `requires expr` — what a caller owes, over the parameters.
    /// Checked before the handler runs (kind `requires`).
    pub requires: Vec<Spanned<Expr>>,
    /// 3.0: `ensures expr` — what the handler owes, over the parameters and
    /// `result`. Checked on the returned value (kind `ensures`).
    pub ensures: Vec<Spanned<Expr>>,
    /// The frame the signal declares (`reads` / `writes` / `moves` /
    /// `calls` / `emits`). `None`: an open frame (a plain `cell`). In a
    /// `skeleton` every signal has one, empty when no clause is written.
    pub frame: Option<FrameDecl>,
}

/// What a handler may do, as its signal declares it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrameDecl {
    pub reads: Vec<String>,
    pub writes: Vec<String>,
    /// `f` (a signal of the same cell, or a builtin) or `Cell.f`
    pub calls: Vec<String>,
    pub emits: Vec<String>,
    /// (machine, from, to): machine is "" for the cell's own, a machine
    /// name, or `Cell.machine`
    pub moves: Vec<(String, String, String)>,
    /// `moves a -> b when Other.s || Other.t [via slot]`: the edge is taken
    /// only while the other machine is in one of those states
    pub conditions: Vec<EdgeCondition>,
    /// The law (RFC 0002). `realizes Paiement`: this signal is an instance
    /// of a term of the law.
    pub realizes: Vec<String>,
    /// `under "SAN-02"`: the guarded edges of this frame serve that rule.
    pub under: Vec<String>,
    /// `exempt "SAN-02" "why"`: that rule does not apply to this signal.
    pub exempt: Vec<(String, String)>,
    /// `realizes Payment(holder, n)` (RFC 0003): the signal IS this action
    /// of the law, each argument a parameter of the signal or a literal.
    pub bindings: Vec<(String, Vec<String>)>,
    /// `silent "why"`: the signal is no action of the law (`Some("")`: the
    /// reason is missing).
    pub silent: Option<String>,
    /// RFC 0006. `entry`: the signal is called from outside the program.
    pub entry: bool,
    /// `internal "why"`: called only by signals of the program, on an entity
    /// the caller already holds (`Some("")`: the reason is missing).
    pub internal: Option<String>,
}

/// A rule between machines stated on an edge of a frame (see `FrameDecl`).
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EdgeCondition {
    pub machine: String,
    pub from: String,
    pub to: String,
    /// `Cell.state`, one of which the other instance must be in
    pub states: Vec<String>,
    /// the slot of this cell that names the other instance (else: the same id)
    pub via: Option<String>,
}

impl EdgeCondition {
    pub fn text(&self) -> String {
        format!("when {}{}", self.states.join(" || "), self.via.as_ref().map(|v| format!(" via {}", v)).unwrap_or_default())
    }
}

/// The type of a flesh parameter written without one (`on pay(id)`): the
/// skeleton's signal gives it.
pub const FLESH_PARAM_TYPE: &str = "_";

/// The property of the handler a skeleton gets for a signal no flesh fills.
/// Not a name a program can write (`[hole]` on a handler is an unknown
/// annotation): a handler with a body is never taken for a hole.
pub const HOLE: &str = "<hole>";

#[derive(Debug, Clone)]
pub struct AwaitDecl {
    pub name: String,
    pub params: Vec<Param>,
    pub return_type: Option<Spanned<TypeExpr>>,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub ty: Spanned<TypeExpr>,
}

// ── Memory (State) ───────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct MemorySection {
    pub slots: Vec<Spanned<MemorySlot>>,
    pub invariants: Vec<Spanned<Expr>>,
    /// RFC 0006: `held s from a, Other.b by f` — derived slots
    pub held: Vec<Spanned<HeldDecl>>,
}

/// `held <slot> from <sources> by <signal>`: the slot is derived — `by`
/// rebuilds it from the sources (`Cell.slot`: a slot of another cell).
#[derive(Debug, Clone)]
pub struct HeldDecl {
    pub slot: String,
    pub sources: Vec<String>,
    pub by: String,
}

#[derive(Debug, Clone)]
pub struct MemorySlot {
    pub name: String,
    pub ty: Spanned<TypeExpr>,
    pub properties: Vec<Spanned<MemoryProperty>>,
}

/// Memory properties are now string-based and resolved against the registry.
/// This allows user-defined properties without changing the compiler.
#[derive(Debug, Clone)]
pub enum MemoryProperty {
    /// Flag property: `persistent`, `encrypted`, `my_custom_prop`
    Flag(String),
    /// Parameterized property: `capacity(1000)`, `ttl(30min)`, `partitioned(user_id, 16)`
    Param(PropertyParam),
}

impl MemoryProperty {
    pub fn name(&self) -> &str {
        match self {
            MemoryProperty::Flag(name) => name,
            MemoryProperty::Param(p) => &p.name,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PropertyParam {
    pub name: String,
    pub values: Vec<Spanned<Literal>>,
}

// ── Rules Section (for meta-cells) ───────────────────────────────────

#[derive(Debug, Clone)]
pub struct RulesSection {
    pub rules: Vec<Spanned<Rule>>,
}

#[derive(Debug, Clone)]
pub enum Rule {
    /// `contradicts [ephemeral, retain, replicated]`
    Contradicts(Vec<String>),
    /// `implies [persistent]`
    Implies(Vec<String>),
    /// `requires [persistent]` — must coexist
    Requires(Vec<String>),
    /// `mutex_group durability` — at most one from this group
    MutexGroup(String),
    /// `check { ... }` — custom validation logic (for checker cells)
    Check(Vec<Spanned<Statement>>),
    /// `matches [persistent, consistent]` — backend selection rule
    Matches(Vec<String>),
    /// `native "rust_fn_name"` — bridge to native implementation
    Native(String),
    /// `assert expr == expected` — test assertion
    Assert(Spanned<Expr>),
    /// `assert_fails expr` — negative test assertion: passes when
    /// evaluating expr produces a runtime error (e.g. an invalid state
    /// transition), fails when it succeeds.
    AssertFails(Spanned<Expr>),
    /// `assert_fails expr matching "text"` — also requires the raised error
    /// to contain `text`, so the test cannot pass for the wrong reason (an
    /// UndefinedVar instead of the invalid transition it meant to prove).
    AssertFailsMatching(Spanned<Expr>, String),
    /// `let orders = fixture()` — a binding visible to the following rules
    /// of the same test cell.
    Let { name: String, value: Spanned<Expr> },
    /// `mock think "reply"` / `mock think ["a", "b"]` queue the next LLM
    /// replies; `mock think error "timeout"` queues a failure. think()
    /// consumes the queue first, then falls back to the mock mode.
    MockThink { reply: Spanned<Expr>, is_error: bool },
    /// `mock approve false` / `mock approve [true, false]` — script the
    /// next answers of the human-approval builtin (auto-approved otherwise).
    MockApprove { reply: Spanned<Expr> },
    /// `mock price_check 42` / `mock price_check error "down"`: the next
    /// call of handler `name` (a tool, an http wrapper, anything) returns
    /// the value — or raises — instead of running its body.
    /// `expects` (RFC 0007): `mock Cell.h("a", _) reply` — what the call
    /// must be made with; `None` at a place accepts any value there.
    MockHandler { name: String, reply: Spanned<Expr>, is_error: bool, expects: Option<Vec<Option<Spanned<Expr>>>> },
    /// V1.6: `property "name" forall x: Int in 0..100 ensures expr`
    /// — randomized test that quantifies over `count` random inputs.
    Property {
        name: String,
        var: String,
        ty: String,           // "Int" or "String"
        lo: i64,
        hi: i64,
        count: u32,
        body: Spanned<Expr>,
    },
}

// ── Runtime Section ──────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct RuntimeSection {
    pub entries: Vec<Spanned<RuntimeEntry>>,
}

#[derive(Debug, Clone)]
pub enum RuntimeEntry {
    /// `emit signal_name(args)` — fire a signal on startup or in response
    Emit { signal_name: String, args: Vec<Spanned<Expr>> },
    /// `connect cell_a.signal -> cell_b` — explicit signal wiring
    Connect { from_cell: String, signal: String, to_cell: String },
    /// `start cell_name` — launch a child cell
    Start { cell_name: String },
    /// Arbitrary statement for scripting
    Stmt(Statement),
}

// ── State Machine ────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct StateMachineSection {
    pub name: String,
    pub initial: String,
    pub transitions: Vec<Spanned<Transition>>,
    /// Optional bracketed annotations: `state foo [max_instances(1000)] { ... }`.
    /// Used by the budget checker (V1.4) to bound the per-instance storage
    /// footprint of dynamic state-machine instance IDs.
    pub properties: Vec<Spanned<MemoryProperty>>,
    /// Optional sum-type annotation: `state order: OrderState { ... }`.
    /// When set, the refinement checker verifies that every transition
    /// target is a variant of this type, and `transition(id, Variant)`
    /// calls become type-checked.
    pub state_type: Option<String>,
}

impl StateMachineSection {
    /// Runtime dispatch in declaration order. The first matching target
    /// supplies the guard. Lean replays this exact row, including its indices.
    pub fn outgoing<'a>(&'a self, state: &'a str) -> impl Iterator<Item = (usize, &'a Transition)> + 'a {
        self.transitions.iter().enumerate().filter_map(move |(i, item)| {
            let t = &item.node;
            let applies = if t.from == "*" {
                self.wildcard_applies(t, state)
            } else {
                t.from == state
            };
            applies.then_some((i, t))
        })
    }

    /// Does the wildcard edge `t` (`* -> x [except […]]`) leave `state`?
    /// `*` means EVERY state — `* -> deleted` must also delete a `read`
    /// message — so a wildcard un-terminates otherwise final states unless
    /// they are listed in `except`. `soma verify` points that out.
    pub fn wildcard_applies(&self, t: &Transition, state: &str) -> bool {
        // `*` ranges over the states THIS machine declares: an instance
        // stored in a state an older program had (renamed since) is not
        // silently swept out through `* -> cancelled` — it needs a migration
        let declared = self.initial == state
            || self.transitions.iter().any(|x| x.node.to == state || (x.node.from != "*" && x.node.from == state));
        declared && state != t.to && !t.except.iter().any(|e| e == state)
    }
}

#[derive(Debug, Clone)]
pub struct Transition {
    /// Source state ("*" = any)
    pub from: String,
    /// Target state
    pub to: String,
    /// `* -> failed except [paid, denied]`: states a wildcard edge does NOT
    /// leave. Empty for ordinary edges.
    pub except: Vec<String>,
    /// Guard condition (must be true for transition to proceed)
    pub guard: Option<Spanned<Expr>>,
    /// Effect statements (run after transition)
    pub effect: Vec<Spanned<Statement>>,
}

// ── Interior (Children) ──────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct InteriorSection {
    pub cells: Vec<Spanned<CellDef>>,
}

// ── Signal Handlers ──────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct OnSection {
    pub signal_name: String,
    pub params: Vec<Param>,
    pub body: Vec<Spanned<Statement>>,
    /// Handler properties: e.g. [native]
    pub properties: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum Statement {
    Let {
        name: String,
        value: Spanned<Expr>,
    },
    Assign {
        name: String,
        value: Spanned<Expr>,
    },
    Return {
        value: Spanned<Expr>,
    },
    If {
        condition: Spanned<Expr>,
        then_body: Vec<Spanned<Statement>>,
        else_body: Vec<Spanned<Statement>>,
    },
    For {
        var: String,
        iter: Spanned<Expr>,
        body: Vec<Spanned<Statement>>,
        /// Optional `[loop_bound(N)]` annotation, used by the V1.4
        /// budget checker. When present, overrides the default
        /// conservative iteration count for this loop.
        bound: Option<u64>,
    },
    While {
        condition: Spanned<Expr>,
        body: Vec<Spanned<Statement>>,
        /// Optional `[loop_bound(N)]` annotation, used by the V1.4
        /// budget checker. When present, overrides the default
        /// conservative iteration count for this loop.
        bound: Option<u64>,
    },
    Emit {
        signal_name: String,
        args: Vec<Spanned<Expr>>,
    },
    Require {
        constraint: Spanned<Constraint>,
        else_signal: String,
        /// `require … else Tag "…" under "SAN-02"`: the rule of the law this
        /// refusal serves (checker/law.rs). At run time the refusal's message
        /// ends with it: ` — rule "SAN-02"`.
        under: Option<String>,
    },
    MethodCall {
        target: String,
        method: String,
        args: Vec<Spanned<Expr>>,
    },
    /// Index assignment: `xs[i] = v`, `m[k] = v`. `name` is the local
    /// variable holding the list or map; the element/key is replaced in
    /// place (value semantics — the binding is rebound to the new value).
    IndexSet {
        name: String,
        index: Spanned<Expr>,
        value: Spanned<Expr>,
    },
    Break,
    Continue,
    /// Postcondition: ensure condition — checked after handler returns
    Ensure {
        condition: Spanned<Expr>,
    },
    /// Bare expression statement (for function calls as statements)
    ExprStmt {
        expr: Spanned<Expr>,
    },
}

// ── Types ────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum TypeExpr {
    /// Simple type: Int, String, Bool, Float
    Simple(String),
    /// Generic type: Map<K, V>, List<T>, Result<T, E>
    Generic {
        name: String,
        args: Vec<Spanned<TypeExpr>>,
    },
    /// Reference to another cell's type: Orders.OrderId
    CellRef {
        cell: String,
        member: String,
    },
}

// ── Constraints ──────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum Constraint {
    /// a < b, a == b, etc.
    Comparison {
        left: Spanned<Expr>,
        op: CmpOp,
        right: Spanned<Expr>,
    },
    /// valid(user), sorted(list)
    Predicate {
        name: String,
        args: Vec<Spanned<Expr>>,
    },
    /// constraint && constraint
    And(Box<Spanned<Constraint>>, Box<Spanned<Constraint>>),
    /// constraint || constraint
    Or(Box<Spanned<Constraint>>, Box<Spanned<Constraint>>),
    /// !constraint
    Not(Box<Spanned<Constraint>>),
    /// A textual/descriptive promise: promise "all payments settle within 24h"
    Descriptive(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
}

impl fmt::Display for CmpOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lt => write!(f, "<"),
            Self::Gt => write!(f, ">"),
            Self::Le => write!(f, "<="),
            Self::Ge => write!(f, ">="),
            Self::Eq => write!(f, "=="),
            Self::Ne => write!(f, "!="),
        }
    }
}

// ── Expressions ──────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub enum Expr {
    Literal(Literal),
    Ident(String),
    FieldAccess {
        target: Box<Spanned<Expr>>,
        field: String,
    },
    /// Bracket indexing: `xs[i]`, `m[k]`, `s[i]`. Reads an element of a
    /// list (by position), a map (by key), or a string (by char index).
    Index {
        target: Box<Spanned<Expr>>,
        index: Box<Spanned<Expr>>,
    },
    MethodCall {
        target: Box<Spanned<Expr>>,
        method: String,
        args: Vec<Spanned<Expr>>,
    },
    /// Free function / signal call: compute(n - 1)
    FnCall {
        name: String,
        args: Vec<Spanned<Expr>>,
    },
    BinaryOp {
        left: Box<Spanned<Expr>>,
        op: BinOp,
        right: Box<Spanned<Expr>>,
    },
    /// Comparison operators as expressions (for if conditions)
    CmpOp {
        left: Box<Spanned<Expr>>,
        op: CmpOp,
        right: Box<Spanned<Expr>>,
    },
    Not(Box<Spanned<Expr>>),
    /// Record literal: User { name: "Alice", age: 30 }
    Record {
        type_name: String,
        fields: Vec<(String, Spanned<Expr>)>,
    },
    /// Try expression: try { expr } returns map with value or error
    Try(Box<Spanned<Expr>>),
    /// Pipe: expr |> fn(args) → fn(expr, args)
    Pipe {
        left: Box<Spanned<Expr>>,
        right: Box<Spanned<Expr>>,
    },
    /// Match expression: match expr { pattern -> result, ... }
    Match {
        subject: Box<Spanned<Expr>>,
        arms: Vec<MatchArm>,
    },
    /// Lambda: s => expr
    Lambda {
        param: String,
        body: Box<Spanned<Expr>>,
    },
    /// Block lambda: s => { stmts; result_expr }
    LambdaBlock {
        param: String,
        stmts: Vec<Spanned<Statement>>,
        result: Box<Spanned<Expr>>,
    },
    /// List literal: [1, 2, 3] or []
    ListLiteral(Vec<Spanned<Expr>>),
    /// Try-propagate: expr? — if expr has .error, return early; otherwise unwrap .value
    TryPropagate(Box<Spanned<Expr>>),
    /// If expression: if cond { expr } else { expr }
    IfExpr {
        condition: Box<Spanned<Expr>>,
        then_body: Vec<Spanned<Statement>>,
        then_result: Box<Spanned<Expr>>,
        else_body: Vec<Spanned<Statement>>,
        else_result: Box<Spanned<Expr>>,
    },
}

#[derive(Debug, Clone)]
pub struct MatchArm {
    pub pattern: MatchPattern,
    /// Guard clause: pattern if condition -> result
    pub guard: Option<Spanned<Expr>>,
    pub body: Vec<Spanned<Statement>>,
    /// The result expression (last expression in body, or the single expression after ->)
    pub result: Spanned<Expr>,
}

#[derive(Debug, Clone)]
pub enum MatchPattern {
    Literal(Literal),
    Wildcard,           // _
    Variable(String),   // x — binds the matched value
    Or(Vec<MatchPattern>), // pat1 | pat2 | pat3
    /// Map destructuring: {method: "GET", path, body}
    /// Each entry is (field_name, pattern). If pattern is Variable with same name, it's a binding.
    MapDestructure(Vec<(String, MatchPattern)>),
    /// String prefix: "/api/" + rest — matches prefix and binds remainder
    StringPrefix { prefix: String, rest: String },
    /// Range pattern: 1..10 matches integers in [1, 10)
    Range { from: i64, to: i64 },
    /// Sum-type variant pattern.  `Pending`, `Accepted { id, .. }`, `Up(n)`.
    /// `type_name` is `Some("Foo")` only when the user wrote `Foo::Variant`.
    Variant {
        type_name: Option<String>,
        name: String,
        fields: VariantPatternFields,
    },
}

#[derive(Debug, Clone)]
pub enum VariantPatternFields {
    Unit,
    Tuple(Vec<MatchPattern>),
    /// Struct fields with optional `..` rest at the end.
    Struct {
        fields: Vec<(String, MatchPattern)>,
        rest: bool,
    },
}

#[derive(Debug, Clone)]
pub enum Literal {
    Int(i64),
    BigInt(String),
    Float(f64),
    String(String),
    Bool(bool),
    Duration(Duration),
    Percentage(f64),
    Unit,
}

#[derive(Debug, Clone)]
pub struct Duration {
    pub value: f64,
    pub unit: DurationUnit,
    /// the exact whole milliseconds (the lexer refuses a fraction of one)
    pub ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurationUnit {
    Milliseconds,
    Seconds,
    Minutes,
    Hours,
    Days,
    Years,
}

fn binop_prec(op: BinOp) -> u8 {
    match op { BinOp::Or => 1, BinOp::And => 2, BinOp::Add | BinOp::Sub => 4, BinOp::Mul | BinOp::Div | BinOp::Mod => 5 }
}

fn expr_prec(e: &Expr) -> u8 {
    match e { Expr::BinaryOp { op, .. } => binop_prec(*op), Expr::CmpOp { .. } => 3, _ => 9 }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    And,
    Or,
}

impl fmt::Display for BinOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Add => write!(f, "+"),
            Self::Sub => write!(f, "-"),
            Self::Mul => write!(f, "*"),
            Self::Div => write!(f, "/"),
            Self::Mod => write!(f, "%"),
            Self::And => write!(f, "&&"),
            Self::Or => write!(f, "||"),
        }
    }
}

/// The index a parser temporary stands for (`bal[ks[pick(0)]] -= n` reads
/// its index once into `__soma_ix_…`): diagnostics quote the author's text.
fn hoisted_names() -> &'static std::sync::Mutex<std::collections::HashMap<String, String>> {
    static H: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, String>>> = std::sync::OnceLock::new();
    H.get_or_init(Default::default)
}

pub fn note_hoisted(tmp: &str, index: &Expr) {
    let text = render_expr(index);
    if let Ok(mut h) = hoisted_names().lock() { h.insert(tmp.to_string(), text); }
}

/// Render an expression back to (approximate) source text. Used by
/// diagnostics that quote the offending expression — memory invariant
/// violations, verify output — so the message shows `abs(position) <= 5`
/// rather than an AST dump.
pub fn render_expr(expr: &Expr) -> String {
    match expr {
        Expr::Literal(Literal::Int(n)) => n.to_string(),
        Expr::Literal(Literal::BigInt(s)) => s.clone(),
        Expr::Literal(Literal::Float(f)) => format!("{f:?}"),
        // (quotes and backslashes escaped: `c.get("a", "b")` and one key
        // holding `a", "b` had the same text — and texts are compared)
        Expr::Literal(Literal::String(s)) => format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")),
        Expr::Literal(Literal::Bool(b)) => b.to_string(),
        Expr::Literal(Literal::Unit) => "()".to_string(),
        // as the author wrote them: the catch-all printed Rust's `Debug`
        // (`Duration(Duration { value: 200.0, unit: Milliseconds })`)
        Expr::Literal(Literal::Duration(d)) => format!("{}{}", d.value, match d.unit {
            DurationUnit::Milliseconds => "ms",
            DurationUnit::Seconds => "s",
            DurationUnit::Minutes => "min",
            DurationUnit::Hours => "h",
            DurationUnit::Days => "d",
            DurationUnit::Years => "y",
        }),
        Expr::Literal(Literal::Percentage(p)) => format!("{p}%"),
        Expr::Ident(name) if name.starts_with("__soma_ix_") => hoisted_names().lock().ok()
            .and_then(|h| h.get(name).cloned()).unwrap_or_else(|| name.clone()),
        Expr::Ident(name) => name.clone(),
        Expr::FieldAccess { target, field } => format!("{}.{}", render_expr(&target.node), field),
        Expr::Index { target, index } => format!("{}[{}]", render_expr(&target.node), render_expr(&index.node)),
        Expr::MethodCall { target, method, args } => {
            let a: Vec<String> = args.iter().map(|x| render_expr(&x.node)).collect();
            format!("{}.{}({})", render_expr(&target.node), method, a.join(", "))
        }
        // `a ?? b` is desugared to _coalesce(a, b) by the parser
        Expr::FnCall { name, args } if name == "_coalesce" && args.len() == 2 => {
            format!("({} ?? {})", render_expr(&args[0].node), render_expr(&args[1].node))
        }
        // `std.f(…)` is _std("f", …)
        Expr::FnCall { name, args } if name == "_std" && matches!(args.first().map(|a| &a.node), Some(Expr::Literal(Literal::String(_)))) => {
            let Some(Expr::Literal(Literal::String(f))) = args.first().map(|a| &a.node) else { unreachable!() };
            let a: Vec<String> = args[1..].iter().map(|x| render_expr(&x.node)).collect();
            format!("std.{}({})", f, a.join(", "))
        }
        Expr::FnCall { name, args } => {
            let a: Vec<String> = args.iter().map(|x| render_expr(&x.node)).collect();
            // `await approve(…)` is the builtin await_approve
            let name = match name.strip_prefix("await_") { Some(w) if matches!(w, "approve" | "signal" | "sleep") => format!("await {}", w), _ => name.clone() };
            format!("{}({})", name, a.join(", "))
        }
        // parentheses where precedence needs them (`0.0 - (0.0 - n)` was
        // shown as `0.0 - 0.0 - n`)
        Expr::BinaryOp { left, op, right } => {
            let p = binop_prec(*op);
            let l = render_expr(&left.node);
            let r = render_expr(&right.node);
            let l = if expr_prec(&left.node) < p { format!("({})", l) } else { l };
            // operators parse left to right: a right operand of the same
            // precedence was parenthesized by its author (`"n=" + (n + 1)`
            // was shown as `"n=" + n + 1`, a different value)
            let rp = expr_prec(&right.node);
            let r = if rp <= p { format!("({})", r) } else { r };
            format!("{} {} {}", l, op, r)
        }
        Expr::CmpOp { left, op, right } => {
            let wrap = |e: &Expr| { let t = render_expr(e); if expr_prec(e) <= 3 { format!("({})", t) } else { t } };
            format!("{} {} {}", wrap(&left.node), op, wrap(&right.node))
        }
        // `!(n < 0)` rendered as `!n < 0`, which reads as `(!n) < 0`
        Expr::Not(inner) => match &inner.node {
            Expr::CmpOp { .. } | Expr::BinaryOp { .. } | Expr::Pipe { .. } | Expr::IfExpr { .. }
            | Expr::Match { .. } | Expr::Lambda { .. } | Expr::LambdaBlock { .. } => format!("!({})", render_expr(&inner.node)),
            _ => format!("!{}", render_expr(&inner.node)),
        },
        // never a Debug dump in a diagnostic: name the form
        Expr::Match { subject, .. } => format!("match {} {{ … }}", render_expr(&subject.node)),
        Expr::Lambda { param, .. } | Expr::LambdaBlock { param, .. } => format!("{} => …", param),
        Expr::IfExpr { condition, .. } => format!("if {} {{ … }} else {{ … }}", render_expr(&condition.node)),
        Expr::Try(inner) => format!("try {{ {} }}", render_expr(&inner.node)),
        Expr::TryPropagate(inner) => format!("{}?", render_expr(&inner.node)),
        Expr::Pipe { left, right } => format!("{} |> {}", render_expr(&left.node), render_expr(&right.node)),
        Expr::Record { type_name, .. } => format!("{} {{ … }}", type_name),
        Expr::ListLiteral(items) => format!("[{}]", items.iter().map(|i| render_expr(&i.node)).collect::<Vec<_>>().join(", ")),
    }
}

/// How many arguments a handler accepts: all of them, or fewer when the
/// trailing parameters are `Map`s (an options map left out is `map()` —
/// `request(method, path, body)` for a `request` that also takes
/// `query: Map, headers: Map`).
pub fn accepted_arities(params: &[Param]) -> Vec<usize> {
    let mut out = vec![params.len()];
    let mut n = params.len();
    // a trailing `Map` / `Map<…>` — and `request`'s query / headers
    // parameter by the role rule (`Map<String, String>` or `Any`, named
    // `query` / `headers`): `request(m, p, b)` used to fail when they were
    // typed anything but plain `Map`
    let omittable = |i: usize| {
        let p = &params[i];
        matches!(&p.ty.node, TypeExpr::Simple(t) if t == "Map")
            || matches!(&p.ty.node, TypeExpr::Generic { name, .. } if name == "Map")
            || (i >= 3 && (REQUEST_QUERY_NAMES.contains(&p.name.as_str()) || REQUEST_HEADER_NAMES.contains(&p.name.as_str()))
                && request_map_type_ok(&p.ty.node))
    };
    while n > 0 && omittable(n - 1) {
        n -= 1;
        out.push(n);
    }
    out
}

/// What one of `request`'s optional 4th / 5th parameters receives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestExtra {
    Query,
    Headers,
}

/// Names a `request` parameter may take to receive the URL query map.
pub const REQUEST_QUERY_NAMES: &[&str] = &["query", "q"];
/// Names a `request` parameter may take to receive the request headers.
pub const REQUEST_HEADER_NAMES: &[&str] = &["headers", "hdrs"];

/// THE rule for `on request(method, path, body, …)`'s optional parameters,
/// shared by `soma serve` (start-up and binding), `soma check` and `soma run
/// … request`. The name decides, and it must say which it is: a 4th
/// parameter named `query` / `q` gets the query, `headers` / `hdrs` the
/// headers; with five, the 4th is the query and the 5th the headers, named
/// so. Any other name is refused — a lone `h: Map` used to receive the
/// QUERY, so `?authorization=…` forged a header.
pub fn request_extra_roles(names: &[&str]) -> Result<Vec<RequestExtra>, String> {
    let is_query = |n: &str| REQUEST_QUERY_NAMES.contains(&n);
    let is_headers = |n: &str| REQUEST_HEADER_NAMES.contains(&n);
    match names.len() {
        0..=3 => Ok(Vec::new()),
        4 => {
            let n = names[3];
            if is_query(n) { Ok(vec![RequestExtra::Query]) }
            else if is_headers(n) { Ok(vec![RequestExtra::Headers]) }
            else {
                Err(format!("`request`'s 4th parameter `{}` does not say what it receives: name it `query` (the URL query map) or `headers` (the request headers)", n))
            }
        }
        5 => {
            if is_query(names[3]) && is_headers(names[4]) {
                Ok(vec![RequestExtra::Query, RequestExtra::Headers])
            } else {
                Err(format!("`request`'s 4th parameter is the query and its 5th the headers: name them `query` and `headers` — write `on request(method, path, body, query: Map, headers: Map)` (it declares `{}, {}`)", names[3], names[4]))
            }
        }
        n => Err(format!("`request` takes at most 5 parameters (method, path, body, query: Map, headers: Map), it declares {}", n)),
    }
}

/// `request_extra_roles` over a handler's parameters — and their TYPES: the
/// query and the headers arrive as a Map of String → String, so a `query` /
/// `headers` parameter is typed `Map`, `Map<String, String>` or `Any`.
/// `query: String` or `headers: String` passed check and start-up, then
/// every request failed its binding (and the 400 quoted the client's
/// headers, cookies included); `Map<String, Int>` / `Map<Int, String>` /
/// `Map<String, List>` did the same.
pub fn request_param_roles(params: &[Param]) -> Result<Vec<RequestExtra>, String> {
    let names: Vec<&str> = params.iter().map(|p| p.name.as_str()).collect();
    let roles = request_extra_roles(&names)?;
    for (i, role) in roles.iter().enumerate() {
        let p = &params[3 + i];
        if !request_map_type_ok(&p.ty.node) {
            let what = if *role == RequestExtra::Query { "the URL query" } else { "the request headers" };
            return Err(format!("`request`'s parameter `{}` receives {} as a Map of String to String: declare it `{}: Map` (or `Map<String, String>` / `Any`; it declares `{}`)", p.name, what, p.name, type_expr_text(&p.ty.node)));
        }
    }
    Ok(roles)
}

/// `Map`, `Map<String, String>` or `Any` — the types a request's query /
/// headers map binds to
pub fn request_map_type_ok(t: &TypeExpr) -> bool {
    match t {
        TypeExpr::Simple(n) => n == "Map" || n == "Any",
        TypeExpr::Generic { name, args } => name == "Map" && args.len() == 2
            && args.iter().all(|a| matches!(&a.node, TypeExpr::Simple(n) if n == "String")),
        _ => false,
    }
}

/// a type as written: `Map<String, Int>`, `Orders.OrderId`
pub fn type_expr_text(t: &TypeExpr) -> String {
    match t {
        TypeExpr::Simple(n) => n.clone(),
        TypeExpr::Generic { name, args } => format!("{}<{}>", name, args.iter().map(|a| type_expr_text(&a.node)).collect::<Vec<_>>().join(", ")),
        TypeExpr::CellRef { cell, member } => format!("{}.{}", cell, member),
        #[allow(unreachable_patterns)]
        _ => "?".to_string(),
    }
}
