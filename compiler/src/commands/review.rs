//! `soma review` (RFC 0009): the gesture of correspondence. The compiler
//! does not judge whether a rule in a sentence is faithfully represented;
//! a reader does. This prints the page of one rule for a reader who wrote
//! nothing, and keeps that reader's verdict in `reviews/`, with the
//! fingerprint of the skeletons that were read: a verdict goes stale when
//! they change.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::ast::*;
use crate::checker::{frame, law};

pub const VERDICTS: [&str; 4] = ["faithful", "gap", "doubtful", "law-defect"];

fn sha(text: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(text.as_bytes());
    h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

/// One digest for the skeletons of a program: what a verdict was given on.
pub fn skeleton_print(path: &PathBuf, program: &Program) -> String {
    let prints = super::refute::fingerprint(path, program);
    let text: String = prints.iter().filter(|p| p.kind == "skeleton").map(|p| format!("{} {}\n", p.name, p.digest)).collect();
    sha(&text)[..16].to_string()
}

fn file_of(root: &Path, id: &str) -> PathBuf {
    let name: String = id.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    root.join("reviews").join(format!("{}.jsonl", name))
}

/// The last verdict kept for a rule.
fn last(root: &Path, id: &str) -> Option<serde_json::Value> {
    std::fs::read_to_string(file_of(root, id)).ok()?.lines().rev().find_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).filter(|v| v["rule"] == id)
}

/// The pieces of a sentence a reader judges one by one: a condition, an
/// "except", a "never" each. Cut on `;` and before the words that open an
/// exception; nothing is understood here, only cut.
pub fn pieces(sentence: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in sentence.split(';') {
        let mut rest = part.trim().to_string();
        loop {
            let low = rest.to_lowercase();
            let at = [", sauf ", " sauf si ", ", except ", " unless ", ", à moins ", ", auquel cas ", ", in which case ", " ; "].iter().filter_map(|m| low.find(m).filter(|i| *i > 0)).min();
            match at {
                Some(i) => { out.push(rest[..i].trim().to_string()); rest = rest[i..].trim_start_matches([',', ' ']).to_string(); }
                None => break,
            }
        }
        if !rest.trim().is_empty() { out.push(rest.trim().to_string()); }
    }
    out
}

struct Read {
    program: Program,
    source: String,
    root: PathBuf,
    loaded: law::Loaded,
    print: String,
}

fn read(path: &PathBuf) -> Read {
    let o = super::modules::open(path);
    let print = skeleton_print(path, &o.program);
    Read { program: o.program, source: o.source, root: o.root, loaded: o.loaded, print }
}

/// For each rule in the order of the laws: (id, sentence, its last verdict, whether it is of this skeleton).
fn accounts(r: &Read) -> Vec<(String, String, Option<String>, bool)> {
    r.loaded.laws.iter().flat_map(|l| l.rules.iter()).map(|rule| {
        let v = last(&r.root, &rule.id);
        let fresh = v.as_ref().is_some_and(|v| v["skeleton"] == r.print.as_str());
        (rule.id.clone(), rule.text.clone(), v.and_then(|v| v["verdict"].as_str().map(|s| s.to_string())), fresh)
    }).collect()
}

fn counts(acc: &[(String, String, Option<String>, bool)]) -> (BTreeMap<&'static str, usize>, usize, usize) {
    let mut by: BTreeMap<&'static str, usize> = VERDICTS.iter().map(|v| (*v, 0)).collect();
    let (mut never, mut stale) = (0, 0);
    for (_, _, v, fresh) in acc {
        match (v, fresh) {
            (Some(v), true) => { if let Some(k) = VERDICTS.iter().find(|k| *k == v) { *by.entry(k).or_default() += 1; } }
            (Some(_), false) => stale += 1,
            (None, _) => never += 1,
        }
    }
    (by, never, stale)
}

