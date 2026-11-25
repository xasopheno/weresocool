//! Modulation that belongs to a voice rather than to the bus.
//!
//! A bus effect's parameter can already wobble, because a bus effect is a
//! running machine with somewhere to keep state. A note's own pitch, loudness
//! and place could not: those are resolved from a `PointOp` once per op and
//! held flat until the next one, so the smallest wobble you could write was
//! one note long.
//!
//! These ride the op instead. The voice evaluates them per sample from the
//! ABSOLUTE piece position, so a piece renders the same modulation offline,
//! live, at any block size, and across a seek — the same rule the bus LFOs
//! follow. Two voices carrying the same `Mod` therefore agree exactly, and
//! `phase` is how you pull them apart.

use crate::effects::{LfoDef, LfoShape};
use serde::{Deserialize, Serialize};
use weresocool_shared::ParamTable;

/// What a modulation moves. Depth is always in the target's own units, which
/// the language converts on the way in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModTarget {
    /// Hz, added to the note's frequency. Both `Fm` and `Fa` land here — the
    /// only difference is that `Fm`'s depth was a ratio of `f` and has already
    /// been multiplied out.
    Frequency,
    /// A factor on the note's gain: 1 + v. The depth arrives already divided
    /// by the point's written gain, so this is `(g + Σ terms) / g`.
    Gain,
    /// A tilt between the channels, on top of whatever pan the point already
    /// carries. Positive leans the way `Pa` leans.
    Pan,
    /// Added to an `FmOsc { }`'s modulation index.
    Index,
    /// Added to a `Square`'s pulse width, so a pulse can sweep.
    Width,
    /// A drum's macro (`weresocool_ast::drum_presets::MACROS[k]`), read once
    /// at each hit's onset by [`macro_offsets`], never per sample.
    Macro(u8),
}

/// Which clock a wave reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Clock {
    /// The absolute sample position in the piece.
    #[default]
    Piece,
    /// Samples since this note's first sample.
    Note,
}

/// The shape of a point-slot wave: one of the six built-ins, or one that
/// carries its own data. A bus stage's LFO takes the built-ins only (it is a
/// `Copy` `LfoDef`); a point's slots take all of these, because a wave is any
/// pure function of its clock and the ring never looks inside one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WaveShape {
    Builtin(LfoShape),
    /// One shot: points across one cycle, first held before, last held after.
    Env(Vec<f64>),
    /// Periodic: points across one cycle, the last gliding back to the first.
    Table(Vec<f64>),
    /// Periodic and held: each value for its share of the cycle.
    Steps(Vec<f64>),
    /// A function of the phase — see `weresocool_ast::fn_expr`.
    Fn(weresocool_ast::fn_expr::FnExpr),
    /// A knob: `table[slot] − offset`, read from the process's
    /// [`ParamTable`]. Rate, phase and clock are ignored. With `offset` the
    /// knob's written `init`, the term is zero until someone turns it —
    /// promotion is sound-neutral by construction. Its rate is 0, so it is
    /// read on the control grid and drawn straight between grid points: a
    /// 32-sample de-zipper for free.
    Ctl { slot: u32, offset: f64 },
}

impl Default for WaveShape {
    fn default() -> Self {
        WaveShape::Builtin(LfoShape::Sine)
    }
}

/// Straight lines between `points` placed at 0, 1/(n-1), …, 1 on `u`.
#[inline]
fn interpolate(points: &[f64], u: f64) -> f64 {
    match points.len() {
        0 => 0.0,
        1 => points[0],
        n => {
            let pos = u * (n - 1) as f64;
            let i = (pos.floor() as usize).min(n - 2);
            let frac = pos - i as f64;
            points[i] + (points[i + 1] - points[i]) * frac
        }
    }
}

/// One term of a value's knob part in render units:
/// `coef × Π (table[slot] − offset)`. Zero until a knob moves.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct KnobTermDef {
    pub coef: f64,
    pub slots: Vec<(u32, f64)>,
}

impl KnobTermDef {
    #[inline(always)]
    pub fn at(&self) -> f64 {
        let table = ParamTable::global();
        self.slots.iter().fold(self.coef, |acc, (slot, offset)| acc * (table.get(*slot) - offset))
    }

