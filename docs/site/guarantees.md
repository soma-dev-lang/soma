# What Soma guarantees — and what it does not

Three columns, no adjectives. If a claim about Soma is not in the first two
columns, it is not a guarantee.

## 1. PROVEN statically — by `soma verify`, before the program runs

On the **state machine** of each cell (a finite graph, model-checked):

| Property | Meaning | How to ask |
|---|---|---|
| Reachability | every declared state can be reached from `initial` | always |
| Deadlock-freedom | no reachable non-final state without an exit | always |
| Liveness | every state can reach some final state — or, for a REACTIVE machine with no final state (a pump, an interlock), every reachable state can return to the initial one | always (a cyclic machine that cannot return home is a ⚠) |
| Stored history | `[verify]` properties are proven for the CURRENT graph: an instance that took an edge an older version of the program allowed keeps that history (the start-up audit reports only instances in undeclared states) — migrate or reset those instances when you remove an edge; one `soma serve` per program and data directory runs the every/after ticks (a second one logs that it does not, and takes over within ~2 s if the first stops) | — |
| `eventually = [...]` | every path reaches one of these states | `soma.toml [verify]` |
| `never = [...]` | these states are unreachable | `soma.toml [verify]` |
| `always = [...]` | the machine is only ever in one of these states | `soma.toml [verify]` |
| after … `never` | once X was reached, Y is unreachable | `[verify.after.X] never = ["Y"]` |
| after … `eventually` | after X every path reaches one of … | `[verify.after.X] eventually = [...]` |
| precedence | no path reaches T without one of / each of … | `[verify.before.T] requires / requires_all` |

On the **handlers**:

| Property | Meaning |
|---|---|
| Refinement | every `transition(id, "x")` with a literal target is a declared edge, and every declared edge is taken by some handler (or reported) |
| Termination | in every cell: bounded loops, recursion on an Int argument that decreases towards a lower-bound base case (`if n <= 0 { return … }`), no call cycles; anything else is a ⚠ (a failure under `--strict`) |
| Think-isolation | with only literal transition targets, the properties above hold whatever an LLM returns |
| Cost bound | `cost { tokens: N }` holds when every `think()` has a literal `max_tokens` and runs a known number of times (across sibling handlers) — a declared bound that cannot be proven is a `soma check` error (worded "bound is advisory"), never a silent pass |
| Invariants on known values | a write of a literal, a `clamp(..)`, or a value interval reasoning can bound — including by induction on the slot's own invariant: `(counts.get(k) ?? 0) + 1` keeps `counts >= 0` |

A failed property prints a counter-example path. A property that names a
state no machine declares is an error. `soma verify` refuses a program that
fails `soma check`.

### Optional Lean 4 replay

`soma verify app.cell --lean` asks Lean to check the interpreter's ordered
transition candidates against the declarations and each top-level state
graph. Lean also checks reachability and the single-machine
`always`, `never`, `eventually`, `after` and `before` clauses. Use
`--lean=Graph.lean` to save a standalone proof in a new file after it
passes. Replay it with `lean Graph.lean`. A missing Lean executable,
no top-level machine or a rejected proof fails the command.

The model starts with empty status storage. Calls for different IDs may
alternate. Lean proves that rollback restores previous statuses, including
absence, even for nested `try` blocks within a transaction. Safety follows
for each ID's committed history. Progress assumes successful moves
continue until a state with no outgoing candidates.

Guards use the move's ID, source and destination and supplied Int, Bool,
String, Unit and map values. For `before` with `assuming`, Lean checks an
integer witness and proves that each excluded guard contradicts the
premise on that move. For example, Treasury's `amount > 500` applies
when the direct authorization guard is selected. Settlement needs no
`amount`. Unsupported guards remain possible and appear in the report.

The proof assumes sequential execution, reliable storage and supplied
handler values and transaction outcomes. It leaves source translation,
Rust execution, floating-point inputs, handler behavior, deadlock
classification, cross-machine rules, business laws and data invariants
outside its scope.

## 1b. CHECKED statically — by `soma check`, on every load of the program

