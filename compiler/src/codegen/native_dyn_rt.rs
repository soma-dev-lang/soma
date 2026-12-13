// Runtime of the dynamic native mode (see codegen/native_dyn.rs). This file
// is NOT a module of the compiler: it is the head of every generated crate
// (`include_str!`). It implements the plain cases of the language exactly as
// the interpreter does, and nothing else: whatever is unusual either asks
// the host (`host`, the interpreter's own code, through one callback) or
// stops (`bail`), and the handler — which is pure — runs again interpreted.
#![allow(warnings)]
use std::cell::{Cell, RefCell};
use std::rc::Rc;

// ── Small blocks ─────────────────────────────────────────────────────
// A program over lists and maps allocates and frees small blocks all the
// time (a string, a map of three entries, a list cell). Those come from
// free lists by size, one push or pop each; anything above 256 bytes is the
// system's. The memory of the small blocks is kept and reused, not given
// back: its size is the largest the program held at once.
mod pool {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::UnsafeCell;
    use std::sync::atomic::{AtomicBool, Ordering};

    const MAX: usize = 256;
    const CLASSES: usize = MAX / 16;
    const CHUNK: usize = 1 << 18;

    struct State { free: [*mut u8; CLASSES], cur: *mut u8, left: usize }
    pub struct Pool { lock: AtomicBool, st: UnsafeCell<State> }
    // one holder at a time (`lock`)
    unsafe impl Sync for Pool {}

    impl Pool {
        pub const fn new() -> Self {
            Pool { lock: AtomicBool::new(false), st: UnsafeCell::new(State { free: [std::ptr::null_mut(); CLASSES], cur: std::ptr::null_mut(), left: 0 }) }
        }
        #[inline]
        fn small(l: &Layout) -> bool { l.size() <= MAX && l.size() > 0 && l.align() <= 16 }
        #[inline]
        fn hold(&self) { while self.lock.swap(true, Ordering::Acquire) { std::hint::spin_loop(); } }
        #[inline]
        fn release(&self) { self.lock.store(false, Ordering::Release); }
    }

    unsafe impl GlobalAlloc for Pool {
        #[inline]
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            if !Pool::small(&l) { return System.alloc(l); }
            let class = (l.size() - 1) >> 4;
            self.hold();
            let st = &mut *self.st.get();
            let head = st.free[class];
            let block = if !head.is_null() {
                st.free[class] = *(head as *mut *mut u8);
                head
            } else {
                let size = (class + 1) << 4;
                if st.left < size {
                    let chunk = System.alloc(Layout::from_size_align_unchecked(CHUNK, 16));
                    if chunk.is_null() { self.release(); return chunk; }
                    st.cur = chunk;
                    st.left = CHUNK;
                }
                let block = st.cur;
                st.cur = block.add(size);
                st.left -= size;
                block
            };
            self.release();
            block
        }
        #[inline]
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            if !Pool::small(&l) { return System.dealloc(p, l); }
            let class = (l.size() - 1) >> 4;
            self.hold();
            let st = &mut *self.st.get();
            *(p as *mut *mut u8) = st.free[class];
            st.free[class] = p;
            self.release();
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, new_size: usize) -> *mut u8 {
            let new = Layout::from_size_align_unchecked(new_size, l.align());
            if !Pool::small(&l) && !Pool::small(&new) { return System.realloc(p, l, new_size); }
            // same class: the block is already large enough
            if Pool::small(&l) && Pool::small(&new) && (l.size() - 1) >> 4 == (new_size - 1) >> 4 { return p; }
            let q = self.alloc(new);
            if !q.is_null() {
                std::ptr::copy_nonoverlapping(p, q, l.size().min(new_size));
                self.dealloc(p, l);
            }
            q
        }
    }
}

#[global_allocator]
static POOL: pool::Pool = pool::Pool::new();

#[derive(Clone)]
pub enum V {
    U,
    B(bool),
    I(i64),
    F(f64),
    S(Rc<String>),
    L(Rc<Vec<V>>),
    M(Rc<Mp>),
    /// a host value this code only carries (a variant, an Int past 64 bits):
    /// its encoded form, tag included
    X(Rc<Vec<u8>>),
}

// ── Maps: insertion order, as the interpreter's IndexMap ─────────────

#[derive(Clone, Default)]
pub struct Mp {
    pub e: Vec<(Rc<String>, V)>,
    /// open addressing over `e` (entry index + 1), kept only past 12 entries
    ix: Vec<u32>,
}

/// Two short texts, compared where they are (field names are a few bytes:
/// the call into memcmp cost more than the comparison).
#[inline(always)]
fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() { return false; }
    if a.len() > 16 { return a == b; }
    let mut i = 0;
    while i < a.len() { if a[i] != b[i] { return false; } i += 1; }
    true
}

#[inline]
fn hash_str(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h ^ (h >> 29)
}

impl Mp {
    pub fn with_capacity(n: usize) -> Mp { Mp { e: Vec::with_capacity(n), ix: Vec::new() } }
    #[inline]
    pub fn len(&self) -> usize { self.e.len() }
    fn rebuild(&mut self) {
        self.ix.clear();
        if self.e.len() <= 12 { return; }
        let cap = (self.e.len() * 2).next_power_of_two().max(32);
        self.ix.resize(cap, 0);
        for i in 0..self.e.len() {
            let mut p = (hash_str(&self.e[i].0) as usize) & (cap - 1);
            while self.ix[p] != 0 { p = (p + 1) & (cap - 1); }
            self.ix[p] = i as u32 + 1;
        }
    }
    #[inline]
    pub fn find(&self, k: &str) -> Option<usize> {
        if self.ix.is_empty() {
            for (i, (key, _)) in self.e.iter().enumerate() {
                if same(key.as_bytes(), k.as_bytes()) { return Some(i); }
            }
            return None;
        }
        let cap = self.ix.len();
        let mut p = (hash_str(k) as usize) & (cap - 1);
        loop {
            let slot = self.ix[p];
            if slot == 0 { return None; }
            let i = slot as usize - 1;
            if self.e[i].0.as_str() == k { return Some(i); }
            p = (p + 1) & (cap - 1);
        }
    }
    #[inline]
    pub fn get(&self, k: &str) -> Option<&V> { self.find(k).map(|i| &self.e[i].1) }
    /// A key that is one of the program's constants is usually the very
    /// string the map was built with: identity first, text after.
    #[inline]
    pub fn get_rc(&self, k: &Rc<String>) -> Option<&V> {
        if self.ix.is_empty() {
            for (key, v) in self.e.iter() { if Rc::ptr_eq(key, k) { return Some(v); } }
        }
        self.get(k.as_str())
    }
    #[inline]
    pub fn has(&self, k: &str) -> bool { self.find(k).is_some() }
    pub fn insert(&mut self, k: Rc<String>, v: V) {
        match self.find(&k) {
            Some(i) => self.e[i].1 = v,
            None => {
                self.e.push((k, v));
                if self.e.len() > 12 {
                    if self.ix.is_empty() || self.e.len() * 2 > self.ix.len() { self.rebuild(); } else {
                        let cap = self.ix.len();
                        let i = self.e.len() - 1;
                        let mut p = (hash_str(&self.e[i].0) as usize) & (cap - 1);
                        while self.ix[p] != 0 { p = (p + 1) & (cap - 1); }
                        self.ix[p] = i as u32 + 1;
                    }
                }
            }
        }
    }
    /// shift_remove: the order of the others is kept
    pub fn remove(&mut self, k: &str) {
        if let Some(i) = self.find(k) {
            self.e.remove(i);
            self.rebuild();
        }
    }
}

// ── Stopping, and the per-thread context ─────────────────────────────

pub struct Bail;

#[cold]
#[inline(never)]
pub fn bail() -> ! { std::panic::resume_unwind(Box::new(Bail)) }

pub struct Cx {
    pub depth: Cell<u32>,
    /// the string constants of the program
    pub k: Vec<V>,
    /// its list literals of constants, built once
    pub l: Vec<V>,
    /// for those of strings only: the table `contains` asks
    pub sets: Vec<Option<Members>>,
}

pub struct Depth<'a>(&'a Cx);
impl<'a> Drop for Depth<'a> {
    #[inline]
    fn drop(&mut self) { self.0.depth.set(self.0.depth.get() - 1); }
}
impl Cx {
    #[inline]
    pub fn enter(&self) -> Depth<'_> {
        let d = self.depth.get() + 1;
        // the interpreter's own limit is 512 handler frames: well before it,
        // the handler goes back there and gets the interpreter's answer
        if d > 200 { bail(); }
        self.depth.set(d);
        Depth(self)
    }
}

