//! The law (RFC 0002): the business rules, written outside the code, and
//! the program held to them.
//!
//! A `.law` file declares terms and rules and names no cell, no handler, no
//! test. The program says which laws it is under (`[law] files = […]` in
//! soma.toml) and is aligned on them in the code:
//!
//! - `realizes Term` on a signal of a skeleton: this action is an instance
//!   of a term of the law;
//! - `under "ID"` on a `require`, on a frame with a guarded edge, on a test
//!   cell: it serves that rule;
//! - `exempt "ID" "why"` on a signal: that rule does not apply to it.
//!
//! The check refuses a rule nothing serves, and a rule not served in a
//! signal that realizes one of the terms it is about — the forgotten path.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::ast::*;

/// The error kind of the `require` that the statement `under "ID"` reads as
/// (parser): it always holds; it marks the branch where the rule's case is
/// handled by what the code does, not by a refusal.
pub const LAW_HANDLED: &str = "LawHandled";

/// The end of a message that is a warning in editions 2026 and 2027 and an
/// error in edition 2028 (RFC 0008): `soma check` reads it to decide.
pub const NEXT_EDITION: &str = " (a warning today; an error in edition 2028)";

#[derive(Debug, Clone)]
pub struct Term {
    pub name: String,
    pub definition: String,
}

/// `state frozen(Holder): Bool "…"` — a fact of the law about one entity (RFC 0003).
#[derive(Debug, Clone)]
pub struct StateDecl {
    pub name: String,
    pub entity: String,
    /// `Bool` or `Int`
    pub ty: String,
    pub definition: String,
    pub line: usize,
}

/// `action Payment(h: Holder, n: Int) "…"` — something that happens (RFC 0003).
#[derive(Debug, Clone)]
pub struct ActionDecl {
    pub name: String,
    /// (name, type): an entity, `Int`, `String` or `Bool`
    pub params: Vec<(String, String)>,
    pub definition: String,
    pub line: usize,
}

/// What a condition compares: a state applied to a parameter, a parameter, a number.
#[derive(Debug, Clone, PartialEq)]
pub enum Operand {
    State(String, String), Param(String), Int(i64),
    /// RFC 0011: a sum of the three above — `(true, x)` is subtracted
    Sum(Vec<(bool, Operand)>),
}

impl Operand {
    /// The states, parameters and numbers it is made of (itself, when it is no sum).
    pub fn leaves(&self) -> Vec<&Operand> {
        match self { Operand::Sum(ts) => ts.iter().map(|(_, t)| t).collect(), o => vec![o] }
    }
}

/// The closed condition language of a rule: `not`, `and`, `or`, a state of a
/// parameter, a comparison, and (RFC 0011) a sum on either side of it. No
/// product, no call, no quantifier — the owner of the law reads it.
#[derive(Debug, Clone, PartialEq)]
pub enum Cond {
    Not(Box<Cond>),
    And(Box<Cond>, Box<Cond>),
    Or(Box<Cond>, Box<Cond>),
    /// a `Bool` state of a parameter
    Holds(String, String),
    Cmp(Operand, String, Operand),
}

/// `requires Payment(h, n): not frozen(h)` — the formal reading of a rule.
#[derive(Debug, Clone)]
pub struct Formal {
    pub action: String,
    pub params: Vec<String>,
    pub cond: Cond,
    /// the condition as the owner wrote it
    pub text: String,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub id: String,
    pub text: String,
    pub about: Vec<String>,
    pub source: String,
    pub owner: String,
    pub law: String,
    pub requires: Option<Formal>,
    /// `always p: refunded(p) <= captured(p)` — what holds of every entity,
    /// in every state: the rule's monitor is derived from it. (`action` is
    /// empty, `params` holds the one variable.)
    pub always: Option<Formal>,
    /// RFC 0014: `effect Action(p, n): left(p) == old(left(p)) - n` — what
    /// holds when the action has happened; at most one per action. A state
    /// read as it was when the action began is named `old left` (`OLD`).
    pub effects: Vec<Formal>,
}

/// The mark of a state read as it was when the action began: `old(left(g))`
/// is the operand `State("old left", "g")`. No state of a law can hold a
/// space, so the mark cannot be written by hand.
pub const OLD: &str = "old ";

/// RFC 0014: `define over(g: Game): Bool = you_won(g) or bot_won(g)` — a
/// fact made of other facts, unfolded where it is read.
#[derive(Debug, Clone)]
pub struct Define {
    pub name: String,
    pub param: String,
    pub entity: String,
    pub ty: String,
    /// a Bool define
    pub cond: Option<Cond>,
    /// an Int define
    pub sum: Option<Operand>,
    pub text: String,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct Law {
    pub name: String,
    /// as written in soma.toml
    pub file: String,
    pub terms: Vec<Term>,
    pub rules: Vec<Rule>,
    pub entities: Vec<Term>,
    pub states: Vec<StateDecl>,
    pub actions: Vec<ActionDecl>,
    /// RFC 0014: facts made of other facts
    pub defines: Vec<Define>,
    /// RFC 0014: `initially g: left(g) == 21` — what holds of an entity
    /// nothing has touched (`action` is empty, `params` holds the variable)
    pub initially: Vec<Formal>,
    /// RFC 0008. `uses Account`: the laws this one leans on — (name, line)
    pub uses: Vec<(String, usize)>,
    /// `export entity …`, `export state …`, `export term …`: what other laws may name
    pub exported: BTreeSet<String>,
}

/// The laws a program is under, as read from disk.
#[derive(Debug, Default)]
pub struct Loaded {
    pub laws: Vec<Law>,
    /// (file as written in soma.toml, its text)
    pub files: Vec<(String, String)>,
    /// a file that is missing or does not parse: `file:line: message`
    pub errors: Vec<String>,
    /// what the formal part of a law gets wrong (RFC 0003): (kind, `file:line: message`)
    pub formal_errors: Vec<(&'static str, String)>,
    /// RFC 0006: the answers of the owner of the law to the questions the
    /// toolchain asks (`decisions.toml` beside the first law file)
    pub decisions: Vec<Decision>,
    /// (its path as soma.toml would write it, its text), when it exists
    pub decisions_file: Option<(String, String)>,
    /// RFC 0008: a law says `uses` or `export` — the project has chosen the modules
    pub modules: bool,
    /// what the laws say that is no error: a law used for nothing, a law past
    /// the reading budget, a symbol declared twice in an edition that allows it
    pub warnings: Vec<String>,
}

/// An answer of the owner of the law: "it is meant".
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Decision {
    /// the id of the question it answers (`silent-state:closed`)
    pub question: String,
    pub answer: String,
    #[serde(default)]
    pub by: String,
    #[serde(default)]
    pub date: String,
    /// the fact the question stated when it was answered: the answer holds
    /// while the fact is the same
    #[serde(default)]
    pub fact: String,
}

#[derive(Debug, Default, serde::Deserialize)]
struct Decisions {
    #[serde(default)]
    decision: Vec<Decision>,
}

/// A question for the owner of the law: something decidable on the law and
/// the frames that is not a task for whoever writes the program.
#[derive(Debug, Clone)]
pub struct Question {
    /// `silent-state:<state>` | `broad-term:<term>`
    pub id: String,
    pub text: String,
    /// what the program shows today; an answer holds while it is the same
    pub fact: String,
    /// the rules that wait for the answer
    pub rules: Vec<String>,
    /// the signals that wait for it
    pub signals: Vec<String>,
}

/// The questions no decision of the owner answers. A decision answers a
/// question while the fact it was given for is the one the program shows.
pub fn open_questions(loaded: &Loaded, report: &Report) -> Vec<Question> {
    report.questions.iter().filter(|q| !loaded.decisions.iter().any(|d| d.question == q.id && (d.fact.is_empty() || d.fact == q.fact))).cloned().collect()
}

/// The questions, for the owner: each with the lines to write to answer "it is meant".
pub fn render_questions(loaded: &Loaded, report: &Report, decisions: &str) -> String {
    let open = open_questions(loaded, report);
    let answered = report.questions.len() - open.len();
    if open.is_empty() {
        return format!("no question is open for the owner of the law{}\n", if answered > 0 { format!(" ({} answered in {})", answered, decisions) } else { String::new() });
    }
    let mut out = format!("{} question{} for the owner of the law — not tasks for whoever writes the program{}:\n\n", open.len(), if open.len() == 1 { "" } else { "s" },
        if answered > 0 { format!(" ({} more answered)", answered) } else { String::new() });
    for q in &open {
        out.push_str(&format!("  {}\n      {}\n", q.id, q.text));
        if !q.rules.is_empty() { out.push_str(&format!("      waits for it: {}\n", q.rules.iter().take(12).map(|r| format!("\"{}\"", r)).collect::<Vec<_>>().join(", ") + if q.rules.len() > 12 { ", …" } else { "" })); }
    }
    out.push_str(&format!("\nThe owner answers in the law itself (name the action, split the term: the question closes at the next lock), or writes \"it is meant\" in {} and locks:\n\n[[decision]]\nquestion = \"{}\"\nanswer = \"<why it is meant>\"\nby = \"<who answers>\"\ndate = \"<the date>\"\nfact = \"{}\"\n", decisions, open[0].id, open[0].fact));
    out
}

/// Where the decisions of a project are written: beside its first law file.
pub fn decisions_path(manifest: Option<&crate::pkg::manifest::Manifest>) -> Option<String> {
    let first = manifest?.law.files.first()?;
    let dir = std::path::Path::new(first).parent().filter(|d| !d.as_os_str().is_empty());
    Some(match dir { Some(d) => format!("{}/decisions.toml", d.display()), None => "decisions.toml".to_string() })
}

enum Tok { Word(String), Str(String), Comma }

fn tokens(line: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() { i += 1; continue; }
        if c == '/' && chars.get(i + 1) == Some(&'/') { break; }
        if c == ',' { out.push(Tok::Comma); i += 1; continue; }
        if c == '"' {
            let mut s = String::new();
            i += 1;
            loop {
                match chars.get(i) {
                    None => return Err("a string is not closed (`\"`)".to_string()),
                    Some('\\') if chars.get(i + 1) == Some(&'"') => { s.push('"'); i += 2; }
                    Some('"') => { i += 1; break; }
                    Some(ch) => { s.push(*ch); i += 1; }
                }
            }
            out.push(Tok::Str(s));
            continue;
        }
        let mut w = String::new();
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != ',' && chars[i] != '"' {
            w.push(chars[i]);
            i += 1;
        }
        out.push(Tok::Word(w));
    }
    Ok(out)
}

// ── the formal part (RFC 0003) ───────────────────────────────────────

/// The pieces of a formal line: names, numbers, strings and punctuation.
#[derive(Debug, Clone, PartialEq)]
enum F { Name(String), Num(i64), Text(String), P(String) }

fn formal_tokens(line: &str) -> Result<Vec<F>, String> {
    let c: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() { i += 1; continue; }
        if ch == '/' && c.get(i + 1) == Some(&'/') { break; }
        if ch == '"' {
            let mut s = String::new();
            i += 1;
            loop {
                match c.get(i) {
                    None => return Err("a string is not closed (`\"`)".to_string()),
                    Some('\\') if c.get(i + 1) == Some(&'"') => { s.push('"'); i += 2; }
                    Some('"') => { i += 1; break; }
                    Some(x) => { s.push(*x); i += 1; }
                }
            }
            out.push(F::Text(s));
            continue;
        }
        if ch.is_ascii_digit() {
            let mut s = String::new();
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '_') { if c[i] != '_' { s.push(c[i]); } i += 1; }
            out.push(F::Num(s.parse().map_err(|_| format!("`{}` is not a number a law can hold", s))?));
            continue;
        }
        if ch.is_alphabetic() || ch == '_' {
            let mut s = String::new();
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') { s.push(c[i]); i += 1; }
            out.push(F::Name(s));
            continue;
        }
        let two: String = c[i..(i + 2).min(c.len())].iter().collect();
        if ["==", "!=", "<=", ">="].contains(&two.as_str()) { out.push(F::P(two)); i += 2; continue; }
        out.push(F::P(ch.to_string()));
        i += 1;
    }
    Ok(out)
}

const CLOSED: &str = "a condition is made of `not`, `and`, `or`, parentheses, a state of a parameter (`frozen(h)`) and a comparison (`==`, `!=`, `<`, `<=`, `>`, `>=`) between an Int state or an Int parameter and a number or a parameter, either side a sum of them (`+`, `-`)";

struct CondParser<'a> { t: &'a [F], i: usize, defines: &'a [Define], old: bool }

impl CondParser<'_> {
    fn peek(&self) -> Option<&F> { self.t.get(self.i) }
    fn word(&self, w: &str) -> bool { matches!(self.peek(), Some(F::Name(n)) if n == w) }
    fn punct(&self, p: &str) -> bool { matches!(self.peek(), Some(F::P(x)) if x == p) }

    fn or(&mut self) -> Result<Cond, String> {
        let mut left = self.and()?;
        while self.word("or") { self.i += 1; left = Cond::Or(Box::new(left), Box::new(self.and()?)); }
        Ok(left)
    }
    fn and(&mut self) -> Result<Cond, String> {
        let mut left = self.not()?;
        while self.word("and") { self.i += 1; left = Cond::And(Box::new(left), Box::new(self.not()?)); }
        Ok(left)
    }
    fn not(&mut self) -> Result<Cond, String> {
        if self.word("not") { self.i += 1; return Ok(Cond::Not(Box::new(self.not()?))); }
        if self.punct("(") {
            self.i += 1;
            let inner = self.or()?;
            if !self.punct(")") { return Err(format!("a `(` is not closed — {}", CLOSED)); }
            self.i += 1;
            return Ok(inner);
        }
        let left = self.sum()?;
        if let Some(F::P(op)) = self.peek().cloned() {
            if ["==", "!=", "<", "<=", ">", ">="].contains(&op.as_str()) {
                self.i += 1;
                // RFC 0014: `won(g) == (left(g) == 0)` — two conditions that hold together
                if self.punct("(") && (op == "==" || op == "!=") {
                    let a = match &left {
                        Operand::State(s, p) => self.unfold(s, p)?,
                        _ => return Err(format!("`{} (…)` compares with a condition: on its left stands a Bool state (`won(g) == (left(g) == 0)`) — {}", op, CLOSED)),
                    };
                    self.i += 1;
                    let c = self.or()?;
                    if !self.punct(")") { return Err(format!("a `(` is not closed — {}", CLOSED)); }
                    self.i += 1;
                    let (na, nc) = (Cond::Not(Box::new(a.clone())), Cond::Not(Box::new(c.clone())));
                    return Ok(if op == "==" { Cond::Or(Box::new(Cond::And(Box::new(a), Box::new(c))), Box::new(Cond::And(Box::new(na), Box::new(nc)))) }
                              else { Cond::Or(Box::new(Cond::And(Box::new(a), Box::new(nc))), Box::new(Cond::And(Box::new(na), Box::new(c)))) });
                }
                let right = self.sum()?;
                return Ok(Cond::Cmp(left, op, right));
            }
            if ["*", "/", "%"].contains(&op.as_str()) {
                return Err(format!("`{}` is not of the law: a law holds a sum (`+` and `-` between Int states, Int parameters and numbers), and a state carries anything else (`state exposure(Holder): Int`) — {}", op, CLOSED));
            }
        }
        match left {
            Operand::Sum(_) => Err(format!("a sum alone is not a condition: compare it (`taken(o) - back(o) >= 0`) — {}", CLOSED)),
            Operand::State(s, p) => self.unfold(&s, &p),
            // a bare parameter or number is judged with the declarations (it has no Bool reading)
            other => Ok(Cond::Cmp(other, "bare".to_string(), Operand::Int(0))),
        }
    }
    /// RFC 0014: a Bool state standing as a condition — itself, or what its
    /// `define` says of the same entity (`old over(g)`: of each state it reads, as it was).
    fn unfold(&self, s: &str, p: &str) -> Result<Cond, String> {
        let (was, base) = match s.strip_prefix(OLD) { Some(b) => (true, b), None => (false, s) };
        let Some(d) = self.defines.iter().find(|d| d.name == base) else { return Ok(Cond::Holds(s.to_string(), p.to_string())) };
        let Some(c) = &d.cond else { return Err(format!("`{}({})` stands alone as a condition, and `{}` is defined as an Int: compare it", base, p, base)) };
        Ok(rename_cond(c, p, was))
    }

    /// RFC 0011: `a + b - c`, flat; one operand alone stays itself
    fn sum(&mut self) -> Result<Operand, String> {
        let mut terms: Vec<(bool, Operand)> = Vec::new();
        let mut minus = false;
        loop {
            // RFC 0014: an Int `define` is unfolded into the sum, sign by sign
            match self.operand()? {
                Operand::State(s, p) if self.defines.iter().any(|d| d.name == s.strip_prefix(OLD).unwrap_or(&s) && d.sum.is_some()) => {
                    let (was, base) = match s.strip_prefix(OLD) { Some(b) => (true, b.to_string()), None => (false, s.clone()) };
                    let d = self.defines.iter().find(|d| d.name == base).unwrap();
                    let body = rename_operand(d.sum.as_ref().unwrap(), &p, was);
                    match body { Operand::Sum(ts) => for (m, t) in ts { terms.push((m != minus, t)); }, one => terms.push((minus, one)) }
                }
                one => terms.push((minus, one)),
            }
            match self.peek().cloned() { Some(F::P(op)) if op == "+" || op == "-" => { self.i += 1; minus = op == "-"; } _ => break }
        }
        Ok(if terms.len() == 1 && !terms[0].0 { terms.pop().unwrap().1 } else { Operand::Sum(terms) })
    }
    fn operand(&mut self) -> Result<Operand, String> {
        match self.peek().cloned() {
            Some(F::Num(n)) => { self.i += 1; Ok(Operand::Int(n)) }
            Some(F::P(m)) if m == "-" && matches!(self.t.get(self.i + 1), Some(F::Num(_))) => {
                let Some(F::Num(n)) = self.t.get(self.i + 1).cloned() else { unreachable!() };
                self.i += 2;
                Ok(Operand::Int(-n))
            }
            Some(F::Name(n)) if ["forall", "exists", "all", "any", "some"].contains(&n.as_str()) =>
                Err(format!("`{}` is a quantifier, which a law does not hold: a rule speaks of the parameters of ONE action — {}", n, CLOSED)),
            // RFC 0014: `old(left(g))` — the state as it was when the action began
            Some(F::Name(n)) if n == "old" && matches!(self.t.get(self.i + 1), Some(F::P(o)) if o == "(") => {
                if !self.old { return Err("`old(…)` is read in an `effect` only: it is the state as it was when the action began".to_string()); }
                let shape = (self.t.get(self.i + 2).cloned(), self.t.get(self.i + 3).cloned(), self.t.get(self.i + 4).cloned(), self.t.get(self.i + 5).cloned(), self.t.get(self.i + 6).cloned());
                let (Some(F::Name(s)), Some(F::P(o)), Some(F::Name(arg)), Some(F::P(c1)), Some(F::P(c2))) = shape else {
                    return Err("`old(` is followed by ONE state of a parameter of the action and `)`: `old(left(g))`".to_string());
                };
                if o != "(" || c1 != ")" || c2 != ")" { return Err("`old(…)` holds one state of one parameter: `old(left(g))`".to_string()); }
                self.i += 7;
                Ok(Operand::State(format!("{}{}", OLD, s), arg))
            }
            Some(F::Name(n)) => {
                self.i += 1;
                if self.punct("(") {
                    let (Some(F::Name(arg)), Some(F::P(close))) = (self.t.get(self.i + 1).cloned(), self.t.get(self.i + 2).cloned()) else {
                        return Err(format!("`{}(` is followed by ONE parameter of the action and `)`: `{}(h)` — {}", n, n, CLOSED));
                    };
                    if close != ")" { return Err(format!("`{}(…)` takes one parameter: a state is a fact about one entity — {}", n, CLOSED)); }
                    self.i += 3;
                    Ok(Operand::State(n, arg))
                } else { Ok(Operand::Param(n)) }
            }
            Some(F::Text(_)) => Err(format!("a string is compared with nothing in a law: a state is `Bool` or `Int` — write the fact as a `Bool` state (`state frozen(Holder): Bool`) — {}", CLOSED)),
            Some(F::P(p)) => Err(format!("`{}` does not start a condition — {}", p, CLOSED)),
            None => Err(format!("the condition stops short — {}", CLOSED)),
        }
    }
}

/// The body of a `define` read of another entity (`p`), and, under `old(…)`, of the states as they were.
fn rename_operand(o: &Operand, p: &str, was: bool) -> Operand {
    match o {
        Operand::State(s, _) => Operand::State(if was && !s.starts_with(OLD) { format!("{}{}", OLD, s) } else { s.clone() }, p.to_string()),
        Operand::Sum(ts) => Operand::Sum(ts.iter().map(|(m, t)| (*m, rename_operand(t, p, was))).collect()),
        other => other.clone(),
    }
}

