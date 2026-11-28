use std::fs;
use std::process;

use crate::pkg;

pub fn cmd_init(name: Option<&str>, skeleton: bool, law: bool) {
    let cwd = std::env::current_dir().unwrap();
    // `soma init .`: here
    let name = name.filter(|n| *n != "." && *n != "./");

    let (project_dir, project_name) = if let Some(n) = name {
        // a new directory named by plain segments: `work/tmp/..` is the
        // existing `work` (it was initialized over), and the last segment is
        // the package name written into soma.toml (`bad name` was taken)
        let path = std::path::Path::new(n);
        let plain = path.components().all(|c| matches!(c, std::path::Component::Normal(_)));
        let last = path.file_name().and_then(|f| f.to_str()).unwrap_or("");
        let name_ok = !last.is_empty() && !last.starts_with('.') && last.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.');
        if !plain || !name_ok {
            eprintln!("error: '{}' is not a project name — use letters, digits, '-', '_' (an optional parent path of plain directories, no '..' or absolute path)", n);
            process::exit(1);
        }
        let dir = cwd.join(n);
        if dir.exists() {
            eprintln!("error: directory '{}' already exists", n);
            process::exit(1);
        }
        fs::create_dir_all(&dir).unwrap_or_else(|e| {
            eprintln!("error: cannot create directory '{}': {}", n, e);
            process::exit(1);
        });
        (dir, last.to_string())
    } else {
        let n = cwd.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("myapp")
            .to_string();
        (cwd.clone(), n)
    };

    let manifest_path = project_dir.join("soma.toml");
    if manifest_path.exists() {
        eprintln!("soma.toml already exists");
        process::exit(1);
    }

    let mut manifest = pkg::Manifest::new(&project_name);
    // a skeleton says what its lifecycle must do: one property, proven by `soma verify`
    if skeleton || law { manifest.verify.eventually = vec!["closed".to_string()]; }
    if law { manifest.law.files = vec!["lois/orders.law".to_string(), "lois/payments.law".to_string()]; }
    manifest.save(&manifest_path).unwrap_or_else(|e| {
        eprintln!("error: {}", e);
        process::exit(1);
    });

    let env = pkg::SomaEnv::init(&project_dir).unwrap_or_else(|e| {
        eprintln!("error: {}", e);
        process::exit(1);
    });

    // app.cell — the name every doc, the help text and the site use.
    let main_path = project_dir.join("app.cell");
    if !main_path.exists() && law {
        // a whole small project under a law, to imitate: the law, the typed
        // skeleton with its correspondence, the flesh, the tests under each rule
        fs::write(&main_path, LAW_SKELETON).ok();
        fs::create_dir_all(project_dir.join("lib")).ok();
        fs::write(project_dir.join("lib").join("shop.cell"), LAW_FLESH).ok();
        fs::create_dir_all(project_dir.join("lois")).ok();
        fs::write(project_dir.join("lois").join("payments.law"), LAW_FILE).ok();
        fs::write(project_dir.join("lois").join("orders.law"), LAW_BELOW).ok();
        // the owner of a law locks it; the example comes reviewed
        if let Ok(me) = std::env::current_exe() {
            let _ = process::Command::new(me).args(["law", "app.cell", "--lock"]).current_dir(&project_dir).output();
        }
    }
    if !main_path.exists() {
        fs::write(&main_path, if skeleton { STARTER_SKELETON } else { STARTER_APP }).ok();
        if skeleton {
            let lib = project_dir.join("lib");
            fs::create_dir_all(&lib).ok();
            let flesh = lib.join("counter.cell");
            if !flesh.exists() { fs::write(&flesh, STARTER_FLESH).ok(); }
        }
    }
    // AGENTS.md: any coding agent opening this project learns the loop
    // (check → verify → test) and where the exact references are.
    // The skill and the hook with it: the check runs after every edit
    // without the agent having to think of it.
    let agent_files = super::agent_setup::install(&project_dir);

    let rel_prefix = if let Some(n) = name {
        format!("{}/", n.trim_end_matches('/'))
    } else {
        String::new()
    };

    println!("initialized soma project: {}", project_name);
    println!("");
    println!("  {}soma.toml        project manifest", rel_prefix);
    if law {
        println!("  {}lois/orders.law   a law — what an order is, one rule; it exports `Order` and `closed`", rel_prefix);
        println!("  {}lois/payments.law a law that `uses Orders` — four rules (three formal, one sentence); law.lock holds both", rel_prefix);
        println!("  {}app.cell         the skeleton — types, memory, the lifecycle, the `maps`, each signal's frame; a test under each rule", rel_prefix);
        println!("  {}lib/shop.cell    the flesh — the handler bodies", rel_prefix);
    } else if skeleton {
        println!("  {}app.cell         the skeleton — memory, the lifecycle, and each signal's frame; tests", rel_prefix);
        println!("  {}lib/counter.cell the flesh — the handler bodies (one signal is left as a hole)", rel_prefix);
    } else {
        println!("  {}app.cell         entry point — a counter with an invariant, a lifecycle and tests", rel_prefix);
    }
    for line in &agent_files { println!("  {}{}", rel_prefix, line.lines().next().unwrap_or("")); }
    println!("  {}.soma_env/       isolated environment", rel_prefix);
    println!("    stdlib/         {} property definitions", env.all_cell_paths().len());
    println!("    packages/      dependencies (empty)");
    println!("    cache/          reserved (unused for now)");
    println!("");
    println!("next steps:");
    if name.is_some() {
        println!("  cd {}", project_name);
    }
    println!("  soma check app.cell && soma verify app.cell && soma test app.cell");
    if law {
        println!("  soma law app.cell                # each rule: where it is served and how, its tests");
        println!("  soma law app.cell --map          # the law and the program side by side");
        println!("  soma law . --modules             # the two laws as modules: what each owns, exports, uses");
        println!("  soma doctor --program app.cell   # what the skeleton uses of the language, and what it does not state");
        println!("  soma attack app.cell             # search for a trace that refutes a rule");
        println!("  soma run app.cell capture o1 500");
        return;
    }
    if skeleton {
        println!("  soma next app.cell               # the ONE thing to do now, and its command");
        println!("  soma skeleton app.cell Counter.reset     # the brief for that one signal");
        println!("  soma fill app.cell Counter.reset         # write its body (on stdin); it comes back checked");
        println!("  soma skeleton app.cell --freeze  # from then on the structure cannot change in passing");
    }
    println!("  soma run app.cell add 5");
    println!("  soma serve app.cell              # http://127.0.0.1:8080 — GET /, POST /counter/5");
    println!("  soma example invariant state_machine      # verified programs to start from");
    println!("  soma docs agent | guarantees | serving    # the language, offline");
}

