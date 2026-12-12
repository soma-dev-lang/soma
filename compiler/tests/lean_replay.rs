//! Run the kernel tests explicitly with `cargo test --release --test lean_replay -- --include-ignored`.
//! Normal Rust development needs no Lean installation. CI runs both groups.
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

const ORDER: &str = r#"
cell Order {
    state flow {
        initial: draft
        draft -> approved { guard { amount > 0 } }
        approved -> paid
        approved -> aborted
        * -> aborted except [paid]
    }
    on approve_order(id: String, amount: Int) { transition(id, "draft", "approved") }
    on settle(id: String) { transition(id, "approved", "paid") }
    on abort(id: String) { transition(id, "aborted") }
}
"#;
const MANIFEST: &str = r#"
[package]
name = "replay"
[verify]
always = ["draft", "approved", "paid", "aborted"]
eventually = ["paid", "aborted"]
[verify.before.paid]
requires = ["approved"]
requires_all = ["draft"]
[verify.after.approved]
never = ["draft", "approved"]
eventually = ["paid", "aborted"]
[verify.after.draft]
never = ["draft"]
"#;

struct Project(PathBuf);
impl Project {
    fn new(source: &str, manifest: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("soma-lean-{}-{id}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("app.cell"), source).unwrap();
        fs::write(dir.join("soma.toml"), manifest).unwrap();
        Self(dir)
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_soma"))
            .env_remove("SOMA_ROLE")
            .arg("run")
            .arg(self.0.join("app.cell"))
            .arg("--ephemeral")
            .args(args)
            .output()
            .unwrap()
    }

    fn check_guard(&self, args: &[&str], accepted: bool) {
        let run = self.run(args);
        assert_eq!(run.status.success(), accepted, "{run:?}");
        if !accepted {
            assert!(
                String::from_utf8_lossy(&run.stderr).contains("guard failed"),
                "{run:?}"
            );
        }
    }

    fn verify(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_soma"));
        c.env_remove("SOMA_ROLE")
            .arg("verify")
            .arg(self.0.join("app.cell"))
            .arg("--json");
        c
    }

    fn export(&self, name: &str) -> Command {
        let mut c = self.verify();
        c.arg(format!("--lean={}", self.0.join(name).display()));
        c
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn report(mut cmd: Command, ok: bool) -> serde_json::Value {
    let output = cmd.output().unwrap();
    assert_eq!(output.status.success(), ok, "{output:?}");
    let doc: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(doc["ok"], ok, "{doc}");
    doc
}

#[test]
fn explicit_lean_is_required_and_default_verification_stays_independent() {
    let p = Project::new(ORDER, MANIFEST);
    let mut normal = p.verify();
    let mut proof = p.export("missing.lean");
    for c in [&mut normal, &mut proof] {
        c.env("SOMA_LEAN", p.0.join("missing-tool"));
    }
    assert!(report(normal, true).get("lean").is_none());
    let doc = report(proof, false);
    assert_eq!(doc["lean"]["status"], "failed");
    assert_eq!(doc["errors"][0]["kind"], "lean");
    assert!(doc["lean"]["error"]
        .as_str()
        .unwrap()
        .contains("cannot start"));
    assert!(!p.0.join("missing.lean").exists());
}

#[test]
fn failures_and_empty_programs_never_produce_a_proof() {
    let broken = Project::new("cell Broken {", MANIFEST);
    assert!(report(broken.verify(), false).get("lean").is_none());
    let doc = report(broken.export("broken.lean"), false);
    assert_eq!(doc["lean"]["status"], "skipped");
    assert!(doc["lean"]["artifact"].is_null());
    assert!(!doc["errors"].as_array().unwrap().is_empty());
    assert!(!broken.0.join("broken.lean").exists());

    let typo = Project::new(&ORDER.replace("on approve_order(", "on approve("), MANIFEST);
    let doc = report(typo.export("typo.lean"), false);
    assert_eq!(doc["lean"]["status"], "skipped");
    assert!(!typo.0.join("typo.lean").exists());

    let bad = Project::new(
        ORDER,
        &MANIFEST.replace("requires = [\"approved\"]", "requires = [\"aborted\"]"),
    );
    let doc = report(bad.export("bad.lean"), false);
    assert_eq!(doc["lean"]["status"], "skipped");
    assert!(!bad.0.join("bad.lean").exists());

    let empty = Project::new(
        "cell NoMachine { on run() { return 0 } }",
        "[package]\nname = \"empty\"",
    );
    let doc = report(empty.export("empty.lean"), false);
    assert!(doc["lean"]["error"]
        .as_str()
        .unwrap()
        .contains("no top-level"));
    assert!(!empty.0.join("empty.lean").exists());
}

#[test]
fn missing_targets_and_strict_warnings_cannot_be_bypassed() {
    let unrelated = Project::new(
        ORDER,
        &MANIFEST.replace("[verify]", "[verify]\ncells = [\"DeliveryService\"]"),
    );
    let doc = report(unrelated.export("other.lean"), false);
    assert!(doc["lean"]["error"]
        .as_str()
        .unwrap()
        .contains("no targeted machine"));
    assert!(!unrelated.0.join("other.lean").exists());

    let p = Project::new(TREASURY, POLICY);
    let mut cmd = p.export("strict.lean");
    cmd.arg("--strict")
        .env("SOMA_LEAN", p.0.join("missing-tool"));
    let doc = report(cmd, false);
    assert_eq!(doc["lean"]["status"], "skipped");
    assert!(!p.0.join("strict.lean").exists());
}

fn replay(p: &Project, source: &str) -> Output {
    let path = p.0.join("Replay.lean");
    fs::write(&path, source).unwrap();
    let exe = std::env::var_os("SOMA_LEAN").unwrap_or_else(|| "lean".into());
    Command::new(exe)
        .arg("-DwarningAsError=true")
        .arg(path)
        .output()
        .unwrap()
}

fn check_proof(p: &Project, source: &str) {
    let output = replay(p, source);
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{out}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !out.contains("sorryAx") && !out.contains("ofReduceBool"),
        "{out}"
    );
}

#[test]
#[ignore = "requires Lean 4"]
fn kernel_checks_the_actual_graph_and_rejects_bad_witnesses() {
    let p = Project::new(ORDER, MANIFEST);
    let doc = report(p.export("Order.lean"), true);
    assert_eq!(doc["lean"]["status"], "checked");
    assert_eq!(doc["lean"]["machines"], 1);
    assert_eq!(doc["lean"]["transition_declarations"], 4);
    assert_eq!(doc["lean"]["properties"].as_array().unwrap().len(), 8);

    let source = fs::read_to_string(p.0.join("Order.lean")).unwrap();
    let graph = "[[], [0, 3], [0, 1], []]";
    assert!(source.contains(&format!("def graph : Graph := {graph}")));
    assert!(source.contains("def declarations : List Rule := [⟨some 2, 1, []⟩, ⟨some 1, 3, []⟩, ⟨some 1, 0, []⟩, ⟨none, 0, [3]⟩]"));
    assert!(source.contains(
        "def dispatch : Dispatch := [[], [(3, 1), (0, 2), (0, 3)], [(1, 0), (0, 3)], []]"
    ));
    assert!(source.contains("Reach graph 2 s ↔ s < graph.length"));
    assert!(source.contains("¬ Path graph 2 [1] 3"));
    assert!(source.contains("¬ Execution dispatch 2 [1] 3"));
    assert!(source.contains("Eventually graph 2 [3, 0]"));
    assert!(source.contains("Progressing dispatch r → r 0 = 2 → ∃ i, r i ∈ ([3, 0] : List Nat)"));
    assert!(source.contains("Reach graph 1 s → 1 ∉ next graph s"));
    assert_eq!(source.matches("theorem runtimeProperty").count(), 8);
    assert_eq!(source.matches("theorem committedProperty").count(), 6);
    for forbidden in ["sorry", "admit", "native_decide", "axiom ", ": True :="] {
        assert!(!source.contains(forbidden));
    }
    let audit = replay(
        &p,
        &format!(
            r#"{source}
#print axioms Machine1.reachable
#print axioms Machine1.runtimePaths
#print axioms Machine1.runtimeProperty1
#print axioms Soma.step_sound
#print axioms Soma.progress_sound
#print axioms Soma.inevitable
open Machine1
-- The first call cannot return to draft, even with a later call in the batch.
example (batches : List Batch) (id : Key) (first second : Call)
    (seen : machine.history batches id = [second, first]) : first.target ≠ 2 :=
  committedProperty4 (later := [second]) (h := []) seen rfl
example : accepts dispatch 1 0 none (· == 3) = false := by decide +kernel
example : accepts dispatch 1 0 (some 1) (· == 2) = true := by decide +kernel
example : accepts dispatch 1 0 (some 2) (fun _ => true) = false := by decide +kernel
example : accepts dispatch 4 0 none (fun _ => true) = false := by decide +kernel
example : accepts dispatch 2 1 none (fun _ => false) = false := by decide +kernel
-- A trace stuck at draft cannot justify progress. A terminal may repeat.
example : ¬ Progressing dispatch (fun _ => 2) := by
  intro blocked
  rcases blocked 0 with ⟨expected, allow, ok⟩ | ⟨empty, _⟩
  · simp [accepts, selectEdge, row, dispatch] at ok
  · simp [row, dispatch] at empty
example : Progressing dispatch (fun _ => 3) := by
  intro i
  exact .inr ⟨rfl, rfl⟩
"#
        ),
    );
    assert!(audit.status.success(), "{audit:?}");
    let out = String::from_utf8_lossy(&audit.stdout);
    assert!(
        !out.contains("sorryAx") && !out.contains("ofReduceBool"),
        "{out}"
    );

    for (original, bad, expected) in [
        // Preserve the graph and every temporal witness. Change the
        // winning declaration, omit a duplicate or drop a wildcard exception.
        ("(0, 2), (0, 3)", "(0, 3), (0, 2)", "aligned"),
        ("(0, 2), (0, 3)", "(0, 2)", "aligned"),
        ("⟨none, 0, [3]⟩", "⟨none, 0, []⟩", "aligned"),
        // Recreate the stale "*" source accidentally matching the wildcard.
        (
            "literalStar : Row := []",
            "literalStar : Row := [(0, 3)]",
            "literalStar",
        ),
        // Remove a legal move without changing any temporal verdict.
        (graph, "[[], [0, 3], [1], []]", "aligned"),
        // Bypass approval, loop before the goal, terminate before the goal,
        // lose a reachable row, or invent an edge outside the graph.
        (graph, "[[], [0, 3], [0, 1, 3], []]", "closed"),
        (graph, "[[], [0, 1, 3], [0, 1], []]", "ranked"),
        (graph, "[[], [], [0, 1], []]", "ranked"),
        (graph, "[[], [3], [1], []]", "discovered"),
        (graph, "[[], [0, 3], [0, 1], [4]]", "closed"),
    ] {
        assert_eq!(source.matches(original).count(), 1);
        let output = replay(&p, &source.replace(original, bad));
        let diagnostic = String::from_utf8_lossy(&output.stdout);
        assert!(!output.status.success(), "accepted {bad}");
        assert!(
            diagnostic.contains(expected) && diagnostic.contains("is false"),
            "{diagnostic}"
        );
    }
    // Never truncate an existing proof. A second export is reproducible.
    fs::write(p.0.join("keep.lean"), "existing").unwrap();
    report(p.export("keep.lean"), false);
    assert_eq!(
        fs::read_to_string(p.0.join("keep.lean")).unwrap(),
        "existing"
    );
    report(p.export("again.lean"), true);
    assert_eq!(fs::read_to_string(p.0.join("again.lean")).unwrap(), source);
}

#[test]
#[ignore = "requires Lean 4"]
fn replays_multiple_machines_and_a_long_chain() {
    let mut app = String::from("cell TestChain { state chain { initial: s0\n");
    for i in 0..60 {
        app.push_str(&format!("s{i} -> s{}\n", i + 1));
    }
    app.push_str("} on run() { return 0 } }\n");
    app.push_str(ORDER);
    let p = Project::new(
        &app,
        "[package]\nname = \"chain\"\n[verify]\ncells = [\"TestChain\"]\neventually = [\"s60\"]",
    );
    let mut cmd = p.verify();
    cmd.arg("--lean");
    let doc = report(cmd, true);
    assert_eq!(doc["lean"]["machines"], 2);
    assert_eq!(doc["lean"]["properties"].as_array().unwrap().len(), 1);
    assert!(doc["lean"]["artifact"].is_null());
}

const TREASURY: &str = include_str!("../../treasury/app.cell");
const POLICY: &str = include_str!("../../treasury/soma.toml");

#[test]
fn conditional_proofs_need_an_integer_witness_and_a_modeled_exclusion() {
    // The Rust interval analysis also covers fractional amounts.
    let p = Project::new(
        TREASURY,
        &POLICY.replace("amount > 500", "amount > 500 && amount < 501"),
    );
    let doc = report(p.export("empty.lean"), false);
    assert!(
        doc["lean"]["error"]
            .as_str()
            .unwrap()
            .contains("no integer witness"),
        "{doc}"
    );
    let p = Project::new(
        &TREASURY.replace(
            "guard { amount <= 500 }",
            "guard { amount <= 500 && amount / 2 > 0 }",
        ),
        POLICY,
    );
    let doc = report(p.export("external.lean"), false);
    assert_eq!(
        doc["lean"]["guards"]["external"].as_array().unwrap().len(),
        1
    );
    assert!(
        doc["lean"]["error"]
            .as_str()
            .unwrap()
            .contains("external guards"),
        "{doc}"
    );
    assert!(!p.0.join("external.lean").exists());

    // An integer premise cannot hold on the string metadata of a move.
    for name in ["_id", "_from", "_to"] {
        let p = Project::new(
            TREASURY,
            &POLICY.replace("amount > 500", &format!("amount > 500 && {name} > 0")),
        );
        let doc = report(p.export("reserved.lean"), false);
        assert!(
            doc["lean"]["error"]
                .as_str()
                .unwrap()
                .contains(&format!("{name} is a string")),
            "{doc}"
        );
        assert!(!p.0.join("reserved.lean").exists());
    }
}

#[test]
#[ignore = "requires Lean 4"]
fn conditional_claims_keep_their_own_guards_and_requirements() {
    let app = TREASURY.replace(
        "proposed -> authorized { guard { amount <= 500 } }",
        "proposed -> authorized { guard { amount <= 500 } }\n\
         pending_signoff -> authorized { guard { 250 >= amount } }",
    );
    let manifest = POLICY.replace(
        r#"requires = ["signed_off"]"#,
        r#"requires_all = ["signed_off", "authorized"]"#,
    ) + r#"
[verify.before.signed_off]
requires = ["pending_signoff"]
assuming = "amount <= 100 && 0 <= amount"
"#;
    let p = Project::new(&app, &manifest);
    let doc = report(p.export("Several.lean"), true);
    assert_eq!(doc["lean"]["properties"].as_array().unwrap().len(), 3);
    let proof = fs::read_to_string(p.0.join("Several.lean")).unwrap();
    assert!(proof.contains("Impossible guards assumption1 [0, 1]"));
    assert!(proof.contains("Impossible guards assumption2 []"));
    for suffix in ["1_1", "1_2", "2_1"] {
        assert!(proof.contains(&format!("theorem committedConditional{suffix} ")));
        assert!(proof.contains(&format!("theorem bypass{suffix} ")));
    }
}

#[test]
#[ignore = "requires Lean 4"]
fn treasury_checks_the_interpreter_boundary_and_proves_conditional_precedence() {
    let p = Project::new(TREASURY, POLICY);
    let doc = report(p.export("Treasury.lean"), true);
    assert_eq!(doc["lean"]["guards"]["modeled"], 1);
    assert_eq!(doc["lean"]["properties"].as_array().unwrap().len(), 1);
    let source = fs::read_to_string(p.0.join("Treasury.lean")).unwrap();
    assert!(source.contains("¬ GuardedTrace dispatch guards scope assumption1 [0] 3 [5] 1"));
    let mut audit = format!("{source}\nopen Machine1\n#print axioms conditional1_1\n");
    for amount in [0, 499, 500, 501, 999] {
        let accepted = amount <= 500;
        p.check_guard(&["authorize", "test", &amount.to_string()], accepted);
        audit.push_str(&format!(
            "example : accepts dispatch 3 0 none (allow guards (scope 3 0 {{id := utf8 \"test\", locals := fun name => if name == utf8 \"amount\" then some (.num {amount}) else none}}) (fun _ => true)) = {accepted} := by decide +kernel\n"
        ));
    }
    audit.push_str(
        r#"
-- Missing an amount cannot establish the premise on direct authorization.
example : meets dispatch 3 0 (scope 3 0 {id := []}) assumption1 [0] = false := by decide +kernel
"#,
    );
    check_proof(&p, &audit);
    // A weakened guard no longer contradicts the original premise.
    let changed = source.replace(
        ".cmp .le (.var [97, 109, 111, 117, 110, 116]) (.lit (.num (500)))",
        ".cmp .le (.var [97, 109, 111, 117, 110, 116]) (.lit (.num (501)))",
    );
    let output = replay(&p, &changed);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("omega"),
        "{output:?}"
    );
}

#[test]
#[ignore = "requires Lean 4"]
fn interleaved_payments_rollback_to_the_status_of_each_id() {
    let calls = r#"
cell Replay {
    on exercise() {
        let over = try { authorize("A", 501) }
        transition("A", "pending_signoff")
        let discarded = try {
            let inner = try {
                sign_off("A")
                authorize("B", 500)
                authorize("A", 501)
                settle("B")
                settle("A")
            }
            if inner.error != () { fail("unexpected", "inner transaction failed") }
            if payment_state("A") != "paid" || payment_state("B") != "paid" {
                fail("unexpected", "the inner writes should be visible")
            }
            fail("cancel", "rollback")
        }
        let first = payment_state("A")
        let fresh = !has_state("B")
        let veto = try { settle("A") }
        sign_off("A")
        authorize("B", 500)
        authorize("A", 501)
        settle("B")
        settle("A")
        return map("over", over.kind, "discarded", discarded.kind,
                   "first", first, "fresh", fresh, "veto", veto.kind,
                   "a", payment_state("A"), "b", payment_state("B"))
    }
}
"#;
    let p = Project::new(TREASURY, POLICY);
    report(p.export("Journal.lean"), true);
    let driver = Project::new(&format!("{TREASURY}\n{calls}"), POLICY);
    let run = driver.run(&["exercise"]);
    assert!(run.status.success(), "{run:?}");
    let result: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(
        result,
        serde_json::json!({
            "over": "guard_failed", "discarded": "cancel",
            "first": "pending_signoff", "fresh": true, "veto": "invalid_transition",
            "a": "paid", "b": "paid"
        })
    );

    let source = fs::read_to_string(p.0.join("Journal.lean")).unwrap();
    // The signed and unsigned routes both enter authorized. Neither
    // declaration alone can characterize every arrival at that state.
    assert!(!source.contains("theorem arrival0 "));
    let example = include_str!("../lean/examples/Treasury.lean.inc");
    check_proof(&p, &format!("{source}\n{example}"));

    // Remembering the new value instead of the previous one breaks rollback.
    let corrupt = source.replace(
        "(key, j.store key) :: j.undo",
        "(key, some target) :: j.undo",
    );
    assert_ne!(source, corrupt);
    let output = replay(&p, &corrupt);
    assert!(!output.status.success(), "{output:?}");
}

#[test]
#[ignore = "requires Lean 4"]
fn guard_scope_uses_the_move_metadata_and_preserves_local_shadowing() {
    let p = Project::new(
        r#"cell Review {
            state flow {
                initial: draft
                draft -> review
                * -> approved { guard {
                    _from == "draft" && _to == "approved" && _id == "réel" && amount == 7
                } }
            }
            on approve_order(id: String, amount: Int, _id: String, _from: String, _to: String, pause: Int) {
                if pause > 0 { transition(id, "review") }
                transition(id, "approved")
            }
        }"#,
        "[package]\nname = \"scope\"",
    );
    assert_eq!(
        report(p.export("Scope.lean"), true)["lean"]["guards"]["modeled"],
        1
    );
    let mut audit = fs::read_to_string(p.0.join("Scope.lean")).unwrap();
    audit.push_str(
        r#"
open Machine1

def caller (id fakeId fakeFrom fakeTo : String) (amount : Int) : GuardFrame :=
  { id := utf8 id
    locals := fun name =>
      if name == utf8 "_id" then some (.text (utf8 fakeId))
      else if name == utf8 "_from" then some (.text (utf8 fakeFrom))
      else if name == utf8 "_to" then some (.text (utf8 fakeTo))
      else if name == utf8 "amount" then some (.num amount)
      else none }

def lookupDraft (frame : GuardFrame) := scope 1 0 frame (utf8 "draft")
example : lookupDraft {id := []} = .text (utf8 "draft") := by rfl
example : lookupDraft {id := [], variants := fun _ => some .error} = .error := by rfl
example : lookupDraft {id := [], slots := fun _ => some (.num 2), variants := fun _ => some .error} = .num 2 := by rfl
example : lookupDraft {id := [], locals := fun _ => some .unit, slots := fun _ => some (.num 2)} = .unit := by rfl
example : scope 1 0 {id := []} (utf8 "unknown") = .error := by rfl
"#,
    );
    for (id, amount, fake_id, fake_from, fake_to, pause, accepted) in [
        ("réel", 7, "decoy", "ignored", "ignored", false, true),
        ("other", 7, "réel", "draft", "approved", false, false),
        ("réel", 7, "réel", "draft", "approved", true, false),
        ("réel", 8, "réel", "draft", "approved", false, false),
    ] {
        p.check_guard(
            &[
                "approve_order",
                id,
                &amount.to_string(),
                fake_id,
                fake_from,
                fake_to,
                if pause { "1" } else { "0" },
            ],
            accepted,
        );
        let from = if pause { 2 } else { 1 };
        audit.push_str(&format!(
            "example : accepts dispatch {from} 0 none (allow guards (scope {from} 0 (caller {id:?} {fake_id:?} {fake_from:?} {fake_to:?} {amount})) (fun _ => true)) = {accepted} := by decide +kernel\n"
        ));
    }
    check_proof(&p, &audit);
}

