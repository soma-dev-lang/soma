//! The host side of the dynamic native mode (codegen/native_dyn.rs): build
//! and load the library, carry the arguments in and the answer out, and
//! answer what the native code asks (a builtin, an operator, a record).
//!
//! Nothing here decides a result: a call either answers with what the
//! interpreter's own code computed along the way, or reports "not here"
//! (`None`) and the caller interprets the handler.

use std::collections::HashMap;

use super::{Interpreter, Value, VariantValue};
use crate::ast::*;
use crate::interpreter::soma_int::SomaInt;

type EntryFn = unsafe extern "C" fn(*const u8, usize, *mut *const u8, *mut usize) -> i32;
type HostFn = extern "C" fn(*const u8, usize, *const u8, usize, *mut *const u8, *mut usize) -> i32;

/// A handler compiled in the dynamic mode, ready to call.
#[derive(Clone)]
pub struct LoadedDyn {
    #[cfg(not(target_arch = "wasm32"))]
    lib: std::sync::Arc<libloading::Library>,
    entry: EntryFn,
    /// the handler, for the counters
    name: std::sync::Arc<str>,
}

// Safety: the library stays loaded as long as an entry is held; its state
// is per thread (the values are reference-counted without atomics and never
// leave the call that made them).
unsafe impl Send for LoadedDyn {}
unsafe impl Sync for LoadedDyn {}

// ── The wire (see the generated runtime: one encoding, both ways) ────

fn put_u32(out: &mut Vec<u8>, n: usize) { out.extend_from_slice(&(n as u32).to_le_bytes()); }
fn put_str(out: &mut Vec<u8>, s: &str) { put_u32(out, s.len()); out.extend_from_slice(s.as_bytes()); }

/// false: a value native code cannot be handed (a lambda).
fn encode(v: &Value, out: &mut Vec<u8>) -> bool {
    match v {
        Value::Unit => out.push(0),
        Value::Bool(false) => out.push(1),
        Value::Bool(true) => out.push(2),
        Value::Int(si) => match si.to_i64() {
            Some(i) => { out.push(3); out.extend_from_slice(&i.to_le_bytes()); }
            None => { out.push(10); put_str(out, &si.to_string()); }
        },
        Value::Float(f) => { out.push(4); out.extend_from_slice(&f.to_bits().to_le_bytes()); }
        Value::String(s) => { out.push(5); put_str(out, s); }
        Value::List(xs) => {
            out.push(6);
            put_u32(out, xs.len());
            for x in xs.iter() { if !encode(x, out) { return false; } }
        }
        Value::Map(m) => {
            out.push(7);
            put_u32(out, m.len());
            for (k, x) in m.iter() { put_str(out, k); if !encode(x, out) { return false; } }
        }
        Value::Variant { type_name, variant, fields } => {
            out.push(9);
            put_str(out, type_name);
            put_str(out, variant);
            match fields {
                VariantValue::Unit => out.push(0),
                VariantValue::Tuple(xs) => {
                    out.push(1);
                    put_u32(out, xs.len());
                    for x in xs { if !encode(x, out) { return false; } }
                }
                VariantValue::Struct(fs) => {
                    out.push(2);
                    put_u32(out, fs.len());
                    for (k, x) in fs.iter() { put_str(out, k); if !encode(x, out) { return false; } }
                }
            }
        }
        Value::Lambda { .. } | Value::LambdaBlock { .. } => return false,
    }
    true
}

fn get_u32(b: &[u8], p: &mut usize) -> Option<usize> {
    let s = b.get(*p..*p + 4)?;
    *p += 4;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize)
}
fn get_str(b: &[u8], p: &mut usize) -> Option<String> {
    let n = get_u32(b, p)?;
    let s = std::str::from_utf8(b.get(*p..*p + n)?).ok()?.to_string();
    *p += n;
    Some(s)
}
fn get_8(b: &[u8], p: &mut usize) -> Option<[u8; 8]> {
    let mut a = [0u8; 8];
    a.copy_from_slice(b.get(*p..*p + 8)?);
    *p += 8;
    Some(a)
}

