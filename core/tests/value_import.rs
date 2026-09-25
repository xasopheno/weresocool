//! A file's named values import with it, under its name, as its defs do:
//! `import motion.socool` makes `motion.drift` a value. A value that reads
//! another of the file's own still finds it.

use weresocool_core::interpretable::InputType;
use weresocool_core::manager::prepare_render_outside;
use weresocool_shared::Settings;

fn compile(files: &[(&str, &str)], main: &str) -> Result<usize, String> {
    Settings::init(48_000.0, 1024);
    let dir = std::env::temp_dir().join(format!("wsc_value_import_{}_{}", std::process::id(), main.len()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let p = dir.join(main);
    let r = prepare_render_outside(InputType::Filename(p.to_str().unwrap()), Some(dir.clone()))
        .map(|(v, _)| v.len())
        .map_err(|e| format!("{e:?}"));
    let _ = std::fs::remove_dir_all(&dir);
    r
}

const MOTION: &str = "{ f: 60, l: 1, g: 1, p: 0 }\n\nmiddle = 1/2\n\ndrift = Lfo { base: middle, depth: 1/3, rate: 1/2, shape: Walk }\n\npalette = [1/5, middle, 4/5]\n\nmain = { Sine }\n";

#[test]
fn an_imported_value_is_a_value() {
    let use_it = "{ f: 60, l: 1, g: 1, p: 0 }\n\nimport motion.socool\n\nmain = { Snare pop { tone: motion.drift, length: motion.palette } | Repeat 3 }\n";
    assert!(compile(&[("motion.socool", MOTION), ("a.socool", use_it)], "a.socool").is_ok());
}

#[test]
fn a_misspelt_import_says_so_at_parse() {
    let use_it = "{ f: 60, l: 1, g: 1, p: 0 }\n\nimport motion.socool\n\nmain = { Snare pop { tone: motion.drfit } }\n";
    let e = compile(&[("motion.socool", MOTION), ("b.socool", use_it)], "b.socool").unwrap_err();
    assert!(e.contains("motion.drfit") && e.contains("motion.drift"), "{e}");
}
