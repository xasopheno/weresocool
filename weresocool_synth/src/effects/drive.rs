use super::{Effect, FxKind, Signal, Slew};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum DriveShape {
    #[default]
    Tanh,
    Fold,
    Clip,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DriveDef {
    /// Input gain into the shaper. Modulate it and a static tone moves.
    pub gain: Signal,
    /// Output level after the shaper.
    pub out: Signal,
    pub shape: DriveShape,
}

/// A waveshaper on the bus: tanh saturation, a four-stage wavefolder, or a
/// hard clip. Stateless, so nothing to reset; on the bus rather than per
/// voice so the whole mix folds together, the way one module would.
#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    def: DriveDef,
    sample_rate: f64,
    gain: Slew,
    out: Slew,
}

/// A saturator inside a loop: `shape(x × drive) / drive`, so a small signal
/// passes as it is and a hot one is bounded. `drive` 0 is a wire.
#[inline(always)]
pub fn saturate(shape: DriveShape, drive: f64, x: f64) -> f64 {
    if drive > 0.0 {
        Drive::shape(shape, x * drive) / drive
    } else {
        x
    }
}

impl Drive {
    pub fn new(def: DriveDef, sample_rate: f64) -> Self {
        Self { def, sample_rate, gain: Slew::new(sample_rate), out: Slew::new(sample_rate) }
    }

    #[inline(always)]
    pub fn shape(shape: DriveShape, x: f64) -> f64 {
        match shape {
            DriveShape::Tanh => x.tanh(),
            DriveShape::Fold => fold(x),
            DriveShape::Clip => x.clamp(-1.0, 1.0),
        }
    }
}

/// Fold `x` back into ±1 as many times as it takes — the closed-form
/// triangle, so a hot input never leaks past the rails the way a
/// fixed-stage folder does.
#[inline(always)]
fn fold(x: f64) -> f64 {
    let p = (x + 1.0).rem_euclid(4.0);
    if p < 2.0 { p - 1.0 } else { 3.0 - p }
}

impl Effect for Drive {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Drive(def) = kind {
            self.def = def.clone();
        }
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64, note_start: u64) {
        let sr = self.sample_rate;
        let def = &self.def;
        for i in 0..l.len() {
            let s = start_sample + i as u64;
            let n = note_start + i as u64;
            let gain = self.gain.next(def.gain.at(s, n, sr));
            let out = self.out.next(def.out.at(s, n, sr));
            l[i] = Self::shape(def.shape, l[i] * gain) * out;
            r[i] = Self::shape(def.shape, r[i] * gain) * out;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_is_a_triangle_through_the_rails() {
        for (x, y) in [(0.0, 0.0), (0.5, 0.5), (1.0, 1.0), (1.5, 0.5), (2.0, 0.0), (3.0, -1.0), (4.0, 0.0), (-1.5, -0.5), (41.0, 1.0)] {
            assert!((fold(x) - y).abs() < 1e-12, "fold({x}) = {} not {y}", fold(x));
        }
    }

    #[test]
    fn every_shape_is_bounded_and_odd() {
        for shape in [DriveShape::Tanh, DriveShape::Fold, DriveShape::Clip] {
            let def = DriveDef { gain: Signal::constant(20.0), out: Signal::constant(1.0), shape };
            let mut l: Vec<f64> = (0..201).map(|i| (i as f64 - 100.0) / 50.0).collect();
            let mut r = l.clone();
            Drive::new(def, 48_000.0).process(&mut l, &mut r, 0, 0);
            assert!(l.iter().all(|x| x.abs() <= 1.0 + 1e-9), "{shape:?}");
            for i in 0..100 {
                assert!((l[i] + l[200 - i]).abs() < 1e-9, "{shape:?} odd symmetry at {i}");
            }
        }
    }
}