fn rename_cond(c: &Cond, p: &str, was: bool) -> Cond {
    match c {
        Cond::Not(a) => Cond::Not(Box::new(rename_cond(a, p, was))),
        Cond::And(a, b) => Cond::And(Box::new(rename_cond(a, p, was)), Box::new(rename_cond(b, p, was))),
        Cond::Or(a, b) => Cond::Or(Box::new(rename_cond(a, p, was)), Box::new(rename_cond(b, p, was))),
        Cond::Holds(s, _) => Cond::Holds(if was && !s.starts_with(OLD) { format!("{}{}", OLD, s) } else { s.clone() }, p.to_string()),
        Cond::Cmp(l, op, r) => Cond::Cmp(rename_operand(l, p, was), op.clone(), rename_operand(r, p, was)),
    }
}

/// `Action(p, q): condition` → the formal reading, or what is wrong with it.
fn parse_requires(toks: &[F], line: usize, raw: &str, defines: &[Define], old: bool) -> Result<Formal, String> {
    let colon = toks.iter().position(|t| *t == F::P(":".to_string()));
    let (Some(F::Name(action)), Some(colon)) = (toks.first().cloned(), colon) else {
        return Err("`requires` is `requires Action(params): condition` — the `:` separates the action from what it needs: `requires Payment(h, n): not frozen(h)`".to_string());
    };
    let mut params = Vec::new();
    if toks.get(1) != Some(&F::P("(".to_string())) || toks.get(colon - 1) != Some(&F::P(")".to_string())) {
        return Err(format!("the action of a `requires` carries its parameters: `requires {}(h, n): …`", action));
    }
    for t in &toks[2..colon - 1] {
        match t { F::Name(p) => params.push(p.clone()), F::P(c) if c == "," => {}, _ => return Err(format!("the parameters of `{}` are names: `{}(h, n)`", action, action)) }
    }
    let mut p = CondParser { t: &toks[colon + 1..], i: 0, defines, old };
    let cond = p.or()?;
    if let Some(rest) = p.peek() {
        let what = match rest { F::Name(n) => format!("`{}`", n), F::P(x) => format!("`{}`", x), F::Num(n) => format!("`{}`", n), F::Text(_) => "a string".to_string() };
        if matches!(rest, F::P(x) if x == "(") {
            if let Some(F::Name(f)) = p.t.get(p.i.saturating_sub(1)) { return Err(format!("`{}` is called like a function, which a law does not hold — {}", f, CLOSED)); }
        }
        return Err(format!("{} does not continue a condition — {}", what, CLOSED));
    }
    let text = raw.split_once(':').map(|(_, c)| c.split("//").next().unwrap_or("").trim().to_string()).unwrap_or_default();
    Ok(Formal { action, params, cond, text, line })
}

/// The formal lines of a law against its own declarations (E0133).
fn check_formal(law: &Law, file: &str) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = Vec::new();
    let entity = |n: &str| law.entities.iter().any(|e| e.name == n);
    for s in &law.states {
        let at = |m: String| ("law_requires_unknown", format!("{}:{}: {}", file, s.line, m));
        if !entity(&s.entity) { out.push(at(format!("the state `{}` is about `{}`, which the law does not declare — add `entity {} \"…\"` (ask the owner of the law)", s.name, s.entity, s.entity))); }
        if s.ty != "Bool" && s.ty != "Int" { out.push(at(format!("the state `{}` is `{}`: a state of the law is `Bool` or `Int`", s.name, s.ty))); }
    }
    for a in &law.actions {
        for (p, t) in &a.params {
            if !entity(t) && !["Int", "String", "Bool"].contains(&t.as_str()) {
                out.push(("law_requires_unknown", format!("{}:{}: the parameter `{}` of the action `{}` is a `{}`, which the law does not declare — a parameter is an entity of the law, `Int`, `String` or `Bool`; add `entity {} \"…\"` if it is a thing the law speaks of", file, a.line, p, a.name, t, t)));
            }
        }
    }
    // an `always` is judged like a `requires` over one parameter: the
    // entity its states speak of
    let mut readings: Vec<(&Rule, &Formal, Option<ActionDecl>)> = Vec::new();
    for r in &law.rules {
        if let Some(f) = &r.requires { readings.push((r, f, law.actions.iter().find(|a| a.name == f.action).cloned())); }
        for f in &r.effects { readings.push((r, f, law.actions.iter().find(|a| a.name == f.action).cloned())); }
        if let Some(f) = &r.always {
            let mut used: Vec<String> = Vec::new();
            cond_states(&f.cond, &mut used);
            match used.iter().find_map(|st| law.states.iter().find(|d| &d.name == st)) {
                Some(first) => readings.push((r, f, Some(ActionDecl { name: "always".to_string(), params: vec![(f.params[0].clone(), first.entity.clone())], definition: String::new(), line: f.line }))),
                None => out.push(("law_requires_unknown", format!("{}:{}: the rule \"{}\": `always {}: {}` speaks of no state the law declares — an `always` says what holds of a state: add `state …(…): Int \"…\"` (ask the owner of the law)", file, f.line, r.id, f.params[0], f.text))),
            }
        }
    }
    // RFC 0014: `initially` is judged like an `always`; a `define` like a condition over its one parameter
    let nowhere = Rule { id: String::new(), text: String::new(), about: Vec::new(), source: String::new(), owner: String::new(), law: String::new(), requires: None, always: None, effects: Vec::new() };
    let define_formals: Vec<(Formal, ActionDecl)> = law.defines.iter().map(|d| {
        let cond = d.cond.clone().unwrap_or_else(|| Cond::Cmp(d.sum.clone().unwrap_or(Operand::Int(0)), "==".to_string(), Operand::Int(0)));
        (Formal { action: String::new(), params: vec![d.param.clone()], cond, text: d.text.clone(), line: d.line },
         ActionDecl { name: format!("define {}", d.name), params: vec![(d.param.clone(), d.entity.clone())], definition: String::new(), line: d.line })
    }).collect();
    for (f, a) in &define_formals {
        if !entity(&a.params[0].1) { out.push(("law_requires_unknown", format!("{}:{}: `{}` is about `{}`, which the law does not declare — add `entity {} \"…\"`", file, f.line, a.name, a.params[0].1, a.params[0].1))); }
        readings.push((&nowhere, f, Some(a.clone())));
    }
    for f in &law.initially {
        let mut used: Vec<String> = Vec::new();
        cond_states(&f.cond, &mut used);
        match used.iter().find_map(|st| law.states.iter().find(|d| &d.name == st)) {
            Some(first) => readings.push((&nowhere, f, Some(ActionDecl { name: "initially".to_string(), params: vec![(f.params[0].clone(), first.entity.clone())], definition: String::new(), line: f.line }))),
            None => out.push(("law_requires_unknown", format!("{}:{}: `initially {}: {}` speaks of no state the law declares", file, f.line, f.params[0], f.text))),
        }
    }
    for (r, f, action) in &readings {
        let at = |m: String| ("law_requires_unknown", if r.id.is_empty() { format!("{}:{}: {}", file, f.line, m) } else { format!("{}:{}: the rule \"{}\": {}", file, f.line, r.id, m) });
        let Some(action) = action else {
            out.push(at(format!("`requires {}(…)` names an action the law does not declare — add `action {}({}) \"…\"` (ask the owner of the law)", f.action, f.action, f.params.iter().map(|p| format!("{}: …", p)).collect::<Vec<_>>().join(", "))));
            continue;
        };
        let signature = format!("{}({})", action.name, action.params.iter().map(|(p, t)| format!("{}: {}", p, t)).collect::<Vec<_>>().join(", "));
        if action.params.len() != f.params.len() {
            out.push(at(format!("`requires {}({})` gives {} parameter(s), the action is `{}`", f.action, f.params.join(", "), f.params.len(), signature)));
            continue;
        }
        // the names of the `requires` bind by position to the action's types
        let ty = |p: &str| f.params.iter().position(|x| x == p).map(|i| action.params[i].1.clone());
        let mut problems: Vec<String> = Vec::new();
        fn walk(c: &Cond, f: &mut dyn FnMut(&Cond)) {
            f(c);
            match c { Cond::Not(a) => walk(a, f), Cond::And(a, b) | Cond::Or(a, b) => { walk(a, f); walk(b, f); } _ => {} }
        }
        let state_of = |s: &str, p: &str, want: &str, problems: &mut Vec<String>| {
            let s = s.strip_prefix(OLD).unwrap_or(s);
            let Some(decl) = law.states.iter().find(|d| d.name == s) else {
                problems.push(format!("`{}(…)` is not a state of the law — add `state {}(…): {} \"…\"` (ask the owner of the law)", s, s, want));
                return;
            };
            match ty(p) {
                None => problems.push(format!("`{}` in `{}({})` is not a parameter of `{}`", p, s, p, signature)),
                Some(t) if t != decl.entity => problems.push(format!("`{}({})`: `{}` is a state of a {}, and `{}` is a {} in `{}`", s, p, s, decl.entity, p, t, signature)),
                _ => {}
            }
            if decl.ty != want {
                problems.push(if want == "Bool" { format!("`{}({})` stands alone as a condition, and `{}` is an Int state: compare it (`{}({}) < 100`)", s, p, s, s, p) }
                              else { format!("`{}({})` is compared, and `{}` is a Bool state: write `{}({})` or `not {}({})`", s, p, s, s, p, s, p) });
            }
        };
        walk(&f.cond, &mut |c| match c {
            Cond::Holds(s, p) => state_of(s, p, "Bool", &mut problems),
            Cond::Cmp(l, op, r) => {
                for o in l.leaves().into_iter().chain(if op == "bare" { vec![] } else { r.leaves() }) {
                    match o {
                        Operand::Sum(_) => {}
                        Operand::State(s, p) => state_of(s, p, "Int", &mut problems),
                        Operand::Param(p) => match ty(p) {
                            None => problems.push(format!("`{}` is not a parameter of `{}`", p, signature)),
                            Some(t) if t != "Int" => problems.push(format!("`{}` is a {} in `{}`: a comparison is between Int values — a fact about `{}` is a state (`state …({}): Bool`)", p, t, signature, p, t)),
                            _ => {}
                        },
                        Operand::Int(_) => {}
                    }
                }
                if op == "bare" && !matches!(l, Operand::Param(p) if ty(p).is_none()) && problems.is_empty() {
                    problems.push("a parameter or a number alone is not a condition: compare it (`n > 0`)".to_string());
                }
            }
            _ => {}
        });
        problems.dedup();
        for p in problems { out.push(at(p)); }
    }
    out
}

/// Reads one `.law` file. A law names no code: its words are `law`, `term`,
/// `entity`, `state`, `action`, `rule`, and under a rule `about`, `source`,
/// `owner`, `requires`.
pub fn parse(file: &str, text: &str) -> (Law, Vec<String>) {
    let (law, errors, _) = parse_all(file, text);
    (law, errors)
}