// ── The wire: one encoding, both ways ────────────────────────────────
// 0 ()  1 false  2 true  3 Int(i64)  4 Float(bits)  5 String  6 List  7 Map
// 9 variant  10 Int past 64 bits (decimal text) — 9 and 10 are carried, not read

fn put_u32(out: &mut Vec<u8>, n: usize) { out.extend_from_slice(&(n as u32).to_le_bytes()); }
fn put_str(out: &mut Vec<u8>, t: &str) { put_u32(out, t.len()); out.extend_from_slice(t.as_bytes()); }
fn get_u32(b: &[u8], p: &mut usize) -> usize {
    let n = u32::from_le_bytes([b[*p], b[*p + 1], b[*p + 2], b[*p + 3]]) as usize;
    *p += 4;
    n
}

pub fn enc(v: &V, out: &mut Vec<u8>) {
    match v {
        V::U => out.push(0),
        V::B(false) => out.push(1),
        V::B(true) => out.push(2),
        V::I(i) => { out.push(3); out.extend_from_slice(&i.to_le_bytes()); }
        V::F(f) => { out.push(4); out.extend_from_slice(&f.to_bits().to_le_bytes()); }
        V::S(s) => { out.push(5); put_u32(out, s.len()); out.extend_from_slice(s.as_bytes()); }
        V::L(xs) => { out.push(6); put_u32(out, xs.len()); for x in xs.iter() { enc(x, out); } }
        V::M(m) => {
            out.push(7);
            put_u32(out, m.e.len());
            for (k, x) in m.e.iter() { put_u32(out, k.len()); out.extend_from_slice(k.as_bytes()); enc(x, out); }
        }
        V::X(raw) => out.extend_from_slice(raw),
    }
}

fn skip_str(b: &[u8], p: &mut usize) { let n = get_u32(b, p); *p += n; }

/// The end of the value that starts at `p` (for the carried ones).
fn skip(b: &[u8], p: &mut usize) {
    let tag = b[*p];
    *p += 1;
    match tag {
        0 | 1 | 2 => {}
        3 | 4 => *p += 8,
        5 | 10 => skip_str(b, p),
        6 => { let n = get_u32(b, p); for _ in 0..n { skip(b, p); } }
        7 => { let n = get_u32(b, p); for _ in 0..n { skip_str(b, p); skip(b, p); } }
        9 => {
            skip_str(b, p);
            skip_str(b, p);
            let kind = b[*p];
            *p += 1;
            match kind {
                1 => { let n = get_u32(b, p); for _ in 0..n { skip(b, p); } }
                2 => { let n = get_u32(b, p); for _ in 0..n { skip_str(b, p); skip(b, p); } }
                _ => {}
            }
        }
        _ => bail(),
    }
}

pub fn dec(b: &[u8], p: &mut usize) -> V {
    let tag = b[*p];
    match tag {
        0 => { *p += 1; V::U }
        1 => { *p += 1; V::B(false) }
        2 => { *p += 1; V::B(true) }
        3 => { let mut a = [0u8; 8]; a.copy_from_slice(&b[*p + 1..*p + 9]); *p += 9; V::I(i64::from_le_bytes(a)) }
        4 => { let mut a = [0u8; 8]; a.copy_from_slice(&b[*p + 1..*p + 9]); *p += 9; V::F(f64::from_bits(u64::from_le_bytes(a))) }
        5 => {
            *p += 1;
            let n = get_u32(b, p);
            let s = unsafe { std::str::from_utf8_unchecked(&b[*p..*p + n]) }.to_string();
            *p += n;
            V::S(Rc::new(s))
        }
        6 => {
            *p += 1;
            let n = get_u32(b, p);
            let mut xs = Vec::with_capacity(n);
            for _ in 0..n { xs.push(dec(b, p)); }
            V::L(Rc::new(xs))
        }
        7 => {
            *p += 1;
            let n = get_u32(b, p);
            let mut m = Mp::with_capacity(n);
            for _ in 0..n {
                let kn = get_u32(b, p);
                let k = unsafe { std::str::from_utf8_unchecked(&b[*p..*p + kn]) }.to_string();
                *p += kn;
                let v = dec(b, p);
                m.e.push((Rc::new(k), v));
            }
            m.rebuild();
            V::M(Rc::new(m))
        }
        _ => {
            let start = *p;
            skip(b, p);
            V::X(Rc::new(b[start..*p].to_vec()))
        }
    }
}

type HostFn = extern "C" fn(*const u8, usize, *const u8, usize, *mut *const u8, *mut usize) -> i32;
static mut HOST: Option<HostFn> = None;

#[no_mangle]
pub extern "C" fn _soma_dyn_init(cb: HostFn) { unsafe { HOST = Some(cb); } }

/// The host's operations on plain strings, asked without encoding a value:
/// (op, three strings, where the answer's text is) -> the answer, or -1
/// when the host leaves the question to the general call.
type TextFn = extern "C" fn(u32, *const u8, usize, *const u8, usize, *const u8, usize, *mut *const u8, *mut usize) -> i64;
static mut TEXT: Option<TextFn> = None;

#[no_mangle]
pub extern "C" fn _soma_dyn_init_text(cb: TextFn) { unsafe { TEXT = Some(cb); } }

fn text_op(op: u32, a: &str, b: &str, c: &str) -> Option<(i64, &'static [u8])> {
    let cb = (unsafe { TEXT })?;
    let mut out: *const u8 = std::ptr::null();
    let mut out_len: usize = 0;
    let r = cb(op, a.as_ptr(), a.len(), b.as_ptr(), b.len(), c.as_ptr(), c.len(), &mut out, &mut out_len);
    if r < 0 { return None; }
    // the host's buffer, valid until the next call to it
    let bytes: &'static [u8] = if out.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(out, out_len) } };
    Some((r, bytes))
}

pub fn b_regex_match(text: &V, pat: &V) -> V {
    if let (V::S(t), V::S(p)) = (text, pat) {
        if let Some((r, _)) = text_op(1, t, p, "") { return V::I(r); }
    }
    host("b:regex_match", &[text, pat])
}

pub fn b_regex_replace(text: &V, pat: &V, with: &V) -> V {
    if let (V::S(t), V::S(p), V::S(w)) = (text, pat, with) {
        if let Some((_, bytes)) = text_op(2, t, p, w) {
            if let Ok(s) = std::str::from_utf8(bytes) { return vs(s.to_string()); }
        }
    }
    host("b:regex_replace", &[text, pat, with])
}

thread_local! {
    static WIRE: RefCell<Vec<u8>> = RefCell::new(Vec::new());
    static OUT: RefCell<Vec<u8>> = RefCell::new(Vec::new());
}

/// Ask the interpreter: a builtin this code does not carry, an operator on
/// values it does not read. An error there stops the native run (the
/// interpreter then raises it itself, with its own words and position).
#[inline(never)]
pub fn host(op: &str, args: &[&V]) -> V {
    let Some(cb) = (unsafe { HOST }) else { bail() };
    let mut buf = WIRE.with(|w| std::mem::take(&mut *w.borrow_mut()));
    buf.clear();
    put_u32(&mut buf, args.len());
    for a in args { enc(a, &mut buf); }
    let mut out: *const u8 = std::ptr::null();
    let mut out_len: usize = 0;
    let rc = cb(op.as_ptr(), op.len(), buf.as_ptr(), buf.len(), &mut out, &mut out_len);
    WIRE.with(|w| *w.borrow_mut() = buf);
    if rc != 0 { bail(); }
    let bytes = unsafe { std::slice::from_raw_parts(out, out_len) };
    let mut p = 0;
    dec(bytes, &mut p)
}

/// The body of every exported entry: 0 = answered (in `out`), 1 = stopped.
pub fn entry(args: *const u8, len: usize, out: *mut *const u8, out_len: *mut usize, f: impl FnOnce(&Cx, &[V]) -> V) -> i32 {
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let bytes = unsafe { std::slice::from_raw_parts(args, len) };
        let mut p = 0;
        let n = get_u32(bytes, &mut p);
        let mut vals = Vec::with_capacity(n);
        for _ in 0..n { vals.push(dec(bytes, &mut p)); }
        CX.with(|cx| {
            cx.depth.set(0);
            let v = f(cx, &vals);
            OUT.with(|o| {
                let mut o = o.borrow_mut();
                o.clear();
                enc(&v, &mut o);
                unsafe { *out = o.as_ptr(); *out_len = o.len(); }
            });
        });
    }));
    match r { Ok(()) => 0, Err(_) => 1 }
}

// ── Values ───────────────────────────────────────────────────────────

#[inline]
pub fn vs(s: String) -> V { V::S(Rc::new(s)) }

