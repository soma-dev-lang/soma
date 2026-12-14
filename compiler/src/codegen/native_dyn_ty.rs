//! What the values of the handlers compiled in the dynamic mode are, as far
//! as the program text says it: the types the generated code relies on to
//! keep an Int in a machine integer, to read an element of a list of Ints
//! without copying a value, to read a field of a record where it lies.
//!
//! The inference is over the closed set of handlers reached from the
//! `[native]` ones: a handler that is not an entry is only called by
//! compiled code, so its parameters are what its call sites pass and its
//! result is what its `return`s give. One type per name per handler (every
//! place a name is given a value is joined), found by iterating to a fixed
//! point.
//!
//! Nothing here decides a result. Every conclusion the generated code uses
//! is checked where it is used (`as_i` and its kin): a value that is not
//! what the inference said stops the compiled code, and the handler runs
//! again interpreted. A wrong conclusion costs time, never an answer.

use crate::ast::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, PartialEq, Debug)]
pub enum Ty {
    /// nothing yet (a name not given a value so far in the iteration)
    Bot,
    Unit,
    Int,
    Float,
    Bool,
    Str,
    List(Box<Ty>),
    /// a map built with these keys, in this order; `true`: other keys may follow
    Rec(Vec<(String, Ty)>, bool),
    /// a map of keys not known here, to values of one type
    Map(Box<Ty>),
    /// a struct variant: its name and its declared fields, in order
    Var(String, Vec<(String, Ty)>),
    /// the type, or `()`
    Opt(Box<Ty>),
    Any,
}

const DEPTH: usize = 5;

impl Ty {
    fn depth(&self) -> usize {
        match self {
            Ty::List(t) | Ty::Map(t) | Ty::Opt(t) => 1 + t.depth(),
            Ty::Rec(fs, _) | Ty::Var(_, fs) => 1 + fs.iter().map(|(_, t)| t.depth()).max().unwrap_or(0),
            _ => 0,
        }
    }

    /// 'i', 'f' or 'b': the machine type the generated code keeps it in.
    pub fn scalar(&self) -> Option<char> {
        match self { Ty::Int => Some('i'), Ty::Float => Some('f'), Ty::Bool => Some('b'), _ => None }
    }

    fn without_unit(&self) -> Ty {
        match self { Ty::Opt(t) => (**t).clone(), Ty::Unit => Ty::Bot, t => t.clone() }
    }

    pub fn join(&self, o: &Ty) -> Ty {
        let t = self.join_raw(o);
        if t.depth() > DEPTH { Ty::Any } else { t }
    }

    fn join_raw(&self, o: &Ty) -> Ty {
        if self == o { return self.clone(); }
        match (self, o) {
            (Ty::Bot, t) | (t, Ty::Bot) => t.clone(),
            (Ty::Any, _) | (_, Ty::Any) => Ty::Any,
            (Ty::Opt(a), Ty::Unit) | (Ty::Unit, Ty::Opt(a)) => Ty::Opt(a.clone()),
            (Ty::Opt(a), Ty::Opt(b)) => opt(a.join_raw(b)),
            (Ty::Opt(a), b) | (b, Ty::Opt(a)) => opt(a.join_raw(b)),
            (Ty::Unit, t) | (t, Ty::Unit) => opt(t.clone()),
            (Ty::List(a), Ty::List(b)) => Ty::List(Box::new(a.join_raw(b))),
            (Ty::Map(a), Ty::Map(b)) => Ty::Map(Box::new(a.join_raw(b))),
            (Ty::Rec(fs, _), Ty::Map(v)) | (Ty::Map(v), Ty::Rec(fs, _)) => {
                let mut t = (**v).clone();
                for (_, f) in fs { t = t.join_raw(f); }
                Ty::Map(Box::new(t))
            }
            (Ty::Rec(a, oa), Ty::Rec(b, ob)) => {
                // what both say of the first keys, in order
                let mut fs = Vec::new();
                for ((ka, ta), (kb, tb)) in a.iter().zip(b.iter()) {
                    if ka != kb { break; }
                    fs.push((ka.clone(), ta.join_raw(tb)));
                }
                let open = *oa || *ob || fs.len() != a.len() || fs.len() != b.len();
                Ty::Rec(fs, open)
            }
            (Ty::Var(na, a), Ty::Var(nb, b)) if na == nb && a.len() == b.len() =>
                Ty::Var(na.clone(), a.iter().zip(b.iter()).map(|((k, x), (_, y))| (k.clone(), x.join_raw(y))).collect()),
            _ => Ty::Any,
        }
    }
}

fn opt(t: Ty) -> Ty {
    match t { Ty::Any => Ty::Any, Ty::Bot | Ty::Unit => Ty::Unit, Ty::Opt(_) => t, t => Ty::Opt(Box::new(t)) }
}

