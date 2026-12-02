//! `[native]` handlers as WebAssembly, for the build that runs in a browser.
//!
//! There is no Rust toolchain in a browser tab, so `[native]` handlers ran
//! interpreted there. This module writes a WebAssembly module for the ones
//! it can, the page instantiates it, and the browser compiles it to machine
//! code (interpreter/jit.rs is the call).
//!
//! What it compiles: a handler of `Int` and `Bool` parameters and locals —
//! arithmetic, comparisons, `&&` `||` `!`, `if`, `while`, `break`,
//! `continue`, `require`, `return`, `idiv` `abs` `min` `max`, and calls to
//! the other handlers of the cell that it compiles too. Such a handler is
//! pure: it reads and writes nothing but its own locals.
//!
//! The one rule that keeps it right: **compiled code never decides anything
//! the interpreter would decide differently — when in doubt it stops.** An
//! Int is 64 bits here; a sum that leaves 64 bits, a division that is not
//! exact, a division by zero, a `require` that fails, a declared loop bound
//! overrun, a recursion past the interpreter's depth: each executes
//! `unreachable`, the call traps, and the interpreter runs the handler again
//! from its arguments (the handler is pure, so running it twice is running
//! it once). The compiled path only ever returns what the interpreter would.
//!
//! A handler this module does not understand is simply left to the
//! interpreter; so is every handler that calls it.

use crate::ast::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ty {
    Int,
    Bool,
}

impl Ty {
    fn val(self) -> u8 {
        match self {
            Ty::Int => I64,
            Ty::Bool => I32,
        }
    }
}

/// One compiled handler: its export takes the depth left then every
/// argument as an i64, and answers an i64 (a Bool is 0 or 1).
#[derive(Clone, Debug)]
pub struct JitFn {
    pub name: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
}

pub struct JitModule {
    pub bytes: Vec<u8>,
    pub fns: Vec<JitFn>,
}

// value types and the opcodes used
const I32: u8 = 0x7F;
const I64: u8 = 0x7E;
const UNREACHABLE: u8 = 0x00;
const BLOCK: u8 = 0x02;
const LOOP: u8 = 0x03;
const IF: u8 = 0x04;
const ELSE: u8 = 0x05;
const END: u8 = 0x0B;
const BR: u8 = 0x0C;
const BR_IF: u8 = 0x0D;
const RETURN: u8 = 0x0F;
const CALL: u8 = 0x10;
const SELECT: u8 = 0x1B;
const LOCAL_GET: u8 = 0x20;
const LOCAL_SET: u8 = 0x21;
const GLOBAL_GET: u8 = 0x23;
const GLOBAL_SET: u8 = 0x24;
const I32_CONST: u8 = 0x41;
const I64_CONST: u8 = 0x42;
const I32_EQZ: u8 = 0x45;
const I32_EQ: u8 = 0x46;
const I32_NE: u8 = 0x47;
const I32_AND: u8 = 0x71;
const I64_EQZ: u8 = 0x50;
const I64_EQ: u8 = 0x51;
const I64_NE: u8 = 0x52;
const I64_LT_S: u8 = 0x53;
const I64_LT_U: u8 = 0x54;
const I64_GT_S: u8 = 0x55;
const I64_LE_S: u8 = 0x57;
const I64_GE_S: u8 = 0x59;
const I64_ADD: u8 = 0x7C;
const I64_SUB: u8 = 0x7D;
const I64_MUL: u8 = 0x7E;
const I64_DIV_S: u8 = 0x7F;
const I64_REM_S: u8 = 0x81;
const I64_AND: u8 = 0x83;
const I64_OR: u8 = 0x84;
const I64_XOR: u8 = 0x85;
const I64_SHL: u8 = 0x86;
const I64_SHR_S: u8 = 0x87;
const I64_GT_U: u8 = 0x56;
const I64_EXTEND_I32_U: u8 = 0xAD;
const VOID: u8 = 0x40;