/// The string of one ASCII character.
#[inline]
fn ch(b: u8) -> V { ASCII.with(|t| t[b as usize].clone()) }

// ── Machine integers: the names that only ever hold an Int ───────────

#[inline(always)]
pub fn as_i(v: &V) -> i64 { match v { V::I(n) => *n, _ => bail() } }
#[inline(always)]
pub fn ck_add(a: i64, b: i64) -> i64 { match a.checked_add(b) { Some(n) => n, None => bail() } }
#[inline(always)]
pub fn ck_sub(a: i64, b: i64) -> i64 { match a.checked_sub(b) { Some(n) => n, None => bail() } }
#[inline(always)]
pub fn ck_mul(a: i64, b: i64) -> i64 { match a.checked_mul(b) { Some(n) => n, None => bail() } }
#[inline]
pub fn len_i(a: &V) -> i64 { as_i(&b_len(a)) }
#[inline]
pub fn ord_i(a: &V) -> i64 { as_i(&b_ord(a)) }
#[inline]
pub fn ck_rem(a: i64, b: i64) -> i64 { as_i(&rem(&V::I(a), &V::I(b))) }

/// The characters of a text, one by one (`for c in split(text, "")`).
pub struct ChIt { s: Rc<String>, at: usize }
impl Iterator for ChIt {
    type Item = V;
    #[inline]
    fn next(&mut self) -> Option<V> {
        let b = *self.s.as_bytes().get(self.at)?;
        if b < 128 { self.at += 1; return Some(ch(b)); }
        let c = self.s[self.at..].chars().next()?;
        self.at += c.len_utf8();
        Some(vs(c.to_string()))
    }
}
pub fn chars_it(a: &V) -> ChIt { match a { V::S(s) => ChIt { s: s.clone(), at: 0 }, _ => bail() } }

#[inline]
pub fn truth(v: &V) -> bool { match v { V::B(b) => *b, V::U => false, _ => bail() } }
#[inline]
pub fn as_bool(v: &V) -> bool { match v { V::B(b) => *b, _ => bail() } }

/// The text a value is as a map key, when it is a plain one.
#[inline]
fn key_of(v: &V) -> Rc<String> {
    match v {
        V::S(s) => s.clone(),
        V::I(i) => Rc::new(i.to_string()),
        V::B(b) => Rc::new(b.to_string()),
        _ => bail(),
    }
}

fn has_num(xs: &[V]) -> bool { xs.iter().any(|x| matches!(x, V::I(_) | V::F(_) | V::L(_) | V::X(_))) }

/// The common cases of `add`, written where it is called.
#[inline(always)]
pub fn add(a: &V, b: &V) -> V {
    match (a, b) {
        (V::I(x), V::I(y)) => match x.checked_add(*y) { Some(z) => V::I(z), None => bail() },
        _ => add_slow(a, b),
    }
}
#[inline(never)]
fn add_slow(a: &V, b: &V) -> V {
    match (a, b) {
        (V::I(x), V::I(y)) => match x.checked_add(*y) { Some(z) => V::I(z), None => bail() },
        (V::S(x), V::S(y)) => {
            let mut s = String::with_capacity(x.len() + y.len());
            s.push_str(x);
            s.push_str(y);
            vs(s)
        }
        (V::F(x), V::F(y)) => V::F(x + y),
        (V::F(x), V::I(y)) => V::F(x + *y as f64),
        (V::I(x), V::F(y)) => V::F(*x as f64 + y),
        (V::L(x), V::L(y)) if !has_num(x) && !has_num(y) => {
            let mut out = Vec::with_capacity(x.len() + y.len());
            out.extend(x.iter().cloned());
            out.extend(y.iter().cloned());
            V::L(Rc::new(out))
        }
        _ => host("bin:+", &[a, b]),
    }
}

/// `x = x + r`: a String or a List grows in place when nothing else holds it.
pub fn add_assign(x: &mut V, r: V) {
    match (&mut *x, &r) {
        (V::S(s), V::S(t)) => {
            if s.len() >= LONG_TEXT && Rc::strong_count(s) == 2 { let_go(s); }
            Rc::make_mut(s).push_str(t);
        }
        (V::L(xs), V::L(ys)) if !has_num(xs) && !has_num(ys) => { Rc::make_mut(xs).extend(ys.iter().cloned()); }
        _ => { let v = add(x, &r); *x = v; }
    }
}

/// The common cases of `sub`, written where it is called.
#[inline(always)]
pub fn sub(a: &V, b: &V) -> V {
    match (a, b) {
        (V::I(x), V::I(y)) => match x.checked_sub(*y) { Some(z) => V::I(z), None => bail() },
        _ => sub_slow(a, b),
    }
}
#[inline(never)]
fn sub_slow(a: &V, b: &V) -> V {
    match (a, b) {
        (V::I(x), V::I(y)) => match x.checked_sub(*y) { Some(z) => V::I(z), None => bail() },
        (V::F(x), V::F(y)) => V::F(x - y),
        (V::F(x), V::I(y)) => V::F(x - *y as f64),
        (V::I(x), V::F(y)) => V::F(*x as f64 - y),
        _ => host("bin:-", &[a, b]),
    }
}

pub fn mul(a: &V, b: &V) -> V {
    match (a, b) {
        (V::I(x), V::I(y)) => match x.checked_mul(*y) { Some(z) => V::I(z), None => bail() },
        (V::F(x), V::F(y)) => V::F(x * y),
        (V::F(x), V::I(y)) => V::F(x * *y as f64),
        (V::I(x), V::F(y)) => V::F(*x as f64 * y),
        _ => host("bin:*", &[a, b]),
    }
}

pub fn div(a: &V, b: &V) -> V {
    match (a, b) {
        (V::I(x), V::I(y)) => {
            if *y == 0 { bail(); }
            match x.checked_rem(*y) {
                Some(0) => V::I(x / y),
                Some(_) if x.unsigned_abs() <= (1u64 << 53) && y.unsigned_abs() <= (1u64 << 53) => V::F(*x as f64 / *y as f64),
                _ => bail(),
            }
        }
        (V::F(x), V::F(y)) => V::F(x / y),
        (V::F(x), V::I(y)) => V::F(x / *y as f64),
        (V::I(x), V::F(y)) => V::F(*x as f64 / y),
        _ => host("bin:/", &[a, b]),
    }
}

pub fn rem(a: &V, b: &V) -> V {
    match (a, b) {
        (V::I(x), V::I(y)) => {
            if *y == 0 { bail(); }
            V::I(x.checked_rem(*y).unwrap_or(0))
        }
        (V::F(x), V::F(y)) => V::F(x % y),
        (V::F(x), V::I(y)) => V::F(x % *y as f64),
        (V::I(x), V::F(y)) => V::F(*x as f64 % y),
        _ => host("bin:%", &[a, b]),
    }
}

/// `-x` (the parser's zero-width `0 - x`)
pub fn neg(a: &V) -> V {
    match a {
        V::I(x) => match 0i64.checked_sub(*x) { Some(z) => V::I(z), None => bail() },
        V::F(f) => V::F(-f),
        _ => bail(),
    }
}

#[inline]
fn str_eq(x: &Rc<String>, y: &Rc<String>) -> bool { Rc::ptr_eq(x, y) || x.as_str() == y.as_str() }

fn host_cmp(op: &str, a: &V, b: &V) -> bool {
    match host(op, &[a, b]) { V::B(r) => r, _ => bail() }
}