fn declared(t: &TypeExpr) -> Option<Ty> {
    let plain = |s: &str| match s { "Int" => Some(Ty::Int), "Float" => Some(Ty::Float), "Bool" => Some(Ty::Bool), "String" => Some(Ty::Str), _ => None };
    match t {
        TypeExpr::Simple(s) => plain(s),
        TypeExpr::Generic { name, args } if name == "List" && args.len() == 1 => match &args[0].node {
            TypeExpr::Simple(e) if matches!(e.as_str(), "Int" | "String" | "Bool") => plain(e).map(|t| Ty::List(Box::new(t))),
            _ => None,
        },
        _ => None,
    }
}

pub struct Typer<'a> {
    handlers: HashMap<&'a str, &'a OnSection>,
    /// the handlers the interpreter calls: their arguments come from outside
    entries: HashSet<String>,
    /// struct variants declared once: name -> fields with their declared types
    variants: HashMap<String, Vec<(String, Ty)>>,
    env: HashMap<String, HashMap<String, Ty>>,
    ret: HashMap<String, Ty>,
    /// what the call sites pass, per handler and position
    passed: HashMap<String, Vec<Ty>>,
    reached: Vec<String>,
    changed: bool,
    cur: String,
    /// what each lambda's parameter is given, by where the lambda is written:
    /// a parameter is a name of its lambda only (`x => …` beside a `let x`
    /// of the handler says nothing about that `x`)
    lam: HashMap<usize, Ty>,
    /// the parameters of the lambdas being read, innermost last
    shadow: Vec<(String, Ty, usize)>,
    /// what each name of the handler being read holds at the statement
    /// being read (a name given a value there holds that value, whatever
    /// it held before); a name not here is what `env` says: every value
    /// it is ever given
    now: HashMap<String, Ty>,
    /// what each reading of a name found, by where the reading is written
    at: HashMap<usize, Ty>,
    /// the inference is over: a reading is what `at` kept for it
    settled: bool,
    /// false: every type is Any (the inference did not settle, or is switched off)
    pub on: bool,
}

