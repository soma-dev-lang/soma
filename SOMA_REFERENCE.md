# Soma Language Reference — for AI Agents

> Give this file to an AI agent as context when asking it to write Soma code.
> The authoritative builtin list is `soma docs builtins` (published as /docs/builtins.md and /builtins.json).

## Quick rules

- No semicolons. Newlines separate statements.
- No `function`/`def`. Use `on handler_name(params) { }`.
- No `null`. Use `()` for null/unit.
- Lists: `[1, 2, 3]` and `list(1, 2, 3)` both work.
- No `{key: val}`. Use `map("key", val, "key2", val2)`.
- No `import`. Use `use lib::module`.
- No `console.log`. Use `print(value)`.
- No `===`. Use `==`.
- Strings: `"hello {name}"` (interpolation with `{}`).
- Multi-line strings: `"""..."""` (backslashes are literal, quotes work inside; `{x}` IS interpolated — write `{{` for a literal brace, so a template that a later `render(tpl, "name", …)` fills is written `"""hi {{name}}"""`; a bare `{name}` with no such variable is a check error).
- Integer division: `7 / 2 = 3.5` (auto-promotes to float when non-exact).
  Same in `[native]` handlers: `7 / 2 = 3.5`, an exact quotient is an Int (BigInt-exact). Native code is
  statically typed, so a slot that can only hold an Int (an Int variable, an index) refuses a non-exact
  quotient with a runtime error — it never truncates.
  `idiv(a, b)` is the integer quotient on every backend (truncates toward zero, BigInt-exact).

## Cell structure

```soma
cell AppName {
    memory {
        data: Map<String, String> [persistent, consistent]    // → SQLite
        cache: Map<String, String> [ephemeral, local]         // → in-memory
    }

    state workflow {
        initial: draft
        draft -> review
        review -> approved
        review -> rejected
        * -> cancelled
    }

    every 30s {
        // runs periodically
    }

    after 5s {
        // runs once after delay (one-shot timer)
    }

    on handler_name(param1: Type, param2: Type) {
        // handler body
        return value
    }

    on request(method: String, path: String, body: String) {
        match path {
            "/" -> html(dashboard())
            "/api/data" -> get_data()
            _ -> response(404, map("error", "not found"))
        }
    }
}
```

## Types

| Type | Example | Notes |
|------|---------|-------|
| Int | `42`, `-1`, `0` | arbitrary precision (i64 fast path, BigInt beyond — a slot gives it back as an Int) |
| Float | `3.14`, `1.5e3` | 64-bit, scientific notation |
| String | `"hello {name}"` | interpolation with `{}` |
| Bool | `true`, `false` | |
| List | `list(1, 2, 3)` or `[1, 2, 3]` | ordered |
| Map | `map("key", val)` | key-value pairs, MUST have even args |
| Unit | `()` | null equivalent |
| Duration | `5s`, `1min`, `500ms`, `1h` | converts to milliseconds |
| Record | `User { name: "Alice", age: 30 }` | typed map with `_type` field |
| Any | `on log(x: Any)` | a parameter or slot value of any kind (check it with `type_of(x)`); every parameter needs a type — `x: Any` when it can be anything |

Mixed Int/Float comparisons preserve the exact integer value: an Int beyond
2^53 is not rounded to Float before comparison. NaN is unordered (`<`, `>`,
`<=`, `>=` and `==` are false; `!=` is true). Sorting places NaN after finite
numbers in ascending order. Structural equality applies inside lists/maps;
`distinct` and `distinct_by` use it and retain values containing NaN.

### Nominal types: what a number counts

```soma
cell type Lots = Int            // a nominal type over Int, Float or String
cell type Cents = Int

cell Risk {
    const MAX_LOTS = Lots(50)
    memory {
        position: Map<String, Lots> [persistent]
        invariant position >= 0 && position <= MAX_LOTS
    }
    on order(sym: String, lots: Lots, price: Cents) {
        require lots > 0 else BadQty
        let held = position.get(sym) ?? 0               // Lots: a literal takes the other side's type
        require held + lots <= MAX_LOTS else OverCap    // Lots with Lots
        position.set(sym, held + lots)
        return Cents(to_int(held + lots) * to_int(price))   // a conversion, written out
    }
}
```

`soma check` refuses (E0122) what mixes two nominal types — `lots + price`,
`lots <= MAX_EXPOSURE` with a cap in Cents, `lots * price`, a Cents passed
where Lots is declared, a Cents written into a slot of Lots — and a plain
`Int` variable where a Lots stands (`lots + n`: write `Lots(n)` if `n` counts
lots, or `to_int(lots) + n`). Lots with Lots gives Lots (`+ - %`, `abs`,
`min`, `max`, `idiv(q, 2)`); scaling by a literal keeps it (`q * 2`); `/`
gives a plain number. `Lots(x)` enters the type, `to_int` / `to_float` /
`to_string` leave it. A value read from a Map or an `Any` has no type to
check: meeting a nominal type it is a warning (make it a record field).

The type is checked, then erased: at run time, in storage, in JSON and in
`[native]` a Lots is an Int, and `soma verify` proves the same things.

A nominal type can carry a bound, written once:

```soma
cell type Lots = Int where value >= 0 && value <= 50
```