/// The common cases of `eq`, written where it is called.
#[inline(always)]
pub fn eq(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::I(x), V::I(y)) => x == y,
        (V::S(x), V::S(y)) => Rc::ptr_eq(x, y) || (x.len() == y.len() && x.as_bytes() == y.as_bytes()),
        _ => eq_slow(a, b),
    }
}
#[inline(never)]
fn eq_slow(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::I(x), V::I(y)) => x == y,
        (V::S(x), V::S(y)) => str_eq(x, y),
        // `()` equals `()` and nothing else (the interpreter's first test)
        (V::U, V::U) => true,
        (V::U, _) | (_, V::U) => false,
        // two lists: equal when their elements are, in order
        (V::L(_), V::L(_)) => match deq(a, b) { Some(r) => r, None => host_cmp("cmp:==", a, b) },
        (V::L(_), _) | (_, V::L(_)) | (V::X(_), _) | (_, V::X(_)) => host_cmp("cmp:==", a, b),
        (V::U, V::U) => true,
        (V::U, _) | (_, V::U) => false,
        (V::B(x), V::B(y)) => x == y,
        (V::F(x), V::F(y)) => x == y,
        _ => host_cmp("cmp:==", a, b),
    }
}
/// The common cases of `ne`, written where it is called.
#[inline(always)]
pub fn ne(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::I(x), V::I(y)) => x != y,
        (V::S(x), V::S(y)) => !(Rc::ptr_eq(x, y) || (x.len() == y.len() && x.as_bytes() == y.as_bytes())),
        _ => ne_slow(a, b),
    }
}
#[inline(never)]
fn ne_slow(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::I(x), V::I(y)) => x != y,
        (V::S(x), V::S(y)) => !str_eq(x, y),
        (V::U, V::U) => false,
        (V::U, _) | (_, V::U) => true,
        (V::L(_), V::L(_)) => match deq(a, b) { Some(r) => !r, None => host_cmp("cmp:!=", a, b) },
        (V::L(_), _) | (_, V::L(_)) | (V::X(_), _) | (_, V::X(_)) => host_cmp("cmp:!=", a, b),
        (V::U, V::U) => false,
        (V::U, _) | (_, V::U) => true,
        (V::B(x), V::B(y)) => x != y,
        (V::F(x), V::F(y)) => x != y,
        _ => host_cmp("cmp:!=", a, b),
    }
}
/// The common cases of `lt`, written where it is called.
#[inline(always)]
pub fn lt(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::I(x), V::I(y)) => x < y,
        _ => lt_slow(a, b),
    }
}
#[inline(never)]
fn lt_slow(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::I(x), V::I(y)) => x < y,
        (V::F(x), V::F(y)) => x < y,
        (V::S(x), V::S(y)) => x.as_str() < y.as_str(),
        _ => host_cmp("cmp:<", a, b),
    }
}
/// The common cases of `gt`, written where it is called.
#[inline(always)]
pub fn gt(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::I(x), V::I(y)) => x > y,
        _ => gt_slow(a, b),
    }
}
#[inline(never)]
fn gt_slow(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::I(x), V::I(y)) => x > y,
        (V::F(x), V::F(y)) => x > y,
        (V::S(x), V::S(y)) => x.as_str() > y.as_str(),
        _ => host_cmp("cmp:>", a, b),
    }
}
/// The common cases of `le`, written where it is called.
#[inline(always)]
pub fn le(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::I(x), V::I(y)) => x <= y,
        _ => le_slow(a, b),
    }
}
#[inline(never)]
fn le_slow(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::I(x), V::I(y)) => x <= y,
        (V::F(x), V::F(y)) => x <= y,
        (V::S(x), V::S(y)) => x.as_str() <= y.as_str(),
        _ => host_cmp("cmp:<=", a, b),
    }
}
/// The common cases of `ge`, written where it is called.
#[inline(always)]
pub fn ge(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::I(x), V::I(y)) => x >= y,
        _ => ge_slow(a, b),
    }
}
#[inline(never)]
fn ge_slow(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::I(x), V::I(y)) => x >= y,
        (V::F(x), V::F(y)) => x >= y,
        (V::S(x), V::S(y)) => x.as_str() >= y.as_str(),
        _ => host_cmp("cmp:>=", a, b),
    }
}

/// Structural equality (contains, index_of, match): None = ask the host.
fn deq(a: &V, b: &V) -> Option<bool> {
    Some(match (a, b) {
        (V::I(x), V::I(y)) => x == y,
        (V::S(x), V::S(y)) => str_eq(x, y),
        (V::B(x), V::B(y)) => x == y,
        (V::U, V::U) => true,
        (V::F(x), V::F(y)) => x == y,
        (V::I(_), V::F(_)) | (V::F(_), V::I(_)) => return None,
        (V::X(_), V::X(_)) => return None,
        (V::L(x), V::L(y)) => {
            if x.len() != y.len() { return Some(false); }
            for (p, q) in x.iter().zip(y.iter()) { if !deq(p, q)? { return Some(false); } }
            true
        }
        (V::M(x), V::M(y)) => {
            if x.len() != y.len() { return Some(false); }
            for (k, v) in x.e.iter() {
                match y.get(k) { Some(w) => { if !deq(v, w)? { return Some(false); } } None => return Some(false) }
            }
            true
        }
        _ => false,
    })
}

// ── Reading ──────────────────────────────────────────────────────────

#[inline]
fn kstr(k: &V) -> &str { match k { V::S(s) => s.as_str(), _ => bail() } }

/// `t.name`
#[inline]
pub fn field(t: &V, k: &V) -> V {
    match t {
        V::M(m) => {
            let V::S(krc) = k else { bail() };
            if let Some(v) = m.get_rc(krc) { return v.clone(); }
            let ks = krc.as_str();
            if m.has("_type") || m.has("_variant") { return V::U; }
            match ks {
                "keys" => V::L(Rc::new(m.e.iter().map(|(key, _)| V::S(key.clone())).collect())),
                "values" => V::L(Rc::new(m.e.iter().map(|(_, v)| v.clone()).collect())),
                "length" | "len" | "size" => V::I(m.len() as i64),
                _ => V::U,
            }
        }
        V::L(xs) => match kstr(k) {
            "length" | "len" | "size" => V::I(xs.len() as i64),
            "first" => xs.first().cloned().unwrap_or(V::U),
            "last" => xs.last().cloned().unwrap_or(V::U),
            _ => bail(),
        },
        V::S(s) => match kstr(k) {
            "length" | "len" | "size" => V::I(s.chars().count() as i64),
            _ => bail(),
        },
        V::X(raw) => x_field(raw, kstr(k)),
        _ => bail(),
    }
}

/// A field of a variant with named fields, read where the host wrote it
/// (tag 9, type, variant, 2, the fields). Anything else about a carried
/// value — a field it does not have, a variant without names — is the
/// interpreter's to answer.
fn x_field(raw: &[u8], name: &str) -> V {
    if raw.first() != Some(&9) { bail(); }
    let mut p = 1;
    skip_str(raw, &mut p);
    skip_str(raw, &mut p);
    if raw[p] != 2 { bail(); }
    p += 1;
    let n = get_u32(raw, &mut p);
    for _ in 0..n {
        let kn = get_u32(raw, &mut p);
        let hit = &raw[p..p + kn] == name.as_bytes();
        p += kn;
        if hit { return dec(raw, &mut p); }
        skip(raw, &mut p);
    }
    bail()
}

/// `sum(xs)` of Ints: exact, and an Int past 64 bits is the host's.
pub fn b_sum(a: &V) -> V {
    if let V::L(xs) = a {
        let mut acc: i128 = 0;
        let mut ints = true;
        for x in xs.iter() { match x { V::I(n) => acc += *n as i128, _ => { ints = false; break; } } }
        if ints { if let Ok(n) = i64::try_from(acc) { return V::I(n); } }
    }
    host("b:sum", &[a])
}

/// `to_float(x)`: an Int of 64 bits has a Float; a Float is itself.
pub fn b_to_float(a: &V) -> V {
    match a { V::I(n) => V::F(*n as f64), V::F(_) => a.clone(), _ => host("b:to_float", &[a]) }
}

/// `to_int(x)`: a Float inside 64 bits, cut toward zero; an Int is itself.
pub fn b_to_int(a: &V) -> V {
    match a {
        V::I(_) => a.clone(),
        V::F(f) if f.is_finite() && f.abs() < 9.223372036854775e18 => V::I(*f as i64),
        _ => host("b:to_int", &[a]),
    }
}

#[inline]
fn pos(i: &V, len: usize) -> usize {
    let V::I(raw) = i else { bail() };
    let k = if *raw < 0 { *raw + len as i64 } else { *raw };
    if k < 0 || k as usize >= len { bail(); }
    k as usize
}

/// `t[i]`
// ── A long text read by position ─────────────────────────────────────

/// Where the characters of a long text are: nothing to know when it is
/// ASCII (a character is a byte), the byte each one starts at otherwise.
/// A scanner that reads its source by position asks at every character.
///
/// The answer is kept for a few long texts (`KEPT`), each held here. A text
/// is taken in the second time it is asked about — one asked once pays what
/// it always paid, and no table is built for it. When every place is held
/// by a text still alive elsewhere, a new one takes the place of the least
/// recently asked only after it was asked often enough to have paid for its
/// table (one ask for every `ADMIT` bytes): texts read in turn, more of them
/// than there are places, cost what they cost before these tables existed,
/// not a table at every read.
#[derive(Clone)]
pub enum Chars { Ascii, At(Rc<Vec<u32>>) }

const LONG_TEXT: usize = 160;
const KEPT: usize = 8;
const WAITING: usize = 8;
const ADMIT: usize = 32;