| Property | Meaning |
|---|---|
| Frames | in a `skeleton`, every body does only what its signal's frame says: the slots it reads and writes, the signals and effectful builtins it calls, the edges it takes, the events it emits — helpers included. A body outside its frame is an error that names the missing clause |
| The locked structure | with `skeleton.lock`, a change to a skeleton, to a cell that moves one of their machines, or to the `[verify]` tables is refused until it is accepted on purpose (`soma skeleton --amend`) |
| The law is the one reviewed | with `law.lock`, a `.law` file that differs from its lock is refused |
| Closure by effects | for a program whose skeleton maps a state of the law (`maps`): every signal whose frame writes a slot, or moves a machine, that a `maps` reads carries `realizes Action(…)` or `silent "why"` — before any body exists |
| No forgotten path | for a program under a law: every signal that `realizes` a term serves each rule about that term (`under "R"` on a refusal, a guarded edge or a marked branch) or is `exempt` from it with a reason; a rule nothing serves is an error; a rule with no test is a warning |

These are checks of the program's text, not of its behaviour: see what they
leave out under NOT COVERED.

**"Eventually" is a statement about the graph.** It says no path avoids the
target forever; it does not say anyone will call your handlers. A payment can
sit in `authorized` until someone acts.

## 2. ENFORCED at runtime — always on, cannot be bypassed from Soma code

| Mechanism | Guarantee |
|---|---|
| Memory invariants | checked **before** every `set`, bracket write, `push` and `delete` (for `size`). A violating write raises (`kind "invariant"`) and the slot is unchanged. `soma verify` lists each write it could not prove as *runtime-checked*. On a Float slot a computed value may be NaN (`sqrt(-1.0)`, `inf - inf`), which fails every comparison: such writes are runtime-checked, never "proven". The prover reasons about numbers: an invariant on a FIELD of a record-valued slot (`plans.price >= 0`) or over a structure (`sum_by(inv.lines, "amount") == inv.total`) is runtime-checked, so it is a ⚠ under `verify --strict` — keep a number you need proven in its own `Map<String, Int>` slot. |
| Transitions | `transition()` to an undeclared edge raises `invalid_transition` with the valid targets. Guards raise `guard_failed`. |
| `[immutable]` slots | an entry, once written, never changes: a List slot only grows by `push`, a Map slot only gains new keys — overwriting or deleting an entry raises `kind "invariant"` and the slot is unchanged (an append-only audit log). |
| **Atomic handlers** | A normal handler's SQLite and in-memory slot writes and transitions commit together or are rolled back on failure. SQLite begin/commit failures are errors; queued events, replication and horde starts are released only after commit. A failing `try` rolls back its writes and pushes, while assigned locals and successfully drawn counter IDs remain. A lost transaction or storage read failure aborts the invocation even inside `try`. A `[task]` handler is atomic per step: earlier committed steps remain after a later failure. External HTTP/file/model effects are not undone. |
| **Cross-cell rules** | Verified when soma.toml states them: `[verify.before."Pay.paid"] requires = ["Approval.signed_off"]` explores the PRODUCT of the two cells' machines over every run of the handlers, following one id through both (the instance of `Pay` and the instance of `Approval` with the same id). What counts as evidence in a body: a `require` (or `if … { return }`) on `get_status(id)`, in the cell itself or through a signal of the other cell whose body is that one `return` (`require Approval.status(id) == "signed_off" else NotSigned`), with the SAME id. `requires` is about the past ("was signed off once"); `while = ["Visit.open"]` in the same table is about the present (the other machine IS in that state when the target is entered). A rule whose target is an initial state is refused: an instance is there from the start, by no transition. Instances of different ids are tied by `via = "Ordo.consult_of"` (the slot where the target's instance names the other — written once, when the entry is created, never deleted: `verify` refuses the rule otherwise). A rule nobody states is not verified: `soma verify` names each handler that transitions its own machine while acting on another cell with a machine (`note: cross-cell: …`). Not covered: a link that changes after the entry is created. |
| **Invariants between slots** | `invariant (reserved ?? 0) <= (stock ?? 0)` in a cell's `memory` holds on every write to either slot: the written one is its new value, the others are read at the same key. Enforced at run time, never proven by induction (verify lists it as runtime-checked). |
| **Storage adapters** | Read failures are errors, not missing keys or empty collections. The legacy JSON backend rejects malformed/unreadable files and changes its in-memory state only after a successful file replacement; it has no multi-slot transaction or cross-process isolation. The HTTP adapter validates replies and has bounded requests, but no remote transactions or exactly-once protocol: a failed write can have an unknown remote outcome. HTTP provider selection is available to provider tooling, not wired into `run`/`serve`. |
| **Serialized writers** | within each `soma serve` process, top-level handler invocations that write run one at a time: read-modify-write needs no lock. One that only reads runs beside them, on a snapshot of the last commit (see serving.md). Exception: a `[task]` handler (or tick) runs as steps and waits for each `think()` outside the lock — each step is serialized and atomic, the task as a whole is not (see serving.md). |
| `require` / `ensure` / `fail` | raise; errors carry a `kind` a caller can branch on. |
| **Guards derived from the law** | a signal bound to an action of the law (`realizes Payment(holder, n)`) is entered only when each rule `requires Payment(…): C` holds, C read through the skeleton's `maps`. Judged before the body, on every way into the handler (a call, `soma serve`, a test, `[native]`); a refused call raises kind `law` and writes nothing. |
| **Effects derived from the law** (6.0) | a signal bound to an action is judged when it ends against each `effect Action(…): C` of the law — C read through the `maps`, `old(state(p))` being what was read when the signal was entered. One clause that does not hold is a refusal of kind `law`: everything the call wrote is undone. From the first `effect` in the law, a signal is also held to the keys it writes: a state of the law of an entity its action does not name (every state, for a `silent` signal) must read what it read before. Not held: what a state reads of a `List` slot; a write made by a test cell or a handler run at start. |
| **Proved on the law, held on the code** (6.0) | `soma law app.cell --prove` proves each rule `always x: C` on the LAW alone, reading no code: `initially` implies it, and each action's `requires` and `effect`s carry it. It needs Dafny (exit 2 without). The verdict is `proved on the law`, `not proved` or `not stated`; on the code the word is `held` — by the controls above, at run time — never `proven`. A law that says the wrong thing is held as faithfully as a right one; that the law says what is meant, and that each `maps` reads the right thing, is read by people. |
| Token budget | `set_budget(N)` stops `think()` when the budget is spent; a `set_budget` inside a model's tool call can only lower it. |
| Exhaustive `match` | a missing sum-type arm is a `soma check` error, not a runtime surprise. |

