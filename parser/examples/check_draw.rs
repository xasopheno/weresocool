//! Parse every draw body in the given files with the current draw grammar,
//! after the same source expansions the real pipeline runs (params, let,
//! composition). `cargo run -p weresocool_parser --example check_draw -- FILE...`
use weresocool_parser::draw::migrate::find_bodies;
use weresocool_parser::draw::parse_pipeline;

fn main() {
    let (mut ok, mut bad) = (0, 0);
    for path in std::env::args().skip(1) {
        let Ok(src) = std::fs::read_to_string(&path) else { continue };
        let expanded = weresocool_parser::dsl_params::expand(&src)
            .and_then(|s| weresocool_parser::dsl_let::expand(&s))
            .and_then(|s| weresocool_parser::dsl_compose::expand(&s));
        let src = match expanded {
            Ok(s) => s,
            Err(e) => {
                println!("EXPAND {path}: {e}");
                bad += 1;
                continue;
            }
        };
        for (s, e, _) in find_bodies(&src) {
            match parse_pipeline(&src[s..e]) {
                Ok(_) => ok += 1,
                Err(err) => {
                    bad += 1;
                    println!("FAIL {path}: {}\n     {}", src[s..e].trim().replace('\n', " ").chars().take(160).collect::<String>(), err.message);
                }
            }
        }
    }
    println!("{ok} bodies parse, {bad} fail");
}