struct Long {
    /// most recently asked last
    kept: Vec<(Rc<String>, Chars)>,
    /// the texts asked about and not taken in: where each is, and how often it was asked
    waiting: [(usize, u32); WAITING],
}

thread_local! {
    static LONG: RefCell<Long> = const { RefCell::new(Long { kept: Vec::new(), waiting: [(0, 0); WAITING] }) };
}

/// None for a short text (reading it through costs less than asking), and
/// for a long one not taken in.
#[inline]
fn chars_of(s: &Rc<String>) -> Option<Chars> {
    if s.len() < LONG_TEXT || s.len() > u32::MAX as usize { return None; }
    chars_of_long(s)
}

fn chars_of_long(s: &Rc<String>) -> Option<Chars> {
    LONG.with(|c| {
        let mut c = c.borrow_mut();
        let c = &mut *c;
        // the last one asked is the one asked again
        if let Some((t, known)) = c.kept.last() { if Rc::ptr_eq(t, s) { return Some(known.clone()); } }
        if let Some(i) = c.kept.iter().rposition(|(t, _)| Rc::ptr_eq(t, s)) {
            let e = c.kept.remove(i);
            let known = e.1.clone();
            c.kept.push(e);
            return Some(known);
        }
        let at = Rc::as_ptr(s) as usize;
        let slot = match c.waiting.iter().position(|(p, _)| *p == at) {
            Some(i) => i,
            None => {
                // in the place of the one asked least
                let i = (0..WAITING).min_by_key(|i| c.waiting[*i].1).unwrap_or(0);
                c.waiting[i] = (at, 0);
                i
            }
        };
        c.waiting[slot].1 = c.waiting[slot].1.saturating_add(1);
        let asked = c.waiting[slot].1 as usize;
        if asked < 2 { return None; }
        if c.kept.len() >= KEPT {
            // a text nothing else holds is not read again
            c.kept.retain(|(t, _)| Rc::strong_count(t) > 1);
        }
        if c.kept.len() >= KEPT {
            if asked.saturating_mul(ADMIT) < s.len() { return None; }
            c.kept.remove(0);
        }
        c.waiting[slot] = (0, 0);
        let known = if s.is_ascii() { Chars::Ascii } else {
            let mut at: Vec<u32> = s.char_indices().map(|(b, _)| b as u32).collect();
            at.push(s.len() as u32);
            Chars::At(Rc::new(at))
        };
        c.kept.push((s.clone(), known.clone()));
        Some(known)
    })
}

/// A text about to be written in place: it is given back if only the
/// tables above still hold it (`s = s + piece` in a loop that also reads
/// `len(s)` copied the text at every turn otherwise).
#[cold]
fn let_go(s: &Rc<String>) {
    LONG.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(i) = c.kept.iter().position(|(t, _)| Rc::ptr_eq(t, s)) { c.kept.remove(i); }
    })
}

#[inline]
pub fn index(t: &V, i: &V) -> V {
    match t {
        V::L(xs) => xs[pos(i, xs.len())].clone(),
        V::M(m) => {
            if matches!(i, V::U) { return V::U; }
            let k = key_of(i);
            m.get(&k).cloned().unwrap_or(V::U)
        }
        V::S(s) => {
            match chars_of(s) {
                Some(Chars::Ascii) => return ch(s.as_bytes()[pos(i, s.len())]),
                Some(Chars::At(at)) => {
                    let p = pos(i, at.len() - 1);
                    let piece = &s[at[p] as usize..at[p + 1] as usize];
                    return if piece.len() == 1 { ch(piece.as_bytes()[0]) } else { vs(piece.to_string()) };
                }
                None => {}
            }
            // a position below the length of an ASCII prefix is a byte
            if let V::I(raw) = i {
                if *raw >= 0 && (*raw as usize) < s.len() && s.as_bytes()[..=*raw as usize].is_ascii() {
                    return ch(s.as_bytes()[*raw as usize]);
                }
            }
            if s.is_ascii() {
                let p = pos(i, s.len());
                return ch(s.as_bytes()[p]);
            }
            let n = s.chars().count();
            let p = pos(i, n);
            vs(s.chars().nth(p).unwrap().to_string())
        }
        _ => bail(),
    }
}

/// What a field or an element read is: the value where it lies, or one made for the read.
pub enum Bw<'a> { R(&'a V), O(V) }
impl<'a> std::ops::Deref for Bw<'a> {
    type Target = V;
    #[inline]
    fn deref(&self) -> &V { match self { Bw::R(v) => v, Bw::O(v) => v } }
}

#[inline]
pub fn field_ref<'a>(t: &'a V, k: &V) -> Bw<'a> {
    if let (V::M(m), V::S(krc)) = (t, k) {
        if let Some(v) = m.get_rc(krc) { return Bw::R(v); }
    }
    Bw::O(field(t, k))
}

#[inline]
pub fn index_ref<'a>(t: &'a V, i: &V) -> Bw<'a> {
    if let (V::L(xs), V::I(n)) = (t, i) {
        if *n >= 0 && (*n as usize) < xs.len() { return Bw::R(&xs[*n as usize]); }
    }
    Bw::O(index(t, i))
}

/// A struct variant whose fields have their declared plain types, as the
/// host encodes one (tag 9, type, variant, 2, fields in declared order).
pub fn variant_x(ty: &str, variant: &str, fields: &[(&str, &V)]) -> V {
    let mut out = Vec::with_capacity(32 + ty.len() + variant.len());
    out.push(9);
    put_str(&mut out, ty);
    put_str(&mut out, variant);
    out.push(2);
    put_u32(&mut out, fields.len());
    for (k, v) in fields { put_str(&mut out, k); enc(v, &mut out); }
    V::X(Rc::new(out))
}

/// `xs[i] = v` / `m[k] = v` on a local
pub fn index_set(t: &mut V, i: V, v: V) {
    match t {
        V::L(xs) => { let p = pos(&i, xs.len()); Rc::make_mut(xs)[p] = v; }
        V::M(m) => {
            if matches!(i, V::U) { bail(); }
            let k = key_of(&i);
            if k.as_str() == "_status" { bail(); }
            Rc::make_mut(m).insert(k, v);
        }
        _ => bail(),
    }
}

/// `xs.push(v)` as a statement on a local list
#[inline]
pub fn push_mut(t: &mut V, v: V) -> bool {
    match t { V::L(xs) => { Rc::make_mut(xs).push(v); true } _ => false }
}

/// `m.set(k, v)` / `m.put(k, v)` as a statement on a local map
pub fn set_mut(t: &mut V, k: &V, v: V) -> bool {
    match t {
        V::M(m) => {
            if matches!(k, V::U) { bail(); }
            Rc::make_mut(m).insert(key_of(k), v);
            true
        }
        _ => false,
    }
}

/// `m.delete(k)` / `m.remove(k)` as a statement on a local map
pub fn del_mut(t: &mut V, k: &V) -> bool {
    match t {
        V::M(m) => {
            if matches!(k, V::U) { bail(); }
            let key = key_of(k);
            Rc::make_mut(m).remove(&key);
            true
        }
        _ => false,
    }
}

/// `x = push(x, a…)` / `append` / `list`: the list grows in place
pub fn append_assign(t: &mut V, name: &str, tail: Vec<V>) {
    match t {
        V::L(xs) => { Rc::make_mut(xs).extend(tail); }
        _ => {
            let mut all: Vec<&V> = vec![&*t];
            all.extend(tail.iter());
            let v = host(&format!("b:{}", name), &all);
            *t = v;
        }
    }
}

fn plain_keys(pairs: &[V]) -> bool {
    pairs.chunks(2).all(|p| match &p[0] { V::S(k) => k.as_str() != "_status", V::I(_) => true, _ => false })
}

/// `m = with(m, k, v, …)`: the map is written in place
pub fn with_assign(t: &mut V, pairs: Vec<V>) {
    if let V::M(m) = t {
        if plain_keys(&pairs) {
            let m = Rc::make_mut(m);
            let mut it = pairs.into_iter();
            while let (Some(k), Some(v)) = (it.next(), it.next()) { m.insert(key_of(&k), v); }
            return;
        }
    }
    let mut all: Vec<&V> = vec![&*t];
    all.extend(pairs.iter());
    let v = host("b:with", &all);
    *t = v;
}

/// `m = without(m, k, …)`
pub fn without_assign(t: &mut V, keys: Vec<V>) {
    if let V::M(m) = t {
        if keys.iter().all(|k| matches!(k, V::S(_) | V::I(_))) {
            let m = Rc::make_mut(m);
            for k in &keys { m.remove(&key_of(k)); }
            return;
        }
    }
    let mut all: Vec<&V> = vec![&*t];
    all.extend(keys.iter());
    let v = host("b:without", &all);
    *t = v;
}