    /// The largest magnitude this term can reach, given each slot's range.
    pub fn bound(&self, ranges: &[(f64, f64)]) -> f64 {
        self.slots.iter().fold(self.coef.abs(), |acc, (slot, offset)| {
            let (lo, hi) = ranges.get(*slot as usize).copied().unwrap_or((*offset, *offset));
            acc * (lo - offset).abs().max((hi - offset).abs())
        })
    }
}

/// The knob part of a value, now.
#[inline(always)]
pub fn knobs_at(terms: &[KnobTermDef]) -> f64 {
    terms.iter().map(KnobTermDef::at).sum()
}

/// Knobs on a wave's own rate and phase, in Hz and cycles. The wave stays
/// a pure function of its clock, so turning a rate knob shifts the phase —
/// the price of a render that is the same across a seek.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct WaveCtl {
    pub rate: Vec<KnobTermDef>,
    pub phase: Vec<KnobTermDef>,
}

/// One factor of a term: a unit-depth wave on one of the two clocks.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Wave {
    pub rate_hz: f64,
    pub phase: f64,
    pub shape: WaveShape,
    pub clock: Clock,
    #[serde(default)]
    pub ctl: Option<WaveCtl>,
}

impl Wave {
    #[inline(always)]
    pub fn rate_hz_now(&self) -> f64 {
        match &self.ctl {
            Some(c) if !c.rate.is_empty() => self.rate_hz + knobs_at(&c.rate),
            _ => self.rate_hz,
        }
    }

    #[inline(always)]
    fn phase_now(&self) -> f64 {
        match &self.ctl {
            Some(c) if !c.phase.is_empty() => self.phase + knobs_at(&c.phase),
            _ => self.phase,
        }
    }

    #[inline(always)]
    pub fn at(&self, piece_at: u64, note_at: u64, sample_rate: f64) -> f64 {
        let lag = lag_now();
        if let WaveShape::Ctl { slot, offset } = self.shape {
            return read_slot(slot, piece_at, lag) - offset;
        }
        let sample = match self.clock {
            Clock::Piece => piece_at.saturating_sub(lag),
            Clock::Note => note_at,
        };
        match &self.shape {
            WaveShape::Builtin(shape) => {
                LfoDef { rate_hz: self.rate_hz_now(), depth: 1.0, phase: self.phase_now(), shape: *shape }
                    .at(sample, sample_rate)
            }
            shape => {
                let t = sample as f64 / sample_rate;
                let cycles = self.rate_hz_now() * t + self.phase_now();
                match shape {
                    WaveShape::Env(p) => interpolate(p, cycles.clamp(0.0, 1.0)),
                    WaveShape::Table(p) => {
                        // Periodic: n segments, the last from p[n-1] back to p[0].
                        let n = p.len();
                        if n < 2 {
                            return p.first().copied().unwrap_or(0.0);
                        }
                        let pos = cycles.rem_euclid(1.0) * n as f64;
                        let i = (pos.floor() as usize).min(n - 1);
                        let frac = pos - i as f64;
                        let (a, b) = (p[i], p[(i + 1) % n]);
                        a + (b - a) * frac
                    }
                    WaveShape::Steps(p) => {
                        let n = p.len();
                        if n == 0 {
                            return 0.0;
                        }
                        p[((cycles.rem_euclid(1.0) * n as f64).floor() as usize).min(n - 1)]
                    }
                    WaveShape::Fn(f) => f.eval(cycles.rem_euclid(1.0), t, cycles),
                    WaveShape::Builtin(_) | WaveShape::Ctl { .. } => unreachable!(),
                }
            }
        }
    }
}

/// One term: a depth times a PRODUCT of waves. A slot's modulation is a list
/// of these, and the list is what the language's ring of modulated values
/// looks like once it reaches the voice — see `weresocool_ast::effects::Term`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModDef {
    pub target: ModTarget,
    pub depth: f64,
    pub waves: Vec<Wave>,
}

impl ModDef {
    #[inline(always)]
    pub fn value(&self, piece_at: u64, note_at: u64, sample_rate: f64) -> f64 {
        self.waves
            .iter()
            .fold(self.depth, |acc, w| acc * w.at(piece_at, note_at, sample_rate))
    }
}

/// One term without a target: a depth times a product of waves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TermDef {
    pub depth: f64,
    pub waves: Vec<Wave>,
}

/// A slot's value in time: a constant plus terms. This is what a position
/// axis is once it reaches the voice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Poly {
    pub base: f64,
    pub terms: Vec<TermDef>,
}

impl Poly {
    pub const fn constant(base: f64) -> Self {
        Poly { base, terms: Vec::new() }
    }

