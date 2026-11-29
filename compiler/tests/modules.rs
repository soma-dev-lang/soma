//! RFC 0008 — a module is a law: `uses` and `export` in the law, `of` on a
//! skeleton, the links the law allows, and what is measured without being
//! refused.

use std::process::Command;

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("soma_modules_{}_{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("lois")).unwrap();
    d
}

fn soma(d: &std::path::Path, args: &[&str]) -> (String, i32) {
    let o = Command::new(env!("CARGO_BIN_EXE_soma")).args(args).env("NO_COLOR", "1").current_dir(d).output().expect("failed to run soma");
    (format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), o.status.code().unwrap_or(-1))
}

/// A project: its laws (name of the file without `.law`, text), its program, its edition.
fn project(name: &str, laws: &[(&str, &str)], app: &str, edition: &str) -> std::path::PathBuf {
    let d = dir(name);
    let files: Vec<String> = laws.iter().map(|(f, _)| format!("\"lois/{f}.law\"")).collect();
    std::fs::write(d.join("soma.toml"), format!("[package]\nname = \"essai\"\nedition = \"{edition}\"\n\n[law]\nfiles = [{}]\n", files.join(", "))).unwrap();
    for (f, text) in laws { std::fs::write(d.join(format!("lois/{f}.law")), text).unwrap(); }
    if !app.is_empty() { std::fs::write(d.join("app.cell"), app).unwrap(); }
    d
}

// ── step 1: the closure by effects follows a `maps` through its queries ──

const PAY: &str = "law Pay\n\nentity Invoice \"An invoice.\"\nstate delegated(Invoice): Bool \"The invoice is paid by another account.\"\naction Payment(f: Invoice) \"A payment of an invoice.\"\n\nrule \"P1\" \"A delegated invoice is not paid here\"\n    about    Payment\n    requires Payment(f): not delegated(f)\n";

