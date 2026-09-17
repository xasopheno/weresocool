//! Putting a voice somewhere, for the ear rather than the eye.
//!
//! The listener sits at the origin: `x` to the right, `y` up, `z` forward.
//! Distance is `r = sqrt(x² + y² + z²)` with `r = 1` the reference, where the
//! sound is unchanged. Every coordinate arrives as a [`Signal`], so it can
//! carry an LFO and a position can move — which matters more than it sounds
//! like, because a moving source is far easier to place than a still one.
//!
//! Four cues, because the three axes of hearing are carried by three unrelated
//! mechanisms and none of them is a pan knob:
//!
//! - **Interaural time difference.** The dominant left/right cue below about
//!   1.5 kHz, and the one that makes a sound a DIRECTION instead of a knob
//!   position. Woodworth's formula for a spherical head, ±660 µs at the
//!   extremes, about 32 samples at 48 kHz. Read at a fractional offset, so a
//!   moving source bends pitch on the way past. That Doppler is not an
//!   artefact; it is the same thing that happens to a passing car.
//! - **Head shadow.** The far ear hears less, and hears less TREBLE, because a
//!   head is an obstacle and low frequencies bend around it while high ones do
//!   not. Level alone reads as a knob; level plus shadow reads as a side.
//! - **Elevation.** Carried almost entirely by a notch the outer ear cuts
//!   somewhere in 6–11 kHz, whose centre climbs as a source rises. There is no
//!   time or level cue for up: every point on a cone around the ear axis shares
//!   an ITD and an ILD. This is also why elevation is personal — the notch is a
//!   function of the shape of YOUR ear — and why it is the least reliable of
//!   the three.
//! - **Distance.** Level falls as 1/r, and air eats the top as it goes. The
//!   strongest distance cue of all is the ratio of direct sound to reverberant
//!   sound, which needs a send bus and is not here yet; put one shared `Reverb`
//!   after the voices and level plus air absorption carry the rest.
//!
//! Front and back are NOT separable here, and cannot be without an
//! individualised HRTF or head tracking: `z: 2` and `z: -2` share a cone of
//! confusion. Move the source and the ambiguity resolves itself.

use crate::modulation::Poly;
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

/// A point's position as the voice sees it: three offset axes and a turn,
/// each a polynomial in time, plus the listener's frame to add after the
/// rotation. `pos = R(ry) · (x, y, z) + origin`, with the scales already
/// folded into the polynomials.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlacementDef {
    pub x: Poly,
    pub y: Poly,
    pub z: Poly,
    /// Turns about the vertical.
    pub ry: Poly,
    pub origin: [f64; 3],
}

impl PlacementDef {
    /// Where the point is at one instant.
    #[inline(always)]
    pub fn at(&self, piece_at: u64, note_at: u64, sr: f64) -> (f64, f64, f64) {
        let x0 = self.x.at(piece_at, note_at, sr);
        let y0 = self.y.at(piece_at, note_at, sr);
        let z0 = self.z.at(piece_at, note_at, sr);
        let (sin, cos) = if self.ry.is_constant() && self.ry.base == 0.0 {
            (0.0, 1.0)
        } else {
            (TAU * self.ry.at(piece_at, note_at, sr)).sin_cos()
        };
        // A quarter turn takes dead ahead (+z) to the right (+x).
        let x = x0 * cos + z0 * sin;
        let z = z0 * cos - x0 * sin;
        (x + self.origin[0], y0 + self.origin[1], z + self.origin[2])
    }
}

/// Head radius in metres, and the speed of sound. Woodworth's sphere.
const HEAD_RADIUS: f64 = 0.0875;
const SPEED_OF_SOUND: f64 = 343.0;
/// Largest interaural delay, at 90°: (a/c)(π/2 + 1) ≈ 656 µs.
const MAX_ITD_SECONDS: f64 = HEAD_RADIUS / SPEED_OF_SOUND * (std::f64::consts::FRAC_PI_2 + 1.0);

