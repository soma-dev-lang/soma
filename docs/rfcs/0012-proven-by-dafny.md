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
is kept only if it loses nothing and proves more; the summary then says so
(`--json`: `frame_facts`). When the same slot is written at two keys, the
value the state read at the key written is named too — a definition.

### A signal that calls a signal that writes

Measured on the interpreter first: a call is refused where the contract or
the derived guards of the callee do not hold, a refusal inside the callee
puts back what the callee wrote (slots and machine), outside a `try` it
stops the caller, which puts back what it wrote, and under `try` the
caller goes on and reads `.error`.

- Each method returns `refused` and has one more `ensures`: `refused ==>
  nothing is written`. It is proved, like the rules.
- A call is read in four places: `let x = f(…)`, `let x = try { f(…) }`,
  `return f(…)` and `f(…)` alone. Inside a larger expression its place
  among the reads would matter: not translated, so unknown.
- At the call, the caller must PROVE that the rules hold (the callee's
  `requires`); it tests the callee's contract and guards, which refuse.
  Of what the callee did, it knows what the callee's obligations say — the
  rules hold, and nothing was written if it refused — and nothing else.
- A caller leans on the obligations of its callee: if one of them is not
  proved, no obligation of the caller is (`it calls X, which is not proved
  to keep the rules`), and so on up. If the callee is not translated, the
  caller is not either: unknown.
- Any error of Dafny inside a method that is not the `ensures` of a rule —
  the rules not proved at a call, a frame fact, a hint, a time limit —
  fails every obligation of that signal: after such an error the solver
  goes on with what it did not prove.
- A signal that is not translated and whose frame lets it change nothing
  (a strategy) is given EVERY value of its type where it is called: what
  is proved is proved whatever it returns. The summary names it; `--json`
  gives, per obligation, `calls` and `any_value_of`.
- No `assume` is written anywhere in the model.

### The memory invariants

`invariant heap >= 0 && heap <= 21` in a `memory` block holds of every
value the slot stores, and is checked at each write. `soma verify` bounds
each value by itself (intervals): it cannot prove one that holds because
of a derived guard (`n <= left(g)`) or of a rule of the law (a hand never
holds more than 21 because table and hands make 21). Here each invariant
over ONE slot that is a Map of Ints, made of comparisons and sums, is one
more thing every signal keeps: a `requires` and an `ensures` beside the
rules, proved with them, under the same verdicts. Another form is named
(`not stated here`) and left to the check at each write; it does not
change the way out. Asked for one rule (`soma prove app.cell "ID"`), the
statement is that rule alone. The two engines stay apart: `soma verify
--strict` keeps its ⚠ and its verdict, and points here.

The solver judges the `ensures` of a method in order and, past one it did
not prove, goes on as if it held. An obligation of the same signal stated
after a failed one is therefore `not proved — not judged apart`, never ✓.

### Never enabled

A signal whose derived guards, contract and rules cannot hold together is
entered by no call, and every obligation about it holds of nothing. For
each translated signal a lemma states exactly that, and the solver is
expected not to prove it. Where it does, the obligations of the signal
are `not proved — never enabled`, and its callers fall with it.

### The base

"Every signal keeps the rule" proves it of every state the program reaches
only if it holds where the program starts. One obligation per rule and per
invariant is stated of `the memory before any call`: nothing stored, every
machine in its initial state — what the defaults of the `maps` give.

## Measured

- Demonstration project (`soma init --law`): 3 obligations of 3 proved
  with no hint, in about a second; with the `require` that keeps the rule
  removed from the body, the obligation of that signal is not proved, and
  `soma attack` gives the trace.
- The game of `site/try/nim/` (7 rules, 2 with an `always`, 4 signals):
  20 obligations of 20 proved (2 rules and 3 memory invariants, for the
  start and 3 signals), with the frame facts when one rule is asked alone — the bot's move, `take`
  which calls it under a `try`, `quick` which calls `take`; the strategy
  owes nothing and is given every value. A bot that removes one match more
  than it takes: its 2 obligations not proved, and the 4 of its callers
  with them. A move given one match back before the bot answers (found
  until now by `soma attack` only): not proved, at the call. A bot whose
  body is not translated (`max`): 6 unknown.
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