/// The `[dependencies.<name>]` block for a dependency, as TOML text.
fn dependency_block(name: &str, dep: &pkg::Dependency, nl: &str) -> String {
    match dep {
        pkg::Dependency::Version(v) => format!("[dependencies]{nl}{} = \"{}\"{nl}", name, v),
        pkg::Dependency::Full(spec) => {
            let mut out = format!("[dependencies.{}]{nl}", name);
            for (k, v) in [("git", &spec.git), ("path", &spec.path), ("version", &spec.version),
                           ("branch", &spec.branch), ("subdir", &spec.subdir)] {
                if let Some(v) = v { out.push_str(&format!("{} = \"{}\"{nl}", k, v)); }
            }
            out
        }
    }
}

/// Put `name` in the manifest text, replacing any entry it already has,
/// and leaving every other line — comments included — exactly as written.
fn insert_dependency(text: &str, name: &str, dep: &pkg::Dependency) -> String {
    // a CRLF manifest stays CRLF: rewriting every line ending is the kind of
    // whole-file diff this function exists to avoid
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let header_of = |l: &str| {
        let t = l.trim();
        (t.starts_with('[') && t.ends_with(']')).then(|| t[1..t.len() - 1].trim().to_string())
    };
    // drop what this package already has: its line under [dependencies],
    // and any [dependencies.<name>] block
    let mut kept: Vec<&str> = Vec::new();
    let mut table = String::new();
    let mut skipping = false;
    for line in text.lines() {
        if let Some(h) = header_of(line) {
            skipping = h == format!("dependencies.{}", name);
            table = h;
            if skipping { continue; }
        } else if skipping {
            continue;
        } else if table == "dependencies" {
            let t = line.trim_start();
            if t.starts_with(name) && t[name.len()..].trim_start().starts_with('=') { continue; }
        }
        kept.push(line);
    }
    let mut out = kept.join(nl);
    if !out.ends_with(nl) { out.push_str(nl); }
    match dep {
        // a simple version goes under the existing [dependencies] header
        pkg::Dependency::Version(v) if out.lines().any(|l| header_of(l).as_deref() == Some("dependencies")) => {
            let at = out.lines().position(|l| header_of(l).as_deref() == Some("dependencies")).unwrap();
            let mut lines: Vec<String> = out.lines().map(|l| l.to_string()).collect();
            lines.insert(at + 1, format!("{} = \"{}\"", name, v));
            lines.join(nl) + nl
        }
        _ => {
            let blank = format!("{nl}{nl}");
            if !out.ends_with(&blank) { out.push_str(nl); }
            out + &dependency_block(name, dep, nl)
        }
    }
}

