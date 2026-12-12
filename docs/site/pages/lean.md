---
title: Do not take Soma's word for it: replay the proof in Lean 4
full_title: Do not take Soma's word for it — soma verify --lean writes a proof of a program's state machines that Lean 4 checks, with nothing of Soma left to trust but the translation
description: soma verify app.cell --lean=Proof.lean writes one self-contained Lean 4 file for a program's state machines: dispatch order, reachability, temporal clauses, guards, and safety for each instance across interleaved calls and rollback. Lean's kernel checks it; anyone replays it with one command and no Soma. What it proves, a certificate that was altered and refused, what it costs, and what it leaves out.
type: Article
h1: no
---

# Do not take Soma's word for it: replay the proof in Lean 4

<style>
.page.single main{max-width:900px;margin:0 auto}
.fr-k{font:600 .78rem var(--mono);letter-spacing:.08em;color:var(--accent);margin:1.4rem 0 .3rem}
.fr h1{font-size:clamp(2rem,4.6vw,3rem);line-height:1.08;letter-spacing:-.03em;margin:0 0 1rem;text-wrap:balance}
.fr .lede{font-size:1.2rem;color:var(--fg);max-width:42rem}
.fr .by{color:var(--muted);font-size:.95rem}
.nums{display:grid;grid-template-columns:repeat(3,1fr);gap:1rem;margin:1.8rem 0}
.nums div{border:1px solid var(--line);border-radius:10px;padding:.9rem 1rem;background:var(--panel)}
.nums b{display:block;font:700 1.7rem var(--mono);letter-spacing:-.02em;color:var(--accent)}
.nums span{font-size:.88rem;color:var(--muted)}
main h2{font-size:1.6rem;letter-spacing:-.02em;margin:3.2rem 0 .8rem;padding-top:2rem;border-top:1px solid var(--line)}
@media (max-width:700px){.nums{grid-template-columns:1fr}}
</style>
<div class="fr">
<p class="fr-k">PROOF · 12 DECEMBER 2026 · SOMA 6.1.0 · LEAN 4.34.1</p>
<h1>“Soma says the payment cannot skip the sign-off.” Who checks Soma?</h1>
<p class="lede">Until now the answer was: nobody. A ✓ printed by <code>soma verify</code> was the word of the tool that wrote it. <code>soma verify --lean</code> writes the same claims as one Lean 4 file, and Lean's kernel checks them. You can hand that file to someone who has never installed Soma.</p>
<p class="by">New in Soma 6.1.0. It needs Lean 4 on the machine (<a href="https://lean-lang.org/install/">elan</a> installs it; the version it was tested with is 4.34.1), found on the path or named by <code>SOMA_LEAN</code>. Ordinary <code>soma verify</code> is unchanged and needs no Lean.</p>
</div>

<div class="nums">
<div><b>425</b><span>programs of the repository replayed in Lean: 468 state machines, 93 temporal clauses</span></div>
<div><b>0</b><span>disagreement between Soma's verifier and Lean's kernel on them</span></div>
<div><b>830</b><span>guards evaluated by the interpreter and by the Lean model: the same answer each time</span></div>
</div>

## One command, one file

The program is the treasury example of the repository: an LLM proposes payments, and the lifecycle of a payment decides what it can do. A small payment is authorized directly; a large one waits for a person.

```text
state flow {
    initial: proposed
    proposed -> authorized { guard { amount <= 500 } }
    proposed -> pending_signoff   // large payment: needs a human
    pending_signoff -> signed_off
    signed_off -> authorized
    authorized -> paid
    proposed -> rejected
    pending_signoff -> rejected
}
```

Its `soma.toml` states the rule that matters, with its premise:

```toml
[verify.before.paid]
requires = ["signed_off"]
assuming = "amount > 500"
```

```text
$ soma verify treasury/app.cell --lean=Treasury.lean
  …
  ✓ requires('paid' only after one of [signed_off]), assuming amount > 500 — every path to 'paid' passes through one of [signed_off] — assuming `amount > 500`: the edge(s) whose guard cannot hold then are left out (proposed -> authorized)
Temporal: 2 passed, 0 failed
Lean checked dispatch and reachability for 1 machine(s) and 1 temporal clause(s)
  Guards modeled: 1. External guards: 0
  Replay: lean Treasury.lean
VERIFY OK
```

