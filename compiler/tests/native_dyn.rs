//! `[native]` on a handler over lists, maps and strings: the handler and
//! every handler it calls are compiled; what the compiled code does not
//! decide itself (a BigInt, an error) is left to the interpreter, which
//! runs the handler again — so the answer is the interpreter's, always.

use std::process::Command;

const CELL: &str = r#"
cell D {
    face {
        signal words(text: String)
        signal slow(text: String)
        signal big(n: Int)
        signal bad(xs: List)
        signal tally(xs: List<Int>)
    }
    on _count(parts: List) {
        let seen = map()
        for p in parts {
            if p == "" { continue }
            let w = lowercase(p)
            seen = with(seen, w, (seen.get(w) ?? 0) + 1)
        }
        return seen
    }
    on _rank(seen: Map) {
        let out = []
        for k in keys(seen) { out.push(map("word", k, "n", seen[k])) }
        return sort_by(out, e => 0 - e.n)
    }
    on words(text: String) [native] {
        let ranked = _rank(_count(split(text, " ")))
        let top = ranked |> filter(e => e.n > 1) |> map(e => "{e.word}={e.n}")
        return map("top", join(top, ","), "distinct", len(ranked), "first", ranked[0].word, "half", len(ranked) / 2)
    }
    on slow(text: String) {
        let ranked = _rank(_count(split(text, " ")))
        let top = ranked |> filter(e => e.n > 1) |> map(e => "{e.word}={e.n}")
        return map("top", join(top, ","), "distinct", len(ranked), "first", ranked[0].word, "half", len(ranked) / 2)
    }
    on big(n: Int) [native] {
        let acc = [1]
        let i = 0
        while i < n { acc.push(acc[i] * 1000003)  i = i + 1 }
        return acc[n]
    }
    on bad(xs: List) [native] {
        let total = 0
        for x in xs { total = total + x.size }
        return xs[len(xs)]
    }
    on tally(xs: List<Int>) [native] {
        let t = 0
        for x in xs { t = t + x }
        return [t, len(xs)]
    }
}
"#;

fn run(dir: &std::path::Path, sig: &str, arg: &str) -> (String, Option<i32>) {
    let o = Command::new(env!("CARGO_BIN_EXE_soma"))
        .args(["run", "d.cell", sig, arg])
        .env("SOMA_NATIVE_CHECK", "1")
        .current_dir(dir)
        .output()
        .expect("failed to run soma");
    (format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), o.status.code())
}