impl<'a> Typer<'a> {
    pub fn run(handlers: &HashMap<&'a str, &'a OnSection>, variants: HashMap<String, Vec<(String, Ty)>>, candidates: &[String]) -> Typer<'a> {
        let mut t = Typer {
            handlers: handlers.clone(), entries: candidates.iter().cloned().collect(), variants,
            env: HashMap::new(), ret: HashMap::new(), passed: HashMap::new(),
            reached: candidates.to_vec(), changed: true, cur: String::new(), lam: HashMap::new(), shadow: Vec::new(), now: HashMap::new(), at: HashMap::new(), settled: false,
            on: std::env::var("SOMA_NATIVE_UNTYPED").is_err(),
        };
        if !t.on { return t; }
        let mut rounds = 0;
        while t.changed {
            t.changed = false;
            rounds += 1;
            if rounds > 60 { t.on = false; break; }
            let mut i = 0;
            while i < t.reached.len() {
                let name = t.reached[i].clone();
                i += 1;
                let Some(h) = t.handlers.get(name.as_str()).copied() else { continue };
                t.cur = name.clone();
                t.now.clear();
                t.params_of(h);
                let tail = t.body(&h.body, true);
                t.returns(tail);
            }
        }
        t.now.clear();
        t.settled = true;
        if std::env::var("SOMA_NATIVE_TYPES").is_ok() {
            let mut hs: Vec<&String> = t.env.keys().collect();
            hs.sort();
            for h in hs {
                let mut names: Vec<(&String, &Ty)> = t.env[h].iter().collect();
                names.sort_by(|a, b| a.0.cmp(b.0));
                eprintln!("[types] {} -> {:?}", h, t.ret.get(h));
                for (n, ty) in names { eprintln!("[types]     {}: {:?}", n, ty); }
            }
        }
        t
    }

    /// The type of a name of `handler` (Any when nothing is known).
    pub fn var(&self, handler: &str, name: &str) -> Ty {
        if !self.on { return Ty::Any; }
        match self.env.get(handler).and_then(|e| e.get(name)) { Some(Ty::Bot) | None => Ty::Any, Some(t) => t.clone() }
    }

    pub fn result(&self, handler: &str) -> Ty {
        if !self.on { return Ty::Any; }
        match self.ret.get(handler) { Some(Ty::Bot) | None => Ty::Any, Some(t) => t.clone() }
    }

    /// The type of an expression of `handler`, once the inference has settled.
    pub fn of(&mut self, handler: &str, e: &Expr) -> Ty {
        if !self.on { return Ty::Any; }
        self.cur = handler.to_string();
        match self.expr(e) { Ty::Bot => Ty::Any, t => t }
    }

    fn params_of(&mut self, h: &OnSection) {
        let entry = self.entries.contains(&h.signal_name);
        for (i, p) in h.params.iter().enumerate() {
            let t = match declared(&p.ty.node) {
                Some(t) => t,
                None if entry => Ty::Any,
                None => self.passed.get(&h.signal_name).and_then(|ps| ps.get(i)).cloned().unwrap_or(Ty::Bot),
            };
            self.give(&p.name, t);
        }
    }

    /// The generated code is about to write the body of this lambda: its
    /// parameter is what the inference found for it, until `leave`.
    pub fn enter(&mut self, e: &Expr) {
        let (Expr::Lambda { param, .. } | Expr::LambdaBlock { param, .. }) = e else { return };
        let key = e as *const Expr as usize;
        let t = match self.lam.get(&key) { Some(Ty::Bot) | None => Ty::Any, Some(t) => t.clone() };
        self.shadow.push((param.clone(), t, key));
    }
    pub fn leave(&mut self) { self.shadow.pop(); }

    fn give(&mut self, name: &str, t: Ty) {
        if let Some(at) = self.shadow.iter().rposition(|(n, _, _)| n == name) {
            // (a parameter written in its lambda)
            let new = self.shadow[at].1.join(&t);
            if new != self.shadow[at].1 {
                self.shadow[at].1 = new.clone();
                let key = self.shadow[at].2;
                if self.lam.get(&key) != Some(&new) { self.lam.insert(key, new); self.changed = true; }
            }
            return;
        }
        if !self.settled { self.now.insert(name.to_string(), t.clone()); }
        let env = self.env.entry(self.cur.clone()).or_default();
        let old = env.get(name).cloned().unwrap_or(Ty::Bot);
        let new = old.join(&t);
        if new == Ty::Any && old != Ty::Any && std::env::var("SOMA_NATIVE_TYPES").is_ok() {
            let (a, b): (String, String) = (format!("{:?}", old).chars().take(90).collect(), format!("{:?}", t).chars().take(90).collect());
            eprintln!("[types-lost] {}.{}: {} + {}", self.cur, name, a, b);
        }
        if new != old { env.insert(name.to_string(), new); self.changed = true; }
        // (a name given nothing yet is still a name of the handler)
        else if !env.contains_key(name) { env.insert(name.to_string(), new); }
    }

    fn local(&self, name: &str) -> Option<Ty> {
        if let Some((_, t, _)) = self.shadow.iter().rev().find(|(n, _, _)| n == name) { return Some(t.clone()); }
        if !self.settled { if let Some(t) = self.now.get(name) { return Some(t.clone()); } }
        self.env.get(&self.cur).and_then(|e| e.get(name)).cloned()
    }

    /// After one of two ways: a name holds what it holds after both.
    fn merge(&mut self, other: HashMap<String, Ty>) {
        let mine = std::mem::take(&mut self.now);
        for (n, a) in mine {
            if let Some(b) = other.get(&n) { self.now.insert(n, a.join(b)); }
        }
    }
    /// Before and after statements that run any number of times: the
    /// names they give a value to hold any of their values.
    fn forget(&mut self, names: &HashSet<String>) {
        for n in names { self.now.remove(n); }
    }

    fn returns(&mut self, t: Ty) {
        let old = self.ret.get(&self.cur).cloned().unwrap_or(Ty::Bot);
        let new = old.join(&t);
        if new != old { self.ret.insert(self.cur.clone(), new); self.changed = true; }
    }

    fn user(&self, name: &str, argc: usize) -> bool {
        self.local(name).is_none() && matches!(self.handlers.get(name), Some(h) if h.params.len() == argc)
    }

    fn call(&mut self, name: &str, args: &[&Expr]) -> Ty {
        let tys: Vec<Ty> = args.iter().map(|a| self.expr(a)).collect();
        let passed = self.passed.entry(name.to_string()).or_default();
        if passed.len() < tys.len() { passed.resize(tys.len(), Ty::Bot); }
        for (i, t) in tys.iter().enumerate() {
            let new = passed[i].join(t);
            if new != passed[i] {
                if new == Ty::Any && std::env::var("SOMA_NATIVE_TYPES").is_ok() {
                    let what: String = format!("{:?}", args[i]).chars().take(150).collect();
                    eprintln!("[types-any] {} passes to {} #{}: {:?} (was {:?}) :: {}", self.cur, name, i, t, passed[i], what);
                }
                passed[i] = new; self.changed = true;
            }
        }
        if !self.reached.iter().any(|r| r == name) { self.reached.push(name.to_string()); self.changed = true; }
        self.ret.get(name).cloned().unwrap_or(Ty::Bot)
    }

    /// The statements of a block; when `tail`, the type of the value the
    /// block leaves (a handler's last statement is its value).
    fn body(&mut self, body: &[Spanned<Statement>], tail: bool) -> Ty {
        let Some((last, init)) = body.split_last() else { return if tail { Ty::Unit } else { Ty::Bot } };
        for s in init { self.stmt(&s.node); }
        if !tail { self.stmt(&last.node); return Ty::Bot; }
        match &last.node {
            Statement::If { condition, then_body, else_body } => {
                self.expr(&condition.node);
                let before = self.now.clone();
                let a = self.body(then_body, true);
                let after = std::mem::replace(&mut self.now, before);
                let b = self.body(else_body, true);
                self.merge(after);
                a.join(&b)
            }
            Statement::ExprStmt { expr } => {
                if self.in_place(&expr.node) { Ty::Unit } else { self.expr(&expr.node) }
            }
            Statement::Return { .. } => { self.stmt(&last.node); Ty::Bot }
            _ => { self.stmt(&last.node); Ty::Unit }
        }
    }

    /// `xs.push(v)`, `m.set(k, v)`, `m.delete(k)` on a local.
    fn in_place(&mut self, e: &Expr) -> bool {
        let Expr::MethodCall { target, method, args } = e else { return false };
        let Expr::Ident(name) = &target.node else { return false };
        let ok = match method.as_str() { "push" | "delete" | "remove" => args.len() == 1, "set" | "put" => args.len() == 2, _ => false };
        let Some(old) = self.local(name) else { return false };
        if !ok || self.user(method, args.len() + 1) { return false; }
        let tys: Vec<Ty> = args.iter().map(|a| self.expr(&a.node)).collect();
        let new = match method.as_str() {
            "push" => match &old {
                Ty::List(t) => Ty::List(Box::new(t.join(&tys[0]))),
                Ty::Bot => Ty::Bot,
                _ => Ty::Any,
            },
            "set" | "put" => self.stored(&old, &args[0].node, &tys[1]),
            // the keys after the one removed move up: no place is known any more
            _ => match &old { Ty::Bot => Ty::Bot, Ty::Map(_) => old.clone(), _ => Ty::Any },
        };
        self.give(name, new);
        true
    }

    /// A container after `c[key] = value`.
    fn stored(&mut self, old: &Ty, key: &Expr, value: &Ty) -> Ty {
        if *value == Ty::Bot { return Ty::Bot; }
        match old {
            Ty::Bot => Ty::Bot,
            Ty::List(t) => Ty::List(Box::new(t.join(value))),
            Ty::Rec(fs, open) => match key {
                Expr::Literal(Literal::String(k)) if !k.contains('{') => {
                    let mut fs = fs.clone();
                    match fs.iter_mut().find(|(n, _)| n == k) {
                        Some((_, t)) => { *t = t.join(value); Ty::Rec(fs, *open) }
                        None if !*open => { fs.push((k.clone(), value.clone())); Ty::Rec(fs, false) }
                        None => Ty::Rec(fs, true),
                    }
                }
                _ => Ty::Map(Box::new(value.clone())).join(old),
            },
            Ty::Map(t) => Ty::Map(Box::new(t.join(value))),
            _ => Ty::Any,
        }
    }

    fn stmt(&mut self, s: &Statement) {
        match s {
            Statement::Let { name, value } | Statement::Assign { name, value } => {
                let t = self.expr(&value.node);
                if t == Ty::Any && std::env::var("SOMA_NATIVE_TYPES").is_ok() {
                    let what: String = format!("{:?}", value.node).chars().take(400).collect();
                    eprintln!("[types-expr] {}.{} = {}", self.cur, name, what);
                }
                self.give(name, t);
            }
            Statement::IndexSet { name, index, value } => {
                self.expr(&index.node);
                let tv = self.expr(&value.node);
                if let Some(old) = self.local(name) {
                    let new = self.stored(&old, &index.node, &tv);
                    self.give(name, new);
                }
            }
            Statement::Return { value } => {
                let t = self.expr(&value.node);
                self.returns(t);
            }
            Statement::If { condition, then_body, else_body } => {
                self.expr(&condition.node);
                let before = self.now.clone();
                self.body(then_body, false);
                let after = std::mem::replace(&mut self.now, before);
                self.body(else_body, false);
                self.merge(after);
            }
            Statement::For { var, iter, body, .. } => {
                let t = match &iter.node {
                    Expr::FnCall { name, args } if name == "range" && (2..=3).contains(&args.len()) && !self.user("range", args.len()) => {
                        for a in args { self.expr(&a.node); }
                        Ty::Int
                    }
                    Expr::FnCall { name, args } if name == "split" && args.len() == 2 && !self.user("split", 2) => {
                        for a in args { self.expr(&a.node); }
                        Ty::Str
                    }
                    e => match self.expr(e).without_unit() { Ty::List(t) => *t, Ty::Bot => Ty::Bot, _ => Ty::Any },
                };
                let mut written = HashSet::new();
                written.insert(var.clone());
                written_stmts(body, &mut written);
                self.forget(&written);
                self.give(var, t);
                self.body(body, false);
                self.forget(&written);
            }
            Statement::While { condition, body, .. } => {
                let mut written = HashSet::new();
                written_expr(&condition.node, &mut written);
                written_stmts(body, &mut written);
                self.forget(&written);
                self.expr(&condition.node);
                self.body(body, false);
                self.forget(&written);
            }
            Statement::ExprStmt { expr } => {
                if !self.in_place(&expr.node) { self.expr(&expr.node); }
            }
            _ => {}
        }
    }

    fn lambda(&mut self, e: &Expr, param_ty: Ty) -> Ty {
        let (Expr::Lambda { param, .. } | Expr::LambdaBlock { param, .. }) = e else { return Ty::Any };
        let key = e as *const Expr as usize;
        let old = self.lam.get(&key).cloned().unwrap_or(Ty::Bot);
        let t = old.join(&param_ty);
        if t != old { self.lam.insert(key, t.clone()); self.changed = true; }
        self.shadow.push((param.clone(), t, key));
        let mut written = HashSet::new();
        written_expr(e, &mut written);
        self.forget(&written);
        let r = match e {
            Expr::Lambda { body, .. } => self.expr(&body.node),
            Expr::LambdaBlock { stmts, result, .. } => {
                for s in stmts { self.stmt(&s.node); }
                self.expr(&result.node)
            }
            _ => Ty::Any,
        };
        self.shadow.pop();
        self.forget(&written);
        r
    }

    fn field(&mut self, target: &Ty, field: &str) -> Ty {
        match target {
            Ty::Bot => Ty::Bot,
            Ty::Rec(fs, open) => match fs.iter().find(|(n, _)| n == field) {
                Some((_, t)) => t.clone(),
                None if !*open && !matches!(field, "keys" | "values" | "length" | "len" | "size") => Ty::Unit,
                None => Ty::Any,
            },
            Ty::Var(_, fs) => fs.iter().find(|(n, _)| n == field).map(|(_, t)| t.clone()).unwrap_or(Ty::Any),
            Ty::List(t) => match field {
                "length" | "len" | "size" => Ty::Int,
                "first" | "last" => opt((**t).clone()),
                _ => Ty::Any,
            },
            Ty::Str if matches!(field, "length" | "len" | "size") => Ty::Int,
            _ => Ty::Any,
        }
    }

    fn arith(&mut self, op: &BinOp, a: &Ty, b: &Ty) -> Ty {
        if *a == Ty::Bot || *b == Ty::Bot { return Ty::Bot; }
        match (op, a, b) {
            (BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Mod, Ty::Int, Ty::Int) => Ty::Int,
            (BinOp::Add | BinOp::Sub | BinOp::Mul, Ty::Float, Ty::Float) | (BinOp::Add | BinOp::Sub | BinOp::Mul, Ty::Float, Ty::Int) | (BinOp::Add | BinOp::Sub | BinOp::Mul, Ty::Int, Ty::Float) => Ty::Float,
            (BinOp::Add, Ty::Str, Ty::Str) => Ty::Str,
            (BinOp::Add, Ty::List(x), Ty::List(y)) => Ty::List(Box::new(x.join(y))),
            _ => Ty::Any,
        }
    }

    fn expr(&mut self, e: &Expr) -> Ty {
        match e {
            Expr::Literal(l) => match l {
                Literal::Int(_) => Ty::Int,
                Literal::Float(_) => Ty::Float,
                Literal::Bool(_) => Ty::Bool,
                Literal::Unit => Ty::Unit,
                Literal::String(_) => Ty::Str,
                _ => Ty::Any,
            },
            Expr::Ident(name) => {
                let place = e as *const Expr as usize;
                if self.settled {
                    if let Some((_, t, _)) = self.shadow.iter().rev().find(|(n, _, _)| n == name) { return t.clone(); }
                    if let Some(t) = self.at.get(&place) { return t.clone(); }
                    return self.local(name).unwrap_or(Ty::Any);
                }
                match self.local(name) {
                    Some(t) => {
                        let old = self.at.get(&place).cloned().unwrap_or(Ty::Bot);
                        let all = old.join(&t);
                        if all != old { self.at.insert(place, all); }
                        t
                    }
                    None => Ty::Any,
                }
            }
            Expr::BinaryOp { left, op, right } => {
                let a = self.expr(&left.node);
                let b = self.expr(&right.node);
                if matches!(op, BinOp::And | BinOp::Or) { return Ty::Bool; }
                self.arith(op, &a, &b)
            }
            Expr::CmpOp { left, right, .. } => {
                self.expr(&left.node);
                self.expr(&right.node);
                Ty::Bool
            }
            Expr::Not(inner) => { self.expr(&inner.node); Ty::Bool }
            Expr::FnCall { name, args } => {
                let args: Vec<&Expr> = args.iter().map(|a| &a.node).collect();
                self.named(name, &args)
            }
            Expr::Pipe { left, right } => match &right.node {
                Expr::FnCall { name, args } => {
                    let mut all: Vec<&Expr> = vec![&left.node];
                    all.extend(args.iter().map(|a| &a.node));
                    self.named(name, &all)
                }
                other => { self.expr(&left.node); self.expr(other); Ty::Any }
            },
            Expr::ListLiteral(items) => {
                let mut t = Ty::Bot;
                for it in items { let x = self.expr(&it.node); t = t.join(&x); }
                Ty::List(Box::new(t))
            }
            Expr::FieldAccess { target, field } => {
                // (of a value or nothing: of the value — what the code
                // generated from a type relies on is checked where it runs)
                let t = self.expr(&target.node).without_unit();
                self.field(&t, field)
            }
            Expr::Index { target, index } => {
                let t = self.expr(&target.node).without_unit();
                self.expr(&index.node);
                match (&t, &index.node) {
                    (Ty::Bot, _) => Ty::Bot,
                    (Ty::List(x), _) => (**x).clone(),
                    (Ty::Str, _) => Ty::Str,
                    (Ty::Rec(..), Expr::Literal(Literal::String(k))) if !k.contains('{') => self.field(&t, k),
                    (Ty::Map(x), _) => opt((**x).clone()),
                    // a map built with constant keys, asked for a key known
                    // only when the program runs: one of its values, or nothing
                    (Ty::Rec(fs, false), _) => {
                        let mut v = Ty::Bot;
                        for (_, f) in fs { v = v.join(f); }
                        opt(v)
                    }
                    _ => Ty::Any,
                }
            }
            Expr::MethodCall { target, method, args } => {
                let rest: Vec<&Expr> = args.iter().map(|a| &a.node).collect();
                if self.user(method, rest.len() + 1) {
                    let mut all: Vec<&Expr> = vec![&target.node];
                    all.extend(rest.iter().copied());
                    return self.call(method, &all);
                }
                let lambda_first = matches!(rest.first(), Some(Expr::Lambda { .. } | Expr::LambdaBlock { .. }));
                if !lambda_first {
                    match (method.as_str(), rest.len()) {
                        ("get", 1) | ("get", 2) => {
                            let t = self.expr(&target.node);
                            let tys: Vec<Ty> = rest.iter().map(|a| self.expr(a)).collect();
                            return match (&t, tys.get(1)) {
                                (Ty::Bot, _) => Ty::Bot,
                                (Ty::Map(x), None) => opt((**x).clone()),
                                (Ty::Map(x), Some(d)) => x.join(d),
                                _ => Ty::Any,
                            };
                        }
                        ("has", 1) => { self.expr(&target.node); self.expr(rest[0]); return Ty::Bool; }
                        _ => {}
                    }
                }
                let mut all: Vec<&Expr> = vec![&target.node];
                all.extend(rest.iter().copied());
                self.builtin(method, &all)
            }
            Expr::IfExpr { condition, then_body, then_result, else_body, else_result } => {
                self.expr(&condition.node);
                let before = self.now.clone();
                self.body(then_body, false);
                let a = self.expr(&then_result.node);
                let after = std::mem::replace(&mut self.now, before);
                self.body(else_body, false);
                let b = self.expr(&else_result.node);
                self.merge(after);
                a.join(&b)
            }
            Expr::Match { subject, arms } => {
                let s = self.expr(&subject.node);
                let mut out = Ty::Bot;
                let before = self.now.clone();
                let mut after = before.clone();
                for arm in arms {
                    self.now = before.clone();
                    match &arm.pattern {
                        MatchPattern::Variable(name) => self.give(name, s.clone()),
                        MatchPattern::Literal(_) | MatchPattern::Wildcard | MatchPattern::Range { .. } => {}
                        // (a pattern that names parts of the value: nothing is said of those names)
                        _ => self.now.clear(),
                    }
                    if let Some(g) = &arm.guard { self.expr(&g.node); }
                    self.body(&arm.body, false);
                    let t = self.expr(&arm.result.node);
                    out = out.join(&t);
                    let done = std::mem::replace(&mut self.now, std::mem::take(&mut after));
                    self.merge(done);
                    after = std::mem::take(&mut self.now);
                }
                self.now = after;
                out
            }
            Expr::Record { type_name, fields } => {
                let tys: Vec<(String, Ty)> = fields.iter().map(|(k, v)| (k.clone(), self.expr(&v.node))).collect();
                match self.variants.get(type_name) {
                    // its fields as declared, when the record gives each of them once
                    Some(decl) if decl.len() == tys.len() && decl.iter().all(|(n, _)| tys.iter().filter(|(k, _)| k == n).count() == 1) =>
                        Ty::Var(type_name.clone(), decl.clone()),
                    _ => Ty::Any,
                }
            }
            Expr::Lambda { .. } | Expr::LambdaBlock { .. } => { self.lambda(e, Ty::Any); Ty::Any }
            Expr::Try(inner) | Expr::TryPropagate(inner) => { self.expr(&inner.node); Ty::Any }
        }
    }

    /// `name(args)`: `??`, a handler of the cell, or a builtin.
    fn named(&mut self, name: &str, args: &[&Expr]) -> Ty {
        if name == "_coalesce" && args.len() == 2 {
            let a = self.expr(args[0]);
            let b = self.expr(args[1]);
            if a == Ty::Bot || b == Ty::Bot { return Ty::Bot; }
            return a.without_unit().join(&b);
        }
        if self.user(name, args.len()) { return self.call(name, args); }
        if self.local(name).is_some() || self.handlers.contains_key(name) {
            for a in args { self.expr(a); }
            return Ty::Any;
        }
        self.builtin(name, args)
    }

    fn builtin(&mut self, name: &str, args: &[&Expr]) -> Ty {
        let n = args.len();
        if n >= 2 && matches!(args[1], Expr::Lambda { .. } | Expr::LambdaBlock { .. }) {
            let list = self.expr(args[0]).without_unit();
            for a in &args[2..] { self.expr(a); }
            let elem = match &list { Ty::List(t) => (**t).clone(), Ty::Bot => Ty::Bot, _ => Ty::Any };
            let body = self.lambda(args[1], elem.clone());
            if list == Ty::Bot { return Ty::Bot; }
            let listed = matches!(list, Ty::List(_));
            return match name {
                "map" if listed => Ty::List(Box::new(body)),
                "filter" | "sort_by" if listed => list,
                "find" if listed => opt(elem),
                "any" | "all" => Ty::Bool,
                "count" => Ty::Int,
                _ => Ty::Any,
            };
        }
        let mut tys: Vec<Ty> = args.iter().map(|a| self.expr(a)).collect();
        if n > 0 && name != "map" && name != "to_string" { tys[0] = tys[0].without_unit(); }
        if tys.iter().any(|t| *t == Ty::Bot) { return Ty::Bot; }
        match (name, n) {
            ("len", 1) | ("ord", 1) => Ty::Int,
            ("nth", 2) => match &tys[0] { Ty::List(t) => opt((**t).clone()), _ => Ty::Any },
            ("index_of", 2) if matches!(tys[0], Ty::Str | Ty::List(_)) => Ty::Int,
            ("substring", 2) | ("substring", 3) if tys[0] == Ty::Str => Ty::Str,
            ("trim", 2) if tys[0] == Ty::Str && tys[1] == Ty::Str => Ty::Str,
            ("concat", 2) if tys[0] == Ty::Str && tys[1] == Ty::Str => Ty::Str,
            ("sort", 1) | ("unique", 1) if matches!(tys[0], Ty::List(_)) => tys[0].clone(),
            ("keys", 1) if matches!(tys[0], Ty::Rec(..) | Ty::Map(_)) => Ty::List(Box::new(Ty::Str)),
            ("values", 1) => match &tys[0] { Ty::Map(t) => Ty::List(t.clone()), _ => Ty::Any },
            ("to_json", 1) => Ty::Str,
            ("fields", 1) if tys[0] == Ty::Str => Ty::List(Box::new(Ty::Str)),
            ("abs", 1) if tys[0] == Ty::Int => Ty::Int,
            ("to_float", 1) if matches!(tys[0], Ty::Int | Ty::Float) => Ty::Float,
            ("to_int", 1) if matches!(tys[0], Ty::Int | Ty::Float) => Ty::Int,
            ("to_string", 1) | ("join", 2) | ("lowercase", 1) | ("uppercase", 1) | ("replace", 3) | ("chr", 1) | ("regex_replace", 3) => Ty::Str,
            ("trim", 1) if tys[0] == Ty::Str => Ty::Str,
            ("contains", 2) | ("starts_with", 2) | ("ends_with", 2) => Ty::Bool,
            ("split", 2) if tys[0] == Ty::Str && tys[1] == Ty::Str => Ty::List(Box::new(Ty::Str)),
            ("range", 2) | ("range", 3) => Ty::List(Box::new(Ty::Int)),
            ("sum", 1) => match &tys[0] { Ty::List(t) if matches!(**t, Ty::Int | Ty::Float) => (**t).clone(), _ => Ty::Any },
            ("slice", 2) | ("slice", 3) => match &tys[0] { Ty::Str => Ty::Str, Ty::List(_) => tys[0].clone(), _ => Ty::Any },
            ("reverse", 1) => match &tys[0] { Ty::List(_) | Ty::Str => tys[0].clone(), _ => Ty::Any },
            ("concat", 2) => match (&tys[0], &tys[1]) { (Ty::List(a), Ty::List(b)) => Ty::List(Box::new(a.join(b))), _ => Ty::Any },
            ("min", 2) | ("max", 2) => match (&tys[0], &tys[1]) { (Ty::Int, Ty::Int) => Ty::Int, (Ty::Float, Ty::Float) => Ty::Float, _ => Ty::Any },
            ("push", k) if k >= 2 => match &tys[0] {
                Ty::List(t) => { let mut t = (**t).clone(); for x in &tys[1..] { t = t.join(x); } Ty::List(Box::new(t)) }
                _ => Ty::Any,
            },
            // (an empty map is filled later: its keys are not known here)
            ("map", 0) => Ty::Map(Box::new(Ty::Bot)),
            ("map", k) if k % 2 == 0 => {
                let mut fs: Vec<(String, Ty)> = Vec::new();
                for i in (0..k).step_by(2) {
                    match args[i] {
                        Expr::Literal(Literal::String(key)) if !key.contains('{') && !fs.iter().any(|(n, _)| n == key) => fs.push((key.clone(), tys[i + 1].clone())),
                        _ => {
                            let mut t = Ty::Bot;
                            for j in (1..k).step_by(2) { t = t.join(&tys[j]); }
                            return Ty::Map(Box::new(t));
                        }
                    }
                }
                Ty::Rec(fs, false)
            }
            ("with", k) if k % 2 == 1 && k >= 3 => {
                let mut t = tys[0].clone();
                for i in (1..k).step_by(2) { t = self.stored(&t, args[i], &tys[i + 1]); }
                t
            }
            _ => Ty::Any,
        }
    }
}