    #[inline(always)]
    pub fn at(&self, piece_at: u64, note_at: u64, sample_rate: f64) -> f64 {
        let mut v = self.base;
        for t in &self.terms {
            v += t
                .waves
                .iter()
                .fold(t.depth, |acc, w| acc * w.at(piece_at, note_at, sample_rate));
        }
        v
    }

    pub fn is_constant(&self) -> bool {
        self.terms.is_empty()
    }
}

/// Waves slower than this are evaluated on the control grid and interpolated
/// between grid points; faster ones — audio-rate FM — are evaluated exactly.
pub const FAST_HZ: f64 = 100.0;
/// The control grid, in samples, on the ABSOLUTE clock: grid points sit at
/// multiples of this in the piece, so a render is the same at any block size
/// and across a seek. 32 samples is 1500 Hz at 48 kHz — a 5 Hz vibrato
/// sampled there and drawn straight between points is off by parts in
/// 10⁵, and a `step` in an `Fn` becomes a 0.7 ms ramp, which is a mercy.
pub const CONTROL_GRID: u64 = weresocool_shared::history::CONTROL_GRID;

pub use weresocool_shared::lag::{lag_now, read_slot, LagGuard};

impl ModDef {
    /// A knob's delta term: knob waves only, worth nothing until a knob is
    /// turned. Not a wave in the sense that makes "the wave the whole gain"
    /// — a released note carrying one still has its envelope. (A knob on a
    /// written zero has offset 0 and IS the whole gain, as `Gm Lfo { base: 0 }` is.)
    pub fn is_knob_delta(&self) -> bool {
        !self.waves.is_empty()
            && self.waves.iter().all(|w| matches!(w.shape, WaveShape::Ctl { .. }))
            && self.waves.iter().any(|w| matches!(w.shape, WaveShape::Ctl { offset, .. } if offset != 0.0))
    }

    /// Whether any wave in this term is fast enough to need per-sample
    /// evaluation.
    #[inline]
    pub fn is_fast(&self) -> bool {
        self.waves.iter().any(|w| w.rate_hz_now().abs() >= FAST_HZ)
    }
}

/// One term's last two grid values, for interpolation. `grid == u64::MAX`
/// means nothing cached.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModCache {
    pub grid: u64,
    pub v0: f64,
    pub v1: f64,
}

impl ModCache {
    pub const EMPTY: ModCache = ModCache { grid: u64::MAX, v0: 0.0, v1: 0.0 };
}

/// As [`apply`], with slow terms read off the control grid. `cache` holds
/// one entry per term and belongs to the voice; it is invalidated by the voice
/// when its op changes.
#[inline]
///
/// `base_mult` is 1 for an ordinary op, whose gain terms are relative to its
/// written gain (`g · (1 + Σv)`), and 0 for one whose written gain is zero,
/// whose gain terms are then the whole gain (`unit · Σv`).
pub fn apply_cached(
    mods: &[ModDef],
    cache: &mut [ModCache],
    channel: usize,
    piece_at: u64,
    note_at: u64,
    sample_rate: f64,
    base_mult: f64,
    frequency: &mut f64,
    gain: &mut f64,
    index: &mut f64,
    width: &mut f64,
) {
    let k = piece_at / CONTROL_GRID;
    let off = piece_at - k * CONTROL_GRID;
    let frac = off as f64 / CONTROL_GRID as f64;
    let (mut dg, mut dp) = (0.0, 0.0);
    for (m, c) in mods.iter().zip(cache.iter_mut()) {
        if matches!(m.target, ModTarget::Macro(_)) {
            continue;
        }
        let v = if m.is_fast() {
            m.value(piece_at, note_at, sample_rate)
        } else {
            if c.grid != k {
                // The note clock at the grid points, kept in step with the
                // piece clock (they advance together within an op).
                let note0 = note_at.saturating_sub(off);
                let v0 = if c.grid != u64::MAX && c.grid + 1 == k {
                    c.v1
                } else {
                    m.value(k * CONTROL_GRID, note0, sample_rate)
                };
                let v1 = m.value((k + 1) * CONTROL_GRID, note0 + CONTROL_GRID, sample_rate);
                *c = ModCache { grid: k, v0, v1 };
            }
            c.v0 + (c.v1 - c.v0) * frac
        };
        match m.target {
            ModTarget::Frequency => *frequency += v,
            ModTarget::Gain => dg += v,
            ModTarget::Pan => dp += v,
            ModTarget::Index => *index += v,
            ModTarget::Width => *width += v,
            ModTarget::Macro(_) => {}
        }
    }
    if dg != 0.0 || base_mult != 1.0 {
        *gain *= (base_mult + dg).max(0.0);
    }
    if dp != 0.0 {
        let tilt = if channel == 0 { 1.0 - dp } else { 1.0 + dp };
        *gain *= tilt.max(0.0);
    }
}

