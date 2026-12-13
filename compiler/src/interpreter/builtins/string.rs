use super::super::{Value, RuntimeError, VariantValue};
use super::json_to_value;
use crate::interpreter::soma_int::SomaInt;

pub fn call_builtin(name: &str, args: &[Value]) -> Option<Result<Value, RuntimeError>> {
    // an absent value is not text: `lowercase(user.email)` on a map with no
    // email gave "null" (a real-looking key), `pad_left(r.id, 8, "0")`
    // "0000null" — as trim, split, replace already refuse ()
    if matches!(name, "lowercase" | "uppercase" | "pad_left" | "pad_right") && matches!(args.first(), Some(Value::Unit)) {
        return Some(Err(RuntimeError::Domain { kind: "type".to_string(), message: format!(
            "{}(): the value is () — an absent value (a missing field or key?) is not text; default it first (`x ?? \"\"`)", name) }));
    }
    match name {
        "concat" => {
            if args.len() >= 2 {
                match (&args[0], &args[1]) {
                    (Value::String(a), Value::String(b)) => {
                        let mut result = String::with_capacity(a.len() + b.len());
                        result.push_str(a);
                        result.push_str(b);
                        Some(Ok(Value::String(result)))
                    }
                    // The explicit list concatenation (numeric `a + b` is
                    // elementwise, so this is how you join two lists).
                    (Value::List(a), Value::List(b)) => {
                        let mut out = a.clone();
                        out.extend(b.iter().cloned());
                        Some(Ok(Value::List(out)))
                    }
                    // a List or () on one side is a mistake, not text:
                    // concat([1, 2], 3) was the String "[1, 2]3"
                    (a, b) if [a, b].iter().any(|v| matches!(v, Value::List(_) | Value::Map(_) | Value::Unit | Value::Variant { .. } | Value::Lambda { .. } | Value::LambdaBlock { .. })) =>
                        Some(Err(RuntimeError::Domain { kind: "type".to_string(), message: format!(
                            "concat(a, b) takes two Strings or two Lists, got {} and {} — append one element with push(xs, x)",
                            crate::interpreter::value_type_name(a), crate::interpreter::value_type_name(b)) })),
                    _ => Some(Ok(Value::String(format!("{}{}", args[0], args[1]))))
                }
            } else {
                // one argument answered it UNCHANGED, so a forgotten second
                // one passed silently with a wrong result; every sibling
                // (split, replace, contains…) refuses a missing argument
                Some(Err(RuntimeError::TypeError(format!(
                    "concat(a, b) joins TWO values, got {} — with one there is nothing to join (`concat(xs, ys)` for lists, `a + b` for strings)",
                    args.len()))))
            }
        }
        "split" => {
            if args.len() >= 2 {
                if let (Value::String(s), Value::String(delim)) = (&args[0], &args[1]) {
                    // an empty delimiter splits into characters (it gave
                    // ["", "a", "b", "c", ""]: every index one too high)
                    if delim.is_empty() {
                        return Some(Ok(Value::List(s.chars().map(|c| Value::String(c.to_string())).collect())));
                    }
                    let parts: Vec<Value> = s.split(delim.as_str())
                        .map(|p| Value::String(p.to_string()))
                        .collect();
                    Some(Ok(Value::List((parts).into())))
                } else {
                    Some(Err(RuntimeError::TypeError("split expects (string, delimiter)".to_string())))
                }
            } else {
                Some(Err(RuntimeError::TypeError("split expects 2 arguments".to_string())))
            }
        }
        "replace" => {
            if args.len() >= 3 {
                if let (Value::String(s), Value::String(old), Value::String(new)) = (&args[0], &args[1], &args[2]) {
                    Some(Ok(Value::String(s.replace(old.as_str(), new.as_str()))))
                } else {
                    Some(Err(RuntimeError::TypeError("replace expects strings".to_string())))
                }
            } else {
                Some(Err(RuntimeError::TypeError("replace expects 3 arguments".to_string())))
            }
        }
        "contains" => {
            if args.len() >= 2 {
                if let (Value::String(haystack), Value::String(needle)) = (&args[0], &args[1]) {
                    Some(Ok(Value::Bool(haystack.contains(needle.as_str()))))
                } else if matches!(args[0], Value::Map(_)) && matches!(args[1], Value::Unit) {
                    // `()` is no key (it matched the entry "null")
                    Some(Ok(Value::Bool(false)))
                } else if matches!(args[0], Value::List(_) | Value::Map(_)) {
                    // list / map membership: collection.rs
                    None
                } else if matches!(args[0], Value::String(_)) {
                    // contains("abc", 1): compare against the text form
                    let Value::String(haystack) = &args[0] else { return None };
                    Some(Ok(Value::Bool(haystack.contains(format!("{}", args[1]).as_str()))))
                } else {
                    Some(Err(RuntimeError::TypeError(format!(
                        "contains(haystack, needle): haystack must be a String, List or Map, got {}",
                        crate::interpreter::value_type_name(&args[0])
                    ))))
                }
            } else {
                Some(Err(RuntimeError::TypeError("contains(string, substring)".to_string())))
            }
        }
        "starts_with" => {
            if args.len() >= 2 {
                if let (Value::String(s), Value::String(prefix)) = (&args[0], &args[1]) {
                    Some(Ok(Value::Bool(s.starts_with(prefix.as_str()))))
                } else {
                    Some(Err(RuntimeError::TypeError("starts_with expects strings".to_string())))
                }
            } else {
                Some(Err(RuntimeError::TypeError("starts_with expects 2 arguments".to_string())))
            }
        }
        "ends_with" => {
            if args.len() >= 2 {
                if let (Value::String(s), Value::String(suffix)) = (&args[0], &args[1]) {
                    Some(Ok(Value::Bool(s.ends_with(suffix.as_str()))))
                } else {
                    Some(Err(RuntimeError::TypeError("ends_with expects strings".to_string())))
                }
            } else {
                Some(Err(RuntimeError::TypeError("ends_with expects 2 arguments".to_string())))
            }
        }
        // "non-strings are stringified first" — and then cased: the
        // stringified form was returned untouched (`uppercase(true)` gave
        // "true"), so the call quietly did nothing
        "lowercase" => {
            args.first().map(|a| {
                let text = match a { Value::String(s) => s.clone(), other => format!("{}", other) };
                Ok(Value::String(text.to_lowercase()))
            })
        }
        "uppercase" => {
            args.first().map(|a| {
                let text = match a { Value::String(s) => s.clone(), other => format!("{}", other) };
                Ok(Value::String(text.to_uppercase()))
            })
        }
        // Same functions the [native] backend compiles to the `regex` crate.
        "regex_count" | "regex_match" | "regex_replace" => {
            let (Some(Value::String(text)), Some(Value::String(pat))) = (args.first(), args.get(1)) else {
                return Some(Err(RuntimeError::TypeError(format!("{}(text: String, pattern: String{})", name, if name == "regex_replace" { ", replacement: String" } else { "" }))));
            };
            // compiled once per pattern (about 12 µs per call went into
            // recompiling the same pattern in a validation loop)
            let rx = match cached_regex(pat) {
                Ok(r) => r,
                Err(e) => return Some(Err(RuntimeError::TypeError(format!("{}: invalid pattern {:?}: {}", name, pat, e)))),
            };
            Some(Ok(match name {
                "regex_count" => Value::Int(SomaInt::from_i64(rx.find_iter(text).count() as i64)),
                "regex_match" => Value::Int(SomaInt::from_i64(if rx.is_match(text) { 1 } else { 0 })),
                _ => {
                    let Some(Value::String(rep)) = args.get(2) else {
                        return Some(Err(RuntimeError::TypeError("regex_replace(text, pattern, replacement)".to_string())));
                    };
                    // `$1` then a letter, digit or `_` is group 1 then that text
                    // (Rust read `$1_v2` as the group named "1_v2": "doc_.txt")
                    Value::String(rx.replace_all(text, js_style_replacement(rep, rx.captures_len() - 1, &rx.capture_names().flatten().collect::<Vec<_>>()).as_str()).into_owned())
                }
            }))
        }
        "read_stdin" => {
            use std::io::Read;
            let mut buf = String::new();
            std::io::stdin().read_to_string(&mut buf).ok();
            Some(Ok(Value::String(buf)))
        }
        "write_str" => {
            use std::io::Write;
            let text = args.first().map(|v| format!("{}", v)).unwrap_or_default();
            let mut out = std::io::stdout();
            out.write_all(text.as_bytes()).ok();
            out.flush().ok();
            Some(Ok(Value::Int(SomaInt::from_i64(text.len() as i64))))
        }
        // ── crypto for authentication (session tokens, password hashes,
        // signed cookies): `random()` is a time-seeded PRNG ──
        // Strings only: a missing token (`()`) became the text "null", so
        // secure_eq("null", tokens.get(unknown_user)) was true
        "sha256" | "hmac_sha256" | "secure_eq" if args.iter().any(|a| !matches!(a, Value::String(_))) => {
            let bad = args.iter().find(|a| !matches!(a, Value::String(_))).unwrap();
            Some(Err(RuntimeError::Domain { kind: "type".to_string(), message: format!("{}() takes Strings, got {} {} — an absent value (`()`) or read_file's `{{error}}` Map (a missing file) is not a secret: require `type_of(t) == \"String\"` where it is loaded, and never interpolate it (`\"{{t}}\"` turns the error into guessable text)", name, crate::interpreter::value_type_name(bad), bad) }))
        }
        "sha256" if args.len() == 1 => {
            use sha2::Digest;
            let data = format!("{}", args[0]);
            Some(Ok(Value::String(hex(&sha2::Sha256::digest(data.as_bytes())))))
        }
        "hmac_sha256" if args.len() == 2 => {
            // `hmac_sha256(secret ?? "", body)`: an empty key signs with
            // nothing — a missing secret, never a choice
            if matches!(&args[0], Value::String(k) if k.is_empty()) {
                return Some(Err(RuntimeError::Domain { kind: "range".to_string(), message: "range: hmac_sha256 with an empty key — the secret is missing (fail closed)".to_string() }));
            }
            use hmac::Mac;
            let mut mac = <hmac::Hmac<sha2::Sha256> as hmac::Mac>::new_from_slice(format!("{}", args[0]).as_bytes()).expect("hmac takes any key");
            mac.update(format!("{}", args[1]).as_bytes());
            Some(Ok(Value::String(hex(&mac.finalize().into_bytes()))))
        }
        "random_token" => {
            let n = match args.first() { Some(Value::Int(i)) => i.to_i64().unwrap_or(-1), None => 32, _ => -1 };
            if !(1..=1024).contains(&n) {
                return Some(Err(RuntimeError::Domain { kind: "range".to_string(), message: "random_token(bytes): 1 to 1024 bytes".to_string() }));
            }
            let mut buf = vec![0u8; n as usize];
            if getrandom::getrandom(&mut buf).is_err() {
                return Some(Err(RuntimeError::Domain { kind: "internal".to_string(), message: "random_token(): the OS random source failed".to_string() }));
            }
            Some(Ok(Value::String(hex(&buf))))
        }
        "secure_eq" if args.len() == 2 => {
            // constant-time: comparing a token with == leaks its prefix by timing
            let (a, b) = (format!("{}", args[0]), format!("{}", args[1]));
            let (a, b) = (a.as_bytes(), b.as_bytes());
            let mut diff = (a.len() ^ b.len()) as u8 | if a.len() != b.len() { 1 } else { 0 };
            for i in 0..a.len().max(b.len()) { diff |= a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0); }
            Some(Ok(Value::Bool(diff == 0)))
        }
        // printf subset: %d %s %f %.Nf %Nd %-Ns %0Nd %%
        "format" if !args.is_empty() => {
            let Value::String(fmt) = &args[0] else {
                return Some(Err(RuntimeError::TypeError("format(fmt: String, args...) — the first argument is the format".to_string())));
            };
            Some(printf_subset(fmt, &args[1..]))
        }
        // strings.Fields: split on any run of whitespace, no empty pieces
        "fields" => {
            args.first().map(|arg| match arg {
                Value::String(s) => Ok(Value::List(s.split_whitespace().map(|w| Value::String(w.to_string())).collect())),
                other => Err(RuntimeError::TypeError(format!("fields(s: String) -> List<String>, got {}", super::super::value_type_name(other)))),
            })
        }
        "trim" if args.len() == 2 => {
            // trim(s, chars): strip any of `chars` from both ends
            match (&args[0], &args[1]) {
                (Value::String(s), Value::String(set)) => {
                    let cs: Vec<char> = set.chars().collect();
                    Some(Ok(Value::String(s.trim_matches(|c| cs.contains(&c)).to_string())))
                }
                _ => Some(Err(RuntimeError::TypeError("trim(s: String, chars: String) -> String".to_string()))),
            }
        }
        "trim" => {
            args.first().map(|arg| {
                if let Value::String(s) = arg {
                    Ok(Value::String(s.trim().to_string()))
                } else {
                    Err(RuntimeError::TypeError("trim expects a string".to_string()))
                }
            })
        }
        "index_of" => {
            if args.len() >= 2 {
                if let (Value::String(s), Value::String(sub)) = (&args[0], &args[1]) {
                    Some(Ok(match s.find(sub.as_str()) {
                        Some(byte_pos) => {
                            // Convert byte offset to char offset
                            let char_pos = s[..byte_pos].chars().count();
                            Value::Int(SomaInt::from_i64(char_pos as i64))
                        }
                        None => Value::Int(SomaInt::from_i64(-1)),
                    }))
                } else if let Value::List(xs) = &args[0] {
                    // position of the first element equal to x (-1 if absent)
                    // — on a list it answered -1 for everything
                    let pos = xs.iter().position(|v| crate::interpreter::deep_equal(v, &args[1]));
                    Some(Ok(Value::Int(SomaInt::from_i64(pos.map_or(-1, |p| p as i64)))))
                } else {
                    Some(Err(RuntimeError::TypeError(format!("index_of(s: String, sub: String) or index_of(xs: List, x) — got {} as the first argument", crate::interpreter::value_type_name(&args[0])))))
                }
            } else {
                Some(Err(RuntimeError::TypeError("index_of(string, substring)".to_string())))
            }
        }
        "substring" => {
            if args.len() >= 3 {
                if let (Value::String(s), Value::Int(start_si), Value::Int(end_si)) = (&args[0], &args[1], &args[2]) {
                    let start = start_si.to_i64().unwrap_or(0).max(0) as usize;
                    let char_count = s.chars().count();
                    let end = end_si.to_i64().unwrap_or(0).clamp(0, char_count as i64) as usize;
                    let result: String = s.chars().skip(start).take(end.saturating_sub(start)).collect();
                    Some(Ok(Value::String(result)))
                } else {
                    // `substring("hello", 1.5, 3)` / `substring(12345, 1, 3)`
                    // answered () where nth / pad_left raise
                    Some(Err(RuntimeError::Domain { kind: "type".to_string(), message: format!(
                        "type: substring(s: String, start: Int, end: Int), got {}, {}, {}",
                        crate::interpreter::value_type_name(&args[0]), crate::interpreter::value_type_name(&args[1]), crate::interpreter::value_type_name(&args[2])) }))
                }
            } else {
                Some(Err(RuntimeError::TypeError("substring(string, start, end)".to_string())))
            }
        }
        "len" => {
            args.first().map(|arg| match arg {
                Value::String(s) => Ok(Value::Int(SomaInt::from_i64(s.chars().count() as i64))),
                Value::List(items) => Ok(Value::Int(SomaInt::from_i64(items.len() as i64))),
                Value::Map(entries) => Ok(Value::Int(SomaInt::from_i64(entries.len() as i64))),
                _ => Err(RuntimeError::TypeError("len expects a string, list, or map".to_string())),
            })
        }
        "to_string" => {
            args.first().map(|arg| Ok(Value::String(format!("{}", arg))))
        }
        "to_int" => {
            // a Float outside i64 (1e19, inf, NaN) used to saturate silently
            let float_to_int = |n: f64| -> Result<Value, RuntimeError> {
                if !n.is_finite() {
                    return Err(RuntimeError::Domain {
                        kind: "range".to_string(),
                        message: format!("to_int({}) has no integer value — keep it a Float", n),
                    });
                }
                // truncation toward zero, BigInt-exact beyond i64 (to_int(1e20) raised)
                if n.abs() >= 9.223372036854775e18 {
                    return Ok(Value::Int(SomaInt::from_rug(rug::Integer::from_f64(n.trunc()).unwrap())));
                }
                Ok(Value::Int(SomaInt::from_i64(n as i64)))
            };
            args.first().map(|arg| match arg {
                Value::Int(si) => Ok(Value::Int(si.clone())),
                Value::Float(n) => float_to_int(*n),
                // the Int size cap holds for parsed text too (~5.05M digits)
                Value::String(s) if s.trim().trim_start_matches(['-', '+']).len() > 5_050_446 =>
                    Err(RuntimeError::Domain { kind: "range".to_string(), message: format!("range: to_int of {} characters is past the Int limit of {} bits", s.len(), SomaInt::MAX_BITS) }),
                Value::String(s) => {
                    let t = s.trim();
                    if let Ok(n) = t.parse::<i64>() {
                        Ok(Value::Int(SomaInt::from_i64(n)))
                    } else if let Some(big) = parse_int_text(t) {
                        // integers beyond i64 stay exact instead of clamping
                        Ok(Value::Int(SomaInt::from_rug(big)))
                    } else if let Some(r) = trunc_decimal_text(t) {
                        // "9223372036854775807.5" went through f64 and came
                        // back as …808: the digits are truncated exactly
                        r.map(|i| Value::Int(SomaInt::from_rug(i)))
                    } else if let Ok(f) = t.parse::<f64>() {
                        // "inf" / "NaN": no integer value
                        float_to_int(f)
                    } else {
                        Ok(Value::Unit)
                    }
                },
                Value::Bool(b) => Ok(Value::Int(SomaInt::from_i64(if *b { 1 } else { 0 }))),
                _ => Ok(Value::Unit),
            })
        }
        "to_float" => {
            args.first().map(|arg| match arg {
                Value::Float(n) => Ok(Value::Float(*n)),
                // past the Float range an Int became `inf`, silently
                Value::Int(si) => { let f = si.to_f64(); if f.is_finite() { Ok(Value::Float(f)) } else {
                    Err(RuntimeError::Domain { kind: "range".to_string(), message: "range: to_float: this Int is past the Float range (~1.8e308)".to_string() }) } }
                // surrounding whitespace is allowed, as to_int allows it: a
                // line read with its "\n" gave () where to_int gave the Int
                Value::String(s) => {
                    if let Some(f) = parse_float_text(s.trim()) {
                        // "1e400" is past the Float range (it was inf), as
                        // to_float of such an Int and the literal are refused
                        if f.is_infinite() && !s.to_ascii_lowercase().contains("inf") {
                            return Err(RuntimeError::Domain { kind: "range".to_string(), message: format!("range: to_float(\"{}\"): past the Float range (~1.8e308)", s.trim()) });
                        }
                        Ok(Value::Float(f))
                    } else {
                        Ok(Value::Unit)
                    }
                },
                // to_int(true) is 1; to_float(true) answered ()
                Value::Bool(b) => Ok(Value::Float(if *b { 1.0 } else { 0.0 })),
                _ => Ok(Value::Unit),
            })
        }
        "to_json" => {
            args.first().map(|arg| {
                // a function has no JSON form (it was the text "<lambda(x)>",
                // which from_json reads back as a String)
                fn has_fn(v: &Value) -> bool {
                    match v {
                        // (a response's marker is not the program's function)
                        Value::Lambda { param, .. } => param != crate::interpreter::HTTP_MARK,
                        Value::LambdaBlock { .. } => true,
                        Value::List(xs) => xs.iter().any(has_fn),
                        Value::Map(m) => m.values().any(has_fn),
                        other => super::pipeline::row_fields(other).map_or(false, |m| m.values().any(has_fn)),
                    }
                }
                if has_fn(arg) {
                    return Err(RuntimeError::Domain { kind: "type".to_string(), message: "to_json: the value holds a function, which has no JSON form".to_string() });
                }
                let mut out = String::new();
                write_json(arg, &mut out);
                Ok(Value::String(out))
            })
        }
        // pad_left("7", 4, "0") = "0007"; pad_right("ab", 4) = "ab  "
        "pad_left" | "pad_right" if args.len() >= 2 => {
            let text = format!("{}", args[0]);
            let width = match &args[1] {
                Value::Int(i) => i.to_i64().unwrap_or(0).max(0) as usize,
                _ => return Some(Err(RuntimeError::TypeError(format!("{name}(s, width, fill?): width must be an Int")))),
            };
            // the fill is text: `pad_right("a", 3, ())` gave "anu", a Map its JSON
            let fill = match args.get(2) {
                None => " ".to_string(),
                Some(Value::String(f)) if !f.is_empty() => f.clone(),
                Some(Value::String(_)) => " ".to_string(),
                Some(other) => return Some(Err(RuntimeError::Domain { kind: "type".to_string(), message: format!(
                    "{name}(s, width, fill?): the fill is a String, got {} {}", crate::interpreter::value_type_name(other), other) })),
            };
            let have = text.chars().count();
            // one request asking for pad_left("x", 2^62) aborted the process
            if width > crate::interpreter::MAX_BUILT_LEN {
                return Some(Err(RuntimeError::Domain { kind: "range".to_string(), message: format!("{name}(): width {width} is past the limit of {} characters", crate::interpreter::MAX_BUILT_LEN) }));
            }
            if have >= width {
                return Some(Ok(Value::String(text)));
            }
            let pad: String = fill.chars().cycle().take(width - have).collect();
            Some(Ok(Value::String(if name == "pad_left" { format!("{pad}{text}") } else { format!("{text}{pad}") })))
        }
        "from_json" => {
            args.first().map(|arg| {
                match arg {
                    // invalid JSON raises (kind "json") — it used to come back
                    // as the input string, so `try { from_json(s) }` never failed
                    Value::String(s) if serde_json::from_str::<serde_json::Value>(s).is_err() => {
                        let shown: String = s.chars().take(60).collect();
                        // valid JSON nested past the parser's depth limit (to_json
                        // of a 1000-deep list) was "not valid JSON"
                        let deep = serde_json::from_str::<serde_json::Value>(s).err().map_or(false, |e| e.to_string().contains("recursion limit"));
                        Err(RuntimeError::Domain {
                            kind: "json".to_string(),
                            message: if deep { "json: the text nests more than 128 levels deep (the reader's limit)".to_string() } else { format!("json: not valid JSON: {}", shown) },
                        })
                    }
                    // `1e400` read as Float inf (greater than every number,
                    // written back as null) — refused as HTTP bodies are
                    Value::String(s) if serde_json::from_str::<serde_json::Value>(s).map_or(false, |v| json_has_inf(&v)) => Err(RuntimeError::Domain { kind: "json".to_string(), message: "json: a number beyond the Float range (it would read as inf)".to_string() }),
                    Value::String(s) => Ok(json_to_value(s)),
                    Value::Map(_) | Value::List(_) => Ok(arg.clone()),
                    Value::Unit => Ok(Value::Unit),
                    // a number or a Bool is already its JSON value (it came
                    // back as its text: from_json(5) == "5")
                    other => Ok(other.clone()),
                }
            })
        }
        "type_of" => {
            args.first().map(|arg| {
                let t = match arg {
                    Value::Int(_) => "Int",
                    Value::Float(_) => "Float",
                    Value::String(_) => "String",
                    Value::Bool(_) => "Bool",
                    Value::List(_) => "List",
                    Value::Map(_) => "Map",
                    Value::Lambda { .. } | Value::LambdaBlock { .. } => "Function", // as documented (and as errors name it)
                    Value::Variant { .. } => "Variant",
                    Value::Unit => "Unit",
                };
                Ok(Value::String(t.to_string()))
            })
        }
        "escape_html" => {
            if let Some(Value::String(s)) = args.first() {
                let escaped = s
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
                    .replace('"', "&quot;")
                    .replace('\'', "&#39;");
                Some(Ok(Value::String(escaped)))
            } else {
                Some(Err(RuntimeError::TypeError("escape_html(string)".to_string())))
            }
        }
        _ => None,
    }
}

