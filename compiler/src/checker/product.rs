//! 3.0 (B2): model checking over the PRODUCT of the program's machines.
//!
//!     [verify.before."Pay.paid"]
//!     requires = ["Approval.signed_off"]
//!
//! A property that names states of two cells cannot be read off either
//! machine: it is a fact about what the handlers do. Here one instance id is
//! followed through every machine at once. A product state is the state of
//! that id in each machine, plus which of the required states it has been
//! in. A step is one handler invocation — atomic: it applies every
//! `transition()` it makes, through the handlers it calls in any cell, the
//! listeners of what it emits and the tools its model may call, or it fails
//! and nothing moves. The search runs every entry point from every reachable
//! product state.
//!
//! What is abstracted, always towards MORE behaviours (so a `✓` holds for
//! the program, and a `✗` may name a path the data would never take):
//! - a condition is taken both ways, unless it compares `get_status(id)`
//!   with a state;
//! - an id is the followed one or another one, both tried — the same
//!   variable is the same id throughout one invocation;
//! - a guard on an edge may hold or not (unless `assuming` refutes it);
//! - a `[task]` handler commits step by step and other invocations run in
//!   between: each of its transitions is a step of its own;
//! - a loop body, a lambda, a tool runs any number of times.
//!
//! The search is exhaustive or it is refused: past `LIMIT` product states
//! the property fails with the count, it is not truncated.

use crate::ast::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::rc::Rc;

/// How deep handler calls are followed. (12 until 3.2.6: a program of twenty
/// subsystems behind a gateway nests 23 deep, and a call is now answered
/// from what it gave before — a deep chain costs what its handlers cost.)
const DEPTH: usize = 40;

/// The published bound on explored product states.
pub const LIMIT: usize = 200_000;

struct Machine {
    cell: String,
    name: String,
    states: Vec<String>,
    initial: usize,
    /// the address of the cell that declares it (two cells may share a name)
    owner: usize,
    /// (from, to) → the edge's effect statements
    edges: HashMap<(usize, usize), Rc<Vec<Spanned<Statement>>>>,
}

/// `cur[m]` for each machine, and the required states seen so far (a bit each).
/// (a search is over 12 machines at most: see `attempt`)
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
struct Abs { cur: [u8; 12], seen: u64 }

/// A state in the middle of a handler: the id choices made so far.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Exec { st: Abs, bind: Bind }

/// The id choices of a state: key → "it is the followed id" (or the outcome
/// of a `try`). A key is a text (`e:id`, `l:x:/12:340`, `§link:e:id`…); the
/// states hold its number — a search copies and compares millions of these.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
struct Bind(Vec<(u32, bool)>);

impl Bind {
    fn at(&self, k: u32) -> Result<usize, usize> { self.0.binary_search_by_key(&k, |e| e.0) }
    fn get(&self, k: u32) -> Option<bool> { self.at(k).ok().map(|i| self.0[i].1) }
    fn contains_key(&self, k: u32) -> bool { self.at(k).is_ok() }
    fn insert(&mut self, k: u32, v: bool) { match self.at(k) { Ok(i) => self.0[i].1 = v, Err(i) => self.0.insert(i, (k, v)) } }
    fn remove(&mut self, k: u32) -> Option<bool> { self.at(k).ok().map(|i| self.0.remove(i).1) }
}

thread_local! {
    /// The keys of the search this thread is running: text ↔ number. Emptied
    /// when a search starts and when it ends (`attempt`).
    static KEYS: std::cell::RefCell<(HashMap<Rc<str>, u32>, Vec<Rc<str>>)> = std::cell::RefCell::new(Default::default());
}

/// The number of a key.
fn kid(text: &str) -> u32 {
    KEYS.with(|k| {
        let mut k = k.borrow_mut();
        if let Some(n) = k.0.get(text) { return *n; }
        let (n, t): (u32, Rc<str>) = (k.1.len() as u32, Rc::from(text));
        k.1.push(t.clone());
        k.0.insert(t, n);
        n
    })
}

/// An id key: `Some(n)`, n the number of its `§link:` key when that one exists
/// (`None` for the keys that are no id choice: `§…`, the outcome of a `try`).
fn id_key(k: u32) -> Option<Option<u32>> {
    KEYS.with(|t| {
        let t = t.borrow();
        let text = &t.1[k as usize];
        if text.starts_with('§') || text.starts_with("ok:") || text.starts_with("either:") { return None; }
        Some(t.0.get(format!("§link:{}", text).as_str()).copied())
    })
}

/// Two states that differ only in "this id is the followed one" / "it is
/// not" are the one state where that is not decided: undecided, the next
/// read of the id decides it both ways, and nothing else reads it. A handler
/// that reads the status of seven ids it does not move held each state 128
/// times. (Not where the instance the id NAMES was decided: `split` reads
/// that to decide the id.)
fn undecide(states: &mut Set) {
    if states.len() < 64 { return; }
    // (a state's print: its twin on a key has the print one term away — most
    // states have no twin, and are not copied to find that out)
    fn term(k: u32, v: bool) -> u64 { (((k as u64) << 1 | v as u64) + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(k % 63) }
    fn print(x: &Exec) -> u64 {
        let st = x.st.cur.iter().fold(x.st.seen, |a, c| (a.rotate_left(5) ^ *c as u64).wrapping_mul(0x517c_c1b7_2722_0a95));
        x.bind.0.iter().fold(st, |a, (k, v)| a.wrapping_add(term(*k, *v)))
    }
    let mut ids: HashMap<u32, Option<Option<u32>>> = HashMap::new();
    loop {
        let prints: HashSet<u64, std::hash::BuildHasherDefault<Quick>> = states.iter().map(print).collect();
        let mut pairs: Vec<(Exec, u32)> = Vec::new();
        for x in states.iter() {
            let mine = print(x);
            for (k, v) in &x.bind.0 {
                if !*v { continue; }
                if !prints.contains(&mine.wrapping_sub(term(*k, true)).wrapping_add(term(*k, false))) { continue; }
                let Some(named) = *ids.entry(*k).or_insert_with(|| id_key(*k)) else { continue };
                if named.is_some_and(|n| x.bind.contains_key(n)) { continue; }
                let mut twin = x.clone();
                twin.bind.insert(*k, false);
                if states.contains(&twin) { pairs.push((x.clone(), *k)); break; }
            }
        }
        if pairs.is_empty() { return; }
        for (mut x, k) in pairs {
            let mut twin = x.clone();
            twin.bind.insert(k, false);
            // (one of the two may have been joined on another key in this turn)
            if !states.contains(&x) || !states.contains(&twin) { continue; }
            states.remove(&x);
            states.remove(&twin);
            x.bind.remove(k);
            states.insert(x);
        }
    }
}

/// `states` without the keys whose text `gone` names (asked once per key).
fn without(states: Set, gone: impl Fn(&str) -> bool) -> Set {
    let mut known: HashMap<u32, bool> = HashMap::new();
    states.into_iter().map(|mut s| {
        s.bind.0.retain(|(k, _)| !*known.entry(*k).or_insert_with(|| KEYS.with(|t| gone(&t.borrow().1[*k as usize]))));
        s
    }).collect()
}

type Set = BTreeSet<Exec>;

/// `more` added to `into`. (A chain of `else if` hands the states that left
/// it up through every level: added one by one each time, a hundred levels
/// re-sorted the same states a hundred times.)
fn join(into: &mut Set, mut more: Set) {
    if more.is_empty() { return; }
    if into.is_empty() { *into = more; return; }
    if more.len() > into.len() { std::mem::swap(into, &mut more); }
    if more.len() * 8 < into.len() { into.extend(more); } else { into.append(&mut more); }
}

struct Property {
    label: String,
    target: (usize, usize),
    /// bits of `seen`: one of them (any) or each of them (all)
    needs: Vec<u32>,
    all: bool,
    /// `while`: (machine, state) pairs — each machine named must BE in one
    /// of its states when the target is entered. Empty for a `requires`.
    now: Vec<(usize, usize)>,
    /// only the entries into the target from this state (a frame's edge)
    from: Option<usize>,
}

struct Frame<'a> {
    cell: &'a CellDef,
    /// variable → the key of the id it holds
    env: Rc<HashMap<String, String>>,
    uid: Rc<str>,
    depth: usize,
    /// variable → the status it was given (`let s = get_status(id)`, or
    /// through a getter): machine, id key, `??` fallback. Kept only until
    /// the next statement that calls anything.
    status: Rc<HashMap<String, StatusRead>>,
    /// variable → the texts it was given by an `if` expression, each with the
    /// condition it was given under (`None`: the last `else`). Kept while the
    /// statuses its conditions read are: `let to = if e == "a" { "x" } else
    /// { "" }`, then `to == "x"`, is `e == "a"`.
    derived: Derived,
}

/// variable → its arms (condition, text), and the texts it is known not to
/// be where the search stands: past `require to != ""`, inside `if to == "x"`
/// or its `else`.
type Derived = Rc<HashMap<String, Rc<(Vec<(Option<Expr>, String)>, Vec<String>)>>>;

/// A status read: machine, id key, `??` fallback — and the texts it may answer
/// instead (a getter that returns `"unknown"` for an id it has no entry of).
type StatusRead = (usize, String, Option<String>, Vec<String>, Known);

/// What the handler has established of a value it holds: each (texts, is) —
/// the value is one of the texts, or none of them.
type Known = Vec<(Vec<String>, bool)>;
fn allowed(known: &Known, value: Option<&str>) -> bool {
    known.iter().all(|(texts, is)| value.map_or(!*is, |v| texts.iter().any(|t| t == v) == *is))
}

/// `get_status(id)` or `get_status(id) ?? "state"`: the id, and the fallback.
fn status_read(e: &Expr) -> Option<(&Spanned<Expr>, Option<&str>)> {
    match e {
        Expr::FnCall { name, args } if name == "get_status" && args.len() == 1 => Some((&args[0], None)),
        Expr::FnCall { name, args } if name == "_coalesce" && args.len() == 2 => match (&args[0].node, &args[1].node) {
            (Expr::FnCall { name, args: inner }, Expr::Literal(Literal::String(f))) if name == "get_status" && inner.len() == 1 => Some((&inner[0], Some(f.as_str()))),
            _ => None,
        },
        _ => None,
    }
}

/// A constraint as the condition it states, where it is one (`!a`, `a == b`, `a && b`, `a || b`).
fn as_condition(c: &Constraint) -> Option<Expr> {
    let at = |e: Expr| Box::new(Spanned::new(e, Span { start: 0, end: 0 }));
    Some(match c {
        // (`require f(x) else …` is the comparison `f(x) == true`)
        Constraint::Comparison { left, op: CmpOp::Eq, right } if matches!(right.node, Expr::Literal(Literal::Bool(true))) => left.node.clone(),
        Constraint::Comparison { left, op, right } => Expr::CmpOp { left: Box::new(left.clone()), op: *op, right: Box::new(right.clone()) },
        Constraint::Not(a) => Expr::Not(at(as_condition(&a.node)?)),
        Constraint::And(a, b) => Expr::BinaryOp { left: at(as_condition(&a.node)?), op: BinOp::And, right: at(as_condition(&b.node)?) },
        Constraint::Or(a, b) => Expr::BinaryOp { left: at(as_condition(&a.node)?), op: BinOp::Or, right: at(as_condition(&b.node)?) },
        _ => return None,
    })
}

