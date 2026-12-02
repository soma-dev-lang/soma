//! RFC 0014 §4 — `soma law --prove`: what the law says always holds, proved
//! on the law alone. No code is read. For each rule with an `always`:
//! the base (`initially` implies it) and one step per action (the rules
//! before, every `requires` and every `effect` of the action imply the rule
//! after, of each entity the action names). The judge is Dafny.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use crate::checker::law::{self, Cond, Law, Operand, OLD};

fn ident(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    format!("{}{}", if t.chars().next().is_some_and(|c| c.is_ascii_digit()) { "r" } else { "" }, t)
}

/// A condition of the law in Dafny. A state is a function of the entity:
/// `pre` names it as it was (`b_left`), `post` as it is (`a_left`). In a
/// `requires` and in a rule "before" both are the same.
fn cond(c: &Cond, pre: &str, post: &str, bind: &dyn Fn(&str) -> String) -> String {
    let state = |s: &str, p: &str| match s.strip_prefix(OLD) { Some(b) => format!("{}{}({})", pre, ident(b), bind(p)), None => format!("{}{}({})", post, ident(s), bind(p)) };
    let leaf = |o: &Operand| match o { Operand::State(s, p) => state(s, p), Operand::Param(p) => bind(p), Operand::Int(n) => if *n < 0 { format!("({})", n) } else { n.to_string() }, Operand::Sum(_) => "0".to_string() };
    let operand = |o: &Operand| match o {
        Operand::Sum(ts) => format!("({})", ts.iter().enumerate().map(|(i, (minus, t))| format!("{}{}", if *minus { " - " } else if i == 0 { "" } else { " + " }, leaf(t))).collect::<String>()),
        o => leaf(o),
    };
    match c {
        Cond::Not(a) => format!("!({})", cond(a, pre, post, bind)),
        Cond::And(a, b) => format!("(({}) && ({}))", cond(a, pre, post, bind), cond(b, pre, post, bind)),
        Cond::Or(a, b) => format!("(({}) || ({}))", cond(a, pre, post, bind), cond(b, pre, post, bind)),
        Cond::Holds(s, p) => state(s, p),
        Cond::Cmp(l, op, r) => format!("({} {} {})", operand(l), op, operand(r)),
    }
}

fn states_of(c: &Cond, out: &mut BTreeSet<String>, old: bool) {
    let mut leaf = |o: &Operand| for t in o.leaves() { if let Operand::State(s, _) = t { if s.starts_with(OLD) == old { out.insert(s.strip_prefix(OLD).unwrap_or(s).to_string()); } } };
    match c {
        Cond::Not(a) => states_of(a, out, old),
        Cond::And(a, b) | Cond::Or(a, b) => { states_of(a, out, old); states_of(b, out, old); }
        Cond::Holds(s, _) => if s.starts_with(OLD) == old { out.insert(s.strip_prefix(OLD).unwrap_or(s).to_string()); },
        Cond::Cmp(l, _, r) => { leaf(l); leaf(r); }
    }
}

/// One lemma of the model: what it is about, and its lines.
struct Lemma { rule: String, part: String, kind: Kind, from: usize, to: usize }
#[derive(PartialEq, Clone, Copy)]
enum Kind { Base, Step, /// expected NOT to be proved
    Never }

pub struct Verdict { pub rule: String, pub text: String, pub verdict: &'static str, pub why: String, pub parts: Vec<String>,
    /// on the code: "held", or why it is not
    pub held: Result<(), String> }

/// What the program gives the law: the states it maps, the actions a signal realizes.
fn on_the_code(path: &PathBuf) -> (BTreeSet<String>, BTreeSet<String>) {
    let source = super::read_source(path);
    let file_str = path.display().to_string();
    let tokens = super::lex_with_location(&source, Some(&file_str));
    let mut program = super::parse_with_location(tokens, Some(&source), Some(&file_str));
    super::resolve_imports(&mut program, path);
    fn walk(cells: &[crate::ast::Spanned<crate::ast::CellDef>], maps: &mut BTreeSet<String>, realized: &mut BTreeSet<String>) {
        for c in cells {
            for m in &c.node.maps { maps.insert(m.node.state.clone()); }
            for s in &c.node.sections {
                match &s.node {
                    crate::ast::Section::Face(face) => for d in &face.declarations {
                        if let crate::ast::FaceDecl::Signal(sig) = &d.node { if let Some(f) = &sig.frame { for (a, _) in &f.bindings { realized.insert(a.clone()); } } }
                    },
                    crate::ast::Section::Interior(i) => walk(&i.cells, maps, realized),
                    _ => {}
                }
            }
        }
    }
    let (mut maps, mut realized) = (BTreeSet::new(), BTreeSet::new());
    walk(&program.cells, &mut maps, &mut realized);
    (maps, realized)
}

