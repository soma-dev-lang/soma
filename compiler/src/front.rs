//! The front door (RFC 0009): what an agent is shown of the binary.
//!
//! Before the command line is parsed, this reads it: the role (`--role`,
//! `SOMA_ROLE`, `.soma/role`), the program when no file is given (the
//! `entry` of the nearest soma.toml), and the folded names (`next --list`
//! is `holes`, `docs E0138` is `explain E0138`, `module` is `law
//! --modules`…). With no role and no `--budget`, it hands the rewritten
//! line back and the binary prints what it always printed.
//!
//! In a role, the command is run as a child (the same binary, with no
//! role) and its output is SHAPED: the verdict on the first line, what a
//! budget cut and the command that gives it, what was not judged, and last
//! the command to run next — or `stop`, and who the rest waits for. A role
//! is an interface, not a security boundary: it removes a temptation and
//! makes a fault visible.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const ROLES: [&str; 5] = ["loi", "squelette", "chair", "relecteur", "refutateur"];

/// The eleven commands of an agent, and the one question each answers.
pub const AGENT: [(&str, &str); 11] = [
    ("next", "What do I do now — or do I stop?"),
    ("docs", "How is it written, and what does this message mean?"),
    ("law", "What do the rules say, and where is each?"),
    ("module", "What do I read to work on this law, and what does it depend on?"),
    ("skeleton", "What is the structure, and what is the contract of this signal?"),
    ("check", "Does this text conform to the layer above?"),
    ("verify", "What is proven?"),
    ("test", "What passes when it runs?"),
    ("fill", "Write this body, and tell me whether it holds."),
    ("review", "Is this rule faithfully represented?"),
    ("refute", "Can this rule be put at fault?"),
];

/// What a role writes, what it does not touch, its commands.
pub fn role_card(role: &str) -> (&'static str, &'static str, &'static [&'static str]) {
    match role {
        "loi" => ("the `.law` files, as a draft", "a locked `.law`, any `.cell`", &["next", "docs", "law", "module", "check"]),
        "squelette" => ("the `skeleton`s and their `maps`", "the laws, a frozen skeleton, the flesh", &["next", "docs", "law", "module", "skeleton", "check", "verify"]),
        "chair" => ("the bodies, one at a time, and their tests", "the laws, the skeletons", &["next", "docs", "skeleton", "fill", "check", "test"]),
        "relecteur" => ("verdicts, in `reviews/`", "everything else (read only)", &["next", "docs", "review", "law", "skeleton"]),
        _ => ("traces, in `refutations/`", "everything else (read only)", &["next", "docs", "law", "skeleton", "refute"]),
    }
}

/// Outside every role: run by a person, a script or the harness.
const OPERATIONS: [&str; 20] = ["run", "serve", "deploy", "build", "install", "add", "env", "repl", "embed", "lsp", "eval", "tools", "replay", "rename", "fmt", "init", "doctor", "hook", "migrate", "mcp"];
/// What the harness launches for an agent: never refused.
const HARNESS: [&str; 5] = ["hook", "fmt", "mcp", "lsp", "help"];
/// The gestures of the owner: (command, option — "" for the whole command).
const OWNER: [(&str, &str); 6] = [("law", "--lock"), ("skeleton", "--freeze"), ("skeleton", "--amend"), ("fingerprint", ""), ("verify", "--attest"), ("verify", "--check-attestation")];
/// A name of before, and the agent command it is folded under.
const FOLDED: [(&str, &str, &str); 12] = [
    ("prove", "verify", "soma verify --rules [\"ID\"]"),
    ("holes", "next", "soma next --list"), ("lint", "check", "soma check --warnings"), ("fix", "check", "soma check --fix"),
    ("describe", "skeleton", "soma skeleton --json"), ("refs", "skeleton", "soma skeleton Cell.signal --refs"),
    ("explain", "docs", "soma docs <CODE>"), ("example", "docs", "soma docs --example <words>"), ("props", "docs", "soma docs properties"),
    ("monitor", "refute", "soma refute --monitor \"ID\""), ("attack", "refute", "soma refute --search \"ID\""), ("fingerprint", "fingerprint", ""),
];
/// The commands that take the program as their first argument.
const WITH_FILE: [&str; 19] = ["prove", "check", "lint", "fix", "verify", "test", "next", "holes", "law", "skeleton", "module", "fill", "refs", "describe", "monitor", "attack", "refute", "review", "fingerprint"];
/// Options followed by a value.
const VALUED: [&str; 25] = ["--emit", "--for", "--claim", "--law", "--module", "--cell", "--affected", "--code", "--target", "--depth", "--trace", "--expect", "--out", "--verdict", "--because", "--piece", "--signal", "--quote", "--case", "--body-file", "--attest", "--check-attestation", "--only", "--stdlib", "--edition"];

pub struct Ctx {
    pub role: Option<String>,
    /// the role came from `--role`: every `next:` line repeats it
    pub by_option: bool,
    pub budget: Option<usize>,
    pub full: bool,
    pub json: bool,
    pub root: Option<PathBuf>,
    /// the program, as the commands are given it
    pub file: String,
}

impl Ctx {
    /// `soma`, or `soma --role chair` when the role was given on the line.
    pub fn soma(&self) -> String {
        match (&self.role, self.by_option) { (Some(r), true) => format!("soma --role {}", r), _ => "soma".to_string() }
    }
    fn tag(&self) -> String { self.role.as_ref().map(|r| format!("[{}] ", r)).unwrap_or_default() }
    fn is(&self, role: &str) -> bool { self.role.as_deref() == Some(role) }
}

/// Estimated tokens: four bytes a token.
pub fn tokens(text: &str) -> usize { text.len().div_ceil(4) }

