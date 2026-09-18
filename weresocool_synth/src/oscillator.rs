use crate::{stereo_waveform::StereoWaveform, voice::Voice, Offset, SynthOp};
use num_rational::Rational64;

/// One op's rendered audio, with its room send if it has one.
#[derive(Debug, Clone, PartialEq)]
pub struct Rendered {
    pub audio: StereoWaveform,
    /// The signal for the room: the pre-head source times the send gain.
    /// `None` when this op sends nothing.
    pub send: Option<StereoWaveform>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Oscillator {
    pub voices: (Voice, Voice),
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Basis {
    pub f: Rational64,
    pub p: Rational64,
    pub g: Rational64,
    pub l: Rational64,
    pub a: Rational64,
    pub d: Rational64,
    /// THE LISTENER'S FRAME — where an unplaced point sits, added after the
    /// point's own rotation: `pos = R(ry) · (offset ⊙ scale) + (x, y, z)`.
    /// Defaults to (0, 0, 1), the reference distance dead ahead, so `Za` is
    /// an offset from it the way `Fa` is an offset from `f`.
    pub x: Rational64,
    pub y: Rational64,
    pub z: Rational64,
    /// THE VISUAL BASIS — the frame's half-extents, carried alongside the
    /// audio basis because it is the same kind of thing: the piece declaring
    /// its own units. Grouped rather than three loose fields because `d` is
    /// already taken here (audio decay), and because they are one idea.
    /// Audio never reads it.
    pub frame: VisualFrame,
}

/// The frame a piece declares for itself, in world units, as half-extents.
/// Every term is optional and they complete each other — see the renderer,
/// which fills the gaps so units stay square.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VisualFrame {
    pub w: Option<Rational64>,
    pub h: Option<Rational64>,
    pub d: Option<Rational64>,
    /// Where the light falls from. The frame says where the edges are; this
    /// says how it is lit. Rides here because both are the same kind of
    /// thing — the piece declaring its own visual basis — and both are
    /// read at the same moment by the renderer.
    pub light: Option<(Rational64, Rational64, Rational64)>,
}

impl Oscillator {
    pub fn init() -> Self {
        Self {
            voices: (Voice::init(0), Voice::init(1)),
        }
    }

    pub fn copy_state_from(&mut self, other: &Oscillator) {
        self.voices.0.copy_state_from(&other.voices.0);
        self.voices.1.copy_state_from(&other.voices.1);
    }

    pub fn update<Op: SynthOp>(&mut self, op: &Op, offset: &Offset) {
        let (ref mut l_voice, ref mut r_voice) = self.voices;
        l_voice.update(op, offset);
        r_voice.update(op, offset);
    }

    /// Re-latch per-op voice state after a mid-op seek — see
    /// `Voice::latch_for_seek`.
    pub fn latch_for_seek<Op: SynthOp>(&mut self, op: &Op) {
        self.voices.0.latch_for_seek(op);
        self.voices.1.latch_for_seek(op);
    }

    pub fn generate<Op: SynthOp>(&mut self, op: &Op, offset: &Offset) -> StereoWaveform {
        self.generate_with_send(op, offset).audio
    }

    /// Render one op, and with it its room send, if it has one.
    pub fn generate_with_send<Op: SynthOp>(&mut self, op: &Op, offset: &Offset) -> Rendered {
        let (ref mut l_voice, ref mut r_voice) = self.voices;
        if op.room_send_gain() == 0.0 {
            let l_buffer = l_voice.generate_waveform(op, offset);
            let r_buffer = r_voice.generate_waveform(op, offset);
            return Rendered { audio: StereoWaveform { l_buffer, r_buffer }, send: None };
        }
        let (mut send_l, mut send_r) = (Vec::new(), Vec::new());
        let l_buffer = l_voice.generate_waveform_into(op, offset, Some(&mut send_l));
        let r_buffer = r_voice.generate_waveform_into(op, offset, Some(&mut send_r));
        Rendered {
            audio: StereoWaveform { l_buffer, r_buffer },
            send: Some(StereoWaveform { l_buffer: send_l, r_buffer: send_r }),
        }
    }
}
