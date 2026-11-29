# Soma for agents: verified wrong → right

The mistakes an LLM makes writing Soma, each with the **actual compiler
error** and the fix. Every pair below is verified against the current
`soma` binary. This is the self-correction corpus: when `soma check` /
`soma run` emits one of these errors, apply the paired fix.

A rule of thumb: **`soma check` catches most of these before you run.**
Write the file, run `soma check app.cell`, fix what it reports, repeat.

---

## 1. Quotes inside `{...}` interpolation

```soma
// WRONG — an unescaped `"` ends the string: `{len(` is left dangling
return "len: {len("hi")}"
```
```soma
// RIGHT — escape it (`"len: {len(\"hi\")}"` prints len: 2), or, clearer,
// bind the value first and interpolate the variable
let n = len("hi")
return "len: {n}"
```

## 2. `match` arms use `->`, not `=>`

```soma
return match x { 1 => "a"  _ => "b" }
// error: match arms use '->', not '=>'
```
```soma
return match x { 1 -> "a"  _ -> "b" }     // `_` is the catch-all arm
```
`=>` is **lambda** syntax (`p => p + 1`). `->` is match arms and signal
return types. Don't cross them.

## 3. Handlers don't declare return types

```soma
on add(a: Int, b: Int) -> Int { return a + b }
// error: handlers do not declare return types — put '-> Int' on the
//        signal declaration inside face { }
```
```soma
face { signal add(a: Int, b: Int) -> Int }
on add(a: Int, b: Int) { return a + b }
```

## 4. Adjacent string literals do NOT concatenate

```soma
return "hello " "world"
// error: in G.hello: a string literal follows `return` and is never
//        evaluated — adjacent string literals do not concatenate
```
```soma
return "hello world"        // one literal
let name = "world"
return "hello {name}"       // or interpolate
```
(`soma check` also warns on any other unreachable statement after
`return` / `break` / `continue`.)

## 5. `==` IS structural on lists, maps and variants

```soma
[1, 2] == [1, 2]                                  // true
map("US", 1, "EU", 2) == map("EU", 2, "US", 1)    // true — key order is irrelevant
[] == []                                          // true
```
`<`, `>` on lists or maps is an error (compare a field or `len()`), and values
of different kinds are an error to compare (`1 == "1"`), not `false`.

## 6. Float equality needs a tolerance

```soma
return 0.1 + 0.2 == 0.3      // false — floating point
```
```soma
return abs((0.1 + 0.2) - 0.3) < 0.0001
```

## 7. `transition()` returns a map, not the target string

```soma
on advance(id: String) {
    return transition(id, "next")   // returns {id, from, to}, not "next"
}
```
```soma
on advance(id: String) {
    transition(id, "next")
    return get_status(id)           // the new state as a string
}
```
Guard fallible transitions with `try`:
```soma
let r = try { transition(id, "next") }
if r.error != () { return map("error", r.error) }
```

## 8. `is_a` recognizes sum-type variants; `match` is how you branch on them

```soma
let b = Box { w: 3 }         // Box is a `variants` constructor of Shape
is_a(b, "Box")               // true — the variant's name
is_a(b, "Shape")             // true — its sum type's name
type_of(b)                   // "Variant" (a record literal is a "Map")
b.w                          // 3 — a struct variant's field reads with `.`
```
```soma
// branch on the kind with an exhaustive match (a missing variant is a check error;
// a tuple variant's fields, `Pair(a, b)`, are only reachable this way)
on kind(s: Map) {
    return match s {
        Box { w } -> "Box of {w}"
        Dot -> "Dot"
    }
}
```
(`is_a` / `is_type` also work on record literals: `is_a(Game { x: 1 }, "Game")` is `true`.)

## 9. There is no `cell type X { fields { ... } }`

Records are plain map-shaped values. Construct them with a literal:
```soma
let g = Game { bet: 10, pot: 0 }   // a field-accessible value (a Map)
g.bet = 20                          // mutate fields in place
let b = g.bet
return is_a(g, "Game")              // true — record literals carry _type
```
Use `cell type X { variants { ... } }` only for *sum types* (tagged unions).

## 10. `soma serve` routes only the cell that owns `request`

```soma
// other cells' signals are NOT auto-routed as HTTP endpoints
```
```soma
// put every routable signal on the request-owning cell, delegating
// to domain cells:
cell Api {
    face { signal request(...) -> String  signal place(...) -> Map }
    on place(...) { return place_order(...) }   // delegate to Orders
    on request(method: String, path: String, body: String) { ... }
}
```

---

## These USED to be limitations and now WORK — use them freely

Older Soma code worked around these; the current language supports them
directly. Prefer the direct form.

```soma
// bracket indexing (read + write) on lists, maps, strings
let x = xs[2]      xs[2] = 99      let v = m["key"]   m["key"] = 1   let c = s[0]
// negative literals
let n = -1                         // not `0 - 1`
// descending / stepped ranges
for r in range(10, 0, -1) { }      // not build-then-reverse
// numeric reductions over a list
sum(xs)   product(xs)   avg(xs)   min(xs)   max(xs)
// UFCS — any builtin is a method
xs.sum()   xs.sort()   xs.reverse()   m.det()   m.transpose()
// nested record/list mutation
g.board[0] = 99    g.meta.turn = 5    xs[i][j] = v
// matrices are first-class, with vectorized (numpy-style) operators
let M = [1,0,0,1].reshape(2,2)     let P = A * B      let t = M.T      det(M)
A + 10    A / 2    1 - A           // scalar broadcast on matrices
v * 2     v - 1    v * v   v + v   // vector broadcast + elementwise (+ * / -)
A > 2     v >= 2.0                 // comparison masks (0/1)
// list CONCATENATION is concat(a, b); non-numeric lists keep + = concat
// `with` is functional copy-update for maps AND lists
let m2 = with(m, "k", 9)           let l2 = with(xs, 0, 9)
```

---

## The agent loop, in commands

```
soma check  app.cell        # contracts, interpolation, dispatch — fix these first
soma verify app.cell        # PROVE state machines + memory invariants
soma test   app.cell        # run `cell test` assertions (assert / assert_fails)
soma run    app.cell sig a  # execute a handler
soma serve  app.cell -p 8080
soma skeleton app.cell --index     # one line per cell: the map of the program
soma docs builtins to_json         # the exact signature of a builtin (never guess)
```

When unsure of a builtin's signature, run `soma docs builtins <name>` —
do not guess. When unsure of a cell's API, run `soma skeleton app.cell Cell`.
In a role (`soma docs roles`) `run` and `serve` are not yours: the loop is
`soma next`, and what it names.

---

## More verified footguns (found generating 168 programs)

## 11. Your handler shadows a builtin of the same name — when the argument count matches

`f(args)` calls the program's handler `f` if one takes that many arguments,
the builtin `f` otherwise. User code shadows the library, as everywhere else.

```soma
on merge(a: Int, b: Int) { return a + b + 1000 }
on use_it()  { return merge(1, 2) }      // 1003 — your handler
on list()    { return list(1, 2) }       // [1, 2] — 2 ≠ 0 arguments: the builtin
```
`soma check` warns on the two confusing cases:
```soma
on merge(a: Int, b: Int, c: Int) { … }
on use_it() { return merge(m1, m2) }
// warning: call to 'merge' with 2 argument(s) … resolves to the BUILTIN merge():
//          the handler G.merge takes [3]
on list() { let items = list() … }
// warning: inside G.list, `list(…)` with 0 argument(s) calls the handler ITSELF
//          (recursion), not the builtin list(). For an empty list write []
```
Method calls (`xs.count(p)`) always go to builtins.

## 12. `assert_fails` needs an expression that RAISES, not a falsy bool

```soma
assert_fails 1 == 2          // FAILS the test: 1==2 is just `false`, no error
```
```soma
assert_fails xs[99]          // passes: out-of-bounds RAISES
assert_fails transition(id, "illegal") matching "invalid_transition"   // passes for THAT reason
// (with several state machines, call a handler of the owning cell instead)
assert !(1 == 2)             // for a falsy predicate, use plain assert + !
```

## 13. Slot methods work on declared `memory` slots, not local maps

```soma
let seen = map()
seen.set("k", 1)             // error: `.set()` is a memory-slot method and 'seen' is a local — a local map is written with brackets: `seen[k] = v`
```
```soma
let seen = map()
seen["k"] = 1                // local maps use bracket indexing
let v = seen["k"] ?? 0
```
`.get`/`.set`/`.has`/`.delete`/`.keys` are for `memory { slot: ... }` slots.

## 14. `on` is a reserved keyword

It can't be a parameter name or a map field read as `.on`. Use `enabled`,
`active`, etc.

## 15. No semicolons; statements are newline-separated

```soma
{ a = 1; b = 2 }             // error: unexpected character ';' — Soma has no semicolons, one statement per line
```
```soma
{
    a = 1
    b = 2
}
```

## 16. `given` is reserved (like `on`)

It's a face-declaration keyword — can't be a state name, param, or
identifier. `error: expected identifier, found Given`. Use `granted`, `input`, etc.

## 17. What a test cell's `rules { }` accepts

`assert`, `assert_fails` (optionally `… matching "text"`), `let name = expr`
(a fixture for the rules below), `mock think "reply"` / `mock think ["a", "b"]`
/ `mock think error "timeout"`, `mock http_get map(...)` / `mock Cell.handler v`,
and `property`. No bare statements: put logic in a handler and call it.
A List given to any `mock` is a QUEUE — one reply per call, in order — so a
handler or `http_get` that answers a JSON array is mocked with a nested list:
```soma
mock http_get [1, 2]       // two calls: the first gets 1, the second 2
mock http_get [[1, 2]]     // one call gets the list [1, 2]
```
`soma test` notes a scripted reply that no call consumed.
A mock of a handler may say what call it answers: `mock Cell.h for ("a", _) v`
(`_`: any value). A call takes the first waiting answer whose arguments fit;
when none fits, the call fails with kind `mock`. Without `for` a mock answers
ANY call — it hides what the caller passed: write it last, or not at all
when the test is about a junction between two cells.

## 18. An invariant between two slots defaults both sides

An invariant is checked on every write to either slot it names: the written
slot is its new value, the other one is read at the SAME key — and a key it
has no entry for reads as `()`, which no comparison accepts.
```soma
memory { a: Map<String, Int>  b: Map<String, Int>  invariant a + b <= 100 }
// error: memory invariant between slots (a, b) — the other slot is read at the
//        SAME key, and a key it has no entry for reads as (), which no
//        comparison accepts: default the sides (`(reserved ?? 0) <= (stock ?? 0)`)
```
```soma
memory {
    stock: Map<String, Int>  reserved: Map<String, Int>
    invariant (reserved ?? 0) <= (stock ?? 0)   // runtime-checked on both slots
}
```
A rule between two slots stays runtime-checked (`verify` cannot prove it by
induction). `size` invariants are enforced on `delete` too: `invariant size >= 1`
rejects removing the last entry.

## 19. `7 / 2 = 3.5` everywhere — say `idiv` when you mean the integer quotient

`/` on two Ints is 3.5 (an Int only when exact) in the interpreter AND in
`[native]` handlers. Native code is statically typed, so where the quotient
must be an Int it is checked instead of truncated:

```soma
on mid(lo: Int, hi: Int) [native] {
    let m = lo
    m = (lo + hi) / 2        // m is an Int slot
    return m
}
// mid(1, 2) → error: Int / Int is not exact here, and this spot can only
//             hold an Int (7 / 2 is 3.5) — write idiv(a, b) ...
```
```soma
on mid(lo: Int, hi: Int) [native] { return idiv(lo + hi, 2) }   // 1, everywhere
```
`soma check` warns on Int / Int in native handlers; `soma check f.cell --fix --native-idiv`
rewrites them (for code written when native `/` truncated). A `[native]`
division by zero is an ordinary, `try`-catchable runtime error.

## 20. A cost bound is only *proven* when every `think()` count is known

`think()` reached through a loop over a list, a lambda (`map(xs, x => think(..))`)
or a recursive helper makes the bound unprovable — and an unprovable declared
bound is a `soma check` **error** (the message reads `cost: 'tokens' bound is
advisory — …`, exit 1), not a note: a bound nobody can prove is a lie in the
program's own words. Give the loop a literal `range(0, N)` or `[loop_bound(N)]`
to get `bound proven` back, or remove the `cost` block. Calls to sibling
handlers are composed: `for i in range(0, 3) { helper() }` costs 3 × helper.

## 21. Habits from Python / TypeScript that `soma check` now redirects

```soma
if x == null { }          // error: 'null' does not exist — Soma's null is `()`; also `x ?? default`
xs.includes(v)            // error: no method 'includes' — in Soma: contains(xs, v)
rows.push(o)              // warning: result discarded — push returns a NEW list: rows = push(rows, o)
[a[0]] + rest             // warning: `+` ADDS numeric lists element-wise — concat(a, b) / push(xs, x)
let t = lefft + 1         // error: undefined variable 'lefft' (did you mean 'left'?)
```
Everyday collection builtins: `contains(list|map|string, x)`, `slice(xs, start, end?)`
(negative indexes count from the end), `keys(m)` / `values(m)` / `entries(m)`,
`sort_by(rows, "field")` or `sort_by(rows, r => [0 - r.total, r.name], "desc"?)`
(stable; a list key sorts on several keys), `round(x, digits)`.

## 22. Transition guards see the calling handler's locals

```soma
state expense { initial: approved   approved -> paid { guard { amount < 10000 } } }
on pay(id: String) {
    let amount = amounts.get(id) ?? 0      // the guard reads THIS `amount`
    transition(id, "paid")                 // raises "guard failed…" when false
}
```
A guard sees: the locals of the handler calling `transition()`, the cell's
memory slots, `_id`, `_from`, `_to`. `soma check` rejects a guard that reads a
name its calling handler never binds. Guards are enforced at runtime; the
model checker keeps the edge (an over-approximation, so safety results hold).

## 23. `soma.toml` is validated

A `soma.toml` that does not parse — or has an unknown key under `[verify]` — is
an error for every command (it used to be ignored silently, so `[verify]`
properties were never checked). `[package]` is optional.

## 24. Handlers are atomic; errors have kinds

A handler that raises leaves nothing behind: its writes and transitions are
rolled back (a failing `try { }` block too, to where it began). Do not write
compensation code. Raise with `fail("kind", "detail")` or
`require cond else Tag`; catch with `let r = try { … }` and branch on `r.kind`
(`"not_found"`, `"invalid_transition"`, `"guard_failed"`, `"invariant"`, …);
`fail(r)` re-raises.

## 25. `* -> failed` leaves EVERY state, final ones included

```soma
state s { initial: a   a -> paid   * -> failed }               // paid -> failed exists: paid is not final
state s { initial: a   a -> paid   * -> failed except [paid] }  // paid stays final
```
`soma verify` warns about the first form and prints the second.

## 26. A route in `request` and a handler of the same name

`soma serve` exposes every public handler at `/<name>/<args>`. With
`on hold(id, qty)` and a route `"/hold/" + id` (or `"/hold"`), EVERY `/hold`
and `/hold/…` request goes to `request` — the handler is no longer an HTTP
endpoint. Call it from the route, or prefix an internal handler with `_`.
`soma check` warns.

## 27. A flesh body does only what its signal's frame says

```soma
skeleton Orders {
    memory { log: Map<String, String> }
    face { signal place(id: String) -> String }
}
flesh Orders {
    on place(id) { log.set(id, "x")  return id }
}
// error: `Orders.place` writes `log`, outside its frame (no `writes`) — if the design
//        means it, add it to `signal place` in `skeleton Orders`: `writes log`
```
```soma
skeleton Orders {
    memory { log: Map<String, String> }
    face { signal place(id: String) -> String  writes log }
}
flesh Orders {
    on place(id) { log.set(id, "x")  return id }
}
```
A frame is closed: `reads` / `writes` slots, `moves` machine edges, `calls`
other signals and effectful builtins (`now`, `random`, `think`, …), `emits`.
A signal with no clause is pure. `soma skeleton app.cell Orders.place`
prints what one signal may touch. The frame is the architect's: in role
`chair`, fix the body, or stop and report that the frame does not allow
what the body needs — never widen it yourself.

## 28. Structure goes in the `skeleton`, bodies in the `flesh`

```soma
skeleton Counter {
    face { signal total() -> Int }
    on total() { return 1 }
}
// error: a skeleton has no handler bodies — declare the signal in `face { }` with its
//        frame, and put the body in `flesh Counter { on … { … } }`
```
```soma
skeleton Counter {
    face { signal total() -> Int }
}
flesh Counter {
    on total() { return 1 }
}
```
The other way round is refused too: a `flesh` holds `on` handlers only —
no `memory`, `state` or `face`. A plain `cell` still holds both.

## 29. A helper in a flesh is `_private` and typed

```soma
skeleton Shop {
    face { signal quote(n: Int) -> Int }
}
flesh Shop {
    on quote(n) { return triple(n) }
    on triple(k: Int) { return k * 3 }
}
// error: `triple` is not a signal of `skeleton Shop` — a handler the face does not declare
//        is a private helper, and a private handler is named with a leading underscore
```
```soma
skeleton Shop {
    face { signal quote(n: Int) -> Int }
}
flesh Shop {
    on quote(n) { return _triple(n) }
    on _triple(k: Int) { return k * 3 }
}
```
A signal's parameters take their types from the skeleton (`on quote(n)`);
a helper has no signal, so it declares its own (`k: Int`).

## 30. `transition(id, "x")` needs every edge into `x` in the frame

```soma
skeleton Desk {
    state ticket {
        initial: new
        new -> resolved
        resolved -> closed
        new -> closed
    }
    face { signal close(id: String) -> String  moves resolved -> closed }
}
flesh Desk {
    on close(id) { transition(id, "closed")  return "closed" }
}
// error: `Desk.close` calls `transition(id, "closed")` without saying from where, so it also
//        takes `new -> closed` — outside its frame (`moves resolved -> closed`)
```
```soma
skeleton Desk {
    state ticket {
        initial: new
        new -> resolved
        resolved -> closed
        new -> closed
    }
    face { signal close(id: String) -> String  moves resolved -> closed }
}
flesh Desk {
    on close(id) { transition(id, "resolved", "closed")  return "closed" }
}
```
Name the source (three arguments) — in role `chair`, that is all you may
do; adding an edge to the frame is the architect's — or list every edge into the target
(`moves resolved -> closed, new -> closed`, or `moves * -> closed`).

## 31. A module is a law: what `uses`, `export` and `of` refuse

A project whose laws say `uses` (or one skeleton says `of`) has chosen the
modules; the messages below are the real ones. One page: `soma docs modules`.

```
error[E0146]: lois/invoice.law: `Account` is declared by the law `Account` (lois/account.law) and again here, in other words — a symbol has one owner: keep the declaration in `Account`, write `export` before it there, and `uses Account` here
error[E0147]: lois/invoice.law:3: `uses Ledger` names no law of the project — the laws are Account, Invoice
error[E0148]: lois/a.law: the laws use each other in a circle: A → B → C → A — `uses` has no cycle: what two laws need of each other belongs to one of them, or to a third law that uses both
error[E0149]: lois/invoice.law:7: the rule "I-1" names `closed`, a state the law `Account` does not export — write `export state closed…` in lois/account.law (a change of that law: its owner's)
error[E0150]: lois/invoice.law:15: the rule "I-2" requires something of `Closing`, an action of the law `Account` — an action is guarded by its own law: move the rule to lois/account.law, which may read the states `Invoice` exports
```
These five are the LAW's, so their remedy is its owner's: report them, do
not edit the `.law`. `uses` is not transitive — a law says `uses` for every
law it names a symbol of.

```
error: `skeleton Payments` does not say which law it realizes, and other skeletons of the program do — a cell belongs to one module: write `skeleton Payments of <Law> { … }`   (E0151; `of` an unknown law: E0152)
error: `maps committed` stands in `Payments`, a cell of the module `Payment`, and the state `committed` belongs to the law `Invoice` — a state is defined in a cell of the law that owns it   (E0153)
error: `maps settled` in `Payments` reads through `Accounts.is_frozen`, a signal of the module `Account`, which the law `Payment` does not use   (E0154)
error: `Payments.settle` is a signal of the module `Payment` and realizes `Commit`, a term of the law `Invoice` — a signal owes the rules of its own law   (E0155)
error: the module `Account` calls the module `Invoice`, which the law `Account` does not use (1 link: `Accounts.note → Invoices.commit`) — a call goes to a module the law uses: remove the call, or have the owner of the law add `uses Invoice` to `Account` (what `Account` must tell a module above it, it says by an event)   (E0156)
```
```soma
skeleton Accounts of Account {
    memory { ice: Map<String, Bool> [persistent] }
    face {
        signal freeze(a: String) -> Bool
            writes ice
            emits account_frozen          // a module above hears it: no call upward
            silent "the law names no action for a freeze"
    }
}
skeleton Invoices of Invoice {            // law Invoice says `uses Account`
    memory { held_back: Map<String, Bool> [persistent] }
    face {
        signal account_frozen(a: String) -> Bool
            writes held_back
            silent "a mark"
    }
}
```
Calls go down, events go up. A warning is not a refusal: `a re-entrant
flow`, `hears … and reaches a signal the law or a contract guards`, `holds
a copy of what another module owns` are MEASURES, counted on the last line
of `soma check` — report the numbers, do not silence them.

## 32. In a role, a command outside the role is refused — stop, do not work around it

```
$ soma --role chair verify
[chair] refused: verify is outside role "chair" (it is of squelette) — your commands: next, docs, skeleton, fill, check, test — stop and ask; soma next says what you can do now
next: soma --role chair next

$ soma --role chair law --lock
[chair] refused: law --lock is the owner's gesture, not role "chair" — stop and ask; soma next says what you can do now
```
Exit 2. Do not drop `--role`, unset `SOMA_ROLE` or delete `.soma/role` to get
past it: the refusal is the design saying the step is someone else's. Run
what `next:` says; if it is not enough, stop and say what you needed.

## 33. `next: stop` is an answer — report it and wait

```
[chair] next: stop — nothing for role chair on Shop.refundable
  waits for the architect: the frame of Shop.refundable does not allow what its body needs (fill refused 2 times: …)
next: stop — report the line above, then wait
```
Exit 3 when the rest waits for the owner or the architect; `complete`
(exit 0) when everything of the role is done. Report the line as it is.
Do not look for other work, and do not do the other layer's part.

## 34. A body `fill` refuses is not kept

In a role, `soma fill` checks the body and writes nothing when it is
refused (`nothing was written`): the program stays what it was. Read the
diagnostic, then the brief again (`next:` names it), and hand in a
corrected body. Twice refused for going outside the frame, and `soma next`
stops and names the architect (33).