/// `parse`, with what the formal part gets wrong: (kind, message).
pub fn parse_all(file: &str, text: &str) -> (Law, Vec<String>, Vec<(&'static str, String)>) {
    let (law, errors, mut formal) = parse_text(file, text);
    formal.extend(check_formal(&law, file));
    (law, errors, formal)
}

/// One law as written; its formal part is judged by the caller, who knows
/// what the laws it uses let it see (RFC 0008).
fn parse_text(file: &str, text: &str) -> (Law, Vec<String>, Vec<(&'static str, String)>) {
    let mut law = Law { name: String::new(), file: file.to_string(), terms: Vec::new(), rules: Vec::new(), entities: Vec::new(), states: Vec::new(), actions: Vec::new(), defines: Vec::new(), initially: Vec::new(), uses: Vec::new(), exported: BTreeSet::new() };
    let mut errors = Vec::new();
    let mut formal: Vec<(&'static str, String)> = Vec::new();
    // the declaration a definition on the next line belongs to
    #[derive(PartialEq)]
    enum Last { None, State, Action }
    let mut last = Last::None;
    // RFC 0014: a line that starts with `and` or `or` continues the formal line above it
    let mut joined: Vec<String> = Vec::new();
    let mut open: Option<usize> = None;
    for raw in text.lines() {
        let first = raw.split_whitespace().next().unwrap_or("");
        let formal = ["requires", "always", "effect", "initially", "define"].contains(&first);
        if let (Some(i), true) = (open, first == "and" || first == "or") {
            let head = joined[i].split("//").next().unwrap_or("").trim_end().to_string();
            joined[i] = format!("{} {}", head, raw.trim());
            joined.push(String::new());
            continue;
        }
        // a comment between the lines of a condition does not end it
        if first.starts_with("//") && open.is_some() { joined.push(raw.to_string()); continue; }
        open = formal.then_some(joined.len());
        joined.push(raw.to_string());
    }
    for (n, line) in joined.iter().map(|l| l.as_str()).enumerate() {
        let defines: Vec<Define> = law.defines.clone();
        let at = |m: String| format!("{}:{}: {}", file, n + 1, m);
        // RFC 0008: `export` before `entity`, `state` or `term` — other laws may name it
        let (line, export) = match line.trim_start().strip_prefix("export").filter(|r| r.starts_with(char::is_whitespace)) {
            Some(rest) => {
                let word = rest.split_whitespace().next().unwrap_or("");
                if !["entity", "state", "term"].contains(&word) {
                    errors.push(at(format!("`export` stands before `entity`, `state` or `term`{} — what a law lets other laws name is a thing, a fact or a word", match word { "action" => ": an action is realized by its own module, and no other law names it", "rule" => ": a rule belongs to its law", _ => "" })));
                    continue;
                }
                (rest, true)
            }
            None => (line, false),
        };
        if export {
            let name = line.split_whitespace().nth(1).unwrap_or("").split('(').next().unwrap_or("").to_string();
            if !name.is_empty() { law.exported.insert(name); }
        }
        let first = line.split_whitespace().next().unwrap_or("");
        if ["entity", "state", "action", "requires", "always", "effect", "initially", "define"].contains(&first) || (line.trim_start().starts_with('"') && last != Last::None) {
            let ft = match formal_tokens(line) { Ok(t) => t, Err(m) => { errors.push(at(m)); continue; } };
            let texts: Vec<String> = ft.iter().filter_map(|t| if let F::Text(s) = t { Some(s.clone()) } else { None }).collect();
            let def = texts.first().cloned().unwrap_or_default();
            if line.trim_start().starts_with('"') {
                // a definition on its own line, under what it defines
                match last {
                    Last::State => if let Some(s) = law.states.last_mut() { if s.definition.is_empty() { s.definition = def; } },
                    Last::Action => if let Some(a) = law.actions.last_mut() { if a.definition.is_empty() { a.definition = def; } },
                    Last::None => {}
                }
                continue;
            }
            last = Last::None;
            let name = match ft.get(1) { Some(F::Name(s)) => s.clone(), _ => String::new() };
            let taken = law.terms.iter().chain(law.entities.iter()).any(|t| t.name == name) || law.states.iter().any(|s| s.name == name) || law.actions.iter().any(|a| a.name == name) || law.defines.iter().any(|d| d.name == name);
            match first {
                "entity" => {
                    if name.is_empty() || def.trim().is_empty() { errors.push(at("an entity is a name and its definition in one sentence: `entity Holder \"Whoever holds units of the fund.\"`".to_string())); }
                    else if taken { errors.push(at(format!("`{}` is declared twice", name))); }
                    else { law.entities.push(Term { name, definition: def }); }
                }
                "state" => {
                    // state name ( Entity ) : Type "…"
                    let shape = (ft.get(2), ft.get(3), ft.get(4), ft.get(5), ft.get(6));
                    match shape {
                        (Some(F::P(o)), Some(F::Name(entity)), Some(F::P(c)), Some(F::P(colon)), Some(F::Name(ty))) if o == "(" && c == ")" && colon == ":" && !name.is_empty() => {
                            if taken { errors.push(at(format!("`{}` is declared twice", name))); }
                            else { law.states.push(StateDecl { name, entity: entity.clone(), ty: ty.clone(), definition: def, line: n + 1 }); last = Last::State; }
                        }
                        _ => errors.push(at("a state is a fact about one entity: `state frozen(Holder): Bool \"The holder is under an asset freeze.\"` (its type is `Bool` or `Int`)".to_string())),
                    }
                }
                "action" => {
                    let close = ft.iter().position(|t| *t == F::P(")".to_string()));
                    if name.is_empty() || ft.get(2) != Some(&F::P("(".to_string())) || close.is_none() {
                        errors.push(at("an action is a name and its parameters: `action Payment(h: Holder, n: Int) \"Cash paid to a holder.\"`".to_string()));
                        continue;
                    }
                    let inside = &ft[3..close.unwrap_or(3)];
                    let mut params = Vec::new();
                    let mut ok = true;
                    for part in inside.split(|t| *t == F::P(",".to_string())) {
                        match part {
                            [F::Name(p), F::P(colon), F::Name(t)] if colon == ":" => params.push((p.clone(), t.clone())),
                            [] if inside.is_empty() => {}
                            _ => ok = false,
                        }
                    }
                    if !ok { errors.push(at(format!("each parameter of an action is `name: Type`: `action {}(h: Holder, n: Int)`", name))); }
                    else if taken { errors.push(at(format!("`{}` is declared twice", name))); }
                    else { law.actions.push(ActionDecl { name, params, definition: def, line: n + 1 }); last = Last::Action; }
                }
                // RFC 0014: define name(p: Entity): Bool = condition   |   : Int = sum
                "define" => {
                    const SHAPE: &str = "a `define` is a fact made of other facts: `define over(g: Game): Bool = you_won(g) or bot_won(g)` (or `: Int = a(g) + b(g)`)";
                    let shape = (ft.get(2), ft.get(3), ft.get(4), ft.get(5), ft.get(6), ft.get(7), ft.get(8), ft.get(9));
                    let (Some(F::P(o)), Some(F::Name(param)), Some(F::P(c1)), Some(F::Name(entity)), Some(F::P(c)), Some(F::P(c2)), Some(F::Name(ty)), Some(F::P(eq))) = shape else {
                        formal.push(("law_condition", at(SHAPE.to_string())));
                        continue;
                    };
                    if o != "(" || c1 != ":" || c != ")" || c2 != ":" || eq != "=" || name.is_empty() { formal.push(("law_condition", at(SHAPE.to_string()))); continue; }
                    if taken { errors.push(at(format!("`{}` is declared twice", name))); continue; }
                    let text = line.split_once('=').map(|(_, c)| c.split("//").next().unwrap_or("").trim().to_string()).unwrap_or_default();
                    let mut p = CondParser { t: &ft[10..], i: 0, defines: &defines, old: false };
                    // it reads what is declared above it: itself is not, so a `define` cannot turn in a circle
                    let reads_itself = ft[10..].iter().any(|t| matches!(t, F::Name(x) if x == &name));
                    if reads_itself { formal.push(("law_condition", at(format!("the `define` of `{}` reads `{}`: a `define` reads the states and the `define`s declared above it, never itself", name, name)))); continue; }
                    let made = match ty.as_str() {
                        "Bool" => p.or().map(|c| (Some(c), None)),
                        "Int" => p.sum().map(|o| (None, Some(o))),
                        other => Err(format!("`{}` is defined as `{}`: a fact of the law is `Bool` or `Int`", name, other)),
                    };
                    match made {
                        Ok((cond, sum)) if p.peek().is_none() => law.defines.push(Define { name, param: param.clone(), entity: entity.clone(), ty: ty.clone(), cond, sum, text, line: n + 1 }),
                        Ok(_) => formal.push(("law_condition", at(format!("the `define` of `{}` does not end where it should — {}", name, CLOSED)))),
                        Err(m) => formal.push(("law_condition", at(format!("the `define` of `{}`: {}", name, m)))),
                    }
                }
                // RFC 0014: initially <var> : <condition>
                "initially" => {
                    let (Some(F::Name(var)), Some(F::P(colon))) = (ft.get(1).cloned(), ft.get(2).cloned()) else {
                        formal.push(("law_condition", at("`initially` names the entity it speaks of, then what holds of one nothing has touched: `initially g: left(g) == 21`".to_string())));
                        continue;
                    };
                    if colon != ":" { formal.push(("law_condition", at(format!("`initially {}` is followed by `:` and what holds: `initially {}: left({}) == 21`", var, var, var)))); continue; }
                    let mut p = CondParser { t: &ft[3..], i: 0, defines: &defines, old: false };
                    match p.or() {
                        Ok(cond) if p.peek().is_none() => {
                            let text = line.trim_start().strip_prefix("initially").unwrap_or("").split("//").next().unwrap_or("").trim().to_string();
                            law.initially.push(Formal { action: String::new(), params: vec![var], cond, text, line: n + 1 });
                        }
                        Ok(_) => formal.push(("law_condition", at(format!("the condition of `initially` does not end where it should — {}", CLOSED)))),
                        Err(m) => formal.push(("law_condition", at(format!("`initially`: {}", m)))),
                    }
                }
                // RFC 0014: effect Action(params): condition, which may read old(state(p))
                "effect" => {
                    let Some(rule) = law.rules.last_mut() else {
                        errors.push(at("`effect` belongs to a rule: write it under a `rule` line".to_string()));
                        continue;
                    };
                    let raw = line.trim_start().strip_prefix("effect").unwrap_or("");
                    match parse_requires(&ft[1..], n + 1, raw, &defines, true) {
                        Ok(f) if rule.effects.iter().any(|e| e.action == f.action) => errors.push(at(format!("the rule \"{}\" has two `effect` of `{}`: join them with `and`, or write two rules", rule.id, f.action))),
                        Ok(f) => rule.effects.push(f),
                        Err(m) => formal.push(("law_condition", at(format!("the rule \"{}\": {}", rule.id, m.replace("`requires` is `requires Action(params): condition` — the `:` separates the action from what it needs: `requires Payment(h, n): not frozen(h)`", "`effect` is `effect Action(params): condition` — what holds when the action has happened: `effect Move(g, n): left(g) == old(left(g)) - n`").replace("the action of a `requires`", "the action of an `effect`").replace("`requires ", "`effect "))))),
                    }
                }
                "always" => {
                    let Some(rule) = law.rules.last_mut() else {
                        errors.push(at("`always` belongs to a rule: write it under a `rule` line".to_string()));
                        continue;
                    };
                    if rule.always.is_some() { errors.push(at(format!("the rule \"{}\" has two `always`: join them with `and`, or write two rules", rule.id))); continue; }
                    // always <var> : <condition>
                    let (Some(F::Name(var)), Some(F::P(colon))) = (ft.get(1).cloned(), ft.get(2).cloned()) else {
                        formal.push(("law_condition", at(format!("the rule \"{}\": `always` names the entity it speaks of, then what holds of it: `always p: refunded(p) <= captured(p)`", rule.id))));
                        continue;
                    };
                    if colon != ":" {
                        formal.push(("law_condition", at(format!("the rule \"{}\": `always {}` is followed by `:` and what holds: `always {}: refunded({}) <= captured({})`", rule.id, var, var, var, var))));
                        continue;
                    }
                    let mut p = CondParser { t: &ft[3..], i: 0, defines: &defines, old: false };
                    match p.or() {
                        Ok(cond) if p.peek().is_none() => {
                            let text = line.trim_start().strip_prefix("always").unwrap_or("").split("//").next().unwrap_or("").trim().to_string();
                            rule.always = Some(Formal { action: String::new(), params: vec![var], cond, text, line: n + 1 });
                        }
                        Ok(_) => formal.push(("law_condition", at(format!("the rule \"{}\": the condition of `always` does not end where it should — {}", rule.id, CLOSED)))),
                        Err(m) => formal.push(("law_condition", at(format!("the rule \"{}\": {}", rule.id, m)))),
                    }
                }
                _ => {
                    let Some(rule) = law.rules.last_mut() else {
                        errors.push(at("`requires` belongs to a rule: write it under a `rule` line".to_string()));
                        continue;
                    };
                    if rule.requires.is_some() { errors.push(at(format!("the rule \"{}\" has two `requires`: a rule has one formal reading — join them with `and`, or write two rules", rule.id))); continue; }
                    let raw = line.trim_start().strip_prefix("requires").unwrap_or("");
                    match parse_requires(&ft[1..], n + 1, raw, &defines, false) {
                        Ok(f) => rule.requires = Some(f),
                        Err(m) => formal.push(("law_condition", at(format!("the rule \"{}\": {}", rule.id, m)))),
                    }
                }
            }
            continue;
        }
        last = Last::None;
        let toks = match tokens(line) { Ok(t) => t, Err(m) => { errors.push(at(m)); continue; } };
        let Some(Tok::Word(head)) = toks.first() else {
            if !toks.is_empty() { errors.push(at("a line of a law starts with `law`, `term`, `rule`, `about`, `source` or `owner`".to_string())); }
            continue;
        };
        let strs: Vec<&String> = toks[1..].iter().filter_map(|t| if let Tok::Str(s) = t { Some(s) } else { None }).collect();
        let names: Vec<&String> = toks[1..].iter().filter_map(|t| if let Tok::Word(s) = t { Some(s) } else { None }).collect();
        match head.as_str() {
            "law" => match (names.first(), law.name.is_empty()) {
                (Some(name), true) => law.name = (*name).clone(),
                (Some(_), false) => errors.push(at("a file holds one law: a second `law` line".to_string())),
                (None, _) => errors.push(at("`law` is followed by its name: `law Sanctions`".to_string())),
            },
            "uses" => match names.first() {
                Some(name) if strs.is_empty() && names.len() == 1 => {
                    if !law.uses.iter().any(|(u, _)| u == *name) { law.uses.push(((*name).clone(), n + 1)); }
                }
                _ => errors.push(at("`uses` is followed by the name of one law of the project: `uses Account` (one line per law used)".to_string())),
            },
            "term" => match (names.first(), strs.first()) {
                (Some(name), Some(def)) if !def.trim().is_empty() => {
                    if law.terms.iter().any(|t| &t.name == *name) { errors.push(at(format!("the term `{}` is declared twice", name))); }
                    else { law.terms.push(Term { name: (*name).clone(), definition: (*def).clone() }); }
                }
                _ => errors.push(at("a term is a name and its definition in one sentence: `term Porteur \"Celui qui détient des parts.\"`".to_string())),
            },
            "rule" => match (strs.first(), strs.get(1)) {
                (Some(id), Some(text)) if !id.trim().is_empty() && !text.trim().is_empty() => {
                    if law.rules.iter().any(|r| &r.id == *id) { errors.push(at(format!("the rule \"{}\" is declared twice", id))); }
                    else { law.rules.push(Rule { id: (*id).clone(), text: (*text).clone(), about: Vec::new(), source: String::new(), owner: String::new(), law: String::new(), requires: None, always: None, effects: Vec::new() }); }
                }
                _ => errors.push(at("a rule is an identifier and a sentence: `rule \"SAN-02\" \"Aucun paiement vers un porteur bloqué\"`".to_string())),
            },
            "about" | "source" | "owner" => {
                let Some(rule) = law.rules.last_mut() else {
                    errors.push(at(format!("`{}` belongs to a rule: write it under a `rule` line", head)));
                    continue;
                };
                match head.as_str() {
                    "about" if !names.is_empty() => rule.about.extend(names.iter().map(|s| (*s).clone())),
                    "source" if !strs.is_empty() => rule.source = strs[0].clone(),
                    "owner" if !strs.is_empty() => rule.owner = strs[0].clone(),
                    "about" => errors.push(at("`about` lists the terms the rule speaks of: `about Paiement, Porteur`".to_string())),
                    _ => errors.push(at(format!("`{}` is followed by a string: `{} \"…\"`", head, head))),
                }
            }
            other => errors.push(at(format!("`{}` is not a word of a law — a law has `law`, `uses`, `term`, `entity`, `state`, `action`, `rule` (`export` before the first three), and under a rule `about`, `source`, `owner`, `requires`, `always`, `effect`; outside a rule `define` and `initially`; it names no cell, no handler and no test", other))),
        }
    }
    if law.name.is_empty() { errors.push(format!("{}: the file does not name its law: start it with `law Name`", file)); }
    let name = law.name.clone();
    for r in law.rules.iter_mut() { r.law = name.clone(); }
    (law, errors, formal)
}

/// The laws `[law] files = […]` of soma.toml names, read beside it.
pub fn load(manifest: Option<&crate::pkg::manifest::Manifest>, root: &Path) -> Loaded {
    let mut out = Loaded::default();
    let Some(m) = manifest else { return out };
    for file in &m.law.files {
        match std::fs::read_to_string(root.join(file)) {
            Ok(text) => {
                let (law, errors, formal) = parse_text(file, &text);
                out.errors.extend(errors);
                out.formal_errors.extend(formal);
                out.laws.push(law);
                out.files.push((file.clone(), text));
            }
            Err(e) => out.errors.push(format!("{}: the law soma.toml names cannot be read ({})", file, e)),
        }
    }
    // RFC 0008: what each law owns, uses and may see — then its formal part,
    // read with what the laws it uses export
    out.modules = out.laws.iter().any(|l| !l.uses.is_empty() || !l.exported.is_empty());
    let (errors, warnings) = modules(&out.laws, out.modules, crate::pkg::manifest::Manifest::edition_of(Some(m)).as_str() >= "2028", m.modules.rules.unwrap_or(50));
    out.formal_errors.extend(errors);
    out.warnings.extend(warnings);
    for law in &out.laws {
        if !out.modules { out.formal_errors.extend(check_formal(law, &law.file)); continue; }
        // every symbol of the other laws is in sight here: what is not visible is said by `modules`
        let mut seen = law.clone();
        for other in out.laws.iter().filter(|o| o.file != law.file) {
            seen.entities.extend(other.entities.iter().filter(|e| !law.entities.iter().any(|x| x.name == e.name)).cloned());
            seen.states.extend(other.states.iter().filter(|e| !law.states.iter().any(|x| x.name == e.name)).cloned());
            seen.actions.extend(other.actions.iter().filter(|e| !law.actions.iter().any(|x| x.name == e.name)).cloned());
        }
        out.formal_errors.extend(check_formal(&seen, &law.file));
    }
    // the decisions of the owner (RFC 0006): held by law.lock like a law
    if let Some(rel) = decisions_path(Some(m)) {
        if let Ok(text) = std::fs::read_to_string(root.join(&rel)) {
            match toml::from_str::<Decisions>(&text) {
                Ok(d) => out.decisions = d.decision,
                Err(e) => out.errors.push(format!("{}: the decisions of the owner of the law do not read ({}) — each is `[[decision]]` with `question`, `answer`, `by`, `date`, `fact`", rel, e.to_string().lines().next().unwrap_or(""))),
            }
            out.decisions_file = Some((rel, text));
        }
    }
    // across the laws of the program: one identifier, one rule; one name, one term
    let mut seen_rules: BTreeMap<String, String> = BTreeMap::new();
    let mut terms: BTreeSet<String> = BTreeSet::new();
    for law in &out.laws {
        for t in &law.terms { terms.insert(t.name.clone()); }
        // an entity, a state and an action are terms: `about` may name them
        for t in &law.entities { terms.insert(t.name.clone()); }
        for s in &law.states { terms.insert(s.name.clone()); }
        for a in &law.actions { terms.insert(a.name.clone()); }
        for r in &law.rules {
            if let Some(other) = seen_rules.insert(r.id.clone(), law.file.clone()) {
                if other != law.file { out.errors.push(format!("{}: the rule \"{}\" is also declared in {}", law.file, r.id, other)); }
            }
        }
    }
    for law in &out.laws {
        for r in &law.rules {
            for t in &r.about {
                if !terms.contains(t) { out.errors.push(format!("{}: the rule \"{}\" is about `{}`, a term no law of the program declares — add `term {} \"…\"`", law.file, r.id, t, t)); }
            }
        }
    }
    out
}

/// What a law declares: (name, kind, how it is written — two declarations
/// are the same when this is).
fn symbols(law: &Law) -> Vec<(String, &'static str, String)> {
    let mut out: Vec<(String, &'static str, String)> = Vec::new();
    for t in &law.entities { out.push((t.name.clone(), "entity", t.definition.clone())); }
    for t in &law.terms { out.push((t.name.clone(), "term", t.definition.clone())); }
    for s in &law.states { out.push((s.name.clone(), "state", format!("({}): {} {}", s.entity, s.ty, s.definition))); }
    for a in &law.actions { out.push((a.name.clone(), "action", format!("({}) {}", a.params.iter().map(|(p, t)| format!("{}: {}", p, t)).collect::<Vec<_>>().join(", "), a.definition))); }
    out
}

/// The law that owns a symbol: the first to declare it, in the order of soma.toml.
pub fn owner_of<'a>(laws: &'a [Law], name: &str) -> Option<(&'a Law, &'static str)> {
    laws.iter().find_map(|l| symbols(l).into_iter().find(|(n, _, _)| n == name).map(|(_, k, _)| (l, k)))
}

/// The symbols of other laws a law names, and where: (name, where it is named).
fn names_of(law: &Law) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for s in &law.states { out.push((s.entity.clone(), format!("{}:{}: the state `{}`", law.file, s.line, s.name))); }
    for a in &law.actions {
        for (p, t) in &a.params { if !["Int", "String", "Bool"].contains(&t.as_str()) { out.push((t.clone(), format!("{}:{}: the parameter `{}` of the action `{}`", law.file, a.line, p, a.name))); } }
    }
    for r in &law.rules {
        for t in &r.about { out.push((t.clone(), format!("{}: the rule \"{}\" (`about`)", law.file, r.id))); }
        for f in r.requires.iter().chain(r.always.iter()) {
            let mut st = Vec::new();
            cond_states(&f.cond, &mut st);
            for x in st { out.push((x, format!("{}:{}: the rule \"{}\"", law.file, f.line, r.id))); }
        }
    }
    out
}

/// The support of a rule (RFC 0008): the laws that own the symbols it names,
/// with its own — and whether that is only a lower bound: a rule in a
/// sentence that names no symbol of another law may still lean on one.
pub fn support(laws: &[Law], rule: &Rule) -> (Vec<String>, bool) {
    let mut out: Vec<String> = vec![rule.law.clone()];
    let mut names: Vec<String> = rule.about.clone();
    for f in rule.requires.iter().chain(rule.always.iter()) {
        cond_states(&f.cond, &mut names);
        if !f.action.is_empty() { names.push(f.action.clone()); }
    }
    for n in names {
        if let Some((l, _)) = owner_of(laws, &n) { if !out.contains(&l.name) { out.push(l.name.clone()); } }
    }
    let lower = rule.requires.is_none() && rule.always.is_none() && out.len() == 1;
    (out, lower)
}

/// The laws under a law, through `uses`, to the end (itself excluded).
pub fn below(laws: &[Law], name: &str) -> BTreeSet<String> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut todo: Vec<String> = laws.iter().filter(|l| l.name == name).flat_map(|l| l.uses.iter().map(|(u, _)| u.clone())).collect();
    while let Some(x) = todo.pop() {
        if x == name || !seen.insert(x.clone()) { continue; }
        todo.extend(laws.iter().filter(|l| l.name == x).flat_map(|l| l.uses.iter().map(|(u, _)| u.clone())));
    }
    seen
}

/// An order of the laws: each after the laws it uses (a law of a cycle where it falls).
pub fn order(laws: &[Law]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    while out.len() < laws.len() {
        let before = out.len();
        for l in laws {
            if out.contains(&l.name) { continue; }
            if l.uses.iter().all(|(u, _)| out.contains(u) || !laws.iter().any(|x| &x.name == u) || u == &l.name) { out.push(l.name.clone()); }
        }
        if out.len() == before { if let Some(l) = laws.iter().find(|l| !out.contains(&l.name)) { out.push(l.name.clone()); } }
    }
    out
}

/// RFC 0008 — the checks on the laws alone: no skeleton is read. `chosen`:
/// a law says `uses` or `export`; `strict`: edition 2028. (errors, warnings)
fn modules(laws: &[Law], chosen: bool, strict: bool, budget: usize) -> (Vec<(&'static str, String)>, Vec<String>) {
    let mut errors: Vec<(&'static str, String)> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    // one symbol, one owner
    let mut first: BTreeMap<String, (&Law, &'static str, String)> = BTreeMap::new();
    for law in laws {
        for (name, kind, written) in symbols(law) {
            let Some((other, k, w)) = first.get(&name) else { first.insert(name, (law, kind, written)); continue };
            let same = *k == kind && *w == written;
            let said = format!("{}: `{}` is declared by the law `{}` ({}) and again here{} — a symbol has one owner: keep the declaration in `{}`, write `export` before it there, and `uses {}` here",
                law.file, name, other.name, other.file, if same { "" } else if *k != kind { ", as another kind of thing" } else { ", in other words" }, other.name, other.name);
            if chosen || strict { errors.push(("law_owned_twice", said)); }
            else { warnings.push(format!("{}{}", said, NEXT_EDITION)); }
        }
    }
    // `uses`: a law of the project, not itself, no cycle
    for law in laws {
        for (u, line) in &law.uses {
            if u == &law.name { errors.push(("law_uses_unknown", format!("{}:{}: the law `{}` uses itself", law.file, line, u))); }
            else if !laws.iter().any(|l| &l.name == u) {
                errors.push(("law_uses_unknown", format!("{}:{}: `uses {}` names no law of the project — the laws are {} (a law is named by its `law Name` line, and listed in `[law] files` of soma.toml)", law.file, line, u, laws.iter().map(|l| l.name.clone()).collect::<Vec<_>>().join(", "))));
            }
        }
    }
    let mut in_cycle: BTreeSet<String> = BTreeSet::new();
    for law in laws {
        if in_cycle.contains(&law.name) { continue; }
        // a path from this law back to itself
        fn back(laws: &[Law], at: &str, goal: &str, path: &mut Vec<String>, seen: &mut BTreeSet<String>) -> bool {
            for (u, _) in laws.iter().filter(|l| l.name == at).flat_map(|l| l.uses.iter()) {
                if u == at { continue; }
                if u == goal { return true; }
                if !seen.insert(u.clone()) { continue; }
                path.push(u.clone());
                if back(laws, u, goal, path, seen) { return true; }
                path.pop();
            }
            false
        }
        let mut path = vec![law.name.clone()];
        if back(laws, &law.name, &law.name, &mut path, &mut BTreeSet::new()) {
            for p in &path { in_cycle.insert(p.clone()); }
            path.push(law.name.clone());
            errors.push(("law_uses_cycle", format!("{}: the laws use each other in a circle: {} — `uses` has no cycle: what two laws need of each other belongs to one of them, or to a third law that uses both", law.file, path.join(" → "))));
        }
    }
    if chosen {
        for law in laws {
            let own: BTreeSet<String> = symbols(law).into_iter().map(|(n, _, _)| n).collect();
            let mut named: BTreeSet<String> = BTreeSet::new();
            let mut said: BTreeSet<String> = BTreeSet::new();
            for (name, at) in names_of(law) {
                if own.contains(&name) { continue; }
                let Some((other, kind)) = owner_of(laws, &name) else { continue };
                named.insert(other.name.clone());
                if kind == "action" {
                    let m = format!("{} names `{}`, an action of the law `{}` — an action belongs to its own law, and no other law speaks of it: move the rule to {}, or name a state or a term `{}` exports", at, name, other.name, other.file, other.name);
                    if said.insert(m.clone()) { errors.push(("law_foreign_action", m)); }
                    continue;
                }
                let m = if !law.uses.iter().any(|(u, _)| u == &other.name) {
                    format!("{} names `{}`, {} of the law `{}`, which the law `{}` does not use — add `uses {}` under `law {}` (a change of the law: its owner's), or do not name it", at, name, article(kind), other.name, law.name, other.name, law.name)
                } else if !other.exported.contains(&name) {
                    format!("{} names `{}`, {} the law `{}` does not export — write `export {} {}…` in {} (a change of that law: its owner's)", at, name, article(kind), other.name, kind, name, other.file)
                } else { continue };
                if said.insert(m.clone()) { errors.push(("law_not_visible", m)); }
            }
            for r in &law.rules {
                let Some(f) = &r.requires else { continue };
                if own.contains(&f.action) { continue; }
                if let Some((other, "action")) = owner_of(laws, &f.action) {
                    named.insert(other.name.clone());
                    errors.push(("law_foreign_action", format!("{}:{}: the rule \"{}\" requires something of `{}`, an action of the law `{}` — an action is guarded by its own law: move the rule to {}, which may read the states `{}` exports", law.file, f.line, r.id, f.action, other.name, other.file, law.name)));
                }
            }
            for (u, line) in &law.uses {
                if !named.contains(u) && laws.iter().any(|l| &l.name == u) {
                    warnings.push(format!("{}:{}: the law `{}` uses `{}` and names none of its symbols — kept if a sentence of a rule leans on it; a law used for nothing widens what its reader has to read", law.file, line, law.name, u));
                }
            }
        }
    }
    for law in laws {
        if law.rules.len() > budget {
            warnings.push(format!("{}: the law `{}` has {} rules, past the reading budget of {} (`[modules] rules` in soma.toml) — a law one reader cannot hold is split by its owner into laws that use each other", law.file, law.name, law.rules.len(), budget));
        }
    }
    (errors, warnings)
}

fn article(kind: &str) -> String { format!("{} {}", if kind.starts_with(['a', 'e']) { "an" } else { "a" }, kind) }

/// The tests of the project that say which rules they show at work: every
/// `cell test Name under "ID", …` in a `.cell` file beside soma.toml (and
/// in its `tests/` directory). A program and its tests are often separate
/// files (`prod.cell`, `test_passif.cell`): the law is checked on the
/// program, and its tests are found here. (rule -> tests)
pub fn tests_beside(root: &Path) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    for dir in [root.to_path_buf(), root.join("tests")] {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().map_or(false, |x| x == "cell") { files.push(p); }
        }
    }
    files.sort();
    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        for line in text.lines() {
            let line = line.trim_start();
            let Some(rest) = line.strip_prefix("cell test ") else { continue };
            let Some((name, after)) = rest.split_once(" under ") else { continue };
            let head = after.split('{').next().unwrap_or("");
            let Ok(toks) = tokens(head) else { continue };
            for t in toks {
                if let Tok::Str(id) = t {
                    let list = out.entry(id).or_default();
                    if !list.contains(&name.trim().to_string()) { list.push(name.trim().to_string()); }
                }
            }
        }
    }
    out
}

// ── the lock ─────────────────────────────────────────────────────────

fn sha(text: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(text.as_bytes());
    h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

/// `law.lock`: one line per law file, `sha256  file`.
pub fn lock_text(loaded: &Loaded) -> String {
    let mut out = String::from("# The laws this program is under, as they were reviewed. `soma law <file> --lock` rewrites it.\n");
    for (file, text) in &loaded.files { out.push_str(&format!("{}  {}\n", sha(text), file)); }
    if let Some((file, text)) = &loaded.decisions_file { out.push_str(&format!("{}  {}\n", sha(text), file)); }
    out
}

/// The files `law.lock` holds: the laws, and the decisions of their owner.
fn locked_files(loaded: &Loaded) -> Vec<(String, String)> {
    loaded.files.iter().cloned().chain(loaded.decisions_file.iter().cloned()).collect()
}

/// The laws `law.lock` holds that soma.toml no longer names: a program does
/// not leave a law by deleting a line of its manifest (RFC 0003, E0140).
pub fn left_behind(loaded: &Loaded, root: &Path) -> Option<String> {
    let locked = std::fs::read_to_string(root.join("law.lock")).ok()?;
    let files = locked_files(loaded);
    let named: BTreeSet<&str> = files.iter().map(|(f, _)| f.as_str()).collect();
    let gone: Vec<String> = locked.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .filter_map(|l| l.split_once("  ").map(|(_, f)| f.trim().to_string())).filter(|f| !named.contains(f.as_str())).collect();
    if gone.is_empty() { return None; }
    Some(format!("law.lock holds {} that soma.toml no longer names: the program left a law it was reviewed under — restore `[law] files = [{}]` in soma.toml; when the owner of the law has withdrawn it, `soma law <file> --lock` records that",
        gone.iter().map(|f| format!("`{}`", f)).collect::<Vec<_>>().join(", "),
        loaded.files.iter().map(|(f, _)| f.clone()).chain(gone.iter().cloned()).map(|f| format!("\"{}\"", f)).collect::<Vec<_>>().join(", ")))
}

/// `Some(message)` when a `law.lock` exists and the laws differ from it;
/// `None` when they agree. `Err(())` when there is no lock yet.
pub fn against_lock(loaded: &Loaded, root: &Path) -> Result<Option<String>, ()> {
    let Ok(locked) = std::fs::read_to_string(root.join("law.lock")) else { return Err(()) };
    let then: BTreeMap<String, String> = locked.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .filter_map(|l| l.split_once("  ").map(|(h, f)| (f.trim().to_string(), h.trim().to_string()))).collect();
    let now: BTreeMap<String, String> = locked_files(loaded).iter().map(|(f, t)| (f.clone(), sha(t))).collect();
    if then == now { return Ok(None); }
    let mut changed: Vec<String> = Vec::new();
    for (f, h) in &now {
        match then.get(f) {
            None => changed.push(format!("{} (new)", f)),
            Some(old) if old != h => changed.push(format!("{} (changed)", f)),
            _ => {}
        }
    }
    // (a law the lock holds and soma.toml dropped is `left_behind`'s, said once)
    if changed.is_empty() { return Ok(None); }
    Ok(Some(format!("the law differs from law.lock: {} — a change of the law is reviewed by the person who owns it, then `soma law <file> --lock` records it", changed.join(", "))))
}

// ── the program against the law ──────────────────────────────────────

#[derive(Debug, Clone)]
pub struct Issue {
    pub kind: &'static str,
    pub message: String,
    pub span: Span,
    pub warning: bool,
}

/// A signal of the program that realizes a term of the law.
#[derive(Debug, Clone)]
pub struct Realization {
    pub cell: String,
    pub signal: String,
    pub terms: Vec<String>,
    /// rules a `require … under` in its handler (or in a helper of its cell
    /// it calls) serves
    pub checked: BTreeSet<String>,
    /// rules a statement `under "ID"` in a branch of its handler handles
    pub handled: BTreeSet<String>,
    /// rules its frame serves by a guarded edge
    pub proved: BTreeSet<String>,
    pub exempt: Vec<(String, String)>,
    /// RFC 0003: the actions of the law this signal is bound to (`realizes A(args)`)
    pub bindings: Vec<(String, Vec<String>)>,
    /// the signal has no body yet: what it does not serve is owed, not forgotten
    pub hole: bool,
    pub span: Span,
}

/// A rule in a sentence a hole will have to serve: an open obligation of the
/// flesh — counted and listed, and no error while the signal has no body.
#[derive(Debug, Clone)]
pub struct Owed {
    pub rule: String,
    /// the rule's sentence, and its source when it has one
    pub text: String,
    pub signal: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct RuleStatus {
    pub rule: Rule,
    /// `Cell.signal` and how: "proved" | "checked" | "handled"
    pub served: Vec<(String, &'static str)>,
    pub exempt: Vec<(String, String)>,
    /// signals that realize a term of the rule and neither serve it nor are exempt
    pub missing: Vec<String>,
    pub tests: Vec<String>,
    /// test -> "passes" | "fails" | "not run" (set by `soma law`, which runs them)
    pub results: BTreeMap<String, &'static str>,
    /// (trace, what it shows): a refutation the project keeps that still refutes the rule
    pub refuted_by: Vec<(String, String)>,
    /// traces kept for this rule that no longer refute it
    pub stale_refutations: Vec<String>,
    /// signals with no body yet that a state of the rule is read through:
    /// until they have one, its derived guard judges nothing
    pub awaiting: Vec<String>,
    /// signals with no body yet that will have to serve it (they are in `missing` too)
    pub owed: Vec<String>,
}

impl RuleStatus {
    /// `unserved` | `owed` | `incomplete` | `proved` | `checked` | `handled` — the
    /// weakest way it is served anywhere: a guarded edge proves, a refusal
    /// checks at run time, a marked branch only says where it is handled.
    pub fn status(&self) -> &'static str {
        // a known refutation, then a failing test, say more than how the rule is served
        if !self.refuted_by.is_empty() { "refuted" }
        else if self.results.values().any(|r| *r == "fails") { "failing" }
        // nothing serves it yet, and nothing forgot it: its signals have no body
        else if self.served.is_empty() && !self.owed.is_empty() && self.owed.len() == self.missing.len() { "owed" }
        else if self.served.is_empty() { "unserved" }
        else if !self.missing.is_empty() { "incomplete" }
        else if self.served.iter().all(|(_, how)| *how == "monitored") { "monitored" }
        else if self.served.iter().any(|(_, how)| *how == "handled") { "handled" }
        else if self.served.iter().all(|(_, how)| *how == "proved") { "proved" }
        else { "checked" }
    }
}

#[derive(Debug, Default)]
pub struct Report {
    pub rules: Vec<RuleStatus>,
    pub realizations: Vec<Realization>,
    pub issues: Vec<Issue>,
    /// rules in a sentence that signals with no body yet will have to serve
    pub owed: Vec<Owed>,
    /// what the law could name, for its owner: a state only `silent` signals change
    pub hints: Vec<String>,
    /// RFC 0006: the questions for the owner of the law (answered or not)
    pub questions: Vec<Question>,
    /// `require` statements of the program, and how many serve a rule
    pub requires: usize,
    pub requires_under: usize,
    /// a failing test whose call the law refused first, for another rule:
    /// test -> the rule(s) the refusal named (set by `soma law`, which runs them)
    pub refused_first: BTreeMap<String, Vec<String>>,
}

struct CellView<'a> {
    name: String,
    span: Span,
    /// RFC 0003: the states of the law this cell defines
    maps: Vec<&'a Spanned<MapsDecl>>,
    slots: Vec<String>,
    skeleton: bool,
    /// RFC 0008: the law the cell realizes
    of: Option<String>,
    signals: Vec<(&'a SignalDecl, Span)>,
    /// the signals with no body yet
    holes: BTreeSet<String>,
    /// handler name -> the Debug text of its body
    bodies: BTreeMap<String, (String, Span)>,
}

/// The states a condition speaks of.
fn cond_states(c: &Cond, out: &mut Vec<String>) {
    let operand = |o: &Operand, out: &mut Vec<String>| for t in o.leaves() { if let Operand::State(s, _) = t { if !out.contains(s) { out.push(s.clone()); } } };
    match c {
        Cond::Not(a) => cond_states(a, out),
        Cond::And(a, b) | Cond::Or(a, b) => { cond_states(a, out); cond_states(b, out); }
        Cond::Holds(s, _) => if !out.contains(s) { out.push(s.clone()); },
        Cond::Cmp(l, _, r) => { operand(l, out); operand(r, out); }
    }
}

/// A condition of the law over the names of a signal: `not frozen(holder)`.
fn cond_text(c: &Cond, bind: &dyn Fn(&str) -> String) -> String {
    let state = |s: &str, p: &str| match s.strip_prefix(OLD) { Some(b) => format!("old({}({}))", b, bind(p)), None => format!("{}({})", s, bind(p)) };
    let leaf = |o: &Operand| match o { Operand::State(s, p) => state(s, p), Operand::Param(p) => bind(p), Operand::Int(n) => n.to_string(), Operand::Sum(_) => String::new() };
    let operand = |o: &Operand| match o {
        Operand::Sum(ts) => ts.iter().enumerate().map(|(i, (minus, t))| format!("{}{}", if i == 0 { "" } else if *minus { " - " } else { " + " }, leaf(t))).collect::<String>(),
        o => leaf(o),
    };
    match c {
        Cond::Not(a) => format!("not {}", match **a { Cond::And(..) | Cond::Or(..) => format!("({})", cond_text(a, bind)), _ => cond_text(a, bind) }),
        Cond::And(a, b) => format!("{} and {}", match **a { Cond::Or(..) => format!("({})", cond_text(a, bind)), _ => cond_text(a, bind) }, match **b { Cond::Or(..) => format!("({})", cond_text(b, bind)), _ => cond_text(b, bind) }),
        Cond::Or(a, b) => format!("{} or {}", cond_text(a, bind), cond_text(b, bind)),
        Cond::Holds(s, p) => state(s, p),
        Cond::Cmp(l, op, r) => format!("{} {} {}", operand(l), op, operand(r)),
    }
}

/// The clauses of a condition: what `and` joins at the top.
fn clauses(c: &Cond, out: &mut Vec<Cond>) {
    match c { Cond::And(a, b) => { clauses(a, out); clauses(b, out); } other => out.push(other.clone()) }
}

/// RFC 0003, obligation 1 — the derived guard. For each signal bound to an
/// action (`realizes A(args)`) and each rule `requires A(params): C`: C over
/// the signal's arguments, each state replaced by its `maps`. Set on the
/// program when it is loaded, so that every command runs it. What cannot be
/// derived (a state with no `maps`, a binding that does not fit) is left
/// out here and said by `soma check`.
pub fn derive(program: &mut Program, root: &Path) {
    let Ok(manifest) = crate::pkg::manifest::Manifest::load(&root.join("soma.toml")) else { return };
    if manifest.law.files.is_empty() { return; }
    let loaded = load(Some(&manifest), root);
    let formal: Vec<&Rule> = loaded.laws.iter().flat_map(|l| l.rules.iter()).filter(|r| r.requires.is_some() || !r.effects.is_empty()).collect();
    if formal.is_empty() { return; }
    let actions: Vec<&ActionDecl> = loaded.laws.iter().flat_map(|l| l.actions.iter()).collect();
    // state -> (the cell that maps it, the parameter, the expression)
    let mut maps: BTreeMap<String, (String, String, Spanned<Expr>)> = BTreeMap::new();
    fn collect(cells: &[Spanned<CellDef>], maps: &mut BTreeMap<String, (String, String, Spanned<Expr>)>) {
        for c in cells {
            for m in &c.node.maps { maps.entry(m.node.state.clone()).or_insert((c.node.name.clone(), m.node.param.clone(), m.node.expr.clone())); }
            for s in &c.node.sections { if let Section::Interior(i) = &s.node { collect(&i.cells, maps); } }
        }
    }
    collect(&program.cells, &mut maps);
    fn build(c: &Cond, arg: &dyn Fn(&str) -> Option<GuardOperand>, maps: &BTreeMap<String, (String, String, Spanned<Expr>)>) -> Option<GuardCond> {
        let state = |s: &str, p: &str| -> Option<GuardOperand> {
            // RFC 0014: `old left` is the state `left`, read when the signal is entered
            let (cell, param, expr) = maps.get(s.strip_prefix(OLD).unwrap_or(s))?;
            Some(GuardOperand::State { name: s.to_string(), cell: cell.clone(), param: param.clone(), expr: expr.clone(), arg: Box::new(arg(p)?) })
        };
        let leaf = |o: &Operand| -> Option<GuardOperand> {
            match o { Operand::State(s, p) => state(s, p), Operand::Param(p) => arg(p), Operand::Int(n) => Some(GuardOperand::Int(*n)), Operand::Sum(_) => None }
        };
        let operand = |o: &Operand| -> Option<GuardOperand> {
            match o { Operand::Sum(ts) => Some(GuardOperand::Sum(ts.iter().map(|(m, t)| leaf(t).map(|g| (*m, g))).collect::<Option<Vec<_>>>()?)), o => leaf(o) }
        };
        Some(match c {
            Cond::Not(a) => GuardCond::Not(Box::new(build(a, arg, maps)?)),
            Cond::And(a, b) => GuardCond::And(Box::new(build(a, arg, maps)?), Box::new(build(b, arg, maps)?)),
            Cond::Or(a, b) => GuardCond::Or(Box::new(build(a, arg, maps)?), Box::new(build(b, arg, maps)?)),
            Cond::Holds(s, p) => GuardCond::Holds(state(s, p)?),
            Cond::Cmp(l, op, r) => GuardCond::Cmp(operand(l)?, op.clone(), operand(r)?),
        })
    }
    let entity_of: BTreeMap<String, String> = loaded.laws.iter().flat_map(|l| l.states.iter()).map(|s| (s.name.clone(), s.entity.clone())).collect();
    fn attach(cells: &mut [Spanned<CellDef>], formal: &[&Rule], actions: &[&ActionDecl], maps: &BTreeMap<String, (String, String, Spanned<Expr>)>, entity_of: &BTreeMap<String, String>) {
        for c in cells.iter_mut() {
            c.node.law_states = c.node.maps.iter().filter_map(|m| entity_of.get(&m.node.state).map(|e| (m.node.state.clone(), e.clone()))).collect();
            let mut named: Vec<(String, String, GuardOperand)> = Vec::new();
            let mut guards: Vec<LawGuard> = Vec::new();
            let mut effects: Vec<LawGuard> = Vec::new();
            for s in &c.node.sections {
                let Section::Face(face) = &s.node else { continue };
                for d in &face.declarations {
                    let FaceDecl::Signal(sig) = &d.node else { continue };
                    let Some(frame) = &sig.frame else { continue };
                    for (name, args) in &frame.bindings {
                        let Some(action) = actions.iter().find(|a| &a.name == name) else { continue };
                        if action.params.len() != args.len() { continue; }
                        // RFC 0014: the entities the signal names — the arguments of the action whose
                        // parameter the law declares of an entity. An Int, a String name nothing.
                        for ((_, ty), a) in action.params.iter().zip(args.iter()) {
                            if !entity_of.values().any(|e| e == ty) { continue; }
                            let nowhere = Span { start: 0, end: 0 };
                            let o = if let Some((key, slot)) = a.split_once(" via ") {
                                let get = Expr::MethodCall { target: Box::new(Spanned::new(Expr::Ident(slot.to_string()), nowhere)), method: "get".to_string(), args: vec![Spanned::new(Expr::Ident(key.to_string()), nowhere)] };
                                GuardOperand::State { name: format!("{} via {}", key, slot), cell: c.node.name.clone(), param: key.to_string(), expr: Spanned::new(get, nowhere), arg: Box::new(GuardOperand::Param(key.to_string())) }
                            } else if let Some(t) = a.strip_prefix('"') { GuardOperand::Str(t.trim_end_matches('"').to_string()) }
                            else { GuardOperand::Param(a.clone()) };
                            named.push((sig.name.clone(), ty.clone(), o));
                        }
                        for (rule, f, effect) in formal.iter().flat_map(|r| r.requires.iter().map(move |f| (r, f, false)).chain(r.effects.iter().map(move |f| (r, f, true)))).filter(|(_, f, _)| &f.action == name) {
                            if f.params.len() != args.len() { continue; }
                            // the rule's own names for the action's parameters, bound by position
                            let arg_text = |p: &str| f.params.iter().position(|x| x == p).map(|i| args[i].clone());
                            let cell_name = c.node.name.clone();
                            let arg = |p: &str| -> Option<GuardOperand> {
                                let a = arg_text(p)?;
                                // `o via holder_of`: what the slot of the signal's cell holds for the parameter
                                if let Some((key, slot)) = a.split_once(" via ") {
                                    let nowhere = Span { start: 0, end: 0 };
                                    let get = Expr::MethodCall {
                                        target: Box::new(Spanned::new(Expr::Ident(slot.to_string()), nowhere)), method: "get".to_string(),
                                        args: vec![Spanned::new(Expr::Ident(key.to_string()), nowhere)],
                                    };
                                    return Some(GuardOperand::State { name: format!("{} via {}", key, slot), cell: cell_name.clone(), param: key.to_string(), expr: Spanned::new(get, nowhere), arg: Box::new(GuardOperand::Param(key.to_string())) });
                                }
                                Some(if let Some(t) = a.strip_prefix('"') { GuardOperand::Str(t.trim_end_matches('"').to_string()) }
                                     else if let Ok(n) = a.parse::<i64>() { GuardOperand::Int(n) }
                                     else { GuardOperand::Param(a) })
                            };
                            if effect {
                                // one control per clause: a refusal names the clause that does not hold
                                let mut parts = Vec::new();
                                clauses(&f.cond, &mut parts);
                                for part in &parts {
                                    let Some(cond) = build(part, &arg, maps) else { continue };
                                    effects.push(LawGuard {
                                        signal: sig.name.clone(), rule: rule.id.clone(), sentence: rule.text.clone(), source: rule.source.clone(),
                                        shown: cond_text(part, &|p| arg_text(p).unwrap_or_else(|| p.to_string())), cond,
                                    });
                                }
                                continue;
                            }
                            let Some(cond) = build(&f.cond, &arg, maps) else { continue };
                            guards.push(LawGuard {
                                signal: sig.name.clone(), rule: rule.id.clone(), sentence: rule.text.clone(), source: rule.source.clone(),
                                shown: cond_text(&f.cond, &|p| arg_text(p).unwrap_or_else(|| p.to_string())), cond,
                            });
                        }
                    }
                }
            }
            c.node.law_guards = guards;
            c.node.law_effects = effects;
            c.node.law_named = named;
            for s in c.node.sections.iter_mut() { if let Section::Interior(i) = &mut s.node { attach(&mut i.cells, formal, actions, maps, entity_of); } }
        }
    }
    attach(&mut program.cells, &formal, &actions, &maps, &entity_of);
}

/// The monitor of a rule: what it says always holds, read through the
/// program's `maps`. Derived, never written — nobody can write a lenient one.
#[derive(Debug, Clone)]
pub struct Monitor {
    pub rule: String,
    pub sentence: String,
    pub source: String,
    /// `always p: refunded(p) <= captured(p)`
    pub form: String,
    pub var: String,
    pub cond: GuardCond,
    /// (state, the cell that maps it, the parameter, the expression)
    pub maps: Vec<(String, String, String, String)>,
}

/// The monitors of the program's laws — one per rule with an `always` whose
/// states are all mapped.
pub fn monitors(program: &Program, laws: &[Law]) -> Vec<Monitor> { monitors_and_starts(program, laws).0 }

/// RFC 0014: each `initially` of the laws, read through the `maps` like a
/// rule (`rule` is `initially <condition>`), and those a `maps` is missing for.
pub fn starts(program: &Program, laws: &[Law]) -> (Vec<Monitor>, Vec<String>) { let (_, s, m) = monitors_and_starts(program, laws); (s, m) }

fn monitors_and_starts(program: &Program, laws: &[Law]) -> (Vec<Monitor>, Vec<Monitor>, Vec<String>) {
    let mut maps: BTreeMap<String, (String, String, Spanned<Expr>)> = BTreeMap::new();
    fn collect(cells: &[Spanned<CellDef>], maps: &mut BTreeMap<String, (String, String, Spanned<Expr>)>) {
        for c in cells {
            for m in &c.node.maps { maps.entry(m.node.state.clone()).or_insert((c.node.name.clone(), m.node.param.clone(), m.node.expr.clone())); }
            for s in &c.node.sections { if let Section::Interior(i) = &s.node { collect(&i.cells, maps); } }
        }
    }
    collect(&program.cells, &mut maps);
    fn build(c: &Cond, maps: &BTreeMap<String, (String, String, Spanned<Expr>)>) -> Option<GuardCond> {
        let state = |s: &str, p: &str| -> Option<GuardOperand> {
            let (cell, param, expr) = maps.get(s)?;
            Some(GuardOperand::State { name: s.to_string(), cell: cell.clone(), param: param.clone(), expr: expr.clone(), arg: Box::new(GuardOperand::Param(p.to_string())) })
        };
        let leaf = |o: &Operand| -> Option<GuardOperand> {
            match o { Operand::State(s, p) => state(s, p), Operand::Param(p) => Some(GuardOperand::Param(p.clone())), Operand::Int(n) => Some(GuardOperand::Int(*n)), Operand::Sum(_) => None }
        };
        let operand = |o: &Operand| -> Option<GuardOperand> {
            match o { Operand::Sum(ts) => Some(GuardOperand::Sum(ts.iter().map(|(m, t)| leaf(t).map(|g| (*m, g))).collect::<Option<Vec<_>>>()?)), o => leaf(o) }
        };
        Some(match c {
            Cond::Not(a) => GuardCond::Not(Box::new(build(a, maps)?)),
            Cond::And(a, b) => GuardCond::And(Box::new(build(a, maps)?), Box::new(build(b, maps)?)),
            Cond::Or(a, b) => GuardCond::Or(Box::new(build(a, maps)?), Box::new(build(b, maps)?)),
            Cond::Holds(s, p) => GuardCond::Holds(state(s, p)?),
            Cond::Cmp(l, op, r) => GuardCond::Cmp(operand(l)?, op.clone(), operand(r)?),
        })
    }
    let mut out = Vec::new();
    for rule in laws.iter().flat_map(|l| l.rules.iter()) {
        let Some(f) = &rule.always else { continue };
        let Some(cond) = build(&f.cond, &maps) else { continue };
        let mut used: Vec<String> = Vec::new();
        cond_states(&f.cond, &mut used);
        out.push(Monitor {
            rule: rule.id.clone(), sentence: rule.text.clone(), source: rule.source.clone(), form: format!("always {}", f.text), var: f.params[0].clone(), cond,
            maps: used.iter().filter_map(|st| maps.get(st).map(|(cell, param, expr)| (st.clone(), cell.clone(), param.clone(), crate::ast::render_expr(&expr.node)))).collect(),
        });
    }
    let (mut starts, mut unmapped) = (Vec::new(), Vec::new());
    for f in laws.iter().flat_map(|l| l.initially.iter()) {
        let form = format!("initially {}", f.text);
        let Some(cond) = build(&f.cond, &maps) else { unmapped.push(form); continue };
        let mut used: Vec<String> = Vec::new();
        cond_states(&f.cond, &mut used);
        starts.push(Monitor {
            rule: form.clone(), sentence: "what holds of an entity nothing has touched".to_string(), source: String::new(), form, var: f.params[0].clone(), cond,
            maps: used.iter().filter_map(|st| maps.get(st).map(|(cell, param, expr)| (st.clone(), cell.clone(), param.clone(), crate::ast::render_expr(&expr.node)))).collect(),
        });
    }
    (out, starts, unmapped)
}

/// What an expression of a `maps` gives on a memory where nothing is stored.
#[derive(Debug, Clone, PartialEq)]
pub enum StartValue { Int(i64), Bool(bool), Str(String), Unit }

impl std::fmt::Display for StartValue {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self { StartValue::Int(n) => write!(f, "{}", n), StartValue::Bool(b) => write!(f, "{}", b), StartValue::Str(s) => write!(f, "\"{}\"", s), StartValue::Unit => write!(f, "()") }
    }
}

/// RFC 0014 §2: a `maps` read of an entity nothing has touched. `slot.get(k)`
/// finds nothing; `get_status(k)` gives the initial state of the machine in
/// edition 2026 and `()` from edition 2027 on, as the interpreter does.
/// `None`: the expression reads its key otherwise, or calls a signal — what
/// it gives is not known here, and is not guessed.
pub fn start_value(e: &Expr, param: &str, initial: Option<&str>) -> Option<StartValue> {
    use StartValue as V;
    let key = |a: &Spanned<Expr>| matches!(&a.node, Expr::Ident(k) if k == param);
    Some(match e {
        Expr::Literal(Literal::Int(n)) => V::Int(*n),
        Expr::Literal(Literal::Bool(b)) => V::Bool(*b),
        Expr::Literal(Literal::String(t)) => V::Str(t.clone()),
        Expr::Literal(Literal::Unit) => V::Unit,
        Expr::MethodCall { target, method, args } if method == "get" && args.len() == 1 && key(&args[0]) && matches!(target.node, Expr::Ident(_)) => V::Unit,
        Expr::FnCall { name, args } if name == "_coalesce" && args.len() == 2 => match start_value(&args[0].node, param, initial)? { V::Unit => start_value(&args[1].node, param, initial)?, v => v },
        Expr::FnCall { name, args } if name == "get_status" && args.len() == 1 && key(&args[0]) => {
            if crate::interpreter::EDITION_2027.load(std::sync::atomic::Ordering::Relaxed) { V::Unit } else { V::Str(initial?.to_string()) }
        }
        Expr::Not(a) => match start_value(&a.node, param, initial)? { V::Bool(b) => V::Bool(!b), _ => return None },
        Expr::CmpOp { left, op, right } => {
            let (l, r) = (start_value(&left.node, param, initial)?, start_value(&right.node, param, initial)?);
            match (op, &l, &r) {
                (CmpOp::Eq, _, _) => V::Bool(l == r),
                (CmpOp::Ne, _, _) => V::Bool(l != r),
                (CmpOp::Lt, V::Int(a), V::Int(b)) => V::Bool(a < b),
                (CmpOp::Le, V::Int(a), V::Int(b)) => V::Bool(a <= b),
                (CmpOp::Gt, V::Int(a), V::Int(b)) => V::Bool(a > b),
                (CmpOp::Ge, V::Int(a), V::Int(b)) => V::Bool(a >= b),
                _ => return None,
            }
        }
        Expr::BinaryOp { left, op, right } => {
            let (l, r) = (start_value(&left.node, param, initial)?, start_value(&right.node, param, initial)?);
            match (op, l, r) {
                (crate::ast::BinOp::Add, V::Int(a), V::Int(b)) => V::Int(a.checked_add(b)?),
                (crate::ast::BinOp::Sub, V::Int(a), V::Int(b)) => V::Int(a.checked_sub(b)?),
                (crate::ast::BinOp::Mul, V::Int(a), V::Int(b)) => V::Int(a.checked_mul(b)?),
                (crate::ast::BinOp::And, V::Bool(a), V::Bool(b)) => V::Bool(a && b),
                (crate::ast::BinOp::Or, V::Bool(a), V::Bool(b)) => V::Bool(a || b),
                _ => return None,
            }
        }
        _ => return None,
    })
}

/// A clause of `initially` on the empty memory: what it gives (`None`: not
/// known), the clause as the law says it, and each state it reads with what
/// the skeleton starts it at.
fn start_clauses(c: &GuardCond, var: &str, initial_of: &dyn Fn(&str) -> Option<String>, out: &mut Vec<(Option<bool>, String, Vec<(String, Option<StartValue>, String)>)>) {
    if let GuardCond::And(a, b) = c { start_clauses(a, var, initial_of, out); start_clauses(b, var, initial_of, out); return; }
    use StartValue as V;
    fn operand(o: &GuardOperand, initial_of: &dyn Fn(&str) -> Option<String>, read: &mut Vec<(String, Option<StartValue>, String)>) -> Option<StartValue> {
        match o {
            GuardOperand::Int(n) => Some(V::Int(*n)),
            GuardOperand::Str(t) => Some(V::Str(t.clone())),
            GuardOperand::Param(_) => None,
            GuardOperand::State { name, cell, param, expr, .. } => {
                let v = start_value(&expr.node, param, initial_of(cell).as_deref());
                if !read.iter().any(|(n, _, _)| n == name) { read.push((name.clone(), v.clone(), format!("maps {}({}) = {}", name, param, crate::ast::render_expr(&expr.node)))); }
                v
            }
            GuardOperand::Sum(ts) => {
                let mut total: i64 = 0;
                let mut known = true;
                for (minus, t) in ts { match operand(t, initial_of, read) { Some(V::Int(n)) => total = if *minus { total.checked_sub(n)? } else { total.checked_add(n)? }, _ => known = false } }
                known.then_some(V::Int(total))
            }
        }
    }
    fn judge(c: &GuardCond, initial_of: &dyn Fn(&str) -> Option<String>, read: &mut Vec<(String, Option<StartValue>, String)>) -> Option<bool> {
        match c {
            GuardCond::Not(a) => judge(a, initial_of, read).map(|b| !b),
            GuardCond::And(a, b) => { let (x, y) = (judge(a, initial_of, read), judge(b, initial_of, read)); match (x, y) { (Some(false), _) | (_, Some(false)) => Some(false), (Some(true), Some(true)) => Some(true), _ => None } }
            GuardCond::Or(a, b) => { let (x, y) = (judge(a, initial_of, read), judge(b, initial_of, read)); match (x, y) { (Some(true), _) | (_, Some(true)) => Some(true), (Some(false), Some(false)) => Some(false), _ => None } }
            GuardCond::Holds(o) => match operand(o, initial_of, read) { Some(V::Bool(b)) => Some(b), _ => None },
            GuardCond::Cmp(l, op, r) => {
                let (a, b) = (operand(l, initial_of, read), operand(r, initial_of, read));
                match (a?, b?) {
                    (V::Int(a), V::Int(b)) => Some(match op.as_str() { "==" => a == b, "!=" => a != b, "<" => a < b, "<=" => a <= b, ">" => a > b, ">=" => a >= b, _ => return None }),
                    (a, b) => match op.as_str() { "==" => Some(a == b), "!=" => Some(a != b), _ => None },
                }
            }
        }
    }
    fn show(c: &GuardCond, var: &str) -> String {
        fn op(o: &GuardOperand, var: &str) -> String {
            match o {
                GuardOperand::Int(n) => n.to_string(), GuardOperand::Str(t) => format!("\"{}\"", t), GuardOperand::Param(p) => p.clone(),
                GuardOperand::State { name, .. } => format!("{}({})", name, var),
                GuardOperand::Sum(ts) => ts.iter().enumerate().map(|(i, (m, t))| format!("{}{}", if *m { "- " } else if i > 0 { "+ " } else { "" }, op(t, var))).collect::<Vec<_>>().join(" "),
            }
        }
        match c {
            GuardCond::Not(a) => format!("not {}", show(a, var)),
            GuardCond::And(a, b) => format!("({} and {})", show(a, var), show(b, var)),
            GuardCond::Or(a, b) => format!("({} or {})", show(a, var), show(b, var)),
            GuardCond::Holds(o) => op(o, var),
            GuardCond::Cmp(l, o, r) => format!("{} {} {}", op(l, var), o, op(r, var)),
        }
    }
    let mut read = Vec::new();
    let verdict = judge(c, initial_of, &mut read);
    out.push((verdict, show(c, var), read));
}

/// `soma law --map`: the correspondence between the law and the program,
/// for the owner of the law — each state and its `maps`, each action and
/// the signals that realize it, each `silent` signal and its reason.
pub fn dictionary(program: &Program, laws: &[Law]) -> serde_json::Value {
    let mut cells: Vec<CellView> = Vec::new();
    let mut tests = Vec::new();
    views(&program.cells, &mut cells, &mut tests);
    let states: Vec<serde_json::Value> = laws.iter().flat_map(|l| l.states.iter()).map(|s| {
        let found = cells.iter().find_map(|v| v.maps.iter().find(|m| m.node.state == s.name).map(|m| (v.name.clone(), m)));
        serde_json::json!({
            "name": s.name, "entity": s.entity, "type": s.ty, "definition": s.definition,
            "maps": found.map(|(cell, m)| serde_json::json!({"cell": cell, "param": m.node.param, "expression": crate::ast::render_expr(&m.node.expr.node),
                "reads_through": reads_through(&m.node.expr, &cell, &cells).into_iter().map(|(signal, body)| serde_json::json!({"signal": signal, "body": body})).collect::<Vec<_>>()})),
        })
    }).collect();
    let actions: Vec<serde_json::Value> = laws.iter().flat_map(|l| l.actions.iter()).map(|a| {
        let by: Vec<serde_json::Value> = cells.iter().flat_map(|v| v.signals.iter().map(move |(sig, _)| (v, sig)))
            .filter_map(|(v, sig)| sig.frame.as_ref().and_then(|f| f.bindings.iter().find(|(n, _)| n == &a.name)).map(|(_, args)| serde_json::json!({"signal": format!("{}.{}", v.name, sig.name), "arguments": args})))
            .collect();
        let rules: Vec<String> = laws.iter().flat_map(|l| l.rules.iter()).filter(|r| r.requires.as_ref().is_some_and(|f| f.action == a.name))
            .map(|r| format!("\"{}\" requires {}", r.id, r.requires.as_ref().map(|f| f.text.clone()).unwrap_or_default())).collect();
        serde_json::json!({
            "name": a.name, "definition": a.definition, "rules": rules,
            "params": a.params.iter().map(|(p, t)| serde_json::json!({"name": p, "type": t})).collect::<Vec<_>>(),
            "realized_by": by,
        })
    }).collect();
    let silent: Vec<serde_json::Value> = cells.iter().flat_map(|v| v.signals.iter().map(move |(sig, _)| (v, sig)))
        .filter_map(|(v, sig)| sig.frame.as_ref().and_then(|f| f.silent.as_ref()).map(|why| serde_json::json!({
            "signal": format!("{}.{}", v.name, sig.name), "reason": why,
            "writes": sig.frame.as_ref().map(|f| f.writes.clone()).unwrap_or_default(),
        }))).collect();
    serde_json::json!({ "schema": "soma.law.map/1", "states": states, "actions": actions, "silent": silent })
}

pub fn render_dictionary(d: &serde_json::Value) -> String {
    let text = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
    let mut out = String::from("The law and the program, side by side — for the owner of the law to review.\n\nstates — a fact of the law, and how the program holds it\n");
    for s in d["states"].as_array().into_iter().flatten() {
        out.push_str(&format!("  {}({}): {}   {}\n", text(&s["name"]), text(&s["entity"]), text(&s["type"]), text(&s["definition"])));
        match s["maps"].as_object() {
            Some(m) => {
                out.push_str(&format!("      {}: {}\n", m["cell"].as_str().unwrap_or(""), m["expression"].as_str().unwrap_or("")));
                for r in m["reads_through"].as_array().into_iter().flatten() {
                    out.push_str(&format!("          reads through {} — {}\n", text(&r["signal"]),
                        if r["body"] == true { "which has a body" } else { "which has no body yet: the state cannot be read until it has one" }));
                }
            }
            None => out.push_str("      NOT MAPPED: no `maps` of the program defines it\n"),
        }
    }
    if d["states"].as_array().is_none_or(|a| a.is_empty()) { out.push_str("  (the law declares no state)\n"); }
    out.push_str("\nactions — what the law says happens, and the signals that are it\n");
    for a in d["actions"].as_array().into_iter().flatten() {
        let params: Vec<String> = a["params"].as_array().into_iter().flatten().map(|p| format!("{}: {}", text(&p["name"]), text(&p["type"]))).collect();
        out.push_str(&format!("  {}({})   {}\n", text(&a["name"]), params.join(", "), text(&a["definition"])));
        for r in a["rules"].as_array().into_iter().flatten() { out.push_str(&format!("      rule {}\n", text(r))); }
        let by = a["realized_by"].as_array().cloned().unwrap_or_default();
        if by.is_empty() { out.push_str("      realized by no signal of the program\n"); }
        for b in by {
            let args: Vec<String> = b["arguments"].as_array().into_iter().flatten().map(text).collect();
            out.push_str(&format!("      {}({})\n", text(&b["signal"]), args.join(", ")));
        }
    }
    if d["actions"].as_array().is_none_or(|a| a.is_empty()) { out.push_str("  (the law declares no action)\n"); }
    let silent = d["silent"].as_array().cloned().unwrap_or_default();
    if !silent.is_empty() {
        out.push_str("\nsilent — signals that write under the law and are said to be no action of it\n");
        for s in silent {
            let writes: Vec<String> = s["writes"].as_array().into_iter().flatten().map(text).collect();
            out.push_str(&format!("  {}   writes {}\n      \"{}\"\n", text(&s["signal"]), writes.join(", "), text(&s["reason"])));
        }
    }
    out
}

/// The type a `maps` expression has on its face, when it shows one.
fn static_type(e: &Expr) -> Option<&'static str> {
    match e {
        Expr::Literal(Literal::Int(_)) | Expr::Literal(Literal::BigInt(_)) => Some("Int"),
        Expr::Literal(Literal::Bool(_)) => Some("Bool"),
        Expr::Literal(Literal::String(_)) => Some("String"),
        Expr::CmpOp { .. } | Expr::Not(_) => Some("Bool"),
        Expr::BinaryOp { op: BinOp::And | BinOp::Or, .. } => Some("Bool"),
        Expr::BinaryOp { .. } => Some("Int"),
        // `a ?? b`: what stands in for a missing value says the type
        Expr::FnCall { name, args } if name == "_coalesce" && args.len() == 2 => static_type(&args[1].node),
        _ => None,
    }
}

/// The rules cited in a body (its Debug text), each with how: `true` for a
/// refusal (`require … under`), `false` for a marked branch (`under "ID"`).
fn unders(text: &str) -> BTreeSet<(String, bool)> {
    let mut out = BTreeSet::new();
    let mark = "under: Some(\"";
    let handled = format!("else_signal: \"{}\", ", LAW_HANDLED);
    let mut rest = text;
    while let Some(i) = rest.find(mark) {
        let refusal = !rest[..i].ends_with(&handled);
        rest = &rest[i + mark.len()..];
        if let Some(j) = rest.find('"') { out.insert((rest[..j].to_string(), refusal)); }
    }
    out
}

fn views<'a>(cells: &'a [Spanned<CellDef>], out: &mut Vec<CellView<'a>>, tests: &mut Vec<(String, Vec<String>, Span, bool)>) {
    for cell in cells {
        if matches!(cell.node.kind, CellKind::Test) {
            if !cell.node.under.is_empty() { tests.push((cell.node.name.clone(), cell.node.under.clone(), cell.span, format!("{:?}", cell.node.sections).contains("AssertFails"))); }
            continue;
        }
        // a skeleton and its flesh are two definitions of one cell
        let at = match out.iter().position(|v| v.name == cell.node.name) {
            Some(i) => i,
            None => { out.push(CellView { name: cell.node.name.clone(), span: cell.span, maps: Vec::new(), slots: Vec::new(), skeleton: false, of: None, signals: Vec::new(), holes: BTreeSet::new(), bodies: BTreeMap::new() }); out.len() - 1 }
        };
        out[at].maps.extend(cell.node.maps.iter());
        out[at].skeleton |= cell.node.skeleton;
        if cell.node.of.is_some() { out[at].of = cell.node.of.clone(); }
        for section in &cell.node.sections {
            match &section.node {
                Section::Face(face) => for d in &face.declarations {
                    if let FaceDecl::Signal(sig) = &d.node { out[at].signals.push((sig, d.span)); }
                },
                Section::Memory(mem) => for slot in &mem.slots { out[at].slots.push(slot.node.name.clone()); },
                Section::OnSignal(on) => {
                    if super::flesh::is_hole(on) { out[at].holes.insert(on.signal_name.clone()); }
                    out[at].bodies.insert(on.signal_name.clone(), (format!("{:?}", on.body), section.span));
                }
                Section::Interior(interior) => views(&interior.cells, out, tests),
                _ => {}
            }
        }
    }
}