/// `maps`: the expression of the state; `calls`: what `pay` calls.
fn through(maps: &str, calls: &str) -> String {
    format!(r#"
skeleton Accounts {{
    memory {{ delegate: Map<String, Bool> [persistent] }}
    face {{
        signal is_delegate(c: String) -> Bool
            reads delegate
        signal change(c: String, v: Bool) -> Bool
            writes delegate
    }}
}}
skeleton Invoices {{
    memory {{ accounts: Map<String, String> [persistent] }}
    face {{
        signal account_of(f: String) -> String
            reads accounts
        signal attach(f: String, c: String) -> Bool
            writes accounts
        signal view(f: String) -> Bool
            calls Accounts.is_delegate
    }}
}}
skeleton Payments {{
    memory {{ done: Map<String, Bool> [persistent] }}
    maps delegated(f) = {maps}
    face {{
        signal pay(f: String) -> Bool
            writes done
            calls {calls}
            realizes Payment(f)
        signal other(f: String) -> Bool
            writes done
            silent "a note"
    }}
}}
"#)
}

#[test]
fn the_closure_by_effects_follows_a_maps_through_the_queries_it_calls() {
    // one query of another cell
    let d = project("closure1", &[("pay", PAY)], &through("Accounts.is_delegate(f)", "Accounts.is_delegate"), "2027");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert_eq!(code, 0, "a warning in this edition: {out}");
    assert!(out.contains("`Accounts.change` writes `delegate`, which `maps delegated` reads through `Accounts.is_delegate`"), "{out}");
    assert!(out.contains("an error in edition 2028"), "{out}");
    // two queries composed: both writers
    let d = project("closure2", &[("pay", PAY)], &through("Accounts.is_delegate(Invoices.account_of(f))", "Accounts.is_delegate, Invoices.account_of"), "2027");
    let (out, _) = soma(&d, &["check", "app.cell"]);
    assert!(out.contains("`Accounts.change` writes `delegate`") && out.contains("`Invoices.attach` writes `accounts`, which `maps delegated` reads through `Invoices.account_of`"), "{out}");
    // a query that calls a query
    let d = project("closure3", &[("pay", PAY)], &through("Invoices.view(f)", "Invoices.view"), "2027");
    let (out, _) = soma(&d, &["check", "app.cell"]);
    assert!(out.contains("`Accounts.change` writes `delegate`, which `maps delegated` reads through `Invoices.view`, `Accounts.is_delegate`"), "{out}");
    // the next edition refuses
    let d = project("closure4", &[("pay", PAY)], &through("Accounts.is_delegate(f)", "Accounts.is_delegate"), "2028");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert!(code != 0 && out.contains("E0138") && out.contains("`Accounts.change` writes `delegate`"), "{out}");
    // the witness: a writer in the cell of the `maps` is refused, as before
    let app = through("done.get(f) == true", "Accounts.is_delegate").replace("            silent \"a note\"\n", "");
    let d = project("closure5", &[("pay", PAY)], &app, "2027");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert!(code != 0 && out.contains("E0138") && out.contains("`Payments.other` writes `done`, which `maps delegated` reads"), "{out}");
}

// ── step 2: `uses`, `export`, the checks on the laws alone ──

const ACCOUNT: &str = "law Account\n\nexport entity Account \"An account.\"\nexport state  has_parent(Account): Bool \"The account has a parent.\"\nstate  closed(Account): Bool \"The account is closed.\"\nexport term   Balance \"What an account owes.\"\naction Closing(a: Account) \"The closing of an account.\"\n\nrule \"A-1\" \"A closed account is not closed again\"\n    about    Closing\n    requires Closing(a): not closed(a)\n";
const INVOICE: &str = "law Invoice\nuses Account\n\nexport entity Invoice \"An invoice of an account.\"\nexport state  committed(Invoice): Bool \"The invoice is committed.\"\naction Transfer(a: Account, f: Invoice) \"A transfer of the credit of an invoice to the parent.\"\n\nrule \"I-1\" \"A transfer needs a parent\"\n    about    Transfer, Balance\n    requires Transfer(a, f): has_parent(a) and committed(f)\n";

fn defects(d: &std::path::Path) -> (String, i32) { soma(d, &["law", ".", "--modules"]) }

#[test]
fn laws_alone_pass_and_say_what_each_owns_exports_and_uses() {
    // no program at all: the level of the law reads no skeleton
    let d = project("alone", &[("invoice", INVOICE), ("account", ACCOUNT)], "", "2027");
    let (out, code) = defects(&d);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("the laws: no defect."), "{out}");
    assert!(out.contains("exports: Account, Balance, has_parent") && out.contains("uses: Account"), "{out}");
    // the order of work: the law used first, whatever the order of soma.toml
    let account = out.find("1. Account").expect(&out);
    assert!(out[account..].contains("2. Invoice"), "{out}");
    let (out, _) = soma(&d, &["law", ".", "--modules", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out[out.find('{').unwrap()..]).expect(&out);
    assert_eq!(v["schema"], "soma.law.modules/1");
    assert_eq!(v["order"][0], "Account");
    let invoice = v["laws"].as_array().unwrap().iter().find(|l| l["name"] == "Invoice").unwrap();
    assert_eq!(invoice["uses"][0], "Account");
    let account = v["laws"].as_array().unwrap().iter().find(|l| l["name"] == "Account").unwrap();
    assert_eq!(account["above"][0], "Invoice");
}

#[test]
fn each_defect_of_the_laws_is_refused_with_its_code() {
    let refused = |name: &str, laws: &[(&str, &str)], code: &str, says: &[&str]| {
        let d = project(name, laws, "", "2027");
        let (out, status) = defects(&d);
        assert!(status != 0, "{name}: {out}");
        assert!(out.contains(code), "{name}: no {code} in {out}");
        for s in says { assert!(out.contains(s), "{name}: no `{s}` in {out}"); }
    };
    // a symbol declared by two laws
    let twice = INVOICE.replace("export entity Invoice", "entity Account \"An account, again.\"\nexport entity Invoice");
    refused("twice", &[("account", ACCOUNT), ("invoice", &twice)], "E0146", &["`Account` is declared by the law `Account` (lois/account.law) and again here, in other words"]);
    // `uses` of a law that is not there, and of itself
    refused("unknown", &[("account", ACCOUNT), ("invoice", &INVOICE.replace("uses Account", "uses Account\nuses Ledger"))], "E0147", &["`uses Ledger` names no law of the project — the laws are Account, Invoice"]);
    refused("itself", &[("account", &ACCOUNT.replace("law Account\n", "law Account\nuses Account\n"))], "E0147", &["the law `Account` uses itself"]);
    // a cycle of three laws is named whole
    let a = "law A\nuses B\nexport entity Ea \"a\"\n";
    let b = "law B\nuses C\nexport entity Eb \"b\"\n";
    let c = "law C\nuses A\nexport entity Ec \"c\"\n";
    refused("cycle", &[("a", a), ("b", b), ("c", c)], "E0148", &["A → B → C → A"]);
    // a symbol of a law that is not used
    refused("unused", &[("account", ACCOUNT), ("invoice", &INVOICE.replace("uses Account\n", "export term Other \"x\"\n"))], "E0149",
        &["the parameter `a` of the action `Transfer` names `Account`, an entity of the law `Account`, which the law `Invoice` does not use — add `uses Account` under `law Invoice`", "the rule \"I-1\" names `has_parent`", "the rule \"I-1\" (`about`) names `Balance`"]);
    // …or used, and not exported
    refused("hidden", &[("account", ACCOUNT), ("invoice", &INVOICE.replace("has_parent(a)", "not closed(a)"))], "E0149", &["names `closed`, a state the law `Account` does not export — write `export state closed…` in lois/account.law"]);
    // no transitivity: C uses B, B uses A — C does not see A
    let a = "law A\nexport entity Ea \"a\"\n";
    let b = "law B\nuses A\nexport entity Eb \"b\"\nstate sb(Ea): Bool \"x\"\n";
    let c = "law C\nuses B\nstate sc(Ea): Bool \"x\"\n";
    refused("direct", &[("a", a), ("b", b), ("c", c)], "E0149", &["the state `sc` names `Ea`, an entity of the law `A`, which the law `C` does not use"]);
    // a rule on the action of another law
    let guard = format!("{INVOICE}\nrule \"I-2\" \"No closing with an invoice\"\n    requires Closing(a): has_parent(a)\n");
    refused("foreign", &[("account", ACCOUNT), ("invoice", &guard)], "E0150", &["the rule \"I-2\" requires something of `Closing`, an action of the law `Account`"]);
    // `export` on an action
    refused("export_action", &[("account", &ACCOUNT.replace("action Closing", "export action Closing"))], "", &["`export` stands before `entity`, `state` or `term`: an action is realized by its own module"]);
}

#[test]
fn what_the_laws_say_that_is_no_error_is_a_warning() {
    // a law used for nothing
    let d = project("idle", &[("account", ACCOUNT), ("other", "law Other\nuses Account\n\nterm Thing \"x\"\nrule \"O-1\" \"a sentence\"\n    about Thing\n")], "", "2027");
    let (out, code) = defects(&d);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("warning: lois/other.law:2: the law `Other` uses `Account` and names none of its symbols"), "{out}");
    // a law past the budget
    std::fs::write(d.join("soma.toml"), "[package]\nname = \"essai\"\n\n[law]\nfiles = [\"lois/account.law\"]\n\n[modules]\nrules = 0\n").unwrap();
    let (out, code) = defects(&d);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("the law `Account` has 1 rules, past the reading budget of 0"), "{out}");
}