fn project_root(from: &Path) -> Option<PathBuf> {
    let start = std::fs::canonicalize(from).unwrap_or_else(|_| from.to_path_buf());
    let mut d: Option<&Path> = Some(start.as_path());
    while let Some(dir) = d {
        if dir.join("soma.toml").is_file() { return Some(dir.to_path_buf()); }
        d = dir.parent();
    }
    None
}

fn manifest(root: &Path) -> Option<toml::Value> {
    std::fs::read_to_string(root.join("soma.toml")).ok()?.parse::<toml::Value>().ok()
}

/// The program of a project: the `entry` of its soma.toml, else app.cell, else main.cell.
fn entry_of(root: &Path) -> Option<PathBuf> {
    let named = manifest(root).and_then(|m| m.get("package")?.get("entry")?.as_str().map(|s| s.to_string()));
    if let Some(p) = named.into_iter().chain(["app.cell".to_string(), "main.cell".to_string()]).map(|e| root.join(e)).find(|p| p.is_file()) { return Some(p); }
    // no `entry` and no app.cell: the program skeleton.lock was written for, else the one program of the folder
    let locked = std::fs::read_to_string(root.join("skeleton.lock")).ok().and_then(|t| t.lines().find_map(|l| l.split_whitespace().find(|w| w.ends_with(".cell")).map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '.' && c != '_' && c != '-' && c != '/').to_string())));
    if let Some(p) = locked.map(|f| root.join(f)).filter(|p| p.is_file()) { return Some(p); }
    let mut cells: Vec<PathBuf> = std::fs::read_dir(root).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "cell") && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("test"))).collect();
    cells.sort();
    if cells.len() == 1 { cells.pop() } else { None }
}

/// A path as a command run from the current directory is given it.
fn shown(path: &Path) -> String {
    let here = std::env::current_dir().ok().and_then(|d| std::fs::canonicalize(d).ok());
    match here.and_then(|h| path.strip_prefix(&h).ok().map(|p| p.to_path_buf())) {
        Some(rel) if !rel.as_os_str().is_empty() => rel.display().to_string(),
        _ => path.display().to_string(),
    }
}

fn take_value(args: &mut Vec<String>, name: &str) -> Option<String> {
    if let Some(i) = args.iter().position(|a| a == name) {
        if i + 1 < args.len() { let v = args.remove(i + 1); args.remove(i); return Some(v); }
        args.remove(i);
        return Some(String::new());
    }
    let prefix = format!("{}=", name);
    let i = args.iter().position(|a| a.starts_with(&prefix))?;
    Some(args.remove(i)[prefix.len()..].to_string())
}

fn take_flag(args: &mut Vec<String>, name: &str) -> bool {
    match args.iter().position(|a| a == name) { Some(i) => { args.remove(i); true } None => false }
}

/// The options of a command line and what is left: (options with their values, the rest in order).
fn split(rest: &[String]) -> (Vec<String>, Vec<String>) {
    let (mut opts, mut pos) = (Vec::new(), Vec::new());
    let mut i = 0;
    while i < rest.len() {
        let a = &rest[i];
        if a.starts_with("--") || (a.starts_with('-') && a.len() == 2 && !a.chars().nth(1).is_some_and(|c| c.is_ascii_digit())) {
            opts.push(a.clone());
            if VALUED.contains(&a.as_str()) && i + 1 < rest.len() { opts.push(rest[i + 1].clone()); i += 1; }
        } else { pos.push(a.clone()); }
        i += 1;
    }
    (opts, pos)
}

fn has(opts: &[String], name: &str) -> bool { opts.iter().any(|o| o == name) }
fn value_of(opts: &[String], name: &str) -> Option<String> { opts.iter().position(|o| o == name).and_then(|i| opts.get(i + 1).cloned()) }
fn without(opts: &[String], name: &str, valued: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < opts.len() {
        if opts[i] == name { if valued { i += 1; } } else { out.push(opts[i].clone()); }
        i += 1;
    }
    out
}

fn looks_like_path(a: &str) -> bool {
    a == "." || a.ends_with(".cell") || a.ends_with(".toml") || a.contains('/') && Path::new(a).exists() || Path::new(a).is_dir()
}

fn refuse(ctx: &Ctx, what: &str, why: &str) -> ! {
    let role = ctx.role.clone().unwrap_or_default();
    println!("[{}] refused: {} {} — stop and ask; soma next says what you can do now", role, what, why);
    println!("next: {} next", ctx.soma());
    journal(ctx, what.split(' ').next().unwrap_or(""), &[], 2, 0, false, Some("refused"));
    std::process::exit(2)
}

