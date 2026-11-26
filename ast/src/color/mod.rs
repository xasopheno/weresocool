use std::hash::{Hash, Hasher};
use dyn_clone::DynClone;
use rand::prelude::*;
use rand::seq::SliceRandom;
use std::fmt::Debug;
use indexmap::IndexMap;
use num_rational::Rational64;
// use indexmap::IndexMap;

pub mod css;
pub mod xkcd;
pub use xkcd::{lookup_xkcd_color, all_xkcd_colors, XKCD_COLORS};

// The perceptual space. Shared with the renderer so "what colour is halfway"
// has exactly one answer in this language.
pub mod oklab;

/// Palette table: id → colour, plus the id counter.
///
/// IDENTITY. A colour id is a BRUSH's identity downstream — warp chains, draw
/// routing and the GPU instance pool are all keyed by it. That makes the
/// question "when are two colours the same colour?" a question about the
/// PIECE, not about arithmetic on the values, and the two answers differ:
///
///   * `insert_unique` — one id per PLACE the composer wrote a palette. Two
///     voices that each write `Color [#ff0000]` are two voices with a red
///     brush each, not one brush with two voices pointing at it. Value-dedup
///     here silently merged them, and with them their warp chains and draw
///     routing: a voice would vanish into another voice's brush, which is
///     exactly how the bass got lost twice.
///   * `insert` — dedup by VALUE, for derived colours. Colour grading
///     re-inserts its transformed result for every PointOp on every render;
///     without dedup the table would grow without bound. There the value IS
///     the identity, because nobody wrote it down anywhere.
///
/// The table is insertion-ordered (`IndexMap`), so iteration is stable across
/// runs — a hash map's order would leak into brush order and from there into
/// blend order.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorMap {
    pub map: IndexMap<String, ColorValue>,
    next_id: u64,
}

impl ColorMap {
    pub fn new() -> Self {
        Self {
            map: IndexMap::new(),
            next_id: 0,
        }
    }

    /// A fresh id for a palette written in the source. Never reuses — see the
    /// identity note on the type.
    pub fn insert_unique(&mut self, value: ColorValue) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.map.insert(id.to_string(), value);
        id
    }

    /// A palette under an id the caller chose (the implicit brushes, which
    /// are numbered apart from the written ones).
    pub fn insert_at(&mut self, id: u64, value: ColorValue) {
        self.map.insert(id.to_string(), value);
    }

    /// An id for a DERIVED colour, reusing an existing one with the same
    /// value. For colour grading and the blend operands, where the value is
    /// all the identity there is.
    pub fn insert(&mut self, value: ColorValue) -> u64 {
        if let Some(id) = self.get_id_for_color(&value) {
            if let Ok(n) = id.parse::<u64>() {
                return n;
            }
        }
        self.insert_unique(value)
    }

    /// Associate an *explicit* name ("red", "my_accent_colour", …) with a colour.
    /// Overwrites silently if the name was already present.
    pub fn insert_by_name(&mut self, name: String, value: ColorValue) {
        self.map.insert(name, value);
    }

    /// Look up a colour by the string id you got from `insert()`.
    pub fn get_by_hash(&self, hash: String) -> Option<&ColorValue> {
        self.map.get(&hash)
    }

    /// The FIRST id holding this colour, if any. Several ids may hold equal
    /// values now (that is the point), so this answers "an id", not "the id" —
    /// only the value-dedup path should care.
    pub fn get_id_for_color(&self, color: &ColorValue) -> Option<String> {
        self.map.iter().find(|(_, v)| *v == color).map(|(k, _)| k.clone())
    }

    /// Update next_id to be at least the given value
    /// Used when merging ColorMaps to ensure unique IDs
    pub fn update_next_id(&mut self, next_id: u64) {
        if next_id > self.next_id {
            self.next_id = next_id;
        }
    }

    /// Get the current next_id value
    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    /// Update the gradient of a ColorValue::ColorSet by its id
    /// Returns true if the update was successful
    pub fn set_gradient(&mut self, id: u64, gradient: (f32, f32, f32)) -> bool {
        let id_str = id.to_string();
        if let Some(value) = self.map.get(&id_str) {
            if let ColorValue::ColorSet { colors, .. } = value.clone() {
                self.map.insert(id_str, ColorValue::ColorSet {
                    colors,
                    gradient: Some(gradient),
                });
                return true;
            }
        }
        false
    }
}