#[test]
#[ignore = "requires Lean 4"]
fn refund_guard_bounds_the_amount_and_number_of_days() {
    // The corpus manifest targets Payments. Give RefundAgent its own policy
    // and a direct caller so the boundary checks need no model or network.
    let app = include_str!("../../examples/corpus/services/refund_agent.cell");
    let probe = r#"
cell Probe {
    on request(amount: Int, total: Int, days: Int) {
        let order = map("amount", total, "days", days)
        transition("r", "decided")
        transition("r", "paid")
        return get_status("r")
    }
}
"#;
    let policy = include_str!("../lean/examples/refund.toml");
    let p = Project::new(app, policy);
    let driver = Project::new(&format!("{app}\n{probe}"), policy);
    let doc = report(p.export("Refund.lean"), true);
    assert_eq!(doc["lean"]["guards"]["modeled"], 1);
    let mut audit = fs::read_to_string(p.0.join("Refund.lean")).unwrap();
    assert!(audit.contains("theorem arrival1 "));
    audit.push_str(include_str!("../lean/examples/Refund.lean.inc"));
    for (amount, days, accepted) in [(500, 30, true), (501, 30, false), (500, 31, false)] {
        driver.check_guard(
            &["request", &amount.to_string(), "500", &days.to_string()],
            accepted,
        );
        audit.push_str(&format!(
            "example : machine.permitted 0 {{frame := refund {amount} 500 {days}, target := 4}} = {accepted} := by decide +kernel\n"
        ));
    }
    check_proof(&p, &audit);
    // Altering the field in every copy of the encoded guard still has to
    // satisfy the independent inequality theorem.
    let changed = audit.replace("[100, 97, 121, 115]", "[97, 109, 111, 117, 110, 116]");
    assert_ne!(audit, changed);
    let output = replay(&p, &changed);
    assert!(!output.status.success(), "{output:?}");
}