#[test]
fn a_handler_over_lists_and_maps_is_compiled_and_answers_as_interpreted() {
    let dir = std::env::temp_dir().join("soma_native_dyn");
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(dir.join("d.cell"), CELL).unwrap();

    let o = Command::new(env!("CARGO_BIN_EXE_soma")).args(["check", "d.cell"]).current_dir(&dir).output().unwrap();
    let out = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(o.status.success(), "{out}");
    // `/` here is the interpreter's (2.5): the numeric mode's idiv warning does not apply
    assert!(!out.contains("idiv"), "{out}");

    let text = "the cat The dog a cat the end";
    let (native, code) = run(&dir, "words", text);
    assert_eq!(code, Some(0), "{native}");
    let want = r#"{"top": "the=3,cat=2", "distinct": 5, "first": "the", "half": 2.5}"#;
    assert!(native.lines().any(|l| l.trim() == want), "{native}");
    // SOMA_NATIVE_CHECK runs both and reports a difference or a fallback
    assert!(!native.contains("[native check]"), "compiled, and the same answer: {native}");
    let (slow, _) = run(&dir, "slow", text);
    assert!(slow.lines().any(|l| l.trim() == want), "{slow}");

    // past i64 the compiled code gives up and the interpreter answers, exactly
    let (out, code) = run(&dir, "big", "5");
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("left to the interpreter") && out.lines().any(|l| l.trim() == "1000015000090000270000405000243"), "{out}");

    // an error is the interpreter's error, at its line
    let (out, code) = run(&dir, "bad", r#"[{"size":1}]"#);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("xs[len(xs)]"), "{out}");

    // the parameter's type is still checked before the call
    let (out, code) = run(&dir, "tally", "[1,2,3]");
    assert_eq!(code, Some(0), "{out}");
    assert!(out.lines().any(|l| l.trim() == "[6, 3]"), "{out}");
    let (out, code) = run(&dir, "tally", r#"[1,"a"]"#);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("expects List"), "{out}");
}

/// A numeric kernel with a mistake keeps the numeric mode's diagnostic: it
/// is not compiled over dynamic values, where it would run and say nothing.
#[test]
fn a_numeric_kernel_with_a_mistake_is_still_refused() {
    let dir = std::env::temp_dir().join("soma_native_dyn_numeric");
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(dir.join("n.cell"), "cell N {\n  on f(n: Int) [native] {\n    let b = n > 2\n    return b * 10 + 1\n  }\n}\n").unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_soma")).args(["check", "n.cell"]).current_dir(&dir).output().unwrap();
    let out = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(!o.status.success() && out.contains("arithmetic on a Bool"), "{out}");
}

const SHAPES: &str = r#"
cell type Mark { variants { Mark { row: Int, word: String } } }
cell S {
    face {
        signal shapes(text: String)
    }
    on _marks(words: List) {
        let out = []
        let row = 0
        for w in words {
            row = row + 1
            if contains(["the", "a", "an"], w) { continue }
            out.push(Mark { row: row, word: w })
        }
        return out
    }
    on shapes(text: String) [native] {
        let words = fields(text)
        let rows = []
        for w in words { rows.push(map("w", w, "n", len(w))) }
        let up = sort_by(rows, r => r.n) |> map(r => r.w)
        let down = sort_by(rows, r => r.n, "desc") |> map(r => r.w)
        let named = sort_by(rows, r => r.w) |> map(r => r.w)
        let paired = sort_by(rows, r => [r.n, r.w]) |> map(r => r.w)
        let letters = split(words[0], "")
        let same = letters == split("the", "") && letters != split("thy", "") && !(letters == ()) && rows[0].missing == ()
        let tidy = regex_replace(text, "[ \t]+", " ")
        return map("up", join(up, " "), "down", join(down, " "), "named", join(named, " "), "paired", join(paired, " "),
            "same", same, "marks", _marks(words), "tidy", tidy, "starts", regex_match(text, "^the"))
    }
}
"#;

/// What the compiled code decides itself — a stable sort on Int keys in
/// either order, list equality, `== ()`, `fields`, a constant list asked
/// by `contains`, a variant built and matched, a regex — is what the
/// interpreter answers: SOMA_NATIVE_CHECK runs both and reports a difference.
#[test]
fn what_the_compiled_code_decides_itself_is_the_interpreters_answer() {
    let dir = std::env::temp_dir().join("soma_native_dyn_shapes");
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(dir.join("d.cell"), SHAPES).unwrap();
    let (out, code) = run(&dir, "shapes", "the  quick brown\tfox ate a red hen");
    assert_eq!(code, Some(0), "{out}");
    assert!(!out.contains("[native check]"), "compiled, and the same answer: {out}");
    let want = r#"{"up": "a the fox ate red hen quick brown", "down": "quick brown the fox ate red hen a", "named": "a ate brown fox hen quick red the", "paired": "a ate fox hen red the brown quick", "same": true, "marks": [{"_type": "Mark", "_variant": "Mark", "row": 2, "word": "quick"}, {"_type": "Mark", "_variant": "Mark", "row": 3, "word": "brown"}, {"_type": "Mark", "_variant": "Mark", "row": 4, "word": "fox"}, {"_type": "Mark", "_variant": "Mark", "row": 5, "word": "ate"}, {"_type": "Mark", "_variant": "Mark", "row": 7, "word": "red"}, {"_type": "Mark", "_variant": "Mark", "row": 8, "word": "hen"}], "tidy": "the quick brown fox ate a red hen", "starts": 1}"#;
    assert!(out.lines().any(|l| l.trim() == want), "{out}");

    // a program whose check is on record keeps, beside it, which library
    // holds its handlers: the next run loads it without writing the code
    // out again — and a record that no longer holds is not believed
    let again = || {
        let o = Command::new(env!("CARGO_BIN_EXE_soma")).args(["run", "d.cell", "shapes", "the  quick brown\tfox ate a red hen"])
            .env("SOMA_CHECK_CACHE_MIN_MS", "0").current_dir(&dir).output().expect("failed to run soma");
        (format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), o.status.code())
    };
    let plans = || -> Vec<std::path::PathBuf> {
        std::fs::read_dir(dir.join(".soma_cache/check")).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "dyn")).collect()).unwrap_or_default()
    };
    let _ = std::fs::remove_dir_all(dir.join(".soma_cache/check"));
    for _ in 0..2 {
        let (out, code) = again();
        assert_eq!(code, Some(0), "{out}");
        assert!(out.lines().any(|l| l.trim() == want) && out.contains("using cached"), "{out}");
    }
    let plan = plans();
    assert_eq!(plan.len(), 1, "{plan:?}");
    let text = std::fs::read_to_string(&plan[0]).unwrap();
    assert!(text.contains("shapes=soma_dyn_shapes"), "{text}");
    // the record names a library that is not the one on disk: the code is generated, and the record rewritten
    let hash = text.lines().nth(1).unwrap().split('\t').nth(3).unwrap().to_string();
    std::fs::write(&plan[0], text.replace(&format!("\t{hash}\t"), "\t0000000000000000\t")).unwrap();
    let (out, code) = again();
    assert_eq!(code, Some(0), "{out}");
    assert!(out.lines().any(|l| l.trim() == want), "{out}");
    assert_eq!(std::fs::read_to_string(&plan[0]).unwrap(), text);
}

