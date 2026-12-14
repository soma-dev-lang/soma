//! The dynamic native mode: a `[native]` handler whose values are lists,
//! maps and strings — and every handler it calls — compiled to Rust.
//!
//! The numeric mode (codegen/native.rs) compiles Int / Float / Bool code to
//! machine types. This one keeps the language's values (a tagged `V`) and
//! compiles the control flow, the locals and the calls: a whole
//! token-processing loop then runs natively, lists and records included,
//! with nothing serialized between its handlers.
//!
//! What it compiles is PURE code: no memory slot, no state machine, no
//! effect. That is what makes the rule below safe:
//!
//!   the generated code implements the plain cases of the language; in any
//!   other case it either asks the interpreter (one callback: the builtins
//!   it does not carry, the operators on values it does not read) or stops,
//!   and the handler runs again interpreted, from the same arguments.
//!
//! So a result that comes back from native code is the interpreter's
//! result, and an error is always raised by the interpreter itself.

use crate::ast::*;
use super::native_dyn_ty::{Ty, Typer};
use std::collections::{HashMap, HashSet};

/// The head of every generated crate.
const RUNTIME: &str = include_str!("native_dyn_rt.rs");

pub struct DynEntry {
    pub handler: String,
    pub symbol: String,
}

pub struct DynUnit {
    pub source: String,
    pub entries: Vec<DynEntry>,
    /// every handler compiled into the unit (entries and what they reach)
    pub compiled: Vec<String>,
}

pub struct DynOutcome {
    pub unit: Option<DynUnit>,
    /// (entry, why it stays out)
    pub refused: Vec<(String, String)>,
}

type R<T> = Result<T, String>;

/// A piece of a string literal: text, or what a `{…}` of it evaluates.
enum Piece {
    Text(String),
    /// the segment as written, and the expression it parses to
    Expr(String, Expr),
}

/// A string literal cut as the interpreter reads it (`interpolate_string`):
/// escapes, braces that are text, and the expressions between braces.
fn pieces(s: &str) -> R<Vec<Piece>> {
    let mut out: Vec<Piece> = Vec::new();
    let mut text = String::new();
    let mut pos = 0;
    let mut literal_open = 0usize;
    while pos < s.len() {
        let byte = s.as_bytes()[pos];
        if byte == b'}' && literal_open > 0 { literal_open -= 1; text.push('}'); pos += 1; continue; }
        if byte == b'{' && s.as_bytes().get(pos + 1) == Some(&b'{') { text.push('{'); pos += 2; continue; }
        if byte == b'}' && s.as_bytes().get(pos + 1) == Some(&b'}') { text.push('}'); pos += 2; continue; }
        if byte == b'{' {
            if let Some(end) = crate::interpreter::interp_segment_end(s, pos) {
                let seg = &s[pos + 1..pos + 1 + end];
                if crate::interpreter::interp_segment_is_literal(seg) { text.push('{'); literal_open += 1; pos += 1; continue; }
                match segment_expr(seg)? {
                    Some(e) => {
                        if !text.is_empty() { out.push(Piece::Text(std::mem::take(&mut text))); }
                        out.push(Piece::Expr(seg.to_string(), e));
                        pos = pos + 1 + end + 1;
                    }
                    // not an expression: the brace is text
                    None => { text.push('{'); literal_open += 1; pos += 1; }
                }
                continue;
            }
        }
        let Some(c) = s[pos..].chars().next() else { break };
        text.push(c);
        pos += c.len_utf8();
    }
    if !text.is_empty() { out.push(Piece::Text(text)); }
    Ok(out)
}

/// The expression of one `{…}` (the interpreter's `eval_interpolation_expr`),
/// or None when it is not one.
fn segment_expr(seg: &str) -> R<Option<Expr>> {
    if seg.chars().all(|c| c.is_alphanumeric() || c == '_') && !seg.chars().next().map_or(true, |c| c.is_ascii_digit()) {
        return Ok(Some(match seg { "true" => Expr::Literal(Literal::Bool(true)), "false" => Expr::Literal(Literal::Bool(false)), _ => Expr::Ident(seg.to_string()) }));
    }
    let wrapped = format!("cell _T {{ on _e() {{ return {} }} }}", seg);
    let Ok(tokens) = crate::lexer::Lexer::new(&wrapped).tokenize() else { return Ok(None) };
    let Ok(program) = crate::parser::Parser::new(tokens).parse_program() else { return Ok(None) };
    let Some(Section::OnSignal(on)) = program.cells.first().and_then(|c| c.node.sections.first()).map(|x| &x.node) else { return Ok(None) };
    if on.body.len() > 1 { return Err(format!("has a string whose `{{{}}}` is not one expression", seg)); }
    match on.body.first().map(|st| &st.node) {
        Some(Statement::Return { value }) => Ok(Some(value.node.clone())),
        _ => Ok(None),
    }
}

/// A string literal with a `{`: the text it is when no part of it is an
/// expression (the interpreter's own rule), or None.
pub(crate) fn static_text(s: &str) -> Option<String> {
    if !s.contains('{') { return Some(s.to_string()); }
    let mut result = String::with_capacity(s.len());
    let mut pos = 0;
    let mut literal_open = 0usize;
    while pos < s.len() {
        let byte = s.as_bytes()[pos];
        if byte == b'}' && literal_open > 0 {
            literal_open -= 1;
            result.push('}');
            pos += 1;
            continue;
        }
        if byte == b'{' && s.as_bytes().get(pos + 1) == Some(&b'{') {
            result.push('{');
            pos += 2;
            continue;
        }
        if byte == b'}' && s.as_bytes().get(pos + 1) == Some(&b'}') {
            result.push('}');
            pos += 2;
            continue;
        }
        if byte == b'{' {
            if let Some(end) = crate::interpreter::interp_segment_end(s, pos) {
                let expr_str = &s[pos + 1..pos + 1 + end];
                if crate::interpreter::interp_segment_is_literal(expr_str) {
                    result.push('{');
                    literal_open += 1;
                    pos += 1;
                    continue;
                }
                // an expression (or text only its parser can tell from one)
                return None;
            }
        }
        let c = s[pos..].chars().next()?;
        result.push(c);
        pos += c.len_utf8();
    }
    Some(result)
}

/// A builtin the interpreter may be asked for from native code: it reads
/// its arguments and nothing else.
fn host_builtin(name: &str) -> bool {
    use crate::interpreter::builtins::registry::BUILTINS;
    if matches!(name, "fail" | "is_type" | "is_a" | "sha256" | "hmac_sha256" | "hmac_hex" | "secure_eq" | "sort_by" | "group_by" | "min_by" | "max_by" | "sum_by") { return false; }
    BUILTINS.iter().any(|b| b.name == name && b.deterministic && matches!(b.category, "types" | "math" | "collection" | "string" | "pipeline"))
        && !crate::checker::names::unstable_builtin(name)
        && !crate::checker::names::EFFECT_BUILTINS.contains(&name)
}

fn ident_ok(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

struct Gen<'a> {
    handlers: HashMap<&'a str, &'a OnSection>,
    /// handlers that have a signal in the face: their contract is the interpreter's
    face: HashSet<&'a str>,
    /// constructors of the program's sum types
    variants: HashSet<&'a str>,
    /// (name, arity) of every handler of the program
    all_arities: HashSet<(&'a str, usize)>,
    consts: Vec<String>,
    const_ix: HashMap<String, usize>,
    /// list literals made of constants only, built once: the Rust of each
    /// element, and whether all are strings (then `contains` asks a table)
    const_lists: Vec<(Vec<String>, bool)>,
    const_list_ix: HashMap<String, usize>,
    /// the texts of each constant list of strings
    const_texts: Vec<Vec<String>>,
    /// the variants with named fields built here: (type, variant, field names)
    heads: Vec<(String, String, Vec<String>)>,
    /// the key lists of the maps written with constant keys (indices of constants)
    shapes: Vec<Vec<usize>>,
    /// the field readings that remember where they found their key
    ics: usize,
    /// struct variants declared once in the program: variant -> (type, fields with a plain type)
    plain_variants: HashMap<String, (String, Vec<(String, char)>)>,
    scopes: Vec<HashSet<String>>,
    /// index in `scopes` where each enclosing lambda starts
    lambda_base: Vec<usize>,
    loop_depth: usize,
    lambda_loop_base: Vec<usize>,
    callees: Vec<String>,
    labels: usize,
    entry: bool,
    /// the locals the handler being written assigns or changes in place
    written: std::cell::RefCell<HashSet<String>>,
    /// the names of the handler being written that only ever hold an Int:
    /// each is a machine integer, not a value (`ints_of`)
    ints: HashSet<String>,
    /// those that only ever hold a Float: each is a machine f64
    floats: HashSet<String>,
    /// the variables of `for` that are only read: each is the element
    /// where it lies in the list, not a copy of it
    lent: HashSet<String>,
    /// locals given once, a field or an element of a name nothing writes:
    /// they borrow it where it is, instead of holding a copy to drop
    lent_lets: HashSet<String>,
    /// what the program text says of the values (`native_dyn_ty`)
    typer: std::cell::RefCell<Typer<'a>>,
    /// the handler being written
    cur: String,
    /// false: the handler being written is compiled without the types
    typed: bool,
}

/// What a name of a handler is given, at one place.
enum Given<'e> { Value(&'e Expr), Int, Typed, Other }

type Givens<'e> = HashMap<String, Vec<Given<'e>>>;

/// Every place of a handler's body where a name is given a value. A name
/// a lambda reads or writes, one changed in place, one a pattern binds:
/// given `Other` (it stays a value).
fn givens_stmt<'e>(s: &'e Statement, in_lambda: bool, out: &mut Givens<'e>) {
    match s {
        Statement::Let { name, value } | Statement::Assign { name, value } => {
            out.entry(name.clone()).or_default().push(if in_lambda { Given::Other } else { Given::Value(&value.node) });
            givens_expr(&value.node, in_lambda, out);
        }
        Statement::IndexSet { name, index, value } => {
            out.entry(name.clone()).or_default().push(Given::Other);
            givens_expr(&index.node, in_lambda, out);
            givens_expr(&value.node, in_lambda, out);
        }
        Statement::Return { value } => givens_expr(&value.node, in_lambda, out),
        Statement::If { condition, then_body, else_body } => {
            givens_expr(&condition.node, in_lambda, out);
            for st in then_body.iter().chain(else_body.iter()) { givens_stmt(&st.node, in_lambda, out); }
        }
        Statement::For { var, iter, body, .. } => {
            let ranged = matches!(&iter.node, Expr::FnCall { name, args } if name == "range" && (2..=3).contains(&args.len()));
            out.entry(var.clone()).or_default().push(if in_lambda { Given::Other } else if ranged { Given::Int } else { Given::Typed });
            givens_expr(&iter.node, in_lambda, out);
            for st in body { givens_stmt(&st.node, in_lambda, out); }
        }
        Statement::While { condition, body, .. } => {
            givens_expr(&condition.node, in_lambda, out);
            for st in body { givens_stmt(&st.node, in_lambda, out); }
        }
        Statement::ExprStmt { expr } => givens_expr(&expr.node, in_lambda, out),
        _ => {}
    }
}