/// `if … { return "text" }` with no `else`: the text.
fn early_text(st: &Spanned<Statement>) -> Option<String> {
    let Statement::If { then_body, else_body, .. } = &st.node else { return None };
    let ([only], true) = (then_body.as_slice(), else_body.is_empty()) else { return None };
    match &only.node {
        Statement::Return { value } => match &value.node {
            Expr::Literal(Literal::String(t)) if super::desugar::segments(t).is_empty() => Some(t.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// `if … { return false }` with no `else`.
fn early_false(st: &Spanned<Statement>) -> bool {
    let Statement::If { then_body, else_body, .. } = &st.node else { return false };
    let ([only], true) = (then_body.as_slice(), else_body.is_empty()) else { return false };
    matches!(&only.node, Statement::Return { value } if matches!(value.node, Expr::Literal(Literal::Bool(false))))
}

/// Does `st` call anything (a handler, a builtin, a method, an emit)?
fn calls_something(st: &Spanned<Statement>) -> bool {
    let mut hit = false;
    let one = std::slice::from_ref(st);
    super::literals::for_each_expr(one, &mut |e| match e {
        Expr::FnCall { name, .. } if name == "_coalesce" => {}
        Expr::FnCall { .. } | Expr::MethodCall { .. } | Expr::Pipe { .. } => hit = true,
        Expr::Literal(Literal::String(s)) if !super::desugar::segments(s).is_empty() => hit = true,
        _ => {}
    });
    super::literals::for_each_stmt_deep(one, &mut |s| if matches!(s, Statement::Emit { .. } | Statement::MethodCall { .. }) { hit = true; });
    // (a match pattern's string calls too)
    super::literals::for_each_expr(one, &mut |e| if let Expr::Match { arms, .. } = e {
        for arm in arms { let mut texts = Vec::new(); super::desugar::pattern_texts(&arm.pattern, &mut texts); if texts.iter().any(|t| !super::desugar::segments(t).is_empty()) { hit = true; } }
    });
    hit
}

/// The variables assigned somewhere in `stmts`, at any depth.
fn assigned_in(stmts: &[Spanned<Statement>]) -> Vec<String> {
    let mut out = Vec::new();
    super::literals::for_each_stmt_deep(stmts, &mut |s| {
        if let Statement::Assign { name, .. } = s { if !out.contains(name) { out.push(name.clone()); } }
    });
    // …and inside a string's `{…}` (`"{id = other}"`): any `name =` there
    super::literals::for_each_expr(stmts, &mut |e| if let Expr::Literal(Literal::String(t)) = e {
        for seg in super::desugar::segments(t) {
            let b: Vec<char> = seg.chars().collect();
            for i in 0..b.len() {
                if b[i] == '=' && b.get(i + 1) != Some(&'=') && (i == 0 || !matches!(b[i - 1], '=' | '!' | '<' | '>')) {
                    let name: String = b[..i].iter().rev().skip_while(|c| c.is_whitespace()).take_while(|c| c.is_alphanumeric() || **c == '_').collect::<Vec<_>>().into_iter().rev().collect();
                    if !name.is_empty() && !out.contains(&name) { out.push(name); }
                }
            }
        }
    });
    out
}

/// The tuple-variant constructors of the program's types.
fn variant_names(program: &Program) -> HashSet<String> {
    let mut out = HashSet::new();
    for cell in super::names::collect_cells(program) {
        for s in &cell.sections {
            if let Section::Variants(v) = &s.node { for x in &v.variants { out.insert(x.node.name.clone()); } }
        }
    }
    out
}

/// The names a lambda binds: `x`, or the `a`, `b` of `(a, b) => …`.
fn lambda_params(param: &str) -> Vec<String> {
    param.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|p| !p.is_empty()).map(|p| p.to_string()).collect()
}

/// What a block gives: states that go on, states that returned, states that left a loop.
#[derive(Default)]
struct Flow { normal: Set, returned: Set, broke: Set, /// left by `continue`: they start the loop's next turn
    continued: Set }

struct Engine<'a> {
    cells: Vec<&'a CellDef>,
    machines: Vec<Machine>,
    /// owners (cell addresses) of the machines left out of this search (the
    /// cone of influence): their status is unknown, their transitions succeed
    sliced: HashSet<usize>,
    /// in a cone: the handlers ("Cell.handler") that may move a kept machine;
    /// a call of any other is skipped (it cannot change the state followed)
    prune: Option<HashSet<String>>,
    /// handler ("Cell.handler") → the machines of this search it may move, one
    /// bit each (what a status held in a variable does not outlive a call of)
    masks: HashMap<String, u16>,
    /// (machine, state) → bit of `seen`
    watched: HashMap<(usize, usize), u32>,
    props: Vec<Property>,
    /// property index → the entry that broke it (filled once)
    broken: BTreeMap<usize, String>,
    /// property index → where the move that broke it is written: the cell
    /// (by address) and the position of the `transition`
    site: BTreeMap<usize, (usize, usize)>,
    unsupported: Option<String>,
    /// (handler names, cell names) of the program: what a string's `{…}` is read with
    names: (HashSet<String>, HashSet<String>),
    /// `via`: the slot (cell, slot) an instance names the other instance in,
    /// and the machines that follow that other instance
    link: Option<(String, String)>,
    secondary: HashSet<usize>,
    /// edges taken so far by the search, and that count where the condition
    /// under `narrow` began
    moves: usize,
    /// `std.f(…)` under evaluation: f is the builtin, whatever handler bears the name
    forced: bool,
    /// tuple-variant constructors (`Opener(id)` builds a value, calls nothing)
    variants: HashSet<String>,
    /// addresses of the top-level cells (an `emit` from one of them is not
    /// delivered inside another cell's interior)
    top: HashSet<usize>,
    /// interior cell → its parent (by address)
    parent_of: HashMap<usize, usize>,
    /// states that left the handler (`return`) or a loop (`break`) from
    /// inside an expression — a `match` arm, an `if` expression: collected
    /// by the statement that holds the expression
    returned: Set,
    broke: Set,
    continued: Set,
    /// What the search asks at every statement it passes, answered once:
    /// the cell of a name, a cell's handler, the first handler of a name in
    /// the program, a cell's slots, what a statement calls and assigns, the
    /// expressions of a string's `{…}`. (Asked of the whole program each
    /// time, a search of Orbite spent most of its time looking names up.)
    cell_ix: HashMap<&'a str, &'a CellDef>,
    handler_ix: HashMap<usize, HashMap<&'a str, &'a OnSection>>,
    first_ix: HashMap<&'a str, (&'a CellDef, &'a OnSection)>,
    slots_ix: HashMap<usize, HashSet<String>>,
    facts: HashMap<usize, Rc<StmtFacts>>,
    segs: HashMap<(usize, usize, String), Rc<Vec<Spanned<Expr>>>>,
    /// (handler, the keys of its arguments, depth, state) → what the call gives
    summaries: QuickMap<(usize, Vec<u32>), Rc<std::cell::RefCell<Slot>>>,
    /// the literals and globals named since the run at hand began
    named: std::cell::RefCell<BTreeSet<u32>>,
    /// the deepest frame since the run at hand began
    deepest: std::cell::Cell<usize>,
    /// the keys of a call's arguments → their names in the callee
    renames: HashMap<Vec<u32>, Rc<std::cell::RefCell<Rename>>>,
}

/// A hash for small keys made of numbers (the tables of `Engine::call` are
/// asked once per state and per key at every call).
#[derive(Default, Clone, Copy)]
struct Quick(u64);
impl std::hash::Hasher for Quick {
    fn finish(&self) -> u64 { self.0 }
    fn write(&mut self, bytes: &[u8]) { for b in bytes { self.write_u64(*b as u64); } }
    fn write_u8(&mut self, n: u8) { self.write_u64(n as u64) }
    fn write_u32(&mut self, n: u32) { self.write_u64(n as u64) }
    fn write_usize(&mut self, n: usize) { self.write_u64(n as u64) }
    fn write_u64(&mut self, n: u64) { self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x517c_c1b7_2722_0a95); }
}
type QuickMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<Quick>>;

/// The prefixes a key may bear before the id it is about (`§link:ok:…`), and that id.
fn peel(key: &str) -> (&str, &str) {
    let mut rest = key;
    loop {
        let next = ["§", "either:", "ok:", "link:"].iter().find_map(|p| rest.strip_prefix(p));
        match next { Some(r) => rest = r, None => break }
    }
    (&key[..key.len() - rest.len()], rest)
}

/// A literal or a global: the same id wherever it is named.
fn global_base(base: &str) -> bool { base.starts_with("lit:") || base.starts_with("g:") }

/// The names a call gives the ids it hands over (see `Engine::call`).
struct Rename {
    /// the caller's id → its name in the callee
    bases: Vec<(String, String)>,
    /// per parameter, the key it holds in the callee
    canon: Vec<Option<String>>,
    there: QuickMap<u32, Seen>,
    back: QuickMap<u32, u32>,
}

impl Rename {
    /// A key of the caller, for the callee.
    fn to(&mut self, k: u32) -> Seen {
        if let Some(c) = self.there.get(&k) { return *c; }
        let text: Rc<str> = KEYS.with(|t| t.borrow().1[k as usize].clone());
        let (prefix, base) = peel(&text);
        let c = if global_base(base) { Seen::Global(kid(base)) } else {
            match self.bases.iter().find(|b| b.0 == base) { Some(b) => Seen::As(kid(&format!("{}{}", prefix, b.1))), None => Seen::Not }
        };
        self.there.insert(k, c);
        if let Seen::As(c) = c { self.back.insert(c, k); }
        c
    }
    /// A key the callee left, as the caller knows it.
    fn from(&mut self, c: u32) -> u32 {
        if let Some(k) = self.back.get(&c) { return *k; }
        let text: Rc<str> = KEYS.with(|t| t.borrow().1[c as usize].clone());
        let (prefix, base) = peel(&text);
        let k = match self.bases.iter().find(|b| b.1 == base) { Some(b) => kid(&format!("{}{}", prefix, b.0)), None => c };
        self.back.insert(c, k);
        k
    }
}

/// A key of the caller, for a callee: one it cannot read, one of an id it is
/// handed (under the callee's name for it), one of a literal or a global
/// (that id: read only by a callee that names it).
#[derive(Clone, Copy)]
enum Seen { Not, As(u32), Global(u32) }

/// What is known of a handler called with given arguments (see `Engine::call`).
#[derive(Default)]
struct Slot {
    /// the literals and globals a run of it has named: what it gives depends
    /// on the choices made for these, and for no other
    names: BTreeSet<u32>,
    /// state → what the call gives (where the nesting limit is not near)
    known: QuickMap<Exec, Rc<Summary>>,
    /// the same at a given depth, for a run that reached the limit
    deep: QuickMap<(usize, Exec), Rc<Summary>>,
}

/// What a handler gives from one state (see `Engine::call`).
struct Summary { /// it leaves the state as it was
    same: bool, /// how many calls deep it went
    height: usize, ends: Vec<Exec>, moves: usize, broke: Vec<(usize, (usize, usize))>, unsupported: Option<String> }

/// What `block` needs of a statement, whatever state it is run from.
struct StmtFacts {
    /// the machines (one bit each) the statement's head, and the statement, may move
    head_moves: u16, moves: u16, assigned: Vec<String>,
    /// the variables whose `.error` the statement reads, at any depth
    /// (`None`: it may read any — inside a string's `{…}`)
    errors: Option<Vec<String>>,
}

fn key_text(s: &str) -> String { format!("lit:{}", s) }

/// The names a text reads `.error` of (`"… {r.error}"`): added to `out`,
/// which becomes `None` — any name — where what precedes `.error` is not a name.
fn error_names(text: &str, out: &mut Option<Vec<String>>) {
    for (at, _) in text.match_indices(".error") {
        let name: String = text[..at].chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<Vec<_>>().into_iter().rev().collect();
        match out.as_mut() {
            Some(names) if !name.is_empty() => names.push(name),
            _ => { *out = None; return; }
        }
    }
}

/// The mark of a state that stands for both outcomes of a `try` (see `block`).
fn either_key(try_key: &str) -> String { format!("either:{}", try_key) }

/// The `ok:` keys `cond` reads: `p.error == ()` / `!= ()` of a variable of `frame`.
fn tries_read(cond: &Expr, frame: &Frame, out: &mut Vec<String>) {
    match cond {
        Expr::Not(i) => tries_read(&i.node, frame, out),
        Expr::BinaryOp { left, right, .. } => { tries_read(&left.node, frame, out); tries_read(&right.node, frame, out); }
        Expr::CmpOp { left, right, .. } => {
            if let (Expr::FieldAccess { target, field }, Expr::Literal(_)) = (&left.node, &right.node) {
                if let (true, Expr::Ident(v)) = (field == "error", &target.node) {
                    if let Some(k) = frame.env.get(v).filter(|k| k.starts_with("l:")) { out.push(format!("ok:{}", k)); }
                }
            }
            tries_read(&left.node, frame, out);
        }
        _ => {}
    }
}

/// Two states that differ only in the outcome of one `try` are one state
/// marked "either" again: what `if p.error != () { … }` told apart and both
/// branches left alike.
fn rejoin(states: &mut Set, key: &str) {
    let (key, either) = (kid(key), kid(&either_key(key)));
    let pairs: Vec<Exec> = states.iter().filter(|x| x.bind.get(key) == Some(true)).filter(|x| {
        let mut twin = (*x).clone(); twin.bind.insert(key, false); states.contains(&twin)
    }).cloned().collect();
    for mut x in pairs {
        states.remove(&x);
        x.bind.insert(key, false); states.remove(&x);
        x.bind.remove(key); x.bind.insert(either, true); states.insert(x);
    }
}

impl<'a> Engine<'a> {
    fn index(&mut self) {
        for c in self.cells.iter().copied() {
            self.cell_ix.entry(c.name.as_str()).or_insert(c);
            let own = self.handler_ix.entry(c as *const CellDef as usize).or_default();
            for s in &c.sections {
                if let Section::OnSignal(on) = &s.node {
                    own.entry(on.signal_name.as_str()).or_insert(on);
                    self.first_ix.entry(on.signal_name.as_str()).or_insert((c, on));
                }
            }
        }
    }

    fn cell(&self, name: &str) -> Option<&'a CellDef> { self.cell_ix.get(name).copied() }

    fn handler(&self, cell: &'a CellDef, name: &str) -> Option<&'a OnSection> {
        self.handler_ix.get(&(cell as *const CellDef as usize)).and_then(|h| h.get(name).copied())
    }

    /// The first handler of that name, in the program's order of cells.
    fn first(&self, name: &str) -> Option<(&'a CellDef, &'a OnSection)> { self.first_ix.get(name).copied() }

    fn is_slot(&mut self, cell: &CellDef, name: &str) -> bool {
        self.slots_ix.entry(cell as *const CellDef as usize).or_insert_with(|| super::frame::slots_of(cell)).contains(name)
    }

    /// The expressions of a string's `{…}`, parsed once (they are kept: what
    /// the search remembers of a statement is remembered by its address).
    fn seg_exprs(&mut self, text: &str, cell: &CellDef, span: Span) -> Rc<Vec<Spanned<Expr>>> {
        let key = (cell as *const CellDef as usize, span.start, text.to_string());
        if let Some(found) = self.segs.get(&key) { return found.clone(); }
        let parsed = Rc::new(super::desugar::segment_exprs(text, &self.names, cell).into_iter().map(|x| Spanned::new(x, span)).collect::<Vec<_>>());
        self.segs.insert(key, parsed.clone());
        parsed
    }

    fn stmt_facts(&mut self, st: &Spanned<Statement>, cell: &CellDef) -> Rc<StmtFacts> {
        let at = st as *const Spanned<Statement> as usize;
        if let Some(f) = self.facts.get(&at) { return f.clone(); }
        // a status held in a variable is not the status once its machine may have
        // moved: also WITHIN the statement that reads it (`if close(id) == "done" && s == "open"`)
        let head_moves = match &st.node {
            Statement::If { condition: h, .. } | Statement::While { condition: h, .. } | Statement::For { iter: h, .. } =>
                self.may_move(&Spanned::new(Statement::ExprStmt { expr: h.clone() }, st.span), cell),
            _ => self.may_move(st, cell),
        };
        let one = std::slice::from_ref(st);
        let mut errors = Some(Vec::new());
        super::literals::for_each_expr(one, &mut |e| match e {
            Expr::FieldAccess { target, field } if field == "error" => if let (Expr::Ident(v), Some(out)) = (&target.node, errors.as_mut()) { out.push(v.clone()); },
            Expr::Literal(Literal::String(t)) if t.contains(".error") => error_names(t, &mut errors),
            Expr::Match { arms, .. } => for arm in arms {
                let mut texts = Vec::new();
                super::desugar::pattern_texts(&arm.pattern, &mut texts);
                for t in &texts { error_names(t, &mut errors); }
            },
            _ => {}
        });
        let f = Rc::new(StmtFacts { head_moves, moves: self.may_move(st, cell), assigned: assigned_in(one), errors });
        self.facts.insert(at, f.clone());
        f
    }

    /// The machines (one bit each) a statement of `cell` may move.
    fn may_move(&self, st: &Spanned<Statement>, cell: &CellDef) -> u16 {
        const ALL: u16 = u16::MAX;
        let builtins = super::names::builtin_names();
        let of = |cell: &str, name: &str| self.masks.get(&format!("{}.{}", cell, name)).copied().unwrap_or(0);
        let named = |name: &str| self.cells.iter().filter(|c| self.handler(c, name).is_some()).fold(0u16, |m, c| m | of(&c.name, name));
        let known = |name: &str| self.first_ix.contains_key(name);
        // its own machine — and whatever the edge's effect does
        let own: u16 = match self.machines.iter().position(|m| m.owner == cell as *const CellDef as usize) {
            Some(m) if self.machines[m].edges.values().all(|e| e.is_empty()) => 1 << m,
            Some(_) => ALL,
            None => 0,
        };
        let mut hit = 0u16;
        let one = std::slice::from_ref(st);
        super::literals::for_each_expr(one, &mut |e| match e {
            Expr::FnCall { name, .. } if name == "_coalesce" => {}
            Expr::FnCall { name, .. } => {
                if name == "transition" { hit |= own; }
                else if OPAQUE.contains(&name.as_str()) { hit = ALL; }
                else if known(name) { hit |= named(name); }
                // a function value: it may be anything
                else if !builtins.contains(name.as_str()) && !self.variants.contains(name) { hit = ALL; }
            }
            Expr::MethodCall { target, method, .. } => {
                if method == "transition" { hit = ALL; }
                hit |= named(method);
                if let Expr::Ident(t) = &target.node { if self.cell(t).is_some() { hit |= of(t, method); } }
            }
            Expr::Pipe { .. } => hit = ALL,
            // a text's `{…}`: the handlers its words name — anything else it calls may be anything
            Expr::Literal(Literal::String(s)) => for seg in super::desugar::segments(s) {
                if !seg.contains('(') && !seg.contains("|>") { continue; }
                let mut rest = seg.as_str();
                while let Some(open) = rest.find('(') {
                    let word: String = rest[..open].chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<Vec<_>>().into_iter().rev().collect();
                    if word == "transition" || OPAQUE.contains(&word.as_str()) || seg.contains("|>") { hit = ALL; }
                    else if known(&word) { hit |= named(&word); }
                    else if !word.is_empty() && !builtins.contains(word.as_str()) && !self.variants.contains(&word) { hit = ALL; }
                    rest = &rest[open + 1..];
                }
                if seg.contains("|>") { hit = ALL; }
            },
            Expr::Match { arms, .. } => for arm in arms {
                let mut texts = Vec::new();
                super::desugar::pattern_texts(&arm.pattern, &mut texts);
                if texts.iter().any(|t| !super::desugar::segments(t).is_empty()) { hit = ALL; }
            },
            _ => {}
        });
        super::literals::for_each_stmt_deep(one, &mut |s| match s {
            Statement::Emit { .. } => hit = ALL,
            Statement::MethodCall { target, method, .. } => {
                if method == "transition" { hit = ALL; }
                hit |= named(method);
                if self.cell(target).is_some() { hit |= of(target, method); }
            }
            _ => {}
        });
        hit
    }

    /// The machine `transition()` / `get_status()` reach from `cell`: its
    /// own, or the program's only one.
    fn machine_of(&self, cell: &CellDef) -> Option<usize> {
        // by identity: an interior cell may bear the name of a top-level one
        let owner = cell as *const CellDef as usize;
        if self.sliced.contains(&owner) { return None; }
        // (the program's only machine — not the only one left by the cone)
        self.machines.iter().position(|m| m.owner == owner)
            .or_else(|| (self.machines.len() == 1 && self.sliced.is_empty()).then_some(0))
    }

    /// `branch`, unless evaluating the condition moved a machine: a status
    /// it read (or a variable holding one) was read BEFORE or AFTER that
    /// move, and the states at hand are those after it — nothing is
    /// narrowed then.
    fn narrow(&self, cond: &Expr, frame: &Frame<'a>, before: &BTreeSet<Abs>, after: Set, moves_before: usize) -> (Set, Set) {
        let now: BTreeSet<Abs> = after.iter().map(|x| x.st.clone()).collect();
        // (the count of edges taken, too: a round trip leaves the SET of states as it was)
        if *before != now || moves_before != self.moves { return (after.clone(), after); }
        self.branch(cond, frame, after)
    }

    fn key_of(&self, e: &Expr, at: Span, frame: &Frame) -> String {
        let key = self.key_at(e, at, frame);
        let base = peel(&key).1;
        if global_base(base) { self.named.borrow_mut().insert(kid(base)); }
        key
    }

    fn key_at(&self, e: &Expr, at: Span, frame: &Frame) -> String {
        match e {
            Expr::Ident(v) => frame.env.get(v).cloned().unwrap_or_else(|| format!("g:{}:{}", frame.cell.name, v)),
            // (`"{x}"` is computed: its text is not its value)
            Expr::Literal(Literal::String(s)) if super::desugar::segments(s).is_empty() => key_text(s),
            Expr::Literal(Literal::Int(n)) => key_text(&n.to_string()),
            // the link slot read in its cell: the instance that entry names
            Expr::MethodCall { target, method, args } if method == "get" && args.len() == 1 && self.is_link(&target.node, frame) =>
                format!("link:{}", self.key_of(&args[0].node, args[0].span, frame)),
            Expr::Index { target, index } if self.is_link(&target.node, frame) => format!("link:{}", self.key_of(&index.node, index.span, frame)),
            // `desk_de.get(id) ?? ""`: the same instance — the default stands
            // where the plain read gives `()`, for an id with no link either way
            Expr::FnCall { name, args } if name == "_coalesce" && args.len() == 2 && matches!(args[1].node, Expr::Literal(_))
                && matches!(&args[0].node, Expr::MethodCall { target, method, args: a } if method == "get" && a.len() == 1 && self.is_link(&target.node, frame)) =>
                self.key_of(&args[0].node, args[0].span, frame),
            // `to_string(id)` names the instance `id` names (`transition(5, …)` and
            // `get_status("5")` are one instance)
            Expr::FnCall { name, args } if name == "to_string" && args.len() == 1 && self.first(name).is_none()
                && matches!(&args[0].node, Expr::Ident(v) if frame.env.contains_key(v)) => self.key_at(&args[0].node, args[0].span, frame),
            // a computed id: its own value at each place it is written
            _ => format!("x:{}:{}", frame.uid, at.start),
        }
    }

    /// `id` or `to_string(id)` of a name `frame` has a key for: another name of that id.
    fn alias(&self, e: &Expr, frame: &Frame) -> bool {
        match e {
            Expr::Ident(v) => frame.env.contains_key(v),
            Expr::FnCall { name, args } => name == "to_string" && args.len() == 1 && self.first(name).is_none() && matches!(&args[0].node, Expr::Ident(v) if frame.env.contains_key(v)),
            _ => false,
        }
    }

    /// The status `e` reads, when it is one: `get_status(id)` (with or
    /// without `?? "state"`) in this cell, the same through a handler whose
    /// body is that one `return` (`Approval.status(id)`), or a variable just
    /// given one of these.
    fn status_of(&self, e: &Expr, frame: &Frame<'a>) -> Option<StatusRead> {
        if let Expr::Ident(v) = e { return frame.status.get(v).cloned(); }
        if let Some((id, fallback)) = status_read(e) {
            let m = self.machine_of(frame.cell)?;
            return Some((m, self.key_of(&id.node, id.span, frame), fallback.map(|f| f.to_string()), Vec::new(), Vec::new()));
        }
        // `to_string(status)` is the status
        if let Expr::FnCall { name, args } = e { if name == "to_string" && args.len() == 1 && self.first(name).is_none() { return self.status_of(&args[0].node, frame); } }
        self.deepest.set(self.deepest.get().max(frame.depth));
        if frame.depth >= DEPTH { return None; }
        let (cell, on, args): (&'a CellDef, &'a OnSection, &[Spanned<Expr>]) = match e {
            Expr::MethodCall { target, method, args } => match &target.node {
                Expr::Ident(c) if !frame.env.contains_key(c) => { let cell = self.cell(c)?; (cell, self.handler(cell, method)?, args) }
                _ => return None,
            },
            Expr::FnCall { name, args } => match self.handler(frame.cell, name) {
                Some(on) => (frame.cell, on, args),
                None if !super::names::builtin_names().contains(name.as_str()) => {
                    let (c, on) = self.first(name)?;
                    (c, on, args)
                }
                None => return None,
            },
            _ => return None,
        };
        if !crate::ast::accepted_arities(&on.params).contains(&args.len()) { return None; }
        // the getter: `return get_status(id)`, after any number of
        // `if … { return "text" }` — an id it knows nothing of answers a text
        // that is no status (`if seen.get(id) == () { return "unknown" }`)
        let (only, guards) = on.body.split_last()?;
        let Statement::Return { value } = &only.node else { return None };
        let mut alts: Vec<String> = Vec::new();
        let mut env = HashMap::new();
        for (i, p) in on.params.iter().enumerate() {
            let key = match args.get(i) { Some(a) => self.key_of(&a.node, a.span, frame), None => format!("x:{}:g{}p{}", frame.uid, only.span.start, i) };
            env.insert(p.name.clone(), key);
        }
        let mut inner = Frame { cell, env: Rc::new(env), uid: format!("{}/g{}", frame.uid, only.span.start).into(), depth: frame.depth + 1, status: Rc::default(), derived: Rc::default() };
        for g in guards {
            match &g.node {
                // (`let o = to_string(id)`: another name of the id)
                Statement::Let { name, value } if self.alias(&value.node, &inner) => {
                    let key = self.key_of(&value.node, value.span, &inner);
                    Rc::make_mut(&mut inner.env).insert(name.clone(), key);
                }
                // (`let st = get_status(id) ?? "new"`, answered at the end: `return st`)
                Statement::Let { name, value } if status_read(&value.node).is_some() => {
                    let read = self.status_of(&value.node, &inner)?;
                    Rc::make_mut(&mut inner.status).insert(name.clone(), read);
                }
                _ => alts.push(early_text(g)?),
            }
        }
        let mut read = self.status_of(&value.node, &inner)?;
        read.3.extend(alts);
        Some(read)
    }

    /// A lambda that may move a machine (it calls a handler, `transition`, an
    /// effect builtin, or emits), written where it does not run: bound to a
    /// name, returned, stored in a list or a record, handed to a handler.
    /// When it runs is then not known here, and the search says so instead
    /// of reading its body where it stands.
    fn kept_lambda(&mut self, e: &Expr) {
        self.scan_lambdas(e, false);
    }

    /// `direct`: `e` is the argument a builtin applies before it returns
    /// (`xs.map(HERE)`), the one place a lambda's body runs where it stands.
    fn scan_lambdas(&mut self, e: &Expr, direct: bool) {
        const RUNS: &[&str] = &["map", "filter", "find", "any", "all", "count", "reduce", "sort_by", "group_by", "min_by", "max_by", "sum_by"];
        match e {
            Expr::Lambda { .. } | Expr::LambdaBlock { .. } => {
                if !direct {
                    let mut moves = false;
                    super::literals::for_each_in_expr(e, &mut |x| match x {
                        Expr::FnCall { name, .. } if name == "_coalesce" => {}
                        Expr::FnCall { name, .. } if name == "transition" || name == "_std" || !super::names::builtin_names().contains(name.as_str())
                            || super::names::EFFECT_BUILTINS.contains(&name.as_str()) || self.names.0.contains(name) => moves = true,
                        // (a string's `{…}` may call anything)
                        Expr::Literal(Literal::String(t)) if !super::desugar::segments(t).is_empty() => moves = true,
                        Expr::MethodCall { method, .. } if self.names.0.contains(method) => moves = true,
                        Expr::MethodCall { target, method, .. } if method == "transition" || matches!(&target.node, Expr::Ident(c) if self.cell(c).is_some()) => moves = true,
                        _ => {}
                    });
                    super::literals::for_each_stmt_in_expr(e, &mut |st| if matches!(st, Statement::Emit { .. } | Statement::MethodCall { .. }) { moves = true; });
                    if moves {
                        self.unsupported.get_or_insert("a lambda that calls a handler or moves a machine is kept for later (bound to a name, returned, stored, or handed to a handler) — when it runs is not known: write it where it runs (`xs.map(x => …)`)".to_string());
                    }
                }
                match e {
                    Expr::Lambda { body, .. } => self.scan_lambdas(&body.node, false),
                    Expr::LambdaBlock { result, .. } => self.scan_lambdas(&result.node, false),
                    _ => {}
                }
            }
            Expr::FnCall { name, args } => {
                let handler = self.first(name).is_some();
                // (`map("f", z => …)` builds a Map: `map(xs, f)` runs f only over a visible list)
                let a_list = matches!(args.first().map(|a| &a.node), Some(Expr::ListLiteral(_)))
                    || matches!(args.first().map(|a| &a.node), Some(Expr::FnCall { name, .. }) if name == "list" || name == "range");
                let runs = RUNS.contains(&name.as_str()) && !handler && (name != "map" || (args.len() == 2 && a_list));
                for (i, a) in args.iter().enumerate() { self.scan_lambdas(&a.node, runs && i + 1 == args.len()); }
            }
            Expr::MethodCall { target, method, args } => {
                self.scan_lambdas(&target.node, false);
                let to_cell = matches!(&target.node, Expr::Ident(c) if self.cell(c).is_some());
                let runs = RUNS.contains(&method.as_str()) && !to_cell;
                for (i, a) in args.iter().enumerate() { self.scan_lambdas(&a.node, runs && i + 1 == args.len()); }
            }
            Expr::BinaryOp { left, right, .. } | Expr::CmpOp { left, right, .. } | Expr::Pipe { left, right } => { self.scan_lambdas(&left.node, false); self.scan_lambdas(&right.node, false); }
            Expr::Not(i) | Expr::Try(i) | Expr::TryPropagate(i) => self.scan_lambdas(&i.node, false),
            Expr::FieldAccess { target, .. } => self.scan_lambdas(&target.node, false),
            Expr::Index { target, index } => { self.scan_lambdas(&target.node, false); self.scan_lambdas(&index.node, false); }
            Expr::ListLiteral(items) => for it in items { self.scan_lambdas(&it.node, false); },
            Expr::Record { fields, .. } => for (_, v) in fields { self.scan_lambdas(&v.node, false); },
            Expr::Match { subject, arms } => {
                self.scan_lambdas(&subject.node, false);
                for arm in arms {
                    if let Some(g) = &arm.guard { self.scan_lambdas(&g.node, false); }
                    self.scan_lambdas(&arm.result.node, false);
                }
            }
            Expr::IfExpr { condition, then_result, else_result, .. } => {
                self.scan_lambdas(&condition.node, false);
                self.scan_lambdas(&then_result.node, false);
                self.scan_lambdas(&else_result.node, false);
            }
            _ => {}
        }
    }

    /// `split`, for machine `m`: with a link, the machines that follow the
    /// instance the target's instance names answer under their own binding
    /// (`§key`), and `link:k` IS that instance when `k` is the followed one.
    fn split_on(&self, states: &Set, key: &str, m: usize) -> (Set, Set) {
        if !self.secondary.contains(&m) { return self.split(states, key); }
        let skey = kid(&format!("§{}", key));
        let names = key.strip_prefix("link:").map(kid);
        let (mut yes, mut no) = (Set::new(), Set::new());
        for s in states {
            if let Some(k) = names {
                match s.bind.get(k) {
                    // the followed instance names the followed other: it IS it
                    Some(true) => { yes.insert(s.clone()); continue; }
                    Some(false) => {}
                    // undecided: decide `k` too, or a later "`k` is the followed one" would
                    // contradict a "this is not the instance it names" made here
                    None => {
                        let mut a = s.clone(); a.bind.insert(k, true); yes.insert(a);
                        let mut rest = s.clone(); rest.bind.insert(k, false);
                        match rest.bind.get(skey) {
                            Some(true) => { yes.insert(rest); }
                            Some(false) => { no.insert(rest); }
                            None => {
                                let mut b = rest.clone(); b.bind.insert(skey, true); yes.insert(b);
                                let mut c = rest; c.bind.insert(skey, false); no.insert(c);
                            }
                        }
                        continue;
                    }
                }
            }
            match s.bind.get(skey) {
                Some(true) => { yes.insert(s.clone()); }
                Some(false) => { no.insert(s.clone()); }
                None => {
                    let mut a = s.clone(); a.bind.insert(skey, true); yes.insert(a);
                    let mut b = s.clone(); b.bind.insert(skey, false); no.insert(b);
                }
            }
        }
        (yes, no)
    }

    /// The instance `k` names is `v` (the link was just written so, or a
    /// `require link.get(k) == v` passed): where `k` is the followed one, `v`
    /// is the followed other instance — a state that had decided it is not
    /// is no run.
    fn names(&self, states: Set, k: &str, v: &str) -> Set {
        let (followed, mut rest) = self.split(&states, k);
        let is_other = kid(&format!("§{}", v));
        for mut x in followed {
            if x.bind.get(is_other) == Some(false) { continue; }
            x.bind.insert(is_other, true);
            rest.insert(x);
        }
        rest
    }

    /// `slot.get(k)` / `slot[k]` of the link slot, read in its cell.
    fn is_link(&self, target: &Expr, frame: &Frame) -> bool {
        matches!((&self.link, target), (Some((c, sl)), Expr::Ident(t)) if t == sl && frame.cell.name == *c && !frame.env.contains_key(t))
    }

    /// Split `states` on whether `key` is the followed id.
    fn split(&self, states: &Set, key: &str) -> (Set, Set) {
        let (mut yes, mut no) = (Set::new(), Set::new());
        // (with a link: "the instance `key` names is not the followed other"
        // was decided — `key` cannot be the followed one then)
        let named = kid(&format!("§link:{}", key));
        let key = kid(key);
        for s in states {
            if !s.bind.contains_key(key) && s.bind.get(named) == Some(false) {
                let mut b = s.clone(); b.bind.insert(key, false); no.insert(b);
                continue;
            }
            match s.bind.get(key) {
                Some(true) => { yes.insert(s.clone()); }
                Some(false) => { no.insert(s.clone()); }
                None => {
                    let mut a = s.clone(); a.bind.insert(key, true); yes.insert(a);
                    let mut b = s.clone(); b.bind.insert(key, false); no.insert(b);
                }
            }
        }
        (yes, no)
    }

    /// `transition(id, target)` from `frame`'s cell.
    fn transition(&mut self, states: Set, id: &Spanned<Expr>, source: Option<&Expr>, target: &Expr, frame: &Frame<'a>, entry: &str) -> Set {
        let Some(m) = self.machine_of(frame.cell) else { return states };
        let key = self.key_of(&id.node, id.span, frame);
        let (hit, mut out) = self.split_on(&states, &key, m);
        let named = |e: &Expr| match e {
            Expr::Literal(Literal::String(s)) if super::desugar::segments(s).is_empty() => Some(s.clone()),
            // (a bare name is a state when it IS one: any other is a variable —
            // also where the environment is not known, after an `await`)
            Expr::Ident(v) if !frame.env.contains_key(v) && self.machines[m].states.iter().any(|s| s == v) => Some(v.clone()),
            _ => None,
        };
        let to: Option<usize> = named(target).and_then(|t| self.machines[m].states.iter().position(|s| *s == t)
            .or_else(|| self.machines[m].states.iter().position(|s| s.eq_ignore_ascii_case(&t))));
        let from: Option<usize> = source.and_then(named).and_then(|t| self.machines[m].states.iter().position(|s| *s == t));
        // a target that is not a literal: any edge out of the current state
        let targets: Vec<usize> = match (to, named(target)) {
            (Some(t), _) => vec![t],
            (None, Some(_)) => vec![],                       // a literal no state has: the call fails
            (None, None) => (0..self.machines[m].states.len()).collect(),
        };
        for s in hit {
            let cur = s.st.cur[m] as usize;
            if from.is_some_and(|f| f != cur) { continue; }
            for &t in &targets {
                let Some(effect) = self.machines[m].edges.get(&(cur, t)).cloned() else { continue };  // (shared, not copied)
                self.moves += 1;
                let mut next = s.clone();
                next.st.cur[m] = t as u8;
                if let Some(bit) = self.watched.get(&(m, t)) { next.st.seen |= 1 << bit; }
                for (i, p) in self.props.iter().enumerate() {
                    if p.target != (m, t) || self.broken.contains_key(&i) || p.from.is_some_and(|f| f != cur) { continue; }
                    let met = if !p.now.is_empty() {
                        p.now.iter().all(|(om, _)| p.now.iter().any(|(mm, st)| mm == om && next.st.cur[*mm] as usize == *st))
                    } else if p.all { p.needs.iter().all(|b| next.st.seen & (1 << b) != 0) } else { p.needs.iter().any(|b| next.st.seen & (1 << b) != 0) };
                    if !met { self.broken.insert(i, entry.to_string()); self.site.insert(i, (frame.cell as *const CellDef as usize, id.span.start)); }
                }
                // the edge's effect runs with the transition
                let mut after = Set::new();
                after.insert(next);
                let flow = self.block(&effect, frame, after, entry);
                join(&mut out, flow.normal); join(&mut out, flow.returned); join(&mut out, flow.broke); join(&mut out, flow.continued);
            }
        }
        // (a computed id is read once: its choice is not kept)
        // (a computed id is its own value at each place it is written — but a
        // parameter it was handed to is one value for the whole call, forgotten when the call ends)
        let handed = key.rsplit(':').next().is_some_and(|last| last.len() > 1 && (last.starts_with('p') || last.starts_with('#')) && last[1..].chars().all(|c| c.is_ascii_digit()));
        if key.starts_with("x:") && !handed { let (k, sk) = (kid(&key), kid(&format!("§{}", key))); out = out.into_iter().map(|mut s| { s.bind.remove(k); s.bind.remove(sk); s }).collect(); }
        out
    }

    fn call(&mut self, cell: &'a CellDef, on: &'a OnSection, args: &[Spanned<Expr>], frame: &Frame<'a>, at: Span, states: Set, entry: &str) -> Set {
        // a handler that cannot move a machine of this search leaves the state
        // followed as it was, whether it succeeds or fails
        if let Some(p) = &self.prune { if !p.contains(&format!("{}.{}", cell.name, on.signal_name)) { return states; } }
        self.deepest.set(self.deepest.get().max(frame.depth));
        if frame.depth >= DEPTH {
            self.unsupported.get_or_insert(format!("handler calls nest deeper than {} (through {}.{}) — recursion is not explored", DEPTH, cell.name, on.signal_name));
            return states;
        }
        for a in args { self.kept_lambda(&a.node); }
        // a `[task]` handler that awaits hands `{waiting}` back to its caller at
        // the wait: the caller goes on while the callee has done only its first
        // step — not "the call returns when the callee is done"
        if on.properties.iter().any(|p| p == "task") {
            let mut waits = false;
            super::literals::for_each_expr(&on.body, &mut |e| if matches!(e, Expr::FnCall { name, .. } if name.starts_with("await_")) { waits = true; });
            if waits { self.unsupported.get_or_insert(format!("`{}.{}` is a `[task]` that awaits, called by a handler: the caller goes on from the wait, which this search does not follow", cell.name, on.signal_name)); }
        }
        // WHAT A CALL DOES IS ASKED ONCE. A handler reads the state of the
        // machines, the choices made for the ids it is handed (and for the
        // literals and globals it names), and nothing else of its caller. So
        // it is run from ONE state at a time, under names that do not depend
        // on where it is called from — its parameters hold `e:#0`, `l:#1`… —
        // and what it gives from that state is kept: the next call with the
        // same handler, arguments (up to their names) and state is answered
        // from it, wherever in the program it is. A gateway that reaches a
        // handler through a hundred paths walked its body a hundred times
        // from each state.
        let real: Vec<Option<String>> = (0..on.params.len()).map(|i| args.get(i).map(|a| self.key_of(&a.node, a.span, frame))).collect();
        let table = {
            let sig: Vec<u32> = real.iter().map(|k| k.as_deref().map_or(u32::MAX, kid)).collect();
            self.renames.entry(sig).or_insert_with(|| {
                let mut bases: Vec<(String, String)> = Vec::new();
                let canon: Vec<Option<String>> = real.iter().map(|k| k.as_deref().map(|k| {
                    let (prefix, base) = peel(k);
                    if global_base(base) { return k.to_string(); }
                    let n = match bases.iter().position(|b| b.0 == base) {
                        Some(n) => n,
                        None => { bases.push((base.to_string(), format!("{}:#{}", base.split(':').next().unwrap_or(""), bases.len()))); bases.len() - 1 }
                    };
                    format!("{}{}", prefix, bases[n].1)
                })).collect();
                Rc::new(std::cell::RefCell::new(Rename { bases, canon, there: Default::default(), back: Default::default() }))
            }).clone()
        };
        let uid = format!("^{:x}", on as *const OnSection as usize);
        let mut env = HashMap::new();
        for (i, p) in on.params.iter().enumerate() {
            env.insert(p.name.clone(), table.borrow().canon[i].clone().unwrap_or_else(|| format!("x:{}:p{}", uid, i)));
        }
        let args_key: Vec<u32> = table.borrow().canon.iter().map(|k| k.as_deref().map_or(u32::MAX, kid)).collect();
        let inner = Frame { cell, env: Rc::new(env), uid: uid.as_str().into(), depth: frame.depth + 1, status: Rc::default(), derived: Rc::default() };
        let local = format!(":{}", uid);
        // (states that left the caller from inside the expression at hand are the caller's)
        let pending = (std::mem::take(&mut self.returned), std::mem::take(&mut self.broke), std::mem::take(&mut self.continued));
        // (most calls leave most states as they were: those are not rebuilt)
        let slot = self.summaries.entry((on as *const OnSection as usize, args_key.clone())).or_default().clone();
        let handed: Vec<u32> = table.borrow().canon.iter().flatten().map(|k| peel(k).1).filter(|b| global_base(b)).map(kid).collect();
        let mut out = Set::new();
        let mut same: Vec<bool> = Vec::with_capacity(states.len());
        let mut answered = false;
        for x in &states {
            // what the callee can read of `x`: the ids it is handed, and the
            // literals and globals a run of it has named
            let view = |slot: &Slot| {
                let mut t = table.borrow_mut();
                let mut seen = Bind::default();
                for (k, v) in &x.bind.0 {
                    match t.to(*k) { Seen::As(c) => seen.insert(c, *v), Seen::Global(b) if slot.names.contains(&b) => seen.insert(*k, *v), _ => {} }
                }
                Exec { st: x.st, bind: seen }
            };
            let mut key = view(&slot.borrow());
            let found = {
                let slot = slot.borrow();
                slot.known.get(&key).filter(|s| frame.depth + 1 + s.height < DEPTH).or_else(|| slot.deep.get(&(frame.depth, key.clone()))).cloned()
            };
            let summary = match found {
                Some(s) => {
                    answered = true;
                    self.deepest.set(self.deepest.get().max(frame.depth + 1 + s.height));
                    s
                }
                None => {
                    let (moves, broken, unsupported) = (self.moves, self.broken.len(), self.unsupported.is_none());
                    let names_before = slot.borrow().names.len();
                    let named = std::mem::replace(&mut *self.named.borrow_mut(), handed.iter().copied().collect());
                    let deepest = self.deepest.replace(frame.depth + 1);
                    // (it is run with every literal and global of `x`: which of them it names is not known yet)
                    let mut init = Set::new();
                    init.insert({
                        let mut t = table.borrow_mut();
                        let mut all = Bind::default();
                        for (k, v) in &x.bind.0 { match t.to(*k) { Seen::As(c) => all.insert(c, *v), Seen::Global(_) => all.insert(*k, *v), Seen::Not => {} } }
                        Exec { st: x.st, bind: all }
                    });
                    let flow = self.block(&on.body, &inner, init, entry);
                    let mut ends = flow.normal;
                    join(&mut ends, flow.returned);
                    join(&mut ends, flow.broke);
                    join(&mut ends, flow.continued);
                    let mine = std::mem::replace(&mut *self.named.borrow_mut(), named);
                    self.named.borrow_mut().extend(mine.iter().copied());
                    let height = self.deepest.get() - (frame.depth + 1);
                    self.deepest.set(self.deepest.get().max(deepest));
                    {
                        // a name it had not named before: what was kept was asked with less than it reads
                        let mut slot = slot.borrow_mut();
                        if !mine.is_subset(&slot.names) {
                            slot.names.extend(mine);
                            slot.known.clear();
                            slot.deep.clear();
                        }
                    }
                    // (…or one a call of itself, further down, named)
                    if slot.borrow().names.len() != names_before { key = view(&slot.borrow()); }
                    // the callee's own choices end with it
                    // (…and the outcomes of its `try`s: `ok:l:…`, read only through its own variables);
                    // a literal or a global it did not name is as it was: the caller's
                    let names = slot.borrow().names.clone();
                    let mut bases: QuickMap<u32, bool> = Default::default();
                    let ends: Set = without(ends, |k| { let k = k.trim_start_matches('§').trim_start_matches("either:").trim_start_matches("ok:"); (k.starts_with("l:") || k.starts_with("x:")) && k.contains(&local) })
                        .into_iter().map(|mut e| {
                            e.bind.0.retain(|(k, _)| *bases.entry(*k).or_insert_with(|| {
                                let text: Rc<str> = KEYS.with(|t| t.borrow().1[*k as usize].clone());
                                let base = peel(&text).1;
                                !global_base(base) || names.contains(&kid(base))
                            }));
                            e
                        }).collect();
                    let ends: Vec<Exec> = ends.into_iter().collect();
                    let s = Rc::new(Summary {
                        same: ends.len() == 1 && ends[0] == key,
                        height,
                        ends,
                        moves: self.moves - moves,
                        broke: if self.broken.len() > broken { self.site.iter().map(|(i, at)| (*i, *at)).collect() } else { Vec::new() },
                        unsupported: if unsupported { self.unsupported.clone() } else { None },
                    });
                    let mut slot = slot.borrow_mut();
                    if frame.depth + 1 + height < DEPTH { slot.known.insert(key, s.clone()); } else { slot.deep.insert((frame.depth, key), s.clone()); }
                    s
                }
            };
            self.moves += summary.moves;
            for (i, at) in &summary.broke { self.broken.entry(*i).or_insert_with(|| entry.to_string()); self.site.entry(*i).or_insert(*at); }
            if let Some(why) = &summary.unsupported { self.unsupported.get_or_insert_with(|| why.clone()); }
            same.push(summary.same);
            if summary.same { continue; }
            let mut t = table.borrow_mut();
            let slot = slot.borrow();
            let rest: Vec<(u32, bool)> = x.bind.0.iter().filter(|(k, _)| match t.to(*k) { Seen::Not => true, Seen::As(_) => false, Seen::Global(b) => !slot.names.contains(&b) }).copied().collect();
            for e in &summary.ends {
                let mut y = Exec { st: e.st, bind: Bind(rest.clone()) };
                for (k, v) in &e.bind.0 { y.bind.insert(t.from(*k), *v); }
                out.insert(y);
            }
        }
        // (what an answer kept depends on is what the caller's own depends on)
        if answered { self.named.borrow_mut().extend(slot.borrow().names.iter().copied()); }
        if same.iter().all(|s| *s) {
            self.returned = pending.0; self.broke = pending.1; self.continued = pending.2;
            return states;
        }
        let mut states = states;
        let mut kept = same.into_iter();
        states.retain(|_| kept.next().unwrap_or(true));
        join(&mut out, states);
        self.returned = pending.0; self.broke = pending.1; self.continued = pending.2;
        undecide(&mut out);
        out
    }

    /// `frame` with `names` bound to values nothing is known of (a loop
    /// variable, a match binder, a lambda parameter, a variable a nested
    /// block assigns): each gets a key of its own, returned with the frame.
    fn rebound(&self, frame: &Frame<'a>, names: impl IntoIterator<Item = String>, at: usize, tag: &str) -> (Frame<'a>, Vec<String>) {
        let mut inner = Frame { cell: frame.cell, env: frame.env.clone(), uid: frame.uid.clone(), depth: frame.depth, status: Rc::default(), derived: Rc::default() };
        let mut keys = Vec::new();
        for n in names {
            let key = format!("l:{}:{}:{}:{}", n, frame.uid, at, tag);
            Rc::make_mut(&mut inner.env).insert(n, key.clone());
            keys.push(key);
        }
        (inner, keys)
    }

    /// The states with the choices made for `keys` forgotten (and those for
    /// the computed ids of `frame`): what a new turn of a loop starts from —
    /// its variable, and whatever the body assigns, hold other values then.
    fn forget(states: Set, keys: &[String], frame: &Frame) -> Set {
        let computed = format!("x:{}:", frame.uid);
        without(states, |k| { let k = k.trim_start_matches('§'); keys.iter().any(|x| x == k) || k.starts_with(&computed) })
    }

    /// Any number of runs of `step`, from `states`.
    fn repeat(&mut self, states: Set, mut step: impl FnMut(&mut Self, Set) -> Set) -> Set {
        let mut all = states.clone();
        let mut frontier = states;
        while !frontier.is_empty() {
            let next = step(self, frontier);
            frontier = next.into_iter().filter(|s| all.insert(s.clone())).collect();
        }
        all
    }

    fn exprs(&mut self, es: &[&Spanned<Expr>], frame: &Frame<'a>, mut states: Set, entry: &str) -> Set {
        for e in es { states = self.expr(e, frame, states, entry); }
        states
    }

    /// The effect of evaluating `e` on the machines.
    fn expr(&mut self, e: &Spanned<Expr>, frame: &Frame<'a>, states: Set, entry: &str) -> Set {
        if states.is_empty() { return states; }
        match &e.node {
            // the calls a string makes in its `{…}` run where the string stands
            Expr::Literal(Literal::String(text)) if !super::desugar::segments(text).is_empty() => {
                let mut s = states;
                for x in self.seg_exprs(text, frame.cell, e.span).iter() { s = self.expr(x, frame, s, entry); }
                s
            }
            Expr::Literal(_) | Expr::Ident(_) => states,
            // `a && b`, `a || b`, `a ?? b`: `b` runs or not
            Expr::BinaryOp { left, op: BinOp::And | BinOp::Or, right } => {
                let s = self.expr(left, frame, states, entry);
                let mut out = self.expr(right, frame, s.clone(), entry);
                join(&mut out, s);
                out
            }
            Expr::FnCall { name, args } => self.fn_call(name, args, e.span, frame, states, entry),
            Expr::FieldAccess { target, .. } | Expr::Not(target) | Expr::TryPropagate(target) => self.expr(target, frame, states, entry),
            // (the index, then what is indexed: the interpreter's order)
            Expr::Index { target, index } => self.exprs(&[index, target], frame, states, entry),
            Expr::BinaryOp { left, right, .. } | Expr::CmpOp { left, right, .. } => self.exprs(&[left, right], frame, states, entry),
            Expr::Record { fields, .. } => { let mut s = states; for (_, f) in fields { s = self.expr(f, frame, s, entry); } s }
            Expr::ListLiteral(items) => { let mut s = states; for i in items { s = self.expr(i, frame, s, entry); } s }
            // a failed `try` undoes what it did: the state it started from
            Expr::Try(inner) => { let mut out = self.expr(inner, frame, states.clone(), entry); join(&mut out, states); out }
            Expr::Pipe { left, right } => {
                let s = self.expr(left, frame, states, entry);
                self.expr(right, frame, s, entry)
            }
            // a lambda's body runs as often as its caller likes
            // (its parameter is a value of its own at each call, whatever the name)
            Expr::Lambda { param, body } => {
                let (inner, keys) = self.rebound(frame, lambda_params(param), e.span.start, "f");
                self.repeat(states, |me, s| me.expr(body, &inner, Self::forget(s, &keys, &inner), entry))
            }
            Expr::LambdaBlock { param, stmts, result } => {
                let mut names = lambda_params(param);
                names.extend(assigned_in(stmts));
                let (inner, keys) = self.rebound(frame, names, e.span.start, "f");
                self.repeat(states, |me, s| {
                    let flow = me.block(stmts, &inner, Self::forget(s, &keys, &inner), entry);
                    let mut out = me.expr(result, &inner, flow.normal, entry);
                    join(&mut out, flow.returned); join(&mut out, flow.broke); join(&mut out, flow.continued);
                    out
                })
            }
            Expr::IfExpr { condition, then_body, then_result, else_body, else_result } => {
                let before: BTreeSet<Abs> = states.iter().map(|x| x.st.clone()).collect();
                let moves_before = self.moves;
                let s = self.expr(condition, frame, states, entry);
                let (yes, no) = self.narrow(&condition.node, frame, &before, s, moves_before);
                let a = self.block(then_body, frame, yes, entry);
                let mut out = self.expr(then_result, frame, a.normal, entry);
                let b = self.block(else_body, frame, no, entry);
                out.extend(self.expr(else_result, frame, b.normal, entry));
                // a `return` in a branch ends the handler there
                join(&mut self.returned, a.returned); join(&mut self.returned, b.returned);
                join(&mut self.broke, a.broke); join(&mut self.broke, b.broke);
                join(&mut self.continued, a.continued); join(&mut self.continued, b.continued);
                out
            }
            Expr::Match { subject, arms } => {
                let s = self.expr(subject, frame, states, entry);
                let mut out = Set::new();
                // (an arm that is tried and not taken has run its pattern and its
                // guard all the same: the next arm starts from there)
                let mut carried = s.clone();
                for (i, arm) in arms.iter().enumerate() {
                    let s = carried.clone();
                    // what the pattern binds is the matched value, not the
                    // id (or the state) whose name it takes
                    let mut binders = HashSet::new();
                    super::invariants::pattern_binders(&arm.pattern, &mut binders);
                    let (inner, keys) = self.rebound(frame, binders, e.span.start, &format!("m{}", i));
                    let frame = &inner;
                    let mut t = Self::forget(s.clone(), &keys, frame);
                    // (a pattern's string is built when the arm is tried)
                    let mut texts = Vec::new();
                    super::desugar::pattern_texts(&arm.pattern, &mut texts);
                    for text in &texts {
                        for x in self.seg_exprs(text, frame.cell, e.span).iter() { t = self.expr(x, frame, t, entry); }
                    }
                    if let Some(g) = &arm.guard { t = self.expr(g, frame, t, entry); }
                    carried.extend(Self::forget(t.clone(), &keys, frame));
                    let flow = self.block(&arm.body, frame, t, entry);
                    out.extend(self.expr(&arm.result, frame, flow.normal, entry));
                    join(&mut self.returned, flow.returned); join(&mut self.broke, flow.broke); join(&mut self.continued, flow.continued);
                }
                out
            }
            Expr::MethodCall { target, method, args } => {
                // `Cell.handler(args)`
                if let Expr::Ident(c) = &target.node {
                    // (a slot of that name is the slot: the interpreter looks it up first)
                    if !frame.env.contains_key(c) && !self.is_slot(frame.cell, c) {
                        if let Some(cell) = self.cell(c) {
                            let mut s = states;
                            for a in args { s = self.expr(a, frame, s, entry); }
                            return match self.handler(cell, method) {
                                Some(on) => self.call(cell, on, args, frame, e.span, s, entry),
                                None => s,
                            };
                        }
                    }
                }
                // (as the interpreter does: the arguments, then the receiver)
                let is_lambda = |a: &Spanned<Expr>| matches!(a.node, Expr::Lambda { .. } | Expr::LambdaBlock { .. });
                let mut s = states;
                for a in args.iter().filter(|a| !is_lambda(a)) { s = self.expr(a, frame, s, entry); }
                s = self.expr(target, frame, s, entry);
                // (a lambda handed to the method runs when the method does: after the receiver)
                for a in args.iter().filter(|a| is_lambda(a)) { s = self.expr(a, frame, s, entry); }
                // `id.transition("paid")`
                if method == "transition" && !args.is_empty() {
                    let (source, to) = if args.len() >= 2 { (Some(&args[0].node), &args[1].node) } else { (None, &args[0].node) };
                    return self.transition(s, target, source, to, frame, entry);
                }
                // `x.h(a)` is `h(x, a)` when a handler is named h — also when `x`
                // is a local that bears a cell's name (`let Aux = id  Aux.closer()`)
                let ufcs = self.handler(frame.cell, method).filter(|on| crate::ast::accepted_arities(&on.params).contains(&(args.len() + 1))).map(|on| (frame.cell, on))
                    .or_else(|| if super::names::builtin_names().contains(method.as_str()) { None } else {
                        self.first(method) });
                let mut out = match ufcs {
                    Some((cell, on)) => {
                        let mut all: Vec<Spanned<Expr>> = vec![(**target).clone()];
                        all.extend(args.iter().cloned());
                        self.call(cell, on, &all, frame, e.span, s.clone(), entry)
                    }
                    None => s.clone(),
                };
                // …and, the local being perhaps not bound on this path, the cell's own handler
                if let Expr::Ident(c) = &target.node {
                    if let Some((cell, on)) = self.cell(c).and_then(|cell| self.handler(cell, method).map(|on| (cell, on))) {
                        out.extend(self.call(cell, on, args, frame, e.span, s, entry));
                    }
                }
                out
            }
        }
    }

    /// `name(args…)`, written at `span`.
    fn fn_call(&mut self, name: &str, args: &[Spanned<Expr>], span: Span, frame: &Frame<'a>, states: Set, entry: &str) -> Set {
        match name {
            "_coalesce" if args.len() == 2 => {
                let s = self.expr(&args[0], frame, states, entry);
                let mut out = self.expr(&args[1], frame, s.clone(), entry);
                join(&mut out, s);
                out
            }
            // `std.f(a…)`: the builtin f
            "_std" if matches!(args.first().map(|a| &a.node), Some(Expr::Literal(Literal::String(_)))) => {
                let Some(Expr::Literal(Literal::String(f))) = args.first().map(|a| &a.node) else { unreachable!() };
                let was = std::mem::replace(&mut self.forced, true);
                let out = self.fn_call(f, &args[1..], span, frame, states, entry);
                self.forced = was;
                out
            }
            // `Opener(id)`: a value of a declared type, whatever handler is named `Opener`
            _ if self.variants.contains(name) => {
                let mut s = states;
                for a in args { s = self.expr(a, frame, s, entry); }
                s
            }
            _ => {
                let mut s = states;
                let forced = std::mem::replace(&mut self.forced, false);
                for a in args { s = self.expr(a, frame, s, entry); }
                // this cell's own handler of that name and arity is what runs — also
                // for `delegate`, `vote`… (not under `std.`)
                let own = if forced { None } else { self.handler(frame.cell, name).filter(|on| crate::ast::accepted_arities(&on.params).contains(&args.len())) };
                if let Some(on) = own.filter(|_| name != "transition") { return self.call(frame.cell, on, args, frame, span, s, entry); }
                match name {
                    "transition" if args.len() >= 2 => {
                        let (source, to) = if args.len() >= 3 { (Some(&args[1].node), &args[2].node) } else { (None, &args[1].node) };
                        return self.transition(s, &args[0], source, to, frame, entry);
                    }
                    // `deliver()` / `resume()` run the rest of a waiting `[task]` handler,
                    // `horde()` runs handlers in tasks and calls back: not followed
                    "deliver" | "resume" | "horde" => {
                        self.unsupported.get_or_insert(format!("{}() runs a handler (the rest of a waiting task, a horde's target and callbacks) that this search does not follow", name));
                        return s;
                    }
                    // `vote(Cell.handler, …)` runs that handler, any number of times
                    "vote" if !args.is_empty() => {
                        let target = match &args[0].node {
                            Expr::Literal(Literal::String(t)) if super::desugar::segments(t).is_empty() => match t.split_once('.') {
                                Some((c, h)) => self.cell(c).and_then(|cell| self.handler(cell, h).map(|on| (cell, on))),
                                None => self.handler(frame.cell, t).map(|on| (frame.cell, on)),
                            },
                            // (`Aux.nop` on a LOCAL `Aux` is a value read, a handler named by it)
                            Expr::FieldAccess { target, field } => match &target.node {
                                Expr::Ident(c) if !frame.env.contains_key(c) => self.cell(c).and_then(|cell| self.handler(cell, field).map(|on| (cell, on))),
                                _ => None,
                            },
                            Expr::Ident(h) if !frame.env.contains_key(h) => self.handler(frame.cell, h).map(|on| (frame.cell, on))
                                .or_else(|| self.first(h)),
                            _ => None,
                        };
                        return match target {
                            Some((cell, on)) => self.repeat(s, |me, st| me.call(cell, on, &[], frame, span, st, entry)),
                            None => { self.unsupported.get_or_insert("vote() over a handler this search cannot name".to_string()); s }
                        };
                    }
                    // the model may call any tool of the cell, any number of times, with any arguments
                    "think" | "think_json" | "vote" => {
                        let tools: Vec<&'a OnSection> = frame.cell.sections.iter().flat_map(|sec| match &sec.node {
                            Section::Face(f) => f.declarations.iter().filter_map(|d| match &d.node { FaceDecl::Tool(t) => self.handler(frame.cell, &t.name), _ => None }).collect::<Vec<_>>(),
                            _ => Vec::new(),
                        }).collect();
                        if tools.is_empty() { return s; }
                        let cell = frame.cell;
                        return self.repeat(s, |me, st| {
                            let mut out = Set::new();
                            for on in &tools { out.extend(me.call(cell, on, &[], frame, span, st.clone(), entry)); }
                            out
                        });
                    }
                    "delegate" => {
                        return match (args.first().map(|a| &a.node), args.get(1).map(|a| &a.node)) {
                            (Some(Expr::Literal(Literal::String(c))), Some(Expr::Literal(Literal::String(h)))) => {
                                match self.cell(c).and_then(|cell| self.handler(cell, h).map(|on| (cell, on))) {
                                    Some((cell, on)) => self.call(cell, on, &args[2..], frame, span, s, entry),
                                    None => s,
                                }
                            }
                            _ => { self.unsupported.get_or_insert("delegate() with a computed cell or handler: what it runs is not known".to_string()); s }
                        };
                    }
                    _ => {}
                }
                // a handler: this cell's own first, then the program's
                if !forced && !super::names::builtin_names().contains(name) {
                    let found = self.first(name);
                    if let Some((cell, on)) = found { return self.call(cell, on, args, frame, span, s, entry); }
                }
                s
            }
        }
    }

    /// The states where `cond` holds and those where it does not. Read
    /// exactly for `get_status(id) == "state"` (and `!=`, `!`, `&&`, `||`
    /// of such tests), also through a handler whose body is one `return`
    /// of such a test (`Approval.approved(id)`); anything else may go
    /// either way.
    fn branch(&self, cond: &Expr, frame: &Frame<'a>, states: Set) -> (Set, Set) {
        match cond {
            Expr::Not(inner) => { let (yes, no) = self.branch(&inner.node, frame, states); (no, yes) }
            // a hole's model: the instance `id` of a cell's machine is in one of these states
            Expr::FnCall { name, args } if name == super::flesh::STATUS_IN && args.len() >= 2 => {
                let wanted: Vec<(String, String)> = args[1..].iter().filter_map(|a| match &a.node {
                    Expr::Literal(Literal::String(t)) => t.split_once('.').map(|(c, s)| (c.to_string(), s.to_string())),
                    _ => None,
                }).collect();
                let Some(m) = wanted.first().and_then(|(c, _)| self.machines.iter().position(|x| &x.cell == c)) else { return (states.clone(), states) };
                let ok: Vec<usize> = wanted.iter().filter_map(|(_, s)| self.machines[m].states.iter().position(|x| x == s)).collect();
                let key = self.key_of(&args[0].node, args[0].span, frame);
                let (hit, other) = self.split_on(&states, &key, m);
                let (mut yes, mut no) = (other.clone(), other);
                for s in hit { if ok.contains(&(s.st.cur[m] as usize)) { yes.insert(s); } else { no.insert(s); } }
                (yes, no)
            }
            Expr::BinaryOp { left, op: BinOp::And, right } => {
                let (ya, na) = self.branch(&left.node, frame, states);
                // (the right side is read where the left one held)
                let after = past(frame, &left.node, true);
                let (yb, mut nb) = self.branch(&right.node, after.as_ref().unwrap_or(frame), ya);
                nb.extend(na);
                (yb, nb)
            }
            Expr::BinaryOp { left, op: BinOp::Or, right } => {
                let (mut ya, na) = self.branch(&left.node, frame, states);
                let after = past(frame, &left.node, false);
                let (yb, nb) = self.branch(&right.node, after.as_ref().unwrap_or(frame), na);
                ya.extend(yb);
                (ya, nb)
            }
            // `x == true` (what `require x else …` is), `x != true`, `x == false`
            Expr::CmpOp { left, op: op @ (CmpOp::Eq | CmpOp::Ne), right } if matches!(right.node, Expr::Literal(Literal::Bool(_))) => {
                let Expr::Literal(Literal::Bool(b)) = right.node else { unreachable!() };
                let (yes, no) = self.branch(&left.node, frame, states);
                if b == (*op == CmpOp::Eq) { (yes, no) } else { (no, yes) }
            }
            // `p.error == ()` / `p.error != ()` of a `let p = try { … }`: whether it succeeded
            Expr::CmpOp { left, op: op @ (CmpOp::Eq | CmpOp::Ne), right }
                if matches!(&right.node, Expr::Literal(Literal::Unit))
                && matches!(&left.node, Expr::FieldAccess { target, field } if field == "error" && matches!(&target.node, Expr::Ident(v) if frame.env.get(v).map_or(false, |k| k.starts_with("l:")))) => {
                let Expr::FieldAccess { target, .. } = &left.node else { unreachable!() };
                let Expr::Ident(v) = &target.node else { unreachable!() };
                let key = format!("ok:{}", frame.env[v]);
                let (mut yes, mut no) = (Set::new(), Set::new());
                let (key, either) = (kid(&key), kid(&either_key(&key)));
                for mut x in states {
                    match x.bind.get(key) {
                        Some(true) => { yes.insert(x); }
                        Some(false) => { no.insert(x); }
                        // "either": it is decided here, one copy each way
                        None if x.bind.remove(either).is_some() => {
                            let mut a = x.clone(); a.bind.insert(key, true); yes.insert(a);
                            x.bind.insert(key, false); no.insert(x);
                        }
                        None => { yes.insert(x.clone()); no.insert(x); }
                    }
                }
                if *op == CmpOp::Eq { (yes, no) } else { (no, yes) }
            }
            // a text chosen by an `if` expression: the conditions it was chosen under
            Expr::CmpOp { left, op: op @ (CmpOp::Eq | CmpOp::Ne), right }
                if matches!((&left.node, &right.node), (Expr::Ident(v), Expr::Literal(Literal::String(_))) | (Expr::Literal(Literal::String(_)), Expr::Ident(v)) if frame.derived.contains_key(v)) => {
                let (v, lit) = match (&left.node, &right.node) {
                    (Expr::Ident(v), Expr::Literal(Literal::String(t))) | (Expr::Literal(Literal::String(t)), Expr::Ident(v)) => (v, t),
                    _ => unreachable!(),
                };
                // (a state may be taken by several arms — a getter answers one of its
                // other texts whatever the state: an arm whose text the variable is
                // known not to be was not the one taken)
                let d = frame.derived[v].clone();
                let (mut yes, mut no, mut rest) = (Set::new(), Set::new(), states);
                for (cond, text) in d.0.iter() {
                    let (taken, left_over) = match cond { Some(c) => self.branch(c, frame, rest), None => (rest, Set::new()) };
                    if d.1.contains(text) {} else if text == lit { yes.extend(taken); } else { no.extend(taken); }
                    rest = left_over;
                }
                if *op == CmpOp::Eq { (yes, no) } else { (no, yes) }
            }
            Expr::CmpOp { left, op: op @ (CmpOp::Eq | CmpOp::Ne), right } => {
                let (read, lit) = match (&left.node, &right.node) {
                    (l, Expr::Literal(Literal::String(s))) => (self.status_of(l, frame), s),
                    (Expr::Literal(Literal::String(s)), r) => (self.status_of(r, frame), s),
                    _ => return (states.clone(), states),
                };
                let Some((m, key, fallback, alts, known)) = read else { return (states.clone(), states) };
                let fallback = fallback.as_deref();
                let initial = self.machines[m].initial;
                // An id never moved is in the initial state — where edition
                // 2027 answers `()` (so `?? "x"` answers "x"): what is read
                // there is then the initial state OR that other value.
                let unborn: Option<Option<usize>> = if !crate::interpreter::EDITION_2027.load(std::sync::atomic::Ordering::Relaxed) { None } else {
                    match fallback {
                        None => Some(None),
                        Some(f) => match self.machines[m].states.iter().position(|x| x == f) {
                            Some(i) if i == initial => None,
                            other => Some(other),
                        },
                    }
                };
                let (hit, other) = self.split_on(&states, &key, m);
                let (mut yes, mut no) = (other.clone(), other);
                let eq = *op == CmpOp::Eq;
                let name = |i: usize| self.machines[m].states[i].as_str();
                for s in hit {
                    let cur = s.st.cur[m] as usize;
                    // What may have been read: the state — or, of an id never
                    // moved, the unborn reading — and the texts the getter
                    // answers in place of the state, whatever it is; less
                    // what the handler has established the value is not. (A
                    // text that is no state is read too: only a getter's own
                    // text, or the `??` one, equals it.)
                    let mut read: Vec<Option<&str>> = alts.iter().map(|a| Some(a.as_str())).collect();
                    match unborn {
                        Some(alt) if cur == initial && alt != Some(initial) => {
                            read.push(Some(name(initial)));
                            read.push(match alt { Some(i) => Some(name(i)), None => fallback });
                        }
                        _ => read.push(Some(name(cur))),
                    }
                    for text in read {
                        if !allowed(&known, text) { continue; }
                        if (text == Some(lit.as_str())) == eq { yes.insert(s.clone()); } else { no.insert(s.clone()); }
                    }
                }
                (yes, no)
            }
            // a predicate handler: `on approved(id) { return get_status(id) == "signed_off" }`
            Expr::FnCall { name, args } | Expr::MethodCall { method: name, args, .. } if frame.depth < DEPTH => {
                let callee: Option<(&'a CellDef, &'a OnSection)> = match cond {
                    Expr::MethodCall { target, .. } => match &target.node {
                        Expr::Ident(c) if !frame.env.contains_key(c) => self.cell(c).and_then(|cell| self.handler(cell, name).map(|on| (cell, on))),
                        _ => None,
                    },
                    _ => self.handler(frame.cell, name).map(|on| (frame.cell, on))
                        .or_else(|| if super::names::builtin_names().contains(name.as_str()) { None } else {
                            self.first(name) }),
                };
                let Some((cell, on)) = callee else { return (states.clone(), states) };
                // (…after any number of `if … { return false }`: where it answers true,
                // none of those conditions held and its last line did; and of
                // `let k = to_string(id)`, another name of the id)
                let Some((only, guards)) = on.body.split_last() else { return (states.clone(), states) };
                let Statement::Return { value } = &only.node else { return (states.clone(), states) };
                let mut env = HashMap::new();
                for (i, p) in on.params.iter().enumerate() {
                    if let Some(a) = args.get(i) { env.insert(p.name.clone(), self.key_of(&a.node, a.span, frame)); }
                }
                let mut inner = Frame { cell, env: Rc::new(env), uid: format!("{}/b{}", frame.uid, only.span.start).into(), depth: frame.depth + 1, status: Rc::default(), derived: Rc::default() };
                let all = states.clone();
                let (mut passing, mut guarded) = (states, false);
                for g in guards {
                    match &g.node {
                        Statement::Let { name, value } if self.alias(&value.node, &inner) => {
                            let key = self.key_of(&value.node, value.span, &inner);
                            Rc::make_mut(&mut inner.env).insert(name.clone(), key);
                        }
                        // `let st = get_status(id) ?? "new"`: the status, held in a variable
                        Statement::Let { name, value } if !matches!(value.node, Expr::Ident(_)) && status_read(&value.node).is_some() => {
                            let Some(read) = self.status_of(&value.node, &inner) else { return (all.clone(), all) };
                            Rc::make_mut(&mut inner.status).insert(name.clone(), read);
                        }
                        Statement::If { condition, .. } if early_false(g) => {
                            passing = self.branch(&condition.node, &inner, passing).1;
                            guarded = true;
                        }
                        // Anything else it does on the way: the refusals read so far
                        // are still what it takes to answer true — unless it may
                        // answer here. What the statement assigns holds another
                        // value, what it may move is no longer what was read.
                        _ => {
                            let one = std::slice::from_ref(g);
                            let mut answers = false;
                            let mut names = assigned_in(one);
                            super::literals::for_each_stmt_deep(one, &mut |st| match st {
                                Statement::Return { value } if !matches!(value.node, Expr::Literal(Literal::Bool(false))) => answers = true,
                                Statement::Let { name, .. } | Statement::For { var: name, .. } => names.push(name.clone()),
                                _ => {}
                            });
                            if answers { return if guarded { (passing, all) } else { (all.clone(), all) }; }
                            for n in names {
                                Rc::make_mut(&mut inner.env).insert(n.clone(), format!("x:{}:r{}:{}", inner.uid, g.span.start, n));
                                if inner.status.contains_key(&n) { Rc::make_mut(&mut inner.status).remove(&n); }
                            }
                            let mask = self.may_move(g, cell);
                            if mask != 0 { moved(&mut inner, mask); }
                            guarded = true;
                        }
                    }
                }
                if guarded { return (self.branch(&value.node, &inner, passing).0, all); }
                self.branch(&value.node, &inner, passing)
            }
            _ => (states.clone(), states),
        }
    }

    fn constraint(&mut self, c: &Constraint, frame: &Frame<'a>, states: Set, entry: &str) -> Set {
        match c {
            Constraint::Comparison { left, op, right } => {
                let before: BTreeSet<Abs> = states.iter().map(|x| x.st.clone()).collect();
                let moves_before = self.moves;
                let s = self.exprs(&[left, right], frame, states, entry);
                // `require get_status(id) == "x" else …`: only those states go on
                let cond = Expr::CmpOp { left: Box::new(left.clone()), op: *op, right: Box::new(right.clone()) };
                let passed = self.narrow(&cond, frame, &before, s, moves_before).0;
                // `require link.get(k) == v else …`: past it, the instance `k` names is `v`
                if *op == CmpOp::Eq && self.link.is_some() {
                    // (`require (a == b) else …` is the comparison `(a == b) == true`)
                    let (left, right) = match (&left.node, &right.node) {
                        (Expr::CmpOp { left: l, op: CmpOp::Eq, right: r }, Expr::Literal(Literal::Bool(true))) => (&**l, &**r),
                        _ => (left, right),
                    };
                    let (l, r) = (self.key_of(&left.node, left.span, frame), self.key_of(&right.node, right.span, frame));
                    let named = |a: &str, b: &Expr| a.strip_prefix("link:").filter(|_| matches!(b, Expr::Ident(v) if frame.env.contains_key(v))).map(|k| k.to_string());
                    if let Some(k) = named(&l, &right.node) { return self.names(passed, &k, &r); }
                    if let Some(k) = named(&r, &left.node) { return self.names(passed, &k, &l); }
                }
                passed
            }
            Constraint::Predicate { args, .. } => { let mut s = states; for a in args { s = self.expr(a, frame, s, entry); } s }
            Constraint::And(a, b) => {
                let s = self.constraint(&a.node, frame, states, entry);
                // (the second is read where the first held)
                let after = as_condition(&a.node).and_then(|c| past(frame, &c, true));
                self.constraint(&b.node, after.as_ref().unwrap_or(frame), s, entry)
            }
            Constraint::Or(a, b) => { let s = self.constraint(&a.node, frame, states.clone(), entry); let mut out = self.constraint(&b.node, frame, states, entry); join(&mut out, s); out }
            Constraint::Not(a) => {
                // the calls inside run…
                let abs: BTreeSet<Abs> = states.iter().map(|x| x.st.clone()).collect();
                let moves_before = self.moves;
                let before = states.clone();
                let mut out = self.constraint(&a.node, frame, states, entry);
                join(&mut out, before);
                // …and `require !Hold.is_held(id) else …` lets through the states where it is not
                match as_condition(&a.node) {
                    Some(cond) => self.narrow(&cond, frame, &abs, out, moves_before).1,
                    None => out,
                }
            }
            Constraint::Descriptive(_) => states,
        }
    }

    fn block(&mut self, stmts: &[Spanned<Statement>], frame: &Frame<'a>, states: Set, entry: &str) -> Flow {
        let mut flow = Flow { normal: states, ..Default::default() };
        // (a block's own `let`s: tracked in a copy of the frame)
        let mut local = Frame { cell: frame.cell, env: frame.env.clone(), uid: frame.uid.clone(), depth: frame.depth, status: frame.status.clone(), derived: frame.derived.clone() };
        // The outcome of a `let p = try { … }` is remembered while `p.error`
        // can still be read: up to the last statement of this block that
        // reads it (ok key, "either" key, that statement's index). Kept to
        // the end of the handler, each `try` of a sweep doubled the states
        // the next one started from.
        let mut tried: Vec<(u32, u32, usize)> = Vec::new();
        let forget_tries = |set: &mut Set, keys: &[(u32, u32)]| {
            if keys.is_empty() || !set.iter().any(|x| x.bind.0.iter().any(|(k, _)| keys.iter().any(|(a, b)| a == k || b == k))) { return; }
            *set = std::mem::take(set).into_iter().map(|mut x| { x.bind.0.retain(|(k, _)| !keys.iter().any(|(a, b)| a == k || b == k)); x }).collect();
        };
        for (at, st) in stmts.iter().enumerate() {
            if flow.normal.is_empty() { break; }
            // a lambda that may move a machine, anywhere it does not run at once
            // (what it finds does not depend on the state: a statement is read once)
            if !self.facts.contains_key(&(st as *const Spanned<Statement> as usize)) {
                match &st.node {
                    Statement::Let { value: e, .. } | Statement::Assign { value: e, .. } | Statement::Return { value: e } | Statement::Ensure { condition: e }
                    | Statement::ExprStmt { expr: e } | Statement::If { condition: e, .. } | Statement::While { condition: e, .. } | Statement::For { iter: e, .. } => self.scan_lambdas(&e.node, false),
                    Statement::IndexSet { index, value, .. } => { self.scan_lambdas(&index.node, false); self.scan_lambdas(&value.node, false); }
                    Statement::MethodCall { args, .. } | Statement::Emit { args, .. } => for a in args { self.scan_lambdas(&a.node, false); },
                    _ => {}
                }
            }
            let facts = self.stmt_facts(st, local.cell);
            if facts.head_moves != 0 { moved(&mut local, facts.head_moves); }
            // a variable assigned inside an expression of this statement may be
            // read after that, in the same statement: unknown from the start
            for n in &facts.assigned {
                if matches!(&st.node, Statement::Let { name, .. } | Statement::Assign { name, .. } if name == n) { continue; }
                Rc::make_mut(&mut local.env).insert(n.clone(), format!("l:{}:{}:{}:b", n, local.uid, st.span.start));
            }
            let cur = std::mem::take(&mut flow.normal);
            match &st.node {
                Statement::Let { name, value } | Statement::Assign { name, value } => {
                    // `let p = try { … }`: the states where it succeeded and those where it
                    // failed (and undid what it did) are told apart — `p.error == ()` reads it
                    let try_key = format!("ok:l:{}:{}:{}", name, local.uid, st.span.start);
                    let mut s = if let Expr::Try(inner) = &value.node {
                        // A state the `try` left as it was is the same whether it
                        // succeeded or failed: it is kept ONCE, marked "either"
                        // (`either_key`), and told apart only where `p.error` is
                        // read. Twenty `try` in a row that move nothing gave 2^20
                        // copies of each state.
                        let (try_key, either) = (kid(&try_key), kid(&either_key(&try_key)));
                        let mut last = at;
                        for (j, later) in stmts.iter().enumerate().skip(at + 1) {
                            if self.stmt_facts(later, local.cell).errors.as_ref().map_or(true, |read| read.contains(name)) { last = j; }
                        }
                        tried.retain(|t| t.0 != try_key);
                        tried.push((try_key, either, last));
                        let bare = |mut x: Exec| { x.bind.remove(try_key); x.bind.remove(either); x };
                        let ok: Set = self.expr(inner, &local, cur.clone(), entry).into_iter().map(bare).collect();
                        let failed: Set = cur.into_iter().map(bare).collect();
                        let mut out = Set::new();
                        for x in &ok {
                            let mut y = x.clone();
                            if failed.contains(x) { y.bind.insert(either, true); } else { y.bind.insert(try_key, true); }
                            out.insert(y);
                        }
                        for mut x in failed {
                            if !ok.contains(&x) { x.bind.insert(try_key, false); out.insert(x); }
                        }
                        out
                    } else { self.expr(value, &local, cur, entry) };
                    let key = match &value.node {
                        Expr::Ident(v) if local.env.contains_key(v) => local.env[v].clone(),
                        Expr::FnCall { name: f, args } if f == "to_string" && args.len() == 1 && self.first(f).is_none()
                            && matches!(&args[0].node, Expr::Ident(v) if local.env.contains_key(v)) => self.key_of(&value.node, value.span, &local),
                        Expr::Literal(Literal::String(_) | Literal::Int(_)) => self.key_of(&value.node, value.span, &local),
                        // `let c = consult_of.get(id)`: the instance `id` names
                        _ if self.key_of(&value.node, value.span, &local).starts_with("link:") => self.key_of(&value.node, value.span, &local),
                        _ => {
                            // a new value: the choice made for the old one ends here
                            let key = format!("l:{}:{}:{}", name, local.uid, st.span.start);
                            let (k, sk) = (kid(&key), kid(&format!("§{}", key)));
                            let was_tried = if matches!(&value.node, Expr::Try(_)) { None } else { let t = format!("ok:{}", key); Some((kid(&t), kid(&either_key(&t)))) };
                            s = s.into_iter().map(|mut x| {
                                x.bind.remove(k); x.bind.remove(sk);
                                if let Some((ok, either)) = was_tried { x.bind.remove(either); x.bind.remove(ok); }
                                x
                            }).collect();
                            key
                        }
                    };
                    Rc::make_mut(&mut local.env).insert(name.clone(), key);
                    flow.normal = s;
                }
                Statement::Return { value } => { flow.returned.extend(self.expr(value, &local, cur, entry)); }
                Statement::Ensure { condition } => { flow.normal = self.expr(condition, &local, cur, entry); }
                Statement::If { condition, then_body, else_body } => {
                    let before: BTreeSet<Abs> = cur.iter().map(|x| x.st.clone()).collect();
                    let moves_before = self.moves;
                    let s = self.expr(condition, &local, cur, entry);
                    let (yes, no) = self.narrow(&condition.node, &local, &before, s, moves_before);
                    // (inside `if to == "x"`, and in its `else`, what `to` is not)
                    let known = |truth: bool| {
                        let derived = match derived_test(&condition.node, &local.derived) { Some((v, text, is)) => knowing(&local.derived, v, text, is == truth), None => local.derived.clone() };
                        Frame { cell: local.cell, env: local.env.clone(), uid: local.uid.clone(), depth: local.depth, status: refused(&local.status, &condition.node, truth), derived }
                    };
                    let (a, b) = (self.block(then_body, &known(true), yes, entry), self.block(else_body, &known(false), no, entry));
                    join(&mut flow.normal, a.normal); join(&mut flow.normal, b.normal);
                    join(&mut flow.returned, a.returned); join(&mut flow.returned, b.returned);
                    join(&mut flow.broke, a.broke); join(&mut flow.broke, b.broke);
                    join(&mut flow.continued, a.continued); join(&mut flow.continued, b.continued);
                    let mut read = Vec::new();
                    tries_read(&condition.node, &local, &mut read);
                    for k in read { rejoin(&mut flow.normal, &k); }
                    undecide(&mut flow.normal);
                }
                Statement::For { var, iter, body, .. } => {
                    let s = self.expr(iter, &local, cur, entry);
                    // at each turn the variable — and what the body assigns — is another value
                    let mut names = assigned_in(body);
                    names.push(var.clone());
                    let (inner, keys) = self.rebound(&local, names, st.span.start, "t");
                    let (mut returned, mut broke) = (Set::new(), Set::new());
                    let all = self.repeat(s, |me, x| {
                        let f = me.block(body, &inner, Self::forget(x, &keys, &inner), entry);
                        join(&mut returned, f.returned); join(&mut broke, f.broke);
                        // (`continue` goes to the next turn, like the end of the body)
                        let mut next = f.normal; join(&mut next, f.continued);
                        next
                    });
                    flow.normal = all; join(&mut flow.normal, broke);
                    join(&mut flow.returned, returned);
                }
                Statement::While { condition, body, .. } => {
                    let (mut returned, mut broke) = (Set::new(), Set::new());
                    let (inner, keys) = self.rebound(&local, assigned_in(body), st.span.start, "t");
                    let all = self.repeat(cur, |me, x| {
                        let x = me.expr(condition, &inner, Self::forget(x, &keys, &inner), entry);
                        let f = me.block(body, &inner, x, entry);
                        join(&mut returned, f.returned); join(&mut broke, f.broke);
                        // (`continue` goes to the next turn, like the end of the body)
                        let mut next = f.normal; join(&mut next, f.continued);
                        next
                    });
                    flow.normal = self.expr(condition, &inner, all, entry); join(&mut flow.normal, broke);
                    join(&mut flow.returned, returned);
                }
                Statement::Break => { join(&mut flow.broke, cur); }
                Statement::Continue => { join(&mut flow.continued, cur); }
                Statement::ExprStmt { expr } => { flow.normal = self.expr(expr, &local, cur, entry); }
                Statement::IndexSet { index, value, .. } => { flow.normal = self.exprs(&[index, value], &local, cur, entry); }
                Statement::Require { constraint, .. } => {
                    flow.normal = self.constraint(&constraint.node, &local, cur, entry);
                    // past `require to != "" else …`, `to` is not ""
                    if let Some(cond) = as_condition(&constraint.node) {
                        if let Some((v, text, is)) = derived_test(&cond, &local.derived) { local.derived = knowing(&local.derived, v, text, is); }
                        // …and a status variable did not get the text it was refused for
                        local.status = refused(&local.status, &cond, true);
                    }
                }
                Statement::MethodCall { target, method, args } => {
                    let mut s = cur;
                    for a in args { s = self.expr(a, &local, s, entry); }
                    flow.normal = match self.cell(target).filter(|_| !local.env.contains_key(target)).and_then(|c| self.handler(c, method).map(|on| (c, on))) {
                        Some((cell, on)) => self.call(cell, on, args, &local, st.span, s, entry),
                        None => s,
                    };
                }
                // every cell that handles the event runs, in this invocation
                Statement::Emit { signal_name, args } => {
                    let mut s = cur;
                    for a in args { s = self.expr(a, &local, s, entry); }
                    // who hears it: the interpreter's one rule (`Interpreter::hears`) —
                    // raised by an interior cell, its siblings and its parent;
                    // raised by a top-level cell, the top-level cells and its own interior
                    let me = local.cell as *const CellDef as usize;
                    let parent = |c: usize| self.parent_of.get(&c).copied();
                    let hears = |c: usize| match (parent(me), parent(c)) {
                        (Some(p), Some(q)) => p == q,
                        (Some(p), None) => p == c,
                        (None, Some(q)) => q == me,
                        (None, None) => true,
                    };
                    let listeners: Vec<(&'a CellDef, &'a OnSection)> = self.cells.iter().copied()
                        .filter(|c| hears(*c as *const CellDef as usize))
                        .filter_map(|c| self.handler(c, signal_name).map(|on| (c, on))).collect();
                    let _ = &parent;
                    for (cell, on) in listeners {
                        // a listener in the emitter's own interior runs only when that
                        // interior was started (`soma run app.cell`, for the cell that
                        // drives the program): it may run, or not
                        let inside = self.parent_of.get(&(cell as *const CellDef as usize)).copied() == Some(me);
                        let after = self.call(cell, on, args, &local, st.span, s.clone(), entry);
                        if inside { join(&mut s, after); } else { s = after; }
                    }
                    flow.normal = s;
                }
            }
            // `link.set(id, other)`, in the link's cell: the instance `id` names IS
            // `other` from here — where `id` is the followed one, what was read of
            // `other` (a `require` on its state, before the link was written) was
            // read of the followed other instance
            let written: Option<(&Spanned<Expr>, &Spanned<Expr>)> = match &st.node {
                Statement::MethodCall { target, method, args } if matches!(method.as_str(), "set" | "put") && args.len() == 2
                    && self.is_link(&Expr::Ident(target.clone()), &local) => Some((&args[0], &args[1])),
                Statement::ExprStmt { expr } => match &expr.node {
                    Expr::MethodCall { target, method, args } if matches!(method.as_str(), "set" | "put") && args.len() == 2 && self.is_link(&target.node, &local) => Some((&args[0], &args[1])),
                    _ => None,
                },
                _ => None,
            };
            if let Some((id, other)) = written {
                let (k, v) = (self.key_of(&id.node, id.span, &local), self.key_of(&other.node, other.span, &local));
                flow.normal = self.names(std::mem::take(&mut flow.normal), &k, &v);
            }
            join(&mut flow.returned, std::mem::take(&mut self.returned));
            join(&mut flow.broke, std::mem::take(&mut self.broke));
            join(&mut flow.continued, std::mem::take(&mut self.continued));
            let over: Vec<(u32, u32)> = tried.iter().filter(|t| t.2 == at).map(|t| (t.0, t.1)).collect();
            forget_tries(&mut flow.normal, &over);
            // a variable assigned in a block inside this statement (a
            // branch, a loop body, a match arm) holds another value from here
            for n in &facts.assigned {
                if matches!(&st.node, Statement::Let { name, .. } | Statement::Assign { name, .. } if name == n) { continue; }
                Rc::make_mut(&mut local.env).insert(n.clone(), format!("l:{}:{}:{}:a", n, local.uid, st.span.start));
                if local.status.contains_key(n) { Rc::make_mut(&mut local.status).remove(n); }
                forget_derived(&mut local.derived, n);
            }
            // a status held in a variable is the status until something is
            // called: any call may move the machine
            if facts.moves != 0 { moved(&mut local, facts.moves); }
            if let Statement::Let { name, value } | Statement::Assign { name, value } = &st.node {
                forget_derived(&mut local.derived, name);
                // (its conditions are read where the variable is: only statuses still held decide them)
                if facts.moves == 0 { if let Some(arms) = text_arms(&value.node) { Rc::make_mut(&mut local.derived).insert(name.clone(), Rc::new((arms, Vec::new()))); } }
                match self.status_of(&value.node, &local).filter(|_| !matches!(value.node, Expr::Ident(_))) {
                    Some(read) => { Rc::make_mut(&mut local.status).insert(name.clone(), read); }
                    None => if local.status.contains_key(name) { Rc::make_mut(&mut local.status).remove(name); },
                }
            }
        }
        // (whatever leaves the block leaves its variables)
        let all: Vec<(u32, u32)> = tried.iter().map(|t| (t.0, t.1)).collect();
        for set in [&mut flow.normal, &mut flow.returned, &mut flow.broke, &mut flow.continued] { forget_tries(set, &all); }
        flow
    }
}

