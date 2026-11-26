//! Grammar actions that belong to no one family: checks on a `Fn`, a
//! value's division, drum presets, and the shapes `FitLength`, counted
//! `Seq`/`Overlay` and prefix binders lower to.
use weresocool_ast::{Op, Term};

/// A `Fn` is checked for syntax at parse with every value name stood in
/// by `0`; the names themselves are looked up when the piece is
/// normalized (see `check_value_names` for whether they exist).
pub fn validate_fn<T>(location: usize, src: &str) -> Result<(), lalrpop_util::ParseError<usize, T, String>> {
    let mut stand_in = String::with_capacity(src.len());
    let bytes = src.as_bytes();
    let mut i = 0;
    const KEEP: &[&str] = &["x", "t", "k", "pi", "tau", "e"];
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < bytes.len() && ((bytes[i] as char).is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let name = &src[start..i];
            let is_call = src[i..].trim_start().starts_with('(');
            if KEEP.contains(&name) || is_call {
                stand_in.push_str(name);
            } else {
                stand_in.push_str("(0)");
            }
        } else {
            stand_in.push(c);
            i += 1;
        }
    }
    if let Err((at, msg)) = weresocool_ast::fn_expr::parse(&stand_in) {
        return param_error(location, format!("Fn `{}`: {} (at offset {})", src, msg, at));
    }
    Ok(())
}

/// `a / b`: by a plain number only.
pub fn value_div<T>(location: usize, a: weresocool_ast::Value, b: weresocool_ast::Value) -> Result<weresocool_ast::Value, lalrpop_util::ParseError<usize, T, String>> {
    if !b.is_constant() {
        return param_error(location, "a value divides by a number, not by a knob".to_string());
    }
    if *b.constant.numer() == 0 {
        return param_error(location, "division by zero".to_string());
    }
    Ok(a.div(b.constant))
}

pub(super) fn param_error<T, V>(location: usize, msg: String) -> Result<V, lalrpop_util::ParseError<usize, T, String>> {
    // `location:param:` marker — rendered with line/column like the drum
    // preset errors (see `extract_preset_error`).
    Err(lalrpop_util::ParseError::User {
        error: format!("{}:param:{}", location, msg),
    })
}

pub fn validate_drum_preset<T>(
    location: usize,
    drum: &str,
    preset: &str,
    available: &[&str],
) -> Result<(), lalrpop_util::ParseError<usize, T, String>> {
    if available.contains(&preset) {
        Ok(())
    } else {
        // `location:preset:` marker — the error sites in this file key on
        // it to render a preset-specific message (the bare `location:msg`
        // shape is claimed by the color-error path).
        Err(lalrpop_util::ParseError::User {
            error: format!(
                "{}:preset:unknown {} preset `{}` — available: {}",
                location,
                drum,
                preset,
                available.join(", ")
            ),
        })
    }
}

pub fn handle_fit_length_recursively(terms: Vec<Term>) -> Vec<Term> {
    let mut result = vec![];
    let mut i = 0;

    for term in terms.iter() {
        if i == 0 {
            result.push(term.to_owned());
        } else {
            match term {
                Term::Op(op) => match op {
                    Op::WithLengthRatioOf { with_length_of, .. } => {
                        let op1 = Term::Op(Op::Compose {
                            operations: result[0..i].into_iter().cloned().collect(),
                        });
                        result = vec![Term::Op(Op::Compose {
                            operations: vec![
                                op1.to_owned(),
                                Term::Op(Op::WithLengthRatioOf {
                                    with_length_of: with_length_of.clone(),
                                    main: Some(Box::new(op1)),
                                }),
                            ],
                        })];
                        i = 0;
                    }
                    _ => result.push(term.to_owned()),
                },
                _ => result.push(term.to_owned()),
            }
        }
        i += 1;
    }

    result
}

/// `Repeat n` binds everything to its left in the pipe: the grammar parses
/// it with empty operations, and this pass moves the prefix inside —
/// `a | b | Repeat 2 | c` is `[Repeat{[a, b]}, c]`. At the head of a pipe
/// there is nothing to bind and the op keeps its empty list, which repeats
/// the input itself. (`Accum` is not a binder: its steps are written inside
/// its brackets, and it distributes over the prefix like `Seq`.)
/// A counted `Overlay n [ … ]` / `Seq n [ … ]`: copy 0 is the input untouched,
/// copy k is copy k-1 with one more step (several steps are taken in turn,
/// cycling).
///
/// Built nested — `[AsIs, step | [AsIs, step | …]]` — so each step is WRITTEN
/// once and every later copy passes through it. A step that picks (`Choose`)
/// picks once, and the copies walk: each is the one before plus one pick.
pub fn counted_copies(n: usize, steps: Vec<Term>, seq: bool) -> Vec<Term> {
    fn level(i: usize, n: usize, steps: &[Term], seq: bool) -> Vec<Term> {
        let mut out = vec![Term::Op(Op::AsIs {})];
        if i + 1 < n && !steps.is_empty() {
            let rest = level(i + 1, n, steps, seq);
            let rest = if seq {
                Op::Sequence { operations: rest }
            } else {
                Op::Overlay { operations: rest }
            };
            out.push(Term::Op(Op::Compose {
                operations: vec![steps[i % steps.len()].clone(), Term::Op(rest)],
            }));
        }
        out
    }
    if n == 0 {
        return vec![];
    }
    level(0, n, &steps, seq)
}

pub fn handle_prefix_binders(terms: Vec<Term>) -> Vec<Term> {
    let mut result: Vec<Term> = vec![];
    for term in terms {
        match term {
            Term::Op(Op::Repeat { operations, count }) if operations.is_empty() && !result.is_empty() => {
                let prefix = std::mem::take(&mut result);
                result.push(Term::Op(Op::Repeat { operations: prefix, count }));
            }
            other => result.push(other),
        }
    }
    result
}