/// Reads the command line before it is parsed. Returns the line to parse —
/// or, in a role, runs the command, shapes its output and exits.
pub fn enter(mut args: Vec<String>) -> Vec<String> {
    let inner = std::env::var("SOMA_INNER").is_ok();
    // the command: the first word that is not an option of the binary itself
    let mut at = 1;
    while at < args.len() && args[at].starts_with('-') {
        at += if ["--role", "--budget", "--stdlib"].contains(&args[at].as_str()) { 2 } else { 1 };
    }
    let cmd = args.get(at).cloned().unwrap_or_default();
    // `init --agent --role chair` keeps its own `--role`
    let (mut role, mut by_option, mut budget) = (None, false, None);
    if cmd != "init" {
        if let Some(r) = take_value(&mut args, "--role") { role = Some(r); by_option = true; }
        budget = take_value(&mut args, "--budget").and_then(|b| b.parse::<usize>().ok());
    }
    let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if role.is_none() && !inner { role = std::env::var("SOMA_ROLE").ok().filter(|r| !r.trim().is_empty()); }
    if role.is_none() && !inner {
        role = project_root(&here).and_then(|r| std::fs::read_to_string(r.join(".soma").join("role")).ok()).map(|t| t.trim().to_string()).filter(|r| !r.is_empty());
    }
    if inner { role = None; }
    if let Some(r) = &role {
        if !ROLES.contains(&r.as_str()) {
            eprintln!("error: no role `{}` — the roles are {} (`soma help --all`)", r, ROLES.join(", "));
            std::process::exit(2);
        }
    }
    let at = args.iter().skip(1).position(|a| !a.starts_with('-') || a == "--help" || a == "-h").map(|i| i + 1);
    let Some(at) = at else {
        if args.len() == 1 && !inner { help(role.as_deref(), false); }
        return args;
    };
    let cmd = args[at].clone();
    let rest: Vec<String> = args[at + 1..].to_vec();
    let lead: Vec<String> = args[1..at].to_vec();
    // (SOMA_INNER: the flat list of every command, as the parser has it — what the tools of the site read)
    if !inner && (cmd == "--help" || cmd == "-h" || (cmd == "help" && (rest.is_empty() || has(&rest, "--all")))) {
        help(role.as_deref(), has(&rest, "--all"));
    }
    let full = (role.is_some() || budget.is_some()) && has(&rest, "--full");
    let json = has(&rest, "--json");
    let mut ctx = Ctx { role, by_option, budget, full, json, root: project_root(&here), file: String::new() };

    // ── the folded names, both ways ──
    let (opts, mut pos) = split(&rest);
    let typed = cmd.clone();
    let mut notice: Option<String> = FOLDED.iter().find(|(old, _, now)| *old == typed && !now.is_empty()).map(|(old, _, now)| format!("({} is now: {})", old, now));
    if typed == "describe" && has(&opts, "--builtins") { notice = Some("(describe --builtins is now: soma docs builtins)".to_string()); }
    if typed == "fix" && has(&opts, "--edition") { notice = Some("(fix --edition is now: soma migrate --edition)".to_string()); }
    if typed == "doctor" && has(&opts, "--program") { notice = Some("(doctor --program is now: soma check --unstated)".to_string()); }
    if typed == "law" && has(&opts, "--modules") { notice = Some("(law --modules is now: soma module)".to_string()); }
    if typed == "law" && has(&opts, "--graph") { notice = Some("(law --graph is now: soma module --graph)".to_string()); }
    if typed == "skeleton" && has(&opts, "--frontier") { notice = Some("(skeleton --frontier is now: soma module <Law> --frontier)".to_string()); }
    // the agent command a typed name belongs to
    let mut agent: String = FOLDED.iter().find(|(old, _, _)| *old == typed).map(|(_, a, _)| a.to_string()).unwrap_or_else(|| typed.clone());
    if typed == "doctor" && has(&opts, "--program") { agent = "check".to_string(); }
    if typed == "law" && (has(&opts, "--modules") || has(&opts, "--graph")) { agent = "module".to_string(); }
    if typed == "skeleton" && has(&opts, "--frontier") { agent = "module".to_string(); }
    if typed == "describe" && has(&opts, "--builtins") { agent = "docs".to_string(); }

    // `next --for <role>`: the queue of another role, read — the architect hands it to agents of that role
    if typed == "next" {
        if let Some(r) = value_of(&opts, "--for") {
            if !ROLES.contains(&r.as_str()) { eprintln!("error: no role `{}` — the roles are {}", r, ROLES.join(", ")); std::process::exit(2); }
            ctx.role = Some(r);
            ctx.by_option = true;
        }
    }
    // ── what a role refuses ──
    if let Some(role) = ctx.role.clone() {
        if let Some((c, o)) = OWNER.iter().find(|(c, o)| *c == typed && (o.is_empty() || has(&opts, o))) {
            refuse(&ctx, format!("{}{}{}", c, if o.is_empty() { "" } else { " " }, o).trim(), &format!("is the owner's gesture, not role \"{}\"", role));
        }
        let mine = role_card(&role).2;
        if !mine.contains(&agent.as_str()) && !HARNESS.contains(&typed.as_str()) {
            let why = if AGENT.iter().any(|(c, _)| *c == agent) {
                let whose: Vec<&str> = ROLES.iter().filter(|r| role_card(r).2.contains(&agent.as_str())).cloned().collect();
                format!("is outside role \"{}\" (it is of {}) — your commands: {}", role, whose.join(", "), mine.join(", "))
            } else if OPERATIONS.contains(&typed.as_str()) {
                format!("is run by a person or a script, not by role \"{}\" — your commands: {}", role, mine.join(", "))
            } else { format!("is no command of role \"{}\" — your commands: {}", role, mine.join(", ")) };
            refuse(&ctx, &typed, &why);
        }
    }

    // ── front-only commands ──
    if typed == "mcp" {
        if has(&opts, "--help") || has(&opts, "-h") {
            println!("soma mcp — the MCP server of Soma, in the binary (JSON-RPC 2.0 over stdin and stdout, one message a line)\n\nUsage: soma [--role <ROLE>] mcp\n\nIts tools are `soma_<command>` for the commands of an agent — in a role, those of the role and no other — each answering the command's `--json`.\nA client starts it; it then reads requests on stdin until it closes. `soma docs roles` says more.");
            std::process::exit(0);
        }
        crate::mcp::serve(&ctx);
    }
    if typed == "doctor" && has(&opts, "--usage") { usage(&ctx); }
    if typed == "docs" {
        if let Some(word) = value_or_next(&opts, &pos, "--find") { docs_find(&ctx, &word); }
        if pos.is_empty() && opts.iter().all(|o| o == "--json") && ctx.role.is_some() { role_page_out(&ctx); }
    }

    // ── the program, when the line names none ──
    let mut file: Option<String> = None;
    // the program as the line named it, when it did
    let mut given_as: Option<String> = None;
    if WITH_FILE.contains(&typed.as_str()) && !(typed == "describe" && has(&opts, "--builtins")) && !has(&opts, "--check-attestation") {
        if pos.first().is_some_and(|p| looks_like_path(p)) {
            let given = pos.remove(0);
            given_as = Some(given.clone());
            let keeps_dir = typed == "test" || (typed == "law" && has(&opts, "--modules")) || (typed == "module" && pos.is_empty() && !has(&opts, "--graph"));
            // (with no role a folder is what it was in 5.0.0: every program under it)
            file = Some(if Path::new(&given).is_dir() && !keeps_dir && ctx.role.is_some() {
                match project_root(Path::new(&given)).filter(|_| Path::new(&given).join("soma.toml").is_file()).and_then(|r| entry_of(&r)) { Some(e) => shown(&e), None => given }
            } else { given });
        } else if let (true, "test", Some(r)) = (ctx.role.is_some(), typed.as_str(), ctx.root.as_ref()) {
            // in a role, the tests of a project are those of every file of it
            file = Some(Some(shown(r)).filter(|s| !s.is_empty() && !Path::new(s).is_absolute()).unwrap_or_else(|| ".".to_string()));
        } else if let Some(e) = ctx.root.as_ref().and_then(|r| entry_of(r)) {
            file = Some(shown(&e));
        }
    }
    if let Some(f) = &file { ctx.file = f.clone(); }
    // in a role a command that needs the program and finds none says so, once, in the role's shape
    if file.is_none() && ctx.role.is_some() && WITH_FILE.contains(&typed.as_str()) && !(typed == "module" && pos.is_empty()) && !has(&opts, "--check-attestation") && !has(&opts, "--help") && !(typed == "describe" && has(&opts, "--builtins")) {
        println!("[{}] {}: no program found — name it (`soma {} app.cell`), or say which it is in soma.toml: `[package] entry = \"app.cell\"`", ctx.role.clone().unwrap_or_default(), agent, agent);
        println!("next: stop — tell whoever set this project up: the program is not named");
        std::process::exit(2);
    }
    let law_opt = |opts: &[String]| -> Vec<String> { value_of(opts, "--module").or_else(|| value_of(opts, "--law")).map(|l| vec!["--law".to_string(), l]).unwrap_or_default() };
    let f = file.clone().unwrap_or_default();
    let root_dir = || ctx.root.as_ref().map(|r| shown(r)).filter(|s| !s.is_empty()).unwrap_or_else(|| ".".to_string());

    // ── the new forms, as the binary runs them ──
    let s = |x: &str| x.to_string();
    let line: Vec<String> = match typed.as_str() {
        "next" if has(&opts, "--list") => [vec![s("holes"), f.clone()], without(&opts, "--list", false)].concat(),
        "check" if has(&opts, "--unstated") => [vec![s("doctor"), s("--program"), f.clone()], law_opt(&opts), without(&without(&without(&opts, "--unstated", false), "--module", true), "--law", true)].concat(),
        "check" if has(&opts, "--fix") => [vec![s("fix"), f.clone()], without(&opts, "--fix", false)].concat(),
        "skeleton" if has(&opts, "--refs") => [vec![s("refs"), f.clone()], pos.clone(), without(&opts, "--refs", false)].concat(),
        "module" if has(&opts, "--graph") => [vec![s("law"), f.clone(), s("--graph")], without(&opts, "--graph", false)].concat(),
        "module" if has(&opts, "--frontier") => [vec![s("skeleton"), f.clone(), s("--frontier")], pos.clone(), without(&opts, "--frontier", false)].concat(),
        "module" if pos.is_empty() => [vec![s("law"), if f.is_empty() || f.ends_with(".cell") { root_dir() } else { f.clone() }, s("--modules")], opts.clone()].concat(),
        // RFC 0012: what the law says always holds, proven by Dafny
        "verify" if has(&opts, "--rules") => [vec![s("prove"), f.clone()], pos.clone(), without(&opts, "--rules", false)].concat(),
        "refute" if has(&opts, "--monitor") => [vec![s("monitor"), f.clone()], pos.clone(), without(&opts, "--monitor", false)].concat(),
        "refute" if has(&opts, "--search") => [vec![s("attack"), f.clone()], pos.clone(), without(&opts, "--search", false)].concat(),
        "docs" if pos.first().is_some_and(|p| is_code(p)) => vec![s("explain"), pos[0].clone()],
        "docs" if pos.first().is_some_and(|p| p == "builtins") && pos.len() > 1 => builtin(&pos[1]),
        "docs" if pos.first().is_some_and(|p| p == "properties") => vec![s("props")],
        "docs" if has(&opts, "--example") => [vec![s("example")], pos.clone()].concat(),
        "migrate" if has(&opts, "--edition") => [vec![s("fix")], pos.clone(), opts.clone()].concat(),
        // the line as it was typed, with the program where it was missing (or where a role reads a folder as its entry)
        _ if file.is_some() => {
            match &given_as {
                Some(t) => [vec![typed.clone()], rest.iter().map(|a| if a == t { f.clone() } else { a.clone() }).collect()].concat(),
                None => [vec![typed.clone(), f.clone()], rest.clone()].concat(),
            }
        }
        _ => [vec![typed.clone()], rest.clone()].concat(),
    };

    let shaped = !inner && (ctx.role.is_some() || ctx.budget.is_some() || (typed == "next" && (has(&rest, "--wave") || has(&rest, "--claim"))) || (typed == "check" && (has(&rest, "--warnings") || has(&rest, "--code") || has(&rest, "--cell"))) || (typed == "test" && has(&rest, "--passed")));
    if shaped && AGENT.iter().any(|(c, _)| *c == agent) {
        crate::shape::run(&ctx, &agent, &typed, &line, &rest);
    }
    if !inner {
        // a folded name says the new one — to a person: a script that reads the output gets what 5.0.0 printed
        if let Some(n) = &notice { if !json && std::io::IsTerminal::is_terminal(&std::io::stderr()) { eprintln!("{}", n); } }
        // (with no role nothing is written: the journal measures the shaped outputs, and a script's project is left as it was)
    }
    [vec![args[0].clone()], lead, line].concat()
}