It becomes what `soma verify` already proves: a `requires` on each face
parameter of type Lots (the caller's fault, kind `requires`), an `ensures` on
each `-> Lots` result (kind `ensures`), a memory invariant on each slot that
holds Lots (`Map<String, Lots>`, `List<Lots>`), and a `require … else
OutOfRange` on each Lots parameter of a handler with no face signal. A
literal outside the bound (`Lots(60)`, `const MAX = Lots(60)`) is refused by
`soma check`. The bound reads only `value`, literals and constants. A
`[native]` handler takes no contract.

## Variables

```soma
let x = 42
x = x + 1                    // reassignment
x += 10                      // compound assignment
x -= 5                       // compound subtraction
x *= 2                       // compound multiplication
x /= 3                       // compound division
let name = "world"
let greeting = "hello {name}" // interpolation
```

## Control flow

```soma
if condition {
    // ...
} else if other {
    // ...
} else {
    // ...
}

while condition {
    if done { break }
    if skip { continue }
}

for item in list(1, 2, 3) {
    print(item)
}

for i in range(0, 10) {
    // 0 to 9
}

// A Map iterates {key, value} entries; a String iterates its non-empty LINES
// (`for line in read_file(p)`), so a one-line string is one element — for the
// characters write `for c in split(s, "")`. `()` has no elements; an Int is refused.
for e in map("a", 1) {
    print(e.key + " = " + to_string(e.value))
}

match value {
    "a" -> expr1
    "b" -> { stmts; expr2 }
    42 -> expr3
    () -> expr4              // match null
    "x" || "y" -> expr5     // or-pattern
    name -> use(name)        // variable binding (captures value)
    "/api/" + rest -> api(rest) // string prefix pattern
    {method: "GET", path} -> get(path) // map destructuring: every named key must be present
    _ -> default_expr        // wildcard
}

// Map destructuring with nested patterns
match request {
    {method: "GET", path: "/"} -> home()
    {method: "POST", path: "/api/" + resource} -> create(resource)
    {method: "DELETE", path: "/api/" + resource} -> delete(resource)
    _ -> response(404, map("error", "not found"))
}

// Guard clauses
match score {
    n if n >= 90 -> "A"
    n if n >= 80 -> "B"
    n if n >= 70 -> "C"
    _ -> "F"
}

// Range patterns
match http_status {
    200..299 -> "success"
    300..399 -> "redirect"
    400..499 -> "client error"
    500..599 -> "server error"
    _ -> "unknown"
}

// If/match as expressions
let x = if cond { a } else { b }
let y = match status {
    "on" -> true
    _ -> false
}
```

## Functions (handlers)

```soma
on add(a: Int, b: Int) {
    return a + b
}

on _private_helper() {
    // underscore prefix = not exposed as HTTP endpoint
    return "internal"
}

// Call: let result = add(1, 2)
```

## Lambdas

```soma
let doubled = list(1, 2, 3) |> map(x => x * 2)
let evens = data |> filter(x => x % 2 == 0)
let found = data |> find(x => x.id == target)
let has = data |> any(x => x.active)
let ok = data |> all(x => x.valid)
let n = data |> count(x => x.score > 80)

// Block lambda
let enriched = data |> map(s => {
    let score = s.x * 2 + s.y
    s |> with("score", score)
})

// Reduce
let sum = list(1, 2, 3) |> reduce(0, p => p.acc + p.val)
```

## Collections

```soma
// List
let items = list(1, 2, 3)           // or: let items = [1, 2, 3]
let items = push(items, 4)          // append
let pairs = enumerate(items)        // list of {index, value} maps
let first = items[0]                // bracket index (or nth(items, 0))
items[0] = 99                       // index assignment (in place)
let two = with(items, 1, 88)        // functional: copy with element 1 replaced
let rev = reverse(items)
let r = range(0, 10)                // [0..9]
let down = range(9, -1, -1)         // [9,8,..,0] — step may be negative
let evens = range(0, 10, 2)         // [0,2,4,6,8]; a zero step raises kind range
let sorted = sort(items)            // ascending
let sorted = sort(items, "desc")    // descending
let n = len(items)

// Map
let m = map("name", "Alice", "age", 30)
let name = m.name                   // field access
let age = m["age"]                  // bracket index (or m.get("age"))
m["email"] = "a@b.com"              // index assignment
let keys = m.keys()                 // or keys(m); m.keys without parentheses also answers
let vals = m.values()
let updated = m |> with("city", "NYC")
let smaller = without(m, "age")     // copy minus one key
let merged = merge(m, map("x", 1))  // right side wins on conflicts

// String — bracket index returns the 1-char string at that position
let s = "hello"
let h = s[0]                        // "h" ; out-of-bounds raises
```

## Pipe operators

```soma
// Higher-order (with lambdas)
data |> map(s => s.name)
data |> filter(s => s.score > 50)
data |> find(s => s.id == target)
data |> any(s => s.active)
data |> all(s => s.valid)
data |> count(s => s.score > 80)
data |> reduce(0, p => p.acc + p.val)

// Field-based
data |> filter_by("price", ">", 100)     // operators: > >= < <= == !=
data |> sort_by("score", "desc")
data |> top(10)
data |> bottom(5)
data |> group_by("dept")
data |> distinct("category")              // unique values

// Aggregates
data |> sum_by("qty")                     // sum of a field
data |> avg_by("qty")                     // average (Int if whole, else Float)
data |> min_by("qty")                     // row with smallest field value
data |> max_by("qty")                     // row with largest field value
data |> count_by("status", "open")        // count rows where field == value
data |> pluck("name")                     // list of one field's values
data |> select("id", "name")              // project each row to listed fields
data |> agg("dept", "qty:sum", "qty:avg") // group + aggregate; ops: sum avg min max count

// Utilities
data |> flatten()
data |> reverse()
data |> zip(other)
list("a", "b", "c") |> join(", ")        // "a, b, c"
```

## String builtins

```soma
len("hello")                    // 5 (chars, not bytes)
concat("foo", "bar")            // "foobar"
contains("hello", "ell")        // true
starts_with("hello", "he")      // true
ends_with("hello.txt", ".txt")  // true
replace("hello", "l", "r")     // "herro"
split("a,b,c", ",")            // ["a", "b", "c"]
trim("  hi  ")                  // "hi"
uppercase("hello")              // "HELLO"
lowercase("HELLO")              // "hello"
substring("hello", 1, 3)        // "el"
index_of("hello", "ll")         // 2
escape_html("<b>x</b>")         // "&lt;b&gt;x&lt;/b&gt;"
to_json(map("a", 1))            // {"a":1}  (compact, like JSON.stringify; print(m) shows {"a": 1})
from_json("{\"a\": 1}")         // map
```

## Math builtins

```soma
abs(-5)             // 5
round(3.7)          // 4
floor(3.7)          // 3
ceil(3.2)           // 4
min(3, 7)           // 3
max(3, 7)           // 7
idiv(7, 2)          // 3 — integer division, truncates toward zero
ln(2.718)           // ~1.0 — natural log (alias of log)
clamp(15, 0, 10)    // 10
pow(2, 10)          // 1024.0
sqrt(16.0)          // 4.0
log(2.718)          // ~1.0
exp(1.0)            // ~2.718
log10(100.0)        // 2.0
random()            // float 0.0..1.0
random(100)         // int 0..99
random(10, 20)      // int 10..19
```

## Type conversion

```soma
to_int("42")        // 42
to_int("abc")       // () — returns null, not 0
to_int(3.7)         // 3
to_float(42)        // 42.0
to_string(42)       // "42"
type_of(42)         // "Int"
is_type(rec, "User") // true if rec's _type field is "User", or rec is a variant named User / of sum type User (alias: is_a)
```

## Error handling

```soma
let result = try { risky_operation() }     // {value, error, kind, detail}
if result.error != () {
    print("Error: {result.detail}")        // detail = the message alone (Error.message); error = "kind: detail"
    return response(500, map("error", result.detail, "kind", result.kind))
}
let value = result.value

// Short form: `try { … }?` re-raises the error (same kind; the handler is rolled back) or gives the value
let value = try { risky_operation() }?
// Equivalent to: if result has error, return error map; else unwrap value

// Agent builtins
let answer = think("What is 2+2?")           // call LLM (configured in soma.toml)
let data = think_json("Return as JSON: ...")  // LLM returns Map, not String

// Bounded think/http — enables compile-time budget proofs
let answer = think("prompt", map("max_tokens", 500, "timeout", 10000))
let data = http_get(url, map("max_bytes", 65536, "timeout", 5000))

delegate("Writer", "write", facts, topic)     // call another agent's handler
remember("key", value)                        // persistent agent memory
let val = recall("key")                       // recall from agent memory
set_budget(5000)                              // hard token cap
let t = tokens_used()                         // tokens consumed
let left = tokens_remaining()                 // budget minus used (-1 = unlimited)
let log = trace()                             // execution log
clear_trace()                                 // reset the execution log
clear_context()                               // reset multi-turn LLM conversation
approve("publish article")                    // human-in-the-loop gate
```

## Matrices

A matrix is a `List<List<Float>>` (a list of equal-length rows) and is a
first-class value: bracket-indexed, method-callable, and operated on with
arithmetic operators.

```soma
let M = [1, 0, 0, 1].reshape(2, 2)    // flat list → 2×2 matrix
let A = [1, 2, 3, 4, 5, 6].reshape(2, 3)
let s = A.shape                        // [2, 3]  (parens-free pseudo-field)
let t = A.T                            // transpose (also A.transpose())
let x = A[1][2]                        // element access (row 1, col 2)
let n = matrix("1 2; 3 4")             // MATLAB-style literal

// vectorized operators (numpy/MATLAB style):
let prod = A * A.T                     // matmul (both matrices)
let scaled = 2 * A                     // scalar broadcast: * / + - both orders
let shifted = A + 10                   // matrix + scalar
let halves = A / 2
let summed = A + A                     // elementwise (equal shapes)
let v = list(1.0, 2.0, 3.0)
let v2 = v * 2                         // vector broadcast: * / + -
let sq = v * v                         // vector elementwise: + * / -
let vsum = v + v                       // elementwise add (numeric vectors)
let mask = A > 2                       // comparison mask → 0/1 matrix
let vm = v >= 2.0                      // 0.0/1.0 vector (a mask: multiply with it)
// list CONCATENATION is explicit: concat(a, b). Non-numeric lists
// (strings, records) keep + = concat.
let d = det([4, 3, 6, 3].reshape(2, 2))   // -6.0

// any builtin is also a method (UFCS): xs.sum(), xs.sort(), xs.reverse(),
// m.det(), m.transpose(), m.matmul(other)
```

Builtins: `reshape(values, r, c)`, `transpose`, `shape`, `matmul`, `det`,
`diag_sum` (trace), `identity(n)` / `eye(n)`, `scale(m, k)`, `mat`, `rows`,
`cols`, `diag`, `zeros`, `ones`, plus the quant suite (`svd_lowrank`,
`regress_sgd`, `clean_covariance`, `var_historical`, …).

## Agent configuration (soma.toml)

```toml
[agent]
provider = "ollama"          # ollama (free, local)
model = "gemma3:12b"

# Or OpenAI:
# provider = "openai"
# model = "gpt-4o-mini"
# key = "sk-..."             # or use SOMA_LLM_KEY env var

# Or Anthropic:
# provider = "anthropic"
# model = "claude-opus-4-6"
# key = "sk-ant-..."         # or use SOMA_LLM_KEY env var

# Or custom endpoint:
# url = "https://your-api.com/v1/chat/completions"
# model = "your-model"
# key = "your-key"
```

Ollama needs no key. OpenAI/Anthropic keys can go in soma.toml or `SOMA_LLM_KEY` env var.
Env vars always override soma.toml.

```soma

// Postconditions: ensure (checked at point of execution)
on withdraw(balance: Int, amount: Int) {
    let result = balance - amount
    ensure result >= 0   // fails with error if false
    return result
}

// try catches: division by zero, type errors (NOT a stack overflow: runaway recursion fails the handler), invalid
// transitions, require/invariant/ensure failures, fail(). An undefined
// function is a `soma check` error; an undefined variable inside a `try`
// is a check warning and raises kind undefined_variable (catchable).
```

## Storage

```soma
memory {
    accounts: Map<String, Map> [persistent, consistent]  // → SQLite; records as values
    cache: Map<String, String> [ephemeral, local]        // → in-memory
    rows: List<Map> [persistent]                         // an append log: push / rows[i] = v / rows.delete(i)
    balance: Map<String, Int> [persistent]
    invariant balance >= 0 && balance <= 1000   // checked BEFORE every .set()/.push() commits
    invariant size <= 10000                     // entry-count bound (all slots in this section)
}

// Invariant bindings: <slot name> and `value` = the value being written,
// `key` = the key, `size` = entry count after the write, `status` = the state
// of the machine instance whose id is the key (the cell must declare a
// `state` machine). A `status` rule ties the lifecycle to the data and is
// checked on every write of the slot AND on every transition() of that id
// (with the target state), never proven by induction:
//   invariant status != "released" || (balances ?? 0) == 0   // no released escrow keeps a balance
// An invariant
// that names slots guards only those; one using just value/key/size
// guards every slot in its section. A violating write raises a
// try-catchable error and the slot is UNCHANGED. `soma verify` proves
// literal, clamp(), require-narrowed and read-modify-write forms by
// induction (docs/guarantees.md); what it cannot prove is runtime-checked
// and reported as ⚠ (a failure under --strict).
// Invariants may call builtins only.

// In handlers:
accounts.set("a1", map("owner", "ada", "cents", 100))
let a = accounts.get("a1")          // returns () if missing
a.cents = a.cents + 5               // edit the copy, write it back:
accounts.set("a1", a)               // (or accounts["a1"].cents = 105 in one step)
accounts.delete("a1")
let keys = accounts.keys             // list of keys
let vals = accounts.values           // list of values
let n = accounts.len                 // count
// Those aliases are the bare form only: with an argument the name is the
// builtin over the slot's content — `rows.all(r => r.ok)` is `all(rows, …)`,
// `rows.count(p)` counts the matches (bare `rows.count` is the entry count).
// The value type is enforced on every write: Map<String, Int> refuses a
// String or 1.5 (kind `type`); an Int written to a Float slot becomes a
// Float; Map<String, Pay> takes only Pay variants. Ints of any size,
// Floats (NaN, inf), (), variants and nested maps/lists round-trip exactly.

// No to_json needed for values: a map stored is a map read back.
```

## State machines

```soma
state order {
    initial: pending
    pending -> validated { guard { amount > 0 } }
    validated -> sent
    sent -> filled
    sent -> rejected
    filled -> settled
    * -> cancelled           // from any state
}

// In handlers:
transition("order_id", "validated")    // move state (from wherever the instance is)
transition("order_id", "pending", "validated")  // …declaring the source: `soma check`
                                       // verifies the edge pending -> validated exists, and the
                                       // call raises invalid_transition when the instance is
                                       // anywhere else — verify then sees which edge the handler takes
let status = get_status("order_id")    // current state
let valid = valid_transitions("order_id") // available transitions

// A guard reads the locals of the handler that calls transition(). It is
// PROVEN by `soma verify` when every such handler narrows the guard's
// variables with a `require` (or an enclosing `if`) before the call and does
// not reassign them in between; otherwise it is reported ⚠ runtime-checked
// (and `verify --strict` fails on it):
//   pending -> validated { guard { amount > 0 && amount < 1000 } }
//   on validate(id: String, amount: Int) {
//       require amount > 0 && amount <= 999 else BadAmount   // proves the guard
//       transition(id, "pending", "validated")
//   }
```

## Sum types

```soma
// `cell type` + `variants` = tagged union. Struct, tuple, or bare variants.
cell type PaymentResult {
    variants {
        Charged { transaction_id: String, amount: Int }   // struct variant
        Declined(String)                                   // tuple variant
        Pending                                            // unit variant
    }
}

// Construct directly — bare variants take no parentheses:
on charge(amount: Int) {
    if amount > 0 { return Charged { transaction_id: "tx-1", amount: amount } }
    if amount == 0 { return Pending }
    return Declined("non-positive amount")
}

// match is EXHAUSTIVE — missing a variant is a compile error:
on describe(r: Map) {
    return match r {
        Charged { transaction_id, amount } -> "ok {transaction_id} ${amount}"
        Declined(reason)                   -> "rejected: {reason}"
        Pending                            -> "..."
    }
}
```

```soma
// Typed state machine: states must be variants of the sum type,
// and transition() takes a variant (typo = compile error):
cell type TodoStatus {
    variants { Pending  InProgress  Done  Cancelled }
}

cell TodoList {
    state todo: TodoStatus {
        initial: Pending
        Pending    -> InProgress
        InProgress -> Done
        *          -> Cancelled
    }

    on start(id: String) {
        transition(id, InProgress)         // variant, not string
        return get_status(id)              // "InProgress"
    }
}
```

## HTTP server

```soma
// Run: soma serve app.cell
// HTTP on :8080 (127.0.0.1 unless --host); WS on :8081 only with `on ws`;
// signal bus on :8082 only with emit / scale / --join
// Dashboard: http://localhost:8080/__soma/ (state machines, budget, verification)

on request(method: String, path: String, body: String) {
    match path {
        "/"         -> html(render_page())
        "/api/data" -> get_all_data()
        _           -> response(404, map("error", "not found"))
    }
}

// Response types:
html("<h1>Hello</h1>")                // text/html
map("key", "value")                    // application/json (auto)
response(201, map("id", 1))           // custom status code
redirect("/other")                     // 302 redirect
sse("trade", "update")                // SSE event stream
```

## HTTP client, WebSocket, signal bus

```soma
let resp = http_get(url, map("timeout", 2000))           // GET; JSON bodies auto-parse to Map/List
let resp = http_post(url, body, map("timeout", 2000))    // a Map/List body goes as JSON
// also http_put / http_patch (url, body, opts?) and http_delete(url, opts?)
// opts: timeout (ms, default 30000), max_bytes, headers: map("Authorization", "Bearer …")
let ws = ws_connect("ws://host:9001")     // open WebSocket (send-only) → {status, url}
ws_send(message)                          // send text on the open WebSocket
subscribe("ws://host:9001/stream")        // read-only WS: incoming {"event", "data"} → on event(data) when the program emits that event or soma.toml [bus] accept lists it; other text → on ws(msg); a dropped stream is reconnected (1 s, backing off to 30 s)
link("host:8082")                          // TCP signal-bus link: emits reach peer, peer EVENTs → handlers
publish("stream-name", data)              // push to SSE subscribers on a runtime-chosen stream
```

The http builtins never raise. A 2xx answer is its body; anything else is
`{error, kind, status, body}`: kind `http_status` (with the upstream status
and its body, parsed when JSON), `timeout`, `refused` or `network`. Branch on
`resp.kind` / `resp.status`, not on the text. Under `soma serve` the call
holds the writers' lock for its whole duration (handlers that write are serialized):
keep timeouts short. In tests, `mock http_post map(...)` scripts the next
call, `mock http_get error "timeout: slow"` a failure (`status_404: …`
gives status 404); an unscripted real call prints a note. A List scripts
several calls in order (`mock http_get [1, 2]` answers 1 then 2): to answer
ONE call with a JSON array, nest it (`mock http_get [[1, 2]]`).

## Events: `emit`

In one process, `emit trade(data)` calls every cell that declares `on
trade(data: Map)`, synchronously, inside the emitter's transaction (a
listener that raises fails the emitter; the emitter's rollback undoes the
listeners' writes). `soma check` warns when no cell handles the event. Across
processes the same statement goes over the signal bus (`[peers]`), where it
is fire-and-forget:

```soma
// soma.toml
// [peers]
// exchange = "localhost:8082"

// Send (goes to all peers):
signal order(map("ticker", "BTC", "qty", 1))
// or:
emit trade(fill_data)

// Receive (auto-dispatched from bus):
on trade(data: Map) {
    record_fill(data)
}
```

## File I/O

```soma
let content = read_file("data.txt")
write_file("output.txt", content)
let rows = read_csv("data.csv")       // list of maps, auto-typed
write_csv("out.csv", rows)            // list of maps → CSV (headers from first row)
let tpl = load("page.html")           // read file (aliases: include, load_template)
let s = load("page.html", "k", v)     // read + replace {k} placeholders with v
let files = read_files("dir", 100)        // first N files → list of {path, content}
let files = par_read_files("dir", 100)    // parallel version (threaded)
let counts = word_count(text)             // map of word → count (lowercased; also takes a list)
let counts = par_word_count(files)        // parallel version (threaded)
```

## Templates

A template is a string with `{name}` placeholders. In a string literal, `{…}`
is interpolation, so write the placeholder with doubled braces: the literal
`"Hello, {{name}}!"` is the text `Hello, {name}!`, which `render` fills.

```soma
let tpl = "Hello, {{name}}!"              // the text: Hello, {name}!
let s = render(tpl, "name", "Ada")        // "Hello, Ada!"
let s = render_each(rows, "<li>{{n}}</li>")   // the template once per map in the list, joined
```

Writing `"Hello, {name}!"` instead is error E0011: `name` is read as a
variable of the handler.

## Time

```soma
let ts = now()                // unix timestamp (seconds)
let ms = now_ms()             // milliseconds
let today = today()           // "2026-03-29"
let formatted = format_date(ts) // "2026-03-29"
sleep(100)                    // pause 100 milliseconds
```

## Verification

```soma
// soma.toml
// [verify]
// cells = ["Order"]                  # optional: which machines these apply to
// deadlock_free = true
// eventually = ["settled", "cancelled"]
// never = ["invalid"]
// always = ["open", "closed"]        # the machine is only ever in one of these
//
// [verify.after.sent]
// eventually = ["filled", "rejected"]
// [verify.before.filled]
// requires = ["sent"]                 # requires_all = [...] for several
// (an unknown key is an error; --strict turns every ⚠ into a failure)

// Run: soma verify app.cell
```

## Face contracts (compile-time checked)

```soma
cell API {
    face {
        signal create(name: String) -> Map    // MUST have matching handler
        signal delete(id: String)              // MUST have matching handler
        promise all_persistent                 // structural check: all_persistent,
                                               // all_encrypted, all_consistent,
                                               // has_memory, has_face, has_signals,
                                               // has_auth — any other name is refused
        promise "human-readable description"   // a note (not checked)
    }
    // Missing handler for 'delete' → compile error
}
```

## Tests

```soma
cell test MathTests {
    rules {
        assert 1 + 1 == 2
        assert len("hello") == 5
        assert round(3.7) == 4
    }
}
// Run: soma test file.cell
```

## Multi-file projects

```
project/
    app.cell          // main file
    lib/
        helpers.cell  // use lib::helpers
        scoring.cell  // use lib::scoring
    soma.toml         // config + peers + verify
```

```soma
// app.cell — `use` paths are resolved from the project root (the entry file's
// directory, else the nearest soma.toml): lib/scoring.cell says `use lib::helpers` too
use lib::helpers
use lib::scoring

cell App {
    on run() {
        let result = helper_function()   // from helpers.cell
    }
}
```

## Skeleton and flesh

For anything bigger than one file, design the STRUCTURE before writing a
body. A `skeleton` is a cell without handler bodies: memory, invariants,
state machines, and a face where each signal carries its **frame** — what
its body may read, write, call, emit, and which machine edges it may take.
The bodies come afterwards, in `flesh` blocks, and `soma check` refuses a
body that does anything its frame does not say.

```soma
// app.cell — the skeleton
use lib::orders                       // the flesh lives in lib/orders.cell

skeleton Stock {
    memory {
        items: Map<String, Int> [persistent]
        invariant items >= 0
    }
    face {
        signal level(sku: String) -> Int        reads items
        signal take(sku: String, n: Int) -> Bool
            requires n > 0
            writes items
            calls level
    }
}

skeleton Orders {
    memory { log: Map<String, String> [persistent] }
    state flow {
        initial: placed
        placed -> packed
        placed -> cancelled
        packed -> shipped
    }
    face {
        signal place(id: String, sku: String) -> String
            writes log
            moves placed -> packed
            calls Stock.take
        signal cancel(id: String) -> String     moves placed -> cancelled
        signal ship(id: String) -> String       moves packed -> shipped
        signal status(id: String) -> String     reads flow
        signal quote(n: Int) -> Int             // no clause: a pure function of n
    }
}
```
```soma
// lib/orders.cell — the flesh: `on` handlers and nothing else
flesh Stock {
    on level(sku) { return items.get(sku) ?? 0 }       // types come from the signal
    on take(sku, n) {
        let have = level(sku)
        if have < n { return false }
        items.set(sku, have - n)
        return true
    }
}

flesh Orders {
    on place(id, sku) {
        if !take(sku, 1) { return "no stock" }
        transition(id, "placed", "packed")
        _note(id, sku)
        return "packed"
    }
    on _note(id: String, sku: String) { log.set(id, sku) }   // a private helper: `_name`, typed
    on cancel(id) { transition(id, "placed", "cancelled")  return "cancelled" }
    on status(id) { return get_status(id) }
    on quote(n) { return n * 3 }
    // no `on ship`: it is a HOLE
}
```

The frame, clause by clause (after the return type and any `requires` /
`ensures`; several on one line or one per line):

| Clause | Grants |
|---|---|
| `reads a, b` | reading memory slots `a`, `b`; a machine name (`reads flow`, `reads Cell.flow`) grants `get_status` / `has_state` / `valid_transitions` |
| `writes a` | writing — and reading — slot `a` |
| `moves s -> t, u -> v` | taking those edges (and reading the machine). `moves Cell.machine: s -> t` for another cell's machine; `moves * -> t` any edge into `t`; `moves * -> *` any edge (a `transition(id, target)` whose target is computed). `transition(id, "t")` without a source takes whichever edge into `t` the instance is on: the frame must list them ALL — or the body names the one it means, `transition(id, "s", "t")` |
| `calls f, Cell.g, think` | calling signal `f` of the same cell, signal `g` of `Cell`, and builtins that have an effect or an answer that varies (`think`, `now`, `random`, `http_get`, `set_budget`, `next_id`, … — the ✗ ones of `soma docs builtins`, plus the effectful ones) |
| `emits s` | `emit s(…)`. An emit runs every handler `on s` of the program: a listener that is a signal answers for what it does with its own frame; a private helper cannot listen (emitting `_helper` is refused) |

- **The frame is closed.** No clause grants nothing: a signal without one
  is a pure function of its parameters. Pure builtins are always free.
- **Frames are not transitive.** `calls Stock.take` does not need
  `writes items`: `take` has its own frame.
- **Only a named source pins an edge.** `transition(id, "s", "t")` is the
  edge `s -> t`, and the run refuses it from any other state. What a body
  works out for itself (`if get_status(id) == "s" { transition(id, "t") }`)
  is not evidence: without the source, every edge into `t` must be in the frame.
- **An impure lambda is written where it runs**: as the direct argument of
  a builtin that applies it at once (`xs.map(x => items.set(x, 0))`). Bound
  to a name, stored, passed to a signal or returned, a lambda must be pure
  — it would run later, in the cell of whoever calls it. The run holds the
  same line for every program, checked or not: a lambda called outside the
  cell that wrote it may only compute (kind `lambda` otherwise).
- **A helper** is an `on _name(…)` in the flesh that the face does not
  declare (leading underscore, typed parameters). It is private — never
  routed, never callable from another cell — and what it does counts
  against every signal that calls it.
- **A hole** is a signal no flesh fills yet. `check` passes and counts
  them; a call of one fails with kind `not_implemented`. `soma verify`
  reads a hole as its FRAME — the body that may take every edge in
  `moves`, write anything to `writes`, call everything in `calls` — so a
  `✓` on a skeleton holds for every flesh that conforms. What a hole's
  frame could break is `⚠ open obligation` (a `[verify.before]` rule) or
  `⚠ runtime-checked` (an invariant on a slot it may write), never `✓`;
  termination and think-isolation are judged when the bodies exist. The
  verdict is `VERIFY OK (skeleton — the holes above are open obligations)`.
- **Rules between machines over different ids**: `via = "Ordo.consult_of"`
  in a `[verify.before."Ordo.delivered"]` table — the required states are
  those of the instance the target's instance names in that slot (written
  once, when the entry is created, never deleted: `verify` checks it).