/// The program with each `maps` added to its cell as a handler `__maps_<state>(p)
/// { return <expression> }`, and where each expression stands — (state, cell,
/// span). The parameter has the type named like the state's entity when the
/// program declares one (`cell type Invoice = String`), and no type otherwise.
pub fn maps_as_handlers(program: &Program, laws: &[Law]) -> (Program, Vec<(String, String, Span)>) {
    fn types(cells: &[Spanned<CellDef>], out: &mut BTreeSet<String>) {
        for c in cells {
            if matches!(c.node.kind, CellKind::Type) { out.insert(c.node.name.clone()); }
            for s in &c.node.sections { if let Section::Interior(i) = &s.node { types(&i.cells, out); } }
        }
    }
    fn add(cells: &mut [Spanned<CellDef>], laws: &[Law], declared: &BTreeSet<String>, spans: &mut Vec<(String, String, Span)>) {
        for c in cells.iter_mut() {
            let maps = c.node.maps.clone();
            for m in &maps {
                let entity = laws.iter().flat_map(|l| l.states.iter()).find(|s| s.name == m.node.state).map(|s| s.entity.clone());
                let ty = entity.filter(|e| declared.contains(e)).unwrap_or_else(|| FLESH_PARAM_TYPE.to_string());
                let on = OnSection {
                    signal_name: format!("__maps_{}", m.node.state),
                    params: vec![Param { name: m.node.param.clone(), ty: Spanned::new(TypeExpr::Simple(ty), m.span) }],
                    body: vec![Spanned::new(Statement::Return { value: m.node.expr.clone() }, m.node.expr.span)],
                    properties: Vec::new(),
                };
                spans.push((m.node.state.clone(), c.node.name.clone(), m.node.expr.span));
                c.node.sections.push(Spanned::new(Section::OnSignal(on), m.span));
            }
            for s in c.node.sections.iter_mut() { if let Section::Interior(i) = &mut s.node { add(&mut i.cells, laws, declared, spans); } }
        }
    }
    let mut out = program.clone();
    let mut declared = BTreeSet::new();
    types(&out.cells, &mut declared);
    let mut spans = Vec::new();
    add(&mut out.cells, laws, &declared, &mut spans);
    (out, spans)
}

