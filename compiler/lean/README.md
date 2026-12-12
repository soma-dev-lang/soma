# Replaying Soma state machines in Lean 4

Run these commands from the repository root with Rust and Lean 4 on the
path. Elan reads the version pinned in [lean-toolchain](../../lean-toolchain).
The proof uses Lean's built-in libraries. No Lake project or Mathlib
download is needed.

```sh
cargo build --manifest-path compiler/Cargo.toml --release --locked
compiler/target/release/soma verify rebalancer/app.cell --lean=Rebalance.lean
lean -DwarningAsError=true Rebalance.lean
```

This checks one machine, 20 transition declarations and 15 temporal
clauses. Use `--lean` alone to check without saving, or add `--json` to
inspect `lean.status`, machine and declaration counts, properties, guard
coverage, errors and the artifact path. Set `SOMA_LEAN` to the Lean
executable if it is outside the path.

Soma runs its ordinary checks first. A failure there skips replay.
Replay requires one entry file and at least one top-level state machine.
A missing prover, an unreadable manifest, a manifest targeting only
other cells, a rejected proof or an export failure fails the command.
Choose a fresh output path. Soma writes it only after Lean accepts the
proof. Ordinary `soma verify` has no Lean dependency. The `--strict`
flag still rejects a runtime-only guard check. Proving what a successful
guard implies leaves open whether every caller can pass it.

## Examples

### Treasury

```sh
compiler/target/release/soma verify treasury/app.cell --lean=Treasury.lean
cat Treasury.lean compiler/lean/examples/Treasury.lean.inc | lean -DwarningAsError=true --stdin
```

The [policy](../../treasury/soma.toml) requires `signed_off` before
`paid` assuming `amount > 500`. Only direct authorization tests
`amount <= 500`. Settlement has no amount argument.

* `feasible1` supplies an integer witness to the premise for every ID.
  `impossible1` proves that no valuation satisfies both the premise
  and the excluded guard in the same scope.
* `conditional1_1` excludes every successful trace to `paid` that
  avoids sign-off and satisfies the premise where that guard is selected.
  `committedConditional1_1` applies this result to any ID's committed history.
* `bypass1_1` identifies a committed call outside the premise if payment
  occurred without sign-off. The [example](examples/Treasury.lean.inc)
  uses it to prove `unsignedPaymentLimit`. Every such payment has an
  authorization for the **same ID** whose guard read an integer amount
  at most 500. The theorem needs no assumption about the supplied amount.

The example also checks two payments with interleaved calls. A failed
outer `try` undoes a successful inner one. A returns to `pending_signoff`
and B has no stored status. On retry, A reaches `paid` through sign-off
and B reaches it directly. The proofs concern the amount read by the
guard. They cannot establish whether it matches the invoice.

### RefundAgent

The shared services manifest targets Payments. Copy the unchanged
RefundAgent source beside a [policy for that cell](examples/refund.toml)
to reproduce the test without changing the corpus.

```sh
work=$(mktemp -d)
cp examples/corpus/services/refund_agent.cell "$work/app.cell"
cp compiler/lean/examples/refund.toml "$work/soma.toml"
compiler/target/release/soma verify "$work/app.cell" --lean="$work/Refund.lean"
cat "$work/Refund.lean" compiler/lean/examples/Refund.lean.inc | lean -DwarningAsError=true --stdin
```

The only way into `paid` selects guard 1. The generated `arrival1` theorem
ties this guard to the last committed move for that ID. The
[example](examples/Refund.lean.inc) proves `committedRefundLimits`.
That move read an integer `order.days` at most 30. If the requested
amount was an integer, the same move read an integer `order.amount`
at least as large. The proof assumes no particular map layout or
history of other IDs.

### Warehouse

```sh
work=$(mktemp -d)
cp examples/corpus/services/warehouse_reservations.cell "$work/app.cell"
cp compiler/lean/examples/warehouse.toml "$work/soma.toml"
compiler/target/release/soma verify "$work/app.cell" --lean="$work/Warehouse.lean"
cat "$work/Warehouse.lean" compiler/lean/examples/Warehouse.lean.inc | lean -DwarningAsError=true --stdin
```

The [policy](examples/warehouse.toml) requires both `held` and `picked`
before `shipped`. The [example](examples/Warehouse.lean.inc) combines
that precedence proof with `visit0` to recover the earlier hold for
the same reservation. If the supervisor string was empty at that move,
the quantity was at most 100. The test checks the interpreter's stock
balance separately. Stock is outside the status model.

All three examples extend generated files with application-specific
theorems and print their axiom dependencies. To audit another theorem,
append `#print axioms Machine1.runtimePaths` to a copy of a certificate
and run Lean on it.

## How to read the certificate

The [exporter](../src/commands/lean.rs) embeds [Temporal.lean](Temporal.lean)
and adds a namespace per machine. Each namespace has a numbered state
dictionary. Names and strings in Lean terms use UTF-8 bytes. Descriptive
comments escape source text. The finite checks use `decide +kernel`.

### Dispatch

1. `declarations` lists the parsed transitions in source order. A rule has
   a source (`none` for `*`), a destination and any `except` states.
2. `dispatch` records each state's ordered list of (destination, declaration
   index) pairs. The exporter calls the same
   [outgoing iterator](../src/ast/mod.rs) as the
   [interpreter](../src/interpreter/mod.rs). Both indices start at zero.