- **A rule on an edge, in the frame**: `moves drafted -> delivered when
  Consult.done [|| …] [via consult_of]` — judged by `verify` on the bodies
  and on the holes; the brief prints it, the lock holds it.
- **A comment changed after the freeze** is a warning of `soma check`;
  `--amend` records it.
- **Say what each signal is for.** A `//` comment above a signal (or at
  the end of its line), on a slot, on an edge, above the skeleton: the
  brief carries them, and they are the only place the design says what a
  body must compute and what its answer means. Prefer a `cell type` over
  `-> Map` for an answer with a shape: the brief prints its variants.
- A `skeleton` may hold `const`, `scale`, `runtime`, `interior`; an
  `every` / `after` block in it only calls signals (`every 5s { tick() }`
  — the work, and its frame, are in `signal tick()`). A flesh reads its
  skeleton's constants.
- `cell` is unchanged: a skeleton and its flesh in one, with open frames.
  A program may mix both.

```
soma skeleton app.cell                  # the whole map: structure + frames, no bodies (works on plain cells too: frames inferred)
soma skeleton app.cell --index          # a large program: one line per cell (signals, holes, machine, its comment), then who calls whom
soma skeleton app.cell Orders           # one cell of the map, with its comments and who calls each signal from outside
soma skeleton app.cell Orders.place     # the BRIEF for one signal — enough to write its body without opening another file:
                                        #   the comments written for it, its slots (comments, invariants), the cell's
                                        #   constants, the types it names, each machine it touches (every edge), the
                                        #   signature, comment, frame and contract of what it may call, who calls it
soma skeleton app.cell Orders.place --refs [--json]   # where it is declared, where its body is, who calls it — program AND tests — as file:line
soma rename   app.cell Orders.place submit [--dry-run]   # the declaration, the body, every call, frame clause and test; an event is renamed in every cell that hears it
soma check .                            # the project gate: the entry file and every test file (parts are checked through the entry)
soma next     app.cell [--json]         # the ONE thing to do now, or `complete`; exit 3: all that is left waits for the owner
soma next     app.cell --list [--json]  # signals with no body yet, numbered in the order to write them (callees first)
soma fill     app.cell Orders.place     # write that one body (on stdin); it comes back checked
soma verify   app.cell --summary        # only the ✗ and ⚠ lines, the count of ✓, the holes, the verdict
soma skeleton app.cell --split > new.cell    # rewrite existing cells as skeleton + flesh, bodies unchanged
soma skeleton app.cell --freeze         # the owner's gesture — write skeleton.lock: every command that loads the program then refuses a change
                                        #   to a skeleton (interior ones too), a cell added that moves one of their
                                        #   machines, or a change to soma.toml's [verify] tables — and names the signal.
                                        #   The lock holds for any file of its directory; one that cannot be read is an error
soma skeleton app.cell --amend          # the owner's too: accept a structural change on purpose (prints the difference)
soma module                             # under several laws: each law, what it owns, exports, uses; the order; the defects
soma module   app.cell Invoice          # all there is to read to work in ONE module; `--frontier`: what others use of it
soma module   --graph [--json]          # what the laws declare beside what the skeleton shows, and an order of work
soma review   app.cell "ID"             # the page of one rule for a reader; `--verdict … --because "…"` keeps the verdict
soma skeleton app.cell --freeze --module Invoice   # freeze the skeletons of ONE law, after the laws it depends on (a cycle
                                        #   together); the others stay open. It names what is frozen with them: the signals
                                        #   of a law not frozen, those under no law. `--freeze` alone completes the lock
soma check    app.cell --target native [--json]    # route by route, what a strict native build would compile and what stops it (a report)
soma init --skeleton myapp              # a starter laid out this way, with one hole
```

