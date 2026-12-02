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
  counted as proven. A signal that is not translated and may change a state
  still owes its obligations: each is listed as `unknown` (`? Cell.signal
  keeps "RULE": unknown — not translated: …`), rule by rule. A signal whose
  frame writes, moves and emits nothing, and calls only signals of that
  kind, changes nothing whatever its body says: it owes no proof, and that
  is said apart — an absence of obligation is not an obligation left
  unjudged.
- Three verdicts and four ways out. `proved`; `not proved` (the solver did
  not find the proof — which is not a refutation: `soma attack` looks for
  the trace); `unknown`. Exit 0: every obligation proved and none unknown.
  Exit 1: one is not proved. Exit 2: `not judged`, no Dafny installed (the
  obligations are written). Exit 3: none failed and some are unknown, or a
  rule could not be stated — `NOT PROVEN as a whole`. The summary and
  `--json` (`counts`, `proven`) keep the numbers apart: obligations,
  proved, not proved, unknown, rules not stated, signals that owe none.

- Three commands, three contracts. `soma verify` fails on what it refutes
  (✗) and lets pass, with a ⚠, what is only checked when the program runs.
  `soma verify --strict` fails on every ⚠ too. `soma verify --rules` is
  this proof, with the four ways out above. None of them turns "not
  judged" or "unknown" into a success.

## The model

One Dafny class holds the slots (`Map` → `map`) and the status of each
state machine. A state of the law is a function of the FIELDS it reads,
passed as arguments — so a signal that leaves a field alone leaves alone,
syntactically, every state that reads only that field: no frame to prove,
and the demonstration needs no hint. A `require` of a body and a move the
machine forbids put every field back and return: a refusal writes nothing.

A rule is `forall p: …` over the states; a write changes one key. The
solver does not, by itself, apply the rule of before to the states of after
(nothing in the goal names the state of before at the other keys), and an
obligation that holds was left `not proved` — the bot's move of the game of
`site/try/nim/` under "the table never holds a negative number of matches",
with its bound `n <= left(g)` derived from the law and in the `requires`.
So when an obligation fails, the model is written a second time with, after
each write `slot[k] := v` and for each state of the law that reads the
slot, the frame fact `forall x :: x != k ==> state(after, x) ==
state(before, x)`. These are `assert`s: Dafny proves each one, none is
assumed, and no hypothesis is added to any obligation. The second answer
is kept only if every frame fact is proved and it proves more; the summary
then says so (`--json`: `frame_facts`).

## Measured

- Demonstration project (`soma init --law`): 3 obligations of 3 proved
  with no hint, in about a second; with the `require` that keeps the rule
  removed from the body, the obligation of that signal is not proved, and
  `soma attack` gives the trace.
- The game of `site/try/nim/` (7 rules, 2 with an `always`, 4 signals):
  the bot's move keeps both rules, proved with the frame facts; `take` and
  `quick` are unknown (a call of a signal that writes is not translated);
  the strategy owes nothing. A bot that removes one match more than it
  takes: both obligations not proved.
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