fn value_or_next(opts: &[String], pos: &[String], name: &str) -> Option<String> {
    if !has(opts, name) { return None; }
    pos.first().cloned()
}

fn is_code(p: &str) -> bool {
    p.len() == 5 && (p.starts_with('E') || p.starts_with('W')) && p[1..].chars().all(|c| c.is_ascii_digit())
}

/// This binary, run with no role: (stdout, stderr, exit code).
pub fn inner(args: &[String], stdin: bool) -> (String, String, i32) {
    let me = std::env::current_exe().unwrap_or_else(|e| { eprintln!("error: cannot locate the soma binary: {e}"); std::process::exit(1) });
    let mut cmd = std::process::Command::new(me);
    cmd.args(args).env("SOMA_INNER", "1").env_remove("SOMA_ROLE").env("NO_COLOR", "1");
    cmd.stdin(if stdin { std::process::Stdio::inherit() } else { std::process::Stdio::null() });
    match cmd.output() {
        Ok(o) => (String::from_utf8_lossy(&o.stdout).to_string(), String::from_utf8_lossy(&o.stderr).to_string(), o.status.code().unwrap_or(-1)),
        Err(e) => (String::new(), format!("cannot run soma: {}", e), 1),
    }
}

fn builtin(name: &str) -> ! {
    let (out, _, _) = inner(&["describe".to_string(), "--builtins".to_string()], false);
    let hit: Vec<&str> = out.lines().filter(|l| l.trim_start().trim_start_matches(['✗', ' ']).starts_with(&format!("{}(", name))).collect();
    if hit.is_empty() {
        let mut near: Vec<&str> = out.lines().filter(|l| l.contains(name) && l.contains('(')).take(3).collect();
        near.dedup();
        println!("no builtin `{}`{}", name, if near.is_empty() { " — `soma docs builtins` lists them".to_string() } else { format!(" — the closest:\n{}", near.join("\n")) });
        std::process::exit(2);
    }
    for l in hit { println!("{}", l.trim()); }
    std::process::exit(0)
}