fn fidelity_line(acc: &[(String, String, Option<String>, bool)]) -> String {
    let (by, never, stale) = counts(acc);
    format!("fidelity: {} reviewed faithful, {} gap, {} doubtful, {} law-defect, {} stale, {} never reviewed", by["faithful"], by["gap"], by["doubtful"], by["law-defect"], stale, never)
}

pub fn cmd_review(path: &PathBuf, id: Option<&str>, verdict: Option<&str>, because: Option<&str>, piece: Option<usize>, signal: Option<&str>, quote: Option<&str>, case: Option<&str>, json: bool) {
    let r = read(path);
    if r.loaded.laws.is_empty() { eprintln!("this program is under no law: there is no rule to review"); std::process::exit(1); }
    let acc = accounts(&r);
    let Some(id) = id else {
        // the accounts: the count by verdict, and what was never read
        let (by, never, stale) = counts(&acc);
        if json {
            println!("{}", serde_json::to_string_pretty(&serde_json::json!({ "schema": "soma.review/1", "skeleton": r.print, "counts": by, "stale": stale, "never": never,
                "rules": acc.iter().map(|(id, text, v, fresh)| serde_json::json!({"id": id, "text": text, "verdict": v, "fresh": fresh})).collect::<Vec<_>>() })).unwrap_or_default());
            return;
        }
        println!("{} rule{} — {}", acc.len(), if acc.len() == 1 { "" } else { "s" }, fidelity_line(&acc).trim_start_matches("fidelity: "));
        println!("(the compiler does not judge fidelity: these are the verdicts of readers, kept in reviews/ for the skeleton {})", r.print);
        for (id, _, v, _) in acc.iter().filter(|(_, _, v, fresh)| v.is_some() && !fresh) { println!("  stale   \"{}\" — was {} for another skeleton", id, v.clone().unwrap_or_default()); }
        for (id, _, _, _) in acc.iter().filter(|(_, _, v, fresh)| *fresh && v.as_deref() != Some("faithful")) { println!("  {:<7} \"{}\"", acc.iter().find(|a| &a.0 == id).and_then(|a| a.2.clone()).unwrap_or_default(), id); }
        let unread: Vec<&String> = acc.iter().filter(|a| a.2.is_none()).map(|a| &a.0).collect();
        if !unread.is_empty() { println!("  never reviewed ({}): {}", unread.len(), unread.iter().map(|s| format!("\"{}\"", s)).collect::<Vec<_>>().join(", ")); }
        return;
    };
    let Some(rule) = r.loaded.laws.iter().flat_map(|l| l.rules.iter()).find(|x| x.id == id) else {
        // the closest three, never the whole list
        let mut near: Vec<&String> = acc.iter().map(|a| &a.0).filter(|x| x.starts_with(&id[..id.len().min(3)]) || x.contains(id)).take(3).collect();
        if near.is_empty() { near = acc.iter().map(|a| &a.0).take(3).collect(); }
        eprintln!("no rule \"{}\" in the laws of this program — the closest: {}", id, near.iter().map(|s| format!("\"{}\"", s)).collect::<Vec<_>>().join(", "));
        std::process::exit(4);
    };
    let parts = pieces(&rule.text);
    if let Some(v) = verdict {
        if !VERDICTS.contains(&v) { eprintln!("error: a verdict is one of {} — `{}` is none", VERDICTS.join(", "), v); std::process::exit(4); }
        let because = because.unwrap_or("").trim();
        let mut wrong: Vec<String> = Vec::new();
        if because.is_empty() { wrong.push("`--because \"…\"`: what you read that makes you say so".to_string()); }
        if v == "gap" {
            // a gap is a claim against the program: it names where, and shows a case
            match piece { Some(n) if n >= 1 && n <= parts.len() => {}, Some(n) => wrong.push(format!("`--piece {}`: the rule has {} piece{} (1 to {})", n, parts.len(), if parts.len() == 1 { "" } else { "s" }, parts.len())), None => wrong.push("`--piece N`: which piece of the rule is not served".to_string()) }
            if signal.is_none_or(|s| !s.contains('.')) { wrong.push("`--signal Cell.signal`: where it is not served".to_string()); }
            if quote.is_none_or(|q| q.trim().is_empty()) { wrong.push("`--quote \"…\"`: the words of the skeleton you rely on (a frame, a comment, a `maps`)".to_string()); }
            if case.is_none_or(|c| c.trim().is_empty()) { wrong.push("`--case \"…\"`: a concrete case the rule forbids and the program allows (or the reverse)".to_string()); }
        }
        if !wrong.is_empty() {
            eprintln!("the verdict `{}` on \"{}\" is not kept — it lacks:", v, id);
            for w in &wrong { eprintln!("  {}", w); }
            std::process::exit(1);
        }
        let record = serde_json::json!({ "rule": id, "verdict": v, "because": because, "piece": piece, "signal": signal, "quote": quote, "case": case,
            "skeleton": r.print, "role": std::env::var("SOMA_REVIEW_ROLE").ok() });
        let file = file_of(&r.root, id);
        let _ = std::fs::create_dir_all(r.root.join("reviews"));
        use std::io::Write;
        match std::fs::OpenOptions::new().create(true).append(true).open(&file).and_then(|mut f| writeln!(f, "{}", record)) {
            Ok(()) => {
                if json { println!("{}", serde_json::to_string_pretty(&serde_json::json!({"schema": "soma.review/1", "kept": record, "file": file.strip_prefix(&r.root).unwrap_or(&file).display().to_string()})).unwrap_or_default()); }
                else { println!("\"{}\" reviewed {} for the skeleton {} — kept in {}", id, v, r.print, file.strip_prefix(&r.root).unwrap_or(&file).display()); }
            }
            Err(e) => { eprintln!("error: cannot write {}: {}", file.display(), e); std::process::exit(1); }
        }
        return;
    }

    // ── the page of the rule ──
    let all = frame::build(&r.program);
    let report = law::analyse(&r.program, &r.loaded.laws, &BTreeMap::new());
    let status = report.rules.iter().find(|s| s.rule.id == id);
    let mut page: Vec<String> = Vec::new();
    let previous = last(&r.root, id);
    page.push(format!("the rule \"{}\" of the law {} — {}", id, rule.law, match &previous {
        Some(v) if v["skeleton"] == r.print.as_str() => format!("reviewed {} for this skeleton", v["verdict"].as_str().unwrap_or("")),
        Some(v) => format!("reviewed {} for ANOTHER skeleton: stale", v["verdict"].as_str().unwrap_or("")),
        None => "never reviewed".to_string() }));
    page.push(String::new());
    page.push(format!("  {}", rule.text));
    if !rule.source.is_empty() { page.push(format!("  source: {}", rule.source)); }
    page.push(String::new());
    page.push(format!("its pieces — judge each ({}):", parts.len()));
    for (i, p) in parts.iter().enumerate() { page.push(format!("  {}. {}", i + 1, p)); }
    if let Some(f) = &rule.requires { page.push(format!("\nits form: requires {}({}): {}   — the guard is derived; what the SENTENCE says beyond it is yours to judge", f.action, f.params.join(", "), f.text)); }
    if let Some(f) = &rule.always { page.push(format!("\nits form: always {}", f.text)); }
    if rule.requires.is_none() && rule.always.is_none() { page.push("\nno form: a sentence. No tool reads it; you do.".to_string()); }
    // the states it reads, as the law defines them and as the program maps them
    let mut states: Vec<String> = Vec::new();
    for f in rule.requires.iter().chain(rule.always.iter()) { law_states(&f.cond, &mut states); }
    let mut slots: BTreeSet<(String, String)> = BTreeSet::new();
    if !states.is_empty() { page.push("\nits states:".to_string()); }
    for st in &states {
        let decl = r.loaded.laws.iter().flat_map(|l| l.states.iter()).find(|s| &s.name == st);
        page.push(format!("  the law: {}({}): {} — {}", st, decl.map(|d| d.entity.as_str()).unwrap_or("?"), decl.map(|d| d.ty.as_str()).unwrap_or("?"), decl.map(|d| d.definition.as_str()).unwrap_or("")));
        match all.iter().find_map(|sk| sk.cell.maps.iter().find(|m| &m.node.state == st).map(|m| (sk, m))) {
            Some((sk, m)) => {
                let shown = crate::ast::render_expr(&m.node.expr.node);
                page.push(format!("  the program, in {}: maps {}({}) = {}", sk.cell.name, st, m.node.param, shown));
                for section in &sk.cell.sections { if let Section::Memory(mem) = &section.node { for s in &mem.slots { if shown.contains(&s.node.name) { slots.insert((sk.cell.name.clone(), s.node.name.clone())); } } } }
            }
            None => page.push(format!("  the program: NO `maps {}` — the state is not defined", st)),
        }
    }
    // who owes it
    let owing: Vec<String> = status.map(|s| s.served.iter().map(|(w, _)| w.clone()).chain(s.missing.iter().cloned()).chain(s.exempt.iter().map(|(w, _)| w.clone())).filter(|w| w.contains('.') && !w.contains(' ')).collect::<BTreeSet<_>>().into_iter().collect()).unwrap_or_default();
    page.push(format!("\nthe signals that owe it ({}){}:", owing.len(), status.map(|s| format!(" — status {}", s.status())).unwrap_or_default()));
    let o = super::modules::Opened { program: r.program.clone(), source: r.source.clone(), root: r.root.clone(), loaded: law::Loaded::default(), analysis: Default::default() };
    let casc = crate::checker::cascade::Program::new(&r.program, &all);
    for who in &owing {
        for l in super::modules::contract(&o, &all, who, "  ") { page.push(l); }
        // RFC 0010: what it sets off, two levels down
        let tree = casc.tree(who, 2);
        let drawn = crate::checker::cascade::render(&tree);
        for l in drawn.lines().skip(1) { page.push(format!("      {}", l)); }
        if !tree.children.is_empty() { page.push(format!("      cascade: {}", crate::checker::cascade::summary(&casc.tree(who, 64)))); }
        if let Some((cell, name)) = who.split_once('.') {
            if let Some(b) = all.iter().find(|s| s.cell.name == cell).and_then(|s| s.bones.iter().find(|b| b.name == name)) { for w in &b.frame.writes { slots.insert((cell.to_string(), w.clone())); } }
            if let Some((_, why)) = status.and_then(|s| s.exempt.iter().find(|(w, _)| w == who)) { page.push(format!("      exempt: {}", why)); }
        }
    }
    if owing.is_empty() { page.push("  none: no signal realizes a term of this rule".to_string()); }
    // who else writes what they write, and says it is no action of the law
    let mut silent: Vec<String> = Vec::new();
    let mut others: Vec<String> = Vec::new();
    for sk in &all {
        for b in sk.bones.iter().filter(|b| b.in_face) {
            let who = format!("{}.{}", sk.cell.name, b.name);
            if owing.contains(&who) { continue; }
            let touched: Vec<&String> = b.frame.writes.iter().filter(|w| slots.contains(&(sk.cell.name.clone(), (*w).clone()))).collect();
            if touched.is_empty() { continue; }
            let what = touched.iter().map(|w| format!("`{}`", w)).collect::<Vec<_>>().join(", ");
            match &b.frame.silent { Some(why) => silent.push(format!("  {} writes {} — silent \"{}\"", who, what, why)), None => others.push(format!("  {} writes {}", who, what)) }
        }
    }
    if !silent.is_empty() { page.push(format!("\nsilent signals that write the same slots ({}) — each says it is no action of the law; is it so?", silent.len())); page.extend(silent); }
    if !others.is_empty() { page.push(format!("\nother writers of those slots ({}):", others.len())); page.extend(others); }
    page.push(format!("\nyour verdict: soma review \"{}\" --verdict faithful|gap|doubtful|law-defect --because \"…\"", id));
    page.push("  a gap also names: --piece N --signal Cell.signal --quote \"…\" --case \"…\"".to_string());
    if json {
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({ "schema": "soma.review/1", "rule": id, "law": rule.law, "text": rule.text, "source": rule.source, "pieces": parts,
            "states": states, "owed_by": owing, "skeleton": r.print, "previous": previous, "page": page.join("\n") })).unwrap_or_default());
    } else { for l in page { println!("{}", l); } }
}