#[test]
#[ignore = "requires Lean 4"]
fn shipments_retain_the_guard_of_the_earlier_hold() {
    let app = include_str!("../../examples/corpus/services/warehouse_reservations.cell");
    let policy = include_str!("../lean/examples/warehouse.toml");
    let p = Project::new(app, policy);
    let doc = report(p.export("Warehouse.lean"), true);
    assert_eq!(doc["lean"]["properties"].as_array().unwrap().len(), 3);
    let source = fs::read_to_string(p.0.join("Warehouse.lean")).unwrap();
    let example = include_str!("../lean/examples/Warehouse.lean.inc");
    check_proof(&p, &format!("{source}\n{example}"));

    let probe = r#"
cell Probe {
    on exercise(qty: Int, supervisor: String) {
        receive("bolt", 500)
        reserve("w", "bolt", qty)
        let r = hold("w", supervisor)
        if r.state == "held" {
            pick("w")
            ship("w")
        }
        return map("state", reservation("w").state, "stock", on_hand("bolt"))
    }
}
"#;
    let driver = Project::new(&format!("{app}\n{probe}"), policy);
    for (qty, supervisor, state, stock) in [
        ("100", "", "shipped", 400),
        ("101", "", "rejected", 500),
        ("101", "Léa", "shipped", 399),
    ] {
        let run = driver.run(&["exercise", qty, supervisor]);
        assert!(run.status.success(), "{run:?}");
        let result: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
        assert_eq!(result, serde_json::json!({"state": state, "stock": stock}));
    }
}