/// Serialize a Value as valid JSON. Unlike Display formatting, this escapes
/// strings properly and maps NaN/inf (which JSON cannot represent) to null.
/// BigInts are written as bare arbitrary-precision numbers.
/// The JSON `to_json` writes (used by `soma serve` for response bodies).
pub fn to_json_string(v: &Value) -> String {
    let mut out = String::new();
    write_json_with(v, &mut out, false);
    out
}

/// Same JSON, laid out like the interpreter's Display (`{"k": v}`, `[a, b]`)
/// — what `soma run` prints.
pub fn to_json_string_spaced(v: &Value) -> String {
    let mut out = String::new();
    write_json_with(v, &mut out, true);
    out
}

fn write_json(v: &Value, out: &mut String) { write_json_with(v, out, false) }

fn write_json_with(v: &Value, out: &mut String, spaced: bool) {
    let sep = if spaced { ", " } else { "," };
    let colon = if spaced { ": " } else { ":" };
    match v {
        Value::Unit => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(si) => out.push_str(&si.to_string()),
        Value::Float(f) => {
            if f.is_finite() {
                out.push_str(&format!("{:?}", f));
            } else {
                out.push_str("null");
            }
        }
        // `</script>` / `<!--` inside a string closed the <script> block a
        // page embedded the JSON in: `<\/` and `\u003c!--` are the same JSON
        Value::String(s) => {
            let j = serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string());
            if j.contains("</") || j.contains("<!--") {
                out.push_str(&j.replace("</", "<\\/").replace("<!--", "\\u003c!--"));
            } else {
                out.push_str(&j);
            }
        }
        Value::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 { out.push_str(sep); }
                write_json_with(item, out, spaced);
            }
            out.push(']');
        }
        Value::Map(entries) => {
            out.push('{');
            // the HTTP-response mark is not data
            for (i, (k, val)) in entries.iter().filter(|(k, v)| !(k.as_str() == "_response" && matches!(v, Value::Lambda { param, .. } if param == crate::interpreter::HTTP_MARK))).enumerate() {
                if i > 0 { out.push_str(sep); }
                out.push_str(&serde_json::to_string(k).unwrap_or_else(|_| "\"\"".to_string()));
                out.push_str(colon);
                write_json_with(val, out, spaced);
            }
            out.push('}');
        }
        // a variant is a tagged object (it used to be its Display text as a
        // JSON string, which from_json could not bring back)
        Value::Variant { type_name, variant, fields } => {
            out.push_str("{\"_type\""); out.push_str(colon);
            out.push_str(&serde_json::to_string(type_name).unwrap_or_default());
            out.push_str(sep); out.push_str("\"_variant\""); out.push_str(colon);
            out.push_str(&serde_json::to_string(variant).unwrap_or_default());
            match fields {
                VariantValue::Unit => {}
                VariantValue::Tuple(items) => {
                    out.push_str(sep); out.push_str("\"_values\""); out.push_str(colon);
                    write_json_with(&Value::List((items.clone()).into()), out, spaced);
                }
                VariantValue::Struct(entries) => {
                    for (k, val) in entries {
                        out.push_str(sep);
                        out.push_str(&serde_json::to_string(k).unwrap_or_else(|_| "\"\"".to_string()));
                        out.push_str(colon);
                        write_json_with(val, out, spaced);
                    }
                }
            }
            out.push('}');
        }
        other => out.push_str(&serde_json::to_string(&format!("{}", other)).unwrap_or_else(|_| "\"\"".to_string())),
    }
}