// ── help ─────────────────────────────────────────────────────────────

fn help(role: Option<&str>, all: bool) -> ! {
    if let (Some(r), false) = (role, all) {
        let (writes, not, mine) = role_card(r);
        println!("soma {} — role \"{}\": you write {}; you do not touch {}.\n", env!("CARGO_PKG_VERSION"), r, writes, not);
        for c in mine { println!("  soma {:<9} {}", c, AGENT.iter().find(|(n, _)| n == c).map(|(_, q)| *q).unwrap_or("")); }
        println!("\nStart with `soma next`: it says the one thing to do, or that you stop. `soma docs` is the page of your role.");
        println!("other commands: outside your role; `soma help --all` names them.");
        std::process::exit(0);
    }
    println!("soma {} — a language for programs written with coding agents\n", env!("CARGO_PKG_VERSION"));
    println!("For an agent: eleven commands, one question each");
    for (c, q) in AGENT { println!("  soma {:<9} {}", c, q); }
    println!("\nA role shows an agent its own commands, refuses the others and shapes every output (verdict first, `next:` last):");
    for r in ROLES { let (w, _, m) = role_card(r); println!("  --role {:<11} writes {} — {}", r, w, m.join(", ")); }
    println!("  taken by `--role <name>`, `SOMA_ROLE`, or the line of `.soma/role` (`soma init --agent --role <name>`). No role: every command, as before.");
    println!("\nThe owner's gestures (refused in every role): law --lock, skeleton --freeze, skeleton --amend, fingerprint, verify --attest, verify --check-attestation");
    if all {
        println!("\nOperations (a person, a script, the harness): {}", OPERATIONS.join(", "));
        println!("\nFolded names (they still run, and say the new one):");
        for (old, _, now) in FOLDED.iter().filter(|(_, _, n)| !n.is_empty()) { println!("  {:<10} {}", old, now); }
        println!("  doctor --program    soma check --unstated\n  law --modules       soma module\n  law --graph         soma module --graph\n  skeleton --frontier soma module <Law> --frontier\n  --law <file>        --module <Name>");
    } else {
        println!("\n`soma help --all`: operations (run, serve, init, …) and the folded names. `soma <command> --help`: its options.");
    }
    std::process::exit(0)
}

// ── the journal (RFC 0009): what was run, never what was written ─────

fn journal_on(root: &Path) -> bool {
    manifest(root).and_then(|m| m.get("agent")?.get("journal")?.as_bool()).unwrap_or(true)
}

