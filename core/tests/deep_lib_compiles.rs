//! Every piece in `lib/deep`, `lib/drums` and `lib/styles` compiles all the way to render voices: parsed,
//! its knobs allocated, normalized, and turned into ops. Nothing is rendered,
//! so this is cheap, and it catches what `fmt --check` cannot — a knob named
//! twice, a def that does not resolve, a key a block does not take.

use std::path::PathBuf;
use weresocool_core::interpretable::InputType;
use weresocool_core::manager::prepare_render_outside;
use weresocool_shared::Settings;

#[test]
fn every_deep_piece_compiles() {
    compiles("lib/deep");
}

#[test]
fn every_drum_kit_compiles() {
    compiles("lib/drums");
}

#[test]
fn every_style_compiles() {
    compiles("lib/styles");
}

fn compiles(sub: &str) {
    Settings::init(48_000.0, 1024);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let dir = root.join(sub);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect(sub)
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "socool"))
        .collect();
    files.sort();
    assert!(!files.is_empty());
    let mut failed = vec![];
    for f in &files {
        let name = f.to_str().unwrap();
        match prepare_render_outside(InputType::Filename(name), Some(root.clone())) {
            Ok((voices, _)) if !voices.is_empty() => {}
            Ok(_) => failed.push(format!("{name}: no voices")),
            Err(e) => failed.push(format!("{name}: {e:?}")),
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}
