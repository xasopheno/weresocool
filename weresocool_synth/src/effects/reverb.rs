use super::{Effect, FxKind, ReverbDef, Slew};

/// Dattorro plate reverb (the vendored `reverb` crate) as a bus effect:
/// mono-summed input, true stereo tank output, wet/dry mix outside.
#[derive(Debug, Clone, PartialEq)]
pub struct ReverbFx {
    def: ReverbDef,
    sample_rate: f64,
    inner: reverb::Reverb,
    size: Slew,
    damp: Slew,
    mix: Slew,
}

impl ReverbFx {
    pub fn new(def: ReverbDef, sample_rate: f64) -> Self {
        let mut fx = Self {
            def,
            sample_rate,
            inner: reverb::Reverb::new(),
            size: Slew::new(sample_rate),
            damp: Slew::new(sample_rate),
            mix: Slew::new(sample_rate),
        };
        fx.apply(def.size.base, def.damp.base);
        fx
    }

    #[inline(always)]
    fn apply(&mut self, size: f64, damp: f64) {
        // decay 0.5 (small room) .. 0.98 (very long)
        let decay = 0.5 + 0.48 * size.clamp(0.0, 1.0);
        self.inner.decay(decay as f32);
        self.inner.damping(damp.clamp(0.0, 1.0) as f32);
    }
}

impl Effect for ReverbFx {
    fn set_kind(&mut self, kind: &FxKind) {
        if let FxKind::Reverb(def) = kind {
            if *def != self.def {
                self.def = *def;
                self.apply(def.size.base, def.damp.base);
            }
        }
    }

    fn process(&mut self, l: &mut [f64], r: &mut [f64], start_sample: u64) {
        let sr = self.sample_rate;
        let def = self.def;
        let tank_modulated = def.size.is_modulated() || def.damp.is_modulated();
        for i in 0..l.len() {
            let s = start_sample + i as u64;
            if tank_modulated {
                let size = self.size.next(def.size.at(s, sr));
                let damp = self.damp.next(def.damp.at(s, sr));
                self.apply(size, damp);
            }
            let mix = self.mix.next(def.mix.at(s, sr).clamp(0.0, 1.0));
            let input = ((l[i] + r[i]) * 0.5) as f32;
            let (wl, wr) = self.inner.calc_sample_stereo(input);
            l[i] = l[i] * (1.0 - mix) + wl as f64 * mix;
            r[i] = r[i] * (1.0 - mix) + wr as f64 * mix;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Signal;
    use super::*;

    #[test]
    fn an_impulse_grows_a_tail() {
        let def = ReverbDef {
            size: Signal::constant(0.8),
            damp: Signal::constant(0.3),
            mix: Signal::constant(1.0),
        };
        let mut fx = ReverbFx::new(def, 48_000.0);
        let n = 48_000;
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 1.0;
        r[0] = 1.0;
        fx.process(&mut l, &mut r, 0);
        let energy = |a: &[f64]| a.iter().map(|x| x * x).sum::<f64>();
        assert!(energy(&l[..4800]) > 0.0, "early reflections present");
        assert!(
            energy(&l[24_000..]) > 0.0,
            "tail still ringing after half a second"
        );
        assert!(energy(&l[24_000..]) < energy(&l[..24_000]), "and decaying");
        assert!(
            l.iter().zip(&r).any(|(a, b)| (a - b).abs() > 1e-6),
            "stereo, not mono"
        );
    }
}