/// `amount > 500 && n <= 3` → per variable, the interval it allows.
fn intervals(e: &Expr, out: &mut HashMap<String, (i64, i64)>) -> bool {
    match e {
        Expr::BinaryOp { left, op: BinOp::And, right } => intervals(&left.node, out) && intervals(&right.node, out),
        Expr::CmpOp { left, op, right } => {
            let (var, op, n) = match (&left.node, &right.node) {
                (Expr::Ident(v), Expr::Literal(Literal::Int(n))) => (v, *op, *n),
                (Expr::Literal(Literal::Int(n)), Expr::Ident(v)) => (v, match op { CmpOp::Lt => CmpOp::Gt, CmpOp::Gt => CmpOp::Lt, CmpOp::Le => CmpOp::Ge, CmpOp::Ge => CmpOp::Le, o => *o }, *n),
                _ => return false,
            };
            let slot = out.entry(var.clone()).or_insert((i64::MIN, i64::MAX));
            match op {
                // bounds are kept doubled: 2n is "n itself", 2n ± 1 "just
                // above / below n" — the variable may be a Float (`> 5` and
                // `< 6` leave 5.5), and `> 5` with `<= 5` still leaves nothing
                // (a literal whose double does not fit: not read — "may hold")
                _ if n.checked_mul(2).and_then(|d| d.checked_add(1)).and_then(|_| n.checked_mul(2)?.checked_sub(1)).is_none() => return false,
                CmpOp::Lt => slot.1 = slot.1.min(n.saturating_mul(2).saturating_sub(1)),
                CmpOp::Le => slot.1 = slot.1.min(n.saturating_mul(2)),
                CmpOp::Gt => slot.0 = slot.0.max(n.saturating_mul(2).saturating_add(1)),
                CmpOp::Ge => slot.0 = slot.0.max(n.saturating_mul(2)),
                CmpOp::Eq => { slot.0 = slot.0.max(n.saturating_mul(2)); slot.1 = slot.1.min(n.saturating_mul(2)); }
                CmpOp::Ne => return false,
            }
            true
        }
        _ => false,
    }
}