pub trait GenColor: DynClone + Debug + Send + Sync {
    fn generate_color(&self) -> Color;
    fn update(&mut self);
}
dyn_clone::clone_trait_object!(GenColor);

pub fn parse_color_set(colors: Vec<CssOrHex>, gradient: Option<(f32, f32, f32)>) -> Result<ColorValue, String> {
    let color_strings: Vec<String> = colors
        .iter()
        .map(|color| match color {
            CssOrHex::Css(name) => name.clone(),
            CssOrHex::Hex(hex) => hex.clone(),
        })
        .collect();

    // Validate colors: Accept XKCD names OR CSS colors
    for color in &color_strings {
        if lookup_xkcd_color(color).is_none() && css::parse(color).is_none() {
            return Err(color.clone());
        }
    }

    let color_refs: Vec<&str> = color_strings.iter().map(|s| s.as_str()).collect();

    Ok(ColorValue::ColorSet {
        colors: vec_hex_to_vec_color(color_refs),
        gradient,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum ColorValue {
    ColorSet {
        colors: Vec<Color>,
        gradient: Option<(f32, f32, f32)>,
    },
    Color(CssOrHex),
}

impl Eq for ColorValue {}

impl std::hash::Hash for ColorValue {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            ColorValue::ColorSet { colors, gradient } => {
                0u8.hash(state);
                colors.hash(state);
                match gradient {
                    Some((x, y, z)) => {
                        1u8.hash(state);
                        x.to_bits().hash(state);
                        y.to_bits().hash(state);
                        z.to_bits().hash(state);
                    }
                    None => 0u8.hash(state),
                }
            }
            ColorValue::Color(css_or_hex) => {
                1u8.hash(state);
                css_or_hex.hash(state);
            }
        }
    }
}

impl ColorValue {
    /// Extract a single Color from this ColorValue.
    /// For ColorSet, picks the first color (could be random).
    pub fn extract_color(&self) -> Color {
        match self {
            ColorValue::Color(css_or_hex) => {
                let s = match css_or_hex {
                    CssOrHex::Css(name) => name.as_str(),
                    CssOrHex::Hex(hex) => hex.as_str(),
                };
                parse_css_color(s)
            }
            ColorValue::ColorSet { colors, .. } => {
                // Pick first color for deterministic results
                colors.first().cloned().unwrap_or(Color {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                })
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Hash, Eq, Ord, PartialOrd)]
pub enum CssOrHex {
    Css(String),
    Hex(String),
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum NumberOrPoint {
    Number(f32),
    Point { value: f32, time: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Hash for Color {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.r.to_bits().hash(state);
        self.g.to_bits().hash(state);
        self.b.to_bits().hash(state);
        self.a.to_bits().hash(state);
    }
}

impl Eq for Color {}

/// What a colour set with no colours in it gives: opaque black, as
/// [`ColorValue::extract_color`] gives for one. Said once on stderr, since
/// a generator is asked for a colour per note and cannot return an error.
fn the_colour_of_an_empty_set(kind: &str) -> Color {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| eprintln!("[color] an empty {kind} has no colour to give: using black"));
    Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }
}

#[derive(Clone, Debug)]
pub struct RandColor;

impl GenColor for RandColor {
    fn generate_color(&self) -> Color {
        let r = || rand::random::<f32>() * 2.0 - 1.0;

        Color {
            r: r(),
            g: r(),
            b: r(),
            a: 1.0,
        }
    }
    fn update(&mut self) {}
}

#[derive(Clone, Debug)]
pub struct RandColorSet {
    colors: Vec<Color>,
}

impl RandColorSet {
    pub fn init(n: usize) -> Self {
        let r = || rand::random::<f32>() * 2.0 - 1.0;

        RandColorSet {
            colors: (0..n)
                .map(|_| Color {
                    r: r(),
                    g: r(),
                    b: r(),
                    a: 1.0,
                })
                .collect(),
        }
    }
}

impl GenColor for RandColorSet {
    fn generate_color(&self) -> Color {
        self.colors
            .choose(&mut rand::thread_rng())
            .cloned()
            .unwrap_or_else(|| the_colour_of_an_empty_set("colour set"))
    }
    fn update(&mut self) {}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorSet {
    pub colors: Vec<Color>,
}

impl<'a> ColorSet {
    pub fn init<T>(hex_strings: T) -> ColorSet
    where
        T: Into<Vec<&'a str>>,
    {
        ColorSet {
            colors: vec_hex_to_vec_color(hex_strings.into()),
        }
    }
}

pub fn vec_hex_to_vec_color(hex_strings: Vec<&str>) -> Vec<Color> {
    hex_strings.iter().map(|&s| parse_css_color(s)).collect()
}

impl GenColor for ColorSet {
    fn generate_color(&self) -> Color {
        self.colors
            .choose(&mut rand::thread_rng())
            .cloned()
            .unwrap_or_else(|| the_colour_of_an_empty_set("colour set"))
    }
    fn update(&mut self) {}
}

/// Gradient color generator: a random point on an evenly spaced linear
/// gradient through the given colors.
#[derive(Clone, Debug)]
pub struct GradientColor {
    stops: Vec<[f32; 4]>,
}

impl<'a> GradientColor {
    pub fn init<T>(hex_strings: T) -> GradientColor
    where
        T: Into<Vec<&'a str>>,
    {
        let stops = hex_strings
            .into()
            .iter()
            .map(|s| {
                let Color { r, g, b, a } = parse_css_color(s);
                [r, g, b, a]
            })
            .collect();
        GradientColor { stops }
    }
}

impl GenColor for GradientColor {
    fn generate_color(&self) -> Color {
        let position: f32 = thread_rng().gen_range(0.0..1.0);
        match css::gradient_at(&self.stops, position) {
            Some([r, g, b, a]) => Color { r, g, b, a },
            None => the_colour_of_an_empty_set("gradient"),
        }
    }

    fn update(&mut self) {}
}

#[derive(Clone, Debug)]
pub struct ColorSets {
    current: usize,
    colorsets: Vec<Box<dyn GenColor>>,
}

impl ColorSets {
    pub fn new(colorsets: Vec<Box<dyn GenColor>>) -> Self {
        ColorSets {
            current: 0,
            colorsets,
        }
    }
}

impl GenColor for ColorSets {
    fn generate_color(&self) -> Color {
        self.colorsets[self.current].generate_color()
    }
    fn update(&mut self) {
        self.current = (self.current + 1) % self.colorsets.len();
    }
}

pub fn parse_css_color(s: &str) -> Color {
    // XKCD names first, then CSS (hex, rgb(), hsl(), named); black if neither.
    let parsed = lookup_xkcd_color(s)
        .and_then(css::parse)
        .or_else(|| css::parse(s))
        .unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let [r, g, b, a] = parsed;
    Color { r, g, b, a }
}


#[macro_export]
macro_rules! color_gradient { ( $( $color:expr_2021 ),+ $(,)? ) => { GradientColor::init(vec![ $( $color ),+ ])
    };
}

#[macro_export]
macro_rules! color_set {
    ( $( $color:expr_2021 ),+ $(,)? ) => {
        ColorSet::init(vec![ $( $color ),+ ])
    };
}

#[macro_export]
macro_rules! rand_color {
    () => {
        RandColor
    };
}

#[macro_export]
macro_rules! color {
    (
        $(
            $name:ident : $value:expr_2021
        ),* $(,)?
    ) => {{
        let mut map: ColorMap = IndexMap::new();
        $(
            map.insert(
                stringify!($name).to_string(),
                Box::new($value) as Box<dyn GenColor>
            );
        )*
        map
    }};
}

// ============================================================================
// Color Grading Functions
// ============================================================================

/// Apply color grading adjustments to a Color
/// Applies: Hue, Brightness, Gamma, Saturation, Vibrance
pub fn apply_color_grading(color: &Color, grading: &crate::operations::ColorGrading) -> Color {
    let mut c = color.clone();

    // Helper to convert Rational64 to f32
    let r64_to_f32 = |r: &Rational64| -> f32 {
        (*r.numer() as f64 / *r.denom() as f64) as f32
    };

    // 1. Brightness (additive offset)
    let brightness = r64_to_f32(&grading.brightness);
    c = apply_brightness(c, brightness);

    // 2. Gamma (power curve)
    let gamma = r64_to_f32(&grading.gamma);
    c = apply_gamma(c, gamma);

    // 3. Hue shift (in HSL space)
    let hue_shift = r64_to_f32(&grading.hue);
    c = apply_hue(c, hue_shift);

    // 4. Saturation (standard HSL saturation)
    let saturation = r64_to_f32(&grading.saturation);
    c = apply_saturation(c, saturation);

    // 5. Vibrance (smart saturation boost)
    let vibrance = r64_to_f32(&grading.vibrance);
    c = apply_vibrance(c, vibrance);

    c
}

fn apply_brightness(mut c: Color, brightness: f32) -> Color {
    // Simple additive offset to all RGB channels
    c.r = (c.r + brightness).clamp(0.0, 1.0);
    c.g = (c.g + brightness).clamp(0.0, 1.0);
    c.b = (c.b + brightness).clamp(0.0, 1.0);
    c
}

fn apply_gamma(mut c: Color, gamma: f32) -> Color {
    // Power curve adjustment
    // gamma < 1.0 = brighter, gamma > 1.0 = darker
    if gamma > 0.0 {
        c.r = c.r.powf(gamma).clamp(0.0, 1.0);
        c.g = c.g.powf(gamma).clamp(0.0, 1.0);
        c.b = c.b.powf(gamma).clamp(0.0, 1.0);
    }
    c
}

fn apply_hue(c: Color, hue_shift: f32) -> Color {
    // Convert to HSL, rotate hue, convert back
    let (h, s, l) = rgb_to_hsl(c.r, c.g, c.b);
    let new_h = (h + hue_shift).rem_euclid(1.0); // Wrap around 0..1
    let (r, g, b) = hsl_to_rgb(new_h, s, l);
    Color { r, g, b, a: c.a }
}

fn apply_vibrance(c: Color, vibrance: f32) -> Color {
    // Vibrance: boost saturation for less saturated colors
    let (h, s, l) = rgb_to_hsl(c.r, c.g, c.b);

    // Calculate boost amount: more boost for less saturated colors
    let boost = vibrance * (1.0 - s);
    let new_s = (s + boost).clamp(0.0, 1.0);

    let (r, g, b) = hsl_to_rgb(h, new_s, l);
    Color { r, g, b, a: c.a }
}

fn apply_saturation(c: Color, saturation: f32) -> Color {
    // Convert to HSL, adjust saturation, convert back
    let (h, s, l) = rgb_to_hsl(c.r, c.g, c.b);
    let new_s = (s * saturation).clamp(0.0, 1.0);
    let (r, g, b) = hsl_to_rgb(h, new_s, l);
    Color { r, g, b, a: c.a }
}

fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;

    let l = (max + min) / 2.0;

    if delta == 0.0 {
        return (0.0, 0.0, l); // achromatic
    }

    let s = if l < 0.5 {
        delta / (max + min)
    } else {
        delta / (2.0 - max - min)
    };

    let h = if max == r {
        ((g - b) / delta + if g < b { 6.0 } else { 0.0 }) / 6.0
    } else if max == g {
        ((b - r) / delta + 2.0) / 6.0
    } else {
        ((r - g) / delta + 4.0) / 6.0
    };

    (h, s, l)
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    if s == 0.0 {
        return (l, l, l); // achromatic
    }

    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };

    let p = 2.0 * l - q;

    let hue_to_rgb = |p: f32, q: f32, mut t: f32| -> f32 {
        if t < 0.0 { t += 1.0; }
        if t > 1.0 { t -= 1.0; }
        if t < 1.0/6.0 { return p + (q - p) * 6.0 * t; }
        if t < 1.0/2.0 { return q; }
        if t < 2.0/3.0 { return p + (q - p) * (2.0/3.0 - t) * 6.0; }
        p
    };

    let r = hue_to_rgb(p, q, h + 1.0/3.0);
    let g = hue_to_rgb(p, q, h);
    let b = hue_to_rgb(p, q, h - 1.0/3.0);

    (r, g, b)
}