/// Apply a voice's modulations to one sample's frequency and gain.
///
/// `channel` is the voice's index: 0 is left, 1 is right. `piece_at` is the
/// absolute sample position in the piece; `note_at` is the position within the
/// note.
#[inline]
pub fn apply(
    mods: &[ModDef],
    channel: usize,
    piece_at: u64,
    note_at: u64,
    sample_rate: f64,
    frequency: &mut f64,
    gain: &mut f64,
) {
    // A slot is ONE value: a constant plus the sum of its terms. Gain and
    // pan terms are summed and applied once. Multiplying the gain by
    // `(1 + v)` per term rendered a product of the terms instead — right for
    // a single LFO, wrong the moment two are composed: `Gm Lfo{…} | Gm Lfo{…}`
    // is three terms after the multiply law distributes it, and their product
    // put a squared window at four times its written height. Measured.
    let (mut dg, mut dp) = (0.0, 0.0);
    for m in mods {
        if matches!(m.target, ModTarget::Macro(_)) {
            continue;
        }
        let v = m.value(piece_at, note_at, sample_rate);
        match m.target {
            ModTarget::Frequency => *frequency += v,
            ModTarget::Gain => dg += v,
            ModTarget::Pan => dp += v,
        
            ModTarget::Index | ModTarget::Width | ModTarget::Macro(_) => {}
        }
    }
    if dg != 0.0 {
        *gain *= (1.0 + dg).max(0.0);
    }
    if dp != 0.0 {
        let tilt = if channel == 0 { 1.0 - dp } else { 1.0 + dp };
        *gain *= tilt.max(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::Clock as ModClock;

    /// A slow wave is read off the 32-sample control grid and drawn straight
    /// between points. Against the exact per-sample evaluation that is parts in
    /// ten thousand on a 5 Hz vibrato — and the grid is on the piece clock, so
    /// the same render comes out of any block size.
    #[test]
    fn a_slow_wave_on_the_grid_is_the_exact_wave_to_a_part_in_ten_thousand() {
    let m = ModDef {
        target: ModTarget::Frequency,
        depth: 3.0,
        waves: vec![Wave { rate_hz: 5.0, phase: 0.1, shape: WaveShape::Builtin(LfoShape::Sine), clock: ModClock::Piece, ctl: None }],
    };
    let mut cache = vec![ModCache::EMPTY];
    let mut worst = 0.0f64;
    for at in 1000u64..1000 + 48_000 {
        let (mut fa, mut ga, mut fb, mut gb) = (0.0, 1.0, 0.0, 1.0);
        apply(std::slice::from_ref(&m), 0, at, at, 48_000.0, &mut fa, &mut ga);
        apply_cached(std::slice::from_ref(&m), &mut cache, 0, at, at, 48_000.0, 1.0, &mut fb, &mut gb, &mut 0.0, &mut 0.0);
        worst = worst.max((fa - fb).abs());
    }
    assert!(worst < 3.0 * 1e-4, "worst error {worst}");
}

    /// A fast wave — audio-rate FM — is not put on the grid; it is exact.
    #[test]
    fn a_fast_wave_is_exact() {
    let m = ModDef {
        target: ModTarget::Frequency,
        depth: 300.0,
        waves: vec![Wave { rate_hz: 283.0, phase: 0.0, shape: WaveShape::Builtin(LfoShape::Sine), clock: ModClock::Piece, ctl: None }],
    };
    let mut cache = vec![ModCache::EMPTY];
    for at in 0u64..4_800 {
        let (mut fa, mut ga, mut fb, mut gb) = (0.0, 1.0, 0.0, 1.0);
        apply(std::slice::from_ref(&m), 0, at, at, 48_000.0, &mut fa, &mut ga);
        apply_cached(std::slice::from_ref(&m), &mut cache, 0, at, at, 48_000.0, 1.0, &mut fb, &mut gb, &mut 0.0, &mut 0.0);
        assert_eq!(fa, fb);
    }
}
    use crate::effects::LfoShape;

    fn m(target: ModTarget, depth: f64, phase: f64) -> ModDef {
        ModDef {
            target,
            depth,
            waves: vec![Wave { rate_hz: 1.0, phase, shape: WaveShape::Builtin(LfoShape::Sine), clock: Clock::Piece, ctl: None }],
        }
    }

    #[test]
    fn a_product_of_waves_is_their_product() {
        // Two unit sines a quarter cycle apart: at t=0 one is 0 and one is 1.
        let two = ModDef {
            target: ModTarget::Frequency,
            depth: 10.0,
            waves: vec![
                Wave { rate_hz: 1.0, phase: 0.25, shape: WaveShape::Builtin(LfoShape::Sine), clock: Clock::Piece, ctl: None },
                Wave { rate_hz: 1.0, phase: 0.25, shape: WaveShape::Builtin(LfoShape::Sine), clock: Clock::Piece, ctl: None },
            ],
        };
        let (mut f, mut g) = (0.0, 1.0);
        apply(&[two], 0, 0, 0, 48_000.0, &mut f, &mut g);
        assert!((f - 10.0).abs() < 1e-9, "1 × 1 × 10: {f}");
        let (mut f, mut g) = (0.0, 1.0);
        apply(
            &[ModDef {
                target: ModTarget::Frequency,
                depth: 10.0,
                waves: vec![
                    Wave { rate_hz: 1.0, phase: 0.25, shape: WaveShape::Builtin(LfoShape::Sine), clock: Clock::Piece, ctl: None },
                    Wave { rate_hz: 1.0, phase: 0.0, shape: WaveShape::Builtin(LfoShape::Sine), clock: Clock::Piece, ctl: None },
                ],
            }],
            0, 0, 0, 48_000.0, &mut f, &mut g,
        );
        assert!(f.abs() < 1e-9, "1 × 0 × 10: {f}");
    }

    #[test]
    fn the_note_clock_restarts_at_the_note() {
        let w = ModDef {
            target: ModTarget::Frequency,
            depth: 10.0,
            waves: vec![Wave { rate_hz: 1.0, phase: 0.25, shape: WaveShape::Builtin(LfoShape::Sine), clock: Clock::Note, ctl: None }],
        };
        // Deep into the piece but at the note's first sample: the peak.
        let (mut f, mut g) = (0.0, 1.0);
        apply(&[w.clone()], 0, 1_000_000, 0, 48_000.0, &mut f, &mut g);
        assert!((f - 10.0).abs() < 1e-9, "note clock reads 0 here: {f}");
        // A quarter cycle into the note: the zero crossing, whatever the piece clock says.
        let (mut f, mut g) = (0.0, 1.0);
        apply(&[w], 0, 1_000_000, 12_000, 48_000.0, &mut f, &mut g);
        assert!(f.abs() < 1e-6, "quarter cycle later: {f}");
    }

    #[test]
    fn frequency_modulation_is_added_in_hz() {
        let mods = [m(ModTarget::Frequency, 10.0, 0.25)]; // sine at peak
        let (mut f, mut g) = (440.0, 1.0);
        apply(&mods, 0, 0, 0, 48_000.0, &mut f, &mut g);
        assert!((f - 450.0).abs() < 1e-9, "{f}");
        assert_eq!(g, 1.0, "gain untouched");
    }

    #[test]
    fn gain_modulation_scales_and_never_goes_negative() {
        let (mut f, mut g) = (440.0, 0.8);
        apply(&[m(ModTarget::Gain, 0.25, 0.25)], 0, 0, 0, 48_000.0, &mut f, &mut g);
        assert!((g - 1.0).abs() < 1e-9, "0.8 × 1.25 = {g}");

        // A depth past 1 would swing the factor negative and flip the phase.
        let (mut f, mut g) = (440.0, 0.8);
        apply(&[m(ModTarget::Gain, 4.0, 0.75)], 0, 0, 0, 48_000.0, &mut f, &mut g);
        assert_eq!(g, 0.0, "clamped at silence, not inverted");
    }

    #[test]
    fn pan_modulation_tilts_the_two_channels_apart() {
        let peak = 0.25;
        let (mut f, mut gl) = (440.0, 1.0);
        apply(&[m(ModTarget::Pan, 0.5, peak)], 0, 0, 0, 48_000.0, &mut f, &mut gl);
        let (mut f, mut gr) = (440.0, 1.0);
        apply(&[m(ModTarget::Pan, 0.5, peak)], 1, 0, 0, 48_000.0, &mut f, &mut gr);
        assert!((gl - 0.5).abs() < 1e-9, "left down: {gl}");
        assert!((gr - 1.5).abs() < 1e-9, "right up: {gr}");
    }

    #[test]
    fn modulations_stack() {
        let (mut f, mut g) = (440.0, 1.0);
        apply(
            &[m(ModTarget::Frequency, 10.0, 0.25), m(ModTarget::Frequency, 5.0, 0.25)],
            0,
            0,
            0,
            48_000.0,
            &mut f,
            &mut g,
        );
        assert!((f - 455.0).abs() < 1e-9, "both add: {f}");
    }

    #[test]
    fn an_empty_list_changes_nothing() {
        let (mut f, mut g) = (440.0, 0.7);
        apply(&[], 0, 12_345, 7, 48_000.0, &mut f, &mut g);
        assert_eq!((f, g), (440.0, 0.7));
    }

    #[test]
    fn a_knob_is_read_on_the_grid_and_ramped_between_points() {
        use weresocool_shared::TEST_SLOT_BASE;
        let slot = TEST_SLOT_BASE + 1;
        let table = ParamTable::global();
        table.set(slot, 1.0);
        let mods = [ModDef {
            target: ModTarget::Gain,
            depth: 1.0,
            waves: vec![Wave { shape: WaveShape::Ctl { slot, offset: 1.0 }, ..Default::default() }],
        }];
        assert!(!mods[0].is_fast(), "a knob has no rate");
        let mut cache = [ModCache::EMPTY];
        let gain_at = |at: u64, cache: &mut [ModCache]| {
            let (mut f, mut g) = (1.0, 1.0);
            apply_cached(&mods, cache, 0, at, at, 48_000.0, 1.0, &mut f, &mut g, &mut 0.0, &mut 0.0);
            g
        };
        // At init the term is zero: gain untouched.
        assert_eq!(gain_at(0, &mut cache), 1.0);
        // Turned: the next grid starts at the new value...
        table.set(slot, 3.0);
        let mut fresh = [ModCache::EMPTY];
        let g0 = gain_at(CONTROL_GRID * 4, &mut fresh);
        assert!((g0 - 3.0).abs() < 1e-12, "1 + (3 - 1) = 3, got {g0}");
        // ...and a stale cache draws a straight line to it across one grid.
        table.set(slot, 1.0);
        let mut c = [ModCache::EMPTY];
        let _ = gain_at(CONTROL_GRID * 8, &mut c); // caches v0 = v1 = 0 at grid 8
        table.set(slot, 3.0);
        // Cache still holds grid 8; grid 9 recomputes v0 from the cached v1
        // (0) and v1 fresh (2): halfway across, the term is 1.
        let mid = gain_at(CONTROL_GRID * 9 + CONTROL_GRID / 2, &mut c);
        assert!((mid - 2.0).abs() < 1e-12, "halfway across the grid: 1 + 1 = 2, got {mid}");
    }

    #[test]
    fn a_rate_knob_moves_a_wave() {
        use weresocool_shared::TEST_SLOT_BASE;
        let slot = TEST_SLOT_BASE + 2;
        ParamTable::global().set(slot, 2.0);
        let w = Wave {
            rate_hz: 1.0,
            shape: WaveShape::Builtin(LfoShape::Saw),
            ctl: Some(WaveCtl { rate: vec![KnobTermDef { coef: 0.5, slots: vec![(slot, 2.0)] }], phase: vec![] }),
            ..Default::default()
        };
        assert_eq!(w.rate_hz_now(), 1.0, "2 cycles per l at l = 2 s is 1 Hz");
        ParamTable::global().set(slot, 8.0);
        assert_eq!(w.rate_hz_now(), 4.0);
    }
}

/// Where a drum's moving macros are at `piece_at`, the hit's onset on the
/// piece clock: the sum of each `Macro(k)` term, by `k`. The drum adds these
/// to its written macros when it resolves the note.
pub fn macro_offsets(mods: &[ModDef], piece_at: u64, sample_rate: f64) -> [f64; 8] {
    let mut out = [0.0; 8];
    for m in mods {
        if let ModTarget::Macro(k) = m.target {
            if let Some(o) = out.get_mut(k as usize) {
                *o += m.value(piece_at, 0, sample_rate);
            }
        }
    }
    out
}
