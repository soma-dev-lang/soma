//! RFC 0011 — a formal reading of the law holds a sum: `+` and `-` between
//! Int states, Int parameters and numbers, on either side of a comparison.
//! Conservation ("what was taken is what was given back plus what is
//! left") is then read in the law, not hidden in a `maps`.

use std::process::{Command, Stdio};

fn shop(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("soma_lawsum_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let (out, code) = soma(&d, &["init", "--law", "shop"]);
    assert_eq!(code, 0, "{out}");
    d.join("shop")
}

fn soma(d: &std::path::Path, args: &[&str]) -> (String, i32) {
    let o = Command::new(env!("CARGO_BIN_EXE_soma")).args(args).current_dir(d).env("NO_COLOR", "1").env_remove("SOMA_ROLE").stdin(Stdio::null()).output().unwrap();
    (format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), o.status.code().unwrap_or(-1))
}

fn rewrite(p: &std::path::Path, file: &str, from: &str, to: &str) {
    let s = std::fs::read_to_string(p.join(file)).unwrap();
    assert!(s.contains(from), "{file} has no `{from}`");
    std::fs::write(p.join(file), s.replace(from, to)).unwrap();
}

#[test]
fn a_guard_and_an_invariant_hold_a_sum() {
    let p = shop("sum");
    // the guard: the refund asked, added to what was given back, stays within what was taken
    rewrite(&p, "lois/payments.law", "requires RefundOf(o, n): not closed(o)", "requires RefundOf(o, n): not closed(o) and refunded(o) + n <= captured(o)");
    // the invariant, as a difference
    rewrite(&p, "lois/payments.law", "always   o: refunded(o) <= captured(o)", "always   o: captured(o) - refunded(o) >= 0");
    // the body no longer keeps the amount itself: the derived guard does
    rewrite(&p, "lib/shop.cell", "        require n <= refundable(o) else TooMuch \"order {o}: {n} is more than what is left to refund\"\n", "");
    rewrite(&p, "app.cell", "assert_fails Shop.refund(\"o3\", 400, \"again\") matching \"TooMuch\"", "assert_fails Shop.refund(\"o3\", 400, \"again\") matching \"PAY-01\"\n        assert Shop.refund(\"o3\", 300, \"all\") == 500");
    let (out, code) = soma(&p, &["law", "app.cell", "--lock"]);
    assert_eq!(code, 0, "{out}");
    let (out, code) = soma(&p, &["check", "app.cell"]);
    assert_eq!(code, 0, "{out}");
    let (out, code) = soma(&p, &["test", "app.cell"]);
    assert!(code == 0 && out.contains("0 failed"), "{out}");
    // the brief of the signal shows the guard with its sum, in the names of the signal
    let (out, _) = soma(&p, &["skeleton", "app.cell", "Shop.refund"]);
    assert!(out.contains("refunded(o) + n <= captured(o)"), "{out}");
}

#[test]
fn a_broken_sum_is_found_by_the_search() {
    let p = shop("attack");
    rewrite(&p, "lois/payments.law", "always   o: refunded(o) <= captured(o)", "always   o: captured(o) - refunded(o) >= 0");
    // a body that no longer keeps the invariant
    rewrite(&p, "lib/shop.cell", "        require n <= refundable(o) else TooMuch \"order {o}: {n} is more than what is left to refund\"\n", "");
    soma(&p, &["law", "app.cell", "--lock"]);
    let (out, code) = soma(&p, &["attack", "app.cell", "PAY-03"]);
    assert!(code == 1 && out.contains("refuted"), "{out}");
}

#[test]
fn a_product_is_still_not_of_the_law_and_a_sum_alone_is_no_condition() {
    let p = shop("product");
    rewrite(&p, "lois/payments.law", "always   o: refunded(o) <= captured(o)", "always   o: refunded(o) * 2 <= captured(o)");
    let (out, code) = soma(&p, &["check", "app.cell"]);
    assert!(code != 0 && out.contains("E0132") && out.contains("`+` and `-`"), "{out}");
    rewrite(&p, "lois/payments.law", "refunded(o) * 2 <= captured(o)", "refunded(o) + captured(o)");
    let (out, code) = soma(&p, &["check", "app.cell"]);
    assert!(code != 0 && out.contains("a sum alone is not a condition"), "{out}");
}

#[test]
fn a_sum_is_between_int_values() {
    let p = shop("typed");
    rewrite(&p, "lois/payments.law", "always   o: refunded(o) <= captured(o)", "always   o: refunded(o) + closed(o) <= captured(o)");
    let (out, code) = soma(&p, &["check", "app.cell"]);
    assert!(code != 0 && out.contains("`closed` is a Bool state"), "{out}");
}

#[test]
fn verify_says_when_a_property_names_states_of_two_machines() {
    let d = std::env::temp_dir().join(format!("soma_lawsum_{}_straddle", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("app.cell"), "cell A {\n    state inv {\n        initial: draft\n        draft -> valid\n        draft -> void\n        valid -> void\n    }\n    on go(k: String) { transition(k, \"valid\") return 1 }\n}\ncell B {\n    state pay {\n        initial: init\n        init -> ok\n    }\n    on go(k: String) { transition(k, \"ok\") return 1 }\n}\n").unwrap();
    std::fs::write(d.join("soma.toml"), "[package]\nname = \"vd\"\nentry = \"app.cell\"\n\n[verify.after.void]\nnever = [\"ok\"]\n[verify.after.valid]\nnever = [\"draft\"]\n").unwrap();
    let (out, _) = soma(&d, &["verify", "app.cell"]);
    assert!(out.contains("1 property of soma.toml names states of two machines (after('void', never 'ok'))"), "{out}");
    assert!(!out.contains("✓ after('void', never 'ok')"), "{out}");
    // a property of one machine is still proven
    assert!(out.contains("✓ after('valid', never 'draft')"), "{out}");
}