/// Convert a Color to a hex string
pub fn color_to_hex(color: &Color) -> String {
    format!(
        "#{:02x}{:02x}{:02x}{:02x}",
        (color.r * 255.0).round() as u8,
        (color.g * 255.0).round() as u8,
        (color.b * 255.0).round() as u8,
        (color.a * 255.0).round() as u8,
    )
}

// ============================================================================
// Color Distribution - spatial arrangement of colors
// ============================================================================

/// Describes how colors are distributed spatially
#[derive(Clone, Debug)]
pub struct ColorDistribution {
    /// Direction vector for gradient distribution. None = pure random.
    pub gradient: Option<(f32, f32, f32)>,
    /// Mix amount: 0.0 = pure gradient, 1.0 = pure random
    pub mix: f32,
}

impl PartialEq for ColorDistribution {
    fn eq(&self, other: &Self) -> bool {
        self.gradient == other.gradient && self.mix == other.mix
    }
}

impl Eq for ColorDistribution {}

impl std::hash::Hash for ColorDistribution {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        // Hash gradient as bits
        match self.gradient {
            Some((x, y, z)) => {
                1u8.hash(state);
                x.to_bits().hash(state);
                y.to_bits().hash(state);
                z.to_bits().hash(state);
            }
            None => 0u8.hash(state),
        }
        self.mix.to_bits().hash(state);
    }
}