/// Closest a source may get. Inside this the 1/r gain would run away and the
/// geometry stops meaning anything anyway.
const MIN_RADIUS: f64 = 0.25;

/// The pinna notch sweeps this band as a source rises from below to overhead.
const NOTCH_LOW_HZ: f64 = 6_000.0;
const NOTCH_HIGH_HZ: f64 = 11_000.0;
/// The notch's width. `k` in the state-variable filter, `Q = 1/k`. A real
/// pinna notch is narrow; a wide one stops reading as a direction and starts
/// reading as a tone control, which is the whole failure mode to avoid.
const NOTCH_K: f64 = 0.15;

/// Interaural delay in seconds for an azimuth, positive meaning the LEFT ear is
/// the far one (the source is off to the right).
#[inline]
fn itd_seconds(azimuth: f64) -> f64 {
    // Woodworth: (a/c)(θ + sin θ), folded so that past 90° the delay stops
    // growing — behind the head it shortens again toward the rear axis.
    let t = azimuth.clamp(-std::f64::consts::PI, std::f64::consts::PI);
    let folded = if t.abs() > std::f64::consts::FRAC_PI_2 {
        (std::f64::consts::PI - t.abs()) * t.signum()
    } else {
        t
    };
    HEAD_RADIUS / SPEED_OF_SOUND * (folded + folded.sin())
}

/// How often the geometry is recomputed, in samples. A position moves at LFO
/// speed, so everything derived from it — the interaural delay, the shadow,
/// the air, the notch, the distance gain — is computed once per block here
/// and ramped linearly to the next. At 48 kHz that is 750 updates a second,
/// far above anything a placement does, and it takes the ten transcendentals
/// per ear per sample this used to cost down to none. Measured: the head was
/// two thirds of a forty-eight-voice piece's render time.
const CONTROL_RATE: usize = 64;

/// Everything the per-sample path needs, computed at the control rate.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Coefs {
    /// Read position in the delay line, in samples.
    delay: f64,
    /// Distance law times the head shadow's level.
    gain: f64,
    /// One-pole coefficients for the shadow and the air.
    shadow_c: f64,
    air_c: f64,
    /// The pinna notch's state-variable coefficients.
    a1: f64,
    a2: f64,
    a3: f64,
    /// `r`, for the room send.
    r: f64,
}

impl Coefs {
    #[inline(always)]
    fn step_toward(&mut self, target: &Coefs, n: f64) -> Coefs {
        let inv = 1.0 / n;
        Coefs {
            delay: (target.delay - self.delay) * inv,
            gain: (target.gain - self.gain) * inv,
            shadow_c: (target.shadow_c - self.shadow_c) * inv,
            air_c: (target.air_c - self.air_c) * inv,
            a1: (target.a1 - self.a1) * inv,
            a2: (target.a2 - self.a2) * inv,
            a3: (target.a3 - self.a3) * inv,
            r: (target.r - self.r) * inv,
        }
    }
    #[inline(always)]
    fn advance(&mut self, step: &Coefs) {
        self.delay += step.delay;
        self.gain += step.gain;
        self.shadow_c += step.shadow_c;
        self.air_c += step.air_c;
        self.a1 += step.a1;
        self.a2 += step.a2;
        self.a3 += step.a3;
        self.r += step.r;
    }
}

/// One voice's place in the world. A voice is one ear's worth of signal, so
/// `channel` 0 is the left ear and 1 the right, and the two instances of this
/// disagree about everything in exactly the way two ears do.
#[derive(Debug, Clone, PartialEq)]
pub struct Spatializer {
    sample_rate: f64,
    /// Interaural delay line. Sized for the full head crossing plus slack.
    delay: Vec<f64>,
    write: usize,
    /// Elevation notch, one state-variable filter.
    ic1: f64,
    ic2: f64,
    /// Head-shadow and air-absorption one-poles.
    shadow: f64,
    air: f64,
    /// The values in force this sample, and how much they move per sample
    /// toward the next control-rate target.
    cur: Coefs,
    step: Coefs,
    /// Samples left before the geometry is recomputed. Zero on a fresh or
    /// reset head, so the first sample snaps to its target instead of ramping
    /// in from nowhere.
    left: usize,
    primed: bool,
    /// The clock position this last ran at, so a GAP can be detected.
    last_at: Option<u64>,
}

