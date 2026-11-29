# RFC 0011 — a sum in the formal reading of a rule

- Edition: any release. It accepts laws that were refused (E0132); no law
  that was accepted changes meaning.
- Diagnostic codes added: none (E0132 stays, for what is still outside)

Drawn from the field project (a billing system): its rule of conservation
of money — what the payments took, plus the credit granted, equals what was
applied, plus what is left — could not be written in the law. The law held
`always c: gap(c) == 0`, and the equation lived in the `maps` of one state
of the skeleton: read by reviewers, twice found wrong, proven by nothing.

## Change

Either side of a comparison may be a sum: `+` and `-` between Int states,
Int parameters and numbers.

```
rule "PAY-01" "Nothing is refunded beyond what was taken"
    requires RefundOf(o, n): refunded(o) + n <= captured(o)

rule "ACC-K1" "Money is conserved on an account"
    always   a: taken(a) + granted(a) == applied(a) + available(a) + returned(a)
```

A guard with a sum is derived like any other (it runs before the body and
refuses with the rule); an invariant with a sum has its monitor, which
`soma refute` judges and `soma attack` searches. Every term is typed: a
Bool state in a sum is refused with the usual message.

## What stays outside

- `*`, `/`, `%`: a product is a computation (a rate, a share, a rounding),
  and a rounding is where two readers differ. A state carries it, with its
  `maps`.
- A sum alone is not a condition (`a + b` — compare it).
- No parentheses inside a sum, no quantifier, no aggregate ("the sum over
  the invoices of the account"): an aggregate is still one state per
  entity, with its `maps`. What the law gains is the EQUATION between
  those states.

## Why this does not open the door

The condition language was closed so that the owner of the law reads it. A
sum of named amounts is read by an accountant; that is the test. It stays
linear, without rounding, over integers.