/// Propose a concrete integer valuation for Lean to check. The ordinary
/// interval analysis also admits fractional values between two integers.
pub(crate) fn integer_witness(e: &Expr) -> Option<HashMap<String, i64>> {
    let mut bounds = HashMap::new();
    if !intervals(e, &mut bounds) { return None; }
    bounds.into_iter().map(|(name, (lo, hi))| {
        let min = lo.div_euclid(2) + lo.rem_euclid(2);
        let max = hi.div_euclid(2);
        (min <= max).then(|| (name, 0i64.clamp(min, max)))
    }).collect()
}

/// Can `guard` hold when `assumption` does? `false` only when both are
/// conjunctions of `variable <op> integer` and some variable has no value
/// left — anything else may hold.
pub fn guard_may_hold(guard: &Expr, assumption: &Expr) -> bool {
    let mut both: HashMap<String, (i64, i64)> = HashMap::new();
    if !intervals(assumption, &mut both) { return true; }
    let mut probe = both.clone();
    if !intervals(guard, &mut probe) {
        // a guard this reading does not cover: its integer conjuncts alone
        let mut conjuncts = Vec::new();
        fn split<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
            match e { Expr::BinaryOp { left, op: BinOp::And, right } => { split(&left.node, out); split(&right.node, out); } other => out.push(other) }
        }
        split(guard, &mut conjuncts);
        return !conjuncts.iter().any(|c| { let mut p = both.clone(); intervals(c, &mut p) && p.values().any(|(lo, hi)| lo > hi) });
    }
    !probe.values().any(|(lo, hi)| lo > hi)
}