## Cluster scope (available since Soma 2.8.2)

`scale.shard` selects mutable Map slots for **eventual full replication**.
Typed updates are sent only after the local handler commits; incoming
updates use the handler lock and a local transaction. Local `get`, `keys`,
`values` and `len` read the same replica. Logical versions order conflicts;
deletes retain tombstones, persisted with SQLite data for persistent slots.
Reconnect and periodic state exchange repair missed updates when peers can
communicate again. These behaviors have process-level regression tests;
**the verifier does not prove distributed convergence or fault tolerance**.

`strong` and `causal` declarations fail verification and server startup.
A distributed slot with memory invariants, `immutable`, or List operations
is refused because the runtime cannot preserve its guarantees across nodes.
`replicas` does not provision processes, and `tolerance` does not establish a
quorum. A resource-only scale block leaves memory local. Advisory scheduler
leadership follows live membership and can split during a partition.
`verify --strict` rejects the explicit warning about unproved distribution.
See [cluster.md](cluster.md) for setup and migration.

## Modules — what holds of the whole when it holds of each (available since Soma 5.0.0)

A program under several laws that says `uses` in its laws and `of` on its
skeletons (RFC 0008, `soma docs modules`). `soma check` holds: one owner
per symbol, links allowed by an acyclic `uses`, closure by effects through
queries, debts in their module.