fn uleb(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn sleb(out: &mut Vec<u8>, mut v: i64) {
    loop {
        let byte = (v & 0x7F) as u8;
        v >>= 7;
        if (v == 0 && byte & 0x40 == 0) || (v == -1 && byte & 0x40 != 0) {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn section(module: &mut Vec<u8>, id: u8, body: &[u8]) {
    module.push(id);
    uleb(module, body.len() as u64);
    module.extend_from_slice(body);
}

/// Why a handler is not compiled as it stands.
enum No {
    /// Not in the subset: the interpreter keeps it.
    Unsupported,
    /// It returns this type, not the one assumed: try again with it.
    Returns(Ty),
}

type Gen<T> = Result<T, No>;

#[derive(Clone, Copy, PartialEq)]
enum Frame {
    Other,
    /// `break` leaves through this block.
    Break,
    /// `continue` leaves through this block.
    Continue,
}

struct Sig {
    index: u32,
    params: Vec<Ty>,
    ret: Ty,
}

struct FnGen<'a> {
    sigs: &'a HashMap<String, Sig>,
    /// every handler of the cell, compiled or not, and every slot: names a
    /// local may not take
    handlers: &'a HashSet<String>,
    ret: Ty,
    code: Vec<u8>,
    /// the type of every local, parameters first
    locals: Vec<Ty>,
    params: usize,
    /// names in scope, innermost last
    scopes: Vec<HashMap<String, (u32, Ty)>>,
    /// every name ever bound in this handler: binding one twice is refused,
    /// so block scope and function scope cannot tell this code apart
    bound: HashSet<String>,
    frames: Vec<Frame>,
    /// scratch i64 locals for checked arithmetic
    ta: u32,
    tb: u32,
    tr: u32,
}

impl<'a> FnGen<'a> {
    fn op(&mut self, b: u8) {
        self.code.push(b);
    }
    fn local(&mut self, op: u8, index: u32) {
        self.code.push(op);
        uleb(&mut self.code, index as u64);
    }
    fn i64_const(&mut self, v: i64) {
        self.code.push(I64_CONST);
        sleb(&mut self.code, v);
    }
    fn i32_const(&mut self, v: i32) {
        self.code.push(I32_CONST);
        sleb(&mut self.code, v as i64);
    }
    fn new_local(&mut self, ty: Ty) -> u32 {
        self.locals.push(ty);
        (self.locals.len() - 1) as u32
    }
    fn lookup(&self, name: &str) -> Option<(u32, Ty)> {
        self.scopes.iter().rev().find_map(|s| s.get(name).copied())
    }
    /// Stop here: the interpreter takes the call over.
    fn bail_if(&mut self) {
        self.op(IF);
        self.op(VOID);
        self.op(UNREACHABLE);
        self.op(END);
    }
    fn open(&mut self, opcode: u8, blocktype: u8, frame: Frame) {
        self.op(opcode);
        self.op(blocktype);
        self.frames.push(frame);
    }
    fn close(&mut self) {
        self.op(END);
        self.frames.pop();
    }
    /// How many blocks out the innermost `target` is.
    fn depth_of(&self, target: Frame) -> Option<u64> {
        self.frames.iter().rev().position(|f| *f == target).map(|d| d as u64)
    }

    /// The two operands on the stack go to `ta` and `tb`.
    fn operands(&mut self) {
        self.local(LOCAL_SET, self.tb);
        self.local(LOCAL_SET, self.ta);
    }

    fn checked_add(&mut self) {
        self.operands();
        self.local(LOCAL_GET, self.ta);
        self.local(LOCAL_GET, self.tb);
        self.op(I64_ADD);
        self.local(LOCAL_SET, self.tr);
        // overflow: both operands differ in sign from the result
        self.local(LOCAL_GET, self.tr);
        self.local(LOCAL_GET, self.ta);
        self.op(I64_XOR);
        self.local(LOCAL_GET, self.tr);
        self.local(LOCAL_GET, self.tb);
        self.op(I64_XOR);
        self.op(I64_AND);
        self.i64_const(0);
        self.op(I64_LT_S);
        self.bail_if();
        self.local(LOCAL_GET, self.tr);
    }

    fn checked_sub(&mut self) {
        self.operands();
        self.local(LOCAL_GET, self.ta);
        self.local(LOCAL_GET, self.tb);
        self.op(I64_SUB);
        self.local(LOCAL_SET, self.tr);
        // overflow: the operands differ in sign, and the result from the first
        self.local(LOCAL_GET, self.ta);
        self.local(LOCAL_GET, self.tb);
        self.op(I64_XOR);
        self.local(LOCAL_GET, self.ta);
        self.local(LOCAL_GET, self.tr);
        self.op(I64_XOR);
        self.op(I64_AND);
        self.i64_const(0);
        self.op(I64_LT_S);
        self.bail_if();
        self.local(LOCAL_GET, self.tr);
    }

    fn fits_i32(&mut self, local: u32) {
        self.local(LOCAL_GET, local);
        self.i64_const(1 << 31);
        self.op(I64_ADD);
        self.i64_const(1 << 32);
        self.op(I64_LT_U);
    }

    fn checked_mul(&mut self) {
        self.operands();
        // two 32-bit values: the product fits
        self.fits_i32(self.ta);
        self.fits_i32(self.tb);
        self.op(I32_AND);
        self.open(IF, I64, Frame::Other);
        self.local(LOCAL_GET, self.ta);
        self.local(LOCAL_GET, self.tb);
        self.op(I64_MUL);
        self.op(ELSE);
        self.local(LOCAL_GET, self.ta);
        self.op(I64_EQZ);
        self.open(IF, I64, Frame::Other);
        self.i64_const(0);
        self.op(ELSE);
        self.local(LOCAL_GET, self.ta);
        self.local(LOCAL_GET, self.tb);
        self.op(I64_MUL);
        self.local(LOCAL_SET, self.tr);
        // exact iff the product divided by one operand is the other
        // (i64::MIN / -1 traps: that product does not fit either)
        self.local(LOCAL_GET, self.tr);
        self.local(LOCAL_GET, self.ta);
        self.op(I64_DIV_S);
        self.local(LOCAL_GET, self.tb);
        self.op(I64_NE);
        self.bail_if();
        self.local(LOCAL_GET, self.tr);
        self.close();
        self.close();
    }

    /// `a / b` on Ints is an Int only when exact; otherwise it is a Float,
    /// which this code does not hold: it stops.
    fn exact_div(&mut self) {
        self.operands();
        self.local(LOCAL_GET, self.ta);
        self.local(LOCAL_GET, self.tb);
        self.op(I64_REM_S); // traps on zero
        self.i64_const(0);
        self.op(I64_NE);
        self.bail_if();
        self.local(LOCAL_GET, self.ta);
        self.local(LOCAL_GET, self.tb);
        self.op(I64_DIV_S); // traps on i64::MIN / -1
    }

    fn cmp(&mut self, op: CmpOp, ty: Ty) -> Gen<()> {
        let code = match (ty, op) {
            (Ty::Int, CmpOp::Lt) => I64_LT_S,
            (Ty::Int, CmpOp::Gt) => I64_GT_S,
            (Ty::Int, CmpOp::Le) => I64_LE_S,
            (Ty::Int, CmpOp::Ge) => I64_GE_S,
            (Ty::Int, CmpOp::Eq) => I64_EQ,
            (Ty::Int, CmpOp::Ne) => I64_NE,
            (Ty::Bool, CmpOp::Eq) => I32_EQ,
            (Ty::Bool, CmpOp::Ne) => I32_NE,
            (Ty::Bool, _) => return Err(No::Unsupported),
        };
        self.op(code);
        Ok(())
    }

    fn comparison(&mut self, left: &Expr, op: CmpOp, right: &Expr) -> Gen<()> {
        let l = self.expr(left)?;
        let r = self.expr(right)?;
        if l != r {
            return Err(No::Unsupported);
        }
        self.cmp(op, l)
    }

    fn expect(&mut self, e: &Expr, ty: Ty) -> Gen<()> {
        if self.expr(e)? == ty { Ok(()) } else { Err(No::Unsupported) }
    }

    /// `a && b` / `a || b`: the right side runs only when it decides.
    fn short_circuit(&mut self, and: bool, right: impl FnOnce(&mut Self) -> Gen<()>) -> Gen<()> {
        self.open(IF, I32, Frame::Other);
        if and {
            right(self)?;
            self.op(ELSE);
            self.i32_const(0);
        } else {
            self.i32_const(1);
            self.op(ELSE);
            right(self)?;
        }
        self.close();
        Ok(())
    }

    fn expr(&mut self, e: &Expr) -> Gen<Ty> {
        match e {
            Expr::Literal(Literal::Int(n)) => {
                self.i64_const(*n);
                Ok(Ty::Int)
            }
            Expr::Literal(Literal::Bool(b)) => {
                self.i32_const(*b as i32);
                Ok(Ty::Bool)
            }
            Expr::Ident(name) => {
                let (index, ty) = self.lookup(name).ok_or(No::Unsupported)?;
                self.local(LOCAL_GET, index);
                Ok(ty)
            }
            Expr::BinaryOp { left, op: op @ (BinOp::And | BinOp::Or), right } => {
                self.expect(&left.node, Ty::Bool)?;
                self.short_circuit(*op == BinOp::And, |g| g.expect(&right.node, Ty::Bool))?;
                Ok(Ty::Bool)
            }
            Expr::BinaryOp { left, op, right } => {
                self.expect(&left.node, Ty::Int)?;
                self.expect(&right.node, Ty::Int)?;
                match op {
                    BinOp::Add => self.checked_add(),
                    BinOp::Sub => self.checked_sub(),
                    BinOp::Mul => self.checked_mul(),
                    BinOp::Div => self.exact_div(),
                    // the remainder of a truncating division, as the
                    // interpreter's; traps on zero
                    BinOp::Mod => self.op(I64_REM_S),
                    BinOp::And | BinOp::Or => unreachable!(),
                }
                Ok(Ty::Int)
            }
            Expr::CmpOp { left, op, right } => {
                self.comparison(&left.node, *op, &right.node)?;
                Ok(Ty::Bool)
            }
            Expr::Not(inner) => {
                self.expect(&inner.node, Ty::Bool)?;
                self.op(I32_EQZ);
                Ok(Ty::Bool)
            }
            Expr::FnCall { name, args } => self.call(name, args),
            Expr::IfExpr { condition, then_body, then_result, else_body, else_result } => {
                self.expect(&condition.node, Ty::Bool)?;
                // the type of the whole is the type of its first branch: its
                // code is written once, into a buffer, to learn it
                let at = self.code.len();
                self.op(IF);
                self.op(VOID); // patched below
                self.frames.push(Frame::Other);
                self.scopes.push(HashMap::new());
                self.block(then_body)?;
                let ty = self.expr(&then_result.node)?;
                self.scopes.pop();
                self.code[at + 1] = ty.val();
                self.op(ELSE);
                self.scopes.push(HashMap::new());
                self.block(else_body)?;
                self.expect(&else_result.node, ty)?;
                self.scopes.pop();
                self.close();
                Ok(ty)
            }
            _ => Err(No::Unsupported),
        }
    }

    fn call(&mut self, name: &str, args: &[Spanned<Expr>]) -> Gen<Ty> {
        // a local of that name (a lambda) is not a handler
        if self.lookup(name).is_some() {
            return Err(No::Unsupported);
        }
        if let Some(sig) = self.sigs.get(name) {
            if sig.params.len() != args.len() {
                return Err(No::Unsupported);
            }
            for (a, ty) in args.iter().zip(sig.params.clone()) {
                self.expect(&a.node, ty)?;
            }
            self.op(CALL);
            uleb(&mut self.code, sig.index as u64);
            return Ok(sig.ret);
        }
        // a handler of the cell that is not compiled, or one that hides a builtin
        if self.handlers.contains(name) {
            return Err(No::Unsupported);
        }
        match (name, args.len()) {
            ("idiv", 2) => {
                self.expect(&args[0].node, Ty::Int)?;
                self.expect(&args[1].node, Ty::Int)?;
                self.op(I64_DIV_S); // truncates; traps on zero and on i64::MIN / -1
                Ok(Ty::Int)
            }
            ("abs", 1) => {
                self.expect(&args[0].node, Ty::Int)?;
                self.local(LOCAL_SET, self.ta);
                self.local(LOCAL_GET, self.ta);
                self.i64_const(i64::MIN);
                self.op(I64_EQ);
                self.bail_if();
                self.local(LOCAL_GET, self.ta);
                self.i64_const(0);
                self.local(LOCAL_GET, self.ta);
                self.op(I64_SUB);
                self.local(LOCAL_GET, self.ta);
                self.i64_const(0);
                self.op(I64_GE_S);
                self.op(SELECT);
                Ok(Ty::Int)
            }
            ("min" | "max", 2) => {
                self.expect(&args[0].node, Ty::Int)?;
                self.expect(&args[1].node, Ty::Int)?;
                self.operands();
                self.local(LOCAL_GET, self.ta);
                self.local(LOCAL_GET, self.tb);
                self.local(LOCAL_GET, self.ta);
                self.local(LOCAL_GET, self.tb);
                self.op(if name == "min" { I64_LE_S } else { I64_GE_S });
                self.op(SELECT);
                Ok(Ty::Int)
            }
            // bits: the interpreter's Int is two's complement without an
            // end, and 64 bits of it are what these compute — exact
            ("band" | "bor" | "bxor", 2) => {
                self.expect(&args[0].node, Ty::Int)?;
                self.expect(&args[1].node, Ty::Int)?;
                self.op(match name { "band" => I64_AND, "bor" => I64_OR, _ => I64_XOR });
                Ok(Ty::Int)
            }
            ("bnot", 1) => {
                self.expect(&args[0].node, Ty::Int)?;
                self.i64_const(-1);
                self.op(I64_XOR);
                Ok(Ty::Int)
            }
            // a count outside 0..=63 (negative: an error; larger: the sign
            // fill) is the interpreter's to answer
            ("shr", 2) => {
                self.expect(&args[0].node, Ty::Int)?;
                self.expect(&args[1].node, Ty::Int)?;
                self.operands();
                self.local(LOCAL_GET, self.tb);
                self.i64_const(63);
                self.op(I64_GT_U);
                self.bail_if();
                self.local(LOCAL_GET, self.ta);
                self.local(LOCAL_GET, self.tb);
                self.op(I64_SHR_S);
                Ok(Ty::Int)
            }
            // …and so is a result past 64 bits: shifted back, it is not
            // the number that was shifted
            ("shl", 2) => {
                self.expect(&args[0].node, Ty::Int)?;
                self.expect(&args[1].node, Ty::Int)?;
                self.operands();
                self.local(LOCAL_GET, self.tb);
                self.i64_const(63);
                self.op(I64_GT_U);
                self.bail_if();
                self.local(LOCAL_GET, self.ta);
                self.local(LOCAL_GET, self.tb);
                self.op(I64_SHL);
                self.local(LOCAL_GET, self.tb);
                self.op(I64_SHR_S);
                self.local(LOCAL_GET, self.ta);
                self.op(I64_NE);
                self.bail_if();
                self.local(LOCAL_GET, self.ta);
                self.local(LOCAL_GET, self.tb);
                self.op(I64_SHL);
                Ok(Ty::Int)
            }
            _ => Err(No::Unsupported),
        }
    }

    fn constraint(&mut self, c: &Constraint) -> Gen<()> {
        match c {
            Constraint::Comparison { left, op, right } => self.comparison(&left.node, *op, &right.node),
            Constraint::And(a, b) => {
                self.constraint(&a.node)?;
                self.short_circuit(true, |g| g.constraint(&b.node))
            }
            Constraint::Or(a, b) => {
                self.constraint(&a.node)?;
                self.short_circuit(false, |g| g.constraint(&b.node))
            }
            Constraint::Not(a) => {
                self.constraint(&a.node)?;
                self.op(I32_EQZ);
                Ok(())
            }
            Constraint::Predicate { .. } | Constraint::Descriptive(_) => Err(No::Unsupported),
        }
    }

    /// One more handler call ends: give its depth back.
    fn leave(&mut self) {
        self.op(GLOBAL_GET);
        self.op(0);
        self.i64_const(1);
        self.op(I64_ADD);
        self.op(GLOBAL_SET);
        self.op(0);
    }

    fn block(&mut self, body: &[Spanned<Statement>]) -> Gen<()> {
        for s in body {
            self.statement(&s.node)?;
        }
        Ok(())
    }

    fn scoped(&mut self, body: &[Spanned<Statement>]) -> Gen<()> {
        self.scopes.push(HashMap::new());
        let done = self.block(body);
        self.scopes.pop();
        done
    }

    fn statement(&mut self, s: &Statement) -> Gen<()> {
        match s {
            Statement::Let { name, value } => {
                let ty = self.expr(&value.node)?;
                if !self.bound.insert(name.clone()) || self.handlers.contains(name) {
                    return Err(No::Unsupported);
                }
                let index = self.new_local(ty);
                self.local(LOCAL_SET, index);
                self.scopes.last_mut().unwrap().insert(name.clone(), (index, ty));
                Ok(())
            }
            Statement::Assign { name, value } => {
                let (index, ty) = self.lookup(name).ok_or(No::Unsupported)?;
                self.expect(&value.node, ty)?;
                self.local(LOCAL_SET, index);
                Ok(())
            }
            Statement::Return { value } => {
                let ty = self.expr(&value.node)?;
                if ty != self.ret {
                    return Err(No::Returns(ty));
                }
                self.leave();
                self.op(RETURN);
                Ok(())
            }
            Statement::If { condition, then_body, else_body } => {
                self.expect(&condition.node, Ty::Bool)?;
                self.open(IF, VOID, Frame::Other);
                self.scoped(then_body)?;
                if !else_body.is_empty() {
                    self.op(ELSE);
                    self.scoped(else_body)?;
                }
                self.close();
                Ok(())
            }
            Statement::While { condition, body, bound } => {
                let count = bound.map(|_| self.new_local(Ty::Int));
                if let Some(count) = count {
                    self.i64_const(0);
                    self.local(LOCAL_SET, count);
                }
                self.open(BLOCK, VOID, Frame::Break);
                self.open(LOOP, VOID, Frame::Other);
                self.expect(&condition.node, Ty::Bool)?;
                self.op(I32_EQZ);
                self.op(BR_IF);
                self.op(1);
                // `while [loop_bound(N)]`: still true after N iterations is
                // an error the interpreter words
                if let (Some(count), Some(limit)) = (count, bound) {
                    self.local(LOCAL_GET, count);
                    self.i64_const(i64::try_from(*limit).unwrap_or(i64::MAX));
                    self.op(I64_GE_S);
                    self.bail_if();
                    self.local(LOCAL_GET, count);
                    self.i64_const(1);
                    self.op(I64_ADD);
                    self.local(LOCAL_SET, count);
                }
                self.open(BLOCK, VOID, Frame::Continue);
                self.scoped(body)?;
                self.close();
                self.op(BR);
                self.op(0);
                self.close();
                self.close();
                Ok(())
            }
            Statement::Break | Statement::Continue => {
                let target = if matches!(s, Statement::Break) { Frame::Break } else { Frame::Continue };
                let depth = self.depth_of(target).ok_or(No::Unsupported)?;
                self.op(BR);
                uleb(&mut self.code, depth);
                Ok(())
            }
            Statement::Require { constraint, .. } => {
                self.constraint(&constraint.node)?;
                self.op(I32_EQZ);
                self.bail_if();
                Ok(())
            }
            _ => Err(No::Unsupported),
        }
    }
}

fn param_ty(p: &Param) -> Option<Ty> {
    match &p.ty.node {
        TypeExpr::Simple(t) if t == "Int" => Some(Ty::Int),
        TypeExpr::Simple(t) if t == "Bool" => Some(Ty::Bool),
        _ => None,
    }
}

/// The body of one handler, for the signatures assumed in `sigs`.
fn function(on: &OnSection, sigs: &HashMap<String, Sig>, handlers: &HashSet<String>) -> Gen<Vec<u8>> {
    let sig = &sigs[&on.signal_name];
    let mut g = FnGen {
        sigs,
        handlers,
        ret: sig.ret,
        code: Vec::new(),
        locals: sig.params.clone(),
        params: sig.params.len(),
        scopes: vec![HashMap::new()],
        bound: HashSet::new(),
        frames: Vec::new(),
        ta: 0,
        tb: 0,
        tr: 0,
    };
    for (i, p) in on.params.iter().enumerate() {
        if !g.bound.insert(p.name.clone()) || handlers.contains(&p.name) {
            return Err(No::Unsupported);
        }
        g.scopes[0].insert(p.name.clone(), (i as u32, sig.params[i]));
    }
    g.ta = g.new_local(Ty::Int);
    g.tb = g.new_local(Ty::Int);
    g.tr = g.new_local(Ty::Int);
    // one more handler call: past the depth the interpreter allows, stop
    g.op(GLOBAL_GET);
    g.op(0);
    g.i64_const(1);
    g.op(I64_SUB);
    g.op(GLOBAL_SET);
    g.op(0);
    g.op(GLOBAL_GET);
    g.op(0);
    g.i64_const(0);
    g.op(I64_LT_S);
    g.bail_if();
    g.block(&on.body)?;
    // the end of the body without a `return`: the interpreter's answer
    g.op(UNREACHABLE);
    g.op(END);

    let mut body = Vec::new();
    let extra = &g.locals[g.params..];
    uleb(&mut body, extra.len() as u64);
    for ty in extra {
        uleb(&mut body, 1);
        body.push(ty.val());
    }
    body.extend_from_slice(&g.code);
    Ok(body)
}

/// What the face says of a signal, when it rules the handler out or fixes
/// its return type.
fn face_of(cell: &CellDef, signal: &str) -> Result<Option<Ty>, ()> {
    for s in &cell.sections {
        let Section::Face(face) = &s.node else { continue };
        for d in &face.declarations {
            let FaceDecl::Signal(sig) = &d.node else { continue };
            if sig.name != signal {
                continue;
            }
            // contracts are checked around the handler by the interpreter
            if !sig.requires.is_empty() || !sig.ensures.is_empty() {
                return Err(());
            }
            return match &sig.return_type {
                None => Ok(None),
                Some(t) => match &t.node {
                    TypeExpr::Simple(t) if t == "Int" => Ok(Some(Ty::Int)),
                    TypeExpr::Simple(t) if t == "Bool" => Ok(Some(Ty::Bool)),
                    _ => Err(()),
                },
            };
        }
    }
    Ok(None)
}

/// The `[native]` handlers of a cell this module can compile, as one
/// WebAssembly module. `None` when there is none.
pub fn compile_cell(cell: &CellDef) -> Option<JitModule> {
    if !matches!(cell.kind, CellKind::Cell | CellKind::Agent) {
        return None;
    }
    let mut handlers = HashSet::new();
    let mut twice = HashSet::new();
    for s in &cell.sections {
        match &s.node {
            Section::OnSignal(on) => {
                if !handlers.insert(on.signal_name.clone()) {
                    twice.insert(on.signal_name.clone());
                }
            }
            // a local named like a slot of the cell is not this module's to
            // tell from the slot: such a name rules the handler out, as a
            // handler's name does
            Section::Memory(memory) => handlers.extend(memory.slots.iter().map(|slot| slot.node.name.clone())),
            _ => {}
        }
    }
    // candidates, with the return type assumed for each (Int, until a
    // `return` says otherwise)
    let mut candidates: Vec<(&OnSection, Vec<Ty>, Ty, Option<Ty>)> = Vec::new();
    for s in &cell.sections {
        let Section::OnSignal(on) = &s.node else { continue };
        if on.properties != ["native".to_string()] || twice.contains(&on.signal_name) {
            continue;
        }
        let Some(params) = on.params.iter().map(param_ty).collect::<Option<Vec<Ty>>>() else { continue };
        let Ok(declared) = face_of(cell, &on.signal_name) else { continue };
        candidates.push((on, params, declared.unwrap_or(Ty::Int), declared));
    }

    // settle the set: a handler that does not compile leaves, and so does
    // every handler that calls it (it no longer finds it among the compiled)
    let bodies = loop {
        if candidates.is_empty() {
            return None;
        }
        let sigs: HashMap<String, Sig> = candidates.iter().enumerate()
            .map(|(i, (on, params, ret, _))| (on.signal_name.clone(), Sig { index: i as u32, params: params.clone(), ret: *ret }))
            .collect();
        let mut bodies = Vec::new();
        // a return type that was a guess (no face declares it) is corrected
        // before anything is given up: Int is assumed, then Bool, once — a
        // handler that returns what another returns waits for that one
        let (mut retype, mut give_up) = (None, None);
        for (i, (on, _, ret, declared)) in candidates.iter().enumerate() {
            match function(on, &sigs, &handlers) {
                Ok(body) => bodies.push(body),
                Err(No::Returns(Ty::Bool)) if declared.is_none() && *ret == Ty::Int => {
                    retype = Some(i);
                    break;
                }
                Err(_) => give_up = give_up.or(Some(i)),
            }
        }
        match (retype, give_up) {
            (Some(i), _) => {
                candidates[i].2 = Ty::Bool;
                candidates[i].3 = Some(Ty::Bool);
            }
            (None, Some(i)) => {
                candidates.remove(i);
            }
            (None, None) => break bodies,
        }
    };

    // the module: for handler i, function i is its code and function n + i
    // the export — (depth left, arguments as i64) -> i64
    let n = candidates.len();
    let mut types = Vec::new();
    uleb(&mut types, 2 * n as u64);
    for (_, params, ret, _) in &candidates {
        types.push(0x60);
        uleb(&mut types, params.len() as u64);
        types.extend(params.iter().map(|t| t.val()));
        types.extend([1, ret.val()]);
    }
    for (_, params, _, _) in &candidates {
        types.push(0x60);
        uleb(&mut types, params.len() as u64 + 1);
        types.extend(std::iter::repeat(I64).take(params.len() + 1));
        types.extend([1, I64]);
    }
    let mut funcs = Vec::new();
    uleb(&mut funcs, 2 * n as u64);
    for i in 0..2 * n {
        uleb(&mut funcs, i as u64);
    }
    // global 0: how many more handler calls the interpreter's depth allows
    let globals = vec![1, I64, 1, I64_CONST, 0, END];
    let mut exports = Vec::new();
    uleb(&mut exports, n as u64);
    for (i, (on, _, _, _)) in candidates.iter().enumerate() {
        uleb(&mut exports, on.signal_name.len() as u64);
        exports.extend_from_slice(on.signal_name.as_bytes());
        exports.push(0);
        uleb(&mut exports, (n + i) as u64);
    }
    let mut code = Vec::new();
    uleb(&mut code, 2 * n as u64);
    for body in &bodies {
        uleb(&mut code, body.len() as u64);
        code.extend_from_slice(body);
    }
    for (i, (_, params, ret, _)) in candidates.iter().enumerate() {
        let mut w = vec![0, LOCAL_GET, 0, GLOBAL_SET, 0];
        for (k, ty) in params.iter().enumerate() {
            w.push(LOCAL_GET);
            uleb(&mut w, k as u64 + 1);
            if *ty == Ty::Bool {
                w.extend([I64_CONST, 0, I64_NE]);
            }
        }
        w.push(CALL);
        uleb(&mut w, i as u64);
        if *ret == Ty::Bool {
            w.push(I64_EXTEND_I32_U);
        }
        w.push(END);
        uleb(&mut code, w.len() as u64);
        code.extend_from_slice(&w);
    }

    let mut bytes = vec![0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00];
    section(&mut bytes, 1, &types);
    section(&mut bytes, 3, &funcs);
    section(&mut bytes, 6, &globals);
    section(&mut bytes, 7, &exports);
    section(&mut bytes, 10, &code);
    let fns = candidates.iter()
        .map(|(on, params, ret, _)| JitFn { name: on.signal_name.clone(), params: params.clone(), ret: *ret })
        .collect();
    Some(JitModule { bytes, fns })
}
