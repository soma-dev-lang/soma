//! What the agents of the field project (a billing base: 56 signals filled
//! by six agents at once) met in the tools.

use std::process::{Command, Stdio};

fn shop(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("soma_fieldb_{}_{name}", std::process::id()));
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

fn append(p: &std::path::Path, file: &str, text: &str) {
    let mut s = std::fs::read_to_string(p.join(file)).unwrap_or_default();
    s.push_str(text);
    std::fs::write(p.join(file), s).unwrap();
}

#[test]
fn a_test_reads_a_state_of_the_law_by_its_name() {
    let p = shop("state");
    // the state is read where the skeleton says it lives (`maps`): no formula copied into the test
    append(&p, "app.cell", "\ncell test StateRead under \"PAY-03\" {\n    rules {\n        assert Shop.capture(\"o9\", 500) == 500\n        assert captured(\"o9\") == 500\n        assert refunded(\"o9\") == 0\n        assert closed(\"o9\") == false\n        assert Desk.close(\"o9\") == \"closed\"\n        assert closed(\"o9\")\n    }\n}\n");
    let (out, code) = soma(&p, &["check", "app.cell"]);
    assert_eq!(code, 0, "{out}");
    let (out, code) = soma(&p, &["test", "app.cell"]);
    assert!(code == 0 && out.contains("0 failed"), "{out}");
    // a name that is no state and no signal is still refused
    append(&p, "app.cell", "\ncell test Unknown {\n    rules { assert capturd(\"o9\") == 500 }\n}\n");
    let (out, code) = soma(&p, &["check", "app.cell"]);
    assert!(code != 0 && out.contains("E0032"), "{out}");
}

#[test]
fn next_sees_a_red_test_in_a_file_of_tests_beside_the_program() {
    let p = shop("beside");
    let (out, _) = soma(&p, &["next", "app.cell"]);
    assert!(out.starts_with("complete"), "{out}");
    std::fs::create_dir_all(p.join("tests")).unwrap();
    std::fs::write(p.join("tests/more.cell"), "use app\ncell test NoRule {\n    rules { assert Shop.capture(\"z1\", 5) == 6 }\n}\n").unwrap();
    let (out, _) = soma(&p, &["next", "app.cell"]);
    assert!(out.starts_with("test  NoRule") && out.contains("(in tests/more.cell)") && out.contains("soma test tests/more.cell"), "{out}");
}

#[test]
fn a_file_of_tests_that_does_not_name_the_program_is_told_so() {
    let p = shop("nouse");
    std::fs::create_dir_all(p.join("tests")).unwrap();
    std::fs::write(p.join("tests/more.cell"), "cell test NoUse {\n    rules { assert Shop.capture(\"z1\", 5) == 5 }\n}\n").unwrap();
    let (out, code) = soma(&p, &["test", "tests/more.cell"]);
    assert!(code != 0 && out.contains("undefined variable 'Shop'") && out.contains("`use app`"), "{out}");
}

#[test]
fn a_guard_that_lets_an_unknown_entity_through_is_a_question_for_the_owner() {
    let p = shop("default");
    // "nothing is refunded beyond what was taken": on an order never seen, captured is 0 — and a negative n passes
    let law = std::fs::read_to_string(p.join("lois/payments.law")).unwrap();
    std::fs::write(p.join("lois/payments.law"), law.replace("requires RefundOf(o, n): not closed(o)", "requires RefundOf(o, n): refunded(o) + n <= captured(o)")).unwrap();
    let (out, _) = soma(&p, &["law", "app.cell", "--questions"]);
    assert!(out.contains("default-read:PAY-01") && out.contains("lets an unknown `o` through"), "{out}");
    // another rule on the same act that asks a state of the entity: the question is not asked
    let law = std::fs::read_to_string(p.join("lois/payments.law")).unwrap();
    std::fs::write(p.join("lois/payments.law"), law.replace("refunded(o) + n <= captured(o)", "paid(o) and refunded(o) + n <= captured(o)")
        .replace("state captured(Order): Int", "state paid(Order): Bool \"The order was paid.\"\nstate captured(Order): Int")).unwrap();
    let (out, _) = soma(&p, &["law", "app.cell", "--questions"]);
    assert!(!out.contains("default-read:PAY-01"), "{out}");
}
