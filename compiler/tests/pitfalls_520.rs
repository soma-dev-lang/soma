//! Three pitfalls met on a trading automaton written in Soma 5.1.0, each
//! silent: a local named like a slot of ANOTHER cell lost its writes;
//! `soma law --law` left in its cache what a later run read as "not run";
//! a test file in tests/ could not `use` the program.

use std::process::{Command, Stdio};

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("soma_pit520_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("tests")).unwrap();
    std::fs::create_dir_all(d.join("lois")).unwrap();
    d
}

fn soma(d: &std::path::Path, args: &[&str]) -> (String, i32) {
    let o = Command::new(env!("CARGO_BIN_EXE_soma")).args(args).current_dir(d).env("NO_COLOR", "1").env_remove("SOMA_ROLE").stdin(Stdio::null()).output().unwrap();
    (format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), o.status.code().unwrap_or(-1))
}

#[test]
fn a_local_named_like_a_slot_of_another_cell_keeps_its_writes() {
    let d = dir("local");
    std::fs::write(d.join("app.cell"), "cell Cote {\n    memory { sorties: Map<String, Int> [persistent] }\n    on noter(k: String) {\n        sorties.set(k, 1)\n        return 1\n    }\n}\ncell Simulateur {\n    on jouer() {\n        let sorties = list()\n        sorties.push(1)\n        sorties.push(2)\n        return len(sorties)\n    }\n}\n").unwrap();
    let (out, code) = soma(&d, &["run", "--fresh", "app.cell", "jouer"]);
    assert!(code == 0 && out.trim_end().ends_with('2'), "{out}");
    // the slot of Cote is untouched, and still a slot for Cote
    let (out, _) = soma(&d, &["run", "app.cell", "noter", "x"]);
    assert!(out.trim_end().ends_with('1'), "{out}");
}

#[test]
fn a_test_in_tests_uses_the_program_by_its_name() {
    let d = dir("tests_dir");
    std::fs::write(d.join("soma.toml"), "[package]\nname = \"p\"\nentry = \"app.cell\"\n").unwrap();
    std::fs::write(d.join("app.cell"), "cell A {\n    on f() { return 1 }\n}\n").unwrap();
    std::fs::write(d.join("tests/t.cell"), "use app\ncell test T {\n    rules { assert A.f() == 1 }\n}\n").unwrap();
    let (out, code) = soma(&d, &["test", "tests/t.cell"]);
    assert!(code == 0 && out.contains("1 passed, 0 failed"), "{out}");
    let (out, code) = soma(&d.join("tests"), &["test", "t.cell"]);
    assert!(code == 0 && out.contains("1 passed, 0 failed"), "{out}");
}

#[test]
fn soma_law_on_one_law_does_not_leave_the_others_not_run() {
    let d = dir("cache");
    std::fs::write(d.join("soma.toml"), "[package]\nname = \"p\"\n\n[law]\nfiles = [\"lois/a.law\", \"lois/b.law\"]\n").unwrap();
    std::fs::write(d.join("lois/a.law"), "law A\n\nterm Ta \"a\"\n\nrule \"A-1\" \"a sentence\"\n    about Ta\n").unwrap();
    std::fs::write(d.join("lois/b.law"), "law B\n\nterm Tb \"b\"\n\nrule \"B-1\" \"a sentence\"\n    about Tb\n").unwrap();
    std::fs::write(d.join("app.cell"), "cell C {\n    face {\n        signal f() -> Int\n            realizes Ta\n        signal g() -> Int\n            realizes Tb\n    }\n    on f() {\n        under \"A-1\"\n        return 1\n    }\n    on g() {\n        under \"B-1\"\n        return 2\n    }\n}\ncell test TA under \"A-1\" {\n    rules { assert C.f() == 1 }\n}\ncell test TB under \"B-1\" {\n    rules { assert C.g() == 2 }\n}\n").unwrap();
    soma(&d, &["law", "app.cell", "--lock"]);
    let (out, _) = soma(&d, &["law", "app.cell", "--law", "lois/a.law"]);
    assert!(out.contains("TA (passes)"), "{out}");
    let (out, _) = soma(&d, &["law", "app.cell"]);
    assert!(out.contains("TA (passes)") && out.contains("TB (passes)") && !out.contains("not run"), "{out}");
}
