use super::{Normalizer, OpCSV};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Op4D {
    pub t: f64,
    /// How far into the note this op begins, in seconds. A note rendered live
    /// arrives as many chunks, one per audio buffer, and every chunk carries
    /// the NOTE's `t` (its onset) and `l` (its whole length) — only this
    /// moves. So `t + dt` is the moment this chunk sounds, which is where a
    /// renderer should place it. Zero for a whole note and for its first
    /// chunk, and for every op of an export, so a piece exports as it did.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dt: f64,
    pub voice: usize,
    pub event: usize,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub l: f64,
    pub names: Vec<String>,
    pub colors: Vec<String>,
    /// Color gradient direction (if Some, use gradient-based color selection)
    pub color_gradient: Option<(f32, f32, f32)>,
    /// Color mix: 0 = pure gradient, 1 = pure random
    pub color_mix: f32,
    /// THE ONE SPACE. Where the point is, in the listener's frame — `x` right,
    /// `y` up, `z` forward, the same numbers the ear renders — evaluated at
    /// this op's own time, so a moving point moves. `Some` iff the point was
    /// placed by a position op; `None` falls back to `x`/`y` as pan and
    /// pitch, which is how every point was drawn before position existed.
    /// The listener is the camera: draw it relative to the eye. Left out of
    /// an export when absent, so a piece with no positions exports as it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f64; 3]>,
    /// WHERE THE NOTE IS DRAWN, when its voice says: the voice's own
    /// `Xm Ym Zm` and `Xa Ya Za` (and `Ry`), read at this op's own time, so a
    /// moving `Xa` moves. Picture only: no sound is made from it. `None` for
    /// a voice that wrote none of them. Left out of an export when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<NotePlace>,
    /// THE RECORDING THIS NOTE PLAYS, when it plays one: which file and the
    /// stretch of it this op sounds, so a picture can show what is heard.
    /// Picture only, and never exported.
    #[serde(skip)]
    pub heard: Option<Heard>,
}

/// A stretch of a recording, in seconds of the recording. `from` is where
/// the op starts reading and `to` where it stops: `to` is the lower of the
/// two for a note played backwards.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub file: std::sync::Arc<str>,
    pub from: f64,
    pub to: f64,
}

/// The voice's position words, as the picture reads them: pan and pitch put
/// the note somewhere, `mul` multiplies that about the canvas centre, `add`
/// is added, and `ry` turns the result about the centre's vertical axis (in
/// turns). Each array is `x`, `y`, `z`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct NotePlace {
    pub add: [f64; 3],
    pub mul: [f64; 3],
    pub ry: f64,
}

impl std::default::Default for Op4D {
    fn default() -> Self {
        Self {
            t: 0.0,
            dt: 0.0,
            l: 0.0,
            y: 0.0,
            x: 0.0,
            z: 0.0,
            voice: 0,
            event: 0,
            names: vec![],
            colors: vec![],
            color_gradient: None,
            color_mix: 1.0,
            pos: None,
            place: None,
            heard: None,
        }
    }
}

impl Op4D {
    pub fn normalize(&mut self, normalizer: &Normalizer) {
        self.x = 2.0 * normalize_value(self.x, normalizer.x.min, normalizer.x.max) - 1.0;
        self.y = normalize_value(self.y, normalizer.y.min, normalizer.y.max);
        self.z = normalize_value(self.z, normalizer.z.min, normalizer.z.max);
    }

    pub const fn to_op_csv(&self) -> OpCSV {
        OpCSV {
            time: self.t,
            length: self.l,
            frequency: self.y,
            pan: self.x,
            gain: self.z,
            voice: self.voice,
            event: self.event,
        }
    }
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

pub fn normalize_value(value: f64, min: f64, max: f64) -> f64 {
    // equivilance check for floats. max == min.
    let d = if (max - min).abs() < f64::EPSILON {
        1.0
    } else {
        max - min
    };
    let r = (value - min) / d;

    if f64::is_nan(r) {
        0.0
    } else {
        r
    }
}

pub fn normalize_op4d_1d(op4d_1d: &mut [Op4D]) {
    let n = Normalizer::default();
    op4d_1d.iter_mut().for_each(|op| {
        op.normalize(&n);
    })
}
