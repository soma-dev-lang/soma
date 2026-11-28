# RFC 0007 — a signal realizes one rule; a mock checks what it is called with

- Edition: any release (nothing that ran is refused)
- Diagnostic codes added: none

Two requests of the field project (a billing system under 14 laws, five test
benches), both about a judgment the tools could not make.

## Problem 1 — a term is wider than what a signal does

`realizes Change` makes the signal owe EVERY rule about `Change`. A term of a
law is written for people; it often covers rules that concern one kind of
change only. The field project asked for 63 exemptions on five benches, almost
all of this kind: `exempt "D-2" "this signal does not change a price"`. An
exemption is a judgment on one signal and one rule; written sixty times with
the same words it is noise, and `soma check` already says so.

The other remedy — splitting the term — changes the law, which is the
owner's, and is asked as a question (`broad-term`).

## Change 1

    signal annotate(o: Order, note: String) -> Int
        realizes "D-1"

`realizes "ID"`: the signal owes that rule, and no other rule about the
rule's terms. It may be mixed with terms (`realizes Payment, "D-1"`).

- A rule no law declares: refused, as for `under` (`law_unknown_rule`).
- A rule with a formal reading (`requires Action(…): …`) is served by a
  derived guard, which needs the arguments: `realizes "ID"` of such a rule is
  refused with the clause to write (`realizes Action(<args>)`).
- The signal is in the perimeter of the law (`--law`), as one that realizes a
  term is.
- `skeleton.lock` holds the clause as it is written.

It is not a way around a rule: the signal still owes the rule it names, and a
signal that should owe another one and names only this one is the forgotten
path the term-based check caught. That is the cost: with a term, forgetting a
rule is impossible; with a rule id, it is a choice the reader of the skeleton
must see. So the last line of `check` should count them — NOT DONE in this
change; until it is, `soma law --json` shows per rule who serves it.

## Problem 2 — a simulated neighbour accepts anything

    mock Invoices.balance 120

answers the next call of `Invoices.balance`, whatever it is called with. Five
benches of the field project simulated their neighbours this way; a simulated
answer accepts any date, any version, any account — so no junction between
two domains was judged by any of those tests, and the defects found later
were at the junctions.

## Change 2

    mock Invoices.balance for ("acct-1", _) 120

A mock may say what call it answers. `_` accepts any value at that place.
`for` is a reserved word, so no reply ever started with it: the form cannot
be read as the old one. (A first draft was `mock h("a") 120`, told from the
reply `mock h (7)` by a space: a difference a reader does not see. Dropped on
the field agent's objection.)

Several answers may wait for the same handler. A call takes the FIRST one
whose arguments fit it — a mock without `for` fits any call — so two accounts
or two dates may be mocked in any order. The order of writing decides between
answers that fit: a mock WITHOUT `for` written before the others fits every
call and is taken first — it hides them. Write it last. When answers wait and none fits, the
call fails with kind `mock` and no answer is used:

    mock: Invoices.balance was mocked for ("acct-2", _) and for ("acct-1", _) and was called with ("acct-3", "2026-01-31")

The test that made the call fails with that message, unless it expects the
failure. `mock now`, `mock think`, `mock approve` are unchanged.

Not done: `soma check` does not compare the number of arguments of a mock
with the signature; the mismatch shows when the test runs.

## Migration

None: both forms are new; no program that ran changes.

## Measured effect

- Repository programs that change verdict: to be measured before release with
  the comparison of every `.cell` file against the published binary.
- Field project: the exemptions `realizes "ID"` would replace are counted by
  its agent (63 asked); not replayed by this RFC.

## Alternatives considered

- Do nothing: the exemptions stay, and the question `broad-term` stays the
  only answer — it needs the owner for each term.
- `realizes Change except "D-2", "D-3"`: an exemption list under another name,
  and it grows with the law.
- A mock that records its calls, asserted afterwards (`assert called_with …`):
  more words for the same judgment, and easy to leave out.