/// A machine without the edges whose guard cannot hold under `assumption`.
pub fn machine_assuming(sm: &StateMachineSection, assumption: &Expr) -> (StateMachineSection, Vec<String>) {
    let mut out = sm.clone();
    let mut removed = Vec::new();
    out.transitions.retain(|t| match &t.node.guard {
        Some(g) if !guard_may_hold(&g.node, assumption) => { removed.push(format!("{} -> {}", t.node.from, t.node.to)); false }
        _ => true,
    });
    (out, removed)
}

/// `assuming = "amount > 500"` as an expression.
pub fn parse_assumption(text: &str) -> Result<Expr, String> {
    let e = super::desugar::parse_segment(text).ok_or_else(|| format!("`assuming = \"{}\"` is not an expression", text))?;
    let mut probe = HashMap::new();
    if !intervals(&e, &mut probe) {
        return Err(format!("`assuming = \"{}\"`: an assumption compares variables with integers, joined by `&&` (`amount > 500`, `n >= 1 && n <= 9`)", text));
    }
    if probe.values().any(|(lo, hi)| lo > hi) {
        return Err(format!("`assuming = \"{}\"` can never hold", text));
    }
    Ok(e)
}

/// One `[verify.before."Cell.state"]` entry.
#[derive(Clone)]
pub struct Spec {
    pub target: String,
    pub requires: Vec<String>,
    pub all: bool,
    pub assuming: Option<String>,
    /// `while = [...]`: the states in `requires` are where the other
    /// machines must be NOW, when the target is entered
    pub now: bool,
    /// `via = "Cell.slot"`: the required states are those of the instance the
    /// target's instance names in that slot
    pub via: Option<String>,
    /// a rule stated on an edge of a frame (`moves a -> b when …`): only the
    /// entries into the target FROM this state
    pub from: Option<String>,
}

/// The rules the skeletons state on their edges (`moves a -> b when Other.s
/// [via slot]`), as rules between machines: `verify` judges them like those
/// of soma.toml — on the bodies, and on the holes, whose model takes the
/// edge only under its condition.
pub fn frame_specs(program: &Program) -> Vec<Spec> {
    let mut out: Vec<Spec> = Vec::new();
    for cell in super::names::collect_cells(program) {
        if !cell.skeleton { continue; }
        for s in &cell.sections {
            let Section::Face(f) = &s.node else { continue };
            for d in &f.declarations {
                let frame = match &d.node { FaceDecl::Signal(sig) => sig.frame.as_ref(), FaceDecl::Tool(t) => t.frame.as_ref(), _ => None };
                for c in frame.map(|f| f.conditions.as_slice()).unwrap_or(&[]) {
                    if !c.machine.is_empty() || c.to == "*" { continue; }
                    let spec = Spec { target: format!("{}.{}", cell.name, c.to), requires: c.states.clone(), all: false, assuming: None, now: true,
                        via: c.via.as_ref().map(|v| format!("{}.{}", cell.name, v)), from: (c.from != "*").then(|| c.from.clone()) };
                    if !out.iter().any(|o| o.target == spec.target && o.requires == spec.requires && o.via == spec.via && o.from == spec.from) { out.push(spec); }
                }
            }
        }
    }
    out
}

/// The handlers ("Cell.handler") whose run may move a machine owned by one of
/// `kept` (cell addresses) — directly, through what they call, or by doing what
/// this reading cannot follow (an emit, a model, a delegate, a call it cannot
/// resolve). A cone search skips every other handler: it cannot change the
/// product state followed, and its failing only leaves that state as it was.
/// Resolution is by name, so homonyms in other cells only widen the set.
/// Builtins that run a handler this file does not name (see `touching`).
const OPAQUE: &[&str] = &["think", "think_json", "delegate", "horde", "vote", "horde_cancel", "await_approve", "await_signal",
    "await_sleep", "resume", "deliver", "cancel_wait", "_external_tool", "_std", "approve"];

fn touching(cells: &[&CellDef], kept: &HashSet<usize>) -> HashSet<String> {
    let handlers: HashMap<String, HashSet<String>> = cells.iter().map(|c| (c.name.clone(), c.sections.iter()
        .filter_map(|s| match &s.node { Section::OnSignal(on) => Some(on.signal_name.clone()), _ => None }).collect())).collect();
    let builtins = super::names::builtin_names();
    let mut touch: HashSet<String> = HashSet::new();
    let mut edges: Vec<(String, Vec<String>)> = Vec::new();
    for c in cells {
        let owns = kept.contains(&(*c as *const CellDef as usize));
        let own: HashSet<String> = handlers.get(&c.name).cloned().unwrap_or_default();
        for s in &c.sections {
            let Section::OnSignal(on) = &s.node else { continue };
            let me = format!("{}.{}", c.name, on.signal_name);
            let mut direct = false;
            let mut callees: Vec<String> = Vec::new();
            super::literals::for_each_expr(&on.body, &mut |e| match e {
                Expr::FnCall { name, .. } => {
                    if name == "transition" { if owns { direct = true; } }
                    else if OPAQUE.contains(&name.as_str()) { direct = true; }
                    else if own.contains(name) { callees.push(format!("{}.{}", c.name, name)); }
                    else {
                        let mut found = false;
                        for (cn, hs) in &handlers { if hs.contains(name) { callees.push(format!("{}.{}", cn, name)); found = true; } }
                        // a function value (it may be a handler); not a type or
                        // variant constructor, not an internal builtin
                        let lower = name.chars().next().map_or(false, |ch| ch.is_lowercase());
                        if !found && lower && !builtins.contains(name.as_str()) { direct = true; }
                    }
                }
                Expr::MethodCall { target, method, .. } => {
                    if method == "transition" { if owns { direct = true; } }
                    else if let Expr::Ident(t) = &target.node { if handlers.contains_key(t) { callees.push(format!("{}.{}", t, method)); } }
                }
                _ => {}
            });
            super::literals::for_each_stmt_deep(&on.body, &mut |st| match st {
                Statement::Emit { .. } => direct = true,
                Statement::MethodCall { target, method, .. } if handlers.contains_key(target) => callees.push(format!("{}.{}", target, method)),
                _ => {}
            });
            if direct { touch.insert(me.clone()); }
            edges.push((me, callees));
        }
    }
    loop {
        let mut changed = false;
        for (n, cs) in &edges { if !touch.contains(n) && cs.iter().any(|c| touch.contains(c)) { touch.insert(n.clone()); changed = true; } }
        if !changed { break; }
    }
    touch
}

/// `c` says the entry of `slot` at `key` does not exist: `slot.get(key) == ()`,
/// `!slot.has(key)`, either as one term of an `&&`.
fn says_absent(c: &Constraint, slot: &str, key: &str) -> bool {
    fn reads(e: &Expr, slot: &str, key: &str, how: &str) -> bool {
        matches!(e, Expr::MethodCall { target, method, args } if method == how && args.len() == 1
            && matches!(&target.node, Expr::Ident(t) if t == slot) && render_expr(&args[0].node) == key)
    }
    fn unit(e: &Expr) -> bool { matches!(e, Expr::Literal(Literal::Unit)) }
    fn absent(e: &Expr, slot: &str, key: &str) -> bool {
        match e {
            Expr::CmpOp { left, op: CmpOp::Eq, right } => (reads(&left.node, slot, key, "get") && unit(&right.node)) || (reads(&right.node, slot, key, "get") && unit(&left.node)),
            Expr::Not(i) => present(&i.node, slot, key),
            _ => false,
        }
    }
    fn present(e: &Expr, slot: &str, key: &str) -> bool {
        match e {
            Expr::CmpOp { left, op: CmpOp::Ne, right } => (reads(&left.node, slot, key, "get") && unit(&right.node)) || (reads(&right.node, slot, key, "get") && unit(&left.node)),
            Expr::Not(i) => absent(&i.node, slot, key),
            _ => reads(e, slot, key, "has"),
        }
    }
    fn there(c: &Constraint, slot: &str, key: &str) -> bool {
        match c {
            Constraint::Comparison { left, op: CmpOp::Ne, right } => (reads(&left.node, slot, key, "get") && unit(&right.node)) || (reads(&right.node, slot, key, "get") && unit(&left.node)),
            Constraint::Comparison { left, op: CmpOp::Eq, right } => match &right.node {
                Expr::Literal(Literal::Bool(true)) => present(&left.node, slot, key),
                Expr::Literal(Literal::Bool(false)) => absent(&left.node, slot, key),
                _ => false,
            },
            Constraint::Not(i) => says_absent(&i.node, slot, key),
            _ => false,
        }
    }
    match c {
        Constraint::Comparison { left, op: CmpOp::Eq, right } => match &right.node {
            Expr::Literal(Literal::Bool(true)) => absent(&left.node, slot, key),
            Expr::Literal(Literal::Bool(false)) => present(&left.node, slot, key),
            _ => (reads(&left.node, slot, key, "get") && unit(&right.node)) || (reads(&right.node, slot, key, "get") && unit(&left.node)),
        },
        Constraint::Not(i) => there(&i.node, slot, key),
        Constraint::And(a, b) => says_absent(&a.node, slot, key) || says_absent(&b.node, slot, key),
        _ => false,
    }
}

/// No cell of the program has a handler of that name: the name is the builtin.
fn cells_have_no_handler_named(cells: &[&CellDef], name: &str) -> bool {
    !cells.iter().any(|c| c.sections.iter().any(|s| matches!(&s.node, Section::OnSignal(o) if o.signal_name == name)))
}