3. `graph` contains the temporal checker's adjacency rows. Repeated edges
   with the same destination collapse into one.

Lean expands the declarations independently. A wildcard skips its own
target and states in `except`. The theorem `correspondence` proves
that every candidate row agrees with this expansion in order, including
duplicate destinations, and that lookup succeeds exactly on graph edges.
`literalStarRejected` checks the iterator's answer for a stale stored
state literally named `*`, outside the numbered table.

`accepts` models both `transition(id, to)` and `transition(id, from, to)`.
An explicit source must match. The first matching candidate selects the
guard. A failed check ends the call. Other checks such as a data invariant
can veto a move. `runtimePaths` proves that every finite sequence of
successful moves follows graph edges, preserving the states it avoided.

### Guard evaluation

The [guard exporter](../src/commands/lean/guards.rs) records expressions
by declaration index. Lean binds `_id`, `_from` and `_to` to the move.
Other names resolve in order through caller locals, memory slot values,
variants and bare state names. The frame supplies the lookup results.
A local bound to unit still shadows a slot.

The model covers Int, Bool, String, Unit and maps with distinct string
keys. It supports comparisons, plain field reads, `??`, expression-only
`if`, short-circuit logic, integer addition, subtraction, multiplication
and remainder, and string concatenation. Multiplication checks Soma's bit
limit. A missing map key gives unit. An evaluation error cannot pass a
guard. `guardN` proves the selected guard evaluated to true. For a
noninitial state with a single winning declaration, `arrivalN` also
proves which committed call passed that guard. `visitN` retains that
evidence after the instance moves on.

Unsupported syntax, including division, interpolated strings, direct
storage methods and computed collection properties, makes the whole
guard external. The report lists these under `lean.guards.external`.
They can accept or veto a move. Conditional precedence keeps their edges.
If the proof would need to remove one, or the assumption has no integer
witness, replay fails. Bindings may vary between calls. A premise applies
only on committed moves selecting declarations it excludes.

### Status and rollback

`Machine.run` starts with empty storage. Each successful call writes
the target under its ID and journals the previous optional status.
A refused call leaves storage unchanged. `Machine.status` gives the
source a new transition would read, defaulting to the initial state.
`Machine.run` itself distinguishes absence from a stored initial state.

`Machine.rewind` proves that undoing writes back to a savepoint restores
the previous store and the earlier journal. `Machine.flatten` and
`Machine.nested` show that erasing failed nested blocks gives the same
result as executing them and rolling them back. `Machine.projection`
shows that each ID's stored value agrees with its own successful,
committed calls. This history is proof data, stored newest first.
`Machine.replayPrefix` recovers the status at any point in that history
by replaying just the earlier calls with their recorded frames and check
results. The `after … never` theorem checks any later move, including a
move in the middle of a committed batch.

### Temporal clauses

`propertyN` is a graph theorem. `runtimePropertyN` applies it to
successful moves. Safety clauses also get `committedPropertyN` for
arbitrary finite batches, including interleaved IDs and rollback.

| Claim | What the proof checks |
|---|---|
| Reachability | Every row has a path from the initial state. No reachable edge leaves the table. Each discovery has an earlier predecessor or is the initial state. |
| `always`, `never` | An inductive set contains the root and is closed under every edge. It lies within the allowed states or excludes the forbidden state. |
| `before … requires` | No path reaches the target while avoiding all listed states. Both endpoints count, matching Soma. Each `requires_all` entry produces a separate claim. |
| `after … never` | Every positive-length continuation from the trigger avoids the forbidden state. A return to the trigger counts when trigger and forbidden state coincide. |
| `eventually`, `after … eventually` | Every maximal graph path from the root or trigger reaches a goal. Each non-goal needs at least one successor and every successor must come strictly earlier in the proof order. A terminal repeats forever. |

For liveness, `Progressing` requires each step to be a successful call or
a repetition of a terminal state with no candidates. A run stuck at a
nonterminal because all guards reject fails this premise. Safety and
precedence still hold for a trace that stops there.

## Trust boundary

The proof starts at the exported declarations, dispatch rows, graph and
selected properties. It trusts Soma's parser, machine and manifest selection,
mapping from names to numbers, and translation to Lean. The Rust execution
code is tested separately. The model assumes sequential calls, reliable
status storage, supplied guard frames and transaction outcomes. Nested
savepoints stay within one transaction. Other effects, task step commits,
backend failures, concurrent writers and histories from an older program
are outside this model. Regenerate the proof after source or policy changes.

The graph retains every guarded edge, so graph reachability can
overestimate what handlers can do. The proof does not establish handler
refinement, guard feasibility, floating-point semantics, scheduler fairness,
interior machines, data invariants, business laws, deadlock classification
or cross-machine properties. `soma verify --rules` remains a separate Dafny
check.

## Regression tests

```sh
lean -DwarningAsError=true compiler/lean/Temporal.lean
cargo test --manifest-path compiler/Cargo.toml --release --locked --test lean_replay -- --include-ignored
```

CI runs the Lean-dependent tests explicitly. They check the examples above,
wildcard order, a chain longer than 50 moves, and manifest targeting. They
also require rejection of changed edges, witnesses, guard thresholds, map
fields and undo records. Rust tests compare interpreter calls against every
source and destination on a small machine, exercise stale states, and check
the threshold and rollback scenarios against the Lean examples.
