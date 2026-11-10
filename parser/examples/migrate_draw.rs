//! Rewrite draw bodies in the given files from the old draw syntax to the new.
//! `cargo run -p weresocool_parser --example migrate_draw -- [--dry] FILE...`
use weresocool_parser::draw::migrate::migrate_source;

fn main() {
    let mut dry = false;
    let mut changed = 0;
    let mut failed = 0;
    for arg in std::env::args().skip(1) {
        if arg == "--dry" {
            dry = true;
            continue;
        }
        let src = match std::fs::read_to_string(&arg) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{arg}: {e}");
                continue;
            }
        };
        let (out, notes, fails) = migrate_source(&src);
        for f in &fails {
            failed += 1;
            println!("FAIL {arg}: {f}");
        }
        for n in &notes {
            println!("NOTE {arg}: {n}");
        }
        if out != src {
            changed += 1;
            if !dry {
                std::fs::write(&arg, out).unwrap();
            }
        }
    }
    println!("{changed} files changed, {failed} bodies failed");
}