const OPEN_MARK: &str = "\u{1f}open:";

/// `via` is sound only if the link of an entry never changes: the slot is
/// written by ONE handler, once, when the entry is created (after a
/// `require slot.get(k) == ()` on the same key), and never deleted.
/// The way to the one statement of `body` that writes `slot` (through `if`,
/// `for`, `while`): every statement that runs before it, those since the
/// innermost loop around it, and the conditions of the `if`s it is the
/// `then` of since that loop. `None`: the write is not a statement on such a way.
fn way_to<'s>(body: &'s [Spanned<Statement>], slot: &str) -> Option<(Vec<&'s Spanned<Statement>>, Vec<&'s Spanned<Statement>>, Vec<&'s Expr>)> {
    fn is_write(st: &Statement, slot: &str) -> bool {
        let writes = |m: &str| matches!(m, "set" | "put" | "delete" | "remove" | "push" | "append");
        match st {
            Statement::MethodCall { target, method, .. } => target == slot && writes(method),
            Statement::IndexSet { name, .. } => name.split(|ch| ch == '.' || ch == '[').next() == Some(slot),
            Statement::ExprStmt { expr } => matches!(&expr.node, Expr::MethodCall { target, method, .. } if matches!(&target.node, Expr::Ident(t) if t == slot) && writes(method)),
            _ => false,
        }
    }
    fn walk<'s>(body: &'s [Spanned<Statement>], slot: &str, all: &mut Vec<&'s Spanned<Statement>>, conds: &mut Vec<&'s Expr>, since: &mut (usize, usize)) -> bool {
        for st in body {
            if is_write(&st.node, slot) { return true; }
            let (n, k, was) = (all.len(), conds.len(), *since);
            match &st.node {
                Statement::If { condition, then_body, else_body } => {
                    conds.push(&condition.node);
                    if walk(then_body, slot, all, conds, since) { return true; }
                    conds.truncate(k); all.truncate(n);
                    if walk(else_body, slot, all, conds, since) { return true; }
                }
                Statement::For { body, .. } | Statement::While { body, .. } => {
                    *since = (n, k);
                    if walk(body, slot, all, conds, since) { return true; }
                    *since = was;
                }
                _ => {}
            }
            all.truncate(n);
            all.push(st);
        }
        false
    }
    let (mut all, mut conds, mut since) = (Vec::new(), Vec::new(), (0usize, 0usize));
    if !walk(body, slot, &mut all, &mut conds, &mut since) { return None; }
    let (since_loop, under) = (all[since.0..].to_vec(), conds[since.1..].to_vec());
    Some((all, since_loop, under))
}

fn link_written_once(cells: &[&CellDef], cell: &str, slot: &str) -> Result<(), String> {
    let Some(c) = cells.iter().find(|c| c.name == cell) else { return Err(format!("there is no cell `{}`", cell)) };
    let declared = c.sections.iter().any(|s| matches!(&s.node, Section::Memory(m) if m.slots.iter().any(|sl| sl.node.name == slot)));
    if !declared { return Err(format!("`{}` has no memory slot `{}`", cell, slot)); }
    let writes = |m: &str| matches!(m, "set" | "put" | "delete" | "remove" | "push" | "append");
    let mut writers: Vec<(String, Vec<(String, String)>)> = Vec::new();   // handler → (method, key text)
    for on in super::bodies::entries(c) {
        let mut found: Vec<(String, String)> = Vec::new();
        super::literals::for_each_stmt_deep(&on.body, &mut |st| match st {
            Statement::MethodCall { target, method, args } if target == slot && writes(method) =>
                found.push((method.clone(), args.first().map(|a| render_expr(&a.node)).unwrap_or_default())),
            Statement::IndexSet { name, index, .. } if name.split(|ch| ch == '.' || ch == '[').next() == Some(slot) =>
                found.push(("set".to_string(), render_expr(&index.node))),
            _ => {}
        });
        super::literals::for_each_expr(&on.body, &mut |e| if let Expr::MethodCall { target, method, args } = e {
            if matches!(&target.node, Expr::Ident(t) if t == slot) && writes(method) {
                found.push((method.clone(), args.first().map(|a| render_expr(&a.node)).unwrap_or_default()));
            }
        });
        // …and inside a string's `{…}` (`"{consult_of.set(id, c)}"`)
        super::literals::for_each_expr(&on.body, &mut |e| if let Expr::Literal(Literal::String(t)) = e {
            for seg in super::desugar::segments(t) {
                if let Some(x) = super::desugar::parse_segment(&seg) {
                    super::literals::for_each_in_expr(&x, &mut |y| if let Expr::MethodCall { target, method, args } = y {
                        if matches!(&target.node, Expr::Ident(t) if t == slot) && writes(method) {
                            found.push((format!("{} (in a string)", method), args.first().map(|a| render_expr(&a.node)).unwrap_or_default()));
                        }
                    });
                }
            }
        });
        if !found.is_empty() { writers.push((on.signal_name.clone(), found)); }
    }
    // an `[immutable]` slot: the run time refuses to rewrite or delete an entry
    // (the handler that tries fails, and nothing of it is kept) — written once,
    // whoever writes it
    let immutable = c.sections.iter().any(|s| matches!(&s.node, Section::Memory(m) if m.slots.iter().any(|sl| sl.node.name == slot
        && sl.node.properties.iter().any(|p| p.node.name() == "immutable"))));
    if immutable { return Ok(()); }
    // a writer that is still a hole: written once is judged on its body (an
    // `[immutable]` slot needs none, above)
    if let Some((h, _)) = writers.iter().find(|(h, _)| c.sections.iter().any(|s| matches!(&s.node, Section::OnSignal(o) if &o.signal_name == h && o.properties.iter().any(|p| p == HOLE)))) {
        return Err(format!("{}{} is written by the hole `{}` — that it is written once (one `set`, after `require {}.get(id) == () else …`, never deleted) is judged when it has a body", OPEN_MARK, slot, h, slot));
    }
    let rule = format!("`via = \"{}.{}\"` needs the link written once — by ONE signal, once, when the entry is created (`require {}.get(id) == () else Exists` before `{}.set(id, …)`), never rewritten nor deleted: keep the link in a slot of its own", cell, slot, slot, slot);
    let [(handler, ws)] = writers.as_slice() else {
        return Err(format!("{} — `{}` is written by {}", rule, slot, if writers.is_empty() { "no signal".to_string() } else { writers.iter().map(|(h, _)| format!("`{}`", h)).collect::<Vec<_>>().join(", ") }));
    };
    let [(method, key)] = ws.as_slice() else { return Err(format!("{} — `{}` writes it {} times", rule, handler, ws.len())) };
    if !matches!(method.as_str(), "set" | "put") { return Err(format!("{} — `{}` calls `{}.{}`", rule, handler, slot, method)); }
    let on = c.sections.iter().find_map(|s| match &s.node { Section::OnSignal(o) if &o.signal_name == handler => Some(o), _ => None });
    // the key is a VALUE that does not change between the guard and the write:
    // a parameter the handler never rebinds (`let id = k` between them made
    // the guard about one key and the write about another)
    let rebound = on.is_some_and(|o| {
        let mut names: HashSet<String> = HashSet::new();
        super::invariants::collect_binders_stmts(&o.body, &mut names);
        super::literals::for_each_stmt_deep(&o.body, &mut |st| match st {
            Statement::Let { name, .. } | Statement::Assign { name, .. } => { names.insert(name.clone()); }
            Statement::For { var, .. } => { names.insert(var.clone()); }
            _ => {}
        });
        names.contains(key)
    });
    // or a local bound ONCE, by a `let` at the top of the body, before the guard
    // (`let id = "AD-{n}"`, an id the handler makes) and never assigned again:
    // the guard and the write read the same value
    let local_once = on.is_some_and(|o| {
        if o.params.iter().any(|p| &p.name == key) { return false; }
        let mut binders: HashSet<String> = HashSet::new();
        super::invariants::collect_binders_stmts(&o.body, &mut binders);
        if binders.contains(key) { return false; }
        let mut count = 0usize; let mut assigned = false;
        super::literals::for_each_stmt_deep(&o.body, &mut |st| match st {
            Statement::Let { name, .. } if name == key => { count += 1; }
            Statement::Assign { name, .. } if name == key => { assigned = true; }
            Statement::For { var, .. } if var == key => { assigned = true; }
            _ => {}
        });
        count == 1 && !assigned && way_to(&o.body, slot).map_or_else(
            || o.body.iter().any(|st| matches!(&st.node, Statement::Let { name, .. } if name == key)),
            |(all, _, _)| all.iter().any(|st| matches!(&st.node, Statement::Let { name, .. } if name == key)))
    });
    if !local_once && (!on.is_some_and(|o| o.params.iter().any(|p| &p.name == key)) || rebound) {
        return Err(format!("{} — `{}` writes it at the key `{}`, which is not one of its parameters left as it came", rule, handler, key));
    }
    // nothing between the guard and the write lets another run in: not a
    // `[task]` (an `await`, a `think()` end its step and let a second task
    // pass the same guard)
    if on.is_some_and(|o| o.properties.iter().any(|p| p == "task")) {
        return Err(format!("{} — `{}` is a `[task]`: another run may pass the guard while it waits, and write the link again", rule, handler));
    }
    // the creation guard, at the top level of the writer, before the write
    let Some(o) = on else { return Err(format!("{} — `{}` writes it without refusing an existing entry first", rule, handler)) };
    // (the first statement of the body that writes the link, at any depth)
    let writes_link = |st: &Spanned<Statement>| {
        let mut found = false;
        let one = std::slice::from_ref(st);
        super::literals::for_each_stmt_deep(one, &mut |x| if matches!(x, Statement::MethodCall { target, method, .. } if target == slot && writes(method))
            || matches!(x, Statement::IndexSet { name, .. } if name.split(|ch| ch == '.' || ch == '[').next() == Some(slot)) { found = true; });
        super::literals::for_each_expr(one, &mut |e| if matches!(e, Expr::MethodCall { target, method, .. } if matches!(&target.node, Expr::Ident(t) if t == slot) && writes(method)) { found = true; });
        found
    };
    // What runs before the write, each time it is reached: the statements
    // before it in its block and in the blocks around it — from the innermost
    // loop on, since a loop reaches the write again — and the `if` conditions
    // it stands under. (A write inside an expression: the top-level statements before it.)
    let (before, under): (Vec<&Spanned<Statement>>, Vec<&Expr>) = match way_to(&o.body, slot) {
        Some((_, since_loop, conds)) => (since_loop, conds),
        None => { let at = o.body.iter().position(writes_link).unwrap_or(o.body.len()); (o.body[..at].iter().collect(), Vec::new()) }
    };
    // (`let was = slot.get(k)`, bound once on the way: what the slot held there)
    let held = |name: &str, of: &str| before.iter().filter(|st| matches!(&st.node, Statement::Let { name: n, .. } | Statement::Assign { name: n, .. } if n == name)).count() == 1
        && before.iter().any(|st| matches!(&st.node, Statement::Let { name: n, value } if n == name
            && matches!(&value.node, Expr::MethodCall { target, method, args } if method == "get" && args.len() == 1 && matches!(&target.node, Expr::Ident(t) if t == of) && render_expr(&args[0].node) == *key)));
    // `if slot.get(k) != () { …  return … }` (or `slot.has(k)`): the handler leaves when the entry is there
    let leaves_if_there = |st: &Spanned<Statement>, of: &str| -> bool {
        let Statement::If { condition, then_body, else_body } = &st.node else { return false };
        if !else_body.is_empty() || !matches!(then_body.last().map(|x| &x.node), Some(Statement::Return { .. })) { return false; }
        let unit = |x: &Expr| matches!(x, Expr::Literal(Literal::Unit));
        let read = |x: &Expr| match x {
            Expr::MethodCall { target, method, args } => method == "get" && args.len() == 1 && matches!(&target.node, Expr::Ident(t) if t == of) && render_expr(&args[0].node) == *key,
            Expr::Ident(v) => held(v, of),
            _ => false,
        };
        match &condition.node {
            Expr::CmpOp { left, op: CmpOp::Ne, right } => (read(&left.node) && unit(&right.node)) || (read(&right.node) && unit(&left.node)),
            Expr::MethodCall { target, method, args } => method == "has" && args.len() == 1 && matches!(&target.node, Expr::Ident(t) if t == of) && render_expr(&args[0].node) == *key,
            _ => false,
        }
    };
    let refuses = |of: &str| before.iter().any(|st| matches!(&st.node, Statement::Require { constraint, .. } if says_absent(&constraint.node, of, key)) || leaves_if_there(st, of));
    // `if slot.get(k) == () { slot.set(k, v) }` (or `!slot.has(k)`; or through
    // `let was = slot.get(k)` — the link has this one write: nothing fills it in between)
    let held = |name: &str| held(name, slot);
    let absent = |e: &Expr| -> bool {
        let unit = |x: &Expr| matches!(x, Expr::Literal(Literal::Unit));
        let read = |x: &Expr| match x {
            Expr::MethodCall { target, method, args } => method == "get" && args.len() == 1 && matches!(&target.node, Expr::Ident(t) if t == slot) && render_expr(&args[0].node) == *key,
            Expr::Ident(v) => held(v),
            _ => false,
        };
        match e {
            Expr::CmpOp { left, op: CmpOp::Eq, right } => (read(&left.node) && unit(&right.node)) || (read(&right.node) && unit(&left.node)),
            Expr::Not(i) => matches!(&i.node, Expr::MethodCall { target, method, args } if method == "has" && args.len() == 1 && matches!(&target.node, Expr::Ident(t) if t == slot) && render_expr(&args[0].node) == *key),
            _ => false,
        }
    };
    // 1. `require slot.get(k) == () else …` (or `!slot.has(k)`) on the link itself
    let guarded = refuses(slot) || under.iter().any(|c| absent(c))
    // 2. a key no entry can have: made from this cell's `next_id()`, which never
    //    gives the same number twice — `let id = "rc-{next_id()}"`, or through
    //    `let n = next_id()`; the link's one writer writes it at such keys only
        || {
            let once = |name: &str| -> Option<&Expr> {
                let mut binders: HashSet<String> = HashSet::new();
                super::invariants::collect_binders_stmts(&o.body, &mut binders);
                if binders.contains(name) || o.params.iter().any(|p| p.name == name) { return None; }
                let (mut count, mut assigned) = (0usize, false);
                super::literals::for_each_stmt_deep(&o.body, &mut |st| match st {
                    Statement::Let { name: n, .. } if n == name => { count += 1; }
                    Statement::Assign { name: n, .. } if n == name => { assigned = true; }
                    Statement::For { var, .. } if var == name => { assigned = true; }
                    _ => {}
                });
                if count != 1 || assigned { return None; }
                before.iter().find_map(|st| match &st.node { Statement::Let { name: n, value } if n == name => Some(&value.node), _ => None })
            };
            let counter = |e: &Expr| matches!(e, Expr::FnCall { name, args } if name == "next_id" && args.is_empty());
            // the number itself, or a text with that number as its one `{…}`
            let from_counter = |e: &Expr| -> bool {
                if counter(e) { return true; }
                let Expr::Literal(Literal::String(t)) = e else { return false };
                let segs = super::desugar::segments(t);
                let [seg] = segs.as_slice() else { return false };
                match super::desugar::parse_segment(seg) {
                    Some(x) if counter(&x) => true,
                    Some(Expr::Ident(n)) => once(&n).is_some_and(counter),
                    _ => false,
                }
            };
            cells_have_no_handler_named(cells, "next_id") && once(key).is_some_and(from_counter)
        }
    // 3. the same refusal on another slot of the cell that this handler fills
    //    at the same key before the link, and that nothing ever empties: an
    //    entry of the link has one there, so none there is none here
        || c.sections.iter().filter_map(|s| match &s.node { Section::Memory(m) => Some(m), _ => None }).flat_map(|m| m.slots.iter())
            .map(|sl| sl.node.name.as_str()).filter(|other| *other != slot).any(|other| {
                if !refuses(other) { return false; }
                let fills = |method: &str, args: &[Spanned<Expr>]| matches!(method, "set" | "put") && args.len() == 2
                    && render_expr(&args[0].node) == *key && !matches!(args[1].node, Expr::Literal(Literal::Unit));
                let filled = before.iter().any(|st| match &st.node {
                    Statement::MethodCall { target, method, args } => target == other && fills(method, args),
                    Statement::ExprStmt { expr } => matches!(&expr.node, Expr::MethodCall { target, method, args }
                        if matches!(&target.node, Expr::Ident(t) if t == other) && fills(method, args)),
                    _ => false,
                });
                if !filled { return false; }
                // (never emptied, by any handler of the cell: no delete, no `()` put there, not replaced whole)
                let mut emptied = false;
                for h in super::bodies::entries(c) {
                    super::literals::for_each_stmt_deep(&h.body, &mut |st| match st {
                        Statement::MethodCall { target, method, args } if target == other =>
                            if !matches!(method.as_str(), "set" | "put") || args.get(1).map_or(true, |v| matches!(v.node, Expr::Literal(Literal::Unit))) { emptied = true; },
                        Statement::Assign { name, .. } | Statement::Let { name, .. } if name == other => emptied = true,
                        Statement::IndexSet { name, value, .. } if name.split(|ch| ch == '.' || ch == '[').next() == Some(other) =>
                            if matches!(value.node, Expr::Literal(Literal::Unit)) || name != other { emptied = true; },
                        _ => {}
                    });
                    super::literals::for_each_expr(&h.body, &mut |e| match e {
                        Expr::MethodCall { target, method, args } if matches!(&target.node, Expr::Ident(t) if t == other) => match method.as_str() {
                            "delete" | "remove" | "clear" | "push" | "append" | "pop" => emptied = true,
                            "set" | "put" => if args.get(1).map_or(true, |v| matches!(v.node, Expr::Literal(Literal::Unit))) { emptied = true; },
                            _ => {}
                        },
                        // (inside a string's `{…}`: not read here)
                        Expr::Literal(Literal::String(t)) if t.contains(&format!("{}.", other)) && !super::desugar::segments(t).is_empty() => emptied = true,
                        _ => {}
                    });
                }
                !emptied
            });
    if !guarded { return Err(format!("{} — `{}` writes it without refusing an existing entry first", rule, handler)); }
    Ok(())
}