fn decode(b: &[u8], p: &mut usize) -> Option<Value> {
    let tag = *b.get(*p)?;
    *p += 1;
    Some(match tag {
        0 => Value::Unit,
        1 => Value::Bool(false),
        2 => Value::Bool(true),
        3 => Value::Int(SomaInt::from_i64(i64::from_le_bytes(get_8(b, p)?))),
        4 => Value::Float(f64::from_bits(u64::from_le_bytes(get_8(b, p)?))),
        5 => Value::String(get_str(b, p)?),
        6 => {
            let n = get_u32(b, p)?;
            let mut xs = Vec::with_capacity(n);
            for _ in 0..n { xs.push(decode(b, p)?); }
            Value::List(xs.into())
        }
        7 => {
            let n = get_u32(b, p)?;
            let mut m = indexmap::IndexMap::with_capacity(n);
            for _ in 0..n { let k = get_str(b, p)?; m.insert(k, decode(b, p)?); }
            Value::Map(m.into())
        }
        9 => {
            let type_name = get_str(b, p)?;
            let variant = get_str(b, p)?;
            let kind = *b.get(*p)?;
            *p += 1;
            let fields = match kind {
                0 => VariantValue::Unit,
                1 => {
                    let n = get_u32(b, p)?;
                    let mut xs = Vec::with_capacity(n);
                    for _ in 0..n { xs.push(decode(b, p)?); }
                    VariantValue::Tuple(xs)
                }
                2 => {
                    let n = get_u32(b, p)?;
                    let mut m = indexmap::IndexMap::with_capacity(n);
                    for _ in 0..n { let k = get_str(b, p)?; m.insert(k, decode(b, p)?); }
                    VariantValue::Struct(m)
                }
                _ => return None,
            };
            Value::Variant { type_name, variant, fields }
        }
        10 => Value::Int(SomaInt::from_rug(get_str(b, p)?.parse::<rug::Integer>().ok()?)),
        _ => return None,
    })
}

// ── What native code asks ────────────────────────────────────────────

