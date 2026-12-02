# RFC 0014 — the law says a whole rule (draft, not released)

- Edition: any. Three words are added to a law (`initially`, `define`,
  `effect`); a program accepted today stays accepted.
- Status: a draft. Written before the code; each section says what is
  decided, and "Open" says what is not.

## Why

A formal rule is today a precondition (`requires`) or what always holds
(`always`). A law cannot say where an entity starts, what an action
CHANGES, or a fact made of other facts. So the rule that matters most in
the game of `site/try/nim/` — who wins — is a sentence; "the bot says it
takes n and removes n + 1" is found by a search, and two lies that agree
by a test only.

## 1. Three forms

```text
define over(g: Game): Bool = you_won(g) or bot_won(g)

initially g: left(g) == 21 and taken_by_you(g) == 0 and taken_by_bot(g) == 0
    and not bots_turn(g) and not over(g)

rule "NIM-08" "A move takes its matches from the table into the mover's hand"
    effect YourMove(g, n): left(g) == old(left(g)) - n
        and taken_by_you(g) == old(taken_by_you(g)) + n
        and taken_by_bot(g) == old(taken_by_bot(g))
```

- A line that starts with `and` or `or` continues the formal line above.
- **`define name(x: Entity): Bool = condition`**, or `: Int = sum`. A fact
  made of other facts. It has no `maps`: it is unfolded where it is read
  (`requires`, `always`, `effect`, `initially`, another `define`). It reads
  the states and the `define`s declared ABOVE it: no recursion, by
  construction, and a `define` that names itself or one below is refused.
- **`initially x: condition`**, outside any rule. What holds of an entity
  nothing has touched. Several lines join with `and`.
- **`effect Action(params): condition`**, under a rule. What holds when
  the action has happened. The condition may read `old(state(p))`: the
  state as it was when the action began. A rule holds at most one `effect`
  per action, and still one `requires` and one `always`.
- **`a == (condition)`**, `a` a Bool state: the two sides hold together.
  It is read as `(a and c) or (not a and not c)`; nothing else is added to
  the closed language (no product, no call, no quantifier).
- `old(…)` is read in an `effect` only, and of a state of a parameter of
  the action (case 5).

## 2. `initially` against the skeleton (`check`)