/// One search: `group`'s rules over the machines of their cone (`cone`) or
/// over every machine. `shared`: the rules are searched together because
/// they have the same cone — each is then answered as its own search would.
#[allow(clippy::too_many_arguments)]
fn attempt(exposed: &Program, cells: &[&CellDef], group: &[&Spec], cone: bool, shared: bool,
           assumption: Option<&Expr>, assuming: Option<&String>, via: Option<&String>, link: Option<&(String, String)>) -> Vec<super::verify::VerifyCheck> {
    use super::verify::VerifyCheck;
    // (the keys are this search's own: none is left for the next, none kept after)
    struct Keys;
    impl Drop for Keys { fn drop(&mut self) { KEYS.with(|k| *k.borrow_mut() = Default::default()); } }
    KEYS.with(|k| *k.borrow_mut() = Default::default());
    let _keys = Keys;
    let mut out: Vec<VerifyCheck> = Vec::new();
        let mut machines: Vec<Machine> = Vec::new();
        let mut dropped: Vec<String> = Vec::new();
        for cell in cells {
            for section in &cell.sections {
                let Section::State(sm) = &section.node else { continue };
                let sm = match assumption {
                    Some(a) => { let (m, gone) = machine_assuming(sm, a); dropped.extend(gone.into_iter().map(|g| format!("{}: {}", cell.name, g))); m }
                    None => sm.clone(),
                };
                let graph = super::temporal::StateMachineGraph::from_ast(&sm);
                let mut states: Vec<String> = graph.states.iter().cloned().collect();
                states.sort();
                let index = |s: &str| states.iter().position(|x| x == s);
                let mut edges: HashMap<(usize, usize), Vec<Spanned<Statement>>> = HashMap::new();
                for t in &sm.transitions {
                    let Some(to) = index(&t.node.to) else { continue };
                    let froms: Vec<usize> = if t.node.from == "*" {
                        (0..states.len()).filter(|i| *i != to && !t.node.except.contains(&states[*i])).collect()
                    } else { index(&t.node.from).into_iter().collect() };
                    for f in froms { edges.entry((f, to)).or_default().extend(t.node.effect.iter().cloned()); }
                }
                machines.push(Machine { owner: *cell as *const CellDef as usize, cell: cell.name.clone(), name: sm.name.clone(), initial: index(&sm.initial).unwrap_or(0), states, edges: edges.into_iter().map(|(k, v)| (k, Rc::new(v))).collect() });
            }
        }
        // CONE OF INFLUENCE: first, only the machines the rules name (plus any
        // machine whose edges run effects — those may call handlers). The others
        // are left out: their status reads as unknown (a condition on it goes
        // both ways) and their transitions succeed. That is MORE behaviours than
        // the program has — a failing transition aborts the handler (nothing
        // moves) and a `try` already keeps the state before it — so a ✓ here
        // holds for the program. Anything short of a ✓ on every rule of the
        // group: the search is run again over every machine, as before.
        let mut sliced: HashSet<usize> = HashSet::new();
        if cone {
            let named: HashSet<&str> = group.iter()
                .flat_map(|s| std::iter::once(s.target.as_str()).chain(s.requires.iter().map(|r| r.as_str())))
                .filter_map(|n| n.split_once('.').map(|(c, _)| c)).collect();
            let unqualified = group.iter().any(|s| std::iter::once(&s.target).chain(s.requires.iter()).any(|n| !n.contains('.')));
            if unqualified { return out; }
            machines.retain(|m| {
                let keep = named.contains(m.cell.as_str()) || m.edges.values().any(|e| !e.is_empty());
                if !keep { sliced.insert(m.owner); }
                keep
            });
            // (a cone that leaves nothing out is the full search for its rule)
        }
        // `Cell.state` → (machine, state)
        let resolve = |name: &str| -> Result<(usize, usize), String> {
            let found: Vec<(usize, usize)> = match name.split_once('.') {
                Some((cell, state)) => machines.iter().enumerate().filter(|(_, m)| m.cell == cell)
                    .filter_map(|(i, m)| m.states.iter().position(|s| s == state).map(|s| (i, s))).collect(),
                None => machines.iter().enumerate().filter_map(|(i, m)| m.states.iter().position(|s| s == name).map(|s| (i, s))).collect(),
            };
            match found.as_slice() {
                [one] => Ok(*one),
                [] => Err(format!("`{}` is not a state of any machine{}", name, if name.contains('.') { "" } else { " (write `Cell.state`)" })),
                _ => Err(format!("`{}` is a state of several machines — write `Cell.state`", name)),
            }
        };
        let mut watched: HashMap<(usize, usize), u32> = HashMap::new();
        let mut props: Vec<Property> = Vec::new();
        for s in group {
            let said = format!("{}{}", via.as_ref().map(|v| format!(" via {}", v)).unwrap_or_default(), assuming.as_ref().map(|a| format!(", assuming {}", a)).unwrap_or_default());
            let label = if s.now { format!("entering {}{} while {}{}", s.target, s.from.as_ref().map(|f| format!(" from {}", f)).unwrap_or_default(), s.requires.join(" | "), said) }
                else { format!("before {} requires {}{}{}", s.target, if s.all { "each of " } else { "" }, s.requires.join(if s.all { ", " } else { " | " }), said) };
            let parts: Result<Vec<(usize, usize)>, String> = s.requires.iter().map(|r| resolve(r)).collect();
            match (resolve(&s.target), parts) {
                // every instance is in its initial state from the start, by
                // no transition: nothing can come before it, and a ✓ there
                // would say nothing
                (Ok(target), Ok(_)) if machines[target.0].initial == target.1 => out.push(VerifyCheck::Fail(format!(
                    "{}: `{}` is the initial state of {}.{} — an instance is there from the start, by no transition, so nothing can be required before it. State the rule on the state the guarded signal moves to (give that signal an edge to take)",
                    label, s.target, machines[target.0].cell, machines[target.0].name), None)),
                (Ok(target), Ok(parts)) if s.now => {
                    if parts.iter().any(|(m, _)| *m == target.0) {
                        out.push(VerifyCheck::Fail(format!("{}: `while` names a state of the target's own machine — its edges already say where it comes from", label), None));
                    } else {
                        let from = s.from.as_ref().and_then(|f| machines[target.0].states.iter().position(|x| x == f));
                        props.push(Property { label, target, needs: Vec::new(), all: false, now: parts, from });
                    }
                }
                (Ok(target), Ok(parts)) => {
                    let needs = parts.into_iter().map(|p| { let n = watched.len() as u32; *watched.entry(p).or_insert(n) }).collect();
                    let from = s.from.as_ref().and_then(|f| machines[target.0].states.iter().position(|x| x == f));
                    props.push(Property { label, target, needs, all: s.all, now: Vec::new(), from });
                }
                (Err(e), _) | (_, Err(e)) => out.push(VerifyCheck::Fail(format!("{}: {}", label, e), None)),
            }
        }
        if props.is_empty() { return out; }
        // with a link, the machines a rule requires states of follow the instance
        // the target's instance names; the target's own machine, the target's
        let mut secondary: HashSet<usize> = HashSet::new();
        if let Some((lc, _)) = link {
            for p in &props {
                if machines[p.target.0].cell != *lc {
                    for s in group { out.push(VerifyCheck::Fail(format!("before {}: `via` names a slot of `{}`, and the target is a state of `{}` — the link is read from the target's cell", s.target, lc, machines[p.target.0].cell), None)); }
                    continue;
                }
                let required: Vec<usize> = if p.now.is_empty() { watched.iter().filter(|(_, b)| p.needs.contains(b)).map(|((m, _), _)| *m).collect() } else { p.now.iter().map(|(m, _)| *m).collect() };
                for m in required {
                    if machines[m].cell == *lc { continue; }
                    secondary.insert(m);
                }
            }
        }
        if machines.len() > 12 || machines.iter().any(|m| m.states.len() > 250) || watched.len() > 60 {
            for p in &props { out.push(VerifyCheck::Fail(format!("{}: not explored — more than 12 machines in this search (the rule's cone, or the whole program), 250 states in one machine or 60 required states", p.label), None)); }
            return out;
        }

        // entry points: (label, cell, body, parameters, each transition a step of its own?)
        struct Entry<'e> { label: String, cell: &'e CellDef, body: &'e [Spanned<Statement>], params: &'e [Param], task: bool }
        let mut entries: Vec<Entry> = Vec::new();
        for cell in cells {
            for (i, section) in cell.sections.iter().enumerate() {
                match &section.node {
                    Section::OnSignal(on) => entries.push(Entry { label: format!("{}.{}", cell.name, on.signal_name), cell, body: &on.body, params: &on.params,
                        task: on.properties.iter().any(|p| p == "task") }),
                    Section::Every(e) | Section::After(e) => entries.push(Entry { label: format!("{} timer #{}", cell.name, i), cell, body: &e.body, params: &[], task: e.task }),
                    _ => {}
                }
            }
        }
        let prune = if sliced.is_empty() { None } else { Some(touching(cells, &machines.iter().map(|m| m.owner).collect())) };
        let masks = moving_masks(cells, &machines);
        let mut engine = Engine { cells: cells.to_vec(), machines, sliced: sliced.clone(), prune, masks, watched, props, broken: BTreeMap::new(), site: BTreeMap::new(), unsupported: None, names: super::desugar::program_names(exposed), link: link.cloned(), secondary: secondary.clone(), moves: 0, forced: false, variants: variant_names(exposed), top: exposed.cells.iter().map(|c| &c.node as *const CellDef as usize).collect(), parent_of: {
            fn walk(c: &CellDef, out: &mut HashMap<usize, usize>) {
                for s in &c.sections { if let Section::Interior(i) = &s.node { for x in &i.cells { out.insert(&x.node as *const CellDef as usize, c as *const CellDef as usize); walk(&x.node, out); } } }
            }
            let mut out = HashMap::new();
            for c in &exposed.cells { walk(&c.node, &mut out); }
            out
        }, returned: Set::new(), broke: Set::new(), continued: Set::new(),
            cell_ix: HashMap::new(), handler_ix: HashMap::new(), first_ix: HashMap::new(), slots_ix: HashMap::new(), facts: HashMap::new(), segs: HashMap::new(), summaries: Default::default(), named: Default::default(), deepest: Default::default(), renames: HashMap::new() };
        engine.index();
        let mut start = Abs { cur: [0; 12], seen: 0 };
        for (m, mach) in engine.machines.iter().enumerate() { start.cur[m] = mach.initial as u8; }
        for (m, mach) in engine.machines.iter().enumerate() {
            if let Some(bit) = engine.watched.get(&(m, mach.initial)) { start.seen |= 1 << bit; }
        }
        let mut seen: HashSet<Abs> = HashSet::new();
        let mut from: HashMap<Abs, (Abs, String)> = HashMap::new();
        let mut queue: VecDeque<Abs> = VecDeque::new();
        seen.insert(start.clone());
        queue.push_back(start.clone());
        let mut refused = false;
        // property → (the state the breaking step started from, the entry)
        let mut witness: BTreeMap<usize, (Abs, String)> = BTreeMap::new();
        'search: while let Some(state) = queue.pop_front() {
            for entry in &entries {
                if !entry.label.contains(" timer #") {
                    if let Some(p) = &engine.prune { if !p.contains(&entry.label) { continue; } }
                }
                let mut env = HashMap::new();
                for p in entry.params { env.insert(p.name.clone(), format!("e:{}", p.name)); }
                let frame = Frame { cell: entry.cell, env: Rc::new(env), uid: "".into(), depth: 0, status: Rc::default(), derived: Rc::default() };
                let mut init = Set::new();
                init.insert(Exec { st: state.clone(), bind: Bind::default() });
                let before: BTreeSet<usize> = engine.broken.keys().copied().collect();
                let flow = engine.block(entry.body, &frame, init, &entry.label);
                let mut ends: Vec<Abs> = flow.normal.into_iter().chain(flow.returned).chain(flow.broke).chain(flow.continued).map(|e| e.st).collect();
                // a `[task]` commits between its steps and others run in
                // between: every state it passed through is one it can stop in
                if entry.task { ends.extend(engine.task_states(entry.body, &frame, &state, &entry.label)); }
                for i in engine.broken.keys() {
                    if !before.contains(i) { witness.insert(*i, (state.clone(), entry.label.clone())); }
                }
                for next in ends {
                    if seen.insert(next.clone()) {
                        from.insert(next.clone(), (state.clone(), entry.label.clone()));
                        queue.push_back(next);
                        if seen.len() > LIMIT { refused = true; break 'search; }
                    }
                }
            }
        }
        let shape = engine.machines.iter().map(|m| format!("{}.{} ({})", m.cell, m.name, m.states.len())).collect::<Vec<_>>().join(" × ");
        let assumed = if dropped.is_empty() { String::new() } else { format!("; edges whose guard cannot hold then, left out: {}", dropped.join(", ")) };
        for (i, p) in engine.props.iter().enumerate() {
            if let Some(why) = &engine.unsupported {
                out.push(VerifyCheck::Fail(format!("{}: not proven — {}", p.label, why), None));
            } else if let Some((at, entry)) = witness.get(&i) {
                // the invocations that lead there, then the one that breaks it
                let mut steps = vec![format!("{}  ← enters {} here", entry, engine.machines[p.target.0].states[p.target.1])];
                let mut cur = at.clone();
                while let Some((prev, by)) = from.get(&cur) { steps.push(by.clone()); cur = prev.clone(); }
                steps.reverse();
                let show = |a: &Abs| a.cur.iter().take(engine.machines.len()).enumerate().map(|(m, s)| format!("{}={}", engine.machines[m].cell, engine.machines[m].states[*s as usize])).collect::<Vec<_>>().join(", ");
                let moved = engine.site.get(&i).map(|at| engine.where_moved(p, *at, entry)).unwrap_or_default();
                out.push(VerifyCheck::Fail(
                    format!("{}: a run of the program's handlers enters `{}` without it (from {}){}{}", p.label, engine.machines[p.target.0].states[p.target.1], show(at), assumed, moved),
                    Some(steps)));
            } else if refused {
                out.push(VerifyCheck::Fail(format!("{}: refused — more than {} product states over {} (the search is exhaustive or it is not a proof)", p.label, LIMIT, shape), None));
            } else {
                // (searched with other rules: the states this rule's own search explores —
                // those of the shared search, without the other rules' required states)
                let explored = if !shared { seen.len() } else {
                    let mask: u64 = p.needs.iter().fold(0, |m, b| m | (1 << b));
                    seen.iter().map(|a| (&a.cur, a.seen & mask)).collect::<HashSet<_>>().len()
                };
                out.push(VerifyCheck::Pass(format!("{} — every run of the handlers, {} product state(s) explored over {}{}", p.label, explored, shape, assumed)));
            }
        }
        out
}

/// The cells a rule names: what its cone is made from.
fn cone_key(s: &Spec) -> Option<BTreeSet<&str>> {
    let names = || std::iter::once(&s.target).chain(s.requires.iter());
    if names().any(|n| !n.contains('.')) { return None; }
    Some(names().filter_map(|n| n.split_once('.').map(|(c, _)| c)).collect())
}

/// Check the cross-machine properties. Empty when there is none.
pub fn check(program: &Program, specs: &[Spec]) -> Vec<super::verify::VerifyResult> {
    use super::verify::{VerifyCheck, VerifyResult};
    if specs.is_empty() { return Vec::new(); }
    let exposed = super::desugar::expose_in_place(program);
    let mut cells: Vec<&CellDef> = super::names::collect_cells(&exposed).into_iter()
        .filter(|c| matches!(c.kind, CellKind::Cell | CellKind::Agent)).collect();
    // top-level cells first: a bare call goes to a top-level handler, never
    // to an interior cell's homonym (the search took the first in file order)
    cells.sort_by_key(|c| !exposed.cells.iter().any(|t| std::ptr::eq(&t.node, *c)));
    let mut result = VerifyResult {
        machine_name: "product".to_string(), states: vec![], initial: String::new(), terminal_states: vec![], transitions: vec![], checks: vec![],
    };
    // properties that share an assumption share a search
    // (…and a link: `via` changes which instance of the other machines is followed)
    let mut groups: Vec<((Option<String>, Option<String>), Vec<&Spec>)> = Vec::new();
    for s in specs {
        let k = (s.assuming.clone(), s.via.clone());
        match groups.iter_mut().find(|g| g.0 == k) { Some(g) => g.1.push(s), None => groups.push((k, vec![s])) }
    }
    // Each group is prepared (what can be said of it before any search), then
    // the searches of ALL the groups run, then each group is concluded, in order.
    struct Prep<'s> { assuming: Option<String>, via: Option<String>, group: Vec<&'s Spec>, link: Option<(String, String)>, assumption: Option<Expr>, cones: Vec<Vec<usize>> }
    let mut said: Vec<Vec<VerifyCheck>> = Vec::new();
    let mut preps: Vec<Option<Prep>> = Vec::new();
    for ((assuming, via), group) in groups {
        let mut pre: Vec<VerifyCheck> = Vec::new();
        let prep = 'prep: {
            // soma.toml states its rules for every program of its folder: a rule
            // that names only cells this program does not have is about another
            // program (a neighbour file failed on `there is no cell Tir`) — a
            // note here. A rule naming one of its cells and a missing one is a
            // typo, and stays an error below.
            let group: Vec<&Spec> = group.into_iter().filter(|s| {
                let named: Vec<&str> = std::iter::once(s.target.as_str()).chain(s.requires.iter().map(|r| r.as_str())).chain(via.as_deref())
                    .filter_map(|n| n.split_once('.').map(|(c, _)| c)).collect();
                if named.is_empty() || named.iter().any(|c| cells.iter().any(|x| x.name == *c)) { return true; }
                let mut names: Vec<&str> = named.clone();
                names.sort();
                names.dedup();
                pre.push(VerifyCheck::Note(format!(
                    "soma.toml: the rule on `{}` names {} — no cell of this program; it applies to another program of this folder, so it is not checked here",
                    s.target, names.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", "))));
                false
            }).collect();
            if group.is_empty() { break 'prep None; }
            let link: Option<(String, String)> = match via.as_deref() {
                None => None,
                Some(v) => match v.split_once('.') {
                    Some((c, sl)) => match link_written_once(&cells, c, sl) {
                        Ok(()) => Some((c.to_string(), sl.to_string())),
                        Err(e) if e.starts_with(OPEN_MARK) => { for s in &group { pre.push(VerifyCheck::Warning(format!("open obligation — before {} via {}: {}", s.target, v, e.trim_start_matches(OPEN_MARK)))); } break 'prep None; }
                        Err(e) => { for s in &group { pre.push(VerifyCheck::Fail(format!("before {}: not proven — {}", s.target, e), None)); } break 'prep None; }
                    },
                    None => { for s in &group { pre.push(VerifyCheck::Fail(format!("before {}: `via = \"{}\"` names a slot as `Cell.slot`", s.target, v), None)); } break 'prep None; }
                },
            };
            let assumption = match assuming.as_deref().map(parse_assumption) {
                Some(Err(e)) => { for s in &group { pre.push(VerifyCheck::Fail(format!("before {}: {}", s.target, e), None)); } break 'prep None; }
                Some(Ok(e)) => Some(e),
                None => None,
            };
            // first one cone per rule (each as small as the rule); the rules whose cone
            // falls short of a ✓ — and only they — are then searched together over
            // every machine. (Per rule: in a large program one rule left open by a
            // hole sent every other rule of the group to the full product.)
            //
            // Rules that name the same cells have the same cone, and their searches
            // differ only in the required states each remembers: they are searched
            // ONCE, together, and each is given the answer its own search gives
            // (when all of them are proven — otherwise each is searched alone, as
            // before).
            let mut cones: Vec<(Option<BTreeSet<&str>>, Vec<usize>)> = Vec::new();
            for (i, s) in group.iter().enumerate() {
                let k = cone_key(s);
                match cones.iter_mut().find(|c| k.is_some() && c.0 == k) { Some(c) => c.1.push(i), None => cones.push((k, vec![i])) }
            }
            let cones = cones.into_iter().map(|c| c.1).collect();
            Some(Prep { assuming, via, group, link, assumption, cones })
        };
        said.push(pre);
        preps.push(prep);
    }
    // The cone searches are independent of one another: they run on every core.
    let jobs: Vec<(usize, &Vec<usize>)> = preps.iter().enumerate()
        .flat_map(|(g, p)| p.iter().flat_map(move |p| p.cones.iter().map(move |members| (g, members)))).collect();
    let (cells_ref, exposed_ref, preps_ref) = (&cells[..], &exposed, &preps);
    // A job: the rules of one cone searched together (`shared`), or one rule alone.
    let search = |job: &(usize, Vec<usize>, bool)| -> Vec<VerifyCheck> {
        let p = preps_ref[job.0].as_ref().expect("a job of a prepared group");
        let specs: Vec<&Spec> = job.1.iter().map(|i| p.group[*i]).collect();
        attempt(exposed_ref, cells_ref, &specs, true, job.2, p.assumption.as_ref(), p.assuming.as_ref(), p.via.as_ref(), p.link.as_ref())
    };
    let names = super::desugar::program_names(exposed_ref).1;
    let run_all = |jobs: &[(usize, Vec<usize>, bool)]| -> Vec<Vec<VerifyCheck>> {
        let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(jobs.len());
        if workers <= 1 { return jobs.iter().map(&search).collect(); }
        let next = std::sync::atomic::AtomicUsize::new(0);
        let done: std::sync::Mutex<Vec<(usize, Vec<VerifyCheck>)>> = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..workers {
                // (a search recurses through the handlers it follows, as deep as they call)
                std::thread::Builder::new().stack_size(512 * 1024 * 1024).spawn_scoped(scope, || {
                    // ("is this name a cell?" is asked of the thread's own program)
                    super::names::set_program_cells(names.clone());
                    loop {
                        let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(job) = jobs.get(n) else { break };
                        let found = search(job);
                        done.lock().unwrap().push((n, found));
                    }
                }).expect("spawn a search thread");
            }
        });
        let mut done = done.into_inner().unwrap();
        done.sort_by_key(|d| d.0);
        done.into_iter().map(|d| d.1).collect()
    };
    let mut per_rule: Vec<Vec<Option<Vec<VerifyCheck>>>> = preps.iter().map(|p| p.as_ref().map_or(Vec::new(), |p| p.group.iter().map(|_| None).collect())).collect();
    let first: Vec<(usize, Vec<usize>, bool)> = jobs.iter().map(|(g, members)| (*g, (*members).clone(), members.len() > 1)).collect();
    // a rule the shared search of its cone proves is proven; one it does not is
    // searched alone, for the run its own search finds — these, too, on every core
    let mut alone: Vec<(usize, Vec<usize>, bool)> = Vec::new();
    for (job, found) in first.iter().zip(run_all(&first)) {
        if !job.2 { per_rule[job.0][job.1[0]] = Some(found); continue; }
        if found.len() != job.1.len() { alone.extend(job.1.iter().map(|i| (job.0, vec![*i], false))); continue; }
        for (i, c) in job.1.iter().zip(found) {
            if matches!(c, VerifyCheck::Pass(_)) { per_rule[job.0][*i] = Some(vec![c]); } else { alone.push((job.0, vec![*i], false)); }
        }
    }
    for (job, found) in alone.iter().zip(run_all(&alone)) { per_rule[job.0][job.1[0]] = Some(found); }
    for ((pre, prep), found) in said.into_iter().zip(&preps).zip(per_rule) {
        result.checks.extend(pre);
        let Some(Prep { assuming, via, group, link, assumption, .. }) = prep else { continue };
        let mut kept: Vec<VerifyCheck> = Vec::new();
        let mut rest: Vec<&Spec> = Vec::new();
        // what the cone said of a rule it did not prove: shown in place of a
        // full search that could not be explored (it may be spurious — the
        // machines outside the cone read as unknown — but it names the run)
        let mut cone_said: Vec<VerifyCheck> = Vec::new();
        for (i, out) in found.into_iter().enumerate() {
            let out = out.unwrap_or_default();
            // a cone that proves its rule keeps its verdict; one that does not sends
            // its rule to the search over every machine
            let proved = !out.is_empty() && out.iter().all(|c| matches!(c, VerifyCheck::Pass(_)));
            if proved { kept.extend(out); } else { rest.push(group[i]); cone_said.extend(out.into_iter().filter(|c| !matches!(c, VerifyCheck::Pass(_)))); }
        }
        if !rest.is_empty() {
            let out = attempt(&exposed, &cells, &rest, false, false, assumption.as_ref(), assuming.as_ref(), via.as_ref(), link.as_ref());
            for c in out {
                let unexplored = matches!(&c, VerifyCheck::Fail(m, _) if m.contains(": not explored — more than 12 machines"));
                let label = match &c { VerifyCheck::Fail(m, _) => m.split(": not explored").next().unwrap_or("").to_string(), _ => String::new() };
                let said = if unexplored { cone_said.iter().position(|k| matches!(k, VerifyCheck::Fail(m, _) if m.starts_with(&label) && !m.contains(": not explored"))) } else { None };
                match said {
                    Some(i) => {
                        let VerifyCheck::Fail(m, steps) = cone_said.remove(i) else { unreachable!() };
                        kept.push(VerifyCheck::Fail(format!("{} [in the rule's cone; the search over every machine was not explored — this run may be spurious: machines outside the cone read as unknown]", m), steps));
                    }
                    None => kept.push(c),
                }
            }
        }
        result.checks.extend(kept);
    }
    vec![result]
}

/// `if c { "a" } else if d { "b" } else { "" }`: each text with its condition
/// (`None` for the last `else`) — when every arm is a plain text and its
/// conditions are comparisons and calls.
fn text_arms(e: &Expr) -> Option<Vec<(Option<Expr>, String)>> {
    let plain = |x: &Expr| match x { Expr::Literal(Literal::String(t)) if super::desugar::segments(t).is_empty() => Some(t.clone()), _ => None };
    let mut arms = Vec::new();
    let mut at = e;
    loop {
        let Expr::IfExpr { condition, then_body, then_result, else_body, else_result } = at else { return None };
        if !then_body.is_empty() || !else_body.is_empty() { return None; }
        let mut pure = true;
        // (a call is read where the variable is, as long as no statement between may move a machine)
        super::literals::for_each_in_expr(&condition.node, &mut |x| if !matches!(x, Expr::Ident(_) | Expr::Literal(_) | Expr::CmpOp { .. } | Expr::BinaryOp { .. } | Expr::Not(_) | Expr::FnCall { .. } | Expr::MethodCall { .. }) { pure = false; });
        if !pure { return None; }
        arms.push((Some(condition.node.clone()), plain(&then_result.node)?));
        match plain(&else_result.node) {
            Some(t) => { arms.push((None, t)); return Some(arms); }
            None => at = &else_result.node,
        }
    }
}

/// `v == "text"` or `v != "text"` on a variable `derived` knows: the variable, the text, whether it is `==`.
fn derived_test<'e>(cond: &'e Expr, derived: &Derived) -> Option<(&'e str, &'e str, bool)> {
    let Expr::CmpOp { left, op: op @ (CmpOp::Eq | CmpOp::Ne), right } = cond else { return None };
    match (&left.node, &right.node) {
        (Expr::Ident(v), Expr::Literal(Literal::String(t))) | (Expr::Literal(Literal::String(t)), Expr::Ident(v)) if derived.contains_key(v) => Some((v, t, *op == CmpOp::Eq)),
        _ => None,
    }
}

/// `derived` where `v` is known to be `text` (`is`), or not to be.
fn knowing(derived: &Derived, v: &str, text: &str, is: bool) -> Derived {
    let mut out = derived.clone();
    if let Some(d) = derived.get(v) {
        let mut not = d.1.clone();
        if is { not.extend(d.0.iter().map(|(_, t)| t.clone()).filter(|t| t != text)); } else { not.push(text.to_string()); }
        Rc::make_mut(&mut out).insert(v.to_string(), Rc::new((d.0.clone(), not)));
    }
    out
}