#[test]
fn a_project_with_no_uses_is_one_module_and_a_second_declaration_waits_for_the_next_edition() {
    // 4.1: each law redeclares what it speaks of — still accepted, and said
    let again = "law Rights\n\nentity Account \"An account.\"\nstate frozen(Account): Bool \"The account is frozen.\"\n";
    let plain = ACCOUNT.replace("export ", "");
    let d = project("legacy", &[("account", &plain), ("rights", again)], "", "2027");
    let (out, code) = defects(&d);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("ONE implicit module"), "{out}");
    assert!(out.contains("warning: lois/rights.law: `Account` is declared by the law `Account` (lois/account.law) and again here —") && out.contains("an error in edition 2028"), "{out}");
    // edition 2028 refuses it
    let d = project("legacy28", &[("account", &plain), ("rights", again)], "", "2028");
    let (out, code) = defects(&d);
    assert!(code != 0 && out.contains("E0146"), "{out}");
    // one law alone, as before: nothing is said
    let d = project("one", &[("account", &plain)], "", "2027");
    let (out, code) = defects(&d);
    assert!(code == 0 && out.contains("the laws: no defect."), "{out}");
}

// ── step 3: `skeleton Cell of Law` — what a cell may map, owe, call and hear ──

const L_ACCOUNT: &str = "law Account\n\nexport entity Account \"An account.\"\nexport state  frozen(Account): Bool \"The account is frozen.\"\nterm Opening \"The opening of an account.\"\n\nrule \"A-1\" \"An account is opened once\"\n    about Opening\n";
const L_INVOICE: &str = "law Invoice\nuses Account\n\nexport entity Invoice \"An invoice.\"\nexport state  committed(Invoice): Bool \"The invoice is committed.\"\nterm Commit \"The commit of an invoice.\"\naction Billing(a: Account) \"The billing of an account.\"\n\nrule \"I-1\" \"A frozen account is not billed\"\n    about Billing\n    requires Billing(a): not frozen(a)\nrule \"I-2\" \"A commit is final\"\n    about Commit\n";
const L_PAYMENT: &str = "law Payment\nuses Invoice\n\nterm Paying \"The payment of an invoice.\"\n\nrule \"P-1\" \"A payment is of a committed invoice\"\n    about Paying\n";