fn givens_expr<'e>(e: &'e Expr, in_lambda: bool, out: &mut Givens<'e>) {
    match e {
        Expr::Ident(name) => { if in_lambda { out.entry(name.clone()).or_default().push(Given::Other); } }
        Expr::Literal(_) => {}
        Expr::BinaryOp { left, right, .. } | Expr::CmpOp { left, right, .. } | Expr::Pipe { left, right } => {
            givens_expr(&left.node, in_lambda, out);
            givens_expr(&right.node, in_lambda, out);
        }
        Expr::Not(inner) | Expr::Try(inner) | Expr::TryPropagate(inner) => givens_expr(&inner.node, in_lambda, out),
        Expr::FnCall { args, .. } => for a in args { givens_expr(&a.node, in_lambda, out); },
        Expr::ListLiteral(items) => for a in items { givens_expr(&a.node, in_lambda, out); },
        Expr::FieldAccess { target, .. } => givens_expr(&target.node, in_lambda, out),
        Expr::Index { target, index } => { givens_expr(&target.node, in_lambda, out); givens_expr(&index.node, in_lambda, out); }
        Expr::MethodCall { target, args, .. } => {
            // (`xs.push(v)` changes `xs` in place)
            if let Expr::Ident(name) = &target.node { out.entry(name.clone()).or_default().push(Given::Other); }
            givens_expr(&target.node, in_lambda, out);
            for a in args { givens_expr(&a.node, in_lambda, out); }
        }
        Expr::IfExpr { condition, then_body, then_result, else_body, else_result } => {
            givens_expr(&condition.node, in_lambda, out);
            for st in then_body.iter().chain(else_body.iter()) { givens_stmt(&st.node, in_lambda, out); }
            givens_expr(&then_result.node, in_lambda, out);
            givens_expr(&else_result.node, in_lambda, out);
        }
        Expr::Match { subject, arms } => {
            givens_expr(&subject.node, in_lambda, out);
            for arm in arms {
                fn bound(p: &MatchPattern, out: &mut Vec<String>) {
                    match p {
                        MatchPattern::Variable(n) => out.push(n.clone()),
                        MatchPattern::Or(alts) => for a in alts { bound(a, out); },
                        _ => {}
                    }
                }
                let mut names = Vec::new();
                bound(&arm.pattern, &mut names);
                for n in names { out.entry(n).or_default().push(Given::Other); }
                if let Some(g) = &arm.guard { givens_expr(&g.node, in_lambda, out); }
                for st in &arm.body { givens_stmt(&st.node, in_lambda, out); }
                givens_expr(&arm.result.node, in_lambda, out);
            }
        }
        Expr::Record { fields, .. } => for (_, v) in fields { givens_expr(&v.node, in_lambda, out); },
        Expr::Lambda { param, body } => {
            out.entry(param.clone()).or_default().push(Given::Other);
            givens_expr(&body.node, true, out);
        }
        Expr::LambdaBlock { param, stmts, result } => {
            out.entry(param.clone()).or_default().push(Given::Other);
            for st in stmts { givens_stmt(&st.node, true, out); }
            givens_expr(&result.node, true, out);
        }
    }
}

impl<'a> Gen<'a> {
    fn konst(&mut self, s: &str) -> usize {
        if let Some(i) = self.const_ix.get(s) { return *i; }
        let i = self.consts.len();
        self.consts.push(s.to_string());
        self.const_ix.insert(s.to_string(), i);
        i
    }

    /// A list literal of string and integer constants: its index among the
    /// lists built once (a list of keywords written in a loop was built,
    /// searched and freed at every turn).
    /// A text known when the program is compiled: a string literal
    /// without interpolation, or `chr(N)` of an ASCII code (how a brace is
    /// written in a string).
    fn const_str(&self, e: &Expr) -> Option<String> {
        match e {
            Expr::Literal(Literal::String(s)) => static_text(s),
            Expr::FnCall { name, args } if name == "chr" && args.len() == 1 => match &args[0].node {
                Expr::Literal(Literal::Int(n)) if *n > 0 && *n < 128
                    && self.local("chr").is_none() && !self.handlers.contains_key("chr") && !self.variants.contains("chr") && !self.all_arities.contains(&("chr", 1)) =>
                    Some((*n as u8 as char).to_string()),
                _ => None,
            },
            _ => None,
        }
    }

    fn const_list(&mut self, items: &[Spanned<Expr>]) -> Option<usize> {
        if items.is_empty() { return None; }
        let mut parts = Vec::with_capacity(items.len());
        let mut strings = true;
        let mut texts = Vec::new();
        for it in items {
            match &it.node {
                e @ (Expr::Literal(Literal::String(_)) | Expr::FnCall { .. }) => { let text = self.const_str(e)?; parts.push(format!("k[{}].clone()", self.konst(&text))); texts.push(text); }
                Expr::Literal(Literal::Int(n)) => { strings = false; parts.push(format!("V::I({}i64)", n)); }
                _ => return None,
            }
        }
        let key = parts.join(",");
        if let Some(i) = self.const_list_ix.get(&key) { return Some(*i); }
        let i = self.const_lists.len();
        self.const_texts.push(if strings { texts } else { Vec::new() });
        self.const_lists.push((parts, strings));
        self.const_list_ix.insert(key, i);
        Some(i)
    }

    fn local(&self, name: &str) -> Option<usize> {
        self.scopes.iter().rposition(|s| s.contains(name))
    }

    fn declare(&mut self, name: &str) -> R<String> {
        if !ident_ok(name) { return Err(format!("the name '{}' is not one the native compiler writes", name)); }
        self.scopes.last_mut().unwrap().insert(name.to_string());
        Ok(format!("u_{}", name))
    }

    /// A local that a statement writes: not one a lambda captured.
    fn writable(&self, name: &str) -> R<String> {
        match self.local(name) {
            None => Err(format!("writes '{}', which is not a local declared with `let` before it (a memory slot, or a name first assigned without `let`)", name)),
            Some(i) => {
                if let Some(base) = self.lambda_base.last() {
                    if i < *base { return Err(format!("a lambda writes '{}', a local of the handler around it", name)); }
                }
                self.written.borrow_mut().insert(name.to_string());
                Ok(format!("u_{}", name))
            }
        }
    }

    /// This cell's handler `name`, when a call with `argc` arguments is a call to it.
    fn user_call(&self, name: &str, argc: usize) -> R<bool> {
        match self.handlers.get(name) {
            Some(h) if h.params.len() == argc => Ok(true),
            Some(h) if crate::ast::accepted_arities(&h.params).contains(&argc) =>
                Err(format!("calls '{}' with a trailing Map left out", name)),
            _ => Ok(false),
        }
    }

    // ── Expressions ──────────────────────────────────────────────────

    fn lit(&mut self, l: &Literal) -> R<String> {
        Ok(match l {
            Literal::Int(n) => format!("V::I({}i64)", n),
            Literal::Float(f) => format!("V::F(f64::from_bits(0x{:x}u64))", f.to_bits()),
            Literal::Bool(b) => format!("V::B({})", b),
            Literal::Unit => "V::U".to_string(),
            Literal::String(s) => {
                let Some(text) = static_text(s) else { return self.interpolated(s) };
                format!("cx.k[{}].clone()", self.konst(&text))
            }
            Literal::BigInt(_) => return Err("has an Int literal past 64 bits".to_string()),
            Literal::Duration(_) | Literal::Percentage(_) => return Err("has a duration or percentage literal".to_string()),
        })
    }

    /// `"{word}={n}"`: the pieces in order, each value as it prints.
    fn interpolated(&mut self, s: &str) -> R<String> {
        let mut code = String::from("{ let mut s_ = String::new(); ");
        for piece in pieces(s)? {
            match piece {
                Piece::Text(t) => code.push_str(&format!("s_.push_str({:?}); ", t)),
                Piece::Expr(seg, e) => {
                    let v = self.rf(&e)?;
                    // `{row.a.b}`: the interpreter first asks the map `row`
                    // for a key spelled "a.b"
                    let head = seg.split('.').next().unwrap_or("");
                    let quick = seg.contains('.') && !seg.contains('(') && !seg.contains(' ') && self.local(head).is_some();
                    match seg.split_once('.') {
                        Some((_, rest)) if quick && rest.contains('.') =>
                            code.push_str(&format!("match dotted(&u_{}, {:?}) {{ Some(v_) => show(&mut s_, &v_), None => show(&mut s_, {}) }} ", head, rest, v)),
                        _ => code.push_str(&format!("show(&mut s_, {}); ", v)),
                    }
                }
            }
        }
        code.push_str("vs(s_) }");
        Ok(code)
    }

    /// An owned value.
    /// The names of `h` that only ever hold an Int: a parameter declared
    /// `Int`, the variable of a `for` over `range`, a local given integer
    /// literals, lengths, and sums, differences and products of such names
    /// — and nothing else, anywhere in the handler.
    fn ints_of(&mut self, h: &OnSection) -> (HashSet<String>, HashSet<String>) {
        let none = (HashSet::new(), HashSet::new());
        self.typed = self.typer.borrow().on;
        let mut givens: Givens = HashMap::new();
        for p in &h.params {
            let int = matches!(&p.ty.node, TypeExpr::Simple(t) if t == "Int");
            givens.entry(p.name.clone()).or_default().push(if int { Given::Int } else { Given::Typed });
        }
        for st in &h.body { givens_stmt(&st.node, false, &mut givens); }
        self.lent_lets.clear();
        self.lent = givens.iter().filter(|(_, gs)| gs.iter().all(|g| matches!(g, Given::Typed))).map(|(n, _)| n.clone()).collect();
        // a name declared twice (a `let` in each of two blocks) keeps one
        // kind for all its places: the rule below asks every one of them;
        // a builtin a local hides is not the builtin
        const BUILTINS: [&str; 8] = ["len", "range", "ord", "to_float", "to_int", "sum", "split", "map"];
        if BUILTINS.iter().any(|b| givens.contains_key(*b) || self.handlers.contains_key(*b) || self.variants.contains(*b)) {
            self.typed = false;
            return none;
        }
        let free: HashSet<String> = givens.iter().filter(|(_, gs)| !gs.iter().any(|g| matches!(g, Given::Other))).map(|(n, _)| n.clone()).collect();
        let mut ints = free.clone();
        loop {
            let out: Vec<String> = ints.iter().filter(|n| givens[*n].iter().any(|g| match g {
                Given::Value(e) => !self.int_typed(e, &ints),
                Given::Int => false,
                Given::Typed => !(self.typed && self.typer.borrow().var(&self.cur, n) == Ty::Int),
                Given::Other => true,
            })).cloned().collect();
            if out.is_empty() { break; }
            for n in out { ints.remove(&n); }
        }
        // a Float everywhere it is given a value: the types say it (one
        // type per name, joined over every place)
        let floats: HashSet<String> = if !self.typed { HashSet::new() } else {
            free.iter().filter(|n| !ints.contains(*n) && self.typer.borrow().var(&self.cur, n) == Ty::Float
                && !givens[*n].iter().any(|g| matches!(g, Given::Int))).cloned().collect()
        };
        // `let k = t.kind`, `let x = xs[i]`: given once and never written,
        // read from a name itself given once and never written
        fn root(e: &Expr) -> Option<&str> {
            match e {
                // (one step from the name: a longer path goes through values
                // that live for its statement only)
                Expr::FieldAccess { target, .. } | Expr::Index { target, .. } => match &target.node { Expr::Ident(n) => Some(n.as_str()), _ => None },
                _ => None,
            }
        }
        let still = |n: &str| givens.get(n).is_some_and(|gs| !ints.contains(n) && !floats.contains(n)
            && (gs.iter().all(|g| matches!(g, Given::Typed)) || (gs.len() == 1 && matches!(gs[0], Given::Value(_)))));
        self.lent_lets = givens.iter().filter(|(n, gs)| gs.len() == 1 && !ints.contains(*n) && !floats.contains(*n) && match &gs[0] {
            Given::Value(e) => matches!(e, Expr::FieldAccess { .. } | Expr::Index { .. }) && root(e).is_some_and(|r| r != n.as_str() && still(r)),
            _ => false,
        }).map(|(n, _)| n.clone()).collect();
        (ints, floats)
    }