thread_local! {
    /// The interpreter (and the cell) of the native call in progress on this thread.
    static CTX: std::cell::Cell<Option<(*mut Interpreter, *const str)>> = const { std::cell::Cell::new(None) };
    static ANSWER: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn answer(interp: &mut Interpreter, cell: &str, op: &str, args: Vec<Value>) -> Option<Value> {
    if let Some(name) = op.strip_prefix("b:") {
        return interp.call_builtin(name, &args, cell)?.ok();
    }
    if let Some(sym) = op.strip_prefix("bin:") {
        let op = match sym { "+" => BinOp::Add, "-" => BinOp::Sub, "*" => BinOp::Mul, "/" => BinOp::Div, "%" => BinOp::Mod, _ => return None };
        return interp.eval_binop(args.first()?, op, args.get(1)?).ok();
    }
    if let Some(sym) = op.strip_prefix("cmp:") {
        let op = match sym { "==" => CmpOp::Eq, "!=" => CmpOp::Ne, "<" => CmpOp::Lt, ">" => CmpOp::Gt, "<=" => CmpOp::Le, ">=" => CmpOp::Ge, _ => return None };
        return interp.eval_cmpop(args.first()?, op, args.get(1)?).ok();
    }
    if let Some(type_name) = op.strip_prefix("rec:") {
        let mut fields = Vec::with_capacity(args.len() / 2);
        let mut it = args.into_iter();
        while let (Some(k), Some(v)) = (it.next(), it.next()) {
            let Value::String(k) = k else { return None };
            fields.push((k, v));
        }
        return interp.build_record(type_name, fields).ok();
    }
    if op == "show" {
        return Some(Value::String(format!("{}", args.first()?)));
    }
    if op == "sortk" {
        let desc = super::builtins::sort_descending("sort_by", args.get(2)).ok()?;
        let (Value::List(items), Value::List(keys)) = (args.first()?, args.get(1)?) else { return None };
        if items.len() != keys.len() { return None; }
        let keyed: Vec<(Value, Value)> = keys.iter().cloned().zip(items.iter().cloned()).collect();
        return super::builtins::sort_keyed(keyed, desc).ok();
    }
    None
}

thread_local! {
    static TEXT_OUT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Operations on plain strings, asked by native code without encoding a
/// value: 1 = regex_match(text, pattern), 2 = regex_replace(text, pattern,
/// replacement) — the builtins' own code. -1: not answered here (an invalid
/// pattern: the general call raises the builtin's error).
extern "C" fn text_cb(op: u32, a: *const u8, a_len: usize, b: *const u8, b_len: usize, c: *const u8, c_len: usize, out: *mut *const u8, out_len: *mut usize) -> i64 {
    let r = std::panic::catch_unwind(|| -> Option<i64> {
        let text = |p: *const u8, n: usize| -> Option<&str> {
            if n == 0 { return Some(""); }
            std::str::from_utf8(unsafe { std::slice::from_raw_parts(p, n) }).ok()
        };
        let (a, b, c) = (text(a, a_len)?, text(b, b_len)?, text(c, c_len)?);
        let rx = super::builtins::string::cached_regex(b).ok()?;
        match op {
            1 => Some(if rx.is_match(a) { 1 } else { 0 }),
            2 => {
                let names: Vec<&str> = rx.capture_names().flatten().collect();
                let rep = super::builtins::string::js_style_replacement(c, rx.captures_len() - 1, &names);
                let done = rx.replace_all(a, rep.as_str()).into_owned();
                TEXT_OUT.with(|o| {
                    let mut o = o.borrow_mut();
                    *o = done;
                    unsafe { *out = o.as_ptr(); *out_len = o.len(); }
                });
                Some(0)
            }
            _ => None,
        }
    });
    match r { Ok(Some(v)) => v, _ => -1 }
}

// ── Counters (`SOMA_NATIVE_STATS=1`) ─────────────────────────────────
// What ran compiled, what was left to the interpreter, and what the
// compiled code asked the interpreter for — counts and time, on stderr at
// the end of `soma run`. Off, the cost is one test of a flag per call.

#[derive(Default)]
struct Stats {
    /// handler -> (calls answered natively, calls left to the interpreter, ns inside)
    handlers: std::collections::BTreeMap<String, (u64, u64, u128)>,
    /// operation asked of the host -> (calls, ns)
    host: std::collections::BTreeMap<String, (u64, u128)>,
}

thread_local! {
    static STATS: std::cell::RefCell<Stats> = std::cell::RefCell::new(Stats::default());
}

pub fn stats_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("SOMA_NATIVE_STATS").is_some())
}

/// The counters of this thread, as JSON lines on stderr.
pub fn stats_report() {
    if !stats_on() { return; }
    STATS.with(|s| {
        let s = s.borrow();
        for (h, (native, left, ns)) in &s.handlers {
            eprintln!("{{\"native\": {:?}, \"calls\": {}, \"left_to_interpreter\": {}, \"ms\": {:.3}}}", h, native, left, *ns as f64 / 1e6);
        }
        let mut host: Vec<_> = s.host.iter().collect();
        host.sort_by(|a, b| b.1.1.cmp(&a.1.1));
        for (op, (calls, ns)) in host {
            eprintln!("{{\"asked_of_interpreter\": {:?}, \"calls\": {}, \"ms\": {:.3}}}", op, calls, *ns as f64 / 1e6);
        }
    });
}