// ── Iteration ────────────────────────────────────────────────────────

pub struct It { xs: Rc<Vec<V>>, i: usize }
impl Iterator for It {
    type Item = V;
    #[inline]
    fn next(&mut self) -> Option<V> {
        let v = self.xs.get(self.i)?.clone();
        self.i += 1;
        Some(v)
    }
}

thread_local! {
    /// the 128 one-character ASCII strings: a lexer reads its text one
    /// character at a time, and each used to be an allocation
    static ASCII: Vec<V> = (0u8..128).map(|b| V::S(Rc::new((b as char).to_string()))).collect();
    static CX: Cx = make_cx();
    static K_KEY: Rc<String> = Rc::new("key".to_string());
    static K_VALUE: Rc<String> = Rc::new("value".to_string());
}

/// `for x in v`
pub fn iter(v: V) -> It {
    match v {
        V::L(xs) => It { xs, i: 0 },
        V::U => It { xs: Rc::new(Vec::new()), i: 0 },
        V::M(m) => {
            let kk = K_KEY.with(|k| k.clone());
            let kv = K_VALUE.with(|k| k.clone());
            let xs = m.e.iter().map(|(k, x)| {
                let mut e = Mp::with_capacity(2);
                e.e.push((kk.clone(), V::S(k.clone())));
                e.e.push((kv.clone(), x.clone()));
                V::M(Rc::new(e))
            }).collect();
            It { xs: Rc::new(xs), i: 0 }
        }
        V::S(s) => {
            let xs = s.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).filter(|l| !l.is_empty()).map(|l| vs(l.to_string())).collect();
            It { xs: Rc::new(xs), i: 0 }
        }
        _ => bail(),
    }
}

pub struct RangeIt { i: i64, end: i64, step: i64, done: bool }
impl Iterator for RangeIt {
    type Item = V;
    #[inline]
    fn next(&mut self) -> Option<V> {
        if self.done { return None; }
        if if self.step > 0 { self.i < self.end } else { self.i > self.end } {
            let v = self.i;
            match self.i.checked_add(self.step) { Some(n) => self.i = n, None => self.done = true }
            Some(V::I(v))
        } else { None }
    }
}

/// `for i in range(a, b)` / `range(a, b, step)`, without the list
#[inline]
pub fn range_it(a: &V, b: &V, step: Option<&V>) -> RangeIt {
    let (V::I(start), V::I(end)) = (a, b) else { bail() };
    let step = match step { None => 1, Some(V::I(s)) => *s, Some(_) => bail() };
    if step == 0 { bail(); }
    RangeIt { i: *start, end: *end, step, done: false }
}

// ── Builtins: the plain cases; the rest is the host's ────────────────

#[inline]
pub fn b_len(a: &V) -> V {
    match a {
        V::L(xs) => V::I(xs.len() as i64),
        V::S(s) => V::I(match chars_of(s) {
            Some(Chars::Ascii) => s.len(),
            Some(Chars::At(at)) => at.len() - 1,
            None => if s.is_ascii() { s.len() } else { s.chars().count() },
        } as i64),
        V::M(m) => V::I(m.len() as i64),
        _ => bail(),
    }
}

/// `contains(list, text)` on a long list of strings asked again and again
/// (a selection of 400 rule codes, read once per token): the second time
/// the same list is asked, its strings are indexed. The list is held here,
/// so it is not written in place while the index stands.
pub struct Members { list: Rc<Vec<V>>, table: Vec<u32> }
thread_local! {
    static MEMBERS: RefCell<Vec<Members>> = RefCell::new(Vec::new());
    static LAST_ASKED: Cell<usize> = Cell::new(0);
}

fn members_of(xs: &Rc<Vec<V>>) -> Option<Members> {
    let cap = (xs.len() * 2).next_power_of_two();
    let mut table = vec![0u32; cap];
    for (i, x) in xs.iter().enumerate() {
        let V::S(s) = x else { return None };
        let mut p = (hash_str(s) as usize) & (cap - 1);
        while table[p] != 0 { p = (p + 1) & (cap - 1); }
        table[p] = i as u32 + 1;
    }
    Some(Members { list: xs.clone(), table })
}

fn member(xs: &Rc<Vec<V>>, n: &str) -> Option<bool> {
    let id = Rc::as_ptr(xs) as usize;
    let hit = MEMBERS.with(|c| {
        let c = c.borrow();
        let m = c.iter().find(|m| Rc::as_ptr(&m.list) as usize == id)?;
        let cap = m.table.len();
        let mut p = (hash_str(n) as usize) & (cap - 1);
        loop {
            let slot = m.table[p];
            if slot == 0 { return Some(false); }
            if let V::S(s) = &m.list[slot as usize - 1] { if s.as_str() == n { return Some(true); } }
            p = (p + 1) & (cap - 1);
        }
    });
    if hit.is_some() { return hit; }
    // asked twice in a row: worth an index
    if LAST_ASKED.with(|l| l.replace(id)) == id {
        if let Some(m) = members_of(xs) {
            MEMBERS.with(|c| {
                let mut c = c.borrow_mut();
                if c.len() >= 8 { c.remove(0); }
                c.push(m);
            });
            return member(xs, n);
        }
    }
    None
}

#[inline]
fn in_table(m: &Members, n: &str) -> bool {
    let cap = m.table.len();
    let mut p = (hash_str(n) as usize) & (cap - 1);
    loop {
        let slot = m.table[p];
        if slot == 0 { return false; }
        if let V::S(s) = &m.list[slot as usize - 1] { if s.as_str() == n { return true; } }
        p = (p + 1) & (cap - 1);
    }
}

/// `contains(["and", "as", …], x)` on a list literal of string constants.
#[inline]
pub fn c_contains(cx: &Cx, i: usize, x: &V) -> V {
    match (x, &cx.sets[i]) {
        (V::S(n), Some(m)) => V::B(in_table(m, n)),
        _ => b_contains(&cx.l[i], x),
    }
}

pub fn b_contains(a: &V, b: &V) -> V {
    match (a, b) {
        (V::S(h), V::S(n)) => V::B(h.contains(n.as_str())),
        (V::L(xs), V::S(n)) if xs.len() >= 24 && member(xs, n).is_some() => V::B(member(xs, n).unwrap()),
        (V::L(xs), _) => {
            // the common case first: text among texts, a number among numbers
            match b {
                V::S(n) => {
                    let mut odd = false;
                    for x in xs.iter() {
                        match x { V::S(s) => { if str_eq(s, n) { return V::B(true); } } V::X(_) => odd = true, _ => {} }
                    }
                    if !odd { return V::B(false); }
                }
                V::I(n) => {
                    let mut odd = false;
                    for x in xs.iter() {
                        match x { V::I(i) => { if i == n { return V::B(true); } } V::F(_) | V::X(_) => odd = true, _ => {} }
                    }
                    if !odd { return V::B(false); }
                }
                _ => {
                    let mut unknown = false;
                    for x in xs.iter() {
                        match deq(x, b) { Some(true) => return V::B(true), Some(false) => {} None => unknown = true }
                    }
                    if !unknown { return V::B(false); }
                }
            }
            host("b:contains", &[a, b])
        }
        (V::M(_), V::U) => V::B(false),
        (V::M(m), V::S(k)) => V::B(m.has(k)),
        (V::M(m), V::I(_)) => V::B(m.has(&key_of(b))),
        _ => host("b:contains", &[a, b]),
    }
}

#[inline]
fn clamp_index(i: i64, len: usize) -> usize {
    let len = len as i64;
    let i = if i < 0 { len + i } else { i };
    i.clamp(0, len) as usize
}

pub fn b_slice(args: &[&V]) -> V {
    let (start, end) = match args {
        [_, V::I(s)] => (*s, None),
        [_, V::I(s), V::U] => (*s, None),
        [_, V::I(s), V::I(e)] => (*s, Some(*e)),
        _ => return host("b:slice", args),
    };
    match args[0] {
        V::L(xs) => {
            let a = clamp_index(start, xs.len());
            let b = end.map(|e| clamp_index(e, xs.len())).unwrap_or(xs.len());
            V::L(Rc::new(if a < b { xs[a..b].to_vec() } else { Vec::new() }))
        }
        V::S(s) => {
            let known = chars_of(s);
            if let Some(Chars::At(at)) = &known {
                let n = at.len() - 1;
                let a = clamp_index(start, n);
                let b = end.map(|e| clamp_index(e, n)).unwrap_or(n);
                if a >= b { return vs(String::new()); }
                let piece = &s[at[a] as usize..at[b] as usize];
                return if piece.len() == 1 { ch(piece.as_bytes()[0]) } else { vs(piece.to_string()) };
            }
            if known.is_some() || s.is_ascii() {
                let a = clamp_index(start, s.len());
                let b = end.map(|e| clamp_index(e, s.len())).unwrap_or(s.len());
                if a + 1 == b { return ch(s.as_bytes()[a]); }
                if a == 0 && b == s.len() { return args[0].clone(); }
                return vs(if a < b { s[a..b].to_string() } else { String::new() });
            }
            let chars: Vec<char> = s.chars().collect();
            let a = clamp_index(start, chars.len());
            let b = end.map(|e| clamp_index(e, chars.len())).unwrap_or(chars.len());
            vs(if a < b { chars[a..b].iter().collect() } else { String::new() })
        }
        _ => host("b:slice", args),
    }
}

