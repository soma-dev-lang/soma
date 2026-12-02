//! RFC 0012 — `soma prove`: what the law says always holds, proven for
//! every sequence of calls, by Dafny.
//!
//! The division of the work is the point. The STATEMENT is not the agent's:
//! Soma derives it from the locked law and the skeleton — one obligation
//! per signal that writes and per rule with an `always`: "called where its
//! guards hold, on a state where the rule holds, the signal leaves a state
//! where it holds". The PROOF is Dafny's, with the hints an agent adds in
//! `proofs/`. A signal this translation does not read is named with the
//! reason, never passed over: it is not proven.

use super::*;
use crate::ast::{self, CmpOp, Expr, GuardCond, GuardOperand, Literal, Section, Statement, TypeExpr};
use crate::checker::law;
use std::collections::{BTreeMap, BTreeSet};

type R<T> = Result<T, String>;

struct Slot { field: String, key: String, value: String }

struct World<'a> {
    program: &'a ast::Program,
    /// cell -> slot -> its Dafny field
    slots: BTreeMap<String, BTreeMap<String, Slot>>,
    /// cell -> (status field, initial state, edges)
    machines: BTreeMap<String, (String, String, Vec<(String, String)>)>,
    /// `Cell.signal` of the signals that only read: a Dafny function
    queries: BTreeSet<String>,
    /// record types: name -> fields
    records: BTreeMap<String, Vec<(String, String)>>,
    /// the fields the expression being written reads
    touched: std::cell::RefCell<BTreeSet<String>>,
    /// Dafny function -> the fields it takes, in order. A function takes
    /// what it reads as arguments instead of reading the heap: a signal
    /// that leaves a field alone then leaves alone, syntactically, every
    /// state that reads only that field — no frame to prove.
    takes: BTreeMap<String, Vec<String>>,
    /// field -> its Dafny type
    field_ty: BTreeMap<String, String>,
    /// state function of the law -> the Dafny type of its key
    state_key: BTreeMap<String, String>,
    /// State the frame facts after each write (see `write`).
    frame: bool,
    writes: std::cell::Cell<usize>,
    /// `Cell.signal` translated as a method, which another signal may call
    methods: BTreeMap<String, Meth>,
    /// `Cell.signal` whose frame lets it change nothing -> the Dafny type it
    /// returns. Called from a body that is translated, one that is not
    /// itself translated is given EVERY value of its type.
    quiet: BTreeMap<String, Option<String>>,
    /// local name -> it holds the value of a `try { call }` (and the call returns one)
    tries: std::cell::RefCell<BTreeMap<String, bool>>,
    /// the methods the body being translated calls
    calls: std::cell::RefCell<BTreeSet<String>>,
    /// the quiet signals the body being translated gives every value
    any: std::cell::RefCell<BTreeSet<String>>,
}

struct Meth { name: String, arity: usize, ret: Option<String>, pre: Option<String> }

fn ident(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '_' }).collect();
    // a name Dafny keeps for itself
    if ["var", "method", "function", "class", "this", "old", "result", "refused", "in", "map", "set", "seq", "string", "int", "bool", "module", "type", "returns", "ensures", "requires", "reads", "modifies", "assert", "then", "match", "case", "new", "print", "label", "ghost", "lemma", "predicate", "datatype", "forall", "exists", "null", "true", "false", "array", "char", "real", "nat", "object", "iterator", "yield", "trait", "import", "export", "const", "static", "opaque", "break", "continue", "while", "for", "to", "by", "calc", "reveal", "expect", "assume", "modify", "decreases", "invariant", "fresh", "allocated", "unchanged", "least", "greatest", "twostate", "nameonly", "newtype", "refines", "provides", "reveals", "extends", "witness", "inductive", "copredicate", "colemma", "codatatype", "multiset", "imap", "iset", "ORDINAL", "abstract", "at", "begin", "end", "else", "if", "is", "as", "return", "function_", "include", "tuple"].contains(&t.as_str()) {
        format!("{}_", t)
    } else { t }
}

fn dafny_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
}