pub fn cmd_add(package: &str, version: Option<&str>, git: Option<&str>, path: Option<&str>) {
    if !crate::pkg::resolver::valid_package_name(package) {
        eprintln!("error: '{}' is not a package name (letters, digits, `_`, `-`, `.`; no `/`, no `..`)", package);
        std::process::exit(1);
    }
    let cwd = std::env::current_dir().unwrap();
    let manifest_path = cwd.join("soma.toml");

    if !manifest_path.exists() {
        eprintln!("error: no soma.toml found (run `soma init` first)");
        process::exit(1);
    }

    let mut manifest = pkg::Manifest::load(&manifest_path).unwrap_or_else(|e| {
        eprintln!("error: {}", e);
        process::exit(1);
    });

    let dep = if let Some(git_url) = git {
        pkg::Dependency::Full(pkg::DependencySpec {
            git: Some(git_url.to_string()),
            path: None,
            version: version.map(|v| v.to_string()),
            branch: None,
            subdir: None,
        })
    } else if let Some(local_path) = path {
        pkg::Dependency::Full(pkg::DependencySpec {
            git: None,
            path: Some(local_path.to_string()),
            version: None,
            branch: None,
            subdir: None,
        })
    } else {
        pkg::Dependency::Version(version.unwrap_or("*").to_string())
    };

    manifest.dependencies.insert(package.to_string(), dep.clone());
    // Edit the manifest's TEXT: re-serializing the struct dropped every
    // comment the author wrote and spelled out every default value.
    let text = std::fs::read_to_string(&manifest_path).unwrap_or_default();
    let edited = insert_dependency(&text, package, &dep);
    let ok = toml::from_str::<pkg::Manifest>(&edited)
        .map(|m| m.dependencies.contains_key(package))
        .unwrap_or(false);
    if !ok {
        eprintln!("error: soma.toml could not be edited safely — add the dependency by hand:");
        eprintln!("{}", dependency_block(package, &dep, "\n").trim_end());
        process::exit(1);
    }
    std::fs::write(&manifest_path, edited).unwrap_or_else(|e| {
        eprintln!("error: {}", e);
        process::exit(1);
    });

    println!("added {} to soma.toml", package);
    println!("run `soma install` to fetch it");
}

