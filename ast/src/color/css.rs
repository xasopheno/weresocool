//! CSS colour parsing and linear gradients for the colour ops.
//!
//! Replaces `csscolorparser` (only `Color::from_str` was used) and
//! `colorgrad` (only an evenly spaced `LinearGradient` in RGB mode). Accepts
//! the CSS named colours, `#rgb`/`#rgba`/`#rrggbb`/`#rrggbbaa`, and the
//! numeric `rgb()`/`rgba()`/`hsl()`/`hsla()` forms. Components are `[r, g,
//! b, a]` in `0.0..=1.0`.

/// Parse a CSS colour string. `None` when it is not one.
pub fn parse(input: &str) -> Option<[f32; 4]> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex(hex);
    }
    let lower = s.to_ascii_lowercase();
    if lower == "transparent" {
        return Some([0.0, 0.0, 0.0, 0.0]);
    }
    if let Some(hex) = named(&lower) {
        return parse_hex(hex);
    }
    let open = lower.find('(')?;
    let close = lower.rfind(')')?;
    if close != lower.len() - 1 {
        return None;
    }
    let (func, args) = (&lower[..open], &lower[open + 1..close]);
    let args = split_args(args);
    match func {
        "rgb" | "rgba" => parse_rgb(&args),
        "hsl" | "hsla" => parse_hsl(&args),
        _ => None,
    }
}

/// Colour at `t` on an evenly spaced linear gradient through `stops`,
/// interpolating each channel in sRGB. `t` outside `0..=1` clamps to the
/// end colours; NaN yields opaque black. Matches `colorgrad`'s default
/// `LinearGradient`.
pub fn gradient_at(stops: &[[f32; 4]], t: f32) -> Option<[f32; 4]> {
    let first = *stops.first()?;
    let last = *stops.last()?;
    if t <= 0.0 {
        return Some(first);
    }
    if t >= 1.0 {
        return Some(last);
    }
    if t.is_nan() {
        return Some([0.0, 0.0, 0.0, 1.0]);
    }
    let n = stops.len();
    if n == 1 {
        return Some(first);
    }
    let positions: Vec<f32> = (0..n).map(|i| i as f32 / (n - 1) as f32).collect();
    let high = positions.partition_point(|&p| p < t);
    if high == 0 {
        return Some(first);
    }
    if high >= n {
        return Some(last);
    }
    let (p0, p1) = (positions[high - 1], positions[high]);
    let (a, b) = (stops[high - 1], stops[high]);
    let local = (t - p0) / (p1 - p0);
    Some([
        a[0] + local * (b[0] - a[0]),
        a[1] + local * (b[1] - a[1]),
        a[2] + local * (b[2] - a[2]),
        a[3] + local * (b[3] - a[3]),
    ])
}

