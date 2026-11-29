//! Several agents fill the same flesh at once (`soma next --wave` invites
//! it): no body is lost. On the field project two bodies announced as
//! written had disappeared — one fill read the file, another wrote it, the
//! first wrote its copy over.

use std::process::{Command, Stdio};

fn soma(d: &std::path::Path, args: &[&str]) -> (String, i32) {
    let o = Command::new(env!("CARGO_BIN_EXE_soma")).args(args).current_dir(d).env("NO_COLOR", "1").env_remove("SOMA_ROLE").stdin(Stdio::null()).output().unwrap();
    (format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), o.status.code().unwrap_or(-1))
}

#[test]
fn bodies_filled_at_the_same_time_are_all_kept() {
    let d = std::env::temp_dir().join(format!("soma_fillc_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    // one skeleton, twelve holes, all in the same file
    let n = 12;
    let mut sk = String::from("skeleton Many {\n    memory { seen: Map<String, Int> [persistent] }\n    face {\n");
    for i in 0..n { sk.push_str(&format!("        signal s{i}(k: String) -> Int\n            entry\n            writes seen\n")); }
    sk.push_str("    }\n}\n");
    std::fs::write(d.join("app.cell"), sk).unwrap();
    for i in 0..n { std::fs::write(d.join(format!("b{i}.txt")), format!("seen.set(k, {i})\nreturn {i}\n")).unwrap(); }
    let kids: Vec<_> = (0..n).map(|i| {
        Command::new(env!("CARGO_BIN_EXE_soma")).args(["fill", "app.cell", &format!("Many.s{i}"), "--body-file", &format!("b{i}.txt")])
            .current_dir(&d).env("NO_COLOR", "1").env_remove("SOMA_ROLE").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap()
    }).collect();
    let outs: Vec<String> = kids.into_iter().map(|k| { let o = k.wait_with_output().unwrap(); format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)) }).collect();
    let text = std::fs::read_to_string(d.join("app.cell")).unwrap();
    for i in 0..n { assert!(text.contains(&format!("on s{i}(k)")), "the body of s{i} is lost\n{}\n---\n{text}", outs[i]); }
    let (out, code) = soma(&d, &["check", "app.cell"]);
    assert_eq!(code, 0, "{out}");
    let (holes, _) = soma(&d, &["holes", "app.cell"]);
    assert!(holes.contains("no hole") || holes.contains("0 hole") || holes.contains("complete"), "{holes}");
}