impl Spatializer {
    pub fn new(sample_rate: f64) -> Self {
        let max = (MAX_ITD_SECONDS * sample_rate).ceil() as usize + 4;
        Self {
            sample_rate,
            delay: vec![0.0; max + 2],
            write: 0,
            ic1: 0.0,
            ic2: 0.0,
            shadow: 0.0,
            air: 0.0,
            cur: Coefs::default(),
            step: Coefs::default(),
            left: 0,
            primed: false,
            last_at: None,
        }
    }

    /// Forget everything. The delay line and the two one-poles hold audio, and
    /// a placed voice only runs while it IS placed — so across a rest, or a
    /// stretch of unplaced notes, or a seek, the buffer sits frozen holding the
    /// last note's tail. Reading it out at the next note-on flushes that tail
    /// in one buffer length: about a millisecond of the wrong sound at the
    /// wrong level, which is an audible click at every entry.
    fn reset(&mut self) {
        self.delay.iter_mut().for_each(|x| *x = 0.0);
        self.write = 0;
        self.ic1 = 0.0;
        self.ic2 = 0.0;
        self.shadow = 0.0;
        self.air = 0.0;
        // The next sample snaps to its own target rather than gliding from a
        // stale one, so a new note opens in its own place instead of sliding
        // in from wherever the last one stopped.
        self.left = 0;
        self.primed = false;
    }

    #[inline(always)]
    fn read(&self, delay: f64) -> f64 {
        let cap = self.delay.len();
        let d = delay.clamp(0.0, (cap - 2) as f64);
        let i = d.floor();
        let frac = d - i;
        // `write` has already advanced past the newest sample, so delay 0
        // lives at `write - 1`. Reading at `write - i` instead made the
        // nearest ear ask for a delay of one whole buffer, which wrapped
        // straight back to zero and collapsed the interaural difference.
        let a = (self.write + cap - 1 - i as usize) % cap;
        let b = (a + cap - 1) % cap;
        self.delay[a] + (self.delay[b] - self.delay[a]) * frac
    }

    #[inline(always)]
    fn one_pole_coef(hz: f64, sample_rate: f64) -> f64 {
        let fc = hz.clamp(200.0, sample_rate * 0.45);
        1.0 - (-TAU * fc / sample_rate).exp()
    }

    /// The geometry at one instant, as the numbers the sample loop needs.
    fn target(&self, def: &PlacementDef, channel: usize, at: u64, note_at: u64) -> Coefs {
        let sr = self.sample_rate;
        let (x, y, z) = def.at(at, note_at, sr);

        let r = (x * x + y * y + z * z).sqrt().max(MIN_RADIUS);
        // Azimuth: 0 straight ahead, positive to the right.
        let azimuth = x.atan2(z);
        // Elevation: 0 level, +π/2 overhead.
        let elevation = (y / r).clamp(-1.0, 1.0).asin();

        // ── the two ears disagree ────────────────────────────────────────
        // Split the interaural delay symmetrically around a fixed bias so that
        // neither ear ever asks for a negative delay, while the DIFFERENCE
        // between them stays exactly Woodworth's.
        let itd = itd_seconds(azimuth) * sr;
        let bias = MAX_ITD_SECONDS * sr * 0.5;
        let delay = (if channel == 0 { bias + itd * 0.5 } else { bias - itd * 0.5 }).max(0.0);

        // Cosine of the angle between the source and this ear's outward
        // axis: +1 straight at it, 0 dead ahead, -1 with the head in between.
        let facing = if channel == 0 { -azimuth.sin() } else { azimuth.sin() };
        // Only the FAR half is shadowed. A source dead ahead has no head
        // between it and either ear, so it must arrive at both unchanged —
        // scaling the shadow with `facing` directly made every frontal sound
        // dark in both ears, which is a tone control, not a position.
        let shade = (-facing).max(0.0);
        let shadow_gain = 1.0 - 0.5 * shade;
        let shadow_hz = 20_000.0 + (1_200.0 - 20_000.0) * shade;

        // ── distance ─────────────────────────────────────────────────────
        let gain = shadow_gain / r;
        // Air eats the top as the distance grows. At r = 1 it is transparent.
        let air_hz = 20_000.0 / (1.0 + (r - 1.0).max(0.0) * 0.6);

        // ── elevation ────────────────────────────────────────────────────
        let up = (elevation / std::f64::consts::FRAC_PI_2).clamp(-1.0, 1.0);
        let notch_hz = NOTCH_LOW_HZ + (NOTCH_HIGH_HZ - NOTCH_LOW_HZ) * (up + 1.0) * 0.5;
        // The pinna notch. A state-variable filter's notch output is the input
        // minus its bandpass, which the topology already computes on the way to
        // everything else.
        let g = (std::f64::consts::PI * notch_hz.min(sr * 0.45) / sr).tan();
        let a1 = 1.0 / (1.0 + g * (g + NOTCH_K));
        let a2 = g * a1;
        let a3 = g * a2;

        Coefs {
            delay,
            gain,
            shadow_c: Self::one_pole_coef(shadow_hz, sr),
            air_c: Self::one_pole_coef(air_hz, sr),
            a1,
            a2,
            a3,
            r,
        }
    }