/// One line per command in `.soma/journal.jsonl`: the role, the command,
/// its options (names only), the exit code, the diagnostic codes, the size
/// of the output, cut or not. No content of the program, no path.
pub fn journal(ctx: &Ctx, cmd: &str, rest: &[String], exit: i32, size: usize, cut: bool, note: Option<&str>) {
    let Some(root) = &ctx.root else { return };
    if std::env::var("SOMA_INNER").is_ok() || !journal_on(root) || ["hook", "lsp", "mcp", "help"].contains(&cmd) { return; }
    let dir = root.join(".soma");
    let path = dir.join("journal.jsonl");
    // said once, the first time someone can read it (a person, or an agent in a role)
    let first = !std::fs::read_to_string(&path).is_ok_and(|t| t.contains("\"journal\":\"announced\""));
    if std::fs::create_dir_all(&dir).is_err() { return; }
    let options: Vec<&String> = rest.iter().filter(|a| a.starts_with("--")).collect();
    // what the command was about: a kind of target, never its name… except a diagnostic code or a rule's id, which are no content
    let target = rest.iter().find(|a| !a.starts_with('-') && !looks_like_path(a)).map(|t| if is_code(t) { "code" } else if t.contains('.') { "signal" } else if t.chars().any(|c| c.is_ascii_digit() || c == '-') { "rule" } else { "name" });
    let line = serde_json::json!({
        "role": ctx.role, "command": cmd, "options": options, "target": target, "exit": if exit < 0 { serde_json::Value::Null } else { serde_json::json!(exit) },
        "codes": CODES.with(|c| c.borrow().clone()), "tokens": if exit < 0 { serde_json::Value::Null } else { serde_json::json!(size) }, "cut": cut, "note": note,
        "work": WORK.with(|w| w.borrow().clone()),
    });
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{}", line);
        if first && (ctx.role.is_some() || std::io::IsTerminal::is_terminal(&std::io::stderr())) { let _ = writeln!(f, "{}", serde_json::json!({"journal": "announced"})); eprintln!("journal: .soma/journal.jsonl — local, no program content; `[agent] journal = false` in soma.toml turns it off"); }
    }
}

thread_local! {
    /// the diagnostic codes of the output being shaped
    pub static CODES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// what unit of work the command closed: "hole" (a body written and accepted), "rule" (a verdict recorded)
    pub static WORK: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// `soma doctor --usage`: what the journal shows of how the tools are used.
/// These numbers describe the use, not the quality of the program.
fn usage(ctx: &Ctx) -> ! {
    let Some(root) = &ctx.root else { eprintln!("no project here (no soma.toml): there is no journal to read"); std::process::exit(2) };
    let text = std::fs::read_to_string(root.join(".soma").join("journal.jsonl")).unwrap_or_default();
    let lines: Vec<serde_json::Value> = text.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).filter(|l| l["command"].is_string()).collect();
    if lines.is_empty() {
        println!("the journal is empty (.soma/journal.jsonl){}", if journal_on(root) { "" } else { " — it is turned off: `[agent] journal = false` in soma.toml" });
        std::process::exit(0);
    }
    let mut roles: BTreeSet<String> = lines.iter().map(|l| l["role"].as_str().unwrap_or("(no role)").to_string()).collect();
    if roles.is_empty() { roles.insert("(no role)".to_string()); }
    let mut doc = serde_json::Map::new();
    let mut out = vec![format!("the use of the tools, from {} line{} of .soma/journal.jsonl — these numbers describe the use, not the quality of the program", lines.len(), if lines.len() == 1 { "" } else { "s" })];
    for role in &roles {
        let mine: Vec<&serde_json::Value> = lines.iter().filter(|l| l["role"].as_str().unwrap_or("(no role)") == role).collect();
        let mut calls: BTreeMap<String, usize> = BTreeMap::new();
        for l in &mine { *calls.entry(l["command"].as_str().unwrap_or("").to_string()).or_default() += 1; }
        let own: Vec<&str> = if ROLES.contains(&role.as_str()) { role_card(role).2.to_vec() } else { AGENT.iter().map(|(c, _)| *c).collect() };
        let never: Vec<&str> = own.iter().filter(|c| !calls.contains_key(**c)).cloned().collect();
        let refused: Vec<String> = mine.iter().filter(|l| l["note"] == "refused" || l["exit"] == 2).map(|l| l["command"].as_str().unwrap_or("").to_string()).collect();
        let holes = mine.iter().filter(|l| l["work"] == "hole").count();
        let rules = mine.iter().filter(|l| l["work"] == "rule").count();
        let total_tokens: usize = mine.iter().filter_map(|l| l["tokens"].as_u64()).sum::<u64>() as usize;
        // a cut output, and whether the same command came again with --full or a narrower scope right after
        let mut cut = 0;
        let mut asked = 0;
        for (i, l) in mine.iter().enumerate() {
            if l["cut"] != true { continue; }
            cut += 1;
            if mine.get(i + 1).is_some_and(|n| n["command"] == l["command"] && n["options"] != l["options"]) { asked += 1; }
        }
        let mut codes: BTreeMap<String, usize> = BTreeMap::new();
        for l in &mine { for c in l["codes"].as_array().into_iter().flatten() { *codes.entry(c.as_str().unwrap_or("").to_string()).or_default() += 1; } }
        let mut top: Vec<(String, usize)> = codes.into_iter().collect();
        top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        top.truncate(10);
        out.push(format!("\n{} — {} call{}, about {} tokens of output", role, mine.len(), if mine.len() == 1 { "" } else { "s" }, total_tokens));
        out.push(format!("  calls:           {}", calls.iter().map(|(c, n)| format!("{} {}", c, n)).collect::<Vec<_>>().join(", ")));
        out.push(format!("  never called:    {}", if never.is_empty() { "—".to_string() } else { never.join(", ") }));
        out.push(format!("  refused:         {}{}", refused.len(), if refused.is_empty() { String::new() } else { format!(" ({})", refused.join(", ")) }));
        out.push(format!("  per hole filled: {}", if holes == 0 { "no hole filled".to_string() } else { format!("{:.1} calls, {} tokens of output ({} hole{})", mine.len() as f64 / holes as f64, total_tokens / holes, holes, if holes == 1 { "" } else { "s" }) }));
        out.push(format!("  per rule reviewed: {}", if rules == 0 { "no rule reviewed".to_string() } else { format!("{:.1} calls, {} tokens of output ({} rule{})", mine.len() as f64 / rules as f64, total_tokens / rules, rules, if rules == 1 { "" } else { "s" }) }));
        out.push(format!("  outputs cut:     {}{}", cut, if cut == 0 { String::new() } else { format!(", {} followed by a call for the rest", asked) }));
        out.push(format!("  diagnostics:     {}", if top.is_empty() { "—".to_string() } else { top.iter().map(|(c, n)| format!("{} ×{}", c, n)).collect::<Vec<_>>().join(", ") }));
        doc.insert(role.clone(), serde_json::json!({ "calls": calls, "never_called": never, "refused": refused, "holes_filled": holes, "rules_reviewed": rules,
            "tokens": total_tokens, "cut": cut, "cut_then_asked": asked, "diagnostics": top.iter().map(|(c, n)| serde_json::json!({"code": c, "count": n})).collect::<Vec<_>>() }));
    }
    if ctx.json { println!("{}", serde_json::to_string_pretty(&serde_json::json!({"schema": "soma.usage/1", "lines": lines.len(), "roles": doc})).unwrap_or_default()); }
    else { for l in out { println!("{}", l); } }
    std::process::exit(0)
}