    /// What the types say `e` is, in the handler being written.
    fn ty(&self, e: &Expr) -> Ty {
        if !self.typed { return Ty::Any; }
        self.typer.borrow_mut().of(&self.cur, e)
    }

    fn int_typed(&self, e: &Expr, ints: &HashSet<String>) -> bool {
        match e {
            Expr::Literal(Literal::Int(_)) => true,
            Expr::Ident(n) => ints.contains(n),
            Expr::BinaryOp { left, op: BinOp::Add | BinOp::Sub | BinOp::Mul, right } =>
                self.int_typed(&left.node, ints) && self.int_typed(&right.node, ints),
            // an Int or nothing: a remainder by zero and a remainder of
            // something else are the interpreter's to answer
            Expr::BinaryOp { left, op: BinOp::Mod, right } =>
                self.int_typed(&left.node, ints) && self.int_typed(&right.node, ints),
            Expr::FnCall { name, args } if (name == "len" || name == "ord") && args.len() == 1 =>
                !self.handlers.contains_key(name.as_str()) && !self.variants.contains(name.as_str()) && !self.all_arities.contains(&(name.as_str(), 1)),
            Expr::Literal(_) => false,
            _ => self.ty(e) == Ty::Int,
        }
    }

    /// An Int by the types alone: a name the handler keeps as a value, an
    /// element of a list of Ints, a field declared or built Int.
    fn int_known(&self, e: &Expr) -> bool {
        self.int_typed(e, &self.ints) || (self.typed && self.ty(e) == Ty::Int)
    }

    /// `e` is written as a machine f64: a Float by the types, in a form
    /// this compiler computes without a value.
    fn is_flt(&self, e: &Expr) -> bool {
        if !self.typed { return false; }
        match e {
            Expr::Ident(n) => self.floats.contains(n),
            Expr::BinaryOp { op: BinOp::Add | BinOp::Sub | BinOp::Mul, .. } => self.ty(e) == Ty::Float,
            Expr::FnCall { name, args } if name == "to_float" && args.len() == 1 => self.ty(e) == Ty::Float,
            _ => false,
        }
    }

    /// `e`, a Float or an Int by the types, as a Rust f64 (an Int is
    /// converted as `Int + Float` converts it).
    fn flt(&mut self, e: &Expr) -> R<String> {
        if self.int_known(e) { return Ok(format!("({} as f64)", self.int(e)?)); }
        Ok(match e {
            Expr::Literal(Literal::Float(f)) => format!("f64::from_bits(0x{:x}u64)", f.to_bits()),
            Expr::Ident(n) if self.floats.contains(n) => format!("u_{}", n),
            Expr::BinaryOp { left, op: op @ (BinOp::Add | BinOp::Sub | BinOp::Mul), right } if self.ty(e) == Ty::Float => {
                let l = self.flt(&left.node)?;
                let r = self.flt(&right.node)?;
                format!("({} {} {})", l, match op { BinOp::Add => "+", BinOp::Sub => "-", _ => "*" }, r)
            }
            Expr::FnCall { name, args } if name == "to_float" && args.len() == 1 && self.ty(e) == Ty::Float => self.flt(&args[0].node)?,
            Expr::Index { target, index } if self.int_known(&index.node) => {
                let t = self.rf(&target.node)?;
                let i = self.int(&index.node)?;
                format!("idx_f({}, {})", t, i)
            }
            _ => format!("as_f({})", self.rf(e)?),
        })
    }

    /// Whether `e` is an Int by its form, in the handler being written.
    fn is_int(&self, e: &Expr) -> bool {
        // (a literal alone is written as before; a call, a field or an
        // element known to be an Int is still read as a value)
        match e {
            Expr::Ident(n) => self.ints.contains(n),
            Expr::BinaryOp { .. } => self.int_typed(e, &self.ints),
            Expr::FnCall { name, .. } if name == "len" || name == "ord" => self.int_typed(e, &self.ints),
            _ => false,
        }
    }

    /// `e`, an Int by its form, as a Rust i64. Past 64 bits the compiled
    /// code gives up, and the interpreter computes it.
    fn int(&mut self, e: &Expr) -> R<String> {
        Ok(match e {
            Expr::Literal(Literal::Int(n)) => format!("({}i64)", n),
            Expr::Ident(n) if self.ints.contains(n) => format!("u_{}", n),
            Expr::BinaryOp { left, op: op @ (BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Mod), right } if self.int_known(&left.node) && self.int_known(&right.node) => {
                let f = match op { BinOp::Add => "ck_add", BinOp::Sub => "ck_sub", BinOp::Mod => "ck_rem", _ => "ck_mul" };
                let l = self.int(&left.node)?;
                let r = self.int(&right.node)?;
                format!("{}({}, {})", f, l, r)
            }
            Expr::FnCall { name, args } if (name == "len" || name == "ord") && args.len() == 1 && self.int_typed(e, &self.ints) =>
                format!("{}({})", if name == "ord" { "ord_i" } else { "len_i" }, self.rf(&args[0].node)?),
            Expr::Index { target, index } if self.int_known(&index.node) => {
                let t = self.rf(&target.node)?;
                let i = self.int(&index.node)?;
                format!("idx_i({}, {})", t, i)
            }
            // an Int by the types: read as a value, and checked
            _ => format!("as_i({})", self.rf(e)?),
        })
    }

    fn val(&mut self, e: &Expr) -> R<String> {
        if let Expr::FnCall { .. } = e { if let Some(t) = self.const_str(e) { return Ok(format!("cx.k[{}].clone()", self.konst(&t))); } }
        if self.is_int(e) { return Ok(format!("V::I({})", self.int(e)?)); }
        if self.is_flt(e) { return Ok(format!("V::F({})", self.flt(e)?)); }
        match e {
            Expr::Literal(l) => self.lit(l),
            Expr::Ident(name) => match self.local(name) {
                Some(_) => Ok(format!("u_{}.clone()", name)),
                None => Err(format!("reads '{}', which is not a local (a memory slot, a state or a variant)", name)),
            },
            Expr::BinaryOp { left, op, right } => {
                if matches!(op, BinOp::And | BinOp::Or) {
                    return Ok(format!("V::B({})", self.strict(e)?));
                }
                if *op == BinOp::Sub && left.span.start == left.span.end && matches!(left.node, Expr::Literal(Literal::Int(0))) {
                    return Ok(format!("neg({})", self.rf(&right.node)?));
                }
                let f = match op { BinOp::Add => "add", BinOp::Sub => "sub", BinOp::Mul => "mul", BinOp::Div => "div", BinOp::Mod => "rem", _ => unreachable!() };
                let l = self.rf(&left.node)?;
                let r = self.rf(&right.node)?;
                Ok(format!("{}({}, {})", f, l, r))
            }
            Expr::CmpOp { .. } | Expr::Not(_) => Ok(format!("V::B({})", self.strict(e)?)),
            Expr::FnCall { name, args } => {
                let args: Vec<&Expr> = args.iter().map(|a| &a.node).collect();
                self.call(name, &args)
            }
            Expr::Pipe { left, right } => match &right.node {
                Expr::FnCall { name, args } => {
                    let mut all: Vec<&Expr> = vec![&left.node];
                    all.extend(args.iter().map(|a| &a.node));
                    self.call(name, &all)
                }
                _ => Err("pipes into something that is not a call".to_string()),
            },
            Expr::ListLiteral(items) => {
                if let Some(i) = self.const_list(items) { return Ok(format!("cx.l[{}].clone()", i)); }
                let mut parts = Vec::with_capacity(items.len());
                for it in items { parts.push(self.val(&it.node)?); }
                Ok(format!("V::L(Rc::new(vec![{}]))", parts.join(", ")))
            }
            Expr::FieldAccess { target, field } => {
                let at = self.place(&target.node, field);
                let t = self.rf(&target.node)?;
                if let (Some(i), Some(h)) = (at, self.var_head(&target.node)) {
                    return Ok(format!("field_var({}, {}, &cx.heads[{}], &cx.k[{}]).clone()", t, i, h, self.konst(field)));
                }
                if let (Some(i), Some(sh)) = (at, self.rec_shape(&target.node)) {
                    return Ok(format!("field_shape({}, {}, &cx.shapes[{}], &cx.k[{}]).clone()", t, i, sh, self.konst(field)));
                }
                match at {
                    Some(i) => Ok(format!("field_at({}, {}, &cx.k[{}]).clone()", t, i, self.konst(field))),
                    None => { self.ics += 1; Ok(format!("(*field_ic({}, &cx.k[{}], &cx.ic[{}])).clone()", t, self.konst(field), self.ics - 1)) }
                }
            }
            Expr::Index { target, index } => {
                let t = self.rf(&target.node)?;
                let i = self.rf(&index.node)?;
                Ok(format!("index({}, {})", t, i))
            }
            Expr::MethodCall { target, method, args } => {
                let args: Vec<&Expr> = args.iter().map(|a| &a.node).collect();
                self.method(&target.node, method, &args)
            }
            Expr::IfExpr { condition, then_body, then_result, else_body, else_result } => {
                let c = self.cond(&condition.node)?;
                let a = self.value_block(then_body, &then_result.node)?;
                let b = self.value_block(else_body, &else_result.node)?;
                Ok(format!("if {} {} else {}", c, a, b))
            }
            Expr::Match { subject, arms } => self.match_expr(&subject.node, arms, true),
            Expr::Record { type_name, fields } => {
                // a declared struct variant whose values have their declared
                // plain types is written here as the host would encode it
                let plain = self.plain_variants.get(type_name).cloned().filter(|(_, decl)| {
                    decl.len() == fields.len() && decl.iter().all(|(n, _)| fields.iter().filter(|(k, _)| k == n).count() == 1)
                });
                let mut lets = String::new();
                let mut parts = Vec::new();
                for (i, (k, v)) in fields.iter().enumerate() {
                    lets.push_str(&format!("let f{}_ = {}; ", i, self.val(&v.node)?));
                    parts.push(format!("&cx.k[{}]", self.konst(k)));
                    parts.push(format!("&f{}_", i));
                }
                let slow = format!("host({:?}, &[{}])", format!("rec:{}", type_name), parts.join(", "));
                match plain {
                    Some((ty, decl)) => {
                        let mut tests = Vec::new();
                        let mut ordered = Vec::new();
                        for (n, kind) in &decl {
                            let at = fields.iter().position(|(k, _)| k == n).unwrap_or(0);
                            tests.push(format!("matches!(f{}_, V::{}(_))", at, match kind { 'i' => "I", 's' => "S", _ => "B" }));
                            ordered.push(format!("f{}_", at));
                        }
                        let key = (ty.clone(), type_name.clone());
                        let head = match self.heads.iter().position(|h| h.0 == key.0 && h.1 == key.1) {
                            Some(i) => i,
                            None => { self.heads.push((ty.clone(), type_name.clone(), decl.iter().map(|(n, _)| n.clone()).collect())); self.heads.len() - 1 }
                        };
                        Ok(format!("{{ {}if {} {{ variant_r(&cx.heads[{}], vec![{}]) }} else {{ {} }} }}", lets, tests.join(" && "), head, ordered.join(", "), slow))
                    }
                    None => Ok(format!("{{ {}{} }}", lets, slow)),
                }
            }
            Expr::Lambda { .. } | Expr::LambdaBlock { .. } => Err("uses a lambda as a value (a lambda is compiled where map / filter / find / any / all / count / sort_by takes it)".to_string()),
            Expr::Try(_) => Err("uses `try`".to_string()),
            Expr::TryPropagate(_) => Err("uses `?`".to_string()),
        }
    }