Soma runs its own checks first, then writes the file only after Lean has accepted it. `Treasury.lean` is 1,026 lines: 948 of theory, the same for every program, and 78 generated for this one. It uses Lean's built-in library alone: no Mathlib, no Lake project, nothing to download. The replay is one command, and it does not call Soma:

```text
$ lean Treasury.lean
Machine1.reachable (s : Nat) : Reach Machine1.graph 3 s ↔ s < List.length Machine1.graph
```

## What Lean has checked

The generated part starts with the machine as three independent readings, and Lean proves they agree:

```text
-- 0 = authorized   1 = paid   2 = pending_signoff   3 = proposed   4 = rejected   5 = signed_off
def graph : Graph := [[1], [], [4, 5], [0, 2, 4], [], [0]]
def declarations : List Rule := [⟨some 3, 0, []⟩, ⟨some 3, 2, []⟩, ⟨some 2, 5, []⟩, ⟨some 5, 0, []⟩, ⟨some 0, 1, []⟩, ⟨some 3, 4, []⟩, ⟨some 2, 4, []⟩]
def dispatch : Dispatch := [[(1, 4)], [], [(5, 2), (4, 6)], [(0, 0), (2, 1), (4, 5)], [], [(0, 3)]]
theorem correspondence : Agreement graph declarations dispatch := …
```

`declarations` is what the parser read. `dispatch` is what the interpreter consults when a handler calls `transition`, in the order it consults it: the exporter calls the interpreter's own iterator. `graph` is what the model checker explores. From there:

| What | The theorem |
|---|---|
| Every successful sequence of moves follows edges of the graph | `runtimePaths` |
| Every state is reachable, and nothing leaves the table | `reachable` |
| A move the guard let through had `amount <= 500` true in the scope of that call | `guard0` |
| No trace reaches `paid` without `signed_off` when the premise holds on the guarded move | `conditional1_1` |
| The same, for the stored status of any payment id, after any number of batches of calls, with other ids interleaved, with failed calls and rolled-back `try` blocks | `committedConditional1_1` |
| If a payment is `paid` and never went through `signed_off`, there is a committed call that took the guarded edge outside the premise | `bypass1_1` |

The last three are not about the graph. They are about what is stored: Lean proves that undoing a failed block restores every status, absence included, that erasing failed nested blocks gives the same store as running them and rolling them back, and that each id's status is the result of its own committed calls alone.

## A theorem of your own

The file is a Lean file: you can go on. One theorem appended to it says what the business wants to hear, with no premise left on the amount a caller supplies:

```text
/-- Without sign-off, the same id must have a committed authorization for
    an integer amount at most 500. No hypothesis on the supplied amount. -/
theorem unsignedPaymentLimit (batches : List Batch) (id : Key)
    (paid : machine.status batches id = 1)
    (unsigned : machine.visited [5] (machine.history batches id) = false) :
    ∃ (s : Nat) (c : Call) (amount : Int), c.frame.id = id ∧ machine.Took (machine.history batches id) s c 0 ∧
      scope s c.target c.frame (utf8 "amount") = .num amount ∧ amount ≤ 500 := by
  …
```

```text
$ cat Treasury.lean compiler/lean/examples/Treasury.lean.inc | lean --stdin
'unsignedPaymentLimit' depends on axioms: [propext, Quot.sound]
'Soma.Machine.rollback' depends on axioms: [propext, Quot.sound]
'Machine1.committedConditional1_1' depends on axioms: [propext, Quot.sound]
```

Two axioms, both of Lean's own foundations. No `sorry`, no `native_decide`, no axiom of Soma's.

## A certificate that lies is refused

The file was edited by hand three times, as a compiler with a bug, or a person with an interest, might have written it.

The guard's threshold raised from 500 to 5000, the rule left as it was:

```text
T1.lean:1006:4: error: omega could not prove the goal:
a possible counterexample may satisfy the constraints
  501 ≤ a ≤ 5000
```