fn parse_hex(hex: &str) -> Option<[f32; 4]> {
    let digits: Vec<u8> = hex
        .bytes()
        .map(|b| (b as char).to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    let (r, g, b, a) = match digits.as_slice() {
        [r, g, b] => (r * 17, g * 17, b * 17, 255),
        [r, g, b, a] => (r * 17, g * 17, b * 17, a * 17),
        [r1, r2, g1, g2, b1, b2] => (r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2, 255),
        [r1, r2, g1, g2, b1, b2, a1, a2] => {
            (r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2, a1 * 16 + a2)
        }
        _ => return None,
    };
    Some([
        r as f32 / 255.0,
        g as f32 / 255.0,
        b as f32 / 255.0,
        a as f32 / 255.0,
    ])
}

/// Split `rgb(1, 2, 3)` / `rgb(1 2 3 / 0.5)` argument lists into tokens.
fn split_args(args: &str) -> Vec<&str> {
    args.split(|c: char| c == ',' || c == '/' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .collect()
}

/// A channel value: `255`, `100%`, or a bare float.
fn channel(token: &str, scale: f32) -> Option<f32> {
    if let Some(pct) = token.strip_suffix('%') {
        return pct.parse::<f32>().ok().map(|p| p / 100.0);
    }
    token.parse::<f32>().ok().map(|v| v / scale)
}

fn alpha(tokens: &[&str], index: usize) -> Option<f32> {
    match tokens.get(index) {
        None => Some(1.0),
        Some(t) => channel(t, 1.0),
    }
}

fn parse_rgb(tokens: &[&str]) -> Option<[f32; 4]> {
    if tokens.len() < 3 || tokens.len() > 4 {
        return None;
    }
    let r = channel(tokens[0], 255.0)?;
    let g = channel(tokens[1], 255.0)?;
    let b = channel(tokens[2], 255.0)?;
    let a = alpha(tokens, 3)?;
    Some([clamp(r), clamp(g), clamp(b), clamp(a)])
}

fn parse_hsl(tokens: &[&str]) -> Option<[f32; 4]> {
    if tokens.len() < 3 || tokens.len() > 4 {
        return None;
    }
    let hue = tokens[0]
        .strip_suffix("deg")
        .unwrap_or(tokens[0])
        .parse::<f32>()
        .ok()?;
    let s = clamp(channel(tokens[1], 100.0)?);
    let l = clamp(channel(tokens[2], 100.0)?);
    let a = clamp(alpha(tokens, 3)?);
    let [r, g, b] = hsl_to_rgb(hue, s, l);
    Some([r, g, b, a])
}

fn hsl_to_rgb(hue: f32, s: f32, l: f32) -> [f32; 3] {
    let h = hue.rem_euclid(360.0) / 60.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match h {
        h if h < 1.0 => (c, x, 0.0),
        h if h < 2.0 => (x, c, 0.0),
        h if h < 3.0 => (0.0, c, x),
        h if h < 4.0 => (0.0, x, c),
        h if h < 5.0 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

fn clamp(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// The CSS Color Module Level 4 named colours (lowercase name -> hex).
fn named(name: &str) -> Option<&'static str> {
    let hex = match name {
        "aliceblue" => "f0f8ff",
        "antiquewhite" => "faebd7",
        "aqua" => "00ffff",
        "aquamarine" => "7fffd4",
        "azure" => "f0ffff",
        "beige" => "f5f5dc",
        "bisque" => "ffe4c4",
        "black" => "000000",
        "blanchedalmond" => "ffebcd",
        "blue" => "0000ff",
        "blueviolet" => "8a2be2",
        "brown" => "a52a2a",
        "burlywood" => "deb887",
        "cadetblue" => "5f9ea0",
        "chartreuse" => "7fff00",
        "chocolate" => "d2691e",
        "coral" => "ff7f50",
        "cornflowerblue" => "6495ed",
        "cornsilk" => "fff8dc",
        "crimson" => "dc143c",
        "cyan" => "00ffff",
        "darkblue" => "00008b",
        "darkcyan" => "008b8b",
        "darkgoldenrod" => "b8860b",
        "darkgray" => "a9a9a9",
        "darkgreen" => "006400",
        "darkgrey" => "a9a9a9",
        "darkkhaki" => "bdb76b",
        "darkmagenta" => "8b008b",
        "darkolivegreen" => "556b2f",
        "darkorange" => "ff8c00",
        "darkorchid" => "9932cc",
        "darkred" => "8b0000",
        "darksalmon" => "e9967a",
        "darkseagreen" => "8fbc8f",
        "darkslateblue" => "483d8b",
        "darkslategray" => "2f4f4f",
        "darkslategrey" => "2f4f4f",
        "darkturquoise" => "00ced1",
        "darkviolet" => "9400d3",
        "deeppink" => "ff1493",
        "deepskyblue" => "00bfff",
        "dimgray" => "696969",
        "dimgrey" => "696969",
        "dodgerblue" => "1e90ff",
        "firebrick" => "b22222",
        "floralwhite" => "fffaf0",
        "forestgreen" => "228b22",
        "fuchsia" => "ff00ff",
        "gainsboro" => "dcdcdc",
        "ghostwhite" => "f8f8ff",
        "gold" => "ffd700",
        "goldenrod" => "daa520",
        "gray" => "808080",
        "green" => "008000",
        "greenyellow" => "adff2f",
        "grey" => "808080",
        "honeydew" => "f0fff0",
        "hotpink" => "ff69b4",
        "indianred" => "cd5c5c",
        "indigo" => "4b0082",
        "ivory" => "fffff0",
        "khaki" => "f0e68c",
        "lavender" => "e6e6fa",
        "lavenderblush" => "fff0f5",
        "lawngreen" => "7cfc00",
        "lemonchiffon" => "fffacd",
        "lightblue" => "add8e6",
        "lightcoral" => "f08080",
        "lightcyan" => "e0ffff",
        "lightgoldenrodyellow" => "fafad2",
        "lightgray" => "d3d3d3",
        "lightgreen" => "90ee90",
        "lightgrey" => "d3d3d3",
        "lightpink" => "ffb6c1",
        "lightsalmon" => "ffa07a",
        "lightseagreen" => "20b2aa",
        "lightskyblue" => "87cefa",
        "lightslategray" => "778899",
        "lightslategrey" => "778899",
        "lightsteelblue" => "b0c4de",
        "lightyellow" => "ffffe0",
        "lime" => "00ff00",
        "limegreen" => "32cd32",
        "linen" => "faf0e6",
        "magenta" => "ff00ff",
        "maroon" => "800000",
        "mediumaquamarine" => "66cdaa",
        "mediumblue" => "0000cd",
        "mediumorchid" => "ba55d3",
        "mediumpurple" => "9370db",
        "mediumseagreen" => "3cb371",
        "mediumslateblue" => "7b68ee",
        "mediumspringgreen" => "00fa9a",
        "mediumturquoise" => "48d1cc",
        "mediumvioletred" => "c71585",
        "midnightblue" => "191970",
        "mintcream" => "f5fffa",
        "mistyrose" => "ffe4e1",
        "moccasin" => "ffe4b5",
        "navajowhite" => "ffdead",
        "navy" => "000080",
        "oldlace" => "fdf5e6",
        "olive" => "808000",
        "olivedrab" => "6b8e23",
        "orange" => "ffa500",
        "orangered" => "ff4500",
        "orchid" => "da70d6",
        "palegoldenrod" => "eee8aa",
        "palegreen" => "98fb98",
        "paleturquoise" => "afeeee",
        "palevioletred" => "db7093",
        "papayawhip" => "ffefd5",
        "peachpuff" => "ffdab9",
        "peru" => "cd853f",
        "pink" => "ffc0cb",
        "plum" => "dda0dd",
        "powderblue" => "b0e0e6",
        "purple" => "800080",
        "rebeccapurple" => "663399",
        "red" => "ff0000",
        "rosybrown" => "bc8f8f",
        "royalblue" => "4169e1",
        "saddlebrown" => "8b4513",
        "salmon" => "fa8072",
        "sandybrown" => "f4a460",
        "seagreen" => "2e8b57",
        "seashell" => "fff5ee",
        "sienna" => "a0522d",
        "silver" => "c0c0c0",
        "skyblue" => "87ceeb",
        "slateblue" => "6a5acd",
        "slategray" => "708090",
        "slategrey" => "708090",
        "snow" => "fffafa",
        "springgreen" => "00ff7f",
        "steelblue" => "4682b4",
        "tan" => "d2b48c",
        "teal" => "008080",
        "thistle" => "d8bfd8",
        "tomato" => "ff6347",
        "turquoise" => "40e0d0",
        "violet" => "ee82ee",
        "wheat" => "f5deb3",
        "white" => "ffffff",
        "whitesmoke" => "f5f5f5",
        "yellow" => "ffff00",
        "yellowgreen" => "9acd32",
        _ => return None,
    };
    Some(hex)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    #[test]
    fn hex_forms() {
        assert!(close(parse("#ff0000").unwrap(), [1.0, 0.0, 0.0, 1.0]));
        assert!(close(parse("#F00").unwrap(), [1.0, 0.0, 0.0, 1.0]));
        assert!(close(parse("#00ff0080").unwrap(), [0.0, 1.0, 0.0, 128.0 / 255.0]));
        assert!(close(parse("#0f08").unwrap(), [0.0, 1.0, 0.0, 136.0 / 255.0]));
        assert_eq!(parse("#12345"), None);
        assert_eq!(parse("#gg0000"), None);
    }

    #[test]
    fn named_and_transparent() {
        assert!(close(parse("RebeccaPurple").unwrap(), [0.4, 0.2, 0.6, 1.0]));
        assert!(close(parse(" white ").unwrap(), [1.0, 1.0, 1.0, 1.0]));
        assert!(close(parse("transparent").unwrap(), [0.0, 0.0, 0.0, 0.0]));
        assert_eq!(parse("notacolor"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn functional_forms() {
        assert!(close(parse("rgb(255, 0, 0)").unwrap(), [1.0, 0.0, 0.0, 1.0]));
        assert!(close(parse("rgba(0, 0, 255, 0.5)").unwrap(), [0.0, 0.0, 1.0, 0.5]));
        assert!(close(parse("rgb(100% 0% 0% / 25%)").unwrap(), [1.0, 0.0, 0.0, 0.25]));
        assert!(close(parse("hsl(120, 100%, 50%)").unwrap(), [0.0, 1.0, 0.0, 1.0]));
        assert!(close(parse("hsla(240deg 100% 50% / 0.5)").unwrap(), [0.0, 0.0, 1.0, 0.5]));
        assert!(close(parse("hsl(0, 0%, 50%)").unwrap(), [0.5, 0.5, 0.5, 1.0]));
        assert_eq!(parse("rgb(1, 2)"), None);
        assert_eq!(parse("hwb(1 2 3)"), None);
    }

    #[test]
    fn gradient_endpoints_and_midpoints() {
        let stops = [[0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]];
        assert!(close(gradient_at(&stops, -1.0).unwrap(), stops[0]));
        assert!(close(gradient_at(&stops, 0.0).unwrap(), stops[0]));
        assert!(close(gradient_at(&stops, 0.5).unwrap(), [0.5, 0.5, 0.5, 1.0]));
        assert!(close(gradient_at(&stops, 1.0).unwrap(), stops[1]));
        assert!(close(gradient_at(&stops, 2.0).unwrap(), stops[1]));

        let three = [[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]];
        assert!(close(gradient_at(&three, 0.5).unwrap(), three[1]));
        assert!(close(gradient_at(&three, 0.25).unwrap(), [0.5, 0.5, 0.0, 1.0]));
        assert!(close(gradient_at(&three, 0.75).unwrap(), [0.0, 0.5, 0.5, 1.0]));

        assert!(close(gradient_at(&three[..1], 0.3).unwrap(), three[0]));
        assert_eq!(gradient_at(&[], 0.3), None);
        assert!(close(gradient_at(&stops, f32::NAN).unwrap(), [0.0, 0.0, 0.0, 1.0]));
    }
}