struct Flat<'a> {
    states: BTreeMap<String, (&'a str, &'a str)>,
    entities: BTreeSet<String>,
    actions: Vec<&'a law::ActionDecl>,
    rules: Vec<&'a law::Rule>,
    initially: Vec<&'a law::Formal>,
}

fn flat(laws: &[Law]) -> Flat<'_> {
    let mut f = Flat { states: BTreeMap::new(), entities: BTreeSet::new(), actions: Vec::new(), rules: Vec::new(), initially: Vec::new() };
    for l in laws {
        for s in &l.states { f.states.insert(s.name.clone(), (s.entity.as_str(), s.ty.as_str())); f.entities.insert(s.entity.clone()); }
        for e in &l.entities { f.entities.insert(e.name.clone()); }
        f.actions.extend(l.actions.iter());
        f.rules.extend(l.rules.iter());
        f.initially.extend(l.initially.iter());
    }
    f
}

/// The model: the rules of `lean` are the hypothesis "before".
fn model(f: &Flat, lean: &BTreeSet<String>) -> (String, Vec<Lemma>) {
    let ty = |t: &str| match t { "Int" => "int".to_string(), "Bool" => "bool".to_string(), "String" => "string".to_string(), e => format!("E_{}", ident(e)) };
    let mut out = String::from("// derived by `soma law --prove` from the law alone — regenerated at each run\n");
    for e in &f.entities { out.push_str(&format!("type E_{}(==)\n", ident(e))); }
    let funs = |p: &str| f.states.iter().map(|(s, (e, t))| format!("{}{}: {} -> {}", p, ident(s), ty(e), ty(t))).collect::<Vec<_>>().join(", ");
    let same = |p: &str| p.to_string();
    let always: Vec<&&law::Rule> = f.rules.iter().filter(|r| r.always.is_some()).collect();
    // the rules "before", of every entity
    let before = |out: &mut String| for r in always.iter().filter(|r| lean.contains(&r.id)) {
        let a = r.always.as_ref().unwrap();
        let x = a.params.first().cloned().unwrap_or_default();
        let mut read = BTreeSet::new(); states_of(&a.cond, &mut read, false);
        let Some(e) = read.iter().next().and_then(|s| f.states.get(s)).map(|(e, _)| *e) else { continue };
        out.push_str(&format!("  requires forall {}: {} :: {}  // {} before\n", ident(&x), ty(e), cond(&a.cond, "b_", "b_", &|p| ident(p)), r.id));
    };
    let mut lemmas = Vec::new();
    let mut push = |out: &mut String, rule: &str, part: &str, kind: Kind, text: String| {
        let from = out.lines().count() + 1;
        out.push_str(&text);
        lemmas.push(Lemma { rule: rule.to_string(), part: part.to_string(), kind, from, to: out.lines().count() });
    };
    // the base
    if !f.initially.is_empty() {
        let init = |out: &mut String, x: &str| for i in &f.initially {
            let v = i.params.first().cloned().unwrap_or_default();
            out.push_str(&format!("  requires {}  // initially\n", cond(&i.cond, "b_", "b_", &|p| if p == v { x.to_string() } else { ident(p) })));
        };
        for r in &always {
            let a = r.always.as_ref().unwrap();
            let x = a.params.first().cloned().unwrap_or_default();
            let mut read = BTreeSet::new(); states_of(&a.cond, &mut read, false);
            let Some(e) = read.iter().next().and_then(|s| f.states.get(s)).map(|(e, _)| *e) else { continue };
            let mut t = format!("lemma Base_{}({}, x: {})\n", ident(&r.id), funs("b_"), ty(e));
            init(&mut t, "x");
            t.push_str(&format!("  ensures {}\n{{}}\n", cond(&a.cond, "b_", "b_", &|p| if p == x { "x".to_string() } else { ident(p) })));
            push(&mut out, &r.id, "the base", Kind::Base, t);
        }
        for e in &f.entities {
            let mut t = format!("lemma NeverStarts_{}({}, x: {})\n", ident(e), funs("b_"), ty(e));
            let n = t.len();
            for i in &f.initially {
                let v = i.params.first().cloned().unwrap_or_default();
                let mut read = BTreeSet::new(); states_of(&i.cond, &mut read, false);
                if read.iter().next().and_then(|s| f.states.get(s)).map(|(en, _)| *en) != Some(e.as_str()) { continue; }
                t.push_str(&format!("  requires {}\n", cond(&i.cond, "b_", "b_", &|p| if p == v { "x".to_string() } else { ident(p) })));
            }
            if t.len() == n { continue; }
            t.push_str("  ensures false  // expected NOT to be proved\n{}\n");
            push(&mut out, "", &format!("initially:{}", e), Kind::Never, t);
        }
    }
    // the steps
    for a in &f.actions {
        let params = a.params.iter().map(|(n, t)| format!("{}: {}", ident(n), ty(t))).collect::<Vec<_>>().join(", ");
        let head = |name: &str| format!("lemma {}_{}({}, {}{}{})\n", name, ident(&a.name), funs("b_"), funs("a_"), if params.is_empty() { "" } else { ", " }, params);
        // the conditions of the action, over its own parameter names
        let hyp = |out: &mut String, effects: bool| {
            before(out);
            for r in &f.rules {
                for q in r.requires.iter().filter(|q| q.action == a.name) {
                    let bind = |p: &str| q.params.iter().position(|x| x == p).and_then(|i| a.params.get(i)).map(|(n, _)| ident(n)).unwrap_or_else(|| ident(p));
                    out.push_str(&format!("  requires {}  // {} requires\n", cond(&q.cond, "b_", "b_", &bind), r.id));
                }
                if !effects { continue; }
                for q in r.effects.iter().filter(|q| q.action == a.name) {
                    let bind = |p: &str| q.params.iter().position(|x| x == p).and_then(|i| a.params.get(i)).map(|(n, _)| ident(n)).unwrap_or_else(|| ident(p));
                    out.push_str(&format!("  requires {}  // {} effect\n", cond(&q.cond, "b_", "a_", &bind), r.id));
                }
            }
        };
        for (name, effects) in [("Never", false), ("NeverEnds", true)] {
            let mut t = head(name);
            hyp(&mut t, effects);
            t.push_str("  ensures false  // expected NOT to be proved\n{}\n");
            push(&mut out, "", &format!("{}:{}", if effects { "ends" } else { "enabled" }, a.name), Kind::Never, t);
        }
        for r in &always {
            let al = r.always.as_ref().unwrap();
            let x = al.params.first().cloned().unwrap_or_default();
            let mut read = BTreeSet::new(); states_of(&al.cond, &mut read, false);
            let Some(e) = read.iter().next().and_then(|s| f.states.get(s)).map(|(e, _)| *e) else { continue };
            let named: Vec<String> = a.params.iter().filter(|(_, t)| t == e).map(|(n, _)| ident(n)).collect();
            if named.is_empty() { continue; }
            let mut t = head(&format!("Step_{}", ident(&r.id)));
            hyp(&mut t, true);
            for n in &named { t.push_str(&format!("  ensures {}\n", cond(&al.cond, "a_", "a_", &|p| if p == x { n.clone() } else { ident(p) }))); }
            t.push_str("{}\n");
            push(&mut out, &r.id, &a.name, Kind::Step, t);
        }
    }
    let _ = same;
    (out, lemmas)
}