#[test]
#[ignore = "requires Lean 4"]
fn exact_arithmetic_defaults_and_branch_selection_match_the_interpreter() {
    let p = Project::new(
        r#"cell Order {
    state flow {
        initial: draft
        draft -> done { guard {
            (if divisor == 0 { fallback } else { (amount * factor) % divisor == 0 - 1 })
            && (item.limit ?? 12) >= 10 && item.nested.open
        } }
    }
    on send_order(id: String, amount: Int, factor: Int, divisor: Int, fallback: Bool, limit: Int) {
        let item = map("nested", map("open", true))
        if limit != 0 { item = map("nested", map("open", true), "limit", limit) }
        transition(id, "done")
        return get_status(id)
    }
}
"#,
        "[package]\nname = \"arithmetic\"",
    );
    assert_eq!(
        report(p.export("Arithmetic.lean"), true)["lean"]["guards"]["modeled"],
        1
    );
    let mut audit = fs::read_to_string(p.0.join("Arithmetic.lean")).unwrap();
    audit.push_str(
        r#"
open Machine1
def args (amount factor divisor : Int) (fallback : Bool) (limit : Int) : GuardFrame :=
  let nested : GuardValue := .fields [(utf8 "open", .flag true)]
  let fields := [(utf8 "nested", nested)] ++
    (if limit == 0 then [] else [(utf8 "limit", .num limit)])
  {id := utf8 "t", locals := fun name =>
    [(utf8 "amount", GuardValue.num amount), (utf8 "factor", .num factor),
     (utf8 "divisor", .num divisor), (utf8 "fallback", .flag fallback),
     (utf8 "item", .fields fields)].lookup name}

example : evaluate (fun _ => .unit) (.mul 3 (.lit (.num 2)) (.lit (.num 2))) = .error := by rfl
example : evaluate (fun _ => .unit) (.rem (.lit (.num 7)) (.lit (.num 0))) = .error := by rfl
example : sameValue (.fields [([1], .unit), ([2], .num 3)])
    (.fields [([2], .num 3), ([1], .unit)]) = true := by decide +kernel
"#,
    );
    for (amount, factor, divisor, fallback, limit, accepted) in [
        (-7, 1, 3, false, 0, true),
        (-7, 1, -3, false, 10, true),
        (i64::MIN, 2, 3, false, 0, true),
        (7, 1, 3, false, 11, false),
        (1, 1, 0, true, 0, true),
        (1, 1, 0, false, 12, false),
        (1, 1, 0, true, 9, false),
    ] {
        p.check_guard(
            &[
                "send_order",
                "t",
                &amount.to_string(),
                &factor.to_string(),
                &divisor.to_string(),
                &fallback.to_string(),
                &limit.to_string(),
            ],
            accepted,
        );
        audit.push_str(&format!(
            "example : machine.permitted 1 {{frame := args ({amount}) {factor} ({divisor}) {fallback} {limit}, target := 0}} = {accepted} := by decide +kernel\n"
        ));
    }
    check_proof(&p, &audit);
}