/// The signals a `maps` of `cell` reads through — (`Cell.signal`, it has a body).
fn reads_through(expr: &Spanned<Expr>, cell: &str, cells: &[CellView]) -> Vec<(String, bool)> {
    let text = format!("{:?}", expr);
    let mut out: Vec<(String, bool)> = Vec::new();
    for part in text.split("FnCall { name: \"").skip(1) {
        let f = part.split('"').next().unwrap_or("");
        if crate::interpreter::builtins::registry::lookup(f).is_some() { continue; }
        let (owner, name) = f.split_once('.').unwrap_or((cell, f));
        let Some(view) = cells.iter().find(|v| v.name == owner) else { continue };
        if !view.signals.iter().any(|(s, _)| s.name == name) { continue; }
        let who = format!("{}.{}", owner, name);
        if !out.iter().any(|(w, _)| w == &who) { out.push((who, !view.holes.contains(name))); }
    }
    // `Other.signal(x)`, and what follows it (`.field`, `.get(…)`): a call on a cell's name
    for part in text.split("MethodCall { target: Spanned { node: Ident(\"").skip(1) {
        let owner = part.split('"').next().unwrap_or("");
        let Some(view) = cells.iter().find(|v| v.name == owner) else { continue };
        // the method of THIS call: the first `method:` after the target's span closes
        let Some(rest) = part.split_once("} }, method: \"").map(|(_, r)| r) else { continue };
        let name = rest.split('"').next().unwrap_or("");
        if !view.signals.iter().any(|(s, _)| s.name == name) { continue; }
        let who = format!("{}.{}", owner, name);
        if !out.iter().any(|(w, _)| w == &who) { out.push((who, !view.holes.contains(name))); }
    }
    out
}