    /// A `&V`.
    fn rf(&mut self, e: &Expr) -> R<String> {
        if let Expr::FnCall { .. } = e { if let Some(t) = self.const_str(e) { return Ok(format!("&cx.k[{}]", self.konst(&t))); } }
        if self.is_int(e) { return Ok(format!("&V::I({})", self.int(e)?)); }
        if self.is_flt(e) { return Ok(format!("&V::F({})", self.flt(e)?)); }
        match e {
            Expr::Ident(name) => match self.local(name) {
                Some(_) => Ok(format!("&u_{}", name)),
                None => Err(format!("reads '{}', which is not a local (a memory slot, a state or a variant)", name)),
            },
            Expr::Literal(Literal::String(s)) if static_text(s).is_some() => {
                let text = static_text(s).unwrap_or_default();
                Ok(format!("&cx.k[{}]", self.konst(&text)))
            }
            // read where it is: no copy of the field or the element for a
            // comparison or an argument
            Expr::FieldAccess { target, field } => {
                let at = self.place(&target.node, field);
                let t = self.rf(&target.node)?;
                if let (Some(i), Some(h)) = (at, self.var_head(&target.node)) {
                    return Ok(format!("&*field_var({}, {}, &cx.heads[{}], &cx.k[{}])", t, i, h, self.konst(field)));
                }
                if let (Some(i), Some(sh)) = (at, self.rec_shape(&target.node)) {
                    return Ok(format!("&*field_shape({}, {}, &cx.shapes[{}], &cx.k[{}])", t, i, sh, self.konst(field)));
                }
                match at {
                    Some(i) => Ok(format!("&*field_at({}, {}, &cx.k[{}])", t, i, self.konst(field))),
                    None => { self.ics += 1; Ok(format!("&*field_ic({}, &cx.k[{}], &cx.ic[{}])", t, self.konst(field), self.ics - 1)) }
                }
            }
            Expr::Index { target, index } => {
                let t = self.rf(&target.node)?;
                let i = self.rf(&index.node)?;
                Ok(format!("&*index_ref({}, {})", t, i))
            }
            Expr::ListLiteral(items) if self.const_list(items).is_some() => {
                let i = self.const_list(items).unwrap_or(0);
                Ok(format!("&cx.l[{}]", i))
            }
            _ => Ok(format!("&({})", self.val(e)?)),
        }
    }

    /// Where the types say the field `field` of `target` lies: the place
    /// of the key in a map built with constant keys. A hint: the generated
    /// code checks the key it finds there.
    fn place(&self, target: &Expr, field: &str) -> Option<usize> {
        match self.ty(target) {
            Ty::Rec(fs, _) | Ty::Var(_, fs) => fs.iter().position(|(n, _)| n == field),
            _ => None,
        }
    }

    /// The keys of the record the types say `target` is, when the program
    /// writes a record of exactly those keys somewhere: a record written
    /// there holds those very keys, and its fields are then where they were
    /// written.
    fn rec_shape(&self, target: &Expr) -> Option<usize> {
        let Ty::Rec(fs, _) = self.ty(target) else { return None };
        self.shapes.iter().position(|ks| ks.len() == fs.len() && ks.iter().zip(fs.iter()).all(|(k, (n, _))| self.consts.get(*k) == Some(n)))
    }

    /// The head of the variant the types say `target` is, when it is one
    /// written here as the host encodes it: a value made in this crate holds
    /// that very head, and its fields are then where they were declared.
    fn var_head(&mut self, target: &Expr) -> Option<usize> {
        let Ty::Var(variant, fs) = self.ty(target) else { return None };
        let (ty, decl) = self.plain_variants.get(&variant).cloned()?;
        if decl.len() != fs.len() || decl.iter().zip(fs.iter()).any(|((a, _), (b, _))| a != b) { return None; }
        Some(match self.heads.iter().position(|h| h.0 == ty && h.1 == variant) {
            Some(i) => i,
            None => { self.heads.push((ty, variant, decl.iter().map(|(n, _)| n.clone()).collect())); self.heads.len() - 1 }
        })
    }

    /// A Rust bool, where the language asks for a Bool (`&&`, `||`, `!`, a guard).
    fn strict(&mut self, e: &Expr) -> R<String> {
        match e {
            Expr::CmpOp { left, op, right } if self.int_known(&left.node) && self.int_known(&right.node) => {
                // two machine integers: compared as such
                let f = match op { CmpOp::Lt => "<", CmpOp::Gt => ">", CmpOp::Le => "<=", CmpOp::Ge => ">=", CmpOp::Eq => "==", CmpOp::Ne => "!=" };
                let l = self.int(&left.node)?;
                let r = self.int(&right.node)?;
                Ok(format!("({} {} {})", l, f, r))
            }
            Expr::CmpOp { left, op: op @ (CmpOp::Eq | CmpOp::Ne), right } if self.const_str(&left.node).is_some() != self.const_str(&right.node).is_some() => {
                // `x == "op"`: the bytes compared where the question is asked
                let (text, other) = match self.const_str(&right.node) { Some(t) => (t, &left.node), None => (self.const_str(&left.node).unwrap_or_default(), &right.node) };
                let not = if matches!(op, CmpOp::Ne) { "!" } else { "" };
                // `s[i] == "x"`: the character of a text looked at where it
                // lies, not made into a value to be compared and dropped
                if let Expr::Index { target, index } = other {
                    if self.int_known(&index.node) {
                        let t = self.rf(&target.node)?;
                        let i = self.int(&index.node)?;
                        return Ok(format!("{}at_eq_k({}, {}, {:?}, &cx.k[{}])", not, t, i, text, self.konst(&text)));
                    }
                }
                let o = self.rf(other)?;
                Ok(format!("{}eq_k({}, {:?}, &cx.k[{}])", not, o, text, self.konst(&text)))
            }
            Expr::CmpOp { left, op, right } => {
                let f = match op { CmpOp::Lt => "lt", CmpOp::Gt => "gt", CmpOp::Le => "le", CmpOp::Ge => "ge", CmpOp::Eq => "eq", CmpOp::Ne => "ne" };
                let l = self.rf(&left.node)?;
                let r = self.rf(&right.node)?;
                Ok(format!("{}({}, {})", f, l, r))
            }
            Expr::Not(inner) => Ok(format!("!({})", self.strict(&inner.node)?)),
            Expr::BinaryOp { left, op: BinOp::And, right } => {
                let l = self.strict(&left.node)?;
                let r = self.strict(&right.node)?;
                Ok(format!("(({}) && ({}))", l, r))
            }
            Expr::BinaryOp { left, op: BinOp::Or, right } => {
                let l = self.strict(&left.node)?;
                let r = self.strict(&right.node)?;
                Ok(format!("(({}) || ({}))", l, r))
            }
            Expr::Literal(Literal::Bool(b)) => Ok(b.to_string()),
            _ => Ok(format!("as_bool({})", self.rf(e)?)),
        }
    }

    /// A Rust bool, as `if` and `while` read a condition (`()` is false).
    fn cond(&mut self, e: &Expr) -> R<String> {
        match e {
            Expr::CmpOp { .. } | Expr::Not(_) | Expr::BinaryOp { op: BinOp::And | BinOp::Or, .. } | Expr::Literal(Literal::Bool(_)) => self.strict(e),
            _ => Ok(format!("truth({})", self.rf(e)?)),
        }
    }

    fn refs(&mut self, args: &[&Expr]) -> R<String> {
        let mut parts = Vec::with_capacity(args.len());
        for a in args { parts.push(self.rf(a)?); }
        Ok(parts.join(", "))
    }

    fn closure(&mut self, e: &Expr) -> R<String> {
        let (param, stmts, result): (&String, &[Spanned<Statement>], &Expr) = match e {
            Expr::Lambda { param, body } => (param, &[], &body.node),
            Expr::LambdaBlock { param, stmts, result } => (param, stmts.as_slice(), &result.node),
            _ => unreachable!(),
        };
        if param.starts_with("__args") { return Err("uses a lambda of several parameters".to_string()); }
        self.scopes.push(HashSet::new());
        self.lambda_base.push(self.scopes.len() - 1);
        self.lambda_loop_base.push(self.loop_depth);
        self.typer.borrow_mut().enter(e);
        let out = (|| -> R<String> {
            let p = self.declare(param)?;
            let mut body = String::new();
            for s in stmts { self.stmt(&s.node, &mut body)?; }
            let r = self.val(result)?;
            Ok(format!("|mut {}: V| -> V {{ {} {} }}", p, body, r))
        })();
        self.typer.borrow_mut().leave();
        self.lambda_loop_base.pop();
        self.lambda_base.pop();
        self.scopes.pop();
        out
    }