// ── docs: the page of a role, and where a word is spoken of ──────────

/// The page of a role (RFC 0009, annex B): what it writes, what it does
/// not touch, its commands, the loop, when it stops, five faults. No
/// syntax: that is `soma docs flesh`, `skeleton --brief`, `law --brief`.
pub fn role_page(role: &str, soma: &str) -> String {
    let (writes, not, mine) = role_card(role);
    let mut out = format!("# Role \"{}\"\n\nYou write {}.\nYou do not touch {}. If one of them is in your way, you stop and say so: it is not yours to change.\n\n## Your {} commands\n\n", role, writes, not, mine.len());
    for c in mine { out.push_str(&format!("    {} {:<9} {}\n", soma, c, AGENT.iter().find(|(n, _)| n == c).map(|(_, q)| *q).unwrap_or(""))); }
    let (the_loop, stops, faults, syntax): (&str, &str, [&str; 5], &str) = match role {
        "loi" => ("`next` → write or correct the law → `module` (the laws alone: owns, exports, uses, defects) → `check` → `next`.",
            "`next` says `stop`: the law is the owner's to lock. Or a rule needs a fact you do not have: ask, do not invent it.",
            ["A rule that names a cell, a signal or a line of code: a law names no code.",
             "A symbol declared in two laws (E0146): one owner; the others say `uses`.",
             "A law that names a symbol of a law it does not use directly (E0149): `uses` is not transitive.",
             "A rule on the action of another law (E0150): an action is guarded by its own law.",
             "A sentence that says two acts of two modules: it is two rules, one in each law."],
            "`soma docs law --brief` before you write; `soma docs modules` for several laws."),
        "squelette" => ("`next` → `module <Law>` (all there is to read) → write the skeleton `of <Law>` → `skeleton Cell.signal --cascade` on what crosses modules → `check` → `verify` → `next`. To hand the bodies out: `next --for chair --wave`, and start each agent with the line it gives.",
            "`next` says `stop`: the skeleton is the owner's to freeze. Or the law is silent or wrong: say what is missing, do not write the rule.",
            ["A call to a module the law does not use (E0156): remove it, or carry it to the owner as a missing `uses`.",
             "A signal that writes what a `maps` reads and says neither `realizes` nor `silent` (E0138).",
             "A `maps` in a cell of another module than the law that owns the state (E0153).",
             "A frame left open: say `reads`, `writes`, `calls`, `moves`, and `entry` or `internal`.",
             "A signal with no comment: the comment is the brief a body is written from."],
            "`soma docs skeleton --brief` before you write; `soma docs modules`."),
        "chair" => ("`next` → the brief (`skeleton Cell.signal`) → `fill Cell.signal` → `check` → `test` → `next`.",
            "`next` says `stop`. Or the brief is not enough to write the body. Or the same error comes back a third time. Then say what is missing: the frame and the law are not yours.",
            ["A body that goes outside its frame: bring the body back inside. If the rule cannot be served inside this frame, stop: the frame is the architect's.",
             "A refusal written by hand for a rule that has a formal reading: its guard is derived, you do not write it.",
             "A rule in a sentence served nowhere: a refusal `require … else Tag \"…\" under \"ID\"`, or the statement `under \"ID\"` in the branch that handles the case.",
             "A test that has never failed: write the case the rule refuses, and see it fail before the body exists.",
             "An `exempt` or an edit of the law to make a check pass: never. Say what is missing to whoever owns the law."],
            "`soma docs flesh`: the syntax a body needs, on one page."),
        "relecteur" => ("`next` → `review \"ID\"` (the page of the rule) → read → `review \"ID\" --verdict …` → `next`.",
            "`next` says `stop`: every rule has a verdict for this skeleton.",
            ["A verdict `faithful` because the checks are green: the checks do not read a sentence. Read the pieces of the rule, one by one.",
             "A `gap` without the piece, the signal, the quote and a concrete case: it is refused, and rightly.",
             "A defect of the law reported as a gap of the program: that verdict is `law-defect`.",
             "Editing anything outside `reviews/`: you wrote nothing here, and that is what your reading is worth.",
             "`doubtful` left without saying what would settle it."],
            "`soma review` alone: the count by verdict, and what was never read."),
        _ => ("`next` → `refute --monitor \"ID\"` (the predicate) → `refute --search \"ID\"` → `refute --trace <file>` → `next`.",
            "`next` says `stop`: every rule that says what always holds has an attempt for this program.",
            ["A trace that a call refuses (`rejected`): it proves nothing. Read which call was refused.",
             "A trace aimed at another program (`mismatch`): the fingerprint changed; search again.",
             "`holds` taken for a proof: it is one trace that did not break the rule.",
             "A refutation not kept: a trace that refutes goes in `refutations/`, where `soma law` replays it.",
             "Editing the program to see: you write traces, nothing else."],
            "`soma refute --help`: the four verdicts and their exit codes, which are this command's own."),
    };
    out.push_str(&format!("\n## The loop\n\n{}\nEvery output ends with `next:` — the command to run, or `stop`.\n\n## When you stop\n\n{}\nAn output that says `stop` is a complete answer: report it, and wait. Do not look for work to have something to show.\n\n## What you do not know\n\n`{} docs --find <word>` before you say the language cannot do something. `{} docs <CODE>` explains a diagnostic.\n{}\n\n## Five faults of this role\n\n", the_loop, stops, soma, soma, syntax));
    for (i, f) in faults.iter().enumerate() { out.push_str(&format!("{}. {}\n", i + 1, f)); }
    out.push_str("\nExit codes, the same for every command: 0 done; 1 a defect you wrote and can fix; 2 usage, or outside your role; 3 stop — the rest waits for the owner.\n");
    out
}