/// Each `maps` of the program and the signals it reads through: (cell, state, where, [`Cell.signal`]).
pub fn maps_reading(program: &Program) -> Vec<(String, String, Span, Vec<String>)> {
    let mut cells: Vec<CellView> = Vec::new();
    let mut tests = Vec::new();
    views(&program.cells, &mut cells, &mut tests);
    let mut out = Vec::new();
    for view in &cells {
        for m in &view.maps {
            out.push((view.name.clone(), m.node.state.clone(), m.span, reads_through(&m.node.expr, &view.name, &cells).into_iter().map(|(w, _)| w).collect()));
        }
    }
    out
}

/// The rules the handler `signal` of a cell serves — by a refusal (`true`)
/// or a marked branch (`false`) — in its own body or in a handler of the
/// same cell it calls.
fn served_by(view: &CellView, signal: &str) -> BTreeSet<(String, bool)> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut todo = vec![signal.to_string()];
    let mut out = BTreeSet::new();
    while let Some(h) = todo.pop() {
        if !seen.insert(h.clone()) { continue; }
        let Some((text, _)) = view.bodies.get(&h) else { continue };
        out.extend(unders(text));
        // the names it calls, read once (asking the text for each of the
        // cell's handlers in turn was a third of the check of a large cell)
        for part in text.split("FnCall { name: \"").skip(1) {
            let other = part.split('"').next().unwrap_or("");
            if !seen.contains(other) && view.bodies.contains_key(other) { todo.push(other.to_string()); }
        }
    }
    out
}