The `maps` of a skeleton are read on a memory where nothing is stored:
`slot.get(k)` finds nothing, so `slot.get(k) ?? d` gives `d`.
`get_status(k)` gives what the interpreter gives of a machine nothing has
moved: its initial state in edition 2026, `()` from edition 2027 on —
`check` and the model of `soma verify --rules` follow the edition of the
program (a test in each). `check` refuses a skeleton whose reading does
not satisfy a clause of `initially`, and shows both: ``initially g:
left(g) == 21` does not hold of an entity nothing has touched: the
skeleton starts `left` at 20 (`maps left(g) = heap.get(g) ?? 20`)``.

One reading is every entity only while a `maps` reads its key as the key
of a slot or of the machine. One that compares the key (`c == "house"`),
reads a slot whole, or calls a signal is NOT read: the clause is `not
judged` by `check` (a warning that names the `maps`), never passed.

`initially` speaks of an entity nothing has touched — not of those a
handler run at start has written.

`soma verify --rules` proves the same thing of its own model (the base:
`the memory before any call`), and adds `initially` itself as one more
obligation of the base.

## 3. The effect, derived (run time)

Nobody writes the control: like a guard, it is derived for every signal
that `realizes` the action.

- On entry, after the derived guards and the contract: each `old(s(p))`
  of the effects of the action is read through the `maps`.
- When the body ends by a way out that keeps its writes, each effect is
  judged. One that does not hold is a refusal of kind `law`: every write
  of the signal is undone, the caller sees what it sees of a guard.
- **The entities a signal names** are the arguments of its action whose
  parameter the law declares of an entity (`g: Game`). An `Int`, a
  `String`, an argument of the signal the action does not take, name
  nothing. A key is held state by state: a `Game` "a" and a `Holder` "a"
  are two entities, and naming the holder does not open the states of the
  game at that key.
- **The keys written.** The transaction of a signal knows the keys it
  wrote and the machines it moved (it can undo them). When a signal ends,
  for each key written in a slot a `maps` reads, and each machine moved,
  that is NOT an entity the arguments of its action name: every state of
  the law reads what it read before the signal, or the signal is refused
  (kind `law`). For a `silent` signal no entity is named: it leaves alone
  every state of the law, held and no longer only declared. The writes of
  a call inside that itself realizes an action belong to that call, which
  was judged.
- A refused effect names the rule and the clause — one control per clause
  joined by `and` — and shows each state it read, now and as it was:
  ``rule "NIM-08" (…): when it ends, `left(g) == old(left(g)) - n` must
  hold — left is 19, left was 21, the effect asks 18``. The rule is named
  once, then its clauses.
- The control of the keys written is on from the first `effect` in the
  laws of the program; a program whose law has none runs as before. It
  holds the keys of Map slots and the moves of machines (what the journal
  can undo by key). A `List` slot has no key: what a state reads of one is
  not held.
- What an effect does not say of a state is not constrained at run time.
  There is NO implicit frame: the proof on the law (§4) then answers `not
  stated` for a rule that reads that state. The author writes
  `taken_by_bot(g) == old(taken_by_bot(g))`.

### The cases

0. **One signal, one action.** An effect is judged when the signal ends,
   on what the WHOLE body did. A signal that realizes an action and calls
   a signal that realizes another is judged on both moves, and an honest
   body is refused. `check` warns: `take realizes YourMove, whose effect is
   judged when take ends, and calls bot_take, which realizes BotMove: the
   effect will be judged on both`. The remedy is a signal per action and
   an entry that realizes nothing. (The guards have the mirror of it,
   silently: a `requires` is judged where the signal is entered.)
1. **`return refusal(…)`** keeps the writes: the action happened, the
   effect is judged. A refusal that must leave no trace is a `require`.
2. **A `[task]` handler that realizes an action with an effect** is
   refused by `check`: its steps commit before it ends, there is no one
   "after".
3. **`emit` heard in the same process**: the effect of the caller is
   judged after the listeners ran. A listener that writes a state of the
   law is itself an action or `silent`, as E0138 already asks.
4. **A call inside**: `old()` is read at the entry of EACH invocation, and
   the effect judged at ITS exit. `take` calling `bot_take`: two readings.
5. **`old()` of another entity** than a parameter of the action: refused
   in the law. What an action does to an entity it does not name cannot be
   said in 6.0, and so is not proved either (§4 says where that bites).
6. **The same action twice in one handler** (the bot plays twice): each
   call keeps its own effect; it is the turn (`requires`) that stops the
   second. Nothing to add.
7. **A fresh entity**: `old(left(g))` before any write is what the `maps`
   give on an empty slot — what `initially` says, by §2.

Under `try`, a refused effect is a refused call: the callee's writes are
undone, the caller goes on and reads `.error`, as measured for a guard.

## 4. The proof on the law alone

`soma law --prove` reads no code. For each rule with an `always`:

- **base**: `initially` implies it;
- **step**, for each action: the rule before, every `requires` of the
  action and every `effect` of the action imply the rule after.

Verdict per rule: `proved on the law`, `not proved` (naming the action
whose step fails, or the base), `not stated` (the step of an action fails
and no effect of it says anything of a state the rule reads — named, with
the state; or the law has no `initially`). Exit 0 all proved, 1 one not
proved, 2 no Dafny, 3 none failed and one not stated.

The model: a state is a function of its entity, before and after; an
action's parameters are any values, two of them possibly the same entity.
The rules are one induction: each is proved with the others as hypothesis
"before", in the largest set that stands; a rule that falls leaves the
set and the rest is asked again (`it needs a rule that is itself not
proved`).

The step is about ONE entity: the one the action names. For any other
entity the proof leans on "the action leaves its states alone", which
case 5 cannot state in the law. It is printed with the verdict, and it is
`held at run time` by the control of the keys written (§3).

A proof by nothing is not a proof: an `initially` that cannot hold, an
action whose `requires` can never hold together (`never enabled`), and one
whose `effect`s cannot hold with them (`can never end`) are reported as
such instead of proving every rule. Each is a lemma `ensures false` the
solver is expected NOT to prove — so a time limit there counts as "can
hold". A `define` cannot turn in
a circle (§1), so the unfolding ends.

`/try` runs without a solver: the page shows a verdict computed when the
site was built, and says so.

The judge is the solver of RFC 0012 (Dafny). Without it: `not judged`,
exit 2.

## 5. What "proved on the law" is worth on the code

The claim: a rule proved on the law holds of every state the program
reaches, IF every write of a state of the law is made by a signal that
realizes an action (whose guards and effects are judged at each call) or
by a `silent` one (held). E0138 asks exactly that of the cells under a
skeleton. It does not ask it of a plain cell, nor of a cell that writes
the slot of another. So:

- `soma law --prove` prints, under each rule proved on the law, `on the
  code: held` — or `not held` and why: a state no `maps` reads, an action
  no signal realizes yet, a law that says no `effect`. Never `proven`.
  The statuses of the table of `soma law` are unchanged: it runs no
  solver, and a status that needs one does not belong in it. Under each
  rule with an `always`, when the law says an effect, a line `proof` sends
  to `soma law <file> --prove`;
- the last line names what is outside: a write made in a test cell or by
  a handler run at start, and what a state reads of a `List` slot;
- `soma verify --rules` remains the proof on the code itself, and says
  `proved`.

Reading and correspondence (the `maps`) stay with people; the last line
of the outputs keeps saying so.

## Diagnostics

Kinds, in `checker/codes.rs`: `law_initially` (error), `law_initially_unread`
(warning), `law_effect_task` (error), `law_effect_composed` (warning). The
errors of the law itself are those of `soma law`. At run time a refused
effect and a key written outside the action are errors of kind `law`.

- `initially` not satisfied by the `maps` (error, `check`).
- a `define` that reads itself or one declared below (error, the law).
- `old(…)` outside an `effect`, or of an entity that is no parameter
  (error, the law).
- two `effect`s of one action in one rule (error, the law).
- a `[task]` handler realizing an action with an effect (error, `check`).
- a signal with an effect calling a signal that realizes another action
  (warning, `check`).

## Migration

None is forced. A law without the three words is read as before. A law
that adds an `effect` to an action whose signal also plays another action
(case 0) sees honest calls refused: the warning says so before any run.

## Open

- A frame for the entities an action does not name (case 5): needs a
  quantifier the law does not have.
- Whether `check` should refuse, under a law with effects, a plain cell
  that writes a slot read by a `maps`. To be measured on the corpus.
- Effects over sums of several entities.
- `soma verify --rules` does not take the effects as hypotheses: it proves
  the code from the bodies, as before. The two proofs are apart.
- `return refusal(…)` after a write (case 1) has no test of its own yet.