fn law_states(c: &law::Cond, out: &mut Vec<String>) {
    let mut push = |s: &String| if !out.contains(s) { out.push(s.clone()); };
    match c {
        law::Cond::Not(a) => law_states(a, out),
        law::Cond::And(a, b) | law::Cond::Or(a, b) => { law_states(a, out); law_states(b, out); }
        law::Cond::Holds(s, _) => push(s),
        law::Cond::Cmp(l, _, r) => { for o in l.leaves().into_iter().chain(r.leaves()) { if let law::Operand::State(s, _) = o { push(s); } } }
    }
}

// ── for the front door: the accounts, asked of this binary ──

fn asked(ctx: &crate::front::Ctx) -> Option<serde_json::Value> {
    let root = ctx.root.as_ref()?;
    if ctx.file.is_empty() || !root.join("reviews").is_dir() && ctx.role.as_deref() != Some("relecteur") { return None; }
    let (out, _, _) = crate::front::inner(&["review".to_string(), ctx.file.clone(), "--json".to_string()], false);
    out.find('{').and_then(|i| serde_json::from_str(&out[i..]).ok())
}

/// The rules in the order of the laws, and the verdicts that are of this skeleton.
pub fn state(ctx: &crate::front::Ctx) -> (Vec<(String, String)>, BTreeMap<String, String>) {
    let v = asked(ctx).unwrap_or(serde_json::json!({}));
    let rules: Vec<(String, String)> = v["rules"].as_array().into_iter().flatten().map(|r| (r["id"].as_str().unwrap_or("").to_string(), r["text"].as_str().unwrap_or("").to_string())).collect();
    let fresh: BTreeMap<String, String> = v["rules"].as_array().into_iter().flatten().filter(|r| r["fresh"] == true && r["verdict"].is_string()).map(|r| (r["id"].as_str().unwrap_or("").to_string(), r["verdict"].as_str().unwrap_or("").to_string())).collect();
    (rules, fresh)
}

