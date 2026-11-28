# RFC 0008 — a module is a law

- Edition: the checks that would refuse a program accepted before are
  warnings in editions 2026 and 2027 and errors in edition 2028; a project
  that writes one `uses` or one `of` has chosen the modules and gets every
  check of this RFC, whatever its edition
- Diagnostic codes added: `law_owned_twice`, `law_uses_unknown`,
  `law_uses_cycle`, `law_not_visible`, `law_foreign_action`,
  `module_missing`, `module_unknown`, `module_maps_outside`,
  `module_maps_reads`, `module_foreign_debt`, `module_link` (errors);
  the measures are reported under the warning `law_warning`

Drawn from the specification written on the field project (a billing system
under 14 laws, 419 rules, 25 cells, 252 signals) after two opinions asked by
its owner, a mathematician's and a computer scientist's. The owner asked for
its implementation; the choices the specification left open are taken as it
proposed them and listed at the end.

## Problem

A program under a law that is too large for one reader has to be written and
verified by pieces, and what is established on a piece has to hold of the
whole. Today the pieces are decided by the skeleton: `soma law --graph` draws
the dependencies between laws from the calls of the signals, a law that
speaks of an account redeclares `entity Account`, two laws may declare the
same state with two sentences, and a signal of one cell may owe rules of two
laws. Nothing says, before any skeleton, what a law may lean on.

## Change

**A module is a law.** There is no word `module`. A program with no `uses`
and no `of` is one implicit module and nothing changes for it.

### In the law

    law Invoice
    uses Account

    export entity Invoice "An invoice of an account."
    export state  committed(Invoice): Bool "The invoice is committed."
    state  draft(Invoice): Bool "…"

- `uses Name` — one line per law used, after `law`. It names a law of the
  project by the name it declares.
- `export` — a prefix of `entity`, `state`, `term`. Never of `action` or
  `rule`: an action is realized by its module alone.
- A law names, of another law, only the exported symbols of a law it uses
  DIRECTLY (no transitivity). They are visible without being redeclared.
- A symbol is declared once. A second declaration is `law_owned_twice`: an
  error when the two differ; when they are identical, a warning in editions
  2026 and 2027 and an error in 2028.
- `uses` has no cycle (`law_uses_cycle` names the whole cycle).
- A rule (`about`, condition, action), a state (its entity), an action (a
  parameter) that names a symbol of a law not used directly, or a symbol not
  exported: `law_not_visible`. A `requires` on the action of another law:
  `law_foreign_action`.
- A law used whose symbols nothing names: a warning (a law may be used by
  its sentences only). A law past the reading budget (`[modules] rules = 50`
  in soma.toml): a warning.
- `law.lock` holds the text of a law, so it holds its `uses` and `export`:
  adding one is a change of the law, reviewed by its owner.

The **support** of a rule is the set of laws that own the symbols it names,
with its own. A rule that touches several modules lives in a law that uses
all the others of its support: a guard that reads a neighbour's state lives
in the law of the ACTION; an invariant over two laws lives in the one that
uses the other, or in a third that uses both.

### In the skeleton

    skeleton Invoices of Invoice { … }

- A cell realizes ONE law: its memory, machines and signals belong to that
  module. Once one cell says `of`, a skeleton that does not is
  `module_missing`.
- `module_maps_outside`: the `maps` of a state stands in a cell of another
  module than the law that owns the state.
- `module_maps_reads`: a `maps` reads, outside its cell, something else than
  a query of a cell of its module or of a module its law uses. A QUERY is a
  signal whose frame writes nothing, emits nothing, moves nothing, and calls
  queries only.
- The closure by effects follows a `maps` through the queries it calls,
  transitively, to the writers of the slots read: each says `realizes` or
  `silent` (a defect of 4.1: the closure stopped at the cell of the `maps`).
  A warning in editions 2026 and 2027, `law_unbound_effect` in 2028.