/// `%[-0][width][.prec](d|s|f|%)`; other letters are an error naming them.
fn printf_subset(fmt: &str, args: &[Value]) -> Result<Value, RuntimeError> {
    let chars: Vec<char> = fmt.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut next = 0usize;
    while i < chars.len() {
        if chars[i] != '%' { out.push(chars[i]); i += 1; continue; }
        i += 1;
        if i < chars.len() && chars[i] == '%' { out.push('%'); i += 1; continue; }
        let mut left = false; let mut zero = false;
        while i < chars.len() && (chars[i] == '-' || chars[i] == '0') {
            if chars[i] == '-' { left = true } else { zero = true }
            i += 1;
        }
        let mut width = String::new();
        while i < chars.len() && chars[i].is_ascii_digit() { width.push(chars[i]); i += 1; }
        let mut prec: Option<usize> = None;
        if i < chars.len() && chars[i] == '.' {
            i += 1;
            let mut p = String::new();
            while i < chars.len() && chars[i].is_ascii_digit() { p.push(chars[i]); i += 1; }
            prec = Some(if p.is_empty() { 0 } else { p.parse().unwrap_or(usize::MAX) });
        }
        let Some(&conv) = chars.get(i) else {
            return Err(RuntimeError::TypeError("format(): the format ends inside a % directive".to_string()));
        };
        i += 1;
        let arg = args.get(next).cloned().ok_or_else(|| RuntimeError::TypeError(format!(
            "format(): directive %{} needs argument {} but only {} were given", conv, next + 1, args.len())))?;
        next += 1;
        let w: usize = if width.is_empty() { 0 } else { width.parse().unwrap_or(usize::MAX) };
        // %.Nf past Rust's formatting limit panicked past every `try`
        if (conv == 'f' || conv == 'e') && prec.map_or(false, |p| p > 1000) {
            return Err(RuntimeError::Domain { kind: "range".to_string(), message: "format(): %.Nf takes at most 1000 decimals".to_string() });
        }
        if w > crate::interpreter::MAX_BUILT_LEN || prec.map_or(false, |p| p > crate::interpreter::MAX_BUILT_LEN) {
            return Err(RuntimeError::Domain { kind: "range".to_string(), message: format!("format(): a width or precision past {} characters", crate::interpreter::MAX_BUILT_LEN) });
        }
        let body = match conv {
            'd' => {
                let digits = match &arg {
                    Value::Int(n) => n.to_string(),
                    // an infinite / NaN Float has no integer (it printed i64::MAX)
                    Value::Float(f) if !f.is_finite() => return Err(RuntimeError::Domain { kind: "range".to_string(), message: format!("format(): %d of {} — it has no integer value", f) }),
                    // a whole Float prints its digits; a fraction is refused
                    // (`format("%d", 10 / 4)` printed "2")
                    Value::Float(f) if f.fract() == 0.0 => rug::Integer::from_f64(*f).map(|i| i.to_string()).unwrap_or_default(),
                    Value::Float(f) => return Err(RuntimeError::Domain { kind: "type".to_string(), message: format!("format(): %d of {} — it has a fraction: round it first (round(x)) or use %f", f) }),
                    other => return Err(RuntimeError::TypeError(format!("format(): %d needs an Int, got {}", super::super::value_type_name(other)))),
                };
                // `%.3d`: at least that many digits, as in C (the precision
                // was read and dropped: format("%.3d", 7) gave "7")
                match prec {
                    Some(p) => {
                        let (sign, d) = match digits.strip_prefix('-') { Some(d) => ("-", d), None => ("", digits.as_str()) };
                        format!("{}{}{}", sign, "0".repeat(p.saturating_sub(d.len())), d)
                    }
                    None => digits,
                }
            }
            // an Int is exact: its digits, then `.000…` (a BigInt went
            // through a Float: 123456789012345678901234567890 printed …877719597056)
            'f' if matches!(arg, Value::Int(_)) => {
                let Value::Int(n) = &arg else { unreachable!() };
                let p = prec.unwrap_or(6);
                if p == 0 { n.to_string() } else { format!("{}.{}", n, "0".repeat(p)) }
            }
            'f' => {
                let x = match &arg { Value::Float(f) => *f, Value::Int(n) => n.to_f64(), other => return Err(RuntimeError::TypeError(format!("format(): %f needs a number, got {}", super::super::value_type_name(other)))) };
                super::math::fixed_string(x, prec.unwrap_or(6))
            }
            // scientific notation, C-style: format("%.3e", 6.02214076e23) = "6.022e+23"
            // an Int past the Float range: scientific notation from its digits
            // (it printed "inf" where %f printed the exact digits)
            'e' if matches!(&arg, Value::Int(n) if !n.to_f64().is_finite()) => {
                let Value::Int(n) = &arg else { unreachable!() };
                let r = n.to_rug();
                let neg = r < 0;
                let digits = r.abs().to_string();
                let p = prec.unwrap_or(6);
                let keep = (p + 1).min(digits.len());
                let mut mant: rug::Integer = digits[..keep].parse().unwrap_or_default();
                let mut exp = digits.len() - 1;
                // round half up on the first dropped digit
                if digits.len() > keep && digits.as_bytes()[keep] >= b'5' { mant += 1; }
                let mut m = mant.to_string();
                if m.len() > keep { m.pop(); exp += 1; }
                while m.len() < p + 1 { m.push('0'); }
                let (a, b) = m.split_at(1);
                format!("{}{}{}e+{:02}", if neg { "-" } else { "" }, a, if p > 0 { format!(".{}", b) } else { String::new() }, exp)
            }
            'e' => {
                let x = match &arg { Value::Float(f) => *f, Value::Int(n) => n.to_f64(), other => return Err(RuntimeError::TypeError(format!("format(): %e needs a number, got {}", super::super::value_type_name(other)))) };
                if !x.is_finite() { format!("{}", x) } else {
                    let t = format!("{:.*e}", prec.unwrap_or(6), x);
                    match t.split_once('e') {
                        Some((m, e)) => {
                            let ev: i32 = e.parse().unwrap_or(0);
                            format!("{}e{}{:02}", m, if ev < 0 { '-' } else { '+' }, ev.abs())
                        }
                        None => t,
                    }
                }
            }
            's' => {
                let t = format!("{}", arg);
                match prec { Some(p) => t.chars().take(p).collect(), None => t }
            }
            other => return Err(RuntimeError::TypeError(format!("format(): unsupported directive %{} (supported: %d %s %f %e %.Nf %.Ne, widths, - and 0 flags)", other))),
        };
        let len = body.chars().count();
        if len >= w { out.push_str(&body); continue; }
        let pad = w - len;
        if left {
            out.push_str(&body); out.push_str(&" ".repeat(pad));
        // inf / NaN pad with spaces, as in C ("00000inf")
        } else if zero && conv != 's' && body.trim_start_matches('-').starts_with(|c: char| c.is_ascii_digit()) {
            let (sign, digits) = if body.starts_with('-') { ("-", &body[1..]) } else { ("", body.as_str()) };
            out.push_str(sign); out.push_str(&"0".repeat(pad)); out.push_str(digits);
        } else {
            out.push_str(&" ".repeat(pad)); out.push_str(&body);
        }
    }
    Ok(Value::String(out))
}