pub fn b_starts_with(a: &V, b: &V) -> V {
    match (a, b) { (V::S(s), V::S(p)) => V::B(s.starts_with(p.as_str())), _ => bail() }
}
pub fn b_ends_with(a: &V, b: &V) -> V {
    match (a, b) { (V::S(s), V::S(p)) => V::B(s.ends_with(p.as_str())), _ => bail() }
}

pub fn b_join(a: &V, sep: &V) -> V {
    if let (V::L(xs), V::S(sep)) = (a, sep) {
        let mut out = String::new();
        for (i, x) in xs.iter().enumerate() {
            if i > 0 { out.push_str(sep); }
            match x {
                V::S(s) => out.push_str(s),
                V::I(n) => out.push_str(&n.to_string()),
                V::B(b) => out.push_str(if *b { "true" } else { "false" }),
                _ => return host("b:join", &[a, &V::S(sep.clone())]),
            }
        }
        return vs(out);
    }
    host("b:join", &[a, sep])
}

pub fn b_chr(a: &V) -> V {
    match a {
        V::I(n) if *n >= 0 && *n < 128 => ch(*n as u8),
        V::I(n) => match u32::try_from(*n).ok().and_then(char::from_u32) { Some(c) => vs(c.to_string()), None => bail() },
        _ => bail(),
    }
}

pub fn b_ord(a: &V) -> V {
    match a {
        V::S(s) => match s.chars().next() { Some(c) => V::I(c as i64), None => bail() },
        _ => bail(),
    }
}

/// A value as a string literal shows it (`"{x}"`).
pub fn show(out: &mut String, v: &V) {
    match v {
        V::S(s) => out.push_str(s),
        V::I(n) => { use std::fmt::Write; let _ = write!(out, "{}", n); }
        V::B(b) => out.push_str(if *b { "true" } else { "false" }),
        _ => match host("show", &[v]) { V::S(s) => out.push_str(&s), _ => bail() },
    }
}

/// The entry of a map under a key with dots in it, if `t` is a map that has it.
pub fn dotted(t: &V, key: &str) -> Option<V> {
    match t { V::M(m) => m.get(key).cloned(), _ => None }
}

/// `fields(s)`: the pieces between runs of whitespace.
pub fn b_fields(a: &V) -> V {
    match a {
        V::S(s) => V::L(Rc::new(s.split_whitespace().map(|w| vs(w.to_string())).collect())),
        _ => host("b:fields", &[a]),
    }
}

pub fn b_to_string(a: &V) -> V {
    match a {
        V::S(_) => a.clone(),
        V::I(n) => vs(n.to_string()),
        V::B(b) => vs(b.to_string()),
        _ => host("b:to_string", &[a]),
    }
}

pub fn b_range(args: &[&V]) -> V {
    let (start, end, step) = match args {
        [V::I(a), V::I(b)] => (*a, *b, 1),
        [V::I(a), V::I(b), V::I(s)] if *s != 0 => (*a, *b, *s),
        _ => return host("b:range", args),
    };
    let distance = if step > 0 { end as i128 - start as i128 } else { start as i128 - end as i128 };
    let stride = (step as i128).abs();
    let count = if distance <= 0 { 0 } else { (distance + stride - 1) / stride };
    if count > 1_000_000 { return host("b:range", args); }
    let mut out = Vec::with_capacity(count as usize);
    let mut i = start;
    while if step > 0 { i < end } else { i > end } {
        out.push(V::I(i));
        match i.checked_add(step) { Some(n) => i = n, None => break }
    }
    V::L(Rc::new(out))
}

#[inline]
pub fn b_nth(a: &V, i: &V) -> V {
    match (a, i) {
        (V::L(xs), V::I(raw)) => {
            let k = if *raw < 0 { *raw + xs.len() as i64 } else { *raw };
            if k >= 0 && (k as usize) < xs.len() { xs[k as usize].clone() } else { V::U }
        }
        _ => bail(),
    }
}

pub fn b_push(args: &[&V]) -> V {
    match args.first() {
        Some(V::L(xs)) => {
            let mut out = Vec::with_capacity(xs.len() + args.len() - 1);
            out.extend(xs.iter().cloned());
            out.extend(args[1..].iter().map(|v| (*v).clone()));
            V::L(Rc::new(out))
        }
        _ => bail(),
    }
}

pub fn b_keys(a: &V) -> V {
    match a {
        V::M(m) => V::L(Rc::new(m.e.iter().map(|(k, _)| V::S(k.clone())).collect())),
        _ => host("b:keys", &[a]),
    }
}
pub fn b_values(a: &V) -> V {
    match a {
        V::M(m) => V::L(Rc::new(m.e.iter().map(|(_, v)| v.clone()).collect())),
        _ => host("b:values", &[a]),
    }
}

pub fn b_lowercase(a: &V) -> V {
    match a {
        V::S(s) => { if s.is_ascii() && !s.bytes().any(|b| b.is_ascii_uppercase()) { a.clone() } else { vs(s.to_lowercase()) } }
        _ => host("b:lowercase", &[a]),
    }
}
pub fn b_uppercase(a: &V) -> V {
    match a { V::S(s) => vs(s.to_uppercase()), _ => host("b:uppercase", &[a]) }
}

pub fn b_trim(args: &[&V]) -> V {
    match args {
        [V::S(s)] => {
            let t = s.trim();
            if t.len() == s.len() { args[0].clone() } else { vs(t.to_string()) }
        }
        [V::S(s), V::S(set)] => {
            let cs: Vec<char> = set.chars().collect();
            vs(s.trim_matches(|c| cs.contains(&c)).to_string())
        }
        _ => host("b:trim", args),
    }
}

pub fn b_replace(a: &V, b: &V, c: &V) -> V {
    match (a, b, c) {
        (V::S(s), V::S(old), V::S(new)) => vs(s.replace(old.as_str(), new.as_str())),
        _ => bail(),
    }
}

pub fn b_index_of(a: &V, b: &V) -> V {
    match (a, b) {
        (V::S(s), V::S(sub)) => V::I(match s.find(sub.as_str()) {
            Some(byte_pos) => if s.is_ascii() { byte_pos as i64 } else { s[..byte_pos].chars().count() as i64 },
            None => -1,
        }),
        (V::L(xs), _) => {
            let mut unknown = false;
            for (i, x) in xs.iter().enumerate() {
                match deq(x, b) { Some(true) => { if !unknown { return V::I(i as i64); } break; } Some(false) => {} None => unknown = true }
            }
            if !unknown { return V::I(-1); }
            host("b:index_of", &[a, b])
        }
        _ => bail(),
    }
}

pub fn b_split(a: &V, b: &V) -> V {
    match (a, b) {
        (V::S(s), V::S(d)) => {
            if d.is_empty() {
                // the table of one-character strings, fetched once for the text
                return ASCII.with(|t| V::L(Rc::new(s.chars().map(|c| if c.is_ascii() { t[c as usize].clone() } else { vs(c.to_string()) }).collect())));
            }
            V::L(Rc::new(s.split(d.as_str()).map(|p| vs(p.to_string())).collect()))
        }
        _ => bail(),
    }
}

pub fn b_min(args: &[&V]) -> V {
    match args { [V::I(a), V::I(b)] => V::I(*a.min(b)), _ => host("b:min", args) }
}
pub fn b_max(args: &[&V]) -> V {
    match args { [V::I(a), V::I(b)] => V::I(*a.max(b)), _ => host("b:max", args) }
}

pub fn b_concat(args: &[&V]) -> V {
    match args {
        [V::S(a), V::S(b)] => {
            let mut s = String::with_capacity(a.len() + b.len());
            s.push_str(a);
            s.push_str(b);
            vs(s)
        }
        [V::L(a), V::L(b)] => {
            let mut out = Vec::with_capacity(a.len() + b.len());
            out.extend(a.iter().cloned());
            out.extend(b.iter().cloned());
            V::L(Rc::new(out))
        }
        _ => host("b:concat", args),
    }
}