The program is found when no file is named (the `entry` of soma.toml). An
agent may work in a ROLE — `soma --role chair …`: it sees the commands of
its role, the others and the owner's gestures (`--lock`, `--freeze`,
`--amend`) are refused, and every answer starts with its verdict and ends
with `next:` — the command to run — or `stop`. `--budget N` and `--full`
bound or lift the length of an answer. `soma docs roles`.

The loop for a large program: write the skeletons → `soma check` (every
frame names things that exist; an edge no signal moves, a slot no signal
writes are warnings) → `soma verify` (lifecycles proven before any body
exists) → `--freeze` → then for each line of `soma next --list`: read its brief,
write that one body, `soma check`. You never need another cell's bodies in
context: the brief is the whole contract. What `check` says when a body
leaves its frame:

```
error: `Orders.place` writes `log`, outside its frame (no `writes`) — if the design means it,
       add it to `signal place` in `skeleton Orders`: `writes log`
```
Fix the body — or, when the design itself is wrong, change the skeleton
and `--amend` (the owner's: in role `chair`, stop and report it). Do not widen a frame just to make an error go away: a
frame wider than its body is a warning.

## Common patterns

```soma
// CRUD web app
cell App {
    memory { items: Map<String, String> [persistent, consistent] }

    on request(method: String, path: String, body: String) {
        if method == "POST" && path == "/api/items" {
            let data = from_json(body)
            let id = to_string(next_id())
            items.set(id, to_json(data |> with("id", id)))
            return data |> with("id", id)
        }
        match path {
            "/api/items" -> items.values |> map(s => from_json(s))
            _ -> response(404, map("error", "not found"))
        }
    }
}

// Data pipeline
cell Pipeline {
    on run() {
        let data = read_csv("input.csv")
        let result = data
            |> filter(s => s.score > 50)
            |> sort_by("score", "desc")
            |> top(10)
        print(result)
    }
}

// Real-time with state machine
cell OrderSystem {
    memory { orders: Map<String, String> [persistent, consistent] }
    state order { initial: pending  pending -> validated  validated -> shipped  * -> cancelled }
    every 30s { check_stale_orders() }

    on create(data: Map) {
        let id = to_string(next_id())
        orders.set(id, to_json(data |> with("id", id) |> with("status", "pending")))
        return map("id", id)
    }

    on advance(id: String, target: String) {
        return transition(id, target)
    }

    on check_stale_orders() {
        for id in orders.keys() {
            if get_status(id) == "pending" { transition(id, "cancelled") }
        }
    }
}
```

## Linear algebra & risk (`linalg`)

Quantum-inspired sublinear linear algebra (Tang et al.) plus
Bouchaud-Potters covariance cleaning and risk metrics. Every builtin
takes an options Map carrying explicit sample / iteration / dimension
bounds — `soma check` reads them and proves closed-form runtime.

### Matrix constructors

```soma
// Most readable for hand-written matrices
let A = matrix("1 2 3; 4 5 6")          // 2×3, MATLAB-style; ';' rows, ws/',' entries

// When you have row vectors in hand
let B = rows(list(1.0, 2.0), list(3.0, 4.0))

// Column-major constructor (transposes)
let C = cols(list(1.0, 2.0), list(3.0, 4.0))

// Reshape a flat list
let D = mat(2, 3, list(1.0, 2.0, 3.0, 4.0, 5.0, 6.0))

// Standard constructors
let I = eye(3)                          // 3×3 identity
let Z = zeros(2, 4)                     // 2×4 zeros
let O = ones(3, 3)                      // 3×3 ones
let G = diag(list(1.0, 2.0, 3.0))       // 3×3 diagonal
```

### Sublinear sampling (Tang)

Build the BST-backed `Sampled` handle once; pay O(log n) per sample
thereafter.

```soma
let A = to_sampled(dense, map("max_rows", 1000, "max_cols", 50))
// A is a handle: { __sampled__, rows, cols, fro_norm, kind: "sampled" }

let s   = sample_row(A)                       // O(log m) ℓ²-norm row sample
let isr = importance_sample_rows(A, map("samples", 50))
let svd = svd_lowrank(A, map(
    "row_samples", 100, "col_samples", 50, "rank", 10, "max_dim", 1000
))
let fit = regress_sgd(A, b, map(
    "eps", 0.01, "lambda", 0.1, "max_iter", 10000, "max_dim", 1000
))

drop_sampled(A)                               // free the registry entry
```

All four algorithms accept either a sampled handle or a dense
`List<List<Float>>` transparently.

### Covariance cleaning (Bouchaud-Potters)

Replace the noise-bulk eigenvalues of a sample covariance with their
RMT-shrunk versions. Drastically improves out-of-sample portfolio
optimization in any regime where N (assets) is comparable to T
(observations).

```soma
let cov = clean_covariance(returns, map(
    "method", "rie",          // "rie" | "clip" | "raw"
    "eta", 0.1,               // Stieltjes regularizer
    "center", true,
    "max_assets", 500,
    "max_obs", 1000
))
// cov.matrix is the cleaned N×N matrix; cov.eigenvalues_clean is the spectrum.
```

### Market impact (Bouchaud square-root law)

```soma
let imp = impact_sqrt(qty, daily_volume, sigma, map("Y", 1.0))
// imp.bps is the expected slippage in basis points.
ensure imp.bps <= max_slippage_bps    // compile-time pattern, runtime check
```

### Risk metrics

```soma
let var95 = var_historical(returns, map("alpha", 0.95, "max_obs", 250))
let es95  = expected_shortfall_historical(returns, map("alpha", 0.95))
let varg  = var_gaussian(returns, map("alpha", 0.95))   // for comparison
let q     = quantile(returns, 0.05)                      // empirical quantile
```

Historical estimators make no distributional assumption — the
Bouchaud-Potters baseline for fat-tailed markets.

### Verified pre-trade pattern

```soma
on submit(qty: Float, vol: Float, sigma: Float, hist: List<Float>) {
    let imp = impact_sqrt(qty, vol, sigma, map())
    ensure imp.bps <= 30.0                          // 30bps slippage cap

    let var = var_historical(hist, map("alpha", 0.99, "max_obs", 250))
    ensure var <= 0.05                              // 99%-VaR cap of 5%

    emit place_order(qty)
}
```

Wrap the `submit` call in `try { ... }` from the caller to catch the
ensure-failure as a structured error and reject the order. See
`examples/risk_check.cell` for a complete demo with budget proof.