thread_local! {
    static REGEX_CACHE: std::cell::RefCell<std::collections::HashMap<String, std::rc::Rc<regex::Regex>>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// The compiled pattern, shared: a clone of a `Regex` starts with an empty
/// matcher cache, and rebuilding that cache at every call cost more than
/// the match itself.
pub(crate) fn cached_regex(pat: &str) -> Result<std::rc::Rc<regex::Regex>, regex::Error> {
    if let Some(r) = REGEX_CACHE.with(|c| c.borrow().get(pat).cloned()) { return Ok(r); }
    let r = std::rc::Rc::new(regex::Regex::new(pat)?);
    REGEX_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= 256 { c.clear(); }
        c.insert(pat.to_string(), r.clone());
    });
    Ok(r)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

/// A JSON number beyond the Float range (`1e400`), anywhere in `v`: it
/// would read as inf. With serde_json's arbitrary_precision, as_f64() did
/// not report it — the number's text is parsed.
pub fn json_has_inf(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::Number(n) => {
            let t = n.to_string();
            (t.contains('e') || t.contains('E') || t.contains('.')) && t.parse::<f64>().map_or(false, |f| !f.is_finite())
        }
        serde_json::Value::Array(xs) => xs.iter().any(json_has_inf),
        serde_json::Value::Object(m) => m.values().any(json_has_inf),
        _ => false,
    }
}