pub fn b_reverse(a: &V) -> V {
    match a {
        V::L(xs) => { let mut out: Vec<V> = xs.iter().cloned().collect(); out.reverse(); V::L(Rc::new(out)) }
        _ => bail(),
    }
}

/// `with(m, k, v, …)` on a map; anything else is the host's
pub fn b_with(args: &[&V]) -> V {
    if args.len() % 2 == 1 {
        if let V::M(m) = args[0] {
            let plain = args[1..].chunks(2).all(|p| match p[0] { V::S(k) => k.as_str() != "_status", V::I(_) => true, _ => false });
            if plain && !m.has("_response") {
                let mut out: Mp = (**m).clone();
                for p in args[1..].chunks(2) { out.insert(key_of(p[0]), p[1].clone()); }
                return V::M(Rc::new(out));
            }
        }
    }
    host("b:with", args)
}

/// `map(k, v, …)`, the constructor
pub fn b_map(args: &[&V]) -> V {
    if args.len() % 2 == 0 && args.chunks(2).all(|p| matches!(p[0], V::S(_))) {
        let mut out = Mp::with_capacity(args.len() / 2);
        for p in args.chunks(2) { out.insert(key_of(p[0]), p[1].clone()); }
        return V::M(Rc::new(out));
    }
    host("b:map", args)
}

/// `t.get(k)` / `t.get(k, default)`
pub fn m_get(t: &V, args: &[&V]) -> V {
    match t {
        V::L(xs) => match args.first() {
            Some(V::I(i)) => {
                let k = if *i < 0 { (xs.len() as i64).checked_add(*i).filter(|j| *j >= 0) } else { Some(*i) };
                k.and_then(|k| xs.get(k as usize)).cloned().unwrap_or_else(|| args.get(1).map(|v| (*v).clone()).unwrap_or(V::U))
            }
            Some(_) => bail(),
            None => V::U,
        },
        V::M(m) if args.len() <= 2 => {
            let dflt = || args.get(1).map(|v| (*v).clone()).unwrap_or(V::U);
            match args.first() {
                None | Some(V::U) => dflt(),
                Some(k) => m.get(&key_of(k)).cloned().unwrap_or_else(dflt),
            }
        }
        _ => bail(),
    }
}

/// `t.has(k)`
pub fn m_has(t: &V, k: &V) -> V {
    match t {
        V::M(m) => match k { V::U => V::B(false), _ => V::B(m.has(&key_of(k))) },
        _ => bail(),
    }
}

// ── Builtins that take a lambda ──────────────────────────────────────

#[inline]
fn items(a: &V) -> &Rc<Vec<V>> { match a { V::L(xs) => xs, _ => bail() } }

pub fn l_map(a: &V, mut f: impl FnMut(V) -> V) -> V {
    let xs = items(a);
    let mut out = Vec::with_capacity(xs.len());
    for x in xs.iter() { out.push(f(x.clone())); }
    V::L(Rc::new(out))
}
pub fn l_filter(a: &V, mut f: impl FnMut(V) -> V) -> V {
    let xs = items(a);
    let mut out = Vec::new();
    for x in xs.iter() { if as_bool(&f(x.clone())) { out.push(x.clone()); } }
    V::L(Rc::new(out))
}
pub fn l_find(a: &V, mut f: impl FnMut(V) -> V) -> V {
    for x in items(a).iter() { if as_bool(&f(x.clone())) { return x.clone(); } }
    V::U
}
pub fn l_any(a: &V, mut f: impl FnMut(V) -> V) -> V {
    for x in items(a).iter() { if as_bool(&f(x.clone())) { return V::B(true); } }
    V::B(false)
}
pub fn l_all(a: &V, mut f: impl FnMut(V) -> V) -> V {
    for x in items(a).iter() { if !as_bool(&f(x.clone())) { return V::B(false); } }
    V::B(true)
}
pub fn l_count(a: &V, mut f: impl FnMut(V) -> V) -> V {
    let mut n = 0i64;
    for x in items(a).iter() { if as_bool(&f(x.clone())) { n += 1; } }
    V::I(n)
}
/// sort_by: the keys are computed here, the ordering is the interpreter's
pub fn l_sort_by(a: &V, order: Option<&V>, mut f: impl FnMut(V) -> V) -> V {
    let xs = items(a);
    let mut keys = Vec::with_capacity(xs.len());
    for x in xs.iter() { keys.push(f(x.clone())); }
    // integer keys, in the order asked: sorted here, as the host would
    // (stable; "desc" reverses the comparison, equal keys keep their order)
    let desc = match order { None => Some(false), Some(V::S(o)) if o.as_str() == "asc" => Some(false), Some(V::S(o)) if o.as_str() == "desc" => Some(true), _ => None };
    if let Some(desc) = desc {
        if keys.iter().all(|k| matches!(k, V::I(_))) {
            let mut order: Vec<(i64, u32)> = keys.iter().enumerate().map(|(i, k)| (match k { V::I(n) => *n, _ => 0 }, i as u32)).collect();
            if desc { order.sort_by(|x, y| y.0.cmp(&x.0)); } else { order.sort_by(|x, y| x.0.cmp(&y.0)); }
            return V::L(Rc::new(order.into_iter().map(|(_, i)| xs[i as usize].clone()).collect()));
        }
    }
    // keys that are lists of integers (`[row, pos, rank]`): element by
    // element, the shorter first when one begins the other — as the host
    if let Some(desc) = desc {
        let ints = |k: &V| match k { V::L(ks) => ks.iter().all(|x| matches!(x, V::I(_))), _ => false };
        if !keys.is_empty() && keys.iter().all(ints) {
            let part = |k: &V, i: usize| -> Option<i64> { match k { V::L(ks) => match ks.get(i) { Some(V::I(n)) => Some(*n), _ => None }, _ => None } };
            let size = |k: &V| match k { V::L(ks) => ks.len(), _ => 0 };
            let cmp = |x: &u32, y: &u32| -> std::cmp::Ordering {
                let (p, q) = (&keys[*x as usize], &keys[*y as usize]);
                let n = size(p).min(size(q));
                for i in 0..n {
                    let o = part(p, i).cmp(&part(q, i));
                    if o != std::cmp::Ordering::Equal { return o; }
                }
                size(p).cmp(&size(q))
            };
            let mut order: Vec<u32> = (0..keys.len() as u32).collect();
            if desc { order.sort_by(|x, y| cmp(x, y).reverse()); } else { order.sort_by(cmp); }
            return V::L(Rc::new(order.into_iter().map(|i| xs[i as usize].clone()).collect()));
        }
    }
    let keys = V::L(Rc::new(keys));
    match order {
        Some(o) => host("sortk", &[a, &keys, o]),
        None => host("sortk", &[a, &keys]),
    }
}

// ── Parameters, as the interpreter checks them at a call ─────────────

#[inline]
pub fn p_int(v: &V) { if !matches!(v, V::I(_)) { bail(); } }
#[inline]
pub fn p_float(v: &V) { if !matches!(v, V::F(_)) { bail(); } }
#[inline]
pub fn p_string(v: &V) { if !matches!(v, V::S(_)) { bail(); } }
#[inline]
pub fn p_bool(v: &V) { if !matches!(v, V::B(_)) { bail(); } }
#[inline]
pub fn p_list(v: &V) { if !matches!(v, V::L(_)) { bail(); } }
#[inline]
pub fn p_map(v: &V) { if !matches!(v, V::M(_) | V::U) { bail(); } }

#[inline]
fn p_elem(v: &V, kind: char) -> bool {
    match kind { 'i' => matches!(v, V::I(_)), 's' => matches!(v, V::S(_)), _ => matches!(v, V::B(_)) }
}
pub fn p_list_of(v: &V, kind: char) {
    match v { V::L(xs) => { if !xs.iter().all(|x| p_elem(x, kind)) { bail(); } } _ => bail() }
}
pub fn p_map_of(v: &V, kind: char) {
    match v { V::M(m) => { if !m.e.iter().all(|(_, x)| p_elem(x, kind)) { bail(); } } _ => bail() }
}

/// A literal pattern of `match`
#[inline]
pub fn pat_eq(v: &V, lit: &V) -> bool {
    match deq(v, lit) { Some(b) => b, None => bail() }
}

/// No arm matched: `()` — unless the subject is a variant (the interpreter
/// raises there)
#[inline]
pub fn no_arm(v: &V) -> V { if matches!(v, V::X(_)) { bail() } else { V::U } }
