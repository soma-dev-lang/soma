//! Compile [native] handlers to shared libraries and load them via FFI.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::ast::*;
use crate::checker::native::{check_native_handler, NativeSiblings};
use crate::codegen::native::{self, NativeHandler, NativeSig, NativeType};

/// In the browser (wasm32) there is no dynamic library to load: the same
/// names, and every load answers that native code is not available there.
/// A `[native]` handler then runs interpreted, as it does when no Rust
/// toolchain is installed.
#[cfg(target_arch = "wasm32")]
mod libloading {
    pub const UNAVAILABLE: &str = "native code is not available in WebAssembly";
    pub struct Library;
    impl Library {
        pub unsafe fn new<P>(_path: P) -> Result<Library, String> {
            Err(UNAVAILABLE.to_string())
        }
        pub unsafe fn get<T>(&self, _symbol: &[u8]) -> Result<Symbol<T>, String> {
            Err(UNAVAILABLE.to_string())
        }
    }
    /// Never built: `Library::get` always fails.
    pub struct Symbol<T>(std::marker::PhantomData<T>, std::convert::Infallible);
    impl<T> std::ops::Deref for Symbol<T> {
        type Target = T;
        fn deref(&self) -> &T {
            match self.1 {}
        }
    }
}

/// A loaded native function, ready to call.
#[derive(Clone)]
pub struct LoadedNative {
    /// Keep the library alive as long as the function pointer is in use
    pub lib: Option<std::sync::Arc<libloading::Library>>,
    pub sig: NativeSig,
    /// Raw function pointer — we'll transmute based on sig at call time
    pub fn_ptr: *const (),
    /// The handler was compiled in the dynamic mode (lists, maps, strings:
    /// codegen/native_dyn.rs): this entry is the one to call, `sig` and
    /// `fn_ptr` are unused.
    pub dynamic: Option<super::native_dyn_ffi::LoadedDyn>,
    /// The two questions asked of the library after every call (was an
    /// Int / Int inexact, is an error parked), found once when it is
    /// loaded: looking a symbol up by name at each call cost a
    /// microsecond, most of a short handler's call.
    pub div_inexact_take: Option<unsafe extern "C" fn() -> i64>,
    pub error_len: Option<unsafe extern "C" fn() -> i64>,
    /// …and the ones every call through the shared buffer asks for.
    pub clear_args: Option<unsafe extern "C" fn()>,
    pub push_i64: Option<unsafe extern "C" fn(i64)>,
    pub push_bigint: Option<unsafe extern "C" fn(*const u8, i64)>,
    pub push_string: Option<unsafe extern "C" fn(*const u8, i64)>,
    pub result_clear: Option<unsafe extern "C" fn()>,
}

// Safety: we control the lifecycle — library stays alive, function is extern "C"
unsafe impl Send for LoadedNative {}
unsafe impl Sync for LoadedNative {}

/// Cache directory for compiled native dylibs
pub(crate) fn cache_dir() -> PathBuf {
    let dir = PathBuf::from(".soma_cache/native");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Hash the Rust source to use as cache key
pub(crate) fn hash_source(source: &str) -> String {
    // Simple FNV-1a hash
    let mut h: u64 = 0xcbf29ce484222325;
    for b in source.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", h)
}

/// Shared library extension for the current platform
pub(crate) fn dylib_ext() -> &'static str {
    if cfg!(target_os = "macos") {
        "dylib"
    } else if cfg!(target_os = "windows") {
        "dll"
    } else {
        "so"
    }
}

/// Scan a program for [native] handlers, validate, codegen, compile, and load them.
/// Returns a map from (cell_name, signal_name) → LoadedNative.
pub fn compile_and_load_natives(program: &Program) -> Result<HashMap<(String, String), LoadedNative>, String> {
    compile_and_load_natives_with_config(program, &native::ParallelConfig::default())
}