PROVEN — by `soma check` and `soma verify`, module by module:
- no call that realizes an action is accepted in a state where one of its
  `requires` is false, states of other modules included (this depends
  neither on cycles nor on events);
- every body stays in its frame;
- "no forgotten path" (E0129, E0130) judged per module holds of the whole;
- the debts of the whole are the disjoint union of those of the modules.

CONDITIONAL — on numbers the last line of `soma check` prints:
- an invariant of a module holds where a third party reads it, with zero
  **re-entrant flow** through that module;
- a module is replaced by another of the same frontier without verifying
  anyone else, with zero re-entrant flow and zero **fallible listener**
  above it.

NOT COVERED:
- the truth of a rule in a sentence, per module or in all — the modules
  keep the accounts and bound what is read and rerun; they prove nothing
  of a sentence;
- the equality of a **copy** and its original;
- the termination of a cascade of events;
- a rule in a sentence whose meaning leans on a law its own law does not
  use (its support is a lower bound).

## 3. NOT COVERED — know this before you rely on Soma

- **Data-dependent rules inside handlers** ("amount ≤ order total", "no refund
  after 30 days"). They are your `if`s and guards. Guards are enforced at
  runtime, not proven; the model checker keeps guarded edges.
- **Cross-cell composition.** Verification is per cell. "stock was taken iff
  the reservation is held" across two cells is tested, not proven (atomic
  handlers do cover the rollback of both cells' writes within one invocation).
- **Conservation / aggregate properties** ("the sum of balances never
  changes"). An invariant sees one written value at a time.
- **Effects outside the process** are not rolled back: HTTP calls, `think()`,
  files, events sent over the `[peers]` bus to another process. (An `emit`
  handled by a cell of the same process IS inside the handler's transaction:
  synchronous, and rolled back with it.)
- **Untyped records.** A record is a map: a typo'd field name reads as `()`.
  Ordering against `()` raises, equality does not.
- **Authentication, authorization, TLS, rate limiting**: `soma serve` has none.
  Put it behind a reverse proxy.
- **Throughput.** Handlers that write are serialized (one that only reads
  runs beside them on a snapshot) and the interpreter walks the AST;
  `[native]` is for numeric kernels only.
- **That a body does what its signal is for.** A frame bounds what a body
  may touch, not what it computes.
- **That a hand-written refusal says what its rule says.** For a rule that
  is only a sentence, `require … under "R"` is counted as serving R whatever
  its condition is: the tag is a claim, backed by the tests written `under
  "R"`. (A rule with a formal reading is served by a guard derived from it:
  see ENFORCED.) A rule nobody wrote in a law is not checked at all.
  `soma review "R"` (5.1) gives a reader the page of the rule and keeps the
  verdict (`faithful`, `gap`, `doubtful`, `law-defect`) with the
  fingerprint of the skeletons read — stale when one changes. The compiler
  does not judge fidelity: it keeps the accounts of those who do.
- **That an agent stays in its role.** A role (`soma --role chair`, 5.1)
  shows an agent its commands, refuses the others and the owner's gestures
  (`law --lock`, `skeleton --freeze`, `--amend`), and the hook says an edit
  outside the role. It is an interface, not a security boundary: an agent
  with a shell can still write a law or run the binary with no role. The
  hook undoes nothing.
- **What the journal says.** In a role each command adds a line to
  `.soma/journal.jsonl` (`soma doctor --usage` reads it). It describes how
  the tools were used, not the quality of the program; it is local, holds
  no content of the program, and `[agent] journal = false` turns it off.
- **A rule that says what always holds (`always …`) is monitored, not proven.**
  Its monitor is derived from the law and judged when a trace is played
  (`soma refute`), not on every write. A trace that does not refute it
  proves nothing.
- **A rule over a batch, a history or a deadline.** The formal reading of a
  rule is a precondition of one call over the present state. `silent` is
  declared and reviewed, not proven.
- **Maturity.** Experimental, one author, nine packages in the registry. The
  verifier itself is tested — every release runs the Rust suite, a numeric
  oracle and a differential fuzzer of the interpreter against native code
  (figures on [the status page](/status)) — but it is not mechanically
  verified.
