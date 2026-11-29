# RFC 0012 — what the law says always holds, proven (draft, not released)

- Edition: any release. One command (`soma prove`, asked in a role as
  `soma verify --rules`); nothing refuses more.
- Status: a prototype. It proves the demonstration project; on the field
  project it states nothing yet (see "Measured").

## Why

A rule `always x: …` was checked at each write and searched by `soma
attack` up to a depth. Neither says "for every sequence of calls". On the
field project the judge of the other rules was a reviewer, and the review
did not converge. A proof checked by a machine is a judge that does not
give an opinion.

## The division of the work — the best of two worlds

Verification-aware languages (Dafny) prove, and leave the statement to
whoever writes the code: a study of an LLM pipeline found 99 % of programs
accepted by the verifier and 2 % whose proof was bound to the
specification. Soma has what they lack — a law its owner writes and locks.

- The STATEMENT is derived by Soma, from the locked law and the frozen
  skeleton: one obligation per signal that writes and per rule with an
  `always`. "Called where its derived guards and its contract hold, on a
  state where the rule holds, the signal leaves a state where it holds." An
  agent cannot weaken it: it is regenerated at each run.
- The PROOF is Dafny's (an SMT solver). An agent adds hints only, in
  `proofs/<Cell>.<signal>.hint` — Dafny statements placed before each way
  out of the body.
- What the translation does not read is NAMED with its reason and never
  counted as proven. Without Dafny installed the obligations are written
  and the answer is `not judged` (exit 2).

## The model

One Dafny class holds the slots (`Map` → `map`) and the status of each
state machine. A state of the law is a function of the FIELDS it reads,
passed as arguments — so a signal that leaves a field alone leaves alone,
syntactically, every state that reads only that field: no frame to prove,
and the demonstration needs no hint. A `require` of a body and a move the
machine forbids put every field back and return: a refusal writes nothing.

## Measured

- Demonstration project (`soma init --law`): 3 obligations of 3 proved
  with no hint, in about a second; with the `require` that keeps the rule
  removed from the body, the obligation of that signal is not proved, and
  `soma attack` gives the trace.
- Field project, reduced base (197 rules, 20 invariants, 56 signals, a
  skeleton frozen, flesh in progress): 0 invariant stated. Its states are
  queries over journals of facts — `List` slots, `filter`/`len`/`sum`,
  pipes, a record read through `get(k)` — and the prototype reads none of
  those. This is the work that remains, and it is where hints (inductive
  lemmas over lists) will be needed.

## Not decided

- Dafny or Lean: on one rule, Dafny needed 1 line of proof where Lean
  needed 14; both proved it. Dafny needs .NET and Z3. The obligations
  should stay expressible in either.
- The model is not the program: the translation must be tested against
  the interpreter on the same traces (not done).
- `old()` in the law, to state the consequence of an act.