/// The three skeletons, bottom to top; each `{…}` is a place a case changes.
fn three(accounts: &str, invoices: &str, payments: &str, maps: &str) -> String {
    format!(r#"
skeleton Accounts of Account {{
    memory {{ ice: Map<String, Bool> [persistent] }}
    maps frozen(a) = ice.get(a) == true
    face {{
        signal is_frozen(a: String) -> Bool
            reads ice
        signal open(a: String) -> Bool
            writes ice
            realizes Opening
            silent "an opening freezes nothing"
{accounts}
    }}
}}
skeleton Invoices of Invoice {{
    memory {{ done: Map<String, Bool> [persistent] }}
    {maps}
    face {{
        signal bill(a: String) -> Bool
            writes done
            calls Accounts.is_frozen
            emits invoice_committed
            realizes Billing(a)
        signal commit(f: String) -> Bool
            writes done
            realizes Commit
            silent "the law names no action for a commit"
{invoices}
    }}
}}
skeleton Payments of Payment {{
    memory {{ paid: Map<String, Bool> [persistent] }}
    face {{
        signal pay(f: String) -> Bool
            writes paid
            calls Invoices.commit
            realizes Paying
        signal invoice_committed(f: String) -> Bool
            writes paid
            silent "a mark, no state of the law"
{payments}
    }}
}}
"#)
}

const COMMITTED: &str = "maps committed(f) = done.get(f) == true";
const LAWS3: &[(&str, &str)] = &[("account", L_ACCOUNT), ("invoice", L_INVOICE), ("payment", L_PAYMENT)];

#[test]
fn calls_go_down_and_events_go_up() {
    // as written: a call to the law used, an event heard by the law that uses its emitter
    let d = project("links_ok", LAWS3, &three("", "", "", COMMITTED), "2027");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("E015"), "{out}");
    // a call that goes up
    let d = project("call_up", LAWS3, &three("        signal note(a: String) -> Bool\n            calls Invoices.commit\n            silent \"x\"", "", "", COMMITTED), "2027");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert!(code != 0 && out.contains("E0156"), "{out}");
    assert!(out.contains("the module `Account` calls the module `Invoice`, which the law `Account` does not use (1 link: `Accounts.note → Invoices.commit`)") && out.contains("add `uses Invoice` to `Account`"), "{out}");
    // a call two laws down: `uses` is not transitive
    let d = project("call_far", LAWS3, &three("", "", "        signal look(a: String) -> Bool\n            calls Accounts.is_frozen", COMMITTED), "2027");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert!(code != 0 && out.contains("the module `Payment` calls the module `Account`, which the law `Payment` does not use"), "{out}");
    // an event heard below its emitter
    let d = project("hear_down", LAWS3, &three("        signal invoice_committed(f: String) -> Bool\n            silent \"x\"", "", "", COMMITTED), "2027");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert!(code != 0 && out.contains("E0156") && out.contains("the module `Account` hears an event of the module `Invoice`, which the law `Account` does not use (1 link: `Accounts.invoice_committed hears invoice_committed of Invoices.bill`)"), "{out}");
}

#[test]
fn a_cell_owes_and_maps_its_own_law_only() {
    // a debt of another law
    let d = project("debt", LAWS3, &three("", "", "        signal settle(f: String) -> Bool\n            writes paid\n            realizes Commit", COMMITTED), "2027");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert!(code != 0 && out.contains("E0155"), "{out}");
    assert!(out.contains("`Payments.settle` is a signal of the module `Payment` and realizes `Commit`, a term of the law `Invoice`") && out.contains("have the owner of the laws split the rule"), "{out}");
    // …by its identifier too
    let d = project("debt_id", LAWS3, &three("", "", "        signal settle(f: String) -> Bool\n            writes paid\n            realizes \"I-2\"", COMMITTED), "2027");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert!(code != 0 && out.contains("realizes the rule \"I-2\" of the law `Invoice`"), "{out}");
    // a state mapped outside its module
    let app = three("", "", "", "").replace("    memory { paid: Map<String, Bool> [persistent] }", "    memory { paid: Map<String, Bool> [persistent] }\n    maps committed(f) = paid.get(f) == true");
    let d = project("maps_out", LAWS3, &app, "2027");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert!(code != 0 && out.contains("E0153") && out.contains("`maps committed` stands in `Payments`, a cell of the module `Payment`, and the state `committed` belongs to the law `Invoice`"), "{out}");
    // a `maps` that reads a module its law does not use, or through what is no query
    let app = three("", "", "", COMMITTED).replace("    memory { paid: Map<String, Bool> [persistent] }", "    memory { paid: Map<String, Bool> [persistent] }\n    maps settled(f) = Accounts.is_frozen(f)");
    let pay = L_PAYMENT.replace("term Paying", "entity Pay \"x\"\nstate settled(Pay): Bool \"x\"\nterm Paying");
    let d = project("maps_far", &[("account", L_ACCOUNT), ("invoice", L_INVOICE), ("payment", &pay)], &app, "2027");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert!(code != 0 && out.contains("E0154") && out.contains("`maps settled` in `Payments` reads through `Accounts.is_frozen`, a signal of the module `Account`, which the law `Payment` does not use"), "{out}");
    // a skeleton that does not say its law, and one that names none
    let d = project("no_of", LAWS3, &three("", "", "", COMMITTED).replace("skeleton Payments of Payment", "skeleton Payments"), "2027");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert!(code != 0 && out.contains("E0151") && out.contains("`skeleton Payments` does not say which law it realizes"), "{out}");
    let d = project("bad_of", LAWS3, &three("", "", "", COMMITTED).replace("skeleton Payments of Payment", "skeleton Payments of Ledger"), "2027");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert!(code != 0 && out.contains("E0152") && out.contains("no law of the project is named `Ledger`"), "{out}");
}