/// The names the statements give a value to (a superset: any name a
/// method is called on counts, `xs.push(v)` writes `xs`).
fn written_stmts(body: &[Spanned<Statement>], out: &mut HashSet<String>) {
    for s in body {
        match &s.node {
            Statement::Let { name, value } | Statement::Assign { name, value } => { out.insert(name.clone()); written_expr(&value.node, out); }
            Statement::IndexSet { name, index, value } => { out.insert(name.clone()); written_expr(&index.node, out); written_expr(&value.node, out); }
            Statement::Return { value } => written_expr(&value.node, out),
            Statement::If { condition, then_body, else_body } => { written_expr(&condition.node, out); written_stmts(then_body, out); written_stmts(else_body, out); }
            Statement::For { var, iter, body, .. } => { out.insert(var.clone()); written_expr(&iter.node, out); written_stmts(body, out); }
            Statement::While { condition, body, .. } => { written_expr(&condition.node, out); written_stmts(body, out); }
            Statement::ExprStmt { expr } => written_expr(&expr.node, out),
            _ => {}
        }
    }
}

fn written_expr(e: &Expr, out: &mut HashSet<String>) {
    match e {
        Expr::Literal(_) | Expr::Ident(_) => {}
        Expr::BinaryOp { left, right, .. } | Expr::CmpOp { left, right, .. } | Expr::Pipe { left, right } => { written_expr(&left.node, out); written_expr(&right.node, out); }
        Expr::Not(inner) | Expr::Try(inner) | Expr::TryPropagate(inner) => written_expr(&inner.node, out),
        Expr::FnCall { args, .. } => for a in args { written_expr(&a.node, out); },
        Expr::ListLiteral(items) => for a in items { written_expr(&a.node, out); },
        Expr::FieldAccess { target, .. } => written_expr(&target.node, out),
        Expr::Index { target, index } => { written_expr(&target.node, out); written_expr(&index.node, out); }
        Expr::MethodCall { target, args, .. } => {
            if let Expr::Ident(n) = &target.node { out.insert(n.clone()); }
            written_expr(&target.node, out);
            for a in args { written_expr(&a.node, out); }
        }
        Expr::IfExpr { condition, then_body, then_result, else_body, else_result } => {
            written_expr(&condition.node, out);
            written_stmts(then_body, out);
            written_expr(&then_result.node, out);
            written_stmts(else_body, out);
            written_expr(&else_result.node, out);
        }
        Expr::Match { subject, arms } => {
            written_expr(&subject.node, out);
            for arm in arms {
                if let MatchPattern::Variable(n) = &arm.pattern { out.insert(n.clone()); }
                if let Some(g) = &arm.guard { written_expr(&g.node, out); }
                written_stmts(&arm.body, out);
                written_expr(&arm.result.node, out);
            }
        }
        Expr::Record { fields, .. } => for (_, v) in fields { written_expr(&v.node, out); },
        Expr::Lambda { body, .. } => written_expr(&body.node, out),
        Expr::LambdaBlock { stmts, result, .. } => { written_stmts(stmts, out); written_expr(&result.node, out); }
    }
}