pub fn cmd_install() {
    let cwd = std::env::current_dir().unwrap();
    let manifest_path = cwd.join("soma.toml");
    let lock_path = cwd.join("soma.lock");

    if !manifest_path.exists() {
        eprintln!("error: no soma.toml found (run `soma init` first)");
        process::exit(1);
    }

    let manifest = pkg::Manifest::load(&manifest_path).unwrap_or_else(|e| {
        eprintln!("error: {}", e);
        process::exit(1);
    });

    let mut lock = pkg::LockFile::load(&lock_path).unwrap_or_default();

    let _env = pkg::SomaEnv::init(&cwd).unwrap_or_else(|e| {
        eprintln!("error: {}", e);
        process::exit(1);
    });

    println!("installing {} dependencies...", manifest.dependencies.len());

    let _env_packages = cwd.join(".soma_env").join("packages");
    let installed = pkg::resolve_and_install(&cwd.join(".soma_env"), &manifest, &mut lock)
        .unwrap_or_else(|e| {
            eprintln!("error: {}", e);
            process::exit(1);
        });

    lock.save(&lock_path).unwrap_or_else(|e| {
        eprintln!("error: {}", e);
        process::exit(1);
    });

    println!("");
    println!("installed {} packages", installed.len());
    for (name, path) in &installed {
        println!("  {} → {}", name, path.display());
    }
}

pub fn cmd_env() {
    let cwd = std::env::current_dir().unwrap();

    if let Some(env) = pkg::SomaEnv::load(&cwd) {
        let packages = env.list_packages();
        let cell_files = env.all_cell_paths();

        println!("soma environment: {}", env.root.display());
        println!("");
        println!("stdlib: {} files", cell_files.iter().filter(|p| p.starts_with(&env.stdlib_dir)).count());
        println!("packages: {}", packages.len());
        for pkg in &packages {
            println!("  {}", pkg);
        }
        println!("total .cell files: {}", cell_files.len());
    } else {
        println!("no environment found (run `soma init`)");
    }
}

/// The starter of `soma init --skeleton`: the same counter, structure first.
const STARTER_SKELETON: &str = r#"// A counter that cannot go negative, behind a session that must be opened
// before it is used and cannot be used once closed — written skeleton-first.
//
// This file is the STRUCTURE: memory, the lifecycle, and for each signal its
// frame — what its body may read, write, call and which edges it may take.
// The bodies are the flesh, in lib/counter.cell. `soma check` refuses a body
// that does anything its frame does not say.
//
//   soma check    app.cell      static gates, and every body against its frame
//   soma verify   app.cell      proves the `session` state machine
//   soma holes    app.cell      the signals with no body yet, in the order to write them
//   soma skeleton app.cell Counter.reset     everything needed to write that one body
//   soma test     app.cell      runs CounterTests

use lib::counter

skeleton Counter {
    memory {
        counts: Map<String, Int> [persistent]
        invariant counts >= 0 && counts <= 1000000
    }

    state session {
        initial: idle
        idle -> open
        open -> closed                                  // closed is terminal
    }

    face {
        // `entry`: called from outside the program. `internal "why"`: only by its own signals.
        // The count so far.
        signal total() -> Int
            internal "read by add and by request"
            reads counts
        // Adds `n` to the count; a negative amount is refused. Returns the new count.
        signal add(n: Int) -> Int
            entry
            writes counts
            calls total
        // Puts the count back to zero. Returns it.               (a hole: no body yet)
        signal reset() -> Int
            entry
            writes counts
        // Opens session `id`.
        signal open_session(id: String) -> String
            entry
            moves idle -> open
        // Closes session `id`: it cannot be opened again.
        signal close_session(id: String) -> String
            entry
            moves open -> closed
        // The HTTP entry: GET / reads the count, POST /counter/N adds N.
        signal request(method: String, path: String, body: String) -> Map
            entry
            calls total, add
    }
}

cell test CounterTests {
    rules {
        assert add(5) == 5
        assert_fails add(0 - 100) matching "NegativeAmount"   // refused…
        assert total() == 5                                   // …and the slot is unchanged
        assert request("POST", "/counter/-1", "")._status == 400
        assert request("POST", "/counter/2", "").total == 7
        assert open_session("s1") == "open"
        assert close_session("s1") == "closed"
        assert_fails open_session("s1")      // closed is terminal: no way back
    }
}
"#;