/// What `cond`, known true (or false), says of the texts a variable holds:
/// (variable, texts, whether it IS one of them — or is none of them).
fn learn(cond: &Expr, truth: bool, out: &mut Vec<(String, Vec<String>, bool)>) {
    let test = |e: &Expr| -> Option<(String, String, bool)> {
        let Expr::CmpOp { left, op: op @ (CmpOp::Eq | CmpOp::Ne), right } = e else { return None };
        match (&left.node, &right.node) {
            (Expr::Ident(v), Expr::Literal(Literal::String(t))) | (Expr::Literal(Literal::String(t)), Expr::Ident(v)) if super::desugar::segments(t).is_empty() => Some((v.clone(), t.clone(), *op == CmpOp::Eq)),
            _ => None,
        }
    };
    match cond {
        Expr::Not(inner) => learn(&inner.node, !truth, out),
        Expr::CmpOp { left, op: op @ (CmpOp::Eq | CmpOp::Ne), right } if matches!(right.node, Expr::Literal(Literal::Bool(_))) => {
            let Expr::Literal(Literal::Bool(b)) = right.node else { unreachable!() };
            learn(&left.node, truth == (b == (*op == CmpOp::Eq)), out);
        }
        Expr::BinaryOp { left, op: BinOp::And, right } if truth => { learn(&left.node, true, out); learn(&right.node, true, out); }
        Expr::BinaryOp { left, op: BinOp::Or, right } if !truth => { learn(&left.node, false, out); learn(&right.node, false, out); }
        // `v == "a" || v == "b"`, true: `v` is one of them
        Expr::BinaryOp { op: BinOp::Or, .. } => {
            fn leaves<'e>(e: &'e Expr, into: &mut Vec<&'e Expr>) {
                match e { Expr::BinaryOp { left, op: BinOp::Or, right } => { leaves(&left.node, into); leaves(&right.node, into); } other => into.push(other) }
            }
            let mut all = Vec::new();
            leaves(cond, &mut all);
            let tests: Option<Vec<(String, String, bool)>> = all.into_iter().map(test).collect();
            if let Some(tests) = tests {
                if tests.iter().all(|(v, _, eq)| *eq && *v == tests[0].0) { out.push((tests[0].0.clone(), tests.iter().map(|t| t.1.clone()).collect(), true)); }
            }
        }
        _ => if let Some((v, t, eq)) = test(cond) { out.push((v, vec![t], eq == truth)); },
    }
}

/// `status` where `cond` is known true (or false): a text a variable is known
/// not to hold is not one its getter answered in place of the state.
fn refused(status: &Rc<HashMap<String, StatusRead>>, cond: &Expr, truth: bool) -> Rc<HashMap<String, StatusRead>> {
    if status.is_empty() { return status.clone(); }
    let mut known = Vec::new();
    learn(cond, truth, &mut known);
    let mut out = status.clone();
    for (v, texts, is) in known {
        let Some(read) = out.get(&v) else { continue };
        if read.4.iter().any(|k| k.0 == texts && k.1 == is) { continue; }
        let mut read = read.clone();
        read.3.retain(|alt| texts.contains(alt) == is);
        read.4.push((texts, is));
        Rc::make_mut(&mut out).insert(v, read);
    }
    out
}

/// `frame` where `cond` is known true (or false), when that says something of a status it holds.
fn past<'a>(frame: &Frame<'a>, cond: &Expr, truth: bool) -> Option<Frame<'a>> {
    if frame.status.is_empty() { return None; }
    let status = refused(&frame.status, cond, truth);
    if Rc::ptr_eq(&status, &frame.status) { return None; }
    Some(Frame { cell: frame.cell, env: frame.env.clone(), uid: frame.uid.clone(), depth: frame.depth, status, derived: frame.derived.clone() })
}

/// The machines in `mask` may have moved: a status read of one of them is no
/// longer its status, nor is a text chosen under conditions that read any.
fn moved(frame: &mut Frame, mask: u16) {
    if frame.status.values().any(|read| mask & (1 << read.0) != 0) { Rc::make_mut(&mut frame.status).retain(|_, read| mask & (1 << read.0) == 0); }
    if !frame.derived.is_empty() { frame.derived = Rc::default(); }
}

/// Handler ("Cell.handler") → the machines it may move, one bit each: by its
/// own `transition`, by what it calls (by name: homonyms only widen the
/// set), all of them by what this file does not follow (see `touching`).
fn moving_masks(cells: &[&CellDef], machines: &[Machine]) -> HashMap<String, u16> {
    const ALL: u16 = u16::MAX;
    let handlers: HashMap<String, HashSet<String>> = cells.iter().map(|c| (c.name.clone(), c.sections.iter()
        .filter_map(|s| match &s.node { Section::OnSignal(on) => Some(on.signal_name.clone()), _ => None }).collect())).collect();
    let builtins = super::names::builtin_names();
    let mut mask: HashMap<String, u16> = HashMap::new();
    let mut edges: Vec<(String, Vec<String>)> = Vec::new();
    for c in cells {
        let own_bit: u16 = match machines.iter().position(|m| m.owner == *c as *const CellDef as usize) {
            Some(m) if machines[m].edges.values().all(|e| e.is_empty()) => 1 << m,
            Some(_) => ALL,
            None => 0,
        };
        let own: HashSet<String> = handlers.get(&c.name).cloned().unwrap_or_default();
        for s in &c.sections {
            let Section::OnSignal(on) = &s.node else { continue };
            let me = format!("{}.{}", c.name, on.signal_name);
            let mut direct = 0u16;
            let mut callees: Vec<String> = Vec::new();
            super::literals::for_each_expr(&on.body, &mut |e| match e {
                Expr::FnCall { name, .. } => {
                    if name == "transition" { direct |= own_bit; }
                    else if OPAQUE.contains(&name.as_str()) { direct = ALL; }
                    else if own.contains(name) { callees.push(format!("{}.{}", c.name, name)); }
                    else {
                        let mut found = false;
                        for (cn, hs) in &handlers { if hs.contains(name) { callees.push(format!("{}.{}", cn, name)); found = true; } }
                        let lower = name.chars().next().map_or(false, |ch| ch.is_lowercase());
                        if !found && lower && !builtins.contains(name.as_str()) { direct = ALL; }
                    }
                }
                Expr::MethodCall { target, method, .. } => {
                    if method == "transition" { direct = ALL; }
                    else if let Expr::Ident(t) = &target.node { if handlers.contains_key(t) { callees.push(format!("{}.{}", t, method)); } }
                    // (a handler called as a method of a value)
                    for (cn, hs) in &handlers { if hs.contains(method) { callees.push(format!("{}.{}", cn, method)); } }
                }
                Expr::Pipe { .. } => direct = ALL,
                Expr::Literal(Literal::String(t)) => for seg in super::desugar::segments(t) {
                    if seg.contains("|>") { direct = ALL; }
                    for word in seg.split(|ch: char| !ch.is_alphanumeric() && ch != '_') {
                        if word == "transition" || OPAQUE.contains(&word) { direct = ALL; }
                        for (cn, hs) in &handlers { if hs.contains(word) { callees.push(format!("{}.{}", cn, word)); } }
                    }
                },
                _ => {}
            });
            super::literals::for_each_stmt_deep(&on.body, &mut |st| match st {
                Statement::Emit { .. } => direct = ALL,
                Statement::MethodCall { target, method, .. } => {
                    if method == "transition" { direct = ALL; }
                    if handlers.contains_key(target) { callees.push(format!("{}.{}", target, method)); }
                    for (cn, hs) in &handlers { if hs.contains(method) { callees.push(format!("{}.{}", cn, method)); } }
                }
                _ => {}
            });
            if direct != 0 { mask.insert(me.clone(), direct); }
            edges.push((me, callees));
        }
    }
    loop {
        let mut changed = false;
        for (n, cs) in &edges {
            let now = mask.get(n).copied().unwrap_or(0);
            let more = cs.iter().fold(now, |m, c| m | mask.get(c).copied().unwrap_or(0));
            if more != now { mask.insert(n.clone(), more); changed = true; }
        }
        if !changed { break; }
    }
    mask
}

/// `name` holds another value: the texts chosen from it, and its own, are no longer known.
fn forget_derived(derived: &mut Derived, name: &str) {
    if derived.is_empty() { return; }
    let reads = |arms: &Vec<(Option<Expr>, String)>| arms.iter().any(|(c, _)| c.as_ref().is_some_and(|c| { let mut hit = false; super::literals::for_each_in_expr(c, &mut |x| if matches!(x, Expr::Ident(v) if v == name) { hit = true; }); hit }));
    if derived.iter().any(|(k, d)| k == name || reads(&d.0)) { Rc::make_mut(derived).retain(|k, d| k != name && !reads(&d.0)); }
}

/// The handlers (`Cell.handler`, by cell address) a body may run, by name:
/// `Cell.h(…)` is that handler, a bare `h(…)` the cell's own or any cell's,
/// a method on a value or an `emit` every handler of that name. `None`: it
/// runs something that is not named here (`delegate`, a pipe, a waiting task).
fn named_calls<'c>(cells: &[&'c CellDef], own: &'c CellDef, body: &[Spanned<Statement>]) -> Option<Vec<(&'c CellDef, &'c OnSection)>> {
    fn handler<'c>(cell: &'c CellDef, name: &str) -> Option<&'c OnSection> {
        cell.sections.iter().find_map(|s| match &s.node { Section::OnSignal(on) if on.signal_name == name => Some(on), _ => None })
    }
    let slots = super::frame::slots_of(own);
    let mut out: Vec<(&'c CellDef, &'c OnSection)> = Vec::new();
    let mut unknown = false;
    let any = |name: &str, out: &mut Vec<(&'c CellDef, &'c OnSection)>| for c in cells { if let Some(on) = handler(c, name) { out.push((*c, on)); } };
    let one = |target: &str, method: &str, out: &mut Vec<(&'c CellDef, &'c OnSection)>| {
        if slots.contains(target) { return; }
        match cells.iter().filter(|c| c.name == target).collect::<Vec<_>>().as_slice() {
            [] => any(method, out),
            named => for c in named { if let Some(on) = handler(c, method) { out.push((**c, on)); } },
        }
    };
    super::literals::for_each_stmt_deep(body, &mut |st| match st {
        Statement::Emit { signal_name, .. } => any(signal_name, &mut out),
        Statement::MethodCall { target, method, .. } => one(target, method, &mut out),
        _ => {}
    });
    super::literals::for_each_expr(body, &mut |e| match e {
        Expr::FnCall { name, .. } => match name.as_str() {
            "delegate" | "vote" | "deliver" | "resume" | "horde" => unknown = true,
            _ => match handler(own, name) { Some(on) => out.push((own, on)), None => any(name, &mut out) },
        },
        Expr::MethodCall { target, method, .. } => match &target.node {
            Expr::Ident(t) => one(t, method, &mut out),
            _ => any(method, &mut out),
        },
        Expr::Pipe { .. } => unknown = true,
        // a string's `{…}` may call anything: every handler a word of it names
        Expr::Literal(Literal::String(t)) => for seg in super::desugar::segments(t) {
            for word in seg.split(|c: char| !c.is_alphanumeric() && c != '_') { if !word.is_empty() { any(word, &mut out); } }
        },
        _ => {}
    });
    if unknown { None } else { Some(out) }
}

impl<'a> Engine<'a> {
    /// The handlers `body` (of `cell`) runs that read the state of machine
    /// `m` — `get_status`, `has_state`, `valid_transitions` in its cell —
    /// through any number of calls. `None`: what it runs is not all named.
    fn readers_of(&self, m: usize, cell: &'a CellDef, body: &'a [Spanned<Statement>]) -> Option<BTreeSet<String>> {
        let mut found: BTreeSet<String> = BTreeSet::new();
        let mut seen: HashSet<usize> = HashSet::new();
        let mut todo: Vec<(&'a CellDef, &'a [Spanned<Statement>], Option<&'a str>)> = vec![(cell, body, None)];
        while let Some((c, b, name)) = todo.pop() {
            if self.machines[m].owner == c as *const CellDef as usize {
                let mut reads = false;
                super::literals::for_each_expr(b, &mut |e| if let Expr::FnCall { name, .. } = e { if matches!(name.as_str(), "get_status" | "has_state" | "valid_transitions") { reads = true; } });
                if reads { found.insert(match name { Some(n) => format!("{}.{}", c.name, n), None => c.name.clone() }); }
            }
            for (to, on) in named_calls(&self.cells, c, b)? {
                if seen.insert(on as *const OnSection as usize) { todo.push((to, &on.body, Some(&on.signal_name))); }
            }
        }
        Some(found)
    }

    /// What is said of the move that broke `p`, written at `at` (cell, position):
    /// the handler it is in, and whether that handler — and the entry the run
    /// came in by — read the state of the machines `p` requires.
    fn where_moved(&self, p: &Property, at: (usize, usize), entry: &str) -> String {
        let Some(cell) = self.cells.iter().copied().find(|c| *c as *const CellDef as usize == at.0) else { return String::new() };
        let Some((label, body)) = cell.sections.iter().filter(|s| s.span.start <= at.1 && at.1 < s.span.end).find_map(|s| match &s.node {
            Section::OnSignal(on) => Some((format!("{}.{}", cell.name, on.signal_name), &on.body)),
            Section::Every(e) | Section::After(e) => Some((format!("{} (a timer)", cell.name), &e.body)),
            _ => None,
        }) else { return String::new() };
        let mut required: Vec<usize> = if p.now.is_empty() { self.watched.iter().filter(|(_, b)| p.needs.contains(b)).map(|((m, _), _)| *m).collect() } else { p.now.iter().map(|(m, _)| *m).collect() };
        required.sort();
        required.dedup();
        required.retain(|m| *m != p.target.0);
        let names = required.iter().map(|m| format!("`{}`", self.machines[*m].cell)).collect::<Vec<_>>().join(", ");
        let said = format!(" — the move is made in `{}`", label);
        if required.is_empty() { return said; }
        let mut readers: BTreeSet<String> = BTreeSet::new();
        for m in &required { match self.readers_of(*m, cell, body) { Some(r) => readers.extend(r), None => return said } }
        if !readers.is_empty() {
            return format!("{}, which reads the state of {} (in {}): that read does not decide this move", said, names, readers.iter().map(|r| format!("`{}`", r)).collect::<Vec<_>>().join(", "));
        }
        // the entry the run came in by: the same handler, or one that calls it
        let came: Option<(&CellDef, &[Spanned<Statement>])> = self.cells.iter().copied().find_map(|c| c.sections.iter().enumerate().find_map(|(i, s)| match &s.node {
            Section::OnSignal(on) if format!("{}.{}", c.name, on.signal_name) == entry => Some((c, on.body.as_slice())),
            Section::Every(e) | Section::After(e) if format!("{} timer #{}", c.name, i) == entry => Some((c, e.body.as_slice())),
            _ => None,
        }));
        let above: Option<BTreeSet<String>> = came.and_then(|(c, b)| { let mut all = BTreeSet::new(); for m in &required { all.extend(self.readers_of(*m, c, b)?); } Some(all) });
        match above {
            Some(r) if r.is_empty() && entry == label => format!("{}: nothing it runs reads the state of {}", said, names),
            Some(r) if r.is_empty() => format!("{}: nothing it runs reads the state of {}, nor does anything `{}` runs", said, names, entry),
            Some(r) => format!("{}, which reads nothing of the state of {} (a handler that calls it may: `{}` runs {}{})", said, names, entry, r.iter().take(3).map(|x| format!("`{}`", x)).collect::<Vec<_>>().join(", "), if r.len() > 3 { format!(" and {} more", r.len() - 3) } else { String::new() }),
            None => format!("{}, which reads nothing of the state of {}", said, names),
        }
    }

    /// Every state a `[task]` body can stop in: each prefix of its work is
    /// committed where a step ends, and — since other invocations run
    /// between its steps — the rest then runs from whatever state the
    /// instance is in. Over-approximated: each transition the task (or what
    /// it calls) can make, taken alone from `state`.
    fn task_states(&mut self, body: &'a [Spanned<Statement>], frame: &Frame<'a>, state: &Abs, entry: &str) -> Vec<Abs> {
        let mut sites: Vec<(&'a CellDef, &'a Spanned<Expr>)> = Vec::new();
        let mut visited: HashSet<(String, String)> = HashSet::new();
        self.transition_sites(frame.cell, body, &mut sites, &mut visited);
        // (the sites are read as expressions: one written inside a string is not among them)
        let mut hidden = false;
        super::literals::for_each_expr(body, &mut |x| if let Expr::Literal(Literal::String(t)) = x { if super::desugar::segments(t).iter().any(|seg| seg.contains("transition") || seg.contains('(')) { hidden = true; } });
        super::literals::for_each_expr(body, &mut |x| if let Expr::Match { arms, .. } = x {
            for arm in arms { let mut texts = Vec::new(); super::desugar::pattern_texts(&arm.pattern, &mut texts); if texts.iter().any(|t| !super::desugar::segments(t).is_empty()) { hidden = true; } }
        });
        if hidden { self.unsupported.get_or_insert("a `[task]` handler calls something inside a string's `{…}`: its steps are not followed there".to_string()); }
        let mut out = Vec::new();
        for (cell, call) in sites {
            // (what the handler binds is a variable there, whatever state bears the name)
            let mut env: HashMap<String, String> = HashMap::new();
            let mut bound: HashSet<String> = frame.env.keys().cloned().collect();
            super::invariants::collect_binders_stmts(body, &mut bound);
            super::literals::for_each_stmt_deep(body, &mut |st| match st {
                Statement::Let { name, .. } | Statement::Assign { name, .. } => { bound.insert(name.clone()); }
                Statement::For { var, .. } => { bound.insert(var.clone()); }
                _ => {}
            });
            for n in bound { env.insert(n.clone(), format!("l:{}:t{}", n, call.span.start)); }
            let inner = Frame { cell, env: Rc::new(env), uid: format!("t{}", call.span.start).into(), depth: 1, status: Rc::default(), derived: Rc::default() };
            let mut init = Set::new();
            init.insert(Exec { st: state.clone(), bind: Bind::default() });
            out.extend(self.expr(call, &inner, init, entry).into_iter().map(|e| e.st));
            out.extend(std::mem::take(&mut self.returned).into_iter().map(|e| e.st));
            out.extend(std::mem::take(&mut self.broke).into_iter().map(|e| e.st));
            out.extend(std::mem::take(&mut self.continued).into_iter().map(|e| e.st));
        }
        out
    }

    fn transition_sites(&self, cell: &'a CellDef, body: &'a [Spanned<Statement>], out: &mut Vec<(&'a CellDef, &'a Spanned<Expr>)>, visited: &mut HashSet<(String, String)>) {
        let mut found: Vec<&'a Spanned<Expr>> = Vec::new();
        fn spanned<'e>(stmts: &'e [Spanned<Statement>], out: &mut Vec<&'e Spanned<Expr>>) {
            fn in_expr<'e>(e: &'e Spanned<Expr>, out: &mut Vec<&'e Spanned<Expr>>) {
                out.push(e);
                match &e.node {
                    Expr::FieldAccess { target, .. } | Expr::Not(target) | Expr::TryPropagate(target) | Expr::Try(target) => in_expr(target, out),
                    Expr::Index { target, index } => { in_expr(target, out); in_expr(index, out); }
                    Expr::BinaryOp { left, right, .. } | Expr::CmpOp { left, right, .. } | Expr::Pipe { left, right } => { in_expr(left, out); in_expr(right, out); }
                    Expr::MethodCall { target, args, .. } => { in_expr(target, out); for a in args { in_expr(a, out); } }
                    Expr::FnCall { args, .. } | Expr::ListLiteral(args) => for a in args { in_expr(a, out); },
                    Expr::Record { fields, .. } => for (_, f) in fields { in_expr(f, out); },
                    Expr::Lambda { body, .. } => in_expr(body, out),
                    Expr::LambdaBlock { stmts, result, .. } => { spanned(stmts, out); in_expr(result, out); }
                    Expr::IfExpr { condition, then_body, then_result, else_body, else_result } => {
                        in_expr(condition, out); spanned(then_body, out); in_expr(then_result, out); spanned(else_body, out); in_expr(else_result, out);
                    }
                    Expr::Match { subject, arms } => {
                        in_expr(subject, out);
                        for a in arms { if let Some(g) = &a.guard { in_expr(g, out); } spanned(&a.body, out); in_expr(&a.result, out); }
                    }
                    Expr::Literal(_) | Expr::Ident(_) => {}
                }
            }
            for st in stmts {
                match &st.node {
                    Statement::Let { value, .. } | Statement::Assign { value, .. } | Statement::Return { value } | Statement::Ensure { condition: value } | Statement::ExprStmt { expr: value } => in_expr(value, out),
                    Statement::If { condition, then_body, else_body } => { in_expr(condition, out); spanned(then_body, out); spanned(else_body, out); }
                    Statement::For { iter, body, .. } => { in_expr(iter, out); spanned(body, out); }
                    Statement::While { condition, body, .. } => { in_expr(condition, out); spanned(body, out); }
                    Statement::IndexSet { index, value, .. } => { in_expr(index, out); in_expr(value, out); }
                    Statement::Emit { args, .. } | Statement::MethodCall { args, .. } => for a in args { in_expr(a, out); },
                    Statement::Require { constraint, .. } => {
                        fn in_c<'e>(c: &'e Constraint, out: &mut Vec<&'e Spanned<Expr>>) {
                            match c {
                                Constraint::Comparison { left, right, .. } => { in_expr(left, out); in_expr(right, out); }
                                Constraint::Predicate { args, .. } => for a in args { in_expr(a, out); },
                                Constraint::And(a, b) | Constraint::Or(a, b) => { in_c(&a.node, out); in_c(&b.node, out); }
                                Constraint::Not(a) => in_c(&a.node, out),
                                Constraint::Descriptive(_) => {}
                            }
                        }
                        in_c(&constraint.node, out);
                    }
                    Statement::Break | Statement::Continue => {}
                }
            }
        }
        spanned(body, &mut found);
        // (statement-level `Cell.h(…)` and `emit` reach handlers too)
        let mut callees: Vec<(&'a CellDef, &'a OnSection)> = Vec::new();
        super::literals::for_each_stmt_deep(body, &mut |st| match st {
            Statement::MethodCall { target, method, .. } => if let Some(c) = self.cell(target) { if let Some(on) = self.handler(c, method) { callees.push((c, on)); } },
            Statement::Emit { signal_name, .. } => for c in self.cells.iter().copied() { if let Some(on) = self.handler(c, signal_name) { callees.push((c, on)); } },
            _ => {}
        });
        for e in found {
            match &e.node {
                Expr::FnCall { name, .. } if name == "transition" => out.push((cell, e)),
                Expr::MethodCall { method, target, .. } if method == "transition" && !matches!(&target.node, Expr::Ident(c) if self.cell(c).is_some()) => out.push((cell, e)),
                Expr::FnCall { name, .. } if matches!(name.as_str(), "think" | "think_json" | "vote") => {
                    for sec in &cell.sections {
                        if let Section::Face(f) = &sec.node {
                            for d in &f.declarations { if let FaceDecl::Tool(t) = &d.node { if let Some(on) = self.handler(cell, &t.name) { callees.push((cell, on)); } } }
                        }
                    }
                }
                Expr::FnCall { name, .. } => {
                    if let Some(on) = self.handler(cell, name) { callees.push((cell, on)); }
                    else if !super::names::builtin_names().contains(name.as_str()) {
                        if let Some(found) = self.first(name) { callees.push(found); }
                    }
                }
                Expr::MethodCall { target, method, .. } => if let Expr::Ident(c) = &target.node {
                    if let Some(cell2) = self.cell(c) { if let Some(on) = self.handler(cell2, method) { callees.push((cell2, on)); } }
                },
                _ => {}
            }
        }
        for (c, on) in callees {
            if visited.insert((c.name.clone(), on.signal_name.clone())) { self.transition_sites(c, &on.body, out, visited); }
        }
    }
}
