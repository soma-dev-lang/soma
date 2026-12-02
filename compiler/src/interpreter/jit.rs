//! Calling the `[native]` handlers compiled to WebAssembly by
//! codegen/wasm_jit.rs. Only the browser build has a host to run them (the
//! page's `soma_host` imports, site/try/wasi.js); everywhere else nothing is
//! compiled and this module answers "not here".
//!
//! `SOMA_JIT=0` turns it off; `SOMA_JIT=trace` says on stderr what was
//! compiled and each call handed back to the interpreter.

use super::Value;
use crate::codegen::wasm_jit::{JitFn, Ty};
use std::collections::HashMap;

pub struct JitHandler {
    module: i32,
    f: JitFn,
}

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "soma_host")]
extern "C" {
    /// A WebAssembly module to instantiate: its handle, or -1.
    fn jit_load(bytes: *const u8, len: usize) -> i32;
    /// Call an export with `count` i64 arguments; the i64 result goes to
    /// `result`. 0: returned; anything else: it trapped or cannot run.
    fn jit_call(module: i32, name: *const u8, name_len: usize, args: *const i64, count: usize, result: *mut i64) -> i32;
}

fn mode() -> String {
    std::env::var("SOMA_JIT").unwrap_or_default()
}

/// Compile what can be, cell by cell. Empty where there is no host.
#[cfg(target_arch = "wasm32")]
pub fn compile_program(program: &crate::ast::Program) -> HashMap<(String, String), JitHandler> {
    let mut found = HashMap::new();
    let mode = mode();
    if mode == "0" {
        return found;
    }
    for cell in &program.cells {
        let Some(compiled) = crate::codegen::wasm_jit::compile_cell(&cell.node) else { continue };
        let module = unsafe { jit_load(compiled.bytes.as_ptr(), compiled.bytes.len()) };
        if module < 0 {
            if mode == "trace" {
                eprintln!("[jit] {}: the host did not take the module ({} bytes)", cell.node.name, compiled.bytes.len());
            }
            continue;
        }
        for f in compiled.fns {
            if mode == "trace" {
                eprintln!("[jit] compiled {}.{}", cell.node.name, f.name);
            }
            found.insert((cell.node.name.clone(), f.name.clone()), JitHandler { module, f });
        }
    }
    found
}

#[cfg(not(target_arch = "wasm32"))]
pub fn compile_program(_program: &crate::ast::Program) -> HashMap<(String, String), JitHandler> {
    HashMap::new()
}

/// Run the compiled handler. `None`: not these arguments, or the code
/// stopped — the interpreter runs the handler, from the same arguments.
pub fn call(handler: &JitHandler, args: &[Value], depth_left: i64) -> Option<Value> {
    if args.len() != handler.f.params.len() {
        return None;
    }
    let mut raw: Vec<i64> = Vec::with_capacity(args.len() + 1);
    raw.push(depth_left);
    for (arg, ty) in args.iter().zip(&handler.f.params) {
        raw.push(match (ty, arg) {
            (Ty::Int, Value::Int(n)) => n.to_i64()?,
            (Ty::Bool, Value::Bool(b)) => *b as i64,
            _ => return None,
        });
    }
    let result = invoke(handler, &raw);
    if result.is_none() && mode() == "trace" {
        eprintln!("[jit] {}: back to the interpreter", handler.f.name);
    }
    let result = result?;
    Some(match handler.f.ret {
        Ty::Int => Value::Int(super::soma_int::SomaInt::from_i64(result)),
        Ty::Bool => Value::Bool(result != 0),
    })
}

#[cfg(target_arch = "wasm32")]
fn invoke(handler: &JitHandler, raw: &[i64]) -> Option<i64> {
    let mut result = 0i64;
    let name = handler.f.name.as_bytes();
    let status = unsafe { jit_call(handler.module, name.as_ptr(), name.len(), raw.as_ptr(), raw.len(), &mut result) };
    (status == 0).then_some(result)
}

#[cfg(not(target_arch = "wasm32"))]
fn invoke(_handler: &JitHandler, _raw: &[i64]) -> Option<i64> {
    let _ = _handler.module;
    None
}