pub fn analyse(program: &Program, laws: &[Law], tests_beside: &BTreeMap<String, Vec<String>>) -> Report {
    let mut report = Report::default();
    let none = Span { start: 0, end: 0 };
    let rules: Vec<&Rule> = laws.iter().flat_map(|l| l.rules.iter()).collect();
    let terms: BTreeSet<&str> = laws.iter().flat_map(|l| l.terms.iter().chain(l.entities.iter()).map(|t| t.name.as_str())
        .chain(l.states.iter().map(|s| s.name.as_str())).chain(l.actions.iter().map(|a| a.name.as_str()))).collect();
    let known = |id: &str| rules.iter().any(|r| r.id == id);
    let said = |id: &str| rules.iter().find(|r| r.id == id).map(|r| format!("\"{}\" ({})", r.id, r.text)).unwrap_or_else(|| format!("\"{}\"", id));

    let mut cells: Vec<CellView> = Vec::new();
    let mut tests: Vec<(String, Vec<String>, Span, bool)> = Vec::new();
    views(&program.cells, &mut cells, &mut tests);

    // every `require`, and those under a rule that exists
    let mut checked_anywhere: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut handled_anywhere: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for view in &cells {
        for (handler, (text, span)) in &view.bodies {
            let marks = text.matches(&format!("else_signal: \"{}\"", LAW_HANDLED)).count();
            report.requires += text.matches("Require {").count() - marks;
            report.requires_under += text.matches("under: Some(\"").count() - marks;
            for (id, refusal) in unders(text) {
                if !known(&id) {
                    report.issues.push(Issue { kind: "law_unknown_rule", warning: false, span: *span,
                        message: format!("`{}.{}` has a refusal `under \"{}\"`, a rule no law of the program declares — the rules are {}; a new rule is added to the law by the person who owns it, not in the code", view.name, handler, id, rules.iter().map(|r| format!("\"{}\"", r.id)).collect::<Vec<_>>().join(", ")) });
                } else if refusal {
                    checked_anywhere.entry(id).or_default().push(format!("{}.{}", view.name, handler));
                } else {
                    handled_anywhere.entry(id).or_default().push(format!("{}.{}", view.name, handler));
                }
            }
        }
    }

    // RFC 0003 — the correspondence: each `maps` defines a state of the law,
    // once, purely, at its type; each binding fits its action
    let states: Vec<&StateDecl> = laws.iter().flat_map(|l| l.states.iter()).collect();
    let actions: Vec<&ActionDecl> = laws.iter().flat_map(|l| l.actions.iter()).collect();
    let mut mapped: BTreeMap<String, String> = BTreeMap::new();
    // state -> the signals with no body yet its `maps` reads through
    let mut awaiting: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for view in &cells {
        for m in &view.maps {
            let d = &m.node;
            let shown = format!("maps {}({}) = {}", d.state, d.param, crate::ast::render_expr(&d.expr.node));
            let Some(decl) = states.iter().find(|s| s.name == d.state) else {
                let known: Vec<String> = states.iter().map(|s| format!("{}({}): {}", s.name, s.entity, s.ty)).collect();
                report.issues.push(Issue { kind: "law_maps_unknown", warning: false, span: m.span,
                    message: format!("`{}` in `{}` defines `{}`, a state no law of the program declares — the states of the law are {}; a new state is added to the law by the person who owns it", shown, view.name, d.state,
                        if known.is_empty() { "none (the law declares `state name(Entity): Bool \"…\"`)".to_string() } else { known.join(", ") }) });
                continue;
            };
            if let Some(other) = mapped.insert(d.state.clone(), view.name.clone()) {
                report.issues.push(Issue { kind: "law_maps_unknown", warning: false, span: m.span,
                    message: format!("the state `{}` is mapped twice: in `{}` and in `{}` — a state of the law has one definition in a program; keep one `maps {}(…)`", d.state, other, view.name, d.state) });
                continue;
            }
            // pure: no write, no effect, nothing that changes from one reading to the next
            let text = format!("{:?}", d.expr);
            let mut why: Vec<String> = Vec::new();
            for (at, _) in text.match_indices("method: \"") {
                let method = text[at + 9..].split('"').next().unwrap_or("");
                if !["set", "delete", "push", "clear", "remove", "insert", "append"].contains(&method) { continue; }
                // the slot: the name the call is made on
                let head = &text[text[..at].rfind("MethodCall { target:").unwrap_or(0)..at];
                let slot = head.rfind("Ident(\"").map(|i| head[i + 7..].split('"').next().unwrap_or("")).unwrap_or("a slot");
                why.push(format!("it writes `{}` (`.{}`)", slot, method));
            }
            for part in text.split("FnCall { name: \"").skip(1) {
                let f = part.split('"').next().unwrap_or("");
                if f == "_coalesce" { continue; }
                match crate::interpreter::builtins::registry::lookup(f) {
                    Some(b) if !b.deterministic || crate::checker::names::EFFECT_BUILTINS.contains(&f) =>
                        why.push(format!("it calls `{}`, whose answer or effect is not a reading of the program's memory", f)),
                    Some(_) => {}
                    // a signal — of this cell, or `Cell.signal`: only one that changes nothing
                    None => {
                        let (cell, name) = f.split_once('.').unwrap_or((view.name.as_str(), f));
                        match cells.iter().find(|v| v.name == cell).and_then(|v| v.signals.iter().find(|(s, _)| s.name == name)) {
                            Some((callee, _)) => if let Some(fr) = &callee.frame {
                                let mut does: Vec<String> = Vec::new();
                                if !fr.writes.is_empty() { does.push(format!("writes {}", fr.writes.join(", "))); }
                                if !fr.moves.is_empty() { does.push("moves a machine".to_string()); }
                                if !fr.emits.is_empty() { does.push(format!("emits {}", fr.emits.join(", "))); }
                                if !does.is_empty() { why.push(format!("it reads through `{}.{}`, whose frame {}", cell, name, does.join(" and "))); }
                            },
                            None => {}
                        }
                    }
                }
            }
            let ty = static_type(&d.expr.node);
            if let Some(t) = ty { if t != decl.ty { why.push(format!("it is {} {}, and the law declares `{}` a {} state", if t == "Int" { "an" } else { "a" }, t, d.state, decl.ty)); } }
            // `Other.signal(x)` whose frame changes something: said as a warning
            // (the same through a signal of the cell itself is E0135)
            for (who_read, _) in reads_through(&d.expr, &view.name, &cells) {
                let Some((cell, name)) = who_read.split_once('.') else { continue };
                if cell == view.name { continue; }
                let Some(fr) = cells.iter().find(|v| v.name == cell).and_then(|v| v.signals.iter().find(|(s, _)| s.name == name)).and_then(|(s, _)| s.frame.as_ref()) else { continue };
                let mut does: Vec<String> = Vec::new();
                if !fr.writes.is_empty() { does.push(format!("writes {}", fr.writes.join(", "))); }
                if !fr.moves.is_empty() { does.push("moves a machine".to_string()); }
                if !fr.emits.is_empty() { does.push(format!("emits {}", fr.emits.join(", "))); }
                if !does.is_empty() {
                    report.issues.push(Issue { kind: "law_maps_awaits", warning: true, span: m.span,
                        message: format!("`{}` in `{}` reads through `{}`, whose frame {} — a `maps` is a pure reading: every guard that reads this state would run that effect. Read through a signal that changes nothing (W0020 today; E0135 in the next edition)", shown, view.name, who_read, does.join(" and ")) });
                }
            }
            let holes: Vec<String> = reads_through(&d.expr, &view.name, &cells).into_iter().filter(|(_, body)| !body).map(|(w, _)| w).collect();
            if !holes.is_empty() {
                report.issues.push(Issue { kind: "law_maps_awaits", warning: true, span: m.span,
                    message: format!("`maps {}` in `{}` reads through {}, which {} no body yet: until then the state cannot be read, and a guard derived from it judges nothing (the call fails with `not_implemented`, not with the rule) — read the memory in the `maps`, or fill {} first",
                        d.state, view.name, holes.iter().map(|h| format!("`{}`", h)).collect::<Vec<_>>().join(", "), if holes.len() == 1 { "has" } else { "have" }, if holes.len() == 1 { "that signal" } else { "those signals" }) });
                awaiting.insert(d.state.clone(), holes);
            }
            if !why.is_empty() {
                report.issues.push(Issue { kind: "law_maps_impure", warning: false, span: m.span,
                    message: format!("`{}` in `{}`: {} — a `maps` is a pure {} reading of the program: the slots and machines of its cell, or another cell through a read-only signal", shown, view.name, why.join("; "), decl.ty) });
            }
        }
    }
    for view in &cells {
        for (sig, span) in &view.signals {
            let Some(frame) = &sig.frame else { continue };
            let who = format!("{}.{}", view.name, sig.name);
            if let Some(why) = &frame.silent {
                if why.trim().is_empty() {
                    report.issues.push(Issue { kind: "law_silent_reason", warning: false, span: *span,
                        message: format!("`{}` is `silent` without a reason — say why it is no action of the law: `silent \"<why no state of the law changes>\"`", who) });
                }
                if let Some((action, _)) = frame.bindings.first() {
                    report.issues.push(Issue { kind: "law_realizes_signature", warning: false, span: *span,
                        message: format!("`{}` both `realizes {}(…)` and is `silent`: a signal is an action of the law or it is none — keep one of the two clauses", who, action) });
                }
            }
            for (name, args) in &frame.bindings {
                let Some(action) = actions.iter().find(|a| &a.name == name) else { continue };   // said as an unknown term
                let signature = format!("{}({})", action.name, action.params.iter().map(|(p, t)| format!("{}: {}", p, t)).collect::<Vec<_>>().join(", "));
                let mut wrong: Vec<String> = Vec::new();
                if args.len() != action.params.len() {
                    wrong.push(format!("it gives {} argument(s)", args.len()));
                } else {
                    for (arg, (p, want)) in args.iter().zip(&action.params) {
                        let got = if arg.starts_with('"') { Some("String".to_string()) }
                            else if arg.trim_start_matches('-').chars().all(|c| c.is_ascii_digit()) { Some("Int".to_string()) }
                            else if let Some((key, slot)) = arg.split_once(" via ") {
                                if !sig.params.iter().any(|q| q.name == key) {
                                    wrong.push(format!("`{}` in `{}` is not a parameter of `{}`", key, arg, sig.name));
                                } else if !view.slots.iter().any(|s| s == slot) {
                                    wrong.push(format!("`{}` in `{}` is not a slot of `{}` (its slots: {}) — a link is a Map of the signal's own cell", slot, arg, view.name, view.slots.join(", ")));
                                }
                                continue;
                            }
                            else { sig.params.iter().find(|q| &q.name == arg).map(|q| crate::commands::describe::format_type(&q.ty.node)) };
                        // the program has a type named like the entity (`cell type Invoice
                        // = String`): the parameter bound to it should be one
                        if let Some(q) = sig.params.iter().find(|q| &q.name == arg) {
                            let nominal = crate::checker::nominal::declared();
                            if nominal.iter().any(|(n, _, _)| n == want) {
                                let written = crate::checker::nominal::shown(q.ty.span).unwrap_or_else(|| crate::commands::describe::format_type(&q.ty.node));
                                if &written != want {
                                    report.issues.push(Issue { kind: "law_maps_awaits", warning: true, span: *span,
                                        message: format!("`{}` realizes `{}({})`: `{}` is a `{}`, and the action's `{}` is a `{}` — the program declares `cell type {}`, so the parameter bound to it should have that type (`{}: {}`), or the binding names the wrong parameter",
                                            who, name, args.join(", "), arg, written, p, want, want, arg, want) });
                                }
                            }
                        }
                        match got {
                            None => wrong.push(format!("`{}` is not a parameter of `{}` (its parameters: {})", arg, sig.name, sig.params.iter().map(|q| q.name.clone()).collect::<Vec<_>>().join(", "))),
                            Some(t) => {
                                let fits = match want.as_str() { "Int" | "String" | "Bool" => &t == want, _ => t == "String" || t == "Int" || !["Bool", "Float"].contains(&t.as_str()) && !t.contains('<') };
                                if !fits { wrong.push(format!("`{}` is a {}, and `{}` is `{}: {}`", arg, t, p, p, want)); }
                            }
                        }
                    }
                }
                if !wrong.is_empty() {
                    report.issues.push(Issue { kind: "law_realizes_signature", warning: false, span: *span,
                        message: format!("`{}` realizes `{}({})`: {} — the action is `{}`", who, name, args.join(", "), wrong.join("; "), signature) });
                }
            }
        }
    }

    // RFC 0003, obligation 2 — closure by effects: a slot or a machine a
    // `maps` reads is under the law, and a signal that writes it is an
    // action of the law or says it is none. Judged on the frames.
    // cell -> what of it is under the law (a slot, a machine by name, or ""
    // for any machine of the cell) -> the states that read it. A `maps`
    // reads its own cell directly, and other cells — or its own — through
    // the read-only signals it calls: what those read is under the law too.
    let mut under_law: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
    for view in &cells {
        for m in &view.maps {
            let text = format!("{:?}", m.node.expr);
            let mut put = |cell: &str, what: &str| {
                let list = under_law.entry(cell.to_string()).or_default().entry(what.to_string()).or_default();
                if !list.contains(&m.node.state) { list.push(m.node.state.clone()); }
            };
            for slot in &view.slots {
                if text.contains(&format!("Ident(\"{}\")", slot)) { put(&view.name, slot); }
            }
            if text.contains("FnCall { name: \"get_status\"") || text.contains("FnCall { name: \"has_state\"") { put(&view.name, ""); }
            for part in text.split("FnCall { name: \"").skip(1) {
                let f = part.split('"').next().unwrap_or("");
                if crate::interpreter::builtins::registry::lookup(f).is_some() || f == "_coalesce" { continue; }
                let (cell, name) = f.split_once('.').unwrap_or((view.name.as_str(), f));
                let Some(frame) = cells.iter().find(|v| v.name == cell).and_then(|v| v.signals.iter().find(|(sg, _)| sg.name == name)).and_then(|(sg, _)| sg.frame.as_ref()) else { continue };
                for r in &frame.reads { put(cell, r); }
            }
        }
    }
    // RFC 0008: …and through the queries those call, to the end, in any cell.
    // What the closure did not reach before is kept apart: it is said as a
    // warning until edition 2028. cell -> slot -> (state, the queries read through)
    let mut through: BTreeMap<String, BTreeMap<String, Vec<(String, Vec<String>)>>> = BTreeMap::new();
    for view in &cells {
        for m in &view.maps {
            let mut seen: BTreeSet<String> = BTreeSet::new();
            let mut todo: Vec<(String, Vec<String>)> = reads_through(&m.node.expr, &view.name, &cells).into_iter().rev().map(|(w, _)| (w.clone(), vec![w])).collect();
            while let Some((who, path)) = todo.pop() {
                if !seen.insert(who.clone()) { continue; }
                let Some((cell, name)) = who.split_once('.') else { continue };
                let Some(frame) = cells.iter().find(|v| v.name == cell).and_then(|v| v.signals.iter().find(|(sg, _)| sg.name == name)).and_then(|(sg, _)| sg.frame.as_ref()) else { continue };
                for r in &frame.reads {
                    if under_law.get(cell).and_then(|u| u.get(r)).is_some_and(|st| st.contains(&m.node.state)) { continue; }
                    let list = through.entry(cell.to_string()).or_default().entry(r.clone()).or_default();
                    if !list.iter().any(|(st, _)| st == &m.node.state) { list.push((m.node.state.clone(), path.clone())); }
                }
                for c in &frame.calls {
                    let target = if c.contains('.') { c.clone() } else { format!("{}.{}", cell, c) };
                    let Some((tc, tn)) = target.split_once('.') else { continue };
                    if !cells.iter().any(|v| v.name == tc && v.signals.iter().any(|(sg, _)| sg.name == tn)) { continue; }
                    let mut p = path.clone(); p.push(target.clone());
                    todo.push((target, p));
                }
            }
        }
    }
    for view in &cells {
        let Some(reached) = through.get(&view.name) else { continue };
        for (sig, span) in &view.signals {
            let Some(frame) = &sig.frame else { continue };
            if !frame.bindings.is_empty() || frame.silent.is_some() { continue; }
            let touched: Vec<String> = frame.writes.iter().filter_map(|w| reached.get(w).map(|l| l.iter().map(|(st, path)| format!("writes `{}`, which `maps {}` reads through {}", w, st, path.iter().map(|q| format!("`{}`", q)).collect::<Vec<_>>().join(", "))).collect::<Vec<_>>().join(" and "))).collect();
            if touched.is_empty() { continue; }
            report.issues.push(Issue { kind: "law_unbound_effect", warning: true, span: *span,
                message: format!("`{}.{}` {}: it changes a state of the law and does not say which action of the law it is — write `realizes <Action>(…)` on the signal, or `silent \"<why no state of the law changes>\"` if it is none{}",
                    view.name, sig.name, touched.join(" and "), NEXT_EDITION) });
        }
    }
    // for the owner of the law: a state that only `silent` signals change is
    // changed by acts the law does not name
    {
        let mut by_state: BTreeMap<String, (Vec<String>, Vec<String>)> = BTreeMap::new();   // state -> (bound writers, silent writers)
        for view in &cells {
            let Some(under) = under_law.get(&view.name) else { continue };
            for (sig, _) in &view.signals {
                let Some(frame) = &sig.frame else { continue };
                for w in &frame.writes {
                    for st in under.get(w).into_iter().flatten() {
                        let e = by_state.entry(st.clone()).or_default();
                        let who = format!("{}.{}", view.name, sig.name);
                        if !frame.bindings.is_empty() { if !e.0.contains(&who) { e.0.push(who); } }
                        else if frame.silent.is_some() && !e.1.contains(&who) { e.1.push(who); }
                    }
                }
            }
        }
        for (st, (bound, silent)) in &by_state {
            if bound.is_empty() && !silent.is_empty() {
                let reading: Vec<String> = rules.iter().filter(|r| r.requires.iter().chain(r.always.iter()).any(|f| { let mut n = Vec::new(); cond_states(&f.cond, &mut n); n.contains(st) })).map(|r| r.id.clone()).collect();
                report.questions.push(Question {
                    id: format!("silent-state:{}", st),
                    text: format!("the state `{}` of the law is changed only by signals that say they are no action of the law ({}). Is one of them a business act the law should name as an `action` — or is it meant that no action of the law changes this state?", st, silent.iter().map(|w| format!("`{}`", w)).collect::<Vec<_>>().join(", ")),
                    fact: silent.join(", "), rules: reading, signals: silent.clone(),
                });
                report.hints.push(format!("`{}` — changed only by `silent` signals: {}", st, silent.iter().map(|w| format!("`{}`", w)).collect::<Vec<_>>().join(", ")));
            }
        }
    }
    // A guard that compares an Int state of an entity with a value the caller
    // gives. A state of an entity the program has never seen reads as its
    // default (0): with a small enough value the guard lets an unknown entity
    // through. Found by execution on the field project (`etat(x) > jour`, a
    // negative day); nothing in the law said the entity had to exist.
    for r in &rules {
        let Some(f) = &r.requires else { continue };
        // the entities the guard already asks a Bool state of, positively: taken as "it exists"
        fn asked(c: &Cond, neg: bool, out: &mut Vec<String>) {
            match c {
                Cond::Not(a) => asked(a, !neg, out),
                Cond::And(a, b) | Cond::Or(a, b) => { asked(a, neg, out); asked(b, neg, out); }
                Cond::Holds(_, p) => if !neg { out.push(p.clone()); },
                Cond::Cmp(..) => {}
            }
        }
        fn compared(c: &Cond, out: &mut Vec<(String, String, String)>) {
            match c {
                Cond::Not(a) => compared(a, out),
                Cond::And(a, b) | Cond::Or(a, b) => { compared(a, out); compared(b, out); }
                Cond::Holds(..) => {}
                Cond::Cmp(l, op, rr) => if op != "bare" {
                    for (x, y) in [(l, rr), (rr, l)] {
                        let against: Vec<&String> = y.leaves().into_iter().filter_map(|o| if let Operand::Param(p) = o { Some(p) } else { None }).collect();
                        if against.is_empty() { continue; }
                        for o in x.leaves() { if let Operand::State(st, p) = o { out.push((st.clone(), p.clone(), against[0].clone())); } }
                    }
                }
            }
        }
        // every rule on the same action guards the same call: what another rule asks of
        // the entity counts (the parameters are matched by their place, not their name)
        let mut exists = Vec::new();
        for other in rules.iter().filter_map(|o| o.requires.as_ref()).filter(|o| o.action == f.action) {
            let mut theirs = Vec::new();
            asked(&other.cond, false, &mut theirs);
            for name in theirs {
                if let Some(mine) = other.params.iter().position(|x| x == &name).and_then(|i| f.params.get(i)) { exists.push(mine.clone()); }
            }
        }
        let mut found = Vec::new();
        compared(&f.cond, &mut found);
        found.retain(|(_, p, _)| !exists.contains(p));
        found.dedup();
        if let Some((st, p, against)) = found.first() {
            report.questions.push(Question {
                id: format!("default-read:{}", r.id),
                text: format!("the guard of \"{}\" compares the state `{}({})` with `{}`, a value the caller gives, and asks nothing else of `{}`. A state of an entity the program has never seen reads as 0: with a `{}` small enough, the guard lets an unknown `{}` through. Is that meant — or should the rule also ask that `{}` exists (a Bool state of it: `… and known({})`)?",
                    r.id, st, p, against, p, against, p, p, p),
                fact: f.text.clone(), rules: vec![r.id.clone()], signals: Vec::new(),
            });
        }
    }
    for view in &cells {
        let Some(under) = under_law.get(&view.name) else { continue };
        for (sig, span) in &view.signals {
            let Some(frame) = &sig.frame else { continue };
            if !frame.bindings.is_empty() || frame.silent.is_some() { continue; }
            let mut touched: Vec<String> = frame.writes.iter().filter_map(|w| under.get(w).map(|st| format!("writes `{}`, which `maps {}` reads", w, st.join("`, `maps ")))).collect();
            for (machine, _, _) in &frame.moves {
                // a machine named in a frame, or the cell's own (""): under the law by its name or as "any"
                let states: Vec<String> = under.iter().filter(|(what, _)| what.is_empty() || what.as_str() == machine || (machine.is_empty() && !view.slots.contains(*what)))
                    .flat_map(|(_, st)| st.iter().cloned()).collect();
                if !states.is_empty() {
                    let line = format!("moves a machine of `{}`, whose state `maps {}` reads", view.name, states.join("`, `maps "));
                    if !touched.contains(&line) { touched.push(line); }
                }
            }
            if touched.is_empty() { continue; }
            let hint = frame.realizes.iter().find_map(|t| actions.iter().find(|a| &a.name == t))
                .map(|a| format!("realizes {}({})", a.name, a.params.iter().map(|(p, t)| format!("<{}: {}>", p, t)).collect::<Vec<_>>().join(", ")))
                .unwrap_or_else(|| "realizes <Action>(…)".to_string());
            let which = if hint.contains("<Action>") { format!(" (the actions of the law: {})", actions.iter().map(|a| format!("{}({})", a.name, a.params.iter().map(|(p, t)| format!("{}: {}", p, t)).collect::<Vec<_>>().join(", "))).collect::<Vec<_>>().join("; ")) } else { String::new() };
            report.issues.push(Issue { kind: "law_unbound_effect", warning: false, span: *span,
                message: format!("`{}.{}` {}: it changes a state of the law and does not say which action of the law it is — write `{}` on the signal{}, or `silent \"<why no state of the law changes>\"` if it is none",
                    view.name, sig.name, touched.join(" and "), hint, which) });
        }
    }
    // …and obligation 1's precondition: every state a rule needs is mapped
    for view in &cells {
        for (sig, span) in &view.signals {
            let Some(frame) = &sig.frame else { continue };
            for (name, _) in &frame.bindings {
                for rule in rules.iter().filter(|r| r.requires.as_ref().is_some_and(|f| &f.action == name)) {
                    let Some(f) = &rule.requires else { continue };
                    let mut needed: Vec<String> = Vec::new();
                    cond_states(&f.cond, &mut needed);
                    for st in needed {
                        if mapped.contains_key(&st) { continue; }
                        let decl = states.iter().find(|s| s.name == st);
                        report.issues.push(Issue { kind: "law_state_unmapped", warning: false, span: *span,
                            message: format!("the rule \"{}\" ({}) requires `{}` of `{}.{}`, and no `maps` of the program defines the state `{}`{} — write `maps {}({}) = <{} expression over the memory>` in `skeleton {}` (or in the skeleton that holds that fact)",
                                rule.id, rule.text, f.text, view.name, sig.name, st,
                                decl.map(|d| format!(" ({})", d.definition)).unwrap_or_default(), st,
                                decl.map(|d| d.entity.chars().next().unwrap_or('x').to_lowercase().to_string()).unwrap_or_else(|| "x".to_string()),
                                decl.map(|d| d.ty.clone()).unwrap_or_else(|| "Bool".to_string()), view.name) });
                    }
                }
            }
        }
    }

    // the signals that realize a term, and what each serves
    let mut proved_anywhere: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for view in &cells {
        for (sig, span) in &view.signals {
            let Some(frame) = &sig.frame else { continue };
            let who = format!("{}.{}", view.name, sig.name);
            for t in &frame.realizes {
                // `realizes "ID"`: one rule (RFC 0007)
                if let Some(id) = t.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
                    if !known(id) {
                        report.issues.push(Issue { kind: "law_unknown_rule", warning: false, span: *span,
                            message: format!("`{}` realizes the rule \"{}\", a rule no law of the program declares", who, id) });
                    }
                    continue;
                }
                if !terms.contains(t.as_str()) {
                    report.issues.push(Issue { kind: "law_unknown_term", warning: false, span: *span,
                        message: format!("`{}` realizes `{}`, a term no law of the program declares — the terms are {}", who, t, terms.iter().cloned().collect::<Vec<_>>().join(", ")) });
                }
            }
            let mut proved = BTreeSet::new();
            for id in &frame.under {
                if !known(id) {
                    report.issues.push(Issue { kind: "law_unknown_rule", warning: false, span: *span,
                        message: format!("`{}` is `under \"{}\"`, a rule no law of the program declares", who, id) });
                } else if frame.conditions.is_empty() {
                    report.issues.push(Issue { kind: "law_unguarded_under", warning: false, span: *span,
                        message: format!("`{}` is `under {}` but its frame has no guarded edge (`moves a -> b when Other.state`): nothing in it serves the rule — guard the edge, or put `under \"{}\"` on the `require` of its handler", who, said(id), id) });
                } else {
                    proved.insert(id.clone());
                    proved_anywhere.entry(id.clone()).or_default().push(who.clone());
                }
            }
            for (id, why) in &frame.exempt {
                if !known(id) {
                    report.issues.push(Issue { kind: "law_unknown_rule", warning: false, span: *span,
                        message: format!("`{}` is `exempt \"{}\"`, a rule no law of the program declares", who, id) });
                } else if why.trim().is_empty() {
                    report.issues.push(Issue { kind: "law_exempt_reason", warning: false, span: *span,
                        message: format!("`{}` is exempt from the rule {} without a reason — say why it does not apply: `exempt \"{}\" \"…\"`", who, said(id), id) });
                }
            }
            if frame.realizes.is_empty() { continue; }
            let served = served_by(view, &sig.name);
            report.realizations.push(Realization {
                cell: view.name.clone(), signal: sig.name.clone(), terms: frame.realizes.clone(),
                checked: served.iter().filter(|(id, refusal)| *refusal && known(id)).map(|(id, _)| id.clone()).collect(),
                handled: served.iter().filter(|(id, refusal)| !*refusal && known(id)).map(|(id, _)| id.clone()).collect(),
                proved, exempt: frame.exempt.clone(), bindings: frame.bindings.clone(), hole: view.holes.contains(&sig.name), span: *span,
            });
        }
    }

    // an exemption is a judgment on one signal: the same words many times
    // are a template, and a template judges nothing
    {
        let mut by_reason: BTreeMap<String, usize> = BTreeMap::new();
        let mut total = 0usize;
        for r in &report.realizations {
            for (_, why) in &r.exempt {
                total += 1;
                // the words, without the names and numbers a script would vary
                let shape: String = why.split_whitespace().filter(|w| !w.chars().any(|c| c.is_ascii_digit() || c == '`' || c == '"' || c == '.' && w.len() > 1 && w.chars().next().is_some_and(char::is_uppercase))).collect::<Vec<_>>().join(" ").to_lowercase();
                *by_reason.entry(shape).or_default() += 1;
            }
        }
        let repeated: usize = by_reason.values().filter(|n| **n >= 5).sum();
        if repeated > 0 {
            let top = by_reason.iter().max_by_key(|(_, n)| **n).map(|(w, n)| format!("{} times: \"{}\"", n, w)).unwrap_or_default();
            report.issues.push(Issue { kind: "law_maps_awaits", warning: true, span: none,
                message: format!("{} of the program's {} `exempt` share their reason with at least four others ({}) — an exemption says why ONE signal is outside ONE rule; the same words many times are a template. If a term makes many signals owe rules that do not concern them, the term is too broad: that is said to the owner of the law, not exempted signal by signal", repeated, total, top) });
        }
    }

    // RFC 0014 §2: `initially` against the skeleton — the `maps` read on a memory where nothing is stored
    {
        fn machine_of(cells: &[Spanned<CellDef>], name: &str) -> Option<String> {
            for c in cells {
                if c.node.name == name { return c.node.sections.iter().find_map(|x| match &x.node { Section::State(sm) => Some(sm.initial.clone()), _ => None }); }
                for x in &c.node.sections { if let Section::Interior(i) = &x.node { if let Some(m) = machine_of(&i.cells, name) { return Some(m); } } }
            }
            None
        }
        let initial_of = |cell: &str| machine_of(&program.cells, cell);
        let spans = maps_reading(program);
        let (starts, _) = starts(program, laws);
        for m in &starts {
            let mut clauses = Vec::new();
            start_clauses(&m.cond, &m.var, &initial_of, &mut clauses);
            for (verdict, clause, read) in clauses {
                let span = read.first().and_then(|(st, _, _)| spans.iter().find(|(_, s, _, _)| s == st)).map(|(_, _, sp, _)| *sp).unwrap_or(none);
                let seen = read.iter().map(|(st, v, how)| match v {
                    Some(v) => format!("the skeleton starts `{}` at {} (`{}`)", st, v, how),
                    None => format!("what `{}` gives where nothing is stored is not read here (`{}`: it reads its key otherwise than as the key of a slot or of the machine, or it calls a signal)", st, how),
                }).collect::<Vec<_>>().join("; ");
                match verdict {
                    Some(true) => {}
                    Some(false) => report.issues.push(Issue { kind: "law_initially", warning: false, span,
                        message: format!("`initially {}: {}` does not hold of an entity nothing has touched: {} — the law says where an entity starts and the skeleton starts it elsewhere: change the default of the `maps` (or the initial state of the machine), or ask the owner of the law", m.var, clause, seen) }),
                    None => report.issues.push(Issue { kind: "law_initially_unread", warning: true, span,
                        message: format!("`initially {}: {}` is not judged by `check`: {} — `soma verify --rules` proves it of the memory before any call", m.var, clause, seen) }),
                }
            }
        }
    }

    // RFC 0014 §3, cases 0 and 2: an effect is judged when the signal ends, on what the whole body did
    {
        let with_effect: BTreeSet<&String> = laws.iter().flat_map(|l| l.rules.iter()).flat_map(|r| r.effects.iter()).map(|f| &f.action).collect();
        fn tasks(cells: &[Spanned<CellDef>], out: &mut BTreeSet<(String, String)>) {
            for c in cells {
                for x in &c.node.sections {
                    match &x.node {
                        Section::OnSignal(on) if on.properties.iter().any(|p| p == "task") => { out.insert((c.node.name.clone(), on.signal_name.clone())); }
                        Section::Interior(i) => tasks(&i.cells, out),
                        _ => {}
                    }
                }
            }
        }
        let mut task: BTreeSet<(String, String)> = BTreeSet::new();
        tasks(&program.cells, &mut task);
        for view in &cells {
            for (sig, span) in &view.signals {
                let Some(frame) = &sig.frame else { continue };
                let Some((action, _)) = frame.bindings.iter().find(|(a, _)| with_effect.contains(a)) else { continue };
                if task.contains(&(view.name.clone(), sig.name.clone())) {
                    report.issues.push(Issue { kind: "law_effect_task", warning: false, span: *span,
                        message: format!("`{}.{}` is a `[task]` handler and realizes `{}`, whose effect is judged when the signal ends: the steps of a task are kept one by one, so there is no one \"after\" to judge — let the task call a signal that realizes `{}` in one go", view.name, sig.name, action, action) });
                }
                for callee in &frame.calls {
                    let Some((other, _)) = view.signals.iter().find(|(o, _)| &o.name == callee) else { continue };
                    let Some((theirs, _)) = other.frame.as_ref().and_then(|f| f.bindings.iter().find(|(a, _)| a != action)) else { continue };
                    report.issues.push(Issue { kind: "law_effect_composed", warning: true, span: *span,
                        message: format!("`{}` realizes `{}`, whose effect is judged when `{}` ends, and calls `{}`, which realizes `{}`: the effect of `{}` will be judged on both moves, and an honest body refused — give each action its own signal, and let an entry that realizes nothing call them in turn", sig.name, action, sig.name, callee, theirs, action) });
                }
            }
        }
    }

    // the tests: those of the project's files, and those of this program
    let mut tested: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (id, names) in tests_beside {
        if known(id) { tested.insert(id.clone(), names.clone()); }
    }
    for (name, ids, span, refuses) in &tests {
        for id in ids {
            // a rule with a formal reading is kept by a refusal: a test that
            // shows only the allowed case shows nothing of the rule
            if !refuses && rules.iter().any(|r| &r.id == id && r.requires.is_some()) {
                report.issues.push(Issue { kind: "law_untested_rule", warning: true, span: *span,
                    message: format!("the test `{}` is `under \"{}\"` and refuses nothing: a test of a rule shows a case the rule forbids — add `assert_fails <the forbidden call> matching \"{}\"`", name, id, id) });
            }
            if !known(id) {
                report.issues.push(Issue { kind: "law_unknown_rule", warning: false, span: *span,
                    message: format!("the test `{}` is `under \"{}\"`, a rule no law of the program declares", name, id) });
            } else {
                let list = tested.entry(id.clone()).or_default();
                if !list.contains(name) { list.push(name.clone()); }
            }
        }
    }

    // rule by rule, in the order of the law
    for rule in &rules {
        let mut status = RuleStatus { rule: (*rule).clone(), served: Vec::new(), exempt: Vec::new(), missing: Vec::new(), tests: tested.get(&rule.id).cloned().unwrap_or_default(),
            results: BTreeMap::new(), refuted_by: Vec::new(), stale_refutations: Vec::new(), awaiting: Vec::new(), owed: Vec::new() };
        for who in proved_anywhere.get(&rule.id).into_iter().flatten() { status.served.push((who.clone(), "proved")); }
        {
            let mut needed: Vec<String> = Vec::new();
            for f in rule.requires.iter().chain(rule.always.iter()) { cond_states(&f.cond, &mut needed); }
            for st in &needed {
                for who in awaiting.get(st).into_iter().flatten() { if !status.awaiting.contains(who) { status.awaiting.push(who.clone()); } }
            }
        }
        // a rule with a formal reading is served by the guard derived from
        // it (RFC 0003): a refusal or a branch tagged by hand no longer counts
        let formal = rule.requires.as_ref();
        if formal.is_none() && rule.always.is_none() {
            for who in checked_anywhere.get(&rule.id).into_iter().flatten() {
                if !status.served.iter().any(|(w, _)| w == who) { status.served.push((who.clone(), "checked")); }
            }
            for who in handled_anywhere.get(&rule.id).into_iter().flatten() {
                if !status.served.iter().any(|(w, _)| w == who) { status.served.push((who.clone(), "handled")); }
            }
        }
        for r in &report.realizations {
            let by_rule = r.terms.contains(&format!("\"{}\"", rule.id));
            if !by_rule && !r.terms.iter().any(|t| rule.about.contains(t)) { continue; }
            // RFC 0008: a signal owes the rules of its own law. A rule of
            // another law about a term this signal realizes is owed there.
            if !by_rule && cells.iter().find(|v| v.name == r.cell).and_then(|v| v.of.as_ref()).is_some_and(|m| m != &rule.law) { continue; }
            let who = format!("{}.{}", r.cell, r.signal);
            if formal.is_none() && rule.always.is_some() { continue; }   // served by its monitor
            // RFC 0014: a rule that says what the action changes is served by the control derived from its `effect`
            if rule.effects.iter().any(|e| r.bindings.iter().any(|(a, _)| a == &e.action)) {
                if !status.served.iter().any(|(w, _)| w == &who) { status.served.push((who.clone(), "derived")); }
                if !formal.is_some_and(|f| r.bindings.iter().any(|(a, _)| a == &f.action)) { continue; }
            }
            if let Some(f) = formal {
                if r.proved.contains(&rule.id) {
                    if !status.served.iter().any(|(w, _)| w == &who) { status.served.push((who, "proved")); }
                } else if r.bindings.iter().any(|(a, _)| a == &f.action) {
                    if !status.served.iter().any(|(w, _)| w == &who) { status.served.push((who, "derived")); }
                } else if r.terms.contains(&f.action) || by_rule {
                    let action = laws.iter().flat_map(|l| l.actions.iter()).find(|a| a.name == f.action);
                    let shape = action.map(|a| a.params.iter().map(|(p, t)| format!("<{}: {}>", p, t)).collect::<Vec<_>>().join(", ")).unwrap_or_default();
                    report.issues.push(Issue { kind: "law_unserved_realization", warning: false, span: r.span,
                        message: format!("the rule \"{}\" ({}{}) has a formal reading — `requires {}({}): {}` — and `{}` realizes `{}` without saying with which arguments: write `realizes {}({})` on its signal, and the guard is derived from the rule (a refusal written by hand `under \"{}\"` no longer serves it)",
                            rule.id, rule.text, if rule.source.is_empty() { String::new() } else { format!(" — {}", rule.source) }, f.action, f.params.join(", "), f.text, who, f.action, f.action, shape, rule.id) });
                    status.missing.push(who);
                }
                continue;
            }
            if let Some((_, why)) = r.exempt.iter().find(|(id, _)| id == &rule.id) {
                status.exempt.push((who, why.clone()));
            } else if r.proved.contains(&rule.id) || r.checked.contains(&rule.id) || r.handled.contains(&rule.id) {
                // served through a helper of the cell: say it under the signal's name too
                let how = if r.proved.contains(&rule.id) { "proved" } else if r.checked.contains(&rule.id) { "checked" } else { "handled" };
                if !status.served.iter().any(|(w, _)| w == &who) { status.served.push((who, how)); }
            } else {
                let term = r.terms.iter().find(|t| rule.about.contains(t)).cloned().unwrap_or_else(|| format!("\"{}\"", rule.id));
                if r.hole {
                    // no body yet: the rule is owed by the flesh, as the body is
                    report.owed.push(Owed { rule: rule.id.clone(), signal: who.clone(),
                        text: format!("{}{}", rule.text, if rule.source.is_empty() { String::new() } else { format!(" ({})", rule.source) }),
                        message: format!("the rule \"{}\" ({}{}) is owed by `{}`, which realizes `{}` and has no body yet — its body serves it: a refusal `under \"{}\"` (or the statement `under \"{}\"` in the branch that handles the case)",
                            rule.id, rule.text, if rule.source.is_empty() { String::new() } else { format!(" — {}", rule.source) }, who, term, rule.id, rule.id) });
                    status.owed.push(who.clone());
                    status.missing.push(who);
                    continue;
                }
                report.issues.push(Issue { kind: "law_unserved_realization", warning: false, span: r.span,
                    message: format!("the rule \"{}\" ({}{}) is not served in `{}`, which realizes `{}` — add a refusal `under \"{}\"` to its handler (or the statement `under \"{}\"` in the branch that handles the case), or `exempt \"{}\" \"<why it does not apply>\"` to its signal",
                        rule.id, rule.text, if rule.source.is_empty() { String::new() } else { format!(" — {}", rule.source) }, who, term, rule.id, rule.id, rule.id) });
                status.missing.push(who);
            }
        }
        // a rule that says what always holds, each of its states mapped: its
        // monitor is derived — judged when a trace is played (`soma refute`)
        if let Some(f) = &rule.always {
            let mut needed: Vec<String> = Vec::new();
            cond_states(&f.cond, &mut needed);
            let missing: Vec<String> = needed.iter().filter(|st| !mapped.contains_key(*st)).cloned().collect();
            if missing.is_empty() {
                if status.served.is_empty() { status.served.push(("its monitor, derived from the rule".to_string(), "monitored")); }
            } else {
                for st in missing {
                    let decl = states.iter().find(|d| d.name == st);
                    report.issues.push(Issue { kind: "law_state_unmapped", warning: false, span: none,
                        message: format!("the rule \"{}\" ({}) says `always {}`, and no `maps` of the program defines the state `{}`{} — write `maps {}({}) = <{} expression over the memory>` in the skeleton that holds that fact",
                            rule.id, rule.text, f.text, st, decl.map(|d| format!(" ({})", d.definition)).unwrap_or_default(), st, f.params[0],
                            decl.map(|d| d.ty.clone()).unwrap_or_else(|| "Int".to_string())) });
                }
                status.missing.push("(a state with no `maps`)".to_string());
            }
        }
        // (said once: when a signal that realizes one of its terms is named
        // above as not serving it, that is the place to serve it)
        if status.served.is_empty() && status.missing.is_empty() {
            report.issues.push(Issue { kind: "law_unserved_rule", warning: false, span: none,
                message: format!("the rule \"{}\" ({}{}) of the law {} is served by nothing in the program — a refusal `require … else Tag \"…\" under \"{}\"` where it applies, or a guarded edge in a frame `under \"{}\"`",
                    rule.id, rule.text, if rule.source.is_empty() { String::new() } else { format!(" — {}", rule.source) }, rule.law, rule.id, rule.id) });
        } else if !status.served.is_empty() && status.tests.is_empty() {
            report.issues.push(Issue { kind: "law_untested_rule", warning: true, span: none,
                message: format!("the rule \"{}\" ({}) has no test: `cell test Name under \"{}\" {{ … }}` with a case it refuses", rule.id, rule.text, rule.id) });
        }
        report.rules.push(status);
    }
    // a term that many signals realize and many rules in sentences speak of:
    // each of those signals owes each of those rules — the owner says whether
    // that is meant, or whether the term is too broad
    {
        let names: BTreeSet<&str> = laws.iter().flat_map(|l| l.terms.iter().chain(l.entities.iter()).map(|t| t.name.as_str()).chain(l.actions.iter().map(|a| a.name.as_str()))).collect();
        for term in names {
            let about: Vec<String> = rules.iter().filter(|r| r.requires.is_none() && r.always.is_none() && r.about.iter().any(|t| t == term)).map(|r| r.id.clone()).collect();
            let by: Vec<String> = report.realizations.iter().filter(|r| r.terms.iter().any(|t| t == term)).map(|r| format!("{}.{}", r.cell, r.signal)).collect();
            if about.len() < 3 || by.len() < 3 { continue; }
            report.questions.push(Question {
                id: format!("broad-term:{}", term),
                text: format!("`{}` is realized by {} signals and {} rules in sentences speak of it: each of those signals owes each of those rules ({} debts). Does every one of them owe every one — or is the term too broad, and to be split so that a signal owes only what concerns it? (Without touching the law: a signal that says `realizes \"ID\"` owes that one rule.)", term, by.len(), about.len(), by.len() * about.len()),
                fact: format!("{} signals, {} rules", by.len(), about.len()), rules: about, signals: by,
            });
        }
    }

    report
}

