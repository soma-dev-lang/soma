# RFC 0013 — a slot held from a journal, with its definition (draft, not released)

- Edition: any release for the declaration and what is judged at run time;
  the frame obligation is a warning, an error in the edition 2028.
- Diagnostic codes added: one (the frame obligation), one warning (the cost
  of a `maps` that walks a journal)
- Status: a proposal. Nothing is implemented. The decisions left to the
  owner are listed at the end.

## Problem

A law reads states. The honest way to store what happened is a journal of
facts (`executions: List<Execution>`), and the state is a fold of it:

```soma
maps position(l) = sum(executions |> filter(x => x.line == l && !x.sale) |> map(x => x.q))
               - sum(executions |> filter(x => x.line == l && x.sale) |> map(x => x.q))
```

Two field projects wrote their skeleton this way, and met the same three
things.

**The cost.** A derived guard reads the state before each call, and the
body reads it again. On the trading automaton, with a memory made of
journals only: 100 events 1.2 s, 200 events 5.8 s, 800 events about 235 s —
cubic. One state (`arrivee_due`, a journal filtered by another) was 64 % of
it. A memo of the `maps` during one call would gain a factor of 2 at most:
the state is read twice in its guard, and each read walks both journals.

**The slot kept by hand.** The team rewrote the skeleton: 27 slots that
each body keeps in step with its journal (800 events: 0.41 s). Nothing in
the language says that `positions` is "what `executions` gives": comments
`HELD`, a query `coherence` written by hand in each cell, run by the tests
only. A body that forgets the write is seen by no guard, no monitor and no
trace of `soma refute`. `held … from … by …` (3.6) does not fit: its holder
rebuilds the slot whole, which is the cost again, and a holder that is not
an action of the law opens a question for the owner per state.

**The invariant true by definition.** With journals only,
`always l: position(l) == bought(l) - sold(l)` compares two folds of the
same journal: no body can make it false, every tool is green, and the rule
guards nothing. Found by hand six times on that project. (`soma check` now
names the invariants whose two sides read the same slots — a sign, not a
judgment.)

## Change

A slot may carry its definition from the journals of its cell:

```soma
memory {
    executions: List<Execution> [persistent]
    positions:  Map<Line, Int>  [persistent]

    held positions(l) = sum(executions |> filter(x => x.line == l && !x.sale) |> map(x => x.q))
                      - sum(executions |> filter(x => x.line == l && x.sale) |> map(x => x.q))
}

maps position(l) = positions.get(l) ?? 0
```

The definition is the meaning; the slot is what the program reads. The
bodies still write the slot (`positions.set(l, …)`), in the same call as
the journal. From the declaration Soma derives four things.

1. **The frame obligation.** A signal that has a source of the definition
   in its `writes` has the held slot in its `writes` too. `soma check` says
   which signal lacks it; the brief of the signal says
   `held  positions follows executions: write both`. This is the part that
   a body cannot forget without the skeleton saying so.

2. **The coherence, judged at run time where it costs nothing to the
   product.** After each entry call played by `soma test` and at each step
   of a trace of `soma refute` and of `soma attack`, for each key the call
   wrote in the held slot or reached in its sources, the slot is compared
   with its definition. A difference is a failure that names the slot, the
   key, both values and the call: `positions("l1") is 300, its definition
   gives 500 after Carnet.executer(…)`. It is a monitor like the monitors of
   the law, so a kept trace is a replayable fact of it. `soma run` and
   `soma serve` do not evaluate the definition: the cost stays linear.

3. **The cost said.** `soma check` warns of a `maps`, or of a query a `maps`
   calls, that walks a `List` slot (`filter`, `sum`, `any`, `len` of a
   filter…): `the state `position` walks the journal `executions` at each
   guarded call — hold it: `held positions(l) = …``. A warning only: a
   small bounded journal is a fair choice.

4. **The tautology gone.** A rule that compares a held slot with another
   compares two things written apart; the sign of `soma check` (two sides
   reading the same slots) no longer fires, and the rule can be refuted by
   a body that writes one and not the other.

`held … from … by …` stays as it is, for a slot one signal rebuilds whole.

### What is not in this RFC

Soma does not maintain the slot itself. A compiler that derives the
increment from the fold (`sum`, `count`, `last`, `min` over a filter on the
key) would remove the hand-written write altogether; it is the natural
second step, and it needs the first to be judged against: the run-time
coherence of point 2 is its oracle. It is left out because the folds of
the field project are not all of those shapes (`arrivee_due` is the oldest
expected date not yet entered: a journal filtered by another).

`soma prove` gains from it without a change: a held slot is a field, and
the obligation "the slot equals its definition" is one more `ensures` per
writing signal — but the prototype does not read lists yet (RFC 0012).

## Migration

None is forced. A program with slots kept by hand adds the `held` lines; the
obligation then shows the signals that lack a write, and the tests and the
kept traces judge the bodies. `soma fix` rewrites nothing.

## Measured effect

To be measured on the two copies the field project kept: the skeleton of
journals only (800 events: about 235 s) and the one with 27 slots kept by
hand (0.41 s).

- the 27 slots declared `held` with their definition: how many signals the
  obligation names, how many differences the 404 kept traces and the 4,404
  assertions show;
- the cost of the coherence in `soma test` (the definition is evaluated per
  key written, per entry call);
- the hand-written `coherence` queries removed, in lines.

## Alternatives considered

- **Do nothing.** The slots kept by hand exist already, unguarded; the two
  projects found the forgotten write by review.
- **A memo of the `maps`.** Measured by reasoning on the slow copy: a factor
  of 2 at most, the cost stays cubic.
- **The compiler maintains the slot at once.** The right end, but it decides
  which folds are a language feature, and it has no oracle without point 2.
- **A `coherence` query Soma runs at each step** (the proposal of the field
  project, 1c). The same judgment, but written by hand per cell and able to
  be wrong or partial; the definition beside the slot is its source.

## Decisions left to the owner

1. The word: `held name(key) = …` (as above, beside `held … from … by …`),
   or a new one (`derived`).
2. The obligation of the frame: a warning until 2028 (as proposed), or an
   error at once for a slot newly declared.
3. Whether `soma serve` may check the coherence on a sample of calls
   (`[verify] held = "sample"`), or never.
4. Whether the second step (Soma maintains the slot) is wanted, and for
   which folds.