/// Integer text as the language writes it: an optional `-` or `+`, then
/// ASCII digits only. rug's parser also skips spaces and `_` inside the
/// digits ("1 2" read as 12).
pub fn is_int_text(s: &str) -> bool {
    let d = s.strip_prefix('-').or_else(|| s.strip_prefix('+')).unwrap_or(s);
    !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())
}

/// `1_000` as the literal syntax writes it: each `_` between two digits.
/// The text without them, or None ("_1", "1__0", "1_").
fn without_digit_separators(t: &str) -> Option<String> {
    if !t.contains('_') { return Some(t.to_string()); }
    let b = t.as_bytes();
    for (i, c) in b.iter().enumerate() {
        if *c == b'_' && !(i > 0 && b[i - 1].is_ascii_digit() && b.get(i + 1).map_or(false, |n| n.is_ascii_digit())) {
            return None;
        }
    }
    Some(t.replace('_', ""))
}

/// A whole number written as text (`-12`, `+7`, `1_000`), exact at any
/// size. rug's own parser also took "1 2" as 12.
pub fn parse_int_text(t: &str) -> Option<rug::Integer> {
    let t = without_digit_separators(t)?;
    if !is_int_text(&t) { return None; }
    t.trim_start_matches('+').parse::<rug::Integer>().ok()
}

