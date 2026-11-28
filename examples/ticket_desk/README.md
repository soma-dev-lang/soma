# The ticket desk — a reference application

A desk of twenty seats: reserve, cancel, the seats still free. It is the
reference application of a native and web specification that is being
written (not published yet): the same program,
under the same law, must behave the same under every engine that runs it.
Today one engine runs it — the interpreter — and this folder is what a
second one will be held to.

| File | What it is |
|---|---|
| `lois/desk.law` | the law: three formal rules, two in sentences; `law.lock` holds it |
| `app.cell` | the skeleton — types, memory, the lifecycle of a booking, the correspondence with the law, each signal's frame — and the tests |
| `lib/desk.cell` | the flesh: the bodies |
| `recipe/` | the cases of the conformance matrix that a test cell cannot play |

```
soma check app.cell && soma verify app.cell && soma test app.cell
soma law app.cell                    # each rule: how it is served, its tests
python3 recipe/c05_last_seats.py     # forty clients for the last seats
```

## The conformance matrix, on the reference engine

| Case | What must hold | Where it is shown |
|---|---|---|
| C02 A contract between handlers | a call from inside the program is refused like a call from outside | `AtLeastOneSeat`: `reserve_pair(…, 0)` is refused by DSK-01 |
| C03 A forbidden effect | a body that writes outside its frame is rejected before any commit | `soma check recipe/c03_forbidden_effect.cell` fails |
| C04 A failure after a write | no partial effect is kept | `NeverMoreThanTheHouse`: the first booking of a refused pair is undone |
| C05 The last seats, at once | no seat is given twice | `recipe/c05_last_seats.py`: 40 clients, 20 reserved, 20 refused |
| C06 A command sent twice | it takes effect once; another content under the same id is refused | `OnceOnly`, and ten clients at once in `recipe/c05_last_seats.py` |

C01 (integers past 2^53 and past the bounds of a 64-bit integer, on both
engines) is not a case of the desk: it is the table of the rules of
computation, `docs/CALCULATION.md`, measured by `tools/calc_table.py` on the
interpreter and on `[native]` handlers.

C07 (a path that cannot be compiled stops a strict native build, with the
call path): `soma check app.cell --target native` — today no route of the
desk compiles, and the report says which handler stops each one, and why.

C08 to C20 are about the browser.

## What the desk taught on the way

The first law had a rule "a booking id is used once" with a formal reading
(`requires Reservation(b, n): not known(b)`), beside the rule "the same
command sent twice takes effect once". The two cannot both hold: the guard
derived from the first refuses the replay before the body can answer it.
The law was rewritten — the booking id IS the command's key — rather than
the body bent around the guard.