    /// `name(args)`: this cell's handler, a builtin compiled here, or one of the host's.
    fn call(&mut self, name: &str, args: &[&Expr]) -> R<String> {
        if name == "_coalesce" && args.len() == 2 {
            let a = self.val(args[0])?;
            let b = self.val(args[1])?;
            return Ok(format!("{{ let t = {}; if matches!(t, V::U) {{ {} }} else {{ t }} }}", a, b));
        }
        if self.local(name).is_some() { return Err(format!("calls the local '{}'", name)); }
        if self.variants.contains(name) { return Err(format!("builds the variant '{}'", name)); }
        if self.user_call(name, args.len())? {
            if !ident_ok(name) { return Err(format!("the name '{}' is not one the native compiler writes", name)); }
            // arguments are lent: the handler copies the ones it changes
            let mut parts = vec!["cx".to_string()];
            for a in args { parts.push(self.rf(a)?); }
            if !self.callees.iter().any(|c| c == name) { self.callees.push(name.to_string()); }
            return Ok(format!("h_{}({})", name, parts.join(", ")));
        }
        self.builtin(name, args)
    }

    fn builtin(&mut self, name: &str, args: &[&Expr]) -> R<String> {
        let n = args.len();
        let lambda_at_1 = n >= 2 && matches!(args[1], Expr::Lambda { .. } | Expr::LambdaBlock { .. });
        if lambda_at_1 {
            let f = match (name, n) {
                ("map", 2) => "l_map", ("filter", 2) => "l_filter", ("find", 2) => "l_find",
                ("any", 2) => "l_any", ("all", 2) => "l_all", ("count", 2) => "l_count",
                ("sort_by", 2) | ("sort_by", 3) => "l_sort_by",
                _ => return Err(format!("gives a lambda to '{}'", name)),
            };
            // `sort_by(xs, x => [a, b])`, each part an Int by the types
            if f == "l_sort_by" && self.typed {
                let desc = match args.get(2) {
                    None => Some(false),
                    Some(Expr::Literal(Literal::String(o))) if o == "asc" => Some(false),
                    Some(Expr::Literal(Literal::String(o))) if o == "desc" => Some(true),
                    _ => None,
                };
                if let (Some(desc), Expr::Lambda { param, body }) = (desc, args[1]) {
                    if let Expr::ListLiteral(parts) = &body.node {
                        self.typer.borrow_mut().enter(args[1]);
                        let int_keys = parts.iter().all(|p| self.ty(&p.node) == Ty::Int);
                        self.typer.borrow_mut().leave();
                        if (2..=4).contains(&parts.len()) && !param.starts_with("__args") && int_keys {
                            let list = self.rf(args[0])?;
                            self.scopes.push(HashSet::new());
                            self.lambda_base.push(self.scopes.len() - 1);
                            self.lambda_loop_base.push(self.loop_depth);
                            self.typer.borrow_mut().enter(args[1]);
                            let out = (|| -> R<String> {
                                let p = self.declare(param)?;
                                let mut ks = Vec::new();
                                for part in parts { ks.push(self.int(&part.node)?); }
                                Ok(format!("l_sort_by_ints::<{}>({}, {}, |{}: &V| [{}])", ks.len(), list, desc, p, ks.join(", ")))
                            })();
                            self.typer.borrow_mut().leave();
                            self.lambda_loop_base.pop();
                            self.lambda_base.pop();
                            self.scopes.pop();
                            return out;
                        }
                    }
                }
            }
            let list = self.rf(args[0])?;
            let order = if n == 3 { Some(self.rf(args[2])?) } else { None };
            let clo = self.closure(args[1])?;
            return Ok(match (f, order) {
                ("l_sort_by", Some(o)) => format!("l_sort_by({}, Some({}), {})", list, o, clo),
                ("l_sort_by", None) => format!("l_sort_by({}, None, {})", list, clo),
                _ => format!("{}({}, {})", f, list, clo),
            });
        }
        if args.iter().any(|a| matches!(a, Expr::Lambda { .. } | Expr::LambdaBlock { .. })) {
            return Err(format!("gives a lambda to '{}'", name));
        }
        if name == "contains" && n == 2 {
            if let Expr::ListLiteral(items) = args[0] {
                if let Some(i) = self.const_list(items) {
                    if self.const_lists[i].1 {
                        // a few constants: compared where the question is asked
                        if self.const_texts[i].len() <= 16 {
                            let alts: Vec<String> = self.const_texts[i].iter().map(|t| format!("{:?}", t)).collect();
                            return Ok(format!("c_among(cx, {}, {}, |s_| matches!(s_, {}))", i, self.rf(args[1])?, alts.join(" | ")));
                        }
                        return Ok(format!("c_contains(cx, {}, {})", i, self.rf(args[1])?));
                    }
                }
            }
        }
        let fixed = match (name, n) {
            ("regex_match", 2) => Some("b_regex_match"), ("fields", 1) => Some("b_fields"), ("regex_replace", 3) => Some("b_regex_replace"),
            ("len", 1) => Some("b_len"), ("contains", 2) => Some("b_contains"),
            ("starts_with", 2) => Some("b_starts_with"), ("ends_with", 2) => Some("b_ends_with"),
            ("join", 2) => Some("b_join"), ("chr", 1) => Some("b_chr"), ("to_string", 1) => Some("b_to_string"),
            ("sum", 1) => Some("b_sum"), ("to_float", 1) => Some("b_to_float"), ("to_int", 1) => Some("b_to_int"),
            ("nth", 2) => Some("b_nth"), ("keys", 1) => Some("b_keys"), ("values", 1) => Some("b_values"),
            ("lowercase", 1) => Some("b_lowercase"), ("uppercase", 1) => Some("b_uppercase"),
            ("replace", 3) => Some("b_replace"), ("index_of", 2) => Some("b_index_of"), ("split", 2) => Some("b_split"),
            ("reverse", 1) => Some("b_reverse"), ("ord", 1) => Some("b_ord"),
            _ => None,
        };
        if let Some(f) = fixed {
            return Ok(format!("{}({})", f, self.refs(args)?));
        }
        let sliced = match (name, n) {
            ("slice", 2) | ("slice", 3) => Some("b_slice"), ("range", 2) | ("range", 3) => Some("b_range"),
            ("trim", 1) | ("trim", 2) => Some("b_trim"), ("min", 2) => Some("b_min"), ("max", 2) => Some("b_max"),
            ("concat", 2) => Some("b_concat"),
            ("push", k) if k >= 1 => Some("b_push"),
            ("with", k) if k % 2 == 1 => Some("b_with"),
            ("map", k) if k % 2 == 0 => Some("b_map"),
            _ => None,
        };
        // `map("a", x, "b", y)`: constant keys, each once
        if name == "map" && n >= 2 && n % 2 == 0 {
            let keys: Option<Vec<String>> = args.iter().step_by(2).map(|a| match a { Expr::Literal(Literal::String(s)) => static_text(s), _ => None }).collect();
            if let Some(keys) = keys {
                let distinct: HashSet<&String> = keys.iter().collect();
                if distinct.len() == keys.len() {
                    let mut parts = Vec::with_capacity(keys.len());
                    for i in 0..keys.len() { parts.push(self.val(args[2 * i + 1])?); }
                    let ks: Vec<usize> = keys.iter().map(|k| self.konst(k)).collect();
                    let shape = match self.shapes.iter().position(|s| *s == ks) {
                        Some(i) => i,
                        None => { self.shapes.push(ks); self.shapes.len() - 1 }
                    };
                    return Ok(format!("rec_new(&cx.shapes[{}], vec![{}])", shape, parts.join(", ")));
                }
            }
        }
        if let Some(f) = sliced {
            return Ok(format!("{}(&[{}])", f, self.refs(args)?));
        }
        if host_builtin(name) {
            return Ok(format!("host({:?}, &[{}])", format!("b:{}", name), self.refs(args)?));
        }
        Err(format!("calls '{}', which is not a handler of this cell or a builtin that only reads its arguments", name))
    }

    /// `t.m(args)`
    fn method(&mut self, target: &Expr, method: &str, args: &[&Expr]) -> R<String> {
        if let Expr::Ident(n) = target {
            if self.local(n).is_none() { return Err(format!("calls '{}.{}', and '{}' is not a local (a memory slot or another cell)", n, method, n)); }
        }
        if self.user_call(method, args.len() + 1)? {
            let mut all: Vec<&Expr> = vec![target];
            all.extend(args.iter().copied());
            return self.call(method, &all);
        }
        let lambda_at_0 = !args.is_empty() && matches!(args[0], Expr::Lambda { .. } | Expr::LambdaBlock { .. });
        if !lambda_at_0 {
            match (method, args.len()) {
                ("get", k) if k <= 2 => {
                    let t = self.rf(target)?;
                    return Ok(format!("m_get({}, &[{}])", t, self.refs(args)?));
                }
                ("has", 1) => {
                    let t = self.rf(target)?;
                    return Ok(format!("m_has({}, {})", t, self.rf(args[0])?));
                }
                ("length", 0) => return Err("calls `.length()`".to_string()),
                _ => {}
            }
        }
        let mut all: Vec<&Expr> = vec![target];
        all.extend(args.iter().copied());
        self.builtin(method, &all)
    }

    fn value_block(&mut self, body: &[Spanned<Statement>], result: &Expr) -> R<String> {
        self.scopes.push(HashSet::new());
        let out = (|| -> R<String> {
            let mut s = String::new();
            for st in body { self.stmt(&st.node, &mut s)?; }
            let r = self.val(result)?;
            Ok(format!("{{ {} {} }}", s, r))
        })();
        self.scopes.pop();
        out
    }

    fn pattern(&mut self, p: &MatchPattern) -> R<(String, Option<String>)> {
        Ok(match p {
            MatchPattern::Wildcard => ("true".to_string(), None),
            MatchPattern::Variable(name) => ("true".to_string(), Some(name.clone())),
            MatchPattern::Literal(l) => {
                if let Literal::String(s) = l { if s.contains('{') { return Err("matches on a string with `{`".to_string()); } }
                let v = self.lit(l)?;
                (format!("pat_eq(&m, &({}))", v), None)
            }
            MatchPattern::Or(alts) => {
                let mut cs = Vec::new();
                for a in alts {
                    let (c, b) = self.pattern(a)?;
                    if b.is_some() { return Err("matches on alternatives that bind a name".to_string()); }
                    cs.push(format!("({})", c));
                }
                (cs.join(" || "), None)
            }
            _ => return Err("matches on a pattern the native compiler does not write (a map, a prefix, a range or a variant)".to_string()),
        })
    }

