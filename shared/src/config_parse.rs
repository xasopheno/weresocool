//! Minimal reader for weresocool config files.
//!
//! The settings only ever needed a flat list of `key = value` pairs, so this
//! replaces the `toml` crate (and its five transitive crates) with the subset
//! actually used: `#` comments, booleans, integers, floats and quoted strings.
//! Keys under a `[section]` header are skipped, which is what the previous
//! flat `serde` struct did with them too.

/// A parsed config value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
}

impl Value {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Integers are accepted where a float is expected, as with `toml`.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Float(f) => Some(*f),
            Value::Int(i) => Some(*i as f64),
            _ => None,
        }
    }

    pub fn as_f32(&self) -> Option<f32> {
        self.as_f64().map(|f| f as f32)
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn as_usize(&self) -> Option<usize> {
        self.as_i64().and_then(|i| usize::try_from(i).ok())
    }

    pub fn as_u32(&self) -> Option<u32> {
        self.as_i64().and_then(|i| u32::try_from(i).ok())
    }

    pub fn as_i32(&self) -> Option<i32> {
        self.as_i64().and_then(|i| i32::try_from(i).ok())
    }
}

/// Parse the top-level `key = value` pairs of `src`, in file order.
/// Errors carry the 1-based line number.
pub fn parse(src: &str) -> Result<Vec<(String, Value)>, String> {
    let mut pairs = Vec::new();
    let mut in_section = false;

    for (idx, raw) in src.lines().enumerate() {
        let line_no = idx + 1;
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') {
                return Err(format!("line {line_no}: unterminated section header"));
            }
            in_section = true;
            continue;
        }
        if in_section {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("line {line_no}: expected `key = value`"));
        };
        let key = key.trim();
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(format!("line {line_no}: invalid key `{key}`"));
        }
        let value = value.trim();
        let Some(value) = parse_value(value) else {
            return Err(format!("line {line_no}: cannot read value `{value}` for `{key}`"));
        };
        pairs.push((key.to_string(), value));
    }

    Ok(pairs)
}

/// Drop a trailing `# comment`, leaving `#` inside a quoted string alone.
fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        match c {
            '\\' if in_quotes => escaped = !escaped,
            '"' if !escaped => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..i],
            _ => escaped = false,
        }
    }
    line
}

fn parse_value(s: &str) -> Option<Value> {
    match s {
        "true" => return Some(Value::Bool(true)),
        "false" => return Some(Value::Bool(false)),
        _ => {}
    }
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        return Some(Value::Str(unescape(&s[1..s.len() - 1])));
    }
    let numeric: String = s.chars().filter(|&c| c != '_').collect();
    if let Ok(i) = numeric.parse::<i64>() {
        return Some(Value::Int(i));
    }
    if let Ok(f) = numeric.parse::<f64>() {
        return Some(Value::Float(f));
    }
    None
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_value_kind() {
        let pairs = parse(
            "pad_end = true\nbuffer_size = 12_288 # samples\nsample_rate = 48000.0\nname = \"a # b\"\n",
        )
        .unwrap();
        assert_eq!(
            pairs,
            vec![
                ("pad_end".into(), Value::Bool(true)),
                ("buffer_size".into(), Value::Int(12288)),
                ("sample_rate".into(), Value::Float(48000.0)),
                ("name".into(), Value::Str("a # b".into())),
            ]
        );
    }

    #[test]
    fn skips_comments_blank_lines_and_sections() {
        let pairs = parse("# top\n\nmic = false\n[audio]\nchannels = 4\n").unwrap();
        assert_eq!(pairs, vec![("mic".into(), Value::Bool(false))]);
    }

    #[test]
    fn integer_widens_to_float_but_not_the_reverse() {
        assert_eq!(Value::Int(3).as_f64(), Some(3.0));
        assert_eq!(Value::Float(3.5).as_usize(), None);
        assert_eq!(Value::Int(-1).as_usize(), None);
        assert_eq!(Value::Int(7).as_u32(), Some(7));
    }

    #[test]
    fn reports_line_numbers() {
        let err = parse("a = 1\nb == 2\n").unwrap_err();
        assert!(err.starts_with("line 2:"), "{err}");
        let err = parse("a = nope\n").unwrap_err();
        assert!(err.contains("`nope`"), "{err}");
    }
}
