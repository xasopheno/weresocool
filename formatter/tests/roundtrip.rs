//! The printer is the inverse of the parser: for every mock, formatting
//! is stable, and the formatted text means what the original meant.

use std::path::PathBuf;
use weresocool_formatter::{format_source, FormatConfig};
use weresocool_parser::parser::{language_to_vec_string, parse_file};

fn mocks() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../mocks");
    let mut out = vec![];
    for dir in std::fs::read_dir(&root).unwrap().flatten() {
        if !dir.path().is_dir() {
            continue;
        }
        for f in std::fs::read_dir(dir.path()).unwrap().flatten() {
            let p = f.path();
            if p.extension().is_some_and(|e| e == "socool") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn main_of(src: &str) -> Option<weresocool_ast::NormalForm> {
    let parsed = parse_file(language_to_vec_string(src), None, None, None).ok()?;
    match parsed.defs.ops.get("main")? {
        weresocool_ast::Term::Nf(nf) => Some(nf.clone()),
        _ => None,
    }
}

#[test]
fn every_mock_formats_stably_and_keeps_its_meaning() {
    let mut failures = vec![];
    let mut checked = 0;
    for path in mocks() {
        // Data mocks read files relative to the repo root; skip what needs the cwd.
        if path.to_string_lossy().contains("/data/") || path.to_string_lossy().contains("/wgsl/") || path.to_string_lossy().contains("/imports/") {
            continue;
        }
        let src = std::fs::read_to_string(&path).unwrap();
        let Some(before) = main_of(&src) else { continue };
        checked += 1;
        let name = path.strip_prefix(path.parent().unwrap().parent().unwrap()).unwrap().display().to_string();
        let once = match format_source(&src, &FormatConfig::default()) {
            Ok(s) => s,
            Err(e) => {
                failures.push(format!("{name}: format failed: {e:?}"));
                continue;
            }
        };
        let twice = format_source(&once, &FormatConfig::default()).unwrap_or_default();
        if once != twice {
            failures.push(format!("{name}: not stable"));
        }
        match main_of(&once) {
            Some(after) if after == before => {}
            Some(_) => failures.push(format!("{name}: formatted text means something else")),
            None => failures.push(format!("{name}: formatted text does not parse:\n{once}")),
        }
    }
    assert!(checked > 40, "{checked} mocks checked");
    assert!(failures.is_empty(), "{} of {checked} mocks:\n{}", failures.len(), failures.join("\n"));
}
