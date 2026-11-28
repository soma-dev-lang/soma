//! The ticket desk (examples/ticket_desk): the reference application of the
//! native and web specification, on the reference engine. Cases C02 to C06
//! of its conformance matrix.

use std::path::PathBuf;
use std::process::Command;

fn desk() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("examples/ticket_desk")
}

/// A copy of the desk: a run leaves nothing in the repository.
fn copy(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("soma_desk_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    for sub in ["lois", "lib", "recipe"] { std::fs::create_dir_all(d.join(sub)).unwrap(); }
    for f in ["soma.toml", "law.lock", "app.cell", "lois/desk.law", "lib/desk.cell", "recipe/c03_forbidden_effect.cell"] {
        std::fs::copy(desk().join(f), d.join(f)).unwrap();
    }
    d
}

fn soma(d: &std::path::Path, args: &[&str]) -> (String, i32) {
    let o = Command::new(env!("CARGO_BIN_EXE_soma")).args(args).current_dir(d).output().expect("failed to run soma");
    (format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), o.status.code().unwrap_or(-1))
}

#[test]
fn the_desk_checks_verifies_and_keeps_its_law() {
    let d = copy("law");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert_eq!(code, 0, "{out}");
    // every signal says who calls it, the derived slot says what it is held from
    let last = out.lines().last().unwrap();
    assert!(last.contains("0 signals neither entry nor internal") && last.contains("0 second paths") && last.contains("0 held states that can go stale"), "{last}");
    let (out, code) = soma(&d, &["verify", "app.cell", "--summary"]);
    assert_eq!(code, 0, "{out}");
    // C02, C04, C06 — and the rules of the law, each with a test that shows a case it refuses
    let (out, code) = soma(&d, &["test", "app.cell"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("21 passed, 0 failed"), "{out}");
    let (out, code) = soma(&d, &["law", "app.cell"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("5 rule(s): 1 monitored, 0 proved, 4 checked, 0 handled, 0 incomplete, 0 unserved; 0 without a test"), "{out}");
}

#[test]
fn c03_a_body_that_writes_outside_its_frame_is_refused_before_anything_runs() {
    let d = copy("c03");
    let (out, code) = soma(&d, &["check", "recipe/c03_forbidden_effect.cell"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("`Desk.available` writes `taken`, outside its frame"), "{out}");
}

#[test]
fn c05_the_last_seats_asked_for_at_once_are_given_once() {
    // the recipe is a script: forty clients over HTTP against `soma serve`
    if Command::new("python3").arg("--version").output().is_err() { return; }
    let port = 18500 + (std::process::id() % 400) as u16;
    let o = Command::new("python3").arg(desk().join("recipe/c05_last_seats.py"))
        .args(["--soma", env!("CARGO_BIN_EXE_soma"), "--port", &port.to_string()]).output().expect("python3");
    let out = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(o.status.success(), "{out}");
    assert!(out.contains("20 reserved, 20 refused (SoldOut); the same command from 10 clients: 1 effect; seats left: 0"), "{out}");
}

/// C01 — the rules of computation, measured on both engines: docs/CALCULATION.md
/// is what they answer, and an unnamed divergence between them does not pass.
#[test]
fn c01_the_table_of_computation_is_what_both_engines_answer() {
    if Command::new("python3").arg("--version").output().is_err() { return; }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let o = Command::new("python3").arg(root.join("tools/calc_table.py")).args(["--soma", env!("CARGO_BIN_EXE_soma"), "--check"]).output().expect("python3");
    let out = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(o.status.success(), "{out}");
    assert!(out.contains("evaluated by both engines"), "{out}");
}

/// C07 — a strict native build stops on a route that reaches a handler it
/// cannot compile, and says which, by which path of calls, and why.
#[test]
fn c07_the_native_report_names_the_route_the_path_and_the_construct() {
    let desk = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("examples/ticket_desk");
    let o = Command::new(env!("CARGO_BIN_EXE_soma")).current_dir(&desk).args(["check", "app.cell", "--target", "native"]).env("NO_COLOR", "1").output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    assert_eq!(o.status.code(), Some(1), "{out}");
    assert!(out.contains("Desk.reserve_pair → Desk.reserve → Desk.recount: calls 'keys', which the native vocabulary does not have"), "{out}");
    assert!(out.contains("0 of 4 routes can be served natively today"), "{out}");
    let o = Command::new(env!("CARGO_BIN_EXE_soma")).current_dir(&desk).args(["check", "app.cell", "--target", "native", "--json"]).output().unwrap();
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["schema"], "soma.native.report/1");
    assert_eq!(v["report"][0]["compiles"], false);
    // a program whose route stays inside the native vocabulary passes
    let d = std::env::temp_dir().join(format!("soma_c07_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("a.cell"), "cell A {\n    on double(n: Int) { return half(n) * 4 }\n    on half(n: Int) { return idiv(n, 2) }\n}\n").unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_soma")).current_dir(&d).args(["check", "a.cell", "--target", "native"]).output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    assert_eq!(o.status.code(), Some(0), "{out}");
    assert!(out.contains("1 of 1 route can be served natively today"), "{out}");
    std::fs::remove_dir_all(&d).ok();
}