extern "C" fn host_cb(op: *const u8, op_len: usize, args: *const u8, args_len: usize, out: *mut *const u8, out_len: *mut usize) -> i32 {
    let r = std::panic::catch_unwind(|| -> Option<()> {
        let (interp, cell) = CTX.with(|c| c.get())?;
        // Safety: set by `call` below for the duration of the native call,
        // which holds the interpreter and does nothing else with it meanwhile.
        let (interp, cell) = unsafe { (&mut *interp, &*cell) };
        let op = std::str::from_utf8(unsafe { std::slice::from_raw_parts(op, op_len) }).ok()?;
        let bytes = unsafe { std::slice::from_raw_parts(args, args_len) };
        let mut p = 0;
        let n = get_u32(bytes, &mut p)?;
        let mut vals = Vec::with_capacity(n);
        for _ in 0..n { vals.push(decode(bytes, &mut p)?); }
        let started = stats_on().then(std::time::Instant::now);
        let kinds = if started.is_some() { vals.iter().map(|v| super::value_type_name(v)).collect::<Vec<_>>().join(", ") } else { String::new() };
        let v = answer(interp, cell, op, vals);
        if let Some(t) = started {
            // an operator: on what (the cases native code does not decide itself)
            let what = if op.starts_with("cmp:") || op.starts_with("bin:") { format!("{}({})", op, kinds) } else { op.to_string() };
            STATS.with(|s| { let mut s = s.borrow_mut(); let e = s.host.entry(what).or_default(); e.0 += 1; e.1 += t.elapsed().as_nanos(); });
        }
        let v = v?;
        ANSWER.with(|a| {
            let mut a = a.borrow_mut();
            a.clear();
            if !encode(&v, &mut a) { return None; }
            unsafe { *out = a.as_ptr(); *out_len = a.len(); }
            Some(())
        })
    });
    match r { Ok(Some(())) => 0, _ => 1 }
}

/// Run a handler natively. `None`: it did not answer here (a value it
/// cannot carry, a case it leaves to the interpreter) — interpret it.
pub fn call(interp: &mut Interpreter, cell: &str, d: &LoadedDyn, args: &[Value]) -> Option<Value> {
    let mut buf = Vec::with_capacity(256);
    put_u32(&mut buf, args.len());
    for a in args { if !encode(a, &mut buf) { return None; } }
    let mut out: *const u8 = std::ptr::null();
    let mut out_len: usize = 0;
    let prev = CTX.with(|c| c.replace(Some((interp as *mut Interpreter, cell as *const str))));
    let started = stats_on().then(std::time::Instant::now);
    let rc = unsafe { (d.entry)(buf.as_ptr(), buf.len(), &mut out, &mut out_len) };
    CTX.with(|c| c.set(prev));
    if let Some(t) = started {
        STATS.with(|s| {
            let mut s = s.borrow_mut();
            let e = s.handlers.entry(format!("{}.{}", cell, d.name)).or_default();
            if rc == 0 { e.0 += 1 } else { e.1 += 1 }
            e.2 += t.elapsed().as_nanos();
        });
    }
    if rc != 0 || out.is_null() { return None; }
    let bytes = unsafe { std::slice::from_raw_parts(out, out_len) };
    let mut p = 0;
    decode(bytes, &mut p)
}

// ── Build and load ───────────────────────────────────────────────────

/// The `[native]` handlers of the program that the dynamic mode compiles,
/// built (or taken from the cache) and loaded.
#[cfg(target_arch = "wasm32")]
pub fn compile_and_load(_program: &Program) -> Result<HashMap<(String, String), LoadedDyn>, String> {
    Ok(HashMap::new())
}

/// What the code generator decided for one cell of a program whose check
/// is on record: which handlers are of this mode, the library that holds
/// them and the symbol of each entry. Kept beside the pass (`.dyn`), so a
/// later run of the same program does not generate its code again only to
/// find the name of a library it already has — 139 handlers were written
/// out, twenty milliseconds, at every launch.
#[derive(Clone, Default)]
struct Planned { dynamic: Vec<String>, dylib: String, hash: String, entries: Vec<(String, String)> }