pub fn compile_and_load_natives_with_config(
    program: &Program,
    parallel_config: &native::ParallelConfig,
) -> Result<HashMap<(String, String), LoadedNative>, String> {
    // in the browser nothing can be compiled or loaded: every `[native]`
    // handler runs interpreted, with the same results
    if cfg!(target_arch = "wasm32") {
        return Ok(HashMap::new());
    }
    let mut result = HashMap::new();

    for cell in &program.cells {
        if !matches!(cell.node.kind, CellKind::Cell | CellKind::Agent) {
            continue;
        }

        // the handlers of the dynamic mode (lists, maps, strings) are built apart
        let dynamic = super::native_dyn_ffi::dynamic_handlers(&cell.node, program);
        // Collect native handlers in this cell
        let mut native_handlers: Vec<NativeHandler> = Vec::new();
        let mut native_names = NativeSiblings::new();

        for section in &cell.node.sections {
            if let Section::OnSignal(ref on) = section.node {
                if on.properties.contains(&"native".to_string()) && !dynamic.contains(&on.signal_name) {
                    // Reject obsolete representation-choice flags. `Int` is a
                    // promise about behavior, not a choice between i64 and
                    // BigInt. The compiler picks the representation; the user
                    // never has to.
                    for prop in &on.properties {
                        if prop == "i64" || prop == "bigint" {
                            return Err(format!(
                                "[native] handler '{}' uses obsolete property '[{}]'. \
                                 Soma's Int is arbitrary-precision; the compiler chooses \
                                 the representation. Remove the property — if the resulting \
                                 program is incorrect or slow, that is a compiler bug, \
                                 not a missing annotation.",
                                on.signal_name, prop
                            ));
                        }
                    }
                    native_names.insert(on.signal_name.clone());
                    native_handlers.push(NativeHandler {
                        cell_name: cell.node.name.clone(),
                        signal_name: on.signal_name.clone(),
                        params: on.params.clone(),
                        body: on.body.clone(),
                        properties: on.properties.clone(),
                    });
                }
            }
        }

        if native_handlers.is_empty() {
            continue;
        }

        // Step 1: Validate each native handler
        for handler in &native_handlers {
            check_native_handler(
                &handler.signal_name,
                &handler.params,
                &handler.body,
                &native_names,
            ).map_err(|e| e.to_string())?;
        }

        // Step 2: Generate Rust source
        let (rust_source, sigs) = native::generate_native_source_with_config(&native_handlers, parallel_config);

        // Step 3: Check cache. The source hash names the cache entry AND is
        // stamped into the dylib as `_soma_build_id()`, so a loaded library
        // can prove it was built from this exact source.
        let source_hash = hash_source(&rust_source);
        let rust_source = format!(
            "{}\n#[no_mangle]\npub extern \"C\" fn _soma_build_id() -> u64 {{ 0x{}u64 }}\n",
            rust_source, source_hash
        );
        let cache = cache_dir();
        let dylib_name = format!("native_{}_{}.{}", cell.node.name.to_lowercase(), source_hash, dylib_ext());
        let dylib_path = cache.join(&dylib_name);

        // Step 4: Build if needed, load, verify. A cached entry that fails
        // verification (written by an older soma without the build lock, or
        // damaged on disk) is dropped and rebuilt once — never trusted: a
        // wrong dylib can export a same-named handler and return wrong
        // results silently.
        let mut loaded = None;
        for attempt in 0..2 {
            let mut from_cache = true;
            if !dylib_path.exists() {
                // Every soma process in this directory shares one cargo
                // project (proj/src/lib.rs). Without mutual exclusion,
                // process A can compile process B's source and publish it
                // under A's hash.
                let _build_lock = acquire_build_lock(&cache)?;
                // another process may have built it while we waited
                if !dylib_path.exists() {
                    from_cache = false;
                    build_dylib(&cell.node.name, native_handlers.len(), &rust_source, &source_hash, &cache, &dylib_path)?;
                }
            }
            match open_verified(&dylib_path, &source_hash) {
                Ok(lib) => {
                    if from_cache {
                        eprintln!("[native] using cached {} for cell '{}'", dylib_name, cell.node.name);
                    }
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
        let lib = loaded.ok_or_else(|| "failed to load native library".to_string())?;

        // Step 5: Resolve function symbols
        for sig in sigs {
            let fn_ptr = unsafe {
                let sym: libloading::Symbol<*const ()> = lib.get(sig.fn_name.as_bytes())
                    .map_err(|e| format!("failed to find symbol '{}': {}", sig.fn_name, e))?;
                *sym
            };

            // the handler each symbol runs, as the code generator recorded it
            // (stripping `_par` / `_arr` from every symbol let a handler
            // named `total_par` replace `total`)
            let key = (cell.node.name.clone(), sig.handler.clone());

            // We need to keep the library alive. Since multiple functions share one lib,
            // we'll re-open the library for each (cheap on most OSes — same mapping).
            let lib_copy = unsafe {
                libloading::Library::new(&dylib_path)
                    .map_err(|e| format!("failed to reload native library: {}", e))?
            };

            let (div_inexact_take, error_len) = unsafe {(
                lib_copy.get::<unsafe extern "C" fn() -> i64>(b"_soma_div_inexact_take").ok().map(|f| *f),
                lib_copy.get::<unsafe extern "C" fn() -> i64>(b"_soma_error_len").ok().map(|f| *f),
            )};
            let (clear_args, push_i64, push_bigint, push_string, result_clear) = unsafe {(
                lib_copy.get::<unsafe extern "C" fn()>(b"_soma_clear_args").ok().map(|f| *f),
                lib_copy.get::<unsafe extern "C" fn(i64)>(b"_soma_push_i64").ok().map(|f| *f),
                lib_copy.get::<unsafe extern "C" fn(*const u8, i64)>(b"_soma_push_bigint").ok().map(|f| *f),
                lib_copy.get::<unsafe extern "C" fn(*const u8, i64)>(b"_soma_push_string").ok().map(|f| *f),
                lib_copy.get::<unsafe extern "C" fn()>(b"_soma_result_clear").ok().map(|f| *f),
            )};
            result.insert(key, LoadedNative {
                lib: Some(std::sync::Arc::new(lib_copy)),
                sig,
                fn_ptr,
                dynamic: None,
                div_inexact_take,
                error_len,
                clear_args, push_i64, push_bigint, push_string, result_clear,
            });
        }
    }

    // the dynamic mode: one entry per handler, called through `dynamic`
    for (key, entry) in super::native_dyn_ffi::compile_and_load(program)? {
        result.insert(key.clone(), LoadedNative {
            lib: None,
            sig: NativeSig { fn_name: String::new(), handler: key.1.clone(), param_types: Vec::new(), return_type: NativeType::Int, uses_shared_args: false, int_rational_return: false },
            fn_ptr: std::ptr::null(),
            dynamic: Some(entry),
            div_inexact_take: None,
            error_len: None,
            clear_args: None, push_i64: None, push_bigint: None, push_string: None, result_clear: None,
        });
    }

    Ok(result)
}

/// Call a loaded native function with the given interpreter Values.
/// Returns the result as a Value.
/// Load a dylib and check its `_soma_build_id()` stamp against the hash
/// of the source we expect it to have been built from.
pub(crate) fn open_verified(dylib_path: &std::path::Path, source_hash: &str) -> Result<libloading::Library, String> {
    let lib = unsafe {
        libloading::Library::new(dylib_path)
            .map_err(|e| format!("failed to load native library: {}", e))?
    };
    let expected = u64::from_str_radix(source_hash, 16).map_err(|e| e.to_string())?;
    let actual = unsafe {
        let id: libloading::Symbol<unsafe extern "C" fn() -> u64> = lib
            .get(b"_soma_build_id")
            .map_err(|_| "no build id".to_string())?;
        id()
    };
    if actual != expected {
        return Err(format!("build id {:016x}, expected {}", actual, source_hash));
    }
    Ok(lib)
}

/// Exclusive, blocking, cross-process lock on the native build directory.
/// Released when the returned file is dropped.
pub(crate) fn acquire_build_lock(cache: &std::path::Path) -> Result<std::fs::File, String> {
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(cache.join("build.lock"))
        .map_err(|e| format!("cannot open native build lock: {}", e))?;
    lock.lock().map_err(|e| format!("cannot take native build lock: {}", e))?;
    Ok(lock)
}

/// Compile `rust_source` in the shared cargo project and publish the
/// dylib at `dylib_path`. Caller must hold the build lock.
pub(crate) fn build_dylib(
    cell_name: &str,
    n_handlers: usize,
    rust_source: &str,
    source_hash: &str,
    cache: &std::path::Path,
    dylib_path: &std::path::Path,
) -> Result<(), String> {
        // Write Rust source
        let rs_path = cache.join(format!("native_{}_{}.rs", cell_name.to_lowercase(), source_hash));
        std::fs::write(&rs_path, rust_source)
            .map_err(|e| format!("failed to write native source: {}", e))?;

        // Compile with cargo (enables num-bigint for BigInt support)
        eprintln!("[native] compiling {} handler(s) for cell '{}'...",
            n_handlers, cell_name);

        // Create a mini cargo project for this native compilation
        let proj_dir = cache_dir().join("proj");
        let proj_src = proj_dir.join("src");
        std::fs::create_dir_all(&proj_src).ok();

        // Write Cargo.toml — only include rug if a Rug-mode handler is present
        let uses_rug = rust_source.contains("use rug::Integer");
        let uses_regex = rust_source.contains("regex::Regex");
        let mut deps = String::new();
        if uses_rug {
            deps.push_str("rug = { version = \"1\", default-features = false, features = [\"integer\"] }\n");
        }
        if uses_regex {
            deps.push_str("regex = \"1\"\n");
        }
        // CORRECTNESS RULE: every cell uses overflow_checks=true.
        //
        // Soma's contract is: when the user writes `Int`, the
        // compiler picks i64 OR BigInt, and the answer is ALWAYS
        // correct. Without runtime overflow checks, the Direct
        // fast path silently produces wrong values on i64
        // overflow, which violates the contract.
        //
        // overflow_checks=true panics on every overflowing op;
        // the dispatch wrapper's catch_unwind catches the panic
        // and falls back to Rug. This is the foundation that
        // makes dual-mode dispatch sound.
        //
        // Performance is recovered through (a) target-cpu=native
        // (still applied here, doesn't affect correctness),
        // (b) thin LTO, (c) per-op wrapping arithmetic in the
        // codegen for ops where the classifier proved safety
        // (handled in native.rs, not here), and (d) the various
        // codegen peepholes / Buf primitive / auto-memo etc.
        // A cell compiled in the dynamic mode is one large file (the
        // runtime and every handler reached): as one unit of code
        // generation it took minutes to build, one core at work. Split, it
        // builds on all of them; thin LTO still inlines across the units.
        let units = match std::env::var("SOMA_NATIVE_UNITS").ok().and_then(|u| u.parse::<u32>().ok()) {
            Some(u) if u >= 1 => u,
            _ => if rust_source.contains("fn make_cx()") { 16 } else { 1 },
        };
        let cargo_toml = format!(
            "[package]\nname = \"soma_native\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[dependencies]\n{}\n[profile.release]\nopt-level = 3\noverflow-checks = true\npanic = \"unwind\"\nlto = \"thin\"\ncodegen-units = {}\n",
            deps, units
        );
        // Per-cell .cargo/config.toml: use target-cpu=native so
        // LLVM can emit SIMD/AVX2/NEON for the host machine.
        // Doesn't affect correctness — only enables hardware
        // features the codegen would otherwise miss.
        let cargo_config_dir = proj_dir.join(".cargo");
        std::fs::create_dir_all(&cargo_config_dir).ok();
        let cargo_config = "[build]\nrustflags = [\"-C\", \"target-cpu=native\"]\n";
        std::fs::write(cargo_config_dir.join("config.toml"), cargo_config)
            .map_err(|e| format!("cannot write .cargo/config.toml: {}", e))?;
        std::fs::write(proj_dir.join("Cargo.toml"), &cargo_toml)
            .map_err(|e| format!("cannot write Cargo.toml: {}", e))?;

        // Write the generated source as lib.rs
        std::fs::write(proj_src.join("lib.rs"), rust_source)
            .map_err(|e| format!("cannot write lib.rs: {}", e))?;

        // Pin the output used below: inherited CARGO_TARGET_DIR otherwise
        // redirects a successful build away from the dylib we load.
        let output = std::process::Command::new("cargo")
            .args(["build", "--release", "--quiet", "--target-dir", "target"])
            .current_dir(&proj_dir)
            .output()
            .map_err(|e| format!("[native] needs the Rust toolchain: `cargo` was not found on PATH ({}) — install it (https://rustup.rs) or drop [native] to run interpreted", e))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            // the error blocks first (a caller shows only the first lines;
            // two `warning:` blocks used to hide the `error[E0308]`)
            // the rustc ERROR blocks only (warnings are noise on generated
            // code); the whole crate used to follow and bury them — it is
            // on disk for whoever wants it
            let errors: Vec<&str> = stderr.split("\n\n").filter(|b| b.trim_start().starts_with("error")).collect();
            let shown = if errors.is_empty() { stderr.to_string() } else { errors.join("\n\n") };
            return Err(format!(
                "[native] compilation failed for cell '{}':\n{}\n(generated source: {})",
                cell_name, shown, proj_src.join("lib.rs").display()
            ));
        }

        // Copy the built dylib to the cache
        let built_dylib = if cfg!(target_os = "macos") {
            proj_dir.join("target/release/libsoma_native.dylib")
        } else {
            proj_dir.join("target/release/libsoma_native.so")
        };
        // Publish atomically: a concurrent loader must never see a
        // half-copied dylib under the final name.
        let tmp_path = dylib_path.with_extension(format!("tmp{}", std::process::id()));
        std::fs::copy(&built_dylib, &tmp_path)
            .map_err(|e| format!("cannot copy dylib: {}", e))?;
        std::fs::rename(&tmp_path, dylib_path)
            .map_err(|e| format!("cannot publish dylib: {}", e))?;

        eprintln!("[native] compiled → {}", dylib_path.display());
    Ok(())
}

/// A library of `[native]` handlers keeps what a call leaves — its error, its
/// "a division was inexact" flag, the BigInt arguments it was handed — in
/// statics: it is entered by one caller at a time. The handler lock used to
/// see to that, and so a program with ONE native handler had no read-only
/// request running beside the others: every request waited for the one
/// before it. The calls now have their own lock.
static NATIVE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn call_native(native: &LoadedNative, args: &[super::Value]) -> Result<super::Value, String> {
    let _one_at_a_time = NATIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // drop a stale flag from an earlier call: the return-value restoration
    // and to_string(a / b) inside the handler both read it
    let _ = take_div_inexact(native);
    let result = call_native_unguarded(native, args);
    // A panic inside the handler (division by zero, index out of range…)
    // is caught by the generated _soma_guard and parked in the dylib's
    // error buffer; the returned value is then a meaningless default.
    if let Some(err) = take_native_error(native) {
        return Err(err);
    }
    // `return a / b`: the interpreter answers an Int when the quotient is
    // exact. The native handler is statically Float — restore the Int when
    // the value is integral and no division of the call had a remainder.
    if native.sig.int_rational_return {
        if let Ok(super::Value::Float(v)) = &result {
            let inexact = take_div_inexact(native);
            if !inexact && v.fract() == 0.0 && v.abs() <= 9_007_199_254_740_992.0 {
                return Ok(super::Value::Int(crate::interpreter::soma_int::SomaInt::from_i64(*v as i64)));
            }
        }
    }
    result
}

/// Read-and-clear the dylib's "an Int / Int was inexact" flag.
fn take_div_inexact(native: &LoadedNative) -> bool {
    match native.div_inexact_take {
        Some(f) => unsafe { f() != 0 },
        None => true, // unknown → keep the Float
    }
}

/// Read and clear the dylib's error buffer. None when no error is pending
/// (or for a dylib built before the panic guard existed).
fn take_native_error(native: &LoadedNative) -> Option<String> {
    let lib = native.lib.as_ref()?;
    unsafe {
        let len_fn = native.error_len?;
        let len = len_fn() as usize;
        if len == 0 {
            return None;
        }
        let ptr_fn: libloading::Symbol<unsafe extern "C" fn() -> *const u8> = lib.get(b"_soma_error_ptr").ok()?;
        let clear_fn: libloading::Symbol<unsafe extern "C" fn()> = lib.get(b"_soma_error_clear").ok()?;
        let ptr = ptr_fn();
        let msg = if ptr.is_null() {
            "[native] handler panicked".to_string()
        } else {
            String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned()
        };
        clear_fn();
        Some(msg)
    }
}

fn call_native_unguarded(native: &LoadedNative, args: &[super::Value]) -> Result<super::Value, String> {
    use super::Value;

    let param_count = native.sig.param_types.len();

    if args.len() != param_count {
        return Err(format!(
            "[native] '{}' expects {} args, got {}",
            native.sig.fn_name, param_count, args.len()
        ));
    }

    if native.sig.uses_shared_args {
        // Shared buffer path: push args via _soma_push_*, call zero-arg handler
        return call_native_shared(native, args);
    }

    // Direct path: pass args through C ABI (for Float/Bool-returning handlers)
    let mut raw_args: Vec<u64> = Vec::new();
    for (i, (arg, expected_ty)) in args.iter().zip(native.sig.param_types.iter()).enumerate() {
        match expected_ty {
            NativeType::Int => {
                let val = match arg {
                    Value::Int(si) => si.to_i64().ok_or_else(|| format!(
                        "[native] '{}' arg {} is a BigInt that doesn't fit i64; \
                         the handler runs in Direct mode (i64). Mark it [native, bigint] \
                         or use a String return type to opt into Rug mode.",
                        native.sig.fn_name, i
                    ))?,
                    Value::Float(f) => *f as i64,
                    Value::Bool(b) => if *b { 1 } else { 0 },
                    _ => return Err(format!("[native] arg {} must be Int", i)),
                };
                raw_args.push(val as u64);
            }
            NativeType::Float => {
                let val = match arg {
                    Value::Float(f) => *f,
                    Value::Int(si) => si.to_f64(),
                    _ => return Err(format!("[native] arg {} must be Float", i)),
                };
                raw_args.push(val.to_bits());
            }
            NativeType::Bool => {
                let val = match arg {
                    Value::Bool(b) => *b,
                    Value::Int(si) => si.to_i64().unwrap_or(0) != 0,
                    _ => return Err(format!("[native] arg {} must be Bool", i)),
                };
                raw_args.push(if val { 1 } else { 0 });
            }
            NativeType::String => {
                // String args go through shared buffer path, not direct call_raw
                return Err(format!("[native] arg {} is String — should use shared buffer path", i));
            }
        }
    }

    let raw_result: u64 = unsafe {
        call_raw(native.fn_ptr, &raw_args, &native.sig.param_types, native.sig.return_type)?
    };

    match native.sig.return_type {
        NativeType::Int => {
            let result_i64 = raw_result as i64;
            Ok(Value::Int(crate::interpreter::soma_int::SomaInt::from_i64(result_i64)))
        }
        NativeType::Float => Ok(Value::Float(f64::from_bits(raw_result))),
        NativeType::Bool => Ok(Value::Bool(raw_result != 0)),
        NativeType::String => Ok(Value::String(String::new())), // shouldn't reach here
    }
}

/// Call a native handler via the shared arg buffer (supports BigInt).
fn call_native_shared(native: &LoadedNative, args: &[super::Value]) -> Result<super::Value, String> {
    use super::Value;

    let lib = native.lib.as_ref()
        .ok_or_else(|| "[native] shared call requires library".to_string())?;

    unsafe {
        // 1. Clear args
        let clear_fn = native.clear_args.ok_or_else(|| "[native] missing _soma_clear_args".to_string())?;
        clear_fn();

        // 2. Push each arg into the appropriate buffer
        let push_i64_fn = native.push_i64.ok_or_else(|| "[native] missing _soma_push_i64".to_string())?;
        let push_bigint_fn = native.push_bigint.ok_or_else(|| "[native] missing _soma_push_bigint".to_string())?;
        let push_string_fn = native.push_string;

        for (i, arg) in args.iter().enumerate() {
            match arg {
                Value::Int(si) => {
                    match si.to_i64() {
                        Some(v) => push_i64_fn(v),
                        None => {
                            // BigInt: serialize to string and push
                            let s = si.to_string();
                            push_bigint_fn(s.as_ptr(), s.len() as i64);
                        }
                    }
                }
                // Float pushed as bit-encoded i64 (handler decodes via from_bits)
                Value::Float(f) => push_i64_fn(f.to_bits() as i64),
                Value::Bool(b) => push_i64_fn(if *b { 1 } else { 0 }),
                Value::String(s) => {
                    if let Some(ref push) = push_string_fn {
                        push(s.as_ptr(), s.len() as i64);
                    } else {
                        return Err(format!("[native] arg {} is a String but the cell has no _soma_push_string (rebuild needed)", i));
                    }
                }
                _ => return Err(format!("[native] arg {} unsupported type", i)),
            }
        }

        // 3. Call the zero-arg handler (result buffer cleared first: a
        // stale big result must never be read back)
        if let Some(clear) = native.result_clear {
            clear();
        }
        let handler_fn: extern "C" fn() -> i64 = std::mem::transmute(native.fn_ptr);
        let result_i64 = handler_fn();

        // 4. Read result based on return type. Rug-mode handlers return
        // an i64 with these encodings (matching gen_rug_handler's emitter):
        //   String → result is i64::MIN+1, value in _SOMA_RESULT
        //   Int    → result is i64 if it fits, else i64::MIN with value in _SOMA_RESULT
        //   Float  → result is f64::to_bits(value) as i64
        //   Bool   → result is 0 or 1
        match native.sig.return_type {
            NativeType::String => {
                let s = read_shared_result(lib)?;
                Ok(Value::String(s))
            }
            NativeType::Int => {
                if result_i64 == i64::MIN {
                    let s = read_shared_result(lib)?;
                    if s.is_empty() {
                        // a genuine i64::MIN, not the sentinel
                        return Ok(Value::Int(crate::interpreter::soma_int::SomaInt::from_i64(i64::MIN)));
                    }
                    Ok(Value::Int(crate::interpreter::soma_int::SomaInt::from_decimal_str(&s)))
                } else {
                    Ok(Value::Int(crate::interpreter::soma_int::SomaInt::from_i64(result_i64)))
                }
            }
            NativeType::Float => {
                Ok(Value::Float(f64::from_bits(result_i64 as u64)))
            }
            NativeType::Bool => {
                Ok(Value::Bool(result_i64 != 0))
            }
        }
    }
}

/// Read string result from shared buffer (_soma_result_ptr/_soma_result_len)
unsafe fn read_shared_result(lib: &std::sync::Arc<libloading::Library>) -> Result<String, String> {
    let result_len_fn: libloading::Symbol<unsafe extern "C" fn() -> i64> =
        lib.get(b"_soma_result_len")
            .map_err(|e| format!("[native] missing _soma_result_len: {}", e))?;
    let result_ptr_fn: libloading::Symbol<unsafe extern "C" fn() -> *const u8> =
        lib.get(b"_soma_result_ptr")
            .map_err(|e| format!("[native] missing _soma_result_ptr: {}", e))?;

    let len = result_len_fn() as usize;
    let ptr = result_ptr_fn();

    if ptr.is_null() || len == 0 {
        return Ok(String::new());
    }

    let bytes = std::slice::from_raw_parts(ptr, len);
    String::from_utf8(bytes.to_vec())
        .map_err(|_| "[native] invalid UTF-8 in result".to_string())
}

/// Low-level function call dispatcher. Transmutes the function pointer based
/// on the exact signature and calls it.
///
/// Uses a System V / AArch64 fact: integer/pointer types and bool/i32/u32/i64
/// are all passed in integer registers and read with the same calling
/// convention. Floats go in separate FP registers. So for dispatch purposes
/// we only need to distinguish "int-like" (Int / Bool) from "float-like" (Float).
///
/// String params/returns never reach this path — they go through the shared
/// buffer FFI.
unsafe fn call_raw(
    fn_ptr: *const (),
    args: &[u64],
    param_types: &[NativeType],
    ret_type: NativeType,
) -> Result<u64, String> {
    // Normalize Bool to Int for dispatch — they share the same C ABI register class.
    let normalized: Vec<NativeType> = param_types.iter()
        .map(|t| if *t == NativeType::Bool { NativeType::Int } else { *t })
        .collect();
    let ret_norm = if ret_type == NativeType::Bool { NativeType::Int } else { ret_type };

    match args.len() {
        0 => match ret_norm {
            NativeType::Float => {
                let f: extern "C" fn() -> f64 = std::mem::transmute(fn_ptr);
                Ok(f().to_bits())
            }
            _ => {
                let f: extern "C" fn() -> i64 = std::mem::transmute(fn_ptr);
                Ok(f() as u64)
            }
        }
        1 => call_1(fn_ptr, args, &normalized, ret_norm),
        2 => call_2(fn_ptr, args, &normalized, ret_norm),
        3 => call_3(fn_ptr, args, &normalized, ret_norm),
        _ => call_generic(fn_ptr, args, &normalized, ret_type),
    }
}

/// 1-param dispatch. Bool is normalized to Int by the caller.
unsafe fn call_1(fn_ptr: *const (), args: &[u64], ptypes: &[NativeType], ret: NativeType) -> Result<u64, String> {
    match (ptypes[0], ret) {
        (NativeType::Int, NativeType::Int) => {
            let f: extern "C" fn(i64) -> i64 = std::mem::transmute(fn_ptr);
            Ok(f(args[0] as i64) as u64)
        }
        (NativeType::Int, NativeType::Float) => {
            let f: extern "C" fn(i64) -> f64 = std::mem::transmute(fn_ptr);
            Ok(f(args[0] as i64).to_bits())
        }
        (NativeType::Float, NativeType::Float) => {
            let f: extern "C" fn(f64) -> f64 = std::mem::transmute(fn_ptr);
            Ok(f(f64::from_bits(args[0])).to_bits())
        }
        (NativeType::Float, NativeType::Int) => {
            let f: extern "C" fn(f64) -> i64 = std::mem::transmute(fn_ptr);
            Ok(f(f64::from_bits(args[0])) as u64)
        }
        _ => Err(format!("[native] unsupported 1-arg signature: ({:?}) -> {:?}", ptypes[0], ret)),
    }
}

/// 2-param dispatch — full {Int, Float}² × {Int, Float} table.
unsafe fn call_2(fn_ptr: *const (), args: &[u64], ptypes: &[NativeType], ret: NativeType) -> Result<u64, String> {
    macro_rules! call {
        ($($t:ty),+; $r:ty; $($a:expr),+) => {{
            let f: extern "C" fn($($t),+) -> $r = std::mem::transmute(fn_ptr);
            f($($a),+)
        }}
    }
    let a0 = args[0];
    let a1 = args[1];
    let i0 = a0 as i64;
    let i1 = a1 as i64;
    let f0 = f64::from_bits(a0);
    let f1 = f64::from_bits(a1);
    use NativeType::{Int as I, Float as F};
    Ok(match (ptypes[0], ptypes[1], ret) {
        (I, I, I) => call!(i64, i64; i64; i0, i1) as u64,
        (I, I, F) => call!(i64, i64; f64; i0, i1).to_bits(),
        (I, F, I) => call!(i64, f64; i64; i0, f1) as u64,
        (I, F, F) => call!(i64, f64; f64; i0, f1).to_bits(),
        (F, I, I) => call!(f64, i64; i64; f0, i1) as u64,
        (F, I, F) => call!(f64, i64; f64; f0, i1).to_bits(),
        (F, F, I) => call!(f64, f64; i64; f0, f1) as u64,
        (F, F, F) => call!(f64, f64; f64; f0, f1).to_bits(),
        _ => return Err(format!("[native] unsupported 2-arg signature: ({:?}, {:?}) -> {:?}",
                                ptypes[0], ptypes[1], ret)),
    })
}

/// 3-param dispatch — full {Int, Float}³ × {Int, Float} table.
unsafe fn call_3(fn_ptr: *const (), args: &[u64], ptypes: &[NativeType], ret: NativeType) -> Result<u64, String> {
    macro_rules! call {
        ($($t:ty),+; $r:ty; $($a:expr),+) => {{
            let f: extern "C" fn($($t),+) -> $r = std::mem::transmute(fn_ptr);
            f($($a),+)
        }}
    }
    let i0 = args[0] as i64;
    let i1 = args[1] as i64;
    let i2 = args[2] as i64;
    let f0 = f64::from_bits(args[0]);
    let f1 = f64::from_bits(args[1]);
    let f2 = f64::from_bits(args[2]);
    use NativeType::{Int as I, Float as F};
    Ok(match (ptypes[0], ptypes[1], ptypes[2], ret) {
        (I, I, I, I) => call!(i64, i64, i64; i64; i0, i1, i2) as u64,
        (I, I, I, F) => call!(i64, i64, i64; f64; i0, i1, i2).to_bits(),
        (I, I, F, I) => call!(i64, i64, f64; i64; i0, i1, f2) as u64,
        (I, I, F, F) => call!(i64, i64, f64; f64; i0, i1, f2).to_bits(),
        (I, F, I, I) => call!(i64, f64, i64; i64; i0, f1, i2) as u64,
        (I, F, I, F) => call!(i64, f64, i64; f64; i0, f1, i2).to_bits(),
        (I, F, F, I) => call!(i64, f64, f64; i64; i0, f1, f2) as u64,
        (I, F, F, F) => call!(i64, f64, f64; f64; i0, f1, f2).to_bits(),
        (F, I, I, I) => call!(f64, i64, i64; i64; f0, i1, i2) as u64,
        (F, I, I, F) => call!(f64, i64, i64; f64; f0, i1, i2).to_bits(),
        (F, I, F, I) => call!(f64, i64, f64; i64; f0, i1, f2) as u64,
        (F, I, F, F) => call!(f64, i64, f64; f64; f0, i1, f2).to_bits(),
        (F, F, I, I) => call!(f64, f64, i64; i64; f0, f1, i2) as u64,
        (F, F, I, F) => call!(f64, f64, i64; f64; f0, f1, i2).to_bits(),
        (F, F, F, I) => call!(f64, f64, f64; i64; f0, f1, f2) as u64,
        (F, F, F, F) => call!(f64, f64, f64; f64; f0, f1, f2).to_bits(),
        _ => return Err(format!("[native] unsupported 3-arg signature: ({:?}, {:?}, {:?}) -> {:?}",
                                ptypes[0], ptypes[1], ptypes[2], ret)),
    })
}

/// Generic multi-param dispatch: passes args as a raw u64-bit array.
/// Args are already in raw u64-bit form (Int as i64-bits, Float as f64-bits).
/// The generated Rust wrapper unpacks each u64 according to its declared type,
/// preserving full precision (no f64 down-conversion).
unsafe fn call_generic(
    fn_ptr: *const (),
    args: &[u64],
    _param_types: &[NativeType],
    ret_type: NativeType,
) -> Result<u64, String> {
    let f: extern "C" fn(*const u64, i64) -> u64 = std::mem::transmute(fn_ptr);
    let result = f(args.as_ptr(), args.len() as i64);
    match ret_type {
        NativeType::Float | NativeType::Int | NativeType::Bool => Ok(result),
        NativeType::String => Ok(0),
    }
}