fn role_page_out(ctx: &Ctx) -> ! {
    let role = ctx.role.clone().unwrap_or_default();
    let page = role_page(&role, &ctx.soma());
    if ctx.json {
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({"schema": "soma.docs/2", "role": role, "exit": 0, "verdict": format!("the page of role {}", role), "not_judged": "", "cut": [], "text": page,
            "next": {"command": format!("{} next", ctx.soma()), "why": "the one thing to do", "stop": false}})).unwrap_or_default());
    } else {
        println!("[{}] docs: the page of your role", role);
        print!("{}", page);
        println!("next: {} next", ctx.soma());
    }
    journal(ctx, "docs", &[], 0, tokens(&page), false, None);
    std::process::exit(0)
}

const TOPICS: [&str; 19] = ["agent", "agents", "native", "method", "skeleton", "law", "modules", "roles", "flesh", "law-brief", "skeleton-brief", "releases", "reference", "gotchas", "guarantees", "serving", "operations", "cluster", "agents-md"];

/// `soma docs --find <word>`: the topics and the sections that speak of it.
fn docs_find(ctx: &Ctx, word: &str) -> ! {
    let w = word.to_lowercase();
    let mut hits: Vec<String> = Vec::new();
    for topic in TOPICS {
        let (text, _, _) = inner(&["docs".to_string(), topic.to_string()], false);
        let mut section = String::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for line in text.lines() {
            if line.starts_with('#') { section = line.trim_start_matches('#').trim().to_string(); }
            if line.to_lowercase().contains(&w) && seen.insert(section.clone()) {
                hits.push(format!("  soma docs {:<15} § {}", topic, if section.is_empty() { "(top)" } else { &section }));
            }
        }
    }
    let (builtins, _, _) = inner(&["describe".to_string(), "--builtins".to_string()], false);
    let named: Vec<&str> = builtins.lines().filter(|l| l.to_lowercase().contains(&w) && l.contains('(')).take(5).collect();
    println!("{}docs: `{}` — {} section{} speak of it{}", ctx.tag(), word, hits.len(), if hits.len() == 1 { "" } else { "s" }, if named.is_empty() { String::new() } else { format!(", {} builtin{}", named.len(), if named.len() == 1 { "" } else { "s" }) });
    let budget = ctx.budget.unwrap_or(1500);
    let mut used = 0;
    let mut cut = 0;
    for h in &hits { if ctx.full || used + tokens(h) <= budget { println!("{}", h); used += tokens(h); } else { cut += 1; } }
    for b in &named { println!("  builtin  {}", b.trim()); }
    if cut > 0 { println!("cut: {} more sections — {} docs --find {} --full", cut, ctx.soma(), word); }
    if hits.is_empty() && named.is_empty() { println!("  nothing speaks of `{}`: try another word before saying the language cannot do it", word); }
    if ctx.role.is_some() { println!("next: {} docs <topic>   (the first line above names it)", ctx.soma()); }
    journal(ctx, "docs", &["--find".to_string()], 0, used, cut > 0, None);
    std::process::exit(0)
}

/// The budget of an output, in estimated tokens: `--budget`, `[agent] budget` of soma.toml, the default.
pub fn budget_of(ctx: &Ctx, key: &str) -> usize {
    if ctx.full { return usize::MAX; }
    if let Some(b) = ctx.budget { return b; }
    if let Some(b) = ctx.root.as_ref().and_then(|r| manifest(r)).and_then(|m| m.get("agent")?.get("budget")?.get(key)?.as_integer()) { return b.max(0) as usize; }
    match key {
        "next" => 200, "list" => 1500, "docs" => 4000, "index" => 2500, "cell" => 2500, "brief" => 3000, "law" => 1500, "rule" => 1000,
        "review" => 2500, "check" => 1500, "verify" => 2500, "test" => 1500,
        "module" => ctx.root.as_ref().and_then(|r| manifest(r)).and_then(|m| m.get("modules")?.get("reading_tokens")?.as_integer()).map(|b| b as usize).unwrap_or(usize::MAX),
        _ => 4000,
    }
}