The edge `proposed -> authorized` removed from the graph the model checker reads, and kept in what the interpreter runs:

```text
T2.lean:968:49: error: Tactic `decide` proved that the proposition
  aligned graph declarations dispatch = true
is false
```

The rule claimed without its premise:

```text
T3.lean:1010:8: error: Tactic `decide` proved that the proposition
  closed (remaining dispatch []) 3 [5] [4, 2, 3] = true
is false
```

The repository's tests do the same on changed edges, witnesses, guard thresholds, map fields and undo records, and require each to be rejected.

## Looking for a disagreement

A second prover is worth what it finds, so it was pointed at Soma itself.

- **Every program of the repository with a state machine.** 425 programs pass both `soma verify` and the Lean replay: 468 machines, 93 temporal clauses, 18 guards modeled. Lean rejected no claim that Soma's verifier had accepted.
- **Guards, interpreter against model.** 830 guard expressions — 767 generated at random, 63 written to hurt: integers past 64 bits, remainders of negative numbers, string order, maps compared whatever their insertion order, `??`, `if`, the absent value — were run by `soma run` and evaluated by the Lean model on the same values. Same verdict each time, down to the difference between false, an error, and a value that is not a Bool.
- **Rollback.** Seven ways a call fails after a transition (nested `try`, a loop, a handler called by another, an invariant refused) all left the instance where it started, as the model assumes.

No bug was found. That is a measurement, not a proof of absence: the interpreter is tested against the model, not derived from it.

## What it costs

Measured on one laptop, machine idle.

| Program | `soma verify` | `soma verify --lean` |
|---|---|---|
| treasury | 0.007 s | 0.86 s |
| rebalancer, 15 temporal clauses | 0.016 s | 0.94 s |
| a chain of 100 states | 0.004 s | 3.3 s |
| a chain of 400 states | 0.005 s | 40 s |
| a complete graph of 40 states, 1,560 edges | 0.010 s | 8.7 s |

Lean rechecks the 948 lines of theory on every run: 0.77 s of the floor is that. Past it, the time grows roughly with the square of the number of states. It is a gate for a release, an audit or continuous integration; the edit loop stays on `soma verify`.

## What it does not prove

- **The translation is trusted.** The proof starts at the exported declarations, dispatch rows, graph and clauses. Soma's parser, the choice of machines and clauses, and the export to Lean are outside it. The Rust that executes a transition is tested against the model, not proven equal to it.
- **Handlers are not in it.** A guard is proven to have passed; whether every caller can pass it, what a handler computes, and what it writes elsewhere are not Lean's business here.
- **The graph keeps every guarded edge**, so reachability can say more than handlers can do. A guard the model does not cover (division, an interpolated string, a storage method) stays possible and is listed in the report; if a proof would need to remove it, the replay fails.
- **One machine, sequential calls, reliable storage.** Rules between two machines, data invariants, the rules of a [law](/guide/law), concurrent writers, a backend that fails, and data written by an older program are outside the model. `soma verify --rules` remains a separate check, by Dafny.
- **Progress is assumed, not proven.** `eventually` holds for runs whose calls keep succeeding until a terminal state; an instance stuck because every guard refuses is not excluded.

What is proven and what is only checked, for the whole toolchain: [guarantees](/guide/guarantees).

## How it was measured

- Soma 6.1.0; Lean 4.34.1, the version pinned in `lean-toolchain` at the root of the repository. The outputs above are copied from the commands; long lines are cut with `…`, and the path of the working folder is removed.
- The 425 programs are every `.cell` file of the repository that declares a top-level state machine and passes `soma verify`, less 24 that the replay refuses on purpose: 20 whose shared `soma.toml` states clauses for another cell, 4 without a top-level machine.
- The guards were generated by a script that is not in the repository; each was run in a fresh folder by `soma run`, exported by `soma verify --lean`, and evaluated in Lean with `#eval` on the same values. Some 160 more did not parse or were refused by `soma check` before either side ran, and are not counted.
- The three altered certificates were made with `sed` on the file above.
- The details of the model, theorem by theorem: [compiler/lean/README.md](https://github.com/soma-dev-lang/soma/blob/main/compiler/lean/README.md).
