//! `soma run` checks the program before it runs it, every time: a quarter
//! of a second on a program of three thousand lines, before its first
//! statement. A program that passed is not checked again while nothing the
//! check reads has changed: the compiler itself, the program's files and
//! those it uses, every file of its project (the law, the locks, the tests
//! beside), the locks and manifests of the folders above, the `SOMA_*`
//! variables. One byte of any of them changed and the check runs.
//!
//! Only a pass is remembered — a program with an error is checked, and
//! refused, at every run. `SOMA_NO_CHECK_CACHE=1` checks at every run.

use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// More than this in a project and the check is not remembered: reading it
/// all would cost what the check costs.
const MAX_FILES: usize = 4000;
const MAX_BYTES: u64 = 48 << 20;

/// Where the pass of this program, as it is on disk now, is (or would be)
/// recorded. None: not remembered (asked not to, or a project too large or
/// unreadable).
pub fn stamp(entry: &Path) -> Option<PathBuf> {
    if std::env::var_os("SOMA_NO_CHECK_CACHE").is_some() { return None; }
    let root = crate::project::root(entry);
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    let mut files: BTreeSet<PathBuf> = BTreeSet::new();
    let mut sources: Vec<PathBuf> = vec![real(entry)?];
    sources.extend(super::loaded_files());
    // the locks and manifests above each source file (a lock holds for
    // everything below it)
    for src in &sources {
        let mut dir = src.parent();
        for _ in 0..256 {
            let Some(d) = dir else { break };
            for name in ["skeleton.lock", "law.lock", "soma.lock", "soma.toml"] {
                let f = d.join(name);
                if f.is_file() { files.insert(f); }
            }
            dir = d.parent();
        }
    }
    files.extend(sources);
    let mut budget = MAX_FILES;
    walk(&real(&root)?, &mut files, &mut budget)?;

    let mut h = Sha256::new();
    h.update(b"soma check pass v1\0");
    let exe = std::env::current_exe().ok()?;
    let meta = std::fs::metadata(&exe).ok()?;
    h.update(exe.to_string_lossy().as_bytes());
    h.update(meta.len().to_le_bytes());
    h.update(meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos().to_le_bytes());
    h.update(env!("CARGO_PKG_VERSION").as_bytes());
    h.update(std::env::current_dir().ok()?.to_string_lossy().as_bytes());
    h.update(real(entry)?.to_string_lossy().as_bytes());
    let mut vars: Vec<(String, String)> = std::env::vars()
        .filter(|(k, _)| k.starts_with("SOMA_") && k != "SOMA_PHASES" && k != "SOMA_NATIVE_CHECK").collect();
    vars.sort();
    for (k, v) in vars { h.update(k.as_bytes()); h.update(b"="); h.update(v.as_bytes()); h.update(b"\0"); }
    let mut total = 0u64;
    for f in &files {
        let bytes = std::fs::read(f).ok()?;
        total += bytes.len() as u64;
        if total > MAX_BYTES { return None; }
        h.update(f.to_string_lossy().as_bytes());
        h.update(b"\0");
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(&bytes);
    }
    let hex: String = h.finalize().iter().map(|b| format!("{:02x}", b)).collect();
    Some(root.join(".soma_cache").join("check").join(format!("{}.pass", hex)))
}

/// Every file below `dir`, except what the tools write there themselves.
fn walk(dir: &Path, out: &mut BTreeSet<PathBuf>, budget: &mut usize) -> Option<()> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Some(()) };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || name == "target" || name == "node_modules" { continue; }
        let kind = e.file_type().ok()?;
        if *budget == 0 { return None; }
        *budget -= 1;
        if kind.is_dir() { walk(&e.path(), out, budget)?; }
        else if kind.is_file() { out.insert(e.path()); }
        // a link: where it leads is outside what is read here — not remembered
        else { return None; }
    }
    Some(())
}

static PASSED: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// This run's program is one whose pass is on record at `stamp`: what is
/// derived from the same inputs (which native library holds its handlers)
/// may be kept beside it.
pub fn passed(stamp: &Path) {
    if stamp.is_file() { if let Ok(mut p) = PASSED.lock() { *p = Some(stamp.to_path_buf()); } }
}

/// A file beside the pass of this run's program, if it has one.
pub fn beside_pass(extension: &str) -> Option<PathBuf> {
    PASSED.lock().ok()?.as_ref().map(|p| p.with_extension(extension))
}

/// The program passed: remember it.
pub fn remember(stamp: &Path) {
    if let Some(dir) = stamp.parent() {
        if std::fs::create_dir_all(dir).is_ok() {
            // one pass per program state is enough: the older ones are of states gone
            if let Ok(entries) = std::fs::read_dir(dir) {
                let old: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().map_or(false, |x| x == "pass" || x == "dyn")).collect();
                if old.len() >= 32 { for p in old { let _ = std::fs::remove_file(p); } }
            }
            let _ = std::fs::write(stamp, b"");
        }
    }
}