/// A program that passed `soma check` is not checked again while nothing
/// the check reads has changed; one byte changed and it is — a program with
/// an error never runs on the strength of an earlier pass.
#[test]
fn a_remembered_check_does_not_outlive_a_change() {
    let dir = std::env::temp_dir().join(format!("soma_check_cache_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let good = "cell C {\n  on f(n: Int) {\n    return n + 1\n  }\n}\n";
    std::fs::write(dir.join("c.cell"), good).unwrap();
    let go = |extra: &[(&str, &str)]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_soma"));
        c.args(["run", "c.cell", "f", "41"]).env("SOMA_CHECK_CACHE_MIN_MS", "0").current_dir(&dir);
        for (k, v) in extra { c.env(k, v); }
        let o = c.output().expect("failed to run soma");
        (format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), o.status.code())
    };
    let passes = || std::fs::read_dir(dir.join(".soma_cache/check")).map(|d| d.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "pass")).count()).unwrap_or(0);

    let (out, code) = go(&[]);
    assert_eq!(code, Some(0), "{out}");
    assert!(out.lines().any(|l| l.trim() == "42"), "{out}");
    assert_eq!(passes(), 1, "the pass is remembered");
    // the same program again: the same pass, no second one
    let (out, code) = go(&[]);
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(passes(), 1);

    // the program now has an error: it is checked, and refused
    std::fs::write(dir.join("c.cell"), good.replace("n + 1", "n + missing")).unwrap();
    let (out, code) = go(&[]);
    assert_ne!(code, Some(0), "{out}");
    assert!(out.contains("fails `soma check`"), "{out}");
    assert_eq!(passes(), 1, "a refusal is not remembered");

    // back as it was: the first pass stands; asked not to remember, nothing is read from it
    std::fs::write(dir.join("c.cell"), good).unwrap();
    let (out, code) = go(&[("SOMA_NO_CHECK_CACHE", "1")]);
    assert_eq!(code, Some(0), "{out}");
    // a file beside the program changed: another pass is recorded
    std::fs::write(dir.join("note.txt"), "x").unwrap();
    let (out, code) = go(&[]);
    assert_eq!(code, Some(0), "{out}");
    assert_eq!(passes(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

const TEXTS: &str = r#"
cell Texts {
    // several long texts read by position, in turn: more of them than the
    // compiled code keeps a table for, forwards and backwards, by index,
    // by slice and by length; and a text that grows while it is read
    on turns(s: String, n: Int) [native] {
        let texts = []
        for j in range(0, 12) { texts.push(s + to_string(j)) }
        let length = len(s)
        let total = 0
        let seen = ""
        for i in range(0, length) {
            for j in range(0, n) {
                let t = texts[j]
                if t[i] == "x" { total = total + 1 }
                let u = texts[n - 1 - j]
                if slice(u, length - 1 - i, length - i) == "é" { total = total + 100 }
                if len(u) != length + len(to_string(n - 1 - j)) { total = total + 1000000 }
            }
            if i % 97 == 0 { seen = seen + texts[i % n][i] + slice(texts[0], i, i + 3) }
        }
        let grown = ""
        let width = 0
        for c in split(s, "") {
            grown = grown + c
            width = width + len(grown) + ord(grown[len(grown) - 1]) % 7
        }
        return [total, seen, width, len(grown), grown == s]
    }
}
"#;

#[test]
fn long_texts_read_in_turn_answer_as_interpreted() {
    let dir = std::env::temp_dir().join("soma_native_dyn_texts");
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(dir.join("d.cell"), TEXTS).unwrap();
    let unit = "héllo wörld x ñandú — façade x 日本語 ";
    for (text, n) in [(unit.repeat(2), 5), (unit.repeat(9), 1), (unit.repeat(9), 4), (unit.repeat(9), 5), (unit.repeat(9), 9), (unit.repeat(9), 12),
                      ("plain ascii x text, long enough to be kept; ".repeat(8), 12)] {
        let o = Command::new(env!("CARGO_BIN_EXE_soma")).args(["run", "d.cell", "turns", &text, &n.to_string()])
            .env("SOMA_NATIVE_CHECK", "1").env("SOMA_NATIVE_STATS", "1").current_dir(&dir).output().expect("failed to run soma");
        let out = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        assert_eq!(o.status.code(), Some(0), "{out}");
        // compiled, never handed back, and the interpreter's answer
        assert!(!out.contains("[native check]"), "n = {n}: {out}");
        assert!(out.contains("\"left_to_interpreter\": 0"), "n = {n}: {out}");
        let xs = text.matches('x').count() * n as usize;
        let es = text.matches('é').count() * n as usize * 100;
        assert!(out.contains(&format!("[{}, ", xs + es)), "n = {n}: {out}");
        assert!(out.contains(&format!(", {}, true]", text.chars().count())), "n = {n}: {out}");
    }
}

const READS: &str = r#"
cell type Point { variants { Point { x: Int, y: Int, name: String } } }
cell type Box { variants { Box { corner: Point, items: List } } }
cell Reads {
    // a field of a variant with named fields, a sum of Ints, to_float and
    // to_int of numbers: decided by the compiled code, as the interpreter
    on reads(n: Int) [native] {
        let p = Point { x: n, y: n + 1, name: "p" + to_string(n) }
        let b = Box { corner: p, items: [n, n + 1, n + 2] }
        let total = 0
        for i in range(0, 50) { total = total + p.x + b.corner.y + len(b.items) }
        let xs = []
        for i in range(0, 40) { xs.push(i * n) }
        let dot = 0.0
        for i in range(0, len(xs)) { dot = dot + to_float(xs[i]) * to_float(xs[i]) }
        let big = 9223372036854775807
        return [p.x, b.corner.name, b.items[2], total, sum(xs), sum([]), sum([big, 0 - big, n]), sum([big, big, n]),
            sum([1, 2.5]), to_int(dot), to_int(0.0 - 7.9), to_int(n), to_float(n), to_int(1e30), to_float(big)]
    }
    on wrong(n: Int) [native] {
        let p = Point { x: n, y: n + 1, name: "p" }
        if n > 0 { return p.z }
        return sum([n, "two"])
    }
}
"#;

#[test]
fn fields_of_variants_sums_and_conversions_answer_as_interpreted() {
    let dir = std::env::temp_dir().join("soma_native_dyn_reads");
    let _ = std::fs::create_dir_all(&dir);
    std::fs::write(dir.join("d.cell"), READS).unwrap();
    let go = |sig: &str, arg: &str| {
        let o = Command::new(env!("CARGO_BIN_EXE_soma")).args(["run", "d.cell", sig, arg])
            .env("SOMA_NATIVE_CHECK", "1").env("SOMA_NATIVE_STATS", "1").current_dir(&dir).output().expect("failed to run soma");
        (format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), o.status.code())
    };
    let (out, code) = go("reads", "14");
    assert_eq!(code, Some(0), "{out}");
    assert!(!out.contains("[native check]"), "compiled, never handed back, the same answer: {out}");
    assert!(out.contains("\"left_to_interpreter\": 0"), "{out}");
    // the common cases ask nothing of the interpreter; a sum past 64 bits and to_int(1e30) do
    assert!(!out.contains("b:to_float") && !out.contains("\"b:to_int\", \"calls\": 2"), "{out}");
    assert!(out.contains("\"b:sum\", \"calls\": 2"), "only the sum past 64 bits and the one with a Float: {out}");
    assert!(out.contains("[14, \"p14\", 16, 1600, 10920, 0, 14, 18446744073709551628, 3.5, 4025840, -7, 14, 14.0, 1000000000000000019884624838656, 9.223372036854776e18]"), "{out}");
    // an error stays the interpreter's error, with its words
    let (out, code) = go("wrong", "1");
    assert_ne!(code, Some(0), "{out}");
    assert!(out.contains("has no field 'z'"), "{out}");
    let (out, code) = go("wrong", "0");
    assert_ne!(code, Some(0), "{out}");
    assert!(out.contains("sum() needs numbers"), "{out}");
}