pub fn cmd_law_prove(path: &PathBuf, rule: Option<&str>, json: bool, emit: Option<&PathBuf>) {
    let stop = |m: String| -> ! { eprintln!("error: {}", m); std::process::exit(4) };
    let root = crate::project::root(path);
    let manifest = crate::pkg::manifest::Manifest::load(&root.join("soma.toml")).ok();
    let loaded = law::load(manifest.as_ref(), &root);
    if !loaded.errors.is_empty() || !loaded.formal_errors.is_empty() {
        for e in loaded.errors.iter().chain(loaded.formal_errors.iter().map(|(_, m)| m)) { eprintln!("error: {}", e); }
        stop("the law does not read: `soma law` first".to_string());
    }
    let f = flat(&loaded.laws);
    let always: Vec<&law::Rule> = f.rules.iter().copied().filter(|r| r.always.is_some() && rule.is_none_or(|id| r.id == id)).collect();
    if let Some(id) = rule { if !f.rules.iter().any(|r| r.id == id) { stop(format!("no rule \"{}\" in the laws of this program", id)); } }
    if always.is_empty() { stop("nothing to prove on the law: a rule is proved when it says what always holds (`always p: …`)".to_string()); }
    let dir = emit.cloned().unwrap_or_else(|| std::env::temp_dir().join(format!("soma_law_prove_{}", std::process::id())));
    if let Err(e) = std::fs::create_dir_all(&dir) { stop(format!("cannot write {}: {}", dir.display(), e)); }
    let file = dir.join("Law.dfy");
    // Dafny on a model: the lines of its errors, or None without Dafny
    let judge = |text: &str| -> Option<Vec<usize>> {
        if let Err(e) = std::fs::write(&file, text) { stop(format!("cannot write {}: {}", file.display(), e)); }
        let o = std::process::Command::new("dafny").args(["verify", "--verification-time-limit", "30"]).arg(&file).output().ok()?;
        let raw = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        if !raw.contains("Dafny program verifier finished") { stop(format!("dafny did not read the model ({}):\n{}", file.display(), raw.lines().take(12).collect::<Vec<_>>().join("\n"))); }
        Some(raw.lines().filter(|l| l.contains(": Error")).filter_map(|l| l.split('(').nth(1)?.split(',').next()?.trim().parse().ok()).collect())
    };
    // The rules lean on each other (one induction over all of them): the
    // largest set of rules each proved with the others as its hypothesis.
    // A rule that falls leaves the set, and the rest is asked again.
    let all: BTreeSet<String> = f.rules.iter().filter(|r| r.always.is_some()).map(|r| r.id.clone()).collect();
    let mut lean = all.clone();
    let mut fell: BTreeMap<String, (Vec<String>, bool)> = BTreeMap::new();
    let mut never: BTreeSet<String> = BTreeSet::new();
    let mut judged = true;
    let mut round = 0;
    loop {
        round += 1;
        let (text, lemmas) = model(&f, &lean);
        let Some(errors) = judge(&text) else { judged = false; break };
        let failed = |l: &Lemma| errors.iter().any(|n| l.from <= *n && *n <= l.to);
        never = lemmas.iter().filter(|l| l.kind == Kind::Never && !failed(l)).map(|l| l.part.clone()).collect();
        let mut out: BTreeSet<String> = BTreeSet::new();
        for l in lemmas.iter().filter(|l| l.kind != Kind::Never && failed(l) && lean.contains(&l.rule)) {
            fell.entry(l.rule.clone()).or_insert_with(|| (Vec::new(), round > 1)).0.push(l.part.clone());
            out.insert(l.rule.clone());
        }
        if out.is_empty() { break; }
        lean.retain(|r| !out.contains(r));
    }
    let effects_of = |a: &str| -> BTreeSet<String> {
        let mut s = BTreeSet::new();
        for r in &f.rules { for q in r.effects.iter().filter(|q| q.action == a) { states_of(&q.cond, &mut s, false); } }
        s
    };
    let (mapped, realized) = on_the_code(path);
    let any_effect = f.rules.iter().any(|r| !r.effects.is_empty());
    let mut verdicts: Vec<Verdict> = Vec::new();
    for r in &always {
        let al = r.always.as_ref().unwrap();
        let mut read = BTreeSet::new(); states_of(&al.cond, &mut read, false);
        let entity = read.iter().next().and_then(|s| f.states.get(s)).map(|(e, _)| e.to_string()).unwrap_or_default();
        let steps: Vec<&&law::ActionDecl> = f.actions.iter().filter(|a| a.params.iter().any(|(_, t)| *t == entity)).collect();
        let mut parts: Vec<String> = vec!["the base".to_string()];
        parts.extend(steps.iter().map(|a| a.name.clone()));
        let v = if !judged { ("not judged", "no Dafny on this machine".to_string()) }
        else if f.initially.is_empty() { ("not stated", "the law has no `initially`: where an entity starts is not said, so there is no base".to_string()) }
        else if never.contains(&format!("initially:{}", entity)) { ("not proved", "never started: the clauses of `initially` cannot hold together, so the base holds of nothing".to_string()) }
        else if let Some(a) = steps.iter().find(|a| never.contains(&format!("enabled:{}", a.name))) { ("not proved", format!("`{}` is never enabled: its `requires` cannot hold together where the rules hold, so its step holds of nothing", a.name)) }
        else if let Some(a) = steps.iter().find(|a| never.contains(&format!("ends:{}", a.name))) { ("not proved", format!("`{}` can never end: its `effect`s cannot hold together with its `requires`, so its step holds of nothing", a.name)) }
        else if let Some((where_, later)) = fell.get(&r.id) {
            // an action that says nothing of a state the rule reads
            let silent: Vec<String> = where_.iter().filter(|p| *p != "the base").flat_map(|a| { let said = effects_of(a); read.iter().filter(move |s| !said.contains(*s)).map(move |s| format!("`{}` says nothing of `{}`", a, s)) }).collect();
            if !silent.is_empty() { ("not stated", format!("{} — write its `effect` (`{}(x) == old({}(x))` if it leaves it alone)", silent.join(", "), read.iter().next().unwrap(), read.iter().next().unwrap())) }
            else if *later { ("not proved", format!("{} — it needs a rule that is itself not proved", where_.iter().map(|p| if p == "the base" { p.clone() } else { format!("the step of `{}`", p) }).collect::<Vec<_>>().join(", "))) }
            else { ("not proved", where_.iter().map(|p| if p == "the base" { "the base: `initially` does not imply it".to_string() } else { format!("the step of `{}`: the rules before, its `requires` and its `effect`s do not imply the rule after", p) }).collect::<Vec<_>>().join("; ")) }
        } else { ("proved on the law", String::new()) };
        // RFC 0014 §5: what the proof on the law is worth on this program
        let unmapped: Vec<&String> = read.iter().filter(|s| !mapped.contains(*s)).collect();
        let unrealized: Vec<&String> = steps.iter().map(|a| &a.name).filter(|a| !realized.contains(*a)).collect();
        let held = if v.0 != "proved on the law" { Err("it is not proved on the law".to_string()) }
            else if !unmapped.is_empty() { Err(format!("no `maps` reads {}", unmapped.iter().map(|s| format!("`{}`", s)).collect::<Vec<_>>().join(", "))) }
            else if !any_effect { Err("the law says no `effect`: nothing is judged when a signal ends".to_string()) }
            else if !unrealized.is_empty() { Err(format!("no signal realizes {} yet", unrealized.iter().map(|s| format!("`{}`", s)).collect::<Vec<_>>().join(", "))) }
            else { Ok(()) };
        verdicts.push(Verdict { rule: r.id.clone(), text: r.text.clone(), verdict: v.0, why: v.1, parts, held });
    }
    let count = |v: &str| verdicts.iter().filter(|x| x.verdict == v).count();
    let (proved, not_proved, not_stated) = (count("proved on the law"), count("not proved"), count("not stated"));
    let hypothesis = "an action leaves alone the states of the entities it does not name — the law cannot say it; it is held at run time by the control of the keys written (RFC 0014 §3)";
    let code = if !judged { 2 } else if not_proved > 0 { 1 } else if not_stated > 0 { 3 } else { 0 };
    if json {
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({
            "schema": "soma.law.prove/1", "judged": judged, "model": file.display().to_string(),
            "rules": verdicts.iter().map(|v| serde_json::json!({ "rule": v.rule, "verdict": v.verdict, "why": v.why, "proved_over": v.parts,
                "on_the_code": match &v.held { Ok(()) => "held".to_string(), Err(_) => "not held".to_string() }, "not_held_because": v.held.clone().err() })).collect::<Vec<_>>(),
            "counts": { "rules": verdicts.len(), "proved_on_the_law": proved, "not_proved": not_proved, "not_stated": not_stated },
            "never_enabled": never.iter().collect::<Vec<_>>(),
            "hypothesis": hypothesis, "exit": code,
        })).unwrap());
        std::process::exit(code);
    }
    println!("the law alone — no code is read ({})", loaded.files.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>().join(", "));
    for v in &verdicts {
        match v.verdict {
            "proved on the law" => {
                println!("  ✓ \"{}\" {}: proved on the law — {}", v.rule, v.text, v.parts.join(", "));
                match &v.held {
                    Ok(()) => println!("      on the code: held — by the derived guards and effects, judged at each call"),
                    Err(why) => println!("      on the code: not held — {}", why),
                }
            }
            "not judged" => println!("  · \"{}\" {}: not judged — {}", v.rule, v.text, v.why),
            "not stated" => println!("  ? \"{}\" {}: not stated — {}", v.rule, v.text, v.why),
            _ => println!("  ✗ \"{}\" {}: not proved — {}", v.rule, v.text, v.why),
        }
    }
    println!("{} rule(s) that say what always holds: {} proved on the law, {} not proved, {} not stated — the model: {}", verdicts.len(), proved, not_proved, not_stated, file.display());
    println!("(hypothesis: {})", hypothesis);
    println!("(`held` is not `proved`: the controls are judged when the program runs, on the writes of signals under a skeleton. Outside it: a write made in a test cell or by a handler run at start, and what a state reads of a `List` slot. `soma verify --rules` proves the code itself. That the law says what is meant, and that each `maps` reads the right thing, stays with people.)");
    std::process::exit(code);
}