impl PartialOrd for ColorDistribution {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ColorDistribution {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        // Compare gradient first
        match (&self.gradient, &other.gradient) {
            (None, None) => {}
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some((ax, ay, az)), Some((bx, by, bz))) => {
                match ax.to_bits().cmp(&bx.to_bits()) {
                    std::cmp::Ordering::Equal => {}
                    ord => return ord,
                }
                match ay.to_bits().cmp(&by.to_bits()) {
                    std::cmp::Ordering::Equal => {}
                    ord => return ord,
                }
                match az.to_bits().cmp(&bz.to_bits()) {
                    std::cmp::Ordering::Equal => {}
                    ord => return ord,
                }
            }
        }
        self.mix.to_bits().cmp(&other.mix.to_bits())
    }
}

impl Default for ColorDistribution {
    fn default() -> Self {
        ColorDistribution {
            gradient: None,
            mix: 1.0, // default = pure random (current behavior)
        }
    }
}

impl ColorDistribution {
    /// Check if this is the default (pure random) distribution
    pub fn is_random(&self) -> bool {
        self.gradient.is_none()
    }
}

#[cfg(test)]
mod empty_set_tests {
    use super::*;

    const BLACK: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };

    #[test]
    fn a_colour_set_with_no_colours_gives_black() {
        assert_eq!(ColorSet { colors: Vec::new() }.generate_color(), BLACK);
        assert_eq!(RandColorSet::init(0).generate_color(), BLACK);
    }

    #[test]
    fn a_gradient_with_no_stops_gives_black() {
        assert_eq!(GradientColor::init(Vec::<&str>::new()).generate_color(), BLACK);
    }

    #[test]
    fn a_colour_set_with_one_colour_gives_it() {
        let red = Color { r: 1.0, g: 0.0, b: 0.0, a: 1.0 };
        assert_eq!(ColorSet { colors: vec![red.clone()] }.generate_color(), red);
    }
}