/// A Float written as text, digit separators allowed (`1_000.5`).
pub fn parse_float_text(t: &str) -> Option<f64> {
    without_digit_separators(t)?.parse::<f64>().ok()
}

/// A decimal number as text (`12.5`, `-3.`, `.5`, `1.25e3`), truncated
/// toward zero exactly from its digits. None when it is not that syntax.
pub fn trunc_decimal_text(t: &str) -> Option<Result<rug::Integer, RuntimeError>> {
    let owned = without_digit_separators(t)?;
    let t = owned.as_str();
    let (neg, body) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let (mant, exp) = match body.find(['e', 'E']) {
        Some(i) => (&body[..i], Some(&body[i + 1..])),
        None => (body, None),
    };
    let (ip, fp) = match mant.find('.') { Some(i) => (&mant[..i], &mant[i + 1..]), None => (mant, "") };
    if ip.is_empty() && fp.is_empty() { return None; }
    if !ip.bytes().all(|b| b.is_ascii_digit()) || !fp.bytes().all(|b| b.is_ascii_digit()) { return None; }
    let exp: i64 = match exp {
        Some(e) if is_int_text(e) => match e.trim_start_matches('+').parse::<i64>() { Ok(v) => v, Err(_) => return Some(Err(range_err())) },
        Some(_) => return None,
        None => 0,
    };
    let digits = format!("{}{}", ip, fp);
    let point = ip.len() as i64 + exp;
    if point <= 0 { return Some(Ok(rug::Integer::new())); }
    if point > 5_050_446 { return Some(Err(range_err())); }
    let point = point as usize;
    let int_digits: String = if point <= digits.len() { digits[..point].to_string() } else { format!("{}{}", digits, "0".repeat(point - digits.len())) };
    let mut v = int_digits.parse::<rug::Integer>().unwrap_or_default();
    if neg { v = -v; }
    Some(Ok(v))
}