    /// `match`. As an expression each arm answers; as a statement its value is dropped.
    fn match_expr(&mut self, subject: &Expr, arms: &[MatchArm], want_value: bool) -> R<String> {
        let subj = self.val(subject)?;
        self.labels += 1;
        let label = format!("'m{}", self.labels);
        let mut out = format!("{}: {{ let m = {}; ", label, subj);
        for arm in arms {
            let (c, bind) = self.pattern(&arm.pattern)?;
            self.scopes.push(HashSet::new());
            let r = (|| -> R<String> {
                let mut s = String::new();
                if let Some(b) = &bind {
                    let n = self.declare(b)?;
                    s.push_str(&format!("let mut {} = m.clone(); ", n));
                }
                let mut inner = String::new();
                for st in &arm.body { self.stmt(&st.node, &mut inner)?; }
                let unit_result = matches!(arm.result.node, Expr::Literal(Literal::Unit));
                let in_place = matches!(&arm.result.node, Expr::MethodCall { target, method, .. }
                    if matches!(target.node, Expr::Ident(_)) && matches!(method.as_str(), "push" | "set" | "put" | "delete" | "remove"));
                if want_value {
                    if (unit_result && !arm.body.is_empty()) || in_place {
                        return Err("has a `match` arm whose value is its last statement".to_string());
                    }
                    let v = self.val(&arm.result.node)?;
                    inner.push_str(&format!("break {} ({});", label, v));
                } else {
                    if !unit_result { self.stmt(&Statement::ExprStmt { expr: arm.result.clone() }, &mut inner)?; }
                    inner.push_str(&format!("break {} V::U;", label));
                }
                match &arm.guard {
                    Some(g) => { let gc = self.strict(&g.node)?; s.push_str(&format!("if {} {{ {} }}", gc, inner)); }
                    None => s.push_str(&inner),
                }
                Ok(s)
            })();
            self.scopes.pop();
            out.push_str(&format!("if {} {{ {} }} ", c, r?));
        }
        out.push_str("no_arm(&m) }");
        Ok(out)
    }

    // ── Statements ───────────────────────────────────────────────────

    fn block(&mut self, body: &[Spanned<Statement>], out: &mut String) -> R<()> {
        self.scopes.push(HashSet::new());
        let r = (|| -> R<()> {
            for s in body { self.stmt(&s.node, out)?; }
            Ok(())
        })();
        self.scopes.pop();
        r
    }

    /// `xs.push(v)`, `m.set(k, v)`, `m.delete(k)` on a local, as a statement.
    fn in_place(&mut self, e: &Expr, out: &mut String) -> R<bool> {
        let Expr::MethodCall { target, method, args } = e else { return Ok(false) };
        let Expr::Ident(local) = &target.node else { return Ok(false) };
        let arity_ok = match method.as_str() { "push" | "delete" | "remove" => args.len() == 1, "set" | "put" => args.len() == 2, _ => false };
        if !arity_ok || self.local(local).is_none() { return Ok(false); }
        if self.all_arities.contains(&(method.as_str(), args.len() + 1)) {
            return Err(format!("calls `.{}(…)` as a statement while a handler named '{}' takes it", method, method));
        }
        let x = self.writable(local)?;
        match method.as_str() {
            "push" => {
                let v = self.val(&args[0].node)?;
                out.push_str(&format!("{{ let t = {}; if !push_mut(&mut {}, t) {{ bail(); }} }}\n", v, x));
            }
            "set" | "put" => {
                let k = self.val(&args[0].node)?;
                let v = self.val(&args[1].node)?;
                out.push_str(&format!("{{ let k = {}; let t = {}; if !set_mut(&mut {}, &k, t) {{ bail(); }} }}\n", k, v, x));
            }
            _ => {
                let k = self.val(&args[0].node)?;
                out.push_str(&format!("{{ let k = {}; if !del_mut(&mut {}, &k) {{ bail(); }} }}\n", k, x));
            }
        }
        Ok(true)
    }

    fn assign(&mut self, name: &str, value: &Expr, out: &mut String) -> R<()> {
        let x = self.writable(name)?;
        if self.ints.contains(name) {
            let v = self.int(value)?;
            out.push_str(&format!("{} = {};\n", x, v));
            return Ok(());
        }
        if self.floats.contains(name) {
            let v = self.flt(value)?;
            out.push_str(&format!("{} = {};\n", x, v));
            return Ok(());
        }
        let same = |e: &Expr| matches!(e, Expr::Ident(n) if n == name);
        // the forms the interpreter writes in place: the same values, without the copy
        if let Expr::FnCall { name: f, args } = value {
            let plain = self.local(f).is_none() && !self.variants.contains(f.as_str()) && !self.user_call(f, args.len())?;
            if plain && matches!(f.as_str(), "list" | "push" | "append") && args.len() >= 2 && same(&args[0].node) {
                let mut parts = Vec::new();
                for a in &args[1..] { parts.push(self.val(&a.node)?); }
                out.push_str(&format!("{{ let t = vec![{}]; append_assign(&mut {}, {:?}, t); }}\n", parts.join(", "), x, f));
                return Ok(());
            }
            if plain && f == "with" && args.len() >= 3 && (args.len() - 1) % 2 == 0 && same(&args[0].node) {
                let mut parts = Vec::new();
                for a in &args[1..] { parts.push(self.val(&a.node)?); }
                if parts.len() == 2 {
                    // one key: the two values as they are, no list of them
                    out.push_str(&format!("{{ let tk = {}; let tv = {}; with_assign1(&mut {}, tk, tv); }}\n", parts[0], parts[1], x));
                } else {
                    out.push_str(&format!("{{ let t = vec![{}]; with_assign(&mut {}, t); }}\n", parts.join(", "), x));
                }
                return Ok(());
            }
            if plain && f == "without" && args.len() >= 2 && same(&args[0].node) {
                let mut parts = Vec::new();
                for a in &args[1..] { parts.push(self.val(&a.node)?); }
                out.push_str(&format!("{{ let t = vec![{}]; without_assign(&mut {}, t); }}\n", parts.join(", "), x));
                return Ok(());
            }
        }
        if let Expr::Pipe { left, right } = value {
            if let Expr::FnCall { name: f, args } = &right.node {
                let plain = self.local(f).is_none() && !self.user_call(f, args.len() + 1)?;
                if plain && f == "with" && args.len() % 2 == 0 && !args.is_empty() && same(&left.node) {
                    let mut parts = Vec::new();
                    for a in args { parts.push(self.val(&a.node)?); }
                    if parts.len() == 2 {
                    // one key: the two values as they are, no list of them
                    out.push_str(&format!("{{ let tk = {}; let tv = {}; with_assign1(&mut {}, tk, tv); }}\n", parts[0], parts[1], x));
                } else {
                    out.push_str(&format!("{{ let t = vec![{}]; with_assign(&mut {}, t); }}\n", parts.join(", "), x));
                }
                    return Ok(());
                }
            }
        }
        if let Expr::BinaryOp { left, op: BinOp::Add, right } = value {
            if same(&left.node) {
                let r = self.val(&right.node)?;
                out.push_str(&format!("{{ let t = {}; add_assign(&mut {}, t); }}\n", r, x));
                return Ok(());
            }
        }
        let v = self.val(value)?;
        out.push_str(&format!("{{ let t = {}; {} = t; }}\n", v, x));
        Ok(())
    }

    fn stmt(&mut self, s: &Statement, out: &mut String) -> R<()> {
        match s {
            Statement::Let { name, value } => {
                if self.ints.contains(name) {
                    let v = self.int(&value.node)?;
                    let n = self.declare(name)?;
                    out.push_str(&format!("let mut {}: i64 = {};\n", n, v));
                    return Ok(());
                }
                if self.floats.contains(name) {
                    let v = self.flt(&value.node)?;
                    let n = self.declare(name)?;
                    out.push_str(&format!("let mut {}: f64 = {};\n", n, v));
                    return Ok(());
                }
                if self.lent_lets.contains(name) && self.lambda_base.is_empty() {
                    let r = self.rf(&value.node)?;
                    if let Some(found) = r.strip_prefix("&*") {
                        let n = self.declare(name)?;
                        out.push_str(&format!("let b_{} = {};\nlet {}: &V = &*b_{};\n", name, found, n, name));
                        return Ok(());
                    }
                }
                let v = self.val(&value.node)?;
                let n = self.declare(name)?;
                out.push_str(&format!("let mut {} = {};\n", n, v));
            }
            Statement::Assign { name, value } => self.assign(name, &value.node, out)?,
            Statement::IndexSet { name, index, value } => {
                let x = self.writable(name)?;
                let i = self.val(&index.node)?;
                let v = self.val(&value.node)?;
                out.push_str(&format!("{{ let i = {}; let t = {}; index_set(&mut {}, i, t); }}\n", i, v, x));
            }
            Statement::Return { value } => {
                if !self.lambda_base.is_empty() { return Err("returns from inside a lambda".to_string()); }
                let v = self.val(&value.node)?;
                out.push_str(&format!("return {};\n", v));
            }
            Statement::Break | Statement::Continue => {
                if self.loop_depth == self.lambda_loop_base.last().copied().unwrap_or(0) {
                    return Err("has a `break` or `continue` outside a loop".to_string());
                }
                out.push_str(if matches!(s, Statement::Break) { "break;\n" } else { "continue;\n" });
            }
            Statement::If { condition, then_body, else_body } => {
                let c = self.cond(&condition.node)?;
                out.push_str(&format!("if {} {{\n", c));
                self.block(then_body, out)?;
                if else_body.is_empty() { out.push_str("}\n"); } else {
                    out.push_str("} else {\n");
                    self.block(else_body, out)?;
                    out.push_str("}\n");
                }
            }
            Statement::For { var, iter, body, bound } => {
                if bound.is_some() { return Err("has a `for` with a declared [loop_bound]".to_string()); }
                let mut head = String::new();
                let mut ranged = false;
                let mut counted = false;
                if let Expr::FnCall { name: f, args } = &iter.node {
                    if f == "range" && (2..=3).contains(&args.len()) && self.local("range").is_none() && !self.user_call("range", args.len())? {
                        let a = self.val(&args[0].node)?;
                        let b = self.val(&args[1].node)?;
                        let step = match args.get(2) { Some(s) => Some(self.val(&s.node)?), None => None };
                        head = match step {
                            Some(s) => format!("{{ let ra = {}; let rb = {}; let rs = {}; for mut VAR in range_it(&ra, &rb, Some(&rs)) {{\n", a, b, s),
                            // two Ints and a counter kept as one: the machine's own loop
                            None if self.ints.contains(var) && self.int_known(&args[0].node) && self.int_known(&args[1].node) => {
                                counted = true;
                                format!("{{ let ra: i64 = as_i(&{}); let rb: i64 = as_i(&{}); for i_VAR in ra..rb {{\nlet mut VAR: i64 = i_VAR;\n", a, b)
                            }
                            None => format!("{{ let ra = {}; let rb = {}; for mut VAR in range_it(&ra, &rb, None) {{\n", a, b),
                        };
                        ranged = true;
                    }
                }
                // `for c in split(text, "")`: the characters one by one,
                // without the list of them
                if let Expr::FnCall { name: f, args } = &iter.node {
                    if f == "split" && args.len() == 2 && matches!(&args[1].node, Expr::Literal(Literal::String(sep)) if sep.is_empty())
                        && self.local("split").is_none() && !self.variants.contains("split") && !self.user_call("split", 2)? {
                        let text = self.val(&args[0].node)?;
                        head = if self.lent.contains(var) && self.lambda_base.is_empty() {
                            format!("{{ let it_ = {}; let mut ch_ = chars_it(&it_); while let Some(VAR) = ch_.next_ref() {{\n", text)
                        } else {
                            format!("{{ let it_ = {}; for mut VAR in chars_it(&it_) {{\n", text)
                        };
                        ranged = true;
                    }
                }
                if !ranged {
                    let it = self.val(&iter.node)?;
                    head = if self.lent.contains(var) && self.lambda_base.is_empty() {
                        format!("{{ let it_ = iter_list({}); for VAR in it_.iter() {{\n", it)
                    } else {
                        format!("{{ let it_ = {}; for mut VAR in iter(it_) {{\n", it)
                    };
                }
                self.scopes.push(HashSet::new());
                self.loop_depth += 1;
                let r = (|| -> R<()> {
                    let v = self.declare(var)?;
                    out.push_str(&head.replace("VAR", &v));
                    if self.ints.contains(var) && !counted { out.push_str(&format!("let mut {}: i64 = as_i(&{});\n", v, v)); }
                    if self.floats.contains(var) { out.push_str(&format!("let mut {}: f64 = as_f(&{});\n", v, v)); }
                    self.block(body, out)
                })();
                self.loop_depth -= 1;
                self.scopes.pop();
                r?;
                out.push_str("} }\n");
            }
            Statement::While { condition, body, bound } => {
                if bound.is_some() { return Err("has a `while` with a declared [loop_bound]".to_string()); }
                let c = self.cond(&condition.node)?;
                out.push_str(&format!("while {} {{\n", c));
                self.loop_depth += 1;
                let r = self.block(body, out);
                self.loop_depth -= 1;
                r?;
                out.push_str("}\n");
            }
            Statement::ExprStmt { expr } => {
                if self.in_place(&expr.node, out)? { return Ok(()); }
                if let Expr::Match { subject, arms } = &expr.node {
                    let m = self.match_expr(&subject.node, arms, false)?;
                    out.push_str(&format!("let _ = {};\n", m));
                    return Ok(());
                }
                let v = self.val(&expr.node)?;
                out.push_str(&format!("let _ = {};\n", v));
            }
            Statement::Require { constraint, else_signal, .. } => {
                // `under "ID"` — the parser's `require true == true else LawHandled`
                let trivial = else_signal == "LawHandled" && matches!(&constraint.node, Constraint::Comparison { left, op: CmpOp::Eq, right }
                    if matches!(left.node, Expr::Literal(Literal::Bool(true))) && matches!(right.node, Expr::Literal(Literal::Bool(true))));
                if !trivial { return Err("has a `require`".to_string()); }
            }
            Statement::Emit { .. } => return Err("emits a signal".to_string()),
            Statement::Ensure { .. } => return Err("has an `ensure`".to_string()),
            Statement::MethodCall { target, method, .. } => return Err(format!("calls `{}.{}` on a memory slot or another cell", target, method)),
        }
        Ok(())
    }