/// `fidelity: 289 reviewed faithful, 39 gap, … 91 never reviewed` — when the project keeps reviews.
pub fn line_for_check(ctx: &crate::front::Ctx) -> Option<String> {
    if !ctx.root.as_ref()?.join("reviews").is_dir() { return None; }
    let v = asked(ctx)?;
    let c = &v["counts"];
    Some(format!("fidelity: {} reviewed faithful, {} gap, {} doubtful, {} law-defect, {} stale, {} never reviewed", c["faithful"], c["gap"], c["doubtful"], c["law-defect"], v["stale"], v["never"]))
}

/// `reviewed: faithful` / `reviewed: stale` / `reviewed: never`, for the page of a rule.
pub fn line_for_rule(ctx: &crate::front::Ctx, id: &str) -> Option<String> {
    let v = asked(ctx)?;
    let r = v["rules"].as_array()?.iter().find(|r| r["id"] == id)?;
    Some(format!("reviewed: {}", match (r["verdict"].as_str(), r["fresh"] == true) { (Some(v), true) => v.to_string(), (Some(_), false) => "stale".to_string(), _ => "never".to_string() }))
}

/// The same, for `soma law app.cell "ID"` with no role: one line when the project keeps reviews.
pub fn said_of(path: &PathBuf, program: &Program, root: &Path, id: &str) -> Option<String> {
    if !root.join("reviews").is_dir() { return None; }
    let print = skeleton_print(path, program);
    Some(match last(root, id) {
        Some(v) if v["skeleton"] == print.as_str() => format!("             reviewed {}", v["verdict"].as_str().unwrap_or("")),
        Some(_) => "             reviewed: stale — the skeleton changed since".to_string(),
        None => "             reviewed: never".to_string(),
    })
}