fn range_err() -> RuntimeError {
    RuntimeError::Domain { kind: "range".to_string(), message: format!("range: to_int: the number is past the Int limit of {} bits", SomaInt::MAX_BITS) }
}

/// A replacement where `$N` is group N whatever follows it.
pub fn js_style_replacement(rep: &str, groups: usize, names: &[&str]) -> String {
    let b: Vec<char> = rep.chars().collect();
    let mut out = String::with_capacity(rep.len() + 8);
    let mut i = 0;
    while i < b.len() {
        if b[i] == '$' && i + 1 < b.len() && b[i + 1].is_ascii_digit() {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_digit() { j += 1; }
            let digits: String = b[i + 1..j].iter().collect();
            // the longest prefix that names a group (`$12` with one group is
            // group 1 then "2"); none: the text itself, as JavaScript does
            let mut k = digits.len();
            while k > 0 && digits[..k].parse::<usize>().map_or(true, |n| n > groups) { k -= 1; }
            if k == 0 { out.push_str("$$"); out.push_str(&digits); } else { out.push_str(&format!("${{{}}}{}", &digits[..k], &digits[k..])); }
            i = j;
        } else if b[i] == '$' && i + 1 < b.len() && (b[i + 1].is_ascii_alphabetic() || b[i + 1] == '_') {
            // `$name`: the longest prefix that names a group (`$y_x` is
            // group y then "_x"); none: the text (`$USD` was deleted)
            let mut j = i + 1;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == '_') { j += 1; }
            let word: String = b[i + 1..j].iter().collect();
            let mut k = word.len();
            while k > 0 && !names.contains(&&word[..k]) { k -= 1; }
            if k == 0 { out.push_str("$$"); out.push_str(&word); } else { out.push_str(&format!("${{{}}}{}", &word[..k], &word[k..])); }
            i = j;
        } else if b[i] == '$' && i + 1 < b.len() && b[i + 1] == '{' {
            // `${1}` / `${name}` for a group that exists; any other brace
            // (`${5}` with one group, `${USD}`) is text, not deleted
            let close = b[i + 2..].iter().position(|&c| c == '}').map(|p| i + 2 + p);
            let inner: Option<String> = close.map(|c| b[i + 2..c].iter().collect());
            let known = inner.as_deref().map_or(false, |w| match w.parse::<usize>() {
                Ok(n) => n <= groups,
                Err(_) => names.contains(&w),
            });
            match (known, close) {
                (true, Some(c)) => { out.extend(&b[i..=c]); i = c + 1; }
                _ => { out.push_str("$$"); i += 1; }
            }
        } else if b[i] == '$' && i + 1 < b.len() && b[i + 1] == '$' {
            out.push_str("$$");
            i += 2;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}