    /// The body of a handler: its last statement is its value when no
    /// `return` ran (the interpreter's rule).
    fn tail(&mut self, body: &[Spanned<Statement>], out: &mut String) -> R<()> {
        let Some((last, init)) = body.split_last() else {
            out.push_str("return V::U;\n");
            return Ok(());
        };
        for s in init { self.stmt(&s.node, out)?; }
        match &last.node {
            Statement::Return { .. } => self.stmt(&last.node, out)?,
            Statement::If { condition, then_body, else_body } => {
                let c = self.cond(&condition.node)?;
                out.push_str(&format!("if {} {{\n", c));
                self.scopes.push(HashSet::new());
                let r = self.tail(then_body, out);
                self.scopes.pop();
                r?;
                out.push_str("} else {\n");
                self.scopes.push(HashSet::new());
                let r = self.tail(else_body, out);
                self.scopes.pop();
                r?;
                out.push_str("}\n");
            }
            Statement::ExprStmt { expr } => {
                if self.in_place(&expr.node, out)? {
                    out.push_str("return V::U;\n");
                } else if matches!(expr.node, Expr::Match { .. }) {
                    return Err("ends with a `match` whose value is the handler's".to_string());
                } else {
                    let v = self.val(&expr.node)?;
                    out.push_str(&format!("return {};\n", v));
                }
            }
            Statement::For { .. } => return Err("can end on a `for` without `return` (its value would be the loop's last statement)".to_string()),
            _ => {
                self.stmt(&last.node, out)?;
                out.push_str("return V::U;\n");
            }
        }
        Ok(())
    }

    /// One handler as a Rust function, and the handlers it calls.
    fn handler(&mut self, h: &OnSection, entry: bool) -> R<(String, Vec<String>)> {
        if !ident_ok(&h.signal_name) { return Err(format!("the name '{}' is not one the native compiler writes", h.signal_name)); }
        self.scopes = vec![HashSet::new()];
        self.lambda_base.clear();
        self.lambda_loop_base.clear();
        self.loop_depth = 0;
        self.callees.clear();
        self.entry = entry;
        self.cur = h.signal_name.clone();
        self.ints.clear();
        self.floats.clear();
        let (ints, floats) = self.ints_of(h);
        self.ints = ints;
        self.floats = floats;
        let mut params = Vec::new();
        let mut checks = String::new();
        for p in &h.params {
            let n = self.declare(&p.name)?;
            let elem = |t: &TypeExpr| match t { TypeExpr::Simple(e) => match e.as_str() { "Int" => Some('i'), "String" => Some('s'), "Bool" => Some('b'), _ => None }, _ => None };
            let check: Option<String> = match &p.ty.node {
                TypeExpr::Simple(t) => match t.as_str() {
                    "Any" => Some(String::new()), "Int" => Some("p_int(&X);".into()), "Float" => Some("p_float(&X);".into()), "String" => Some("p_string(&X);".into()),
                    "Bool" => Some("p_bool(&X);".into()), "List" => Some("p_list(&X);".into()), "Map" => Some("p_map(&X);".into()),
                    _ => None,
                },
                // `List<Int>`, `Map<String, Bool>`: every element, as the interpreter checks them
                TypeExpr::Generic { name, args } if name == "List" && args.len() == 1 =>
                    elem(&args[0].node).map(|k| format!("p_list_of(&X, '{}');", k)),
                TypeExpr::Generic { name, args } if name == "Map" && args.len() == 2 && matches!(&args[0].node, TypeExpr::Simple(k) if k == "String") =>
                    elem(&args[1].node).map(|k| format!("p_map_of(&X, '{}');", k)),
                _ => None,
            };
            match check {
                Some(c) if c.is_empty() => {}
                Some(c) => checks.push_str(&format!("{}\n", c.replace('X', &n))),
                // the entry's arguments were checked by the interpreter before the call
                None if entry => {}
                None => return Err(format!("has a parameter '{}' of a type the native compiler does not check ({})", p.name, crate::commands::describe::format_type(&p.ty.node))),
            }
            params.push((p.name.clone(), n));
        }
        self.written.borrow_mut().clear();
        let mut body = String::new();
        self.tail(&h.body, &mut body)?;
        // a parameter is lent by the caller; one the body assigns or
        // changes in place is the handler's own copy
        let written = self.written.borrow().clone();
        let mut own = String::new();
        for (name, n) in &params {
            if self.ints.contains(name) { own.push_str(&format!("let mut {}: i64 = as_i({});\n", n, n)); }
            else if self.floats.contains(name) { own.push_str(&format!("let mut {}: f64 = as_f({});\n", n, n)); }
            else if written.contains(name) { own.push_str(&format!("let mut {}: V = {}.clone();\n", n, n)); }
        }
        let params: Vec<String> = params.iter().map(|(_, n)| format!("{}: &V", n)).collect();
        let checks = format!("{}{}", checks, own);
        let sig = if params.is_empty() { "cx: &Cx".to_string() } else { format!("cx: &Cx, {}", params.join(", ")) };
        let src = format!("fn h_{}({}) -> V {{\nlet _d = cx.enter();\n{}{}}}\n\n", h.signal_name, sig, checks, body);
        Ok((src, std::mem::take(&mut self.callees)))
    }
}

