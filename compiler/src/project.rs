//! Where is the project of an entry file? — ONE answer, for the loader's
//! manifest, the checker, the lock, `verify`, `test`, `run` and the tools.
//!
//! It was four: the loader looked imports up beside the importer, at the
//! entry's folder and at the nearest folder above holding a soma.toml; the
//! manifest was read beside the entry only; the lock was looked for in every
//! folder up to the root; the tools took the nearest soma.toml above. A test
//! file in `tests/unit/` that imports the program ran in the default edition
//! and without the project's `[verify]` tables, while its imports came from
//! the project.
//!
//! The rule: the entry's folder, when it holds a soma.toml; else the nearest
//! folder above that holds one AND that the entry's imports are found in —
//! the folder the loader resolved them in; else the entry's folder.

use std::path::{Path, PathBuf};

fn beside(entry: &Path) -> PathBuf {
    entry.parent().filter(|d| !d.as_os_str().is_empty()).map(|d| d.to_path_buf()).unwrap_or_else(|| PathBuf::from("."))
}

/// The project folder of `entry`.
pub fn root(entry: &Path) -> PathBuf {
    let here = beside(entry);
    if here.join("soma.toml").is_file() { return here; }
    let start = std::fs::canonicalize(&here).unwrap_or_else(|_| here.clone());
    let Ok(text) = std::fs::read_to_string(entry) else { return here };
    let Ok(tokens) = crate::lexer::Lexer::new(&text).tokenize() else { return here };
    let Ok(program) = crate::parser::Parser::new(tokens).parse_program() else { return here };
    let canon = |p: PathBuf| std::fs::canonicalize(&p).ok();
    // where the loader finds each import: beside the importer first, then
    // the folders above (as `commands::import_roots` looks them up)
    let found: Vec<PathBuf> = program.imports.iter().filter(|u| !u.starts_with("std:")).filter_map(|u| {
        let rel = match (u.strip_prefix("lib:"), u.strip_prefix("pkg:")) { (Some(r), _) => format!("lib/{}", r), (_, Some(r)) => r.to_string(), _ => u.clone() };
        let file = if rel.ends_with(".cell") { rel.clone() } else { format!("{}.cell", rel) };
        let bare = rel.strip_suffix(".cell").unwrap_or(&rel).to_string();
        std::iter::once(start.clone()).chain(start.ancestors().skip(1).take(6).map(|d| d.to_path_buf()))
            .find_map(|d| canon(d.join(&file)).or_else(|| canon(d.join(&bare))))
    }).collect();
    // the project: the nearest folder above holding a soma.toml AND an
    // import the loader resolves there (a nested soma.toml of a sub-folder
    // that holds none of them is not the project)
    for above in start.ancestors().skip(1).take(6).filter(|d| d.join("soma.toml").is_file()) {
        if found.iter().any(|f| f.starts_with(above) && !f.starts_with(&start)) { return above.to_path_buf(); }
    }
    // a program reached through a link: no project around the link, so the
    // project is the one of the file it names — its law and its manifest
    // were not read, and the guards of the law were gone without a word
    if entry.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
        if let Ok(real) = std::fs::canonicalize(entry) {
            let there = root(&real);
            if there.join("soma.toml").is_file() { return there; }
        }
    }
    here
}

/// The manifest of `entry`'s project (it may not exist).
pub fn manifest(entry: &Path) -> PathBuf {
    root(entry).join("soma.toml")
}