const LAW_SKELETON: &str = include_str!("starter_law/app.cell");
const LAW_FLESH: &str = include_str!("starter_law/shop.cell");
const LAW_FILE: &str = include_str!("starter_law/payments.law");
const LAW_BELOW: &str = include_str!("starter_law/orders.law");

const STARTER_FLESH: &str = r#"// The flesh of `skeleton Counter` (app.cell): handler bodies, nothing else.
// A parameter's type comes from the skeleton's signal. `reset` is not here:
// it is a hole — `soma skeleton app.cell Counter.reset` prints its brief.

flesh Counter {
    on total() { return counts.get("n") ?? 0 }

    on add(n) {
        require n >= 0 else NegativeAmount              // refused before anything is written
        let cur = counts.get("n") ?? 0
        require cur + n <= 1000000 else Full "counter would exceed 1000000"
        counts.set("n", cur + n)
        return total()
    }

    on open_session(id) {
        transition(id, "idle", "open")
        return get_status(id)
    }

    on close_session(id) {
        transition(id, "open", "closed")
        return get_status(id)
    }

    on request(method, path, body) {
        match map("method", method, "path", path) {
            {method: "GET", path: "/"} -> map("total", total())
            {method: "POST", path: "/counter/" + n} -> {
                let r = try { add(to_int(n)) }                     // a refusal becomes a status code, not a 500
                if r.error != () { return response(400, map("error", r.kind)) }
                map("total", r.value)
            }
            _ -> response(404, map("error", "not found"))
        }
    }
}
"#;

/// The starter program. It passes check, verify and test as written, and
/// shows the four things a cell is for: a contract, a limit that holds, a
/// lifecycle that is proven, and tests that travel with the code.
const STARTER_APP: &str = r#"// A counter that cannot go negative, behind a session that must be opened
// before it is used and cannot be used once closed.
//
//   soma check  app.cell      static gates
//   soma verify app.cell      proves the `session` state machine
//   soma test   app.cell      runs CounterTests
//   soma run    app.cell add 5
//   soma serve  app.cell      GET /  ·  POST /counter/5  (the routes `request` declares)

cell Counter {
    face {
        signal open_session(id: String) -> String
        signal close_session(id: String) -> String
        signal add(n: Int) -> Int
        signal total() -> Int
        signal request(method: String, path: String, body: String) -> Map
    }

    memory {
        counts: Map<String, Int> [persistent]
        invariant counts >= 0 && counts <= 1000000     // both halves PROVEN by verify: the two `require`s in add() narrow the write
    }

    state session {
        initial: idle
        idle -> open
        open -> closed                                  // closed is terminal
    }

    on total() { return counts.get("n") ?? 0 }

    on add(n: Int) {
        require n >= 0 else NegativeAmount              // refused before anything is written
        let cur = counts.get("n") ?? 0                  // a stored value: verify knows it is in 0..1000000
        require cur + n <= 1000000 else Full "counter would exceed 1000000"
        counts.set("n", cur + n)                        // proven by induction — `soma verify --strict` is green
        return total()
    }

    on open_session(id: String) {
        transition(id, "open")
        return get_status(id)
    }

    on close_session(id: String) {
        transition(id, "closed")
        return get_status(id)
    }

    on request(method: String, path: String, body: String) {
        match map("method", method, "path", path) {
            {method: "GET", path: "/"} -> map("total", total())
            {method: "POST", path: "/counter/" + n} -> {
                let r = try { add(to_int(n)) }                     // a refusal becomes a status code, not a 500
                if r.error != () { return response(400, map("error", r.kind)) }
                map("total", r.value)
            }
            _ -> response(404, map("error", "not found"))
        }
    }
}

cell test CounterTests {
    rules {
        assert add(5) == 5
        assert_fails add(0 - 100) matching "NegativeAmount"   // refused…
        assert total() == 5                                   // …and the slot is unchanged
        assert request("POST", "/counter/-1", "")._status == 400
        assert request("POST", "/counter/2", "").total == 7
        assert open_session("s1") == "open"
        assert close_session("s1") == "closed"
        assert_fails open_session("s1")      // closed is terminal: no way back
    }
}
"#;