// ── what `soma law` prints ───────────────────────────────────────────

fn rule_block(s: &RuleStatus, laws: &[Law], realizations: &[Realization], full: bool) -> String {
    let mut out = format!("  {:<10} {}\n", format!("\"{}\"", s.rule.id), s.rule.text);
    // a guard whose state awaits a body judges nothing yet: said beside the status
    let awaits = if s.awaiting.is_empty() { String::new() } else { format!(" (derived, awaiting {})", s.awaiting.join(", ")) };
    out.push_str(&format!("             status   {}{}{}\n", s.status(), awaits, if s.tests.is_empty() && !s.served.is_empty() { ", no test" } else { "" }));
    if !s.rule.source.is_empty() { out.push_str(&format!("             source   {}\n", s.rule.source)); }
    if !s.rule.owner.is_empty() { out.push_str(&format!("             owner    {}\n", s.rule.owner)); }
    if !s.rule.about.is_empty() { out.push_str(&format!("             about    {}\n", s.rule.about.join(", "))); }
    if let Some(f) = &s.rule.requires { out.push_str(&format!("             formal   requires {}({}): {}\n", f.action, f.params.join(", "), f.text)); }
    for f in &s.rule.effects { out.push_str(&format!("             formal   effect {}({}): {}\n", f.action, f.params.join(", "), f.text)); }
    if let Some(f) = &s.rule.always {
        out.push_str(&format!("             formal   always {}\n", f.text));
        // RFC 0014: this table runs no solver — where the proof on the law is asked
        if laws.iter().any(|l| l.rules.iter().any(|r| !r.effects.is_empty())) { out.push_str("             proof    on the law alone: `soma law <file> --prove` (then `held` on the code, or why not)\n"); }
    }
    else { out.push_str("             monitor  none: the rule says nothing that always holds (`always p: …`) — `soma refute` cannot judge it\n"); }
    // RFC 0008: the laws the rule touches
    if full && laws.len() > 1 {
        let (sup, lower) = support(laws, &s.rule);
        out.push_str(&format!("             support  {}{}\n", sup.join(", "), if lower { "   (a lower bound: a sentence that names no symbol of another law may still lean on one)" } else { "" }));
    }
    if full {
        for t in &s.rule.about {
            if let Some(term) = laws.iter().flat_map(|l| l.terms.iter().chain(l.entities.iter())).find(|x| &x.name == t) {
                out.push_str(&format!("             term     {}: {}\n", term.name, term.definition));
            }
            if let Some(a) = laws.iter().flat_map(|l| l.actions.iter()).find(|x| &x.name == t) {
                out.push_str(&format!("             action   {}({}): {}\n", a.name, a.params.iter().map(|(p, ty)| format!("{}: {}", p, ty)).collect::<Vec<_>>().join(", "), a.definition));
            }
            let who: Vec<String> = realizations.iter().filter(|r| r.terms.contains(t)).map(|r| format!("{}.{}", r.cell, r.signal)).collect();
            out.push_str(&format!("             realized {}: {}\n", t, if who.is_empty() { "by no signal of the program".to_string() } else { who.join(", ") }));
        }
    }
    for (who, how) in &s.served { out.push_str(&format!("             served   {} ({})\n", who, how)); }
    for (who, why) in &s.exempt { out.push_str(&format!("             exempt   {} — {}\n", who, why)); }
    for who in &s.missing {
        // a hole owes the rule; a body that does not serve it forgot it
        if s.owed.contains(who) { out.push_str(&format!("             owed     {} — no body yet\n", who)); }
        else { out.push_str(&format!("             MISSING  {}\n", who)); }
    }
    if !s.tests.is_empty() {
        let shown: Vec<String> = s.tests.iter().map(|t| match s.results.get(t) {
            Some(&"passes") => format!("{} (passes)", t), Some(&"fails") => format!("{} (FAILS)", t), Some(r) => format!("{} ({})", t, r), None => t.clone(),
        }).collect();
        out.push_str(&format!("             tests    {}\n", shown.join(", ")));
    }
    for (trace, what) in &s.refuted_by { out.push_str(&format!("             REFUTED  by {} — {}\n", trace, what)); }
    for trace in &s.stale_refutations { out.push_str(&format!("             trace    {} does not refute it\n", trace)); }
    out
}

/// What the evidence says against a rule: a refutation the project keeps, a test that fails.
pub fn evidence_lines(report: &Report) -> Vec<String> {
    let mut out = Vec::new();
    for s in &report.rules {
        for (trace, what) in &s.refuted_by {
            out.push(format!("the rule \"{}\" ({}) is refuted by {} — {} — correct the body the trace goes through (`soma refute <file> --trace {}` replays it)", s.rule.id, s.rule.text, trace, what, trace));
        }
        for (test, result) in &s.results {
            if *result != "fails" { continue; }
            // the law refused the call first, for ANOTHER rule: the body under
            // this rule was never reached — one rule covers the other on that case
            let first: Vec<&String> = report.refused_first.get(test).into_iter().flatten().filter(|id| **id != s.rule.id).collect();
            if !first.is_empty() && s.rule.requires.is_none() && s.rule.always.is_none() {
                out.push(format!("the test `{}` under the rule \"{}\" ({}) fails, and not through the body: the law refuses its call first, for the rule{} {} — a guard derived from a formal rule runs before any body, so on that case nothing the body does can serve \"{}\". Either the formal rule covers this one (a question for the owner of the law), or the test needs a case the formal rule lets through",
                    test, s.rule.id, s.rule.text, if first.len() == 1 { "" } else { "s" }, first.iter().map(|id| format!("\"{}\"", id)).collect::<Vec<_>>().join(", "), s.rule.id));
            } else {
                out.push(format!("the test `{}` under the rule \"{}\" ({}) fails — `soma test` shows the assertion", test, s.rule.id, s.rule.text));
            }
        }
    }
    out
}

/// The conformity table, in the order of the law; `only`: one rule, in full.
pub fn render(loaded: &Loaded, report: &Report, lock: &Result<Option<String>, ()>, only: Option<&str>) -> String {
    let mut out = String::new();
    for law in &loaded.laws {
        let rules: Vec<&RuleStatus> = report.rules.iter().filter(|s| s.rule.law == law.name && only.map_or(true, |id| s.rule.id == id)).collect();
        if rules.is_empty() { continue; }
        out.push_str(&format!("law {} ({}) — {}\n", law.name, law.file, match lock { Ok(None) => "as locked", Ok(Some(_)) => "DIFFERS from law.lock", Err(()) => "not locked yet" }));
        for s in rules { out.push_str(&rule_block(s, &loaded.laws, &report.realizations, only.is_some())); }
        out.push('\n');
    }
    if only.is_none() {
        let count = |st: &str| report.rules.iter().filter(|s| s.status() == st).count();
        // what is against a rule, and a rule only monitored, are said only when there is one
        let mut extra = String::new();
        for st in ["refuted", "failing", "monitored", "owed"] { if count(st) > 0 { extra.push_str(&format!("{} {}, ", count(st), if st == "monitored" || st == "owed" { st.to_string() } else { st.to_uppercase() })); } }
        out.push_str(&format!("{} rule(s): {}{} proved, {} checked, {} handled, {} incomplete, {} unserved; {} without a test\n",
            report.rules.len(), extra, count("proved"), count("checked"), count("handled"), count("incomplete"), count("unserved"),
            report.rules.iter().filter(|s| s.tests.is_empty()).count()));
        out.push_str(&format!("{} of the program's {} `require` serve a rule\n", report.requires_under, report.requires));
        if let Some(note) = owed_note(report) { out.push_str(&format!("{}\n", note)); }
        let open = open_questions(loaded, report).len();
        if open > 0 { out.push_str(&format!("○ {} question{} for the owner of the law — `soma law <file> --questions`\n", open, if open == 1 { "" } else { "s" })); }
    }
    out
}

/// Only what fails, as a work list.
pub fn todo(loaded: &Loaded, report: &Report, lock: &Result<Option<String>, ()>) -> String {
    let mut lines: Vec<String> = loaded.errors.clone();
    if let Ok(Some(m)) = lock { lines.push(m.clone()); }
    lines.extend(report.issues.iter().map(|i| format!("{}{}", if i.warning { "(warning) " } else { "" }, i.message)));
    lines.extend(evidence_lines(report));
    if lines.is_empty() && report.owed.is_empty() { return "nothing to do: every rule of the law is served and tested\n".to_string(); }
    let mut out: String = lines.iter().enumerate().map(|(n, l)| format!("{}. {}\n", n + 1, l)).collect();
    // what the holes owe is not a fault: it is the work list of the flesh
    if let Some(note) = owed_note(report) {
        out.push_str(&format!("{}\n", note));
        let mut by_signal: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for o in &report.owed { by_signal.entry(o.signal.as_str()).or_default().push(o.rule.as_str()); }
        for (signal, rules) in by_signal { out.push_str(&format!("  {} owes {}\n", signal, rules.iter().map(|r| format!("\"{}\"", r)).collect::<Vec<_>>().join(", "))); }
    }
    out
}

/// One line for the rules the holes owe, or nothing.
pub fn owed_note(report: &Report) -> Option<String> {
    if report.owed.is_empty() { return None; }
    let signals: BTreeSet<&str> = report.owed.iter().map(|o| o.signal.as_str()).collect();
    let n = report.owed.len();
    Some(format!("○ {} rule{} of the law still owed by the flesh — {} signal{} with no body yet realize{} their terms; each is served when its body is written",
        n, if n == 1 { "" } else { "s" }, signals.len(), if signals.len() == 1 { "" } else { "s" }, if signals.len() == 1 { "s" } else { "" }))
}

/// What the holes of a program owe to the law of its project: (rule, `Cell.signal`).
pub fn owed(program: &Program, root: &std::path::Path) -> Report {
    let manifest = crate::pkg::manifest::Manifest::load(&root.join("soma.toml")).ok();
    let loaded = load(manifest.as_ref(), root);
    if loaded.laws.is_empty() { return Report::default(); }
    analyse(program, &loaded.laws, &BTreeMap::new())
}

pub fn json(loaded: &Loaded, report: &Report, lock: &Result<Option<String>, ()>) -> serde_json::Value {
    serde_json::json!({
        "laws": loaded.laws.iter().map(|l| serde_json::json!({
            "name": l.name, "file": l.file,
            "terms": l.terms.iter().map(|t| serde_json::json!({"name": t.name, "definition": t.definition})).collect::<Vec<_>>(),
            "entities": l.entities.iter().map(|t| serde_json::json!({"name": t.name, "definition": t.definition})).collect::<Vec<_>>(),
            "states": l.states.iter().map(|s| serde_json::json!({"name": s.name, "entity": s.entity, "type": s.ty, "definition": s.definition})).collect::<Vec<_>>(),
            "actions": l.actions.iter().map(|a| serde_json::json!({"name": a.name, "definition": a.definition,
                "params": a.params.iter().map(|(p, t)| serde_json::json!({"name": p, "type": t})).collect::<Vec<_>>()})).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "lock": match lock { Ok(None) => "as_locked", Ok(Some(_)) => "differs", Err(()) => "absent" },
        "rules": report.rules.iter().map(|s| serde_json::json!({
            "id": s.rule.id, "text": s.rule.text, "law": s.rule.law, "source": s.rule.source, "owner": s.rule.owner,
            "about": s.rule.about, "status": s.status(),
            "served": s.served.iter().map(|(w, h)| serde_json::json!({"signal": w, "how": h})).collect::<Vec<_>>(),
            "exempt": s.exempt.iter().map(|(w, y)| serde_json::json!({"signal": w, "why": y})).collect::<Vec<_>>(),
            "missing": s.missing, "tests": s.tests, "awaiting": s.awaiting,
            "requires": s.rule.requires.as_ref().map(|f| serde_json::json!({"action": f.action, "params": f.params, "condition": f.text})),
            "always": s.rule.always.as_ref().map(|f| f.text.clone()),
            "test_results": s.results,
            "refuted_by": s.refuted_by.iter().map(|(t, w)| serde_json::json!({"trace": t, "shows": w})).collect::<Vec<_>>(),
            "no_longer_refuting": s.stale_refutations,
        })).collect::<Vec<_>>(),
        "todo": loaded.errors.iter().cloned().chain(report.issues.iter().map(|i| i.message.clone())).chain(evidence_lines(report)).collect::<Vec<_>>(),
        "hints": report.hints,
        "questions": report.questions.iter().map(|q| serde_json::json!({
            "id": q.id, "text": q.text, "fact": q.fact, "rules": q.rules, "signals": q.signals,
            "open": !loaded.decisions.iter().any(|d| d.question == q.id && (d.fact.is_empty() || d.fact == q.fact)),
        })).collect::<Vec<_>>(),
        "owed": report.owed.iter().map(|o| serde_json::json!({"rule": o.rule, "signal": o.signal})).collect::<Vec<_>>(),
        "requires": report.requires, "requires_under": report.requires_under,
    })
}