#[test]
fn a_rule_about_a_term_of_a_law_below_is_not_owed_by_the_cells_of_that_law() {
    // Payment speaks of `Commit`… which Invoice would have to export: with it exported,
    // `Invoices.commit` realizes Commit and owes I-2, not the rule of Payment about Commit
    let inv = L_INVOICE.replace("term Commit", "export term Commit");
    let pay = format!("{L_PAYMENT}rule \"P-2\" \"A commit is paid within a day\"\n    about Commit, Paying\n");
    let d = project("above", &[("account", L_ACCOUNT), ("invoice", &inv), ("payment", &pay)], &three("", "", "", COMMITTED), "2027");
    let (out, _) = soma(&d, &["law", "app.cell", "P-2", "--no-run"]);
    assert!(out.contains("owed     Payments.pay") && !out.contains("Invoices.commit —"), "{out}");
}

// ── step 4: the frontier of a module, computed; an amendment says whether it changed ──

#[test]
fn the_frontier_is_computed_and_an_amendment_names_the_modules_to_verify_again() {
    let d = project("frontier", LAWS3, &three("", "", "", COMMITTED), "2027");
    let (out, code) = soma(&d, &["skeleton", "app.cell", "--frontier"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("Invoice — used by Payment") && out.contains("signal, called by Payment:") && out.contains("Invoices.commit(f: String) -> Bool"), "{out}");
    assert!(out.contains("event `invoice_committed`, emitted by Invoices.bill — heard by Payment: Payments.invoice_committed(f: String) -> Bool"), "{out}");
    assert!(out.contains("Account — used by Invoice") && out.contains("Accounts.is_frozen(a: String) -> Bool") && out.contains("Payment — used by no other module"), "{out}");
    // one law
    let (out, _) = soma(&d, &["skeleton", "app.cell", "--frontier", "Account"]);
    assert!(out.contains("Account — used by Invoice") && !out.contains("Payment —"), "{out}");
    let (out, _) = soma(&d, &["skeleton", "app.cell", "--frontier", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out[out.find('{').unwrap()..]).expect(&out);
    assert_eq!(v["schema"], "soma.module.frontier/1");
    // the lock holds `of`: a cell that changes its law is a change of structure
    let (out, code) = soma(&d, &["skeleton", "app.cell", "--freeze"]);
    assert_eq!(code, 0, "{out}");
    std::fs::write(d.join("app.cell"), three("", "", "", COMMITTED).replace("skeleton Payments of Payment", "skeleton Payments of Invoice")).unwrap();
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert!(code != 0 && out.contains("skeleton.lock"), "{out}");
    // an amendment inside a module
    std::fs::write(d.join("app.cell"), three("        signal tidy(a: String) -> Bool\n            reads ice", "", "", COMMITTED)).unwrap();
    let (out, code) = soma(&d, &["skeleton", "app.cell", "--amend"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("frontier of Account unchanged: the change stays inside the module"), "{out}");
    // an amendment of a signal another module calls
    std::fs::write(d.join("app.cell"), three("        signal tidy(a: String) -> Bool\n            reads ice", "", "", COMMITTED).replace("signal commit(f: String) -> Bool", "signal commit(f: String) -> Int")).unwrap();
    let (out, code) = soma(&d, &["skeleton", "app.cell", "--amend"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("frontier of Invoice changed (`Invoices.commit`): Payment to verify again"), "{out}");
    // …and of a signal that emits what another module hears
    std::fs::write(d.join("app.cell"), three("        signal tidy(a: String) -> Bool\n            reads ice", "", "", COMMITTED).replace("signal commit(f: String) -> Bool", "signal commit(f: String) -> Int").replace("signal bill(a: String) -> Bool", "signal bill(a: String) -> Int")).unwrap();
    let (out, _) = soma(&d, &["skeleton", "app.cell", "--amend"]);
    assert!(out.contains("frontier of Invoice changed (the event `invoice_committed`): Payment to verify again"), "{out}");
}

// ── step 5: what is measured and not refused ──

#[test]
fn a_flow_that_comes_back_a_listener_that_can_fail_and_a_copy_are_counted_not_refused() {
    // clean: every number is on the last line, zero included
    let d = project("measure0", LAWS3, &three("", "", "", COMMITTED), "2027");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("3 modules, 0 links outside the law, 0 re-entrant flows, 0 fallible listeners, 0 copies between modules, 3 rules in sentences whose support is a lower bound"), "{out}");
    assert!(out.contains("signals with no debt") && !out.contains("under no law"), "{out}");
    // the listener of Payment calls back into Invoice, on a signal the law guards:
    // the flow Invoice → Payment → Invoice comes back, and the listener can fail
    let app = three("", "", "", COMMITTED).replace("        signal invoice_committed(f: String) -> Bool\n            writes paid\n", "        signal invoice_committed(f: String) -> Bool\n            writes paid\n            calls Invoices.bill\n");
    let d = project("measure1", LAWS3, &app, "2027");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert_eq!(code, 0, "measured, not refused: {out}");
    assert!(out.contains("a re-entrant flow: calls and events leave these modules and come back") && out.contains("2 modules: Invoice ↔ Payment"), "{out}");
    assert!(out.contains("`Payments.invoice_committed` hears `invoice_committed`, an event of another module, and can refuse (`guard I-1`): `Payments.invoice_committed → Invoices.bill` — guard I-1"), "{out}");
    assert!(out.contains("1 re-entrant flow, 1 fallible listener, 0 copies between modules"), "{out}");
    // a copy: Payment keeps what Invoice owns, declared `held`
    let app = three("", "", "", COMMITTED).replace("    memory { paid: Map<String, Bool> [persistent] }", "    memory {\n        paid: Map<String, Bool> [persistent]\n        held paid from Invoices.done by invoice_committed\n    }");
    let d = project("measure2", LAWS3, &app, "2027");
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("`Payments.paid` holds a copy of what another module owns (`held` from `Invoices.done`)") && out.contains("1 copy between modules"), "{out}");
    let (out, _) = soma(&d, &["check", "app.cell", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out[out.find('{').unwrap()..]).expect(&out);
    assert_eq!(v["not_judged"]["modules"]["copies_between_modules"][0], "Payments.paid", "{out}");
    // a program under a law that says no `uses`: one module, and the old words
    let plain = L_ACCOUNT.replace("export ", "");
    let d = project("measure3", &[("account", &plain)], &three("", "", "", "").replace(" of Account", "").split("skeleton Invoices").next().unwrap().to_string(), "2027");
    let (out, _) = soma(&d, &["check", "app.cell"]);
    assert!(out.contains("1 module (no law says `uses`)") && out.contains("under no law"), "{out}");
}

// ── step 6: what one reads to work in a module; the two graphs; the tests of a module ──

const FLESH3: &str = r#"
flesh Accounts {
    on is_frozen(a) { return SECRET_OF_ACCOUNTS.get(a) ?? (ice.get(a) ?? false) }
    on open(a) { ice.set(a, false)
        return true }
}
"#;

#[test]
fn soma_module_gives_the_law_the_cells_and_the_frontier_of_what_is_used_and_no_inside_of_a_neighbour() {
    // a body and a slot in Accounts that Invoice must never be shown
    let app = three("", "", "", COMMITTED).replace("    memory { ice: Map<String, Bool> [persistent] }", "    memory {\n        ice: Map<String, Bool> [persistent]\n        SECRET_OF_ACCOUNTS: Map<String, Bool> [persistent]\n    }")
        .replace("        signal is_frozen(a: String) -> Bool\n            reads ice", "        // Whether the account is frozen today.\n        signal is_frozen(a: String) -> Bool\n            reads ice, SECRET_OF_ACCOUNTS") + FLESH3;
    let d = project("reading", LAWS3, &app, "2027");
    let (out, code) = soma(&d, &["module", "app.cell", "Invoice"]);
    assert_eq!(code, 0, "{out}");
    // its law, whole; its cells
    assert!(out.contains("══ the module Invoice — its law (lois/invoice.law)") && out.contains("rule \"I-1\" \"A frozen account is not billed\""), "{out}");
    assert!(out.contains("══ its cells (Invoices)") && out.contains("signal bill(a: String) -> Bool"), "{out}");
    // the frontier of the law it uses: what is exported, and the contract of what it calls
    assert!(out.contains("══ the frontier of Account, which this law uses") && out.contains("export state  frozen(Account): Bool") && out.contains("Accounts.is_frozen(a: String) -> Bool") && out.contains("// Whether the account is frozen today."), "{out}");
    // …and nothing of the inside: no body, no slot declaration, no signal it does not call, no symbol not exported
    let frontier = &out[out.find("══ the frontier of Account").unwrap()..];
    assert!(!out.contains("?? (ice.get(a)") && !frontier.contains("Map<String, Bool>") && !frontier.contains("Accounts.open") && !frontier.contains("Opening"), "{out}");
    // a module above is not shown at all
    assert!(!out.contains("Payments") || !out.contains("signal pay("), "{out}");
    assert!(out.lines().last().unwrap().starts_with("2 rules, 2 signals, 3 elements of frontier, about "), "{out}");
    let (out, _) = soma(&d, &["module", "app.cell", "invoice", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out[out.find('{').unwrap()..]).expect(&out);
    assert_eq!(v["schema"], "soma.module/1");
    assert_eq!(v["uses"][0], "Account");
    // the reading budget
    std::fs::write(d.join("soma.toml"), std::fs::read_to_string(d.join("soma.toml")).unwrap() + "\n[modules]\nreading_tokens = 10\n").unwrap();
    let (out, _) = soma(&d, &["module", "app.cell", "Invoice"]);
    assert!(out.lines().last().unwrap().contains("past the reading budget of 10"), "{out}");
}

#[test]
fn the_graph_shows_what_the_laws_declare_beside_what_the_skeleton_shows() {
    // Account calls up into Invoice: observed, not declared; Payment uses Invoice and is seen to
    let d = project("graphs", LAWS3, &three("        signal note(a: String) -> Bool\n            calls Invoices.commit\n            silent \"x\"", "", "", COMMITTED), "2027");
    let (out, _) = soma(&d, &["law", "app.cell", "--graph"]);
    assert!(out.contains("observed and not declared: Account → Invoice (1)") && out.contains("declared and not observed: none"), "{out}");
    // the order of work is the declared one: Account first, whatever it calls
    let order = &out[out.find("an order of work, from what the laws declare").expect(&out)..];
    assert!(order.find("1. Account").unwrap() < order.find("2. Invoice").unwrap(), "{out}");
    let (out, _) = soma(&d, &["law", "app.cell", "--graph", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out[out.find('{').unwrap()..]).expect(&out);
    assert_eq!(v["modules"]["observed_not_declared"][0], serde_json::json!(["Account", "Invoice"]), "{out}");
    assert_eq!(v["order"], serde_json::json!([["lois/account.law"], ["lois/invoice.law"], ["lois/payment.law"]]), "{out}");
    // the support of a rule: its law, and the law that owns the state its condition reads
    let (out, _) = soma(&d, &["law", "app.cell", "I-1", "--no-run"]);
    assert!(out.contains("support  Invoice, Account"), "{out}");
    let (out, _) = soma(&d, &["law", "app.cell", "P-1", "--no-run"]);
    assert!(out.contains("support  Payment   (a lower bound"), "{out}");
}

#[test]
fn the_tests_of_a_module_and_of_the_modules_above_it() {
    let flesh = r#"
flesh Accounts {
    on is_frozen(a) { return ice.get(a) ?? false }
    on open(a) {
        require ice.get(a) == () else Twice "an account is opened once" under "A-1"
        ice.set(a, false)
        return true
    }
}
flesh Invoices {
    on bill(a) { return true }
    on commit(f) {
        require done.get(f) == () else Final "a commit is final" under "I-2"
        done.set(f, true)
        return true
    }
}
flesh Payments {
    on pay(f) {
        require Invoices.commit(f) else Unpaid "x" under "P-1"
        paid.set(f, true)
        return true
    }
    on invoice_committed(f) { return true }
}
cell test OpensOnce under "A-1" {
    rules {
        assert Accounts.open("a") == true
        assert_fails Accounts.open("a") matching "Twice"
    }
}
cell test CommitsOnce under "I-2" {
    rules {
        assert Invoices.commit("f") == true
        assert_fails Invoices.commit("f") matching "Final"
    }
}
cell test Pays under "P-1" {
    rules { assert Payments.pay("g") == true }
}
"#;
    let d = project("tests_of", LAWS3, &(three("", "", "", COMMITTED) + flesh), "2027");
    let (out, code) = soma(&d, &["test", "app.cell", "--module", "Invoice"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("the tests of the module Invoice: 1 test cell") && out.contains("CommitsOnce") && !out.contains("OpensOnce") && !out.contains("Pays"), "{out}");
    // a change in Account can break Account, Invoice (which uses it) and Payment (which uses Invoice)
    let (out, code) = soma(&d, &["test", "app.cell", "--affected", "Account"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("the module Account and the modules above it (Invoice, Payment): 3 test cells") && out.contains("OpensOnce") && out.contains("CommitsOnce") && out.contains("Pays"), "{out}");
    // …and one in Payment, Payment alone
    let (out, _) = soma(&d, &["test", "app.cell", "--affected", "Payment"]);
    assert!(out.contains("the tests of the module Payment: 1 test cell") && !out.contains("OpensOnce"), "{out}");
    // a test of Payment that mocks Account, which its law does not use: said
    std::fs::write(d.join("app.cell"), three("", "", "", COMMITTED) + flesh + "cell test Far under \"P-1\" {\n    rules {\n        mock Accounts.is_frozen false\n        mock Invoices.commit true\n        assert Payments.pay(\"h\") == true\n    }\n}\n").unwrap();
    let (out, _) = soma(&d, &["check", "app.cell"]);
    assert!(out.contains("the test `Far` is under a rule of the module `Payment` and mocks `Accounts.is_frozen`, a signal of the module `Account`, which its law does not use") && !out.contains("mocks `Invoices.commit`"), "{out}");
    std::fs::write(d.join("app.cell"), three("", "", "", COMMITTED) + flesh).unwrap();
    // `--module` is `--law` by the law's name, on the commands that take a perimeter
    let (out, code) = soma(&d, &["check", "app.cell", "--module", "Account"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("lois/account.law") || out.contains("Account"), "{out}");
}

#[test]
fn next_gives_the_defect_of_the_laws_first_then_the_lowest_module_not_finished() {
    // holes everywhere: the lowest module is handed out first
    let d = project("next_low", LAWS3, &three("", "", "", COMMITTED), "2027");
    soma(&d, &["init", "--agent"]);
    let (out, _) = soma(&d, &["next", "app.cell"]);
    assert!(out.contains("in the module Account — the lowest that is not finished") && out.contains("Accounts."), "{out}");
    // a defect of the laws is the owner's, and comes before any body
    std::fs::write(d.join("lois/payment.law"), L_PAYMENT.replace("uses Invoice", "uses Invoice\nuses Ledger")).unwrap();
    let (out, code) = soma(&d, &["next", "app.cell"]);
    assert_eq!(code, 3, "{out}");
    assert!(out.starts_with("laws  lois/payment.law:3") && out.contains("`uses Ledger` names no law of the project") && out.contains("--modules"), "{out}");
}

// ── step 7: a project written before the modules is told what it would say ──

#[test]
fn migrate_proposes_uses_export_and_of_and_writes_nothing() {
    let account = "law Account\n\nentity Account \"An account.\"\nstate frozen(Account): Bool \"The account is frozen.\"\nterm Opening \"The opening of an account.\"\n\nrule \"A-1\" \"An account is opened once\"\n    about Opening\n";
    let invoice = "law Invoice\n\nentity Account \"An account.\"\nstate frozen(Account): Bool \"The account is frozen, they say.\"\naction Billing(a: Account) \"The billing of an account.\"\n\nrule \"I-1\" \"A frozen account is not billed\"\n    about Billing\n    requires Billing(a): not frozen(a)\n";
    let app = r#"
skeleton Accounts {
    memory { ice: Map<String, Bool> [persistent] }
    maps frozen(a) = ice.get(a) == true
    face {
        signal open(a: String) -> Bool
            writes ice
            realizes Opening
            silent "an opening freezes nothing"
    }
}
skeleton Invoices {
    memory { done: Map<String, Bool> [persistent] }
    face {
        signal bill(a: String) -> Bool
            writes done
            realizes Billing(a)
    }
}
"#;
    let d = project("migrate", &[("account", account), ("invoice", invoice)], app, "2027");
    let before = std::fs::read_to_string(d.join("lois/invoice.law")).unwrap();
    let (out, code) = soma(&d, &["migrate", "--modules", "app.cell"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("lois/invoice.law — law Invoice\n    add     uses Account") && out.contains("remove  the declaration of `Account` (its owner exports it)"), "{out}");
    assert!(out.contains("add     export   before the declaration of `Account`") && out.contains("add     export   before the declaration of `frozen`"), "{out}");
    assert!(out.contains("skeleton Accounts of Account") && out.contains("skeleton Invoices of Invoice"), "{out}");
    // what would stay refused is said: two declarations that differ
    assert!(out.contains("to decide first:") && out.contains("`frozen`: lois/account.law and lois/invoice.law do not declare it in the same words"), "{out}");
    assert_eq!(before, std::fs::read_to_string(d.join("lois/invoice.law")).unwrap(), "nothing is written");
    let (out, _) = soma(&d, &["migrate", "--modules", "app.cell", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out[out.find('{').unwrap()..]).expect(&out);
    assert_eq!(v["schema"], "soma.migrate.modules/1");
    assert_eq!(v["cells"][1]["of"], "Invoice", "{out}");
}