thread_local! {
    static PLAN: std::cell::RefCell<Option<Option<HashMap<String, Planned>>>> = const { std::cell::RefCell::new(None) };
}

fn plan() -> Option<HashMap<String, Planned>> {
    PLAN.with(|p| {
        if let Some(known) = &*p.borrow() { return known.clone(); }
        let read = || -> Option<HashMap<String, Planned>> {
            let text = std::fs::read_to_string(crate::commands::check_cache::beside_pass("dyn")?).ok()?;
            let list = |s: &str| -> Vec<String> { s.split(',').filter(|x| !x.is_empty()).map(|x| x.to_string()).collect() };
            let mut cells = HashMap::new();
            let mut lines = text.lines();
            if lines.next()? != "soma dyn plan v1" { return None; }
            for line in lines {
                let f: Vec<&str> = line.split('\t').collect();
                if f.len() != 5 { return None; }
                let entries = list(f[4]).iter().map(|e| e.split_once('=').map(|(h, s)| (h.to_string(), s.to_string()))).collect::<Option<Vec<_>>>()?;
                cells.insert(f[0].to_string(), Planned { dynamic: list(f[1]), dylib: f[2].to_string(), hash: f[3].to_string(), entries });
            }
            Some(cells)
        };
        let known = read();
        *p.borrow_mut() = Some(known.clone());
        known
    })
}

fn forget_plan() { PLAN.with(|p| *p.borrow_mut() = Some(None)); }

/// The handlers of `cell` that are of the dynamic mode.
pub fn dynamic_handlers(cell: &CellDef, program: &Program) -> Vec<String> {
    if let Some(p) = plan().and_then(|p| p.get(&cell.name).cloned()) { return p.dynamic; }
    crate::codegen::native_dyn::split_natives(cell, program).1
}

#[cfg(not(target_arch = "wasm32"))]
fn bind(lib: std::sync::Arc<libloading::Library>, cell: &str, entries: &[(String, String)], result: &mut HashMap<(String, String), LoadedDyn>) -> Result<(), String> {
    unsafe {
        let init: libloading::Symbol<unsafe extern "C" fn(HostFn)> = lib.get(b"_soma_dyn_init")
            .map_err(|e| format!("failed to find symbol '_soma_dyn_init': {}", e))?;
        init(host_cb);
        // (a library built before the text operations has no such symbol)
        type TextFn = extern "C" fn(u32, *const u8, usize, *const u8, usize, *const u8, usize, *mut *const u8, *mut usize) -> i64;
        if let Ok(init_text) = lib.get::<unsafe extern "C" fn(TextFn)>(b"_soma_dyn_init_text") {
            init_text(text_cb);
        }
    }
    for (handler, symbol) in entries {
        let entry = unsafe {
            let sym: libloading::Symbol<EntryFn> = lib.get(symbol.as_bytes())
                .map_err(|err| format!("failed to find symbol '{}': {}", symbol, err))?;
            *sym
        };
        result.insert((cell.to_string(), handler.clone()), LoadedDyn { lib: lib.clone(), entry, name: handler.as_str().into() });
    }
    Ok(())
}