- `module_foreign_debt`: a signal `realizes` an action, a term or a rule of
  another law than its cell's.
- `module_link`: a signal calls a signal of a module its law does not use,
  or hears an event emitted by a module its law does not use. So calls go
  down and events go up, and the skeleton cannot close a cycle the law
  forbids.
- The frontier of a module is computed: its signals called from another
  module, its events heard by another. `skeleton.lock` holds the frames, so
  it holds the frontier; `--amend` says whether the frontier changed and
  names the modules that use it.

### What is measured and not refused

Counted on the last line of `soma check`, zeros included: re-entrant flows
(a path of calls and heard events that leaves a module and comes back),
fallible listeners (a listener of another module's event that reaches a
guarded signal: it can make its emitter fail), copies between modules (a
`held` whose source is in another module), rules in sentences whose support
is a lower bound. The engine does not change.

## The theorem, as the documentation states it

Hypotheses checked on the text: ownership, encapsulation, links allowed by
an acyclic `uses`, closure by effects through queries, debts in their module.
Then, if every module passes: no call that realizes an action is accepted in
a state where one of its `requires` is false, states of other modules
included; every body stays in its frame; "no forgotten path" judged per
module holds of the whole; the debts of the whole are the disjoint union of
the modules'. CONDITIONAL on zero re-entrant flow (and zero fallible
listener above): an invariant of a module holds where a third party reads
it; a module is replaced by another of the same frontier without verifying
anyone else. NOT COVERED: the truth of a rule in a sentence, the equality of
a copy and its original, the termination of a cascade of events.

## Not in this RFC

Changing when listeners run; `export` on a signal; a third lock; `assumes`;
nested modules; `soma verify --module` with neighbours replaced by their
frontier.

## Choices taken as proposed

1. `uses` makes the exported symbols visible with no redeclaration.
2. One cell, one law (the author of the compiler preferred the grain of the
   signal; memory is private per cell, and encapsulation is stated there).
3. `uses` is not transitive.
4. A link outside the law is an error once a project has chosen the modules.
5. The default budget is 50 rules per law; it is not calibrated.
6. The regime of events is measured only.

## Where the implementation departs from the specification, and why

- **A rule about a term of another law.** The specification refuses a
  signal that `realizes` something of another law, and concludes that the
  matrix of debts is block-diagonal. That does not follow: a rule of
  Payment `about Commit`, a term Invoice exports, was owed by every signal
  of Invoice that realizes `Commit`. So, in a project of modules, a signal
  owes the rules of its own law only: such a rule is owed by the cells of
  Payment. On the field project this shows at once: `Paiements.reparer`
  realizes a term of another law (refused), and the two rules it was the
  only one to serve are then served by nothing (E0129) until the debt
  moves.
- **A second declaration that differs.** The specification makes it an
  error in every edition. A program that ran is refused only by a new
  edition: it is a warning in 2026 and 2027, like the identical one, and
  an error in 2028 or once the project says `uses`.
- **Editions.** The specification says "edition 4" and "edition 5"; the
  editions of the language are years. The refusals land in a new edition,
  2028; `soma init` still writes 2027.
- **"Under no law".** Kept for a project that has not chosen the modules;
  `with no debt` in one that has. The JSON key is unchanged.
- **The budget** is `[modules] rules` and `reading_tokens` in soma.toml
  (English, like every other key).
- **A fallible listener** includes the listener that is itself guarded; the
  prototype counted only those it reaches (8 on the field project, 9 here).
- **A plain `cell`** (no skeleton) has no module: its calls are not judged.
- **`soma next`** answers `laws` (exit 3, for the owner) on a defect of the
  laws.

## Alternatives considered

A `modules.toml` beside the program (the prototype of the field project):
the declaration lives outside the law, so the law's lock does not hold it.
A word `module` grouping laws: one more level, with nothing it adds to a law
that uses others.