    /// Place one sample. `at` is the absolute piece position, the same clock
    /// every LFO in the language reads.
    ///
    /// Writes into `send` the gain that UNDOES the distance law — `r` — so that
    /// multiplying the returned direct sample by it gives a signal whose level
    /// no longer falls with distance. That is what a `Room` stage is fed: the
    /// reverberant field does not fall with source distance, so the ratio of
    /// direct to reverberant becomes the distance cue on its own.
    #[inline]
    pub fn process(
        &mut self,
        def: &PlacementDef,
        channel: usize,
        at: u64,
        note_at: u64,
        input: f64,
        send: &mut f64,
    ) -> f64 {
        // A jump of more than one buffer length means everything held in the
        // delay line predates the gap.
        let gap = self
            .last_at
            .is_none_or(|prev| at.abs_diff(prev.wrapping_add(1)) as usize > self.delay.len());
        if gap {
            self.reset();
        }
        self.last_at = Some(at);

        // ── the geometry, at the control rate ────────────────────────────
        if self.left == 0 {
            let target = self.target(def, channel, at, note_at);
            if self.primed {
                self.step = self.cur.step_toward(&target, CONTROL_RATE as f64);
            } else {
                self.cur = target;
                self.step = Coefs::default();
                self.primed = true;
            }
            self.left = CONTROL_RATE;
        }
        self.cur.advance(&self.step);
        self.left -= 1;
        let c = self.cur;
        *send = c.r;

        // ── run it ───────────────────────────────────────────────────────
        self.delay[self.write] = input;
        self.write = (self.write + 1) % self.delay.len();
        let mut s = self.read(c.delay) * c.gain;

        // Head shadow, then air: two one-poles, cheap and in the right order.
        self.shadow += c.shadow_c * (s - self.shadow);
        s = self.shadow;
        self.air += c.air_c * (s - self.air);
        s = self.air;

        let v3 = s - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;

        s - NOTCH_K * v1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 48_000.0;

    fn at(x: f64, y: f64, z: f64) -> PlacementDef {
        PlacementDef {
            x: Poly::constant(x),
            y: Poly::constant(y),
            z: Poly::constant(z),
            ry: Poly::constant(0.0),
            origin: [0.0; 3],
        }
    }

    /// Render one input through both ears and hand back (left, right).
    fn ears(def: &PlacementDef, input: &[f64]) -> (Vec<f64>, Vec<f64>) {
        let mut l = Spatializer::new(SR);
        let mut r = Spatializer::new(SR);
        let mut s = 0.0;
        let lo: Vec<f64> = input.iter().enumerate().map(|(i, x)| l.process(def, 0, i as u64, i as u64, *x, &mut s)).collect();
        let ro: Vec<f64> = input.iter().enumerate().map(|(i, x)| r.process(def, 1, i as u64, i as u64, *x, &mut s)).collect();
        (lo, ro)
    }

    /// Positive means the RIGHT channel arrives first, in samples.
    ///
    /// The cross-correlation peaks at the shift that makes the right channel
    /// line up with the left, so a peak at +d means the right is d samples
    /// LATE. The lead is the negative of it.
    fn lead(l: &[f64], r: &[f64]) -> i64 {
        let span = 64i64;
        let mid = l.len() / 2;
        let win = 4_000;
        let score = |shift: i64| -> f64 {
            (0..win)
                .map(|i| {
                    let li = (mid + i) as i64;
                    let ri = li + shift;
                    l[li as usize] * r[ri as usize]
                })
                .sum()
        };
        -(-span..=span)
            .max_by(|a, b| score(*a).partial_cmp(&score(*b)).unwrap())
            .unwrap()
    }

    fn click_train(n: usize) -> Vec<f64> {
        (0..n).map(|i| if i % 800 == 0 { 1.0 } else { 0.0 }).collect()
    }

    /// Real broadband noise. An earlier version of this used `(i * 7919) %
    /// 1009`, which looks random and is not: the step is a constant modulo
    /// the period, so the sequence is a RAMP that wraps — a sawtooth at
    /// 7.3 kHz. It sat right on the elevation notch and made two of these
    /// tests measure the generator instead of the filter.
    fn noise(n: usize) -> Vec<f64> {
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        (0..n)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
            })
            .collect()
    }

    #[test]
    fn straight_ahead_reaches_both_ears_together() {
        let (l, r) = ears(&at(0.0, 0.0, 2.0), &click_train(40_000));
        assert_eq!(lead(&l, &r), 0, "no interaural delay dead ahead");
    }

    #[test]
    fn a_source_on_the_right_reaches_the_right_ear_first() {
        let (l, r) = ears(&at(2.0, 0.0, 0.0), &click_train(40_000));
        let d = lead(&l, &r);
        // Full 90°: (a/c)(π/2 + 1) ≈ 656 µs ≈ 31.5 samples at 48 kHz.
        assert!(d >= 28 && d <= 34, "right should lead by about 31 samples, got {d}");
    }

    #[test]
    fn the_sides_are_mirror_images() {
        let (l, r) = ears(&at(-2.0, 0.0, 0.0), &click_train(40_000));
        let d = lead(&l, &r);
        assert!(d <= -28 && d >= -34, "left should lead by about 31 samples, got {d}");
    }

    #[test]
    fn the_far_ear_is_quieter_and_duller() {
        let input = noise(40_000);
        let (l, r) = ears(&at(2.0, 0.0, 0.0), &input);
        let tail = 20_000;
        let rms = |v: &[f64]| (v[tail..].iter().map(|x| x * x).sum::<f64>() / (v.len() - tail) as f64).sqrt();
        let bright = |v: &[f64]| {
            let t = &v[tail..];
            let d: f64 = t.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
            d / t.iter().map(|x| x.abs()).sum::<f64>().max(1e-12)
        };
        assert!(rms(&r) > rms(&l), "near ear louder: L {:.4} R {:.4}", rms(&l), rms(&r));
        assert!(bright(&r) > bright(&l), "near ear brighter: L {:.4} R {:.4}", bright(&l), bright(&r));
    }

    #[test]
    fn distance_takes_level_and_treble_with_it() {
        let input = noise(60_000);
        let measure = |z: f64| {
            let (l, _) = ears(&at(0.0, 0.0, z), &input);
            let t = &l[40_000..];
            let rms = (t.iter().map(|x| x * x).sum::<f64>() / t.len() as f64).sqrt();
            let d: f64 = t.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
            (rms, d / t.iter().map(|x| x.abs()).sum::<f64>().max(1e-12))
        };
        let (near_rms, near_bright) = measure(1.0);
        let (far_rms, far_bright) = measure(8.0);
        assert!(far_rms < near_rms * 0.4, "further is quieter: {near_rms:.4} vs {far_rms:.4}");
        assert!(far_bright < near_bright, "and duller: {near_bright:.4} vs {far_bright:.4}");
    }

    /// The elevation cue is a moving notch, so what changes with height is
    /// WHERE the spectrum dips, not how loud the sound is.
    #[test]
    fn elevation_moves_a_notch_rather_than_a_level() {
        let input = noise(60_000);
        let rms_of = |y: f64| {
            let (l, _) = ears(&at(0.0, y, 1.0), &input);
            let t = &l[40_000..];
            (t.iter().map(|x| x * x).sum::<f64>() / t.len() as f64).sqrt()
        };
        let down = rms_of(-1.0);
        let up = rms_of(1.0);
        assert!((up - down).abs() / down.max(1e-9) < 0.25, "height is not loudness: {down:.4} vs {up:.4}");

        // And the dip really moves: correlate each against the other's filter
        // by measuring high-frequency content, which the higher notch spares.
        let bright_of = |y: f64| {
            let (l, _) = ears(&at(0.0, y, 1.0), &input);
            let t = &l[40_000..];
            let d: f64 = t.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
            d / t.iter().map(|x| x.abs()).sum::<f64>().max(1e-12)
        };
        assert!(bright_of(1.0) != bright_of(-1.0), "the notch moved with height");
    }

    #[test]
    fn a_moving_source_stays_finite_and_keeps_moving() {
        let mut def = at(0.0, 0.0, 2.0);
        def.x.terms.push(crate::modulation::TermDef {
            depth: 2.0,
            waves: vec![crate::modulation::Wave { rate_hz: 1.0, phase: 0.0, shape: Default::default(), clock: Default::default() }],
        });
        let (l, r) = ears(&def, &noise(96_000));
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
        // The lead should be one sign early in the circle and the other later.
        let early = lead(&l[..20_000], &r[..20_000]);
        let late = lead(&l[24_000..44_000], &r[24_000..44_000]);
        assert!(early != late, "the image travelled: {early} then {late}");
    }

    /// A placed voice only runs while it IS placed, so the delay line sits
    /// frozen across a rest holding the last note's tail. Reading that out at
    /// the next entry was a near-full-scale burst, about a millisecond long,
    /// at the start of every section.
    #[test]
    fn a_gap_in_the_clock_does_not_flush_the_old_note_out() {
        let def = at(2.0, 0.0, 0.0);
        let mut s = Spatializer::new(SR);
        // A loud note.
        for i in 0..4_800u64 {
            s.process(&def, 0, i, i, 0.9, &mut 0.0);
        }
        // Silence for a second — during which nothing calls `process` at all,
        // which is exactly the bug: the buffer keeps what it had.
        // Then a new, quiet note a second later.
        let after: Vec<f64> = (0..256u64)
            .map(|i| s.process(&def, 0, 100_000 + i, i, 0.001, &mut 0.0))
            .collect();
        let loudest = after.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
        assert!(
            loudest < 0.01,
            "the new note is quiet, so nothing here may be loud: peak {loudest:.4}"
        );
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let mut def = at(1.0, 0.5, 2.0);
        def.z.terms.push(crate::modulation::TermDef {
            depth: 1.5,
            waves: vec![crate::modulation::Wave { rate_hz: 0.7, phase: 0.0, shape: Default::default(), clock: Default::default() }],
        });
        let input = noise(16_384);
        let render = |block: usize| {
            let mut s = Spatializer::new(SR);
            let mut out = Vec::with_capacity(input.len());
            let mut at_i = 0u64;
            while (at_i as usize) < input.len() {
                let end = ((at_i as usize) + block).min(input.len());
                for i in (at_i as usize)..end {
                    out.push(s.process(&def, 0, i as u64, i as u64, input[i], &mut 0.0));
                }
                at_i = end as u64;
            }
            out
        };
        let a = render(128);
        let b = render(input.len());
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-12));
    }
}