impl World<'_> {
    fn ty(&self, t: &TypeExpr) -> R<String> {
        match t {
            TypeExpr::Simple(n) => match n.as_str() {
                "Int" => Ok("int".to_string()),
                "String" => Ok("string".to_string()),
                "Bool" => Ok("bool".to_string()),
                n if self.records.contains_key(n) => Ok(ident(n)),
                n => {
                    // a nominal type the loader did not erase
                    let base = self.program.cells.iter().find(|c| c.node.name == n).and_then(|c| c.node.nominal.clone());
                    match base.as_deref() {
                        Some("Int") => Ok("int".to_string()),
                        Some("String") => Ok("string".to_string()),
                        _ => Err(format!("the type `{}`", n)),
                    }
                }
            },
            TypeExpr::Generic { name, args } if name == "Map" && args.len() == 2 => Ok(format!("map<{}, {}>", self.ty(&args[0].node)?, self.ty(&args[1].node)?)),
            other => Err(format!("the type `{}`", super::describe::format_type(other))),
        }
    }

    /// `slot.get(k)` of this cell, as (field, key): the two halves of a lookup.
    fn lookup(&self, e: &Expr, cell: &str) -> R<Option<(String, String)>> {
        let Expr::MethodCall { target, method, args } = e else { return Ok(None) };
        let Expr::Ident(slot) = &target.node else { return Ok(None) };
        if method != "get" || args.len() != 1 { return Ok(None); }
        let Some(s) = self.slots.get(cell).and_then(|m| m.get(slot)) else { return Ok(None) };
        self.touched.borrow_mut().insert(s.field.clone());
        Ok(Some((s.field.clone(), self.expr(&args[0].node, cell)?)))
    }

    fn status(&self, cell: &str, key: &str) -> R<String> {
        let (field, initial, _) = self.machines.get(cell).ok_or_else(|| format!("`get_status` in `{}`, which has no state machine", cell))?;
        self.touched.borrow_mut().insert(field.clone());
        Ok(format!("(if {k} in {f} then {f}[{k}] else {i})", k = key, f = field, i = dafny_string(initial)))
    }

    /// What `get_status(key)` READS. A machine nothing has moved is in its
    /// initial state — `status`, which `transition` goes by — but from
    /// edition 2027 on `get_status` gives `()` for it, which equals no state:
    /// the model reads `"()"`, a name no state can have.
    fn read_status(&self, cell: &str, key: &str) -> R<String> {
        if !crate::interpreter::EDITION_2027.load(std::sync::atomic::Ordering::Relaxed) { return self.status(cell, key); }
        let (field, _, _) = self.machines.get(cell).ok_or_else(|| format!("`get_status` in `{}`, which has no state machine", cell))?;
        self.touched.borrow_mut().insert(field.clone());
        Ok(format!("(if {k} in {f} then {f}[{k}] else \"()\")", k = key, f = field))
    }

    fn call(&self, cell: &str, name: &str, args: &[ast::Spanned<Expr>], from: &str) -> R<String> {
        let who = format!("{}.{}", cell, name);
        if !self.queries.contains(&who) {
            // `max(…)` in a body is not a signal of the cell: say what it is
            let is_signal = self.program.cells.iter().any(|c| c.node.name == cell && c.node.sections.iter().any(|x| match &x.node {
                Section::Face(face) => face.declarations.iter().any(|d| matches!(&d.node, ast::FaceDecl::Signal(decl) if decl.name == name)),
                Section::OnSignal(on) => on.signal_name == name,
                _ => false,
            }));
            return Err(if self.methods.contains_key(&who) { format!("a call of `{}`, which writes, inside an expression (read: `let x = {n}(…)`, `let x = try {{ {n}(…) }}`, `return {n}(…)`, `{n}(…)` alone)", who, n = name) }
                else if is_signal { format!("a call of `{}`, which is itself not translated", who) } else { format!("a call of `{}`, which this translation does not model", name) });
        }
        let f = format!("q_{}_{}", ident(cell), ident(name));
        Ok(self.apply(&f, args.iter().map(|x| self.expr(&x.node, from)).collect::<R<Vec<_>>>()?))
    }

    /// A call of a function of the model: the fields it takes, then its arguments.
    fn apply(&self, f: &str, args: Vec<String>) -> String {
        let fields = self.takes.get(f).cloned().unwrap_or_default();
        for x in &fields { self.touched.borrow_mut().insert(x.clone()); }
        format!("{}({})", f, fields.into_iter().chain(args).collect::<Vec<_>>().join(", "))
    }

    /// The fields as parameters of a function: `Shop_taken: map<string, int>, `
    fn params_of(&self, fields: &[String]) -> Vec<String> {
        fields.iter().map(|f| format!("{}: {}", f, self.field_ty[f])).collect()
    }

    fn expr(&self, e: &Expr, cell: &str) -> R<String> {
        Ok(match e {
            Expr::Literal(Literal::Int(n)) => if *n < 0 { format!("({})", n) } else { n.to_string() },
            Expr::Literal(Literal::Bool(b)) => b.to_string(),
            Expr::Literal(Literal::String(s)) => dafny_string(s),
            Expr::Literal(other) => return Err(format!("the literal `{:?}`", other)),
            Expr::Ident(n) => {
                if self.tries.borrow().contains_key(n) { return Err(format!("`{}`, the result of a `try`, read otherwise than by `.error == ()`, `.error != ()` or `.value`", n)); }
                if self.slots.get(cell).is_some_and(|m| m.contains_key(n)) { return Err(format!("the slot `{}` read whole", n)); }
                ident(n)
            }
            Expr::FnCall { name, args } if name == "_coalesce" && args.len() == 2 => {
                let Some((f, k)) = self.lookup(&args[0].node, cell)? else { return Err("`??` on something else than `slot.get(key)`".to_string()) };
                format!("(if {k} in {f} then {f}[{k}] else {d})", k = k, f = f, d = self.expr(&args[1].node, cell)?)
            }
            Expr::FnCall { name, args } if name == "get_status" && args.len() == 1 => self.read_status(cell, &self.expr(&args[0].node, cell)?)?,
            Expr::FnCall { name, args } => self.call(cell, name, args, cell)?,
            Expr::MethodCall { target, method, args } => {
                if let Expr::Ident(other) = &target.node {
                    if self.program.cells.iter().any(|c| &c.node.name == other) { return self.call(other, method, args, cell); }
                }
                if self.lookup(e, cell)?.is_some() { return Err("`slot.get(key)` with no `?? default`: what a missing key gives is not said".to_string()); }
                return Err(format!("the method `.{}()`", method));
            }
            Expr::CmpOp { left, op, right } => {
                // `slot.get(k) == ()`: the key is absent
                for (a, b) in [(left, right), (right, left)] {
                    if matches!(b.node, Expr::Literal(Literal::Unit)) {
                        // `r.error != ()` on the result of a `try`: the call was refused
                        if let Expr::FieldAccess { target, field } = &a.node {
                            if let Expr::Ident(x) = &target.node {
                                if field == "error" && self.tries.borrow().contains_key(x) {
                                    return match op { CmpOp::Eq => Ok(format!("!{}_refused", ident(x))), CmpOp::Ne => Ok(format!("{}_refused", ident(x))), _ => Err("an order on `()`".to_string()) };
                                }
                            }
                        }
                        if let Some((f, k)) = self.lookup(&a.node, cell)? {
                            return match op { CmpOp::Eq => Ok(format!("({} !in {})", k, f)), CmpOp::Ne => Ok(format!("({} in {})", k, f)), _ => Err("an order on `()`".to_string()) };
                        }
                    }
                }
                let o = match op { CmpOp::Lt => "<", CmpOp::Gt => ">", CmpOp::Le => "<=", CmpOp::Ge => ">=", CmpOp::Eq => "==", CmpOp::Ne => "!=" };
                format!("({} {} {})", self.expr(&left.node, cell)?, o, self.expr(&right.node, cell)?)
            }
            Expr::BinaryOp { left, op, right } => {
                let o = match op {
                    ast::BinOp::Add => "+", ast::BinOp::Sub => "-", ast::BinOp::Mul => "*", ast::BinOp::And => "&&", ast::BinOp::Or => "||",
                    ast::BinOp::Div | ast::BinOp::Mod => return Err("a division (what it gives on zero and on negatives is not modelled)".to_string()),
                };
                format!("({} {} {})", self.expr(&left.node, cell)?, o, self.expr(&right.node, cell)?)
            }
            Expr::Not(a) => format!("!({})", self.expr(&a.node, cell)?),
            Expr::Try(inner) => return Err(match &inner.node {
                Expr::FnCall { name, .. } if self.methods.contains_key(&format!("{}.{}", cell, name)) => format!("a `try` around a call of `{}.{}`, elsewhere than `let x = try {{ {}(…) }}`", cell, name, name),
                Expr::FnCall { name, .. } => format!("a `try` around a call of `{}`, which is itself not translated", name),
                _ => "a `try` around something else than a call of a signal".to_string(),
            }),
            Expr::Record { type_name, fields } => {
                if !self.records.contains_key(type_name) { return Err(format!("the record `{}`", type_name)); }
                let f = fields.iter().map(|(n, v)| Ok(format!("{} := {}", ident(n), self.expr(&v.node, cell)?))).collect::<R<Vec<_>>>()?;
                format!("{}.{}({})", ident(type_name), ident(type_name), f.join(", "))
            }
            Expr::FieldAccess { target, field } if matches!(&target.node, Expr::Ident(x) if self.tries.borrow().contains_key(x)) => {
                let Expr::Ident(x) = &target.node else { unreachable!() };
                match (field.as_str(), self.tries.borrow()[x]) {
                    ("value", true) => format!("{}_value", ident(x)),
                    ("value", false) => return Err(format!("`{}.value`, of a call whose skeleton gives no simple type", x)),
                    _ => return Err(format!("`{}.{}` on the result of a `try`", x, field)),
                }
            }
            Expr::FieldAccess { target, field } => format!("({}).{}", self.expr(&target.node, cell)?, ident(field)),
            Expr::IfExpr { condition, then_body, then_result, else_body, else_result } if then_body.is_empty() && else_body.is_empty() =>
                format!("(if {} then {} else {})", self.expr(&condition.node, cell)?, self.expr(&then_result.node, cell)?, self.expr(&else_result.node, cell)?),
            other => {
                let d = format!("{:?}", other);
                return Err(format!("the expression `{}…`", d.chars().take(40).collect::<String>()));
            }
        })
    }

    fn constraint(&self, c: &ast::Constraint, cell: &str) -> R<String> {
        Ok(match c {
            ast::Constraint::Comparison { left, op, right } => self.expr(&Expr::CmpOp { left: Box::new(left.clone()), op: op.clone(), right: Box::new(right.clone()) }, cell)?,
            ast::Constraint::And(a, b) => format!("({} && {})", self.constraint(&a.node, cell)?, self.constraint(&b.node, cell)?),
            ast::Constraint::Or(a, b) => format!("({} || {})", self.constraint(&a.node, cell)?, self.constraint(&b.node, cell)?),
            ast::Constraint::Not(a) => format!("!({})", self.constraint(&a.node, cell)?),
            ast::Constraint::Predicate { name, .. } => return Err(format!("the predicate `{}`", name)),
            #[allow(unreachable_patterns)]
            _ => return Err("a constraint of this form".to_string()),
        })
    }

    fn guard(&self, c: &GuardCond) -> R<String> {
        let operand = |o: &GuardOperand| -> R<String> { self.operand(o) };
        Ok(match c {
            GuardCond::Not(a) => format!("!({})", self.guard(a)?),
            GuardCond::And(a, b) => format!("({} && {})", self.guard(a)?, self.guard(b)?),
            GuardCond::Or(a, b) => format!("({} || {})", self.guard(a)?, self.guard(b)?),
            GuardCond::Holds(o) => operand(o)?,
            GuardCond::Cmp(l, op, r) => format!("({} {} {})", operand(l)?, op, operand(r)?),
        })
    }

    fn operand(&self, o: &GuardOperand) -> R<String> {
        Ok(match o {
            GuardOperand::Param(p) => ident(p),
            GuardOperand::Int(n) => if *n < 0 { format!("({})", n) } else { n.to_string() },
            GuardOperand::Str(s) => dafny_string(s),
            GuardOperand::Sum(ts) => format!("({})", ts.iter().enumerate().map(|(i, (minus, t))| Ok(format!("{}{}", if i == 0 { if *minus { "-" } else { "" } } else if *minus { " - " } else { " + " }, self.operand(t)?))).collect::<R<Vec<_>>>()?.concat()),
            GuardOperand::State { name, arg, .. } => {
                if name.contains(' ') { return Err(format!("the state `{}`, read through a slot", name)); }
                let f = format!("st_{}", ident(name));
                if !self.takes.contains_key(&f) { return Err(format!("its guard reads the state `{}`, which could not be written", name)); }
                self.apply(&f, vec![self.operand(arg)?])
            }
        })
    }

    /// The statements of a body. `back` is what a refusal does: the state
    /// goes back to what it was, and the signal returns.
    /// `field[key] := value`. With `frame`, what the write leaves alone is
    /// then stated, state of the law by state of the law: for every other
    /// key, the state reads what it read before. These are `assert`s — Dafny
    /// proves each one, nothing is assumed — and they are what the solver
    /// lacks to carry a rule over a write (it does not instantiate the rule
    /// of before on the states of after by itself).
    fn write(&self, field: &str, key: &str, value: &str, pad: &str, out: &mut String) {
        if !self.frame { out.push_str(&format!("{}{f} := {f}[{} := {}];
", pad, key, value, f = field)); return; }
        let n = self.writes.get();
        self.writes.set(n + 1);
        out.push_str(&format!("{}ghost var prev_{} := {};
", pad, n, field));
        out.push_str(&format!("{}ghost var key_{} := {};
", pad, n, key));
        out.push_str(&format!("{}{f} := {f}[{} := {}];
", pad, key, value, f = field));
        let map_of = self.field_ty.get(field).cloned().unwrap_or_default();
        for (st, key_ty) in &self.state_key {
            let Some(fields) = self.takes.get(st) else { continue };
            if !fields.iter().any(|f| f == field) || !map_of.starts_with(&format!("map<{},", key_ty)) { continue; }
            let before: Vec<String> = fields.iter().map(|f| if f == field { format!("prev_{}", n) } else { f.clone() }).collect();
            // what the state read at the key written, before the write: named, so that the
            // solver has the term the rule of before speaks of (a definition, no claim)
            out.push_str(&format!("{}ghost var was_{}_{} := {}({}, key_{});\n", pad, n, st, st, before.join(", "), n));
            out.push_str(&format!("{}assert forall x_{n}: {} :: x_{n} != key_{n} ==> {}({}, x_{n}) == {}({}, x_{n});  // frame: the write leaves the other keys alone
",
                pad, key_ty, st, fields.join(", "), st, before.join(", "), n = n));
        }
    }

    fn fresh(&self) -> usize { let n = self.writes.get(); self.writes.set(n + 1); n }

    /// `e` with each call of a quiet signal that is not translated replaced
    /// by a value of which nothing is known (`var any: T := *`): what is
    /// proved is proved for every value the signal may give. It changes
    /// nothing (its frame), so the place of the call does not matter; its
    /// arguments are still read, and must be translated.
    fn lifted(&self, e: &ast::Spanned<Expr>, cell: &str, pad: &str, out: &mut String) -> R<ast::Spanned<Expr>> {
        let mut e = e.clone();
        self.lift(&mut e, cell, pad, out)?;
        Ok(e)
    }

    fn lift(&self, e: &mut ast::Spanned<Expr>, cell: &str, pad: &str, out: &mut String) -> R<()> {
        match &mut e.node {
            Expr::FnCall { name, args } => {
                for a in args.iter_mut() { self.lift(a, cell, pad, out)?; }
                let who = format!("{}.{}", cell, name);
                if self.queries.contains(&who) || self.methods.contains_key(&who) { return Ok(()); }
                let Some(t) = self.quiet.get(&who) else { return Ok(()) };
                let Some(t) = t else { return Err(format!("the value of a call of `{}`, whose skeleton gives no simple type", who)) };
                for a in args.iter() { self.expr(&a.node, cell)?; }
                let n = self.fresh();
                out.push_str(&format!("{}var any_{}: {} := *;  // {}: not translated, its frame lets it change nothing — every value\n", pad, n, t, who));
                self.any.borrow_mut().insert(who);
                e.node = Expr::Ident(format!("any_{}", n));
            }
            Expr::BinaryOp { left, op, right } if !matches!(op, ast::BinOp::And | ast::BinOp::Or) => { self.lift(left, cell, pad, out)?; self.lift(right, cell, pad, out)?; }
            Expr::CmpOp { left, right, .. } => { self.lift(left, cell, pad, out)?; self.lift(right, cell, pad, out)?; }
            Expr::Not(a) => self.lift(a, cell, pad, out)?,
            Expr::FieldAccess { target, .. } => self.lift(target, cell, pad, out)?,
            _ => {}
        }
        Ok(())
    }

    /// The method a whole expression calls: `f(…)` with `f` a signal that is translated and writes.
    fn method_of<'e>(&self, e: &'e Expr, cell: &str) -> Option<(String, &'e [ast::Spanned<Expr>])> {
        let Expr::FnCall { name, args } = e else { return None };
        let who = format!("{}.{}", cell, name);
        self.methods.contains_key(&who).then_some((who, args.as_slice()))
    }

    /// A call of a signal that writes. Its arguments are read first. Called
    /// where its derived guards or its contract do not hold, it is refused
    /// and writes nothing; it may refuse inside too, and then it has put
    /// back what it wrote (its `ensures refused ==> …`, proved). Outside a
    /// `try` a refusal stops the caller, which puts back what IT wrote;
    /// under `let x = try { … }` the caller goes on and reads `x.error`.
    /// Of what the call did when it was not refused, the caller knows what
    /// the callee's obligations say — the rules hold — and nothing else;
    /// and it must itself prove that the rules hold where it calls.
    fn invoke(&self, who: &str, args: &[ast::Spanned<Expr>], cell: &str, back: &str, pad: &str, tried: Option<&str>, out: &mut String) -> R<Option<String>> {
        let m = &self.methods[who];
        if args.len() != m.arity { return Err(format!("a call of `{}` with {} argument(s)", who, args.len())); }
        let n = self.fresh();
        let mut names = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let a = self.lifted(a, cell, pad, out)?;
            out.push_str(&format!("{}var arg_{}_{} := {};\n", pad, n, i, self.expr(&a.node, cell)?));
            names.push(format!("arg_{}_{}", n, i));
        }
        self.calls.borrow_mut().insert(who.to_string());
        let pre = m.pre.as_ref().map(|p| self.apply(p, names.clone()));
        match tried {
            None => {
                if let Some(p) = pre { out.push_str(&format!("{}if !{} {{ {} return; }}  // {} is refused where its guards and its contract do not hold: the caller stops, nothing is written\n", pad, p, back, who)); }
                out.push_str(&format!("{}var refused_{}: bool;\n", pad, n));
                if let Some(t) = &m.ret { out.push_str(&format!("{}var call_{}: {};\n{}call_{}, refused_{} := {}({});\n", pad, n, t, pad, n, n, m.name, names.join(", "))); }
                else { out.push_str(&format!("{}refused_{} := {}({});\n", pad, n, m.name, names.join(", "))); }
                out.push_str(&format!("{}if refused_{} {{ {} return; }}  // refused inside: the caller stops too\n", pad, n, back));
                Ok(m.ret.as_ref().map(|_| format!("call_{}", n)))
            }
            Some(x) => {
                let x = ident(x);
                out.push_str(&format!("{}var {}_refused: bool := false;\n", pad, x));
                let call = match &m.ret {
                    Some(t) => { out.push_str(&format!("{}var {}_value: {};\n", pad, x, t)); format!("{x}_value, {x}_refused := {}({});", m.name, names.join(", "), x = x) }
                    None => format!("{}_refused := {}({});", x, m.name, names.join(", ")),
                };
                match pre {
                    Some(p) => out.push_str(&format!("{}if !{} {{ {}_refused := true; }} else {{ {} }}  // `try`: a refusal is read, the caller goes on\n", pad, p, x, call)),
                    None => out.push_str(&format!("{}{}  // `try`: a refusal is read, the caller goes on\n", pad, call)),
                }
                Ok(None)
            }
        }
    }

    /// The value of a statement: a call of a method, or an expression.
    fn value(&self, value: &ast::Spanned<Expr>, cell: &str, back: &str, pad: &str, out: &mut String) -> R<String> {
        if let Some((who, args)) = self.method_of(&value.node, cell) {
            return self.invoke(&who, args, cell, back, pad, None, out)?.ok_or_else(|| format!("the value of a call of `{}`, whose skeleton gives no simple type", who));
        }
        let v = self.lifted(value, cell, pad, out)?;
        self.expr(&v.node, cell)
    }

    fn body(&self, stmts: &[ast::Spanned<Statement>], cell: &str, back: &str, has_result: bool, pad: &str, out: &mut String) -> R<()> {
        for s in stmts {
            match &s.node {
                Statement::Let { name, value } if matches!(&value.node, Expr::Try(inner) if self.method_of(&inner.node, cell).is_some()) => {
                    let Expr::Try(inner) = &value.node else { unreachable!() };
                    let (who, args) = self.method_of(&inner.node, cell).unwrap();
                    if self.tries.borrow().contains_key(name) { return Err(format!("`{}` bound twice to a `try`", name)); }
                    self.invoke(&who, args, cell, back, pad, Some(name), out)?;
                    self.tries.borrow_mut().insert(name.clone(), self.methods[&who].ret.is_some());
                }
                Statement::Let { name, value } => { let v = self.value(value, cell, back, pad, out)?; out.push_str(&format!("{}var {} := {};\n", pad, ident(name), v)) }
                Statement::Assign { name, value } => { let v = self.value(value, cell, back, pad, out)?; out.push_str(&format!("{}{} := {};\n", pad, ident(name), v)) }
                Statement::Return { value } => {
                    if let Some((who, args)) = self.method_of(&value.node, cell) {
                        let v = self.invoke(&who, args, cell, back, pad, None, out)?;
                        if has_result { out.push_str(&format!("{}result := {};\n", pad, v.ok_or_else(|| format!("the value of a call of `{}`, whose skeleton gives no simple type", who))?)); }
                    } else if has_result && !matches!(value.node, Expr::Literal(Literal::Unit)) { let v = self.value(value, cell, back, pad, out)?; out.push_str(&format!("{}result := {};\n", pad, v)); }
                    out.push_str(&format!("{}return;\n", pad));
                }
                Statement::If { condition, then_body, else_body } => {
                    let c = self.lifted(condition, cell, pad, out)?;
                    out.push_str(&format!("{}if {} {{\n", pad, self.expr(&c.node, cell)?));
                    self.body(then_body, cell, back, has_result, &format!("{}  ", pad), out)?;
                    if else_body.is_empty() { out.push_str(&format!("{}}}\n", pad)); } else {
                        out.push_str(&format!("{}}} else {{\n", pad));
                        self.body(else_body, cell, back, has_result, &format!("{}  ", pad), out)?;
                        out.push_str(&format!("{}}}\n", pad));
                    }
                }
                // `under "ID"`: the mark of the branch that handles a rule
                Statement::Require { else_signal, .. } if else_signal == law::LAW_HANDLED => {}
                Statement::Require { constraint, .. } => out.push_str(&format!("{}if !({}) {{ {} return; }}  // a refusal: nothing is written\n", pad, self.constraint(&constraint.node, cell)?, back)),
                Statement::MethodCall { target, method, args } => {
                    let Some(slot) = self.slots.get(cell).and_then(|m| m.get(target)) else { return Err(format!("`{}.{}()`, where `{}` is not a slot of `{}`", target, method, target, cell)) };
                    match (method.as_str(), args.len()) {
                        ("set", 2) => self.write(&slot.field, &self.expr(&args[0].node, cell)?, &self.expr(&args[1].node, cell)?, pad, out),
                        ("delete" | "remove", 1) => out.push_str(&format!("{}{f} := {f} - {{{}}};\n", pad, self.expr(&args[0].node, cell)?, f = slot.field)),
                        _ => return Err(format!("`{}.{}()` on a slot", target, method)),
                    }
                }
                Statement::ExprStmt { expr } if self.method_of(&expr.node, cell).is_some() => {
                    let (who, args) = self.method_of(&expr.node, cell).unwrap();
                    self.invoke(&who, args, cell, back, pad, None, out)?;
                }
                Statement::ExprStmt { expr } => match &expr.node {
                    Expr::MethodCall { target, method, args } if matches!(&target.node, Expr::Ident(t) if self.slots.get(cell).is_some_and(|m| m.contains_key(t))) => {
                        let Expr::Ident(t) = &target.node else { unreachable!() };
                        let slot = &self.slots[cell][t];
                        match (method.as_str(), args.len()) {
                            ("set", 2) => self.write(&slot.field, &self.expr(&args[0].node, cell)?, &self.expr(&args[1].node, cell)?, pad, out),
                            ("delete" | "remove", 1) => out.push_str(&format!("{}{f} := {f} - {{{}}};\n", pad, self.expr(&args[0].node, cell)?, f = slot.field)),
                            _ => return Err(format!("`{}.{}()` on a slot", t, method)),
                        }
                    }
                    Expr::FnCall { name, args } if name == "transition" && (args.len() == 2 || args.len() == 3) => {
                        let (field, _, edges) = self.machines.get(cell).ok_or_else(|| format!("`transition` in `{}`, which has no state machine", cell))?;
                        let key = self.expr(&args[0].node, cell)?;
                        let lit = |e: &Expr| -> R<String> { match e { Expr::Literal(Literal::String(s)) => Ok(s.clone()), Expr::Ident(s) => Ok(s.clone()), _ => Err("a `transition` whose state is computed".to_string()) } };
                        let to = lit(&args[args.len() - 1].node)?;
                        let froms: Vec<String> = if args.len() == 3 { vec![lit(&args[1].node)?] } else { edges.iter().filter(|(_, t)| t == &to).map(|(f, _)| f.clone()).collect() };
                        if froms.iter().any(|f| f == "*") { return Err("a `transition` along a wildcard edge".to_string()); }
                        if !froms.iter().all(|f| edges.iter().any(|(a, b)| a == f && b == &to)) || froms.is_empty() { return Err(format!("a `transition` to `{}` along no edge of the machine", to)); }
                        let now = self.status(cell, &key)?;
                        out.push_str(&format!("{}if !({}) {{ {} return; }}  // the machine refuses the move\n", pad, froms.iter().map(|f| format!("{} == {}", now, dafny_string(f))).collect::<Vec<_>>().join(" || "), back));
                        self.write(field, &key, &dafny_string(&to), pad, out);
                    }
                    other => { let d = format!("{:?}", other); return Err(format!("the statement `{}…`", d.chars().take(40).collect::<String>())); }
                },
                Statement::Emit { signal_name, .. } => return Err(format!("it emits `{}` (what the listeners do is not modelled)", signal_name)),
                Statement::For { .. } | Statement::While { .. } => return Err("a loop (it needs an invariant, which nothing states yet)".to_string()),
                other => { let d = format!("{:?}", other); return Err(format!("the statement `{}…`", d.chars().take(40).collect::<String>())); }
            }
        }
        Ok(())
    }
}

fn writes(stmts: &[ast::Spanned<Statement>]) -> bool {
    stmts.iter().any(|s| match &s.node {
        Statement::MethodCall { method, .. } => matches!(method.as_str(), "set" | "delete" | "remove" | "push" | "clear"),
        Statement::ExprStmt { expr } if matches!(&expr.node, Expr::MethodCall { method, .. } if matches!(method.as_str(), "set" | "delete" | "remove" | "push" | "clear")) => true,
        Statement::If { then_body, else_body, .. } => writes(then_body) || writes(else_body),
        Statement::For { body, .. } | Statement::While { body, .. } => writes(body),
        Statement::Emit { .. } | Statement::Require { .. } => true,
        Statement::ExprStmt { expr } => matches!(&expr.node, Expr::FnCall { name, .. } if name == "transition"),
        _ => false,
    })
}

pub struct Obligation { pub signal: String, pub rule: String, pub line: usize }

/// The obligation that is of no signal: the rule holds where the program starts.
pub const START: &str = "the memory before any call";

/// A signal translated as a method: where it is in the model, and what its proof leans on.
pub struct Method {
    pub signal: String,
    /// its lines in the model, first and last
    pub span: (usize, usize),
    /// the line of `ensures refused ==> nothing is written`, which its callers lean on
    pub refusal: usize,
    /// the signals it calls as methods: its proof takes their obligations as given
    pub calls: BTreeSet<String>,
    /// the signals it calls that are not translated and change nothing: given every value
    pub any: BTreeSet<String>,
    /// the lines of the lemma "its guards, its contract and the rules cannot
    /// hold together". Dafny is expected NOT to prove it: if it does, the
    /// signal can never be entered and its obligations hold of nothing.
    pub never: (usize, usize),
}

pub struct Model {
    pub text: String,
    pub obligations: Vec<Obligation>,
    /// (`Cell.signal`, why it was not translated)
    pub left_out: Vec<(String, String)>,
    /// (rule, why its statement could not be written)
    pub rules_left_out: Vec<(String, String)>,
    /// (`Cell.signal`, rule, why): what would have been an obligation, of a
    /// signal that may change a state and was not translated. Neither proved
    /// nor refuted: unknown — and the whole is not proven while one remains.
    pub unknown: Vec<(String, String, String)>,
    /// `Cell.signal` not translated whose frame lets it change nothing
    /// (no write, no move, no emit, no call of a signal that may): it keeps
    /// every rule and owes no proof. An absence of obligation, which is not
    /// an obligation left unjudged.
    pub inert: BTreeSet<String>,
    pub methods: Vec<Method>,
    /// (memory invariant, why it is not stated here): left to the check at each write
    pub invariants_left_out: Vec<(String, String)>,
}

/// The Dafny model of the program and of what its law says always holds.
pub fn model(program: &ast::Program, laws: &[law::Law], monitors: &[law::Monitor], hints: &BTreeMap<String, String>, frame: bool, memory: bool, starts: &(Vec<law::Monitor>, Vec<String>)) -> Model {
    let mut w = World { program, slots: BTreeMap::new(), machines: BTreeMap::new(), queries: BTreeSet::new(), records: BTreeMap::new(),
        touched: Default::default(), takes: BTreeMap::new(), field_ty: BTreeMap::new(), state_key: BTreeMap::new(), frame, writes: Default::default(),
        methods: BTreeMap::new(), quiet: BTreeMap::new(), tries: Default::default(), calls: Default::default(), any: Default::default() };
    let cells: Vec<&ast::CellDef> = program.cells.iter().map(|c| &c.node).filter(|c| c.kind != ast::CellKind::Test).collect();
    let mut left_out: Vec<(String, String)> = Vec::new();
    // record types: one variant, simple fields
    for c in &cells {
        for s in &c.sections {
            let Section::Variants(v) = &s.node else { continue };
            if v.variants.len() != 1 || v.variants[0].node.name != c.name { continue; }
            let ast::VariantFields::Struct(declared) = &v.variants[0].node.fields else { continue };
            let fields: Option<Vec<(String, String)>> = declared.iter().map(|(name, ty)| match &ty.node {
                TypeExpr::Simple(n) if n == "Int" => Some((name.clone(), "int".to_string())),
                TypeExpr::Simple(n) if n == "String" => Some((name.clone(), "string".to_string())),
                TypeExpr::Simple(n) if n == "Bool" => Some((name.clone(), "bool".to_string())),
                // a nominal type over Int or String
                TypeExpr::Simple(n) => match program.cells.iter().find(|c| &c.node.name == n).and_then(|c| c.node.nominal.clone()).as_deref() {
                    Some("Int") => Some((name.clone(), "int".to_string())),
                    Some("String") => Some((name.clone(), "string".to_string())),
                    _ => None,
                },
                _ => None,
            }).collect();
            if let Some(f) = fields { w.records.insert(c.name.clone(), f); }
        }
    }
    let mut fields = String::new();
    let mut all_fields: Vec<String> = Vec::new();
    let mut untyped: BTreeMap<String, String> = BTreeMap::new();
    for c in &cells {
        for s in &c.sections {
            match &s.node {
                Section::Memory(mem) => for slot in &mem.slots {
                    let field = format!("{}_{}", ident(&c.name), ident(&slot.node.name));
                    match &slot.node.ty.node {
                        TypeExpr::Generic { name, args } if name == "Map" && args.len() == 2 => match (w.ty(&args[0].node), w.ty(&args[1].node)) {
                            (Ok(k), Ok(v)) => {
                                fields.push_str(&format!("  var {}: map<{}, {}>\n", field, k, v));
                                w.field_ty.insert(field.clone(), format!("map<{}, {}>", k, v));
                                all_fields.push(field.clone());
                                w.slots.entry(c.name.clone()).or_default().insert(slot.node.name.clone(), Slot { field, key: k, value: v });
                            }
                            (Err(e), _) | (_, Err(e)) => { untyped.insert(format!("{}.{}", c.name, slot.node.name), e); }
                        },
                        other => { untyped.insert(format!("{}.{}", c.name, slot.node.name), format!("the type `{}` of a slot", super::describe::format_type(other))); }
                    }
                },
                Section::State(sm) => {
                    let field = format!("{}__status", ident(&c.name));
                    fields.push_str(&format!("  var {}: map<string, string>\n", field));
                    w.field_ty.insert(field.clone(), "map<string, string>".to_string());
                    all_fields.push(field.clone());
                    w.machines.insert(c.name.clone(), (field, sm.initial.clone(), sm.transitions.iter().map(|t| (t.node.from.clone(), t.node.to.clone())).collect()));
                }
                _ => {}
            }
        }
    }
    // the signals: declared, with a body
    struct Sig<'a> { cell: &'a str, decl: &'a ast::SignalDecl, on: &'a ast::OnSection, guards: Vec<&'a ast::LawGuard> }
    let mut sigs: Vec<Sig> = Vec::new();
    for c in &cells {
        for s in &c.sections {
            let Section::Face(face) = &s.node else { continue };
            for d in &face.declarations {
                let ast::FaceDecl::Signal(decl) = &d.node else { continue };
                let who = format!("{}.{}", c.name, decl.name);
                let on = c.sections.iter().find_map(|x| match &x.node { Section::OnSignal(on) if on.signal_name == decl.name => Some(on), _ => None });
                let Some(on) = on else { left_out.push((who, "it has no body".to_string())); continue };
                if crate::checker::flesh::is_hole(on) { left_out.push((who, "its body is not written yet".to_string())); continue; }
                sigs.push(Sig { cell: &c.name, decl, on, guards: c.law_guards.iter().filter(|g| g.signal == decl.name).collect() });
            }
        }
    }
    for s in &sigs {
        if !writes(&s.on.body) && s.guards.is_empty() && s.decl.requires.is_empty() && matches!(s.on.body.as_slice(), [one] if matches!(one.node, Statement::Return { .. })) {
            w.queries.insert(format!("{}.{}", s.cell, s.decl.name));
        }
    }
    let mut out = String::new();
    out.push_str("// Engendré par `soma prove` : ne pas modifier. L'énoncé vient de la loi verrouillée et du squelette ;\n// seules les indications de `proofs/` sont de l'agent.\n\n");
    for (name, f) in &w.records {
        out.push_str(&format!("datatype {n} = {n}({})\n", f.iter().map(|(a, t)| format!("{}: {}", ident(a), t)).collect::<Vec<_>>().join(", "), n = ident(name)));
    }
    let mut class = String::from("\nclass Program {\n");
    class.push_str(&fields);
    class.push('\n');
    // the signals that only read: functions. One that calls another waits for it.
    let wanted: Vec<&Sig> = sigs.iter().filter(|s| w.queries.contains(&format!("{}.{}", s.cell, s.decl.name))).collect();
    let mut pending: Vec<&Sig> = wanted.clone();
    w.queries.clear();
    let mut why: BTreeMap<String, String> = BTreeMap::new();
    for _ in 0..=wanted.len() {
        let mut next = Vec::new();
        for s in pending {
            let who = format!("{}.{}", s.cell, s.decl.name);
            let Statement::Return { value } = &s.on.body[0].node else { continue };
            w.touched.borrow_mut().clear();
            let made = (|| -> R<(Vec<String>, String, String)> {
                let params = s.decl.params.iter().map(|p| Ok(format!("{}: {}", ident(&p.name), w.ty(&p.ty.node)?))).collect::<R<Vec<_>>>()?;
                let ret = w.ty(&s.decl.return_type.as_ref().ok_or("it declares no type for what it returns")?.node)?;
                Ok((params, ret, w.expr(&value.node, s.cell)?))
            })();
            match made {
                Ok((params, ret, e)) => {
                    let f = format!("q_{}_{}", ident(s.cell), ident(&s.decl.name));
                    let fields: Vec<String> = w.touched.borrow().iter().cloned().collect();
                    out.push_str(&format!("function {}({}): {} {{ {} }}\n", f, w.params_of(&fields).into_iter().chain(params).collect::<Vec<_>>().join(", "), ret, e));
                    w.takes.insert(f, fields);
                    w.queries.insert(who.clone());
                    why.remove(&who);
                }
                Err(e) => { why.insert(who, e); next.push(s); }
            }
        }
        if next.is_empty() { break; }
        pending = next;
    }
    // one that is not a function — it calls a signal that writes — is tried as a method below
    drop(why);
    // the states of the law, where the skeleton says they live
    let state_decl = |name: &str| laws.iter().flat_map(|l| l.states.iter()).find(|s| s.name == name);
    let entity_ty = |entity: &str| -> String {
        match program.cells.iter().find(|c| c.node.name == entity).and_then(|c| c.node.nominal.clone()).as_deref() { Some("Int") => "int".to_string(), _ => "string".to_string() }
    };
    let mut states_ok: BTreeSet<String> = BTreeSet::new();
    for c in &cells {
        for m in &c.maps {
            let Some(decl) = state_decl(&m.node.state) else { continue };
            let ret = if decl.ty == "Bool" { "bool" } else { "int" };
            w.touched.borrow_mut().clear();
            match w.expr(&m.node.expr.node, &c.name) {
                Ok(e) => {
                    let f = format!("st_{}", ident(&m.node.state));
                    let fields: Vec<String> = w.touched.borrow().iter().cloned().collect();
                    out.push_str(&format!("function {}({}): {} {{ {} }}\n", f, w.params_of(&fields).into_iter().chain([format!("{}: {}", ident(&m.node.param), entity_ty(&decl.entity))]).collect::<Vec<_>>().join(", "), ret, e));
                    w.state_key.insert(f.clone(), entity_ty(&decl.entity));
                    w.takes.insert(f, fields);
                    states_ok.insert(m.node.state.clone());
                }
                Err(e) => left_out.push((format!("state {}", m.node.state), e)),
            }
        }
    }
    // what always holds
    let mut rules_left_out: Vec<(String, String)> = Vec::new();
    let mut invs: Vec<(String, String)> = Vec::new(); // (rule, predicate name)
    fn states_of(c: &GuardCond, out: &mut Vec<String>) {
        fn op(o: &GuardOperand, out: &mut Vec<String>) { match o { GuardOperand::State { name, arg, .. } => { out.push(name.clone()); op(arg, out); } GuardOperand::Sum(ts) => for (_, t) in ts { op(t, out); }, _ => {} } }
        match c { GuardCond::Not(a) => states_of(a, out), GuardCond::And(a, b) | GuardCond::Or(a, b) => { states_of(a, out); states_of(b, out); } GuardCond::Holds(o) => op(o, out), GuardCond::Cmp(l, _, r) => { op(l, out); op(r, out); } }
    }
    for m in monitors {
        let mut used = Vec::new();
        states_of(&m.cond, &mut used);
        if let Some(missing) = used.iter().find(|s| !states_ok.contains(*s)) { rules_left_out.push((m.rule.clone(), format!("its state `{}` could not be written", missing))); continue; }
        let entity = used.first().and_then(|s| state_decl(s)).map(|d| entity_ty(&d.entity)).unwrap_or_else(|| "string".to_string());
        w.touched.borrow_mut().clear();
        match w.guard(&m.cond) {
            Ok(g) => {
                let name = format!("Rule_{}", ident(&m.rule));
                let fields: Vec<String> = w.touched.borrow().iter().cloned().collect();
                out.push_str(&format!("// {} — {}\nghost predicate {}({}) {{ forall {}: {} :: {} }}\n", m.rule, m.sentence, name, w.params_of(&fields).join(", "), ident(&m.var), entity, g));
                invs.push((m.rule.clone(), format!("{}({})", name, fields.join(", "))));
                w.takes.insert(name, fields);
            }
            Err(e) => rules_left_out.push((m.rule.clone(), e)),
        }
    }
    // The memory invariants of the cells: `invariant heap >= 0 && heap <= 21`
    // holds of every value the slot stores. The interval engine of `soma
    // verify` cannot prove one that leans on a rule of the law (a hand never
    // holds more than 21 because table and hands make 21); here it is one
    // more thing every signal keeps, stated beside the rules and proved with
    // them. Read: an invariant over ONE slot, a Map of Ints, made of
    // comparisons and sums; another is named and left to the runtime check.
    let mut invariants_left_out: Vec<(String, String)> = Vec::new();
    fn inv_expr(e: &Expr, slot: &str, at: &str) -> R<String> {
        Ok(match e {
            Expr::Ident(n) if n == slot => at.to_string(),
            Expr::Ident(n) => return Err(format!("it reads `{}` too", n)),
            Expr::Literal(Literal::Int(n)) => if *n < 0 { format!("({})", n) } else { n.to_string() },
            Expr::Literal(Literal::Bool(b)) => b.to_string(),
            Expr::Not(a) => format!("!({})", inv_expr(&a.node, slot, at)?),
            Expr::CmpOp { left, op, right } => {
                let o = match op { CmpOp::Lt => "<", CmpOp::Gt => ">", CmpOp::Le => "<=", CmpOp::Ge => ">=", CmpOp::Eq => "==", CmpOp::Ne => "!=" };
                format!("({} {} {})", inv_expr(&left.node, slot, at)?, o, inv_expr(&right.node, slot, at)?)
            }
            Expr::BinaryOp { left, op, right } => {
                let o = match op { ast::BinOp::Add => "+", ast::BinOp::Sub => "-", ast::BinOp::Mul => "*", ast::BinOp::And => "&&", ast::BinOp::Or => "||", _ => return Err("it divides".to_string()) };
                format!("({} {} {})", inv_expr(&left.node, slot, at)?, o, inv_expr(&right.node, slot, at)?)
            }
            _ => return Err("it is more than comparisons and sums over the slot".to_string()),
        })
    }
    // asked for one rule (`soma prove app.cell "ID"`), the statement is that rule alone
    for c in cells.iter().filter(|_| memory) {
        let mut n = 0;
        for sec in &c.sections {
            let Section::Memory(mem) = &sec.node else { continue };
            for inv in &mem.invariants {
                let label = format!("invariant {}", ast::render_expr(&inv.node));
                let named: Vec<&String> = w.slots.get(&c.name).map(|m| m.keys().filter(|k| crate::checker::invariants::deep_idents(&inv.node).iter().any(|i| &i == k)).collect()).unwrap_or_default();
                let made = (|| -> R<(String, String)> {
                    let [slot] = named.as_slice() else { return Err("it does not read exactly one slot this translation holds".to_string()) };
                    let sl = &w.slots[&c.name][*slot];
                    if sl.value != "int" || !w.field_ty.get(&sl.field).is_some_and(|t| t.starts_with("map<")) { return Err(format!("`{}` is not a Map of Ints", slot)); }
                    Ok((sl.field.clone(), inv_expr(&inv.node, slot, &format!("{}[k]", sl.field))?))
                })();
                match made {
                    Ok((field, e)) => {
                        n += 1;
                        let name = format!("Inv_{}_{}", ident(&c.name), n);
                        out.push_str(&format!("// {}.{} — holds of every value stored\nghost predicate {}({f}: {}) {{ forall k: {} :: k in {f} ==> {} }}\n", c.name, label, name, w.field_ty[&field], w.slots[&c.name][named[0]].key, e, f = field));
                        invs.push((label, format!("{}({})", name, field)));
                        w.takes.insert(name, vec![field]);
                    }
                    Err(e) => invariants_left_out.push((format!("{}: {}", c.name, label), e)),
                }
            }
        }
    }
    // The base of the induction. "Every signal keeps the rule" proves the
    // rule of every state the program reaches only if it holds where the
    // program starts: a memory where nothing is stored yet and every machine
    // is in its initial state. One lemma per rule and per invariant.
    let mut at_start: Vec<(String, String)> = invs.clone();
    for m in &starts.0 {
        let mut used = Vec::new();
        states_of(&m.cond, &mut used);
        if let Some(missing) = used.iter().find(|s| !states_ok.contains(*s)) { rules_left_out.push((m.rule.clone(), format!("its state `{}` could not be written", missing))); continue; }
        let entity = used.first().and_then(|s| state_decl(s)).map(|d| entity_ty(&d.entity)).unwrap_or_else(|| "string".to_string());
        w.touched.borrow_mut().clear();
        match w.guard(&m.cond) {
            Ok(g) => {
                let name = format!("Initially_{}", at_start.len());
                let fields: Vec<String> = w.touched.borrow().iter().cloned().collect();
                out.push_str(&format!("// {} — {}\nghost predicate {}({}) {{ forall {}: {} :: {} }}\n", m.rule, m.sentence, name, w.params_of(&fields).join(", "), ident(&m.var), entity, g));
                at_start.push((m.rule.clone(), format!("{}({})", name, fields.join(", "))));
                w.takes.insert(name, fields);
            }
            Err(e) => rules_left_out.push((m.rule.clone(), e)),
        }
    }
    for form in &starts.1 { rules_left_out.push((form.clone(), "one of its states has no `maps`".to_string())); }
    let mut starts: Vec<(String, usize)> = Vec::new();
    for (rule, p) in &at_start {
        let name = p.split('(').next().unwrap_or("").to_string();
        let empty: Vec<&str> = w.takes.get(&name).map(|f| f.iter().map(|_| "map[]").collect()).unwrap_or_default();
        out.push_str(&format!("lemma Start_{}()\n", name));
        starts.push((rule.clone(), out.lines().count() + 1));
        out.push_str(&format!("  ensures {}({})  // {}: holds of the memory before any call\n{{}}\n", name, empty.join(", "), rule));
    }
    out.push_str(&class);
    // What a frame promises, whatever the body says (`check` holds the body
    // to it): a signal whose frame writes, moves and emits nothing, and
    // calls only signals of that kind, changes nothing. An open frame (a
    // plain cell) promises nothing.
    let decl_of = |who: &str| cells.iter().find_map(|c| c.sections.iter().find_map(|x| match &x.node {
        Section::Face(face) => face.declarations.iter().find_map(|d| match &d.node {
            ast::FaceDecl::Signal(decl) if format!("{}.{}", c.name, decl.name) == who => Some((c.name.clone(), decl)),
            _ => None,
        }),
        _ => None,
    }));
    let declared: Vec<String> = cells.iter().flat_map(|c| c.sections.iter().filter_map(|x| match &x.node { Section::Face(face) => Some(face), _ => None })
        .flat_map(|face| face.declarations.iter().filter_map(|d| match &d.node { ast::FaceDecl::Signal(decl) => Some(format!("{}.{}", c.name, decl.name)), _ => None })).collect::<Vec<_>>()).collect();
    let mut quiet: BTreeSet<String> = BTreeSet::new();
    loop {
        let mut grew = false;
        for who in &declared {
            if quiet.contains(who) { continue; }
            let Some((cell, decl)) = decl_of(who) else { continue };
            let Some(f) = &decl.frame else { continue };
            let is_quiet = f.writes.is_empty() && f.moves.is_empty() && f.emits.is_empty() && f.calls.iter().all(|c| {
                let callee = if c.contains('.') { c.clone() } else { format!("{}.{}", cell, c) };
                // a builtin (it reaches no slot and no machine: those are the frame's `writes` and
                // `moves`), a signal that only reads, or one already known to change nothing. A
                // signal of another cell that is not found here (`Other.f`) is not known to be quiet.
                (decl_of(&callee).is_none() && !c.contains('.')) || w.queries.contains(&callee) || quiet.contains(&callee)
            });
            if is_quiet { quiet.insert(who.clone()); grew = true; }
        }
        if !grew { break; }
    }
    for who in &quiet {
        let Some((_, decl)) = decl_of(who) else { continue };
        let ret = decl.return_type.as_ref().and_then(|t| w.ty(&t.node).ok()).filter(|t| ["int", "string", "bool"].contains(&t.as_str()));
        w.quiet.insert(who.clone(), ret);
    }
    // the signals that write: one method each, one `ensures` per rule. One
    // that calls another waits for it: a call is read only of a signal that
    // is itself translated, so a round goes on while it translates one more.
    let back = all_fields.iter().map(|f| format!("{f} := before_{f};", f = f)).chain(["refused := true;".to_string()]).collect::<Vec<_>>().join(" ");
    let unchanged = if all_fields.is_empty() { "true".to_string() } else { all_fields.iter().map(|f| format!("{f} == old({f})", f = f)).collect::<Vec<_>>().join(" && ") };
    struct Made { text: String, ens: Vec<(String, usize)>, refusal: usize, calls: BTreeSet<String>, any: BTreeSet<String>, pre: String, params: Vec<String>, pre_call: Option<String> }
    let mut made_of: BTreeMap<String, Made> = BTreeMap::new();
    let mut failed: BTreeMap<String, String> = BTreeMap::new();
    loop {
        let mut grew = false;
        for s in &sigs {
            let who = format!("{}.{}", s.cell, s.decl.name);
            if w.queries.contains(&who) || left_out.iter().any(|(n, _)| n == &who) || made_of.contains_key(&who) { continue; }
            w.tries.borrow_mut().clear();
            w.calls.borrow_mut().clear();
            w.any.borrow_mut().clear();
            let name = format!("{}_{}", ident(s.cell), ident(&s.decl.name));
            let made = (|| -> R<(Made, Meth, Vec<String>)> {
                let params = s.decl.params.iter().map(|p| Ok(format!("{}: {}", ident(&p.name), w.ty(&p.ty.node)?))).collect::<R<Vec<_>>>()?;
                let ret = match &s.decl.return_type { Some(t) => w.ty(&t.node).ok().filter(|t| ["int", "string", "bool"].contains(&t.as_str())), None => None };
                let mut t = format!("  method {}({}) returns ({}refused: bool)\n", name, params.join(", "), ret.as_ref().map(|r| format!("result: {}, ", r)).unwrap_or_default());
                // where the signal is refused before its body: its contract and the guards derived
                // from the law. One predicate, for the signals that call this one.
                w.touched.borrow_mut().clear();
                let mut conds = Vec::new();
                for r in &s.decl.requires { let c = w.expr(&r.node, s.cell)?; t.push_str(&format!("    requires {}  // its contract\n", c)); conds.push(c); }
                for g in &s.guards { let c = w.guard(&g.cond)?; t.push_str(&format!("    requires {}  // {}: {}\n", c, g.rule, g.shown)); conds.push(c); }
                let pre_fields: Vec<String> = w.touched.borrow().iter().cloned().collect();
                let pre = if conds.is_empty() { String::new() } else {
                    format!("  static predicate Pre_{}({}) {{ {} }}\n\n", name, w.params_of(&pre_fields).into_iter().chain(params.iter().cloned()).collect::<Vec<_>>().join(", "), conds.join(" && "))
                };
                for (_, p) in &invs { t.push_str(&format!("    requires {}\n", p)); }
                t.push_str("    modifies this\n");
                let mut ens = Vec::new();
                for (rule, p) in &invs {
                    ens.push((rule.clone(), t.lines().count() + 1));
                    t.push_str(&format!("    ensures {}\n", p));
                }
                let refusal = t.lines().count() + 1;
                t.push_str(&format!("    ensures refused ==> ({})  // a refusal writes nothing: what a caller under `try` leans on\n", unchanged));
                t.push_str("  {\n");
                for f in &all_fields { t.push_str(&format!("    var before_{f} := {f};\n", f = f)); }
                t.push_str("    refused := false;\n");
                // what a refusal returns is never read: any value
                match ret.as_deref() { Some("int") => t.push_str("    result := 0;\n"), Some("string") => t.push_str("    result := \"\";\n"), Some("bool") => t.push_str("    result := false;\n"), _ => {} }
                let mut body = String::new();
                w.body(&s.on.body, s.cell, &back, ret.is_some(), "    ", &mut body)?;
                // the hints of the agent go before every way out
                if let Some(h) = hints.get(&who) {
                    let h: String = h.lines().map(|l| format!("    {}\n", l.trim())).collect();
                    body = body.replace("    return;\n", &format!("{}    return;\n", h));
                    if !body.trim_end().ends_with("return;") { body.push_str(&h); }
                }
                t.push_str(&body);
                t.push_str("  }\n\n");
                let meth = Meth { name: name.clone(), arity: params.len(), ret, pre: (!pre.is_empty()).then(|| format!("Pre_{}", name)) };
                let names: Vec<String> = params.iter().map(|p| p.split(':').next().unwrap_or("").trim().to_string()).collect();
                let pre_call = meth.pre.as_ref().map(|p| format!("Program.{}({})", p, pre_fields.iter().cloned().chain(names).collect::<Vec<_>>().join(", ")));
                Ok((Made { text: t, ens, refusal, calls: w.calls.borrow().clone(), any: w.any.borrow().clone(), pre, params, pre_call }, meth, pre_fields))
            })();
            match made {
                Ok((m, meth, pre_fields)) => {
                    if let Some(p) = &meth.pre { w.takes.insert(p.clone(), pre_fields); }
                    w.methods.insert(who.clone(), meth);
                    made_of.insert(who.clone(), m);
                    failed.remove(&who);
                    grew = true;
                }
                Err(e) => { failed.insert(who, e); }
            }
        }
        if !grew { break; }
    }
    let mut obligations: Vec<Obligation> = starts.into_iter().map(|(rule, line)| Obligation { signal: START.to_string(), rule, line }).collect();
    let mut methods: Vec<Method> = Vec::new();
    let mut never: Vec<(String, String)> = Vec::new();
    for s in &sigs {
        let who = format!("{}.{}", s.cell, s.decl.name);
        if let Some(m) = made_of.remove(&who) {
            out.push_str(&m.pre);
            let base = out.lines().count();
            for (rule, line) in m.ens { obligations.push(Obligation { signal: who.clone(), rule, line: base + line }); }
            methods.push(Method { signal: who.clone(), span: (base + 1, base + m.text.lines().count()), refusal: base + m.refusal, calls: m.calls, any: m.any, never: (0, 0) });
            out.push_str(&m.text);
            // A proof by nothing is no proof: can the signal be entered at all? The lemma says it
            // cannot — its guards, its contract and the rules never hold together — and Dafny is
            // expected to fail to prove it.
            let mut l = format!("lemma Never_{}_{}({})\n", ident(s.cell), ident(&s.decl.name), all_fields.iter().map(|f| format!("{}: {}", f, w.field_ty[f])).chain(m.params.iter().cloned()).collect::<Vec<_>>().join(", "));
            if let Some(p) = &m.pre_call { l.push_str(&format!("  requires {}\n", p)); }
            for (_, p) in &invs { l.push_str(&format!("  requires {}\n", p)); }
            l.push_str("  ensures false  // expected NOT to be proved: the signal can be entered\n{}\n");
            never.push((who, l));
        } else if let Some(e) = failed.remove(&who) { left_out.push((who, e)); }
    }
    out.push_str("}\n");
    for (who, l) in never {
        let base = out.lines().count();
        if let Some(x) = methods.iter_mut().find(|x| x.signal == who) { x.never = (base + 1, base + l.lines().count()); }
        out.push_str(&l);
    }
    for (slot, why) in untyped {
        // a slot left out makes every signal that touches it fail to translate: said once, here
        left_out.push((format!("slot {}", slot), why));
    }
    // What was left out and may change a state: one unknown per rule. What
    // was left out and is quiet owes none.
    let inert: BTreeSet<String> = left_out.iter().map(|(who, _)| who.clone()).filter(|who| quiet.contains(who)).collect();
    let mut unknown: Vec<(String, String, String)> = Vec::new();
    for (who, why) in &left_out {
        if decl_of(who).is_none() || inert.contains(who) { continue; }
        for (rule, _) in &invs { unknown.push((who.clone(), rule.clone(), why.clone())); }
    }
    Model { text: out, obligations, left_out, rules_left_out, unknown, inert, methods, invariants_left_out }
}

fn hints_of(root: &std::path::Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Ok(dir) = std::fs::read_dir(root.join("proofs")) else { return out };
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if let Some(who) = name.strip_suffix(".hint") {
            if let Ok(t) = std::fs::read_to_string(e.path()) { out.insert(who.to_string(), t); }
        }
    }
    out
}

/// What Dafny answered, obligation by obligation: (signal, rule) -> why it
/// is not proved ("" when it is its own `ensures` that failed), and the
/// errors that belong to no signal. An error inside a method that is not
/// the `ensures` of a rule — a call made where the rules are not proved to
/// hold, a frame fact, a hint, a time limit, the `ensures` of a refusal —
/// leaves the solver assuming what it did not prove from there on: every
/// obligation of that signal is then not proved. And a signal leans on the
/// obligations of those it calls: not proved if one of theirs is not.
fn read_answer(m: &Model, raw: &str) -> (BTreeMap<(String, String), String>, usize, usize) {
    let line_of = |l: &str| l.split('(').nth(1).and_then(|x| x.split(',').next()).and_then(|x| x.parse::<usize>().ok());
    let mut failed: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut spoiled: BTreeMap<String, String> = BTreeMap::new();
    let mut loose = 0;
    let lines: Vec<&str> = raw.lines().collect();
    // the signals Dafny could not show to be closed: every one, when all is well
    let mut enabled: BTreeSet<&String> = BTreeSet::new();
    for (i, l) in lines.iter().enumerate() {
        if !l.contains(": Error") { continue; }
        let at = line_of(l);
        if let Some(x) = at.and_then(|n| m.methods.iter().find(|x| x.never.0 <= n && n <= x.never.1)) { enabled.insert(&x.signal); continue; }
        let inside = at.and_then(|n| m.methods.iter().find(|x| x.span.0 <= n && n <= x.span.1));
        if l.contains("postcondition could not be proved") {
            // the `ensures` it names: `Program.dfy(28,18): Related location: this is the postcondition that could not be proved`
            let named = lines[i + 1..].iter().take_while(|x| !x.contains(": Error")).find(|x| x.contains("Related location") && x.contains("postcondition")).and_then(|x| line_of(x));
            if let Some(o) = named.and_then(|n| m.obligations.iter().find(|o| o.line == n)) { failed.insert((o.signal.clone(), o.rule.clone()), String::new()); continue; }
            if let Some(x) = named.and_then(|n| m.methods.iter().find(|x| x.refusal == n)) { spoiled.entry(x.signal.clone()).or_insert_with(|| "it is not proved that its refusal writes nothing".to_string()); continue; }
        }
        match inside {
            Some(x) => { spoiled.entry(x.signal.clone()).or_insert_with(|| {
                let what = l.split(": Error: ").nth(1).unwrap_or("").trim();
                format!("inside its body, line {} of the model: {}", at.unwrap_or(0), what)
            }); }
            None => loose += 1,
        }
    }
    // RFC 0014: a signal whose guards, contract and rules cannot hold together is never entered.
    // Every obligation about it holds of nothing: it is named, and is not a proof.
    if raw.contains("Dafny program verifier finished") {
        for x in m.methods.iter().filter(|x| x.never != (0, 0) && !enabled.contains(&x.signal)) {
            spoiled.insert(x.signal.clone(), "never enabled: its derived guards, its contract and the rules cannot hold together, so it is proved of no call — a rule that contradicts itself or another (`soma law`)".to_string());
        }
    }
    // The solver judges the `ensures` of a method in order and, past one it did not prove, goes
    // on as if it held: an obligation of the same signal stated after it was not judged apart.
    for x in &m.methods {
        let own: Vec<&Obligation> = m.obligations.iter().filter(|o| o.signal == x.signal).collect();
        let Some(first) = own.iter().filter(|o| failed.contains_key(&(o.signal.clone(), o.rule.clone()))).min_by_key(|o| o.line) else { continue };
        for o in own.iter().filter(|o| o.line > first.line) {
            failed.entry((o.signal.clone(), o.rule.clone())).or_insert_with(|| format!("not judged apart: the solver goes on as if \"{}\", which it did not prove for this signal, held", first.rule));
        }
    }
    // the signals that fail by themselves, before those that lean on them
    let direct = m.methods.iter().filter(|x| spoiled.contains_key(&x.signal) || failed.keys().any(|(s, _)| s == &x.signal)).count();
    loop {
        let mut grew = false;
        for x in &m.methods {
            if spoiled.contains_key(&x.signal) { continue; }
            let bad = x.calls.iter().find(|c| spoiled.contains_key(*c) || failed.keys().any(|(s, _)| &s == c));
            if let Some(c) = bad { spoiled.insert(x.signal.clone(), format!("it calls `{}`, which is not proved to keep the rules", c)); grew = true; }
        }
        if !grew { break; }
    }
    for o in &m.obligations {
        if let Some(why) = spoiled.get(&o.signal) {
            let e = failed.entry((o.signal.clone(), o.rule.clone())).or_default();
            if e.is_empty() { *e = why.clone(); }
        }
    }
    (failed, loose, direct)
}

/// `soma prove app.cell ["RULE"] [--emit DIR] [--json]`
pub fn cmd_prove(path: &PathBuf, rule: Option<&str>, emit: Option<&PathBuf>, json: bool, registry: &mut Registry) {
    let stop = |m: String| -> ! { eprintln!("error: {}", m); std::process::exit(4) };
    crate::interpreter::set_edition_beside(path);
    let source = read_source(path);
    let file_str = path.display().to_string();
    let tokens = lex_with_location(&source, Some(&file_str));
    let mut program = parse_with_location(tokens, Some(&source), Some(&file_str));
    resolve_imports(&mut program, path);
    load_meta_cells_from_program(&program, registry, path);
    {
        let mut chk = crate::checker::Checker::new(registry);
        chk.source = Some((file_str.clone(), source.clone()));
        chk.check(&program);
        if chk.has_errors() { stop(format!("{} fails `soma check`: `soma check {}` first", file_str, file_str)); }
    }
    let root = crate::project::root(path);
    let manifest = crate::pkg::manifest::Manifest::load(&root.join("soma.toml")).ok();
    let loaded = law::load(manifest.as_ref(), &root);
    let all = law::monitors(&program, &loaded.laws);
    if let Some(id) = rule {
        if !loaded.laws.iter().flat_map(|l| l.rules.iter()).any(|r| r.id == id) { stop(format!("no rule \"{}\" in the laws of this program", id)); }
    }
    let monitors: Vec<law::Monitor> = all.into_iter().filter(|m| rule.is_none_or(|id| m.rule == id)).collect();
    if monitors.is_empty() {
        stop(format!("nothing to prove{}: a rule is proven when it says what always holds (`always p: …`) and each of its states is mapped", rule.map(|r| format!(" for the rule \"{}\"", r)).unwrap_or_default()));
    }
    let hints = hints_of(&root);
    // RFC 0014: what the law says of an entity nothing has touched, proved of the memory before any call
    let starts = if rule.is_none() { law::starts(&program, &loaded.laws) } else { (Vec::new(), Vec::new()) };
    let dir = emit.cloned().unwrap_or_else(|| std::env::temp_dir().join(format!("soma_prove_{}", std::process::id())));
    if let Err(e) = std::fs::create_dir_all(&dir) { stop(format!("cannot write {}: {}", dir.display(), e)); }
    let file = dir.join("Program.dfy");
    // the judge
    let judge = |m: &Model| -> (bool, String) {
        if let Err(e) = std::fs::write(&file, &m.text) { stop(format!("cannot write {}: {}", file.display(), e)); }
        match std::process::Command::new("dafny").args(["verify", "--verification-time-limit", "30"]).arg(&file).output() {
            Err(_) => (false, String::new()),
            Ok(o) => {
                let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
                if !text.contains("Dafny program verifier finished") { stop(format!("dafny did not read the model ({}):\n{}", file.display(), text.lines().take(12).collect::<Vec<_>>().join("\n"))); }
                (true, text)
            }
        }
    };
    let mut m = model(&program, &loaded.laws, &monitors, &hints, false, rule.is_none(), &starts);
    let (judged, raw) = judge(&m);
    let (mut failed, mut other_errors, direct) = read_answer(&m, &raw);
    // An obligation the solver did not carry over a write: asked again with
    // the frame facts stated after each write. They are asserted, never
    // assumed: one that is not proved fails the obligations of its signal.
    // The second answer is kept only if it loses nothing and proves more.
    let mut framed = false;
    if judged && !failed.is_empty() {
        let m2 = model(&program, &loaded.laws, &monitors, &hints, true, rule.is_none(), &starts);
        let (_, raw2) = judge(&m2);
        let (failed2, others2, direct2) = read_answer(&m2, &raw2);
        if others2 == 0 && (failed2.len() < failed.len() || direct2 < direct) && failed2.keys().all(|k| failed.contains_key(k)) {
            m = m2; failed = failed2; other_errors = others2; framed = true;
        } else {
            let _ = std::fs::write(&file, &m.text);
        }
    }
    let key = |o: &Obligation| (o.signal.clone(), o.rule.clone());
    let verdict = |o: &Obligation| if !judged { "not judged" } else if failed.contains_key(&key(o)) { "not proved" } else { "proved" };
    let proved = m.obligations.iter().filter(|o| verdict(o) == "proved").count();
    let not_proved = m.obligations.iter().filter(|o| verdict(o) == "not proved").count();
    let method = |who: &str| m.methods.iter().find(|x| x.signal == who);
    let any: BTreeSet<&String> = m.methods.iter().flat_map(|x| x.any.iter()).collect();
    if json {
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({
            "schema": "soma.prove/1",
            "judged": judged,
            "model": file.display().to_string(),
            "obligations": m.obligations.iter().map(|o| {
                    let mut j = serde_json::json!({ "signal": o.signal, "rule": o.rule, "verdict": verdict(o),
                        // what the proof leans on: the obligations of the signals it calls (proved, or this one is not),
                        // and the signals it gives every value
                        "calls": method(&o.signal).map(|x| x.calls.iter().cloned().collect::<Vec<_>>()).unwrap_or_default(),
                        "any_value_of": method(&o.signal).map(|x| x.any.iter().cloned().collect::<Vec<_>>()).unwrap_or_default() });
                    if let Some(why) = failed.get(&key(o)).filter(|w| !w.is_empty()) { j["why"] = serde_json::json!(why); }
                    j
                })
                .chain(m.unknown.iter().map(|(s, r, why)| serde_json::json!({ "signal": s, "rule": r, "verdict": "unknown", "why": format!("not translated: {}", why) }))).collect::<Vec<_>>(),
            // kept apart: what is owed, what is proved, what failed, what is unknown; and what owes nothing
            "counts": { "obligations": m.obligations.len() + m.unknown.len(), "proved": proved, "not_proved": not_proved, "unknown": m.unknown.len(),
                        "rules_not_stated": m.rules_left_out.len(), "no_obligation": m.inert.len() },
            // the frame facts Soma stated after each write were needed (each is proved by Dafny, none is assumed)
            "frame_facts": framed,
            "proven": judged && not_proved == 0 && other_errors == 0 && m.unknown.is_empty() && m.rules_left_out.is_empty(),
            "not_translated": m.left_out.iter().map(|(w, why)| serde_json::json!({ "what": w, "why": why })).collect::<Vec<_>>(),
            "rules_not_stated": m.rules_left_out.iter().map(|(r, why)| serde_json::json!({ "rule": r, "why": why })).collect::<Vec<_>>(),
            // memory invariants this proof does not state: checked at each write when the program runs, as before
            "invariants_not_stated": m.invariants_left_out.iter().map(|(r, why)| serde_json::json!({ "invariant": r, "why": why })).collect::<Vec<_>>(),
            "other_errors": other_errors,
        })).unwrap());
    } else {
        for o in &m.obligations {
            let mark = match verdict(o) { "proved" => "✓", "not proved" => "✗", _ => "·" };
            if o.signal == START {
                println!("  {} {} holds \"{}\": {}", mark, o.signal, o.rule, match verdict(o) {
                    "proved" => "proved — nothing stored, every machine in its initial state".to_string(),
                    "not proved" => "not proved — the rule does not hold where the program starts (a default of a `maps`, an initial state), so that every signal keeps it proves it of no state".to_string(),
                    _ => "not judged".to_string(),
                });
                continue;
            }
            println!("  {} {} keeps \"{}\": {}", mark, o.signal, o.rule, match verdict(o) {
                "proved" => "proved for every call, on every state where the rule holds".to_string(),
                "not proved" => match failed.get(&key(o)).filter(|w| !w.is_empty()) {
                    Some(why) => format!("not proved — {}", why),
                    None => format!("not proved — a hint in proofs/{}.hint (Dafny statements, e.g. `assert …;`), or the body does not keep the rule: `soma attack` looks for a trace", o.signal),
                },
                _ => "not judged".to_string(),
            });
        }
        for (s, r, why) in &m.unknown { println!("  ? {} keeps \"{}\": unknown — not translated: {}", s, r, why); }
        for (w, why) in m.left_out.iter().filter(|(w, _)| !m.unknown.iter().any(|(s, _, _)| s == w)) {
            println!("  · {} — not translated: {}{}", w, why, if m.inert.contains(w) { " — its frame lets it change nothing: it owes no proof" } else { "" });
        }
        for (r, why) in &m.rules_left_out { println!("  · rule \"{}\" — not stated: {}", r, why); }
        for (r, why) in &m.invariants_left_out { println!("  · {} — not stated here ({}): checked at each write when the program runs", r, why); }
        if other_errors > 0 { println!("  ! dafny reports {} other error(s) in the model (a hint that does not hold, or a limit of the translation): {}", other_errors, file.display()); }
        if !judged {
            println!("not judged: `dafny` is not installed — the obligations are written in {} (`brew install dafny`, or https://dafny.org)", file.display());
        } else {
            println!("{} obligation(s): {} proved, {} not proved, {} unknown; {} signal(s) owe none — the model: {}", m.obligations.len() + m.unknown.len(), proved, not_proved, m.unknown.len(), m.inert.len(), file.display());
            println!("(proved on the model Soma derives from the program: guards and contracts hold on entry, a refusal writes nothing. `not proved` is not `refuted`: `soma attack` looks for the trace.)");
            if m.methods.iter().any(|x| !x.calls.is_empty()) { println!("(a signal that calls another leans on what the other is proved to keep, and is not proved if the other is not; it proves itself that the rules hold where it calls)"); }
            if !any.is_empty() { println!("(given every value of its type, since it is not translated and its frame lets it change nothing: {})", any.iter().map(|x| format!("`{}`", x)).collect::<Vec<_>>().join(", ")); }
            if framed { println!("(with the frame facts Soma states after each write — \"the other keys read what they read\" — each one proved by Dafny, none assumed)"); }
            if !m.unknown.is_empty() || !m.rules_left_out.is_empty() {
                println!("NOT PROVEN as a whole: {} obligation(s) unknown{} — what is not translated is neither proved nor refuted",
                    m.unknown.len(), if m.rules_left_out.is_empty() { String::new() } else { format!(", {} rule(s) not stated", m.rules_left_out.len()) });
            }
        }
    }
    // 0: every obligation proved, none unknown. 1: one is not proved. 2: no
    // judge. 3: none failed, but some are unknown — which is not a success.
    std::process::exit(if !judged { 2 } else if not_proved > 0 || other_errors > 0 { 1 } else if !m.unknown.is_empty() || !m.rules_left_out.is_empty() { 3 } else { 0 });
}