/// The libraries of a program whose plan is on record, loaded as planned.
/// None: no plan, or one that no longer holds (a library gone or not the
/// one recorded) — the code is generated, as on a first run.
#[cfg(not(target_arch = "wasm32"))]
fn load_planned(program: &Program) -> Option<HashMap<(String, String), LoadedDyn>> {
    use super::native_ffi::{cache_dir, open_verified};
    let plan = plan()?;
    let mut result = HashMap::new();
    for cell in &program.cells {
        if !matches!(cell.node.kind, CellKind::Cell | CellKind::Agent) { continue; }
        let p = plan.get(&cell.node.name)?;
        if p.entries.is_empty() { continue; }
        let lib = open_verified(&cache_dir().join(&p.dylib), &p.hash).ok()?;
        bind(std::sync::Arc::new(lib), &cell.node.name, &p.entries, &mut result).ok()?;
        eprintln!("[native] using cached {} for cell '{}'", p.dylib, cell.node.name);
    }
    Some(result)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn compile_and_load(program: &Program) -> Result<HashMap<(String, String), LoadedDyn>, String> {
    use super::native_ffi::{acquire_build_lock, build_dylib, cache_dir, dylib_ext, hash_source, open_verified};
    if let Some(loaded) = load_planned(program) { return Ok(loaded); }
    forget_plan();
    let mut result = HashMap::new();
    let mut planned: Vec<(String, Planned)> = Vec::new();
    for cell in &program.cells {
        if !matches!(cell.node.kind, CellKind::Cell | CellKind::Agent) { continue; }
        let (_, dynamic) = crate::codegen::native_dyn::split_natives(&cell.node, program);
        planned.push((cell.node.name.clone(), Planned { dynamic: dynamic.clone(), ..Default::default() }));
        if dynamic.is_empty() { continue; }
        let outcome = crate::codegen::native_dyn::compile_cell(&cell.node, program, &dynamic);
        let Some(unit) = outcome.unit else { continue };
        let source_hash = hash_source(&unit.source);
        let source = format!("{}\n#[no_mangle]\npub extern \"C\" fn _soma_build_id() -> u64 {{ 0x{}u64 }}\n", unit.source, source_hash);
        let cache = cache_dir();
        let dylib_name = format!("native_dyn_{}_{}.{}", cell.node.name.to_lowercase(), source_hash, dylib_ext());
        let dylib_path = cache.join(&dylib_name);
        let mut loaded = None;
        for attempt in 0..2 {
            let mut from_cache = true;
            if !dylib_path.exists() {
                let _build_lock = acquire_build_lock(&cache)?;
                if !dylib_path.exists() {
                    from_cache = false;
                    build_dylib(&format!("dyn_{}", cell.node.name), unit.compiled.len(), &source, &source_hash, &cache, &dylib_path)?;
                }
            }
            match open_verified(&dylib_path, &source_hash) {
                Ok(lib) => {
                    if from_cache { eprintln!("[native] using cached {} for cell '{}'", dylib_name, cell.node.name); }
                    loaded = Some(lib);
                    break;
                }
                Err(e) if from_cache && attempt == 0 => {
                    eprintln!("[native] cached {} rejected ({}) — rebuilding", dylib_name, e);
                    let _ = std::fs::remove_file(&dylib_path);
                }
                Err(e) => return Err(e),
            }
        }
        let lib = std::sync::Arc::new(loaded.ok_or_else(|| "failed to load native library".to_string())?);
        let entries: Vec<(String, String)> = unit.entries.iter().map(|e| (e.handler.clone(), e.symbol.clone())).collect();
        bind(lib, &cell.node.name, &entries, &mut result)?;
        if let Some((_, p)) = planned.last_mut() { p.dylib = dylib_name; p.hash = source_hash; p.entries = entries; }
    }
    // beside the pass of this program, for its next run
    if let Some(path) = crate::commands::check_cache::beside_pass("dyn") {
        let plain = |s: &str| !s.contains(['\t', '\n', ',', '=']);
        if planned.iter().any(|(_, p)| !p.entries.is_empty()) && planned.iter().all(|(c, p)| plain(c) && p.dynamic.iter().all(|d| plain(d)) && p.entries.iter().all(|(h, s)| plain(h) && plain(s))) {
            let mut text = String::from("soma dyn plan v1\n");
            for (c, p) in &planned {
                text.push_str(&format!("{}\t{}\t{}\t{}\t{}\n", c, p.dynamic.join(","), p.dylib, p.hash,
                    p.entries.iter().map(|(h, s)| format!("{}={}", h, s)).collect::<Vec<_>>().join(",")));
            }
            let _ = std::fs::write(path, text);
        }
    }
    Ok(result)
}