/// Compile the `[native]` handlers of `cell` named in `candidates`, with
/// every handler they reach. A candidate that reaches something this mode
/// does not write is refused, with the reason and the path to it.
pub fn compile_cell(cell: &CellDef, program: &Program, candidates: &[String]) -> DynOutcome {
    let mut handlers: HashMap<&str, &OnSection> = HashMap::new();
    let mut twice: HashSet<&str> = HashSet::new();
    let mut face: HashSet<&str> = HashSet::new();
    for s in &cell.sections {
        match &s.node {
            Section::OnSignal(on) => { if handlers.insert(on.signal_name.as_str(), on).is_some() { twice.insert(on.signal_name.as_str()); } }
            Section::Face(f) => for d in &f.declarations {
                if let FaceDecl::Signal(sig) = &d.node { face.insert(sig.name.as_str()); }
            },
            _ => {}
        }
    }
    let mut variants: HashSet<&str> = HashSet::new();
    let mut all_arities: HashSet<(&str, usize)> = HashSet::new();
    for c in &program.cells {
        for s in &c.node.sections {
            match &s.node {
                Section::Variants(vs) => for v in &vs.variants { variants.insert(v.node.name.as_str()); },
                Section::OnSignal(on) => for n in crate::ast::accepted_arities(&on.params) { all_arities.insert((on.signal_name.as_str(), n)); },
                _ => {}
            }
        }
    }
    // `Finding { row: Int, code: String, message: String }`, declared by one
    // type only: built here when each value has its declared plain type
    let mut plain_variants: HashMap<String, (String, Vec<(String, char)>)> = HashMap::new();
    let mut declared: HashMap<&str, usize> = HashMap::new();
    for c in &program.cells {
        for s in &c.node.sections {
            if let Section::Variants(vs) = &s.node { for v in &vs.variants { *declared.entry(v.node.name.as_str()).or_default() += 1; } }
        }
    }
    for c in &program.cells {
        if !matches!(c.node.kind, CellKind::Type) { continue; }
        for s in &c.node.sections {
            let Section::Variants(vs) = &s.node else { continue };
            for v in &vs.variants {
                let VariantFields::Struct(fields) = &v.node.fields else { continue };
                if declared.get(v.node.name.as_str()) != Some(&1) || fields.is_empty() { continue; }
                let kinds: Option<Vec<(String, char)>> = fields.iter().map(|(n, t)| match &t.node {
                    TypeExpr::Simple(t) => match t.as_str() { "Int" => Some((n.clone(), 'i')), "String" => Some((n.clone(), 's')), "Bool" => Some((n.clone(), 'b')), _ => None },
                    _ => None,
                }).collect();
                if let Some(kinds) = kinds { plain_variants.insert(v.node.name.clone(), (c.node.name.clone(), kinds)); }
            }
        }
    }
    // the declared fields of the struct variants declared once
    let mut variant_tys: HashMap<String, Vec<(String, Ty)>> = HashMap::new();
    for c in &program.cells {
        for s in &c.node.sections {
            let Section::Variants(vs) = &s.node else { continue };
            for v in &vs.variants {
                let VariantFields::Struct(fields) = &v.node.fields else { continue };
                if declared.get(v.node.name.as_str()) != Some(&1) { continue; }
                variant_tys.insert(v.node.name.clone(), fields.iter().map(|(n, t)| (n.clone(), match &t.node {
                    TypeExpr::Simple(t) => match t.as_str() { "Int" => Ty::Int, "String" => Ty::Str, "Bool" => Ty::Bool, "Float" => Ty::Float, _ => Ty::Any },
                    _ => Ty::Any,
                })).collect());
            }
        }
    }
    let typer = Typer::run(&handlers, variant_tys, candidates);
    let mut g = Gen {
        handlers, face, variants, all_arities,
        consts: Vec::new(), const_ix: HashMap::new(), const_lists: Vec::new(), const_list_ix: HashMap::new(), const_texts: Vec::new(), heads: Vec::new(), shapes: Vec::new(), ics: 0, plain_variants,
        scopes: Vec::new(), lambda_base: Vec::new(),
        loop_depth: 0, lambda_loop_base: Vec::new(), callees: Vec::new(), labels: 0, entry: false, written: Default::default(), ints: HashSet::new(),
        floats: HashSet::new(), lent: HashSet::new(), lent_lets: HashSet::new(), typer: std::cell::RefCell::new(typer), cur: String::new(), typed: false,
    };
    // every handler reached, compiled once
    let mut done: HashMap<String, R<(String, Vec<String>)>> = HashMap::new();
    let mut work: Vec<(String, bool)> = candidates.iter().map(|c| (c.clone(), true)).collect();
    while let Some((name, entry)) = work.pop() {
        if done.contains_key(&name) { continue; }
        let r = match g.handlers.get(name.as_str()).copied() {
            None => Err(format!("'{}' is not a handler of this cell", name)),
            Some(_) if twice.contains(name.as_str()) => Err(format!("'{}' has several bodies", name)),
            Some(h) if h.properties.iter().any(|p| p == "hole") => Err(format!("'{}' is a hole of the skeleton", name)),
            Some(_) if !entry && g.face.contains(name.as_str()) => Err(format!("'{}' is a signal of the face: its contract is checked where the interpreter calls it", name)),
            Some(h) => g.handler(h, entry),
        };
        if let Ok((_, callees)) = &r { for c in callees { work.push((c.clone(), candidates.contains(c))); } }
        done.insert(name, r);
    }
    // an entry stands when everything it reaches stands
    fn reach(name: &str, done: &HashMap<String, R<(String, Vec<String>)>>, seen: &mut Vec<String>, path: &mut Vec<String>) -> Option<String> {
        if seen.iter().any(|s| s == name) { return None; }
        seen.push(name.to_string());
        path.push(name.to_string());
        let out = match done.get(name) {
            Some(Ok((_, callees))) => callees.iter().find_map(|c| reach(c, done, seen, path)),
            Some(Err(e)) => Some(if path.len() > 1 { format!("{} (reached by {})", e, path.join(" → ")) } else { e.clone() }),
            None => Some(format!("'{}' was not compiled", name)),
        };
        path.pop();
        out
    }
    let mut refused = Vec::new();
    let mut entries = Vec::new();
    let mut keep: Vec<String> = Vec::new();
    for c in candidates {
        let mut seen = Vec::new();
        match reach(c, &done, &mut seen, &mut Vec::new()) {
            Some(why) => refused.push((c.clone(), why)),
            None => {
                entries.push(DynEntry { handler: c.clone(), symbol: format!("soma_dyn_{}", c) });
                for s in seen { if !keep.contains(&s) { keep.push(s); } }
            }
        }
    }
    if entries.is_empty() { return DynOutcome { unit: None, refused }; }
    keep.sort();
    let mut source = String::from(RUNTIME);
    // The constants as data, read by a loop: written out one statement
    // each they made one function of a quarter of the crate's code, run
    // once and optimized for minutes.
    source.push_str("\nstatic K_TEXTS: &[&str] = &[\n");
    for c in &g.consts { source.push_str(&format!("    {:?},\n", c)); }
    source.push_str("];\nstatic L_SETS: &[bool] = &[");
    for (_, strings) in &g.const_lists { source.push_str(if *strings { "true, " } else { "false, " }); }
    source.push_str("];\n\n#[inline(never)]\nfn make_cx() -> Cx {\n    let k: Vec<V> = K_TEXTS.iter().map(|t| vs(t.to_string())).collect();\n    note_consts(&k);\n    let l: Vec<V> = vec![\n");
    for (parts, _) in &g.const_lists {
        // a list of constants of the table: their places, nothing else
        let places: Option<Vec<&str>> = parts.iter().map(|p| p.strip_prefix("k[").and_then(|r| r.strip_suffix("].clone()")).filter(|n| n.bytes().all(|b| b.is_ascii_digit()))).collect();
        match places {
            Some(ix) if !ix.is_empty() => source.push_str(&format!("        k_list(&k, &[{}]),\n", ix.join(", "))),
            _ => source.push_str(&format!("        V::L(Rc::new(vec![{}])),\n", parts.join(", "))),
        }
    }
    source.push_str("    ];\n    let sets: Vec<Option<Members>> = l.iter().zip(L_SETS.iter()).map(|(x, strings)| match x { V::L(xs) if *strings => members_of(xs), _ => None }).collect();\n    let heads: Vec<Rc<Head>> = vec![\n");
    for (ty, variant, names) in &g.heads {
        let names: Vec<String> = names.iter().map(|n| format!("{:?}", n)).collect();
        source.push_str(&format!("        head_of({:?}, {:?}, &[{}]),\n", ty, variant, names.join(", ")));
    }
    source.push_str("    ];\n    let shapes: Vec<Rc<Keys>> = vec![\n");
    for ks in &g.shapes {
        let ks: Vec<String> = ks.iter().map(|i| i.to_string()).collect();
        source.push_str(&format!("        k_shape(&k, &[{}]),\n", ks.join(", ")));
    }
    source.push_str(&format!("    ];\n    Cx {{ depth: Cell::new(0), k, l, sets, heads, shapes, ic: (0..{}).map(|_| Cell::new(0)).collect() }}\n}}\n\n", g.ics));
    for name in &keep {
        if let Some(Ok((src, _))) = done.get(name) { source.push_str(src); }
    }
    for e in &entries {
        let n = g.handlers[e.handler.as_str()].params.len();
        let args: Vec<String> = (0..n).map(|i| format!("&a[{}]", i)).collect();
        let call = if args.is_empty() { format!("h_{}(cx)", e.handler) } else { format!("h_{}(cx, {})", e.handler, args.join(", ")) };
        source.push_str(&format!(
            "#[no_mangle]\npub extern \"C\" fn {}(args: *const u8, len: usize, out: *mut *const u8, out_len: *mut usize) -> i32 {{\n    entry(args, len, out, out_len, |cx, a| {{ if a.len() != {} {{ bail(); }} {} }})\n}}\n\n",
            e.symbol, n, call));
    }
    DynOutcome { unit: Some(DynUnit { source, entries, compiled: keep }), refused }
}

/// Is `[native]` on this handler a request the dynamic mode answers?
pub fn accepts(cell: &CellDef, program: &Program, handler: &str) -> Result<(), String> {
    let out = compile_cell(cell, program, &[handler.to_string()]);
    match out.refused.into_iter().next() {
        Some((_, why)) => Err(why),
        None => Ok(()),
    }
}

/// The `[native]` handlers of a cell, split between the two modes: the
/// numeric mode takes what its vocabulary takes (and what fails there for a
/// reason this mode does not answer either — it reports it); this mode
/// takes the others. (numeric names, dynamic names)
/// Whether a `[native]` handler is about lists, maps, strings to cut or
/// handlers of the cell that are not `[native]` — and not a numeric kernel
/// with a mistake in it. A numeric kernel refused by the numeric rules
/// (`b * 10` on a Bool, two return types) keeps its diagnostic: compiled
/// over dynamic values it would run, slowly, and say nothing.
fn speaks_of_collections(cell: &CellDef, h: &OnSection, siblings: &crate::checker::native::NativeSiblings) -> bool {
    use crate::interpreter::builtins::registry::BUILTINS;
    if h.params.iter().any(|p| !matches!(&p.ty.node, TypeExpr::Simple(t) if matches!(t.as_str(), "Int" | "Float" | "Bool" | "String"))) { return true; }
    let text = format!("{:?}", h.body);
    if ["ListLiteral(", "MethodCall {", "Index {", "IndexSet {", "Record {", "Match {", "FieldAccess {", "Lambda {", "LambdaBlock {"].iter().any(|m| text.contains(m)) { return true; }
    text.split("FnCall { name: \"").skip(1).any(|part| {
        let f = part.split('"').next().unwrap_or("");
        if siblings.contains(f) { return false; }
        let handler = cell.sections.iter().any(|s| matches!(&s.node, Section::OnSignal(o) if o.signal_name == f));
        handler || BUILTINS.iter().any(|b| b.name == f && matches!(b.category, "collection" | "pipeline"))
    })
}

pub fn split_natives(cell: &CellDef, program: &Program) -> (Vec<String>, Vec<String>) {
    use crate::checker::native as nat;
    let natives: Vec<&OnSection> = cell.sections.iter().filter_map(|s| match &s.node {
        Section::OnSignal(h) if h.properties.iter().any(|p| p == "native") => Some(h),
        _ => None,
    }).collect();
    let mut numeric: Vec<&OnSection> = natives.clone();
    let mut dynamic: Vec<String> = Vec::new();
    loop {
        let siblings: nat::NativeSiblings = numeric.iter().map(|h| h.signal_name.clone()).collect();
        let kinds: HashMap<String, char> = numeric.iter()
            .filter_map(|o| nat::return_kind(&o.params, &o.body).map(|k| (o.signal_name.clone(), k))).collect();
        let moved: Vec<String> = numeric.iter()
            .filter(|h| nat::check_native_handler_with(&h.signal_name, &h.params, &h.body, &siblings, &kinds).is_err())
            .filter(|h| speaks_of_collections(cell, h, &siblings))
            .filter(|h| accepts(cell, program, &h.signal_name).is_ok())
            .map(|h| h.signal_name.clone()).collect();
        if moved.is_empty() { break; }
        numeric.retain(|h| !moved.contains(&h.signal_name));
        dynamic.extend(moved);
    }
    (numeric.iter().map(|h| h.signal_name.clone()).collect(), dynamic)
}
