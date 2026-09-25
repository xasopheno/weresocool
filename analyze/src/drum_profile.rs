//! What a drum hit looks like in numbers: how peaky it is, how its level
//! falls, where its energy sits, how its pitch glides and how wide it is.
//!
//! Built to put a synthesized hit side by side with a produced one-shot, so
//! "does this sound like a record" becomes a list of distances. The same
//! measurements were taken of the produced kits the drum presets are tuned
//! against, so the algorithm here is the contract: change it and the targets
//! in the drum tests have to be measured again.

use realfft::RealFftPlanner;

/// Band edges in Hz for [`DrumProfile::bands`].
pub const BANDS: [f64; 11] = [20., 40., 80., 160., 320., 640., 1250., 2500., 5000., 10000., 20000.];
/// Times in seconds for [`DrumProfile::env_db`].
pub const ENV_TIMES: [f64; 8] = [0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.4, 0.8];
/// Times in seconds for [`DrumProfile::f0`].
pub const F0_TIMES: [f64; 7] = [0.002, 0.01, 0.025, 0.05, 0.1, 0.2, 0.35];

#[derive(Debug, Clone, PartialEq)]
pub struct DrumProfile {
    /// Seconds from the onset to the end of the buffer.
    pub dur: f64,
    pub peak_dbfs: f64,
    /// Peak over the RMS of the part of the hit within 20 dB of its loudest.
    /// A produced kick is 2.5-7 dB: it has been clipped into a block.
    pub crest_db: f64,
    /// Fraction of samples within 0.3 dB of the peak: how flat the top is.
    pub flat_top: f64,
    /// When the 3 ms envelope is loudest, and when it is 20 and 40 dB down.
    pub t_peak_ms: f64,
    pub t20_ms: f64,
    pub t40_ms: f64,
    /// Envelope in dB against its own peak at [`ENV_TIMES`] after the onset.
    pub env_db: Vec<f64>,
    /// Fraction of the whole hit's energy in each of the bands between [`BANDS`].
    pub bands: Vec<f64>,
    /// Spectral centroid of the first 20 ms, and of the whole hit.
    pub centroid_head: f64,
    pub centroid: f64,
    /// The body's frequency at [`F0_TIMES`], from the period between upward
    /// zero crossings under a 300 Hz lowpass. `None` where there is no body.
    pub f0: Vec<Option<f64>>,
    /// Side energy over mid energy, in dB. -120 is mono.
    pub side_db: f64,
}

/// Butterworth sections for a 4th-order lowpass, in series.
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn lowpass(fc: f64, q: f64, sr: f64) -> Self {
        let w = std::f64::consts::TAU * fc / sr;
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * q);
        let a0 = 1.0 + alpha;
        Biquad {
            b: [(1.0 - c) / 2.0 / a0, (1.0 - c) / a0, (1.0 - c) / 2.0 / a0],
            a: [-2.0 * c / a0, (1.0 - alpha) / a0],
            z: [0.0; 2],
        }
    }
    fn process(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

fn lowpass4(x: &[f64], fc: f64, sr: f64) -> Vec<f64> {
    let mut s1 = Biquad::lowpass(fc, 0.541_196_1, sr);
    let mut s2 = Biquad::lowpass(fc, 1.306_563, sr);
    x.iter().map(|&v| s2.process(s1.process(v))).collect()
}

fn db(x: f64) -> f64 {
    20.0 * (x + 1e-12).log10()
}

/// Centred moving RMS over `n` samples.
fn envelope(m: &[f64], n: usize) -> Vec<f64> {
    let n = n.max(1);
    let mut pre = vec![0.0; m.len() + 1];
    for (i, v) in m.iter().enumerate() {
        pre[i + 1] = pre[i] + v * v;
    }
    let half = n / 2;
    (0..m.len())
        .map(|i| {
            let a = i.saturating_sub(half);
            let b = (i + n - half).min(m.len());
            ((pre[b] - pre[a]) / n as f64).max(0.0).sqrt()
        })
        .collect()
}

fn power_spectrum(x: &[f64]) -> Vec<f64> {
    let mut planner = RealFftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(x.len());
    let mut input = x.to_vec();
    let mut out = fft.make_output_vec();
    fft.process(&mut input, &mut out).expect("fft");
    out.iter().map(|c| c.norm_sqr()).collect()
}

fn f0_track(m: &[f64], sr: f64) -> Vec<Option<f64>> {
    let y = lowpass4(m, 300.0, sr);
    let ymax = y.iter().fold(0.0_f64, |a, v| a.max(v.abs()));
    let zc: Vec<f64> = (0..y.len().saturating_sub(1))
        .filter(|&i| y[i] < 0.0 && y[i + 1] >= 0.0)
        .map(|i| i as f64 + (-y[i] / (y[i + 1] - y[i])))
        .collect();
    F0_TIMES
        .iter()
        .map(|&t| {
            let at = t * sr;
            let i = zc.partition_point(|&z| z < at);
            if i == 0 || i >= zc.len() {
                return None;
            }
            let (a, b) = (zc[i - 1], zc[i]);
            let seg = &y[a as usize..=(b as usize).min(y.len() - 1)];
            let amp = seg.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
            (amp >= 1e-3 * ymax).then(|| sr / (b - a))
        })
        .collect()
}

/// Profile one hit. `l` and `r` are the same length; leading silence (below
/// 5% of the peak) is skipped so a late onset does not skew the times.
pub fn profile(l: &[f64], r: &[f64], sr: f64) -> DrumProfile {
    let mid: Vec<f64> = l.iter().zip(r).map(|(a, b)| (a + b) / 2.0).collect();
    let side: Vec<f64> = l.iter().zip(r).map(|(a, b)| (a - b) / 2.0).collect();
    let peak_all = mid.iter().fold(0.0_f64, |a, v| a.max(v.abs()));
    let onset = mid.iter().position(|v| v.abs() > peak_all * 0.05).unwrap_or(0);
    let m = &mid[onset..];
    let s = &side[onset..];
    let peak = m.iter().fold(0.0_f64, |a, v| a.max(v.abs()));

    let e = envelope(m, (0.003 * sr) as usize);
    let (ipk, emax) = e.iter().enumerate().fold((0, 0.0), |(bi, bv), (i, &v)| if v > bv { (i, v) } else { (bi, bv) });
    let edb: Vec<f64> = e.iter().map(|v| db(v / emax)).collect();
    let active: Vec<f64> = m.iter().zip(&e).filter(|(_, ev)| **ev > emax * 0.1).map(|(v, _)| *v).collect();
    let rms_act = (active.iter().map(|v| v * v).sum::<f64>() / active.len().max(1) as f64).sqrt();
    let t_below = |thr: f64| {
        edb[ipk..].iter().position(|&d| d < thr).map(|p| (p + ipk) as f64 / sr).unwrap_or(m.len() as f64 / sr)
    };

    let spec = power_spectrum(m);
    let bin = sr / m.len() as f64;
    let tot: f64 = spec.iter().sum();
    let bands = BANDS
        .windows(2)
        .map(|w| {
            spec.iter().enumerate().filter(|(i, _)| {
                let f = *i as f64 * bin;
                f >= w[0] && f < w[1]
            }).map(|(_, p)| p).sum::<f64>() / tot
        })
        .collect();
    let centroid = spec.iter().enumerate().map(|(i, p)| i as f64 * bin * p).sum::<f64>() / tot;

    let hn = ((0.02 * sr) as usize).min(m.len());
    let head: Vec<f64> = m[..hn]
        .iter()
        .enumerate()
        .map(|(i, v)| v * (0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (hn - 1) as f64).cos()))
        .collect();
    let hs = power_spectrum(&head);
    let hbin = sr / hn as f64;
    let centroid_head = hs.iter().enumerate().map(|(i, p)| i as f64 * hbin * p).sum::<f64>() / hs.iter().sum::<f64>();

    let mid_e: f64 = m.iter().map(|v| v * v).sum();
    let side_e: f64 = s.iter().map(|v| v * v).sum();

    DrumProfile {
        dur: m.len() as f64 / sr,
        peak_dbfs: db(peak),
        crest_db: db(peak / rms_act),
        flat_top: m.iter().filter(|v| v.abs() > peak * 10f64.powf(-0.3 / 20.0)).count() as f64 / m.len() as f64,
        t_peak_ms: ipk as f64 / sr * 1000.0,
        t20_ms: t_below(-20.0) * 1000.0,
        t40_ms: t_below(-40.0) * 1000.0,
        env_db: ENV_TIMES.iter().map(|&t| edb[((t * sr) as usize).min(edb.len() - 1)]).collect(),
        bands,
        centroid_head,
        centroid,
        f0: f0_track(m, sr),
        side_db: 10.0 * (side_e / (mid_e + 1e-12) + 1e-12).log10(),
    }
}

impl std::fmt::Display for DrumProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let env: Vec<String> = self.env_db.iter().map(|v| format!("{v:4.0}")).collect();
        let bands: Vec<String> = self.bands.iter().map(|v| format!("{:3.0}", v * 100.0)).collect();
        let f0: Vec<String> = self.f0.iter().map(|v| v.map_or("  - ".into(), |x| format!("{x:4.0}"))).collect();
        write!(
            f,
            "pk{:5.1} cr{:5.1} ft{:4.1}% t20 {:5.0} t40 {:5.0} | env {} | bands% {} | c0 {:5.0} c {:5.0} | f0 {} | side {:5.1}",
            self.peak_dbfs, self.crest_db, self.flat_top * 100.0, self.t20_ms, self.t40_ms,
            env.join(" "), bands.join(" "), self.centroid_head, self.centroid, f0.join(" "), self.side_db
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_sine_that_glides_down_reads_as_one() {
        let sr = 48_000.0;
        let n = (0.6 * sr) as usize;
        let mut ph = 0.0;
        let x: Vec<f64> = (0..n)
            .map(|i| {
                let t = i as f64 / sr;
                let f = 50.0 + 100.0 * (-t / 0.03).exp();
                ph += std::f64::consts::TAU * f / sr;
                let g = if t < 0.1 { 1.0 } else { (-(t - 0.1) / 0.02).exp() };
                ph.sin() * g
            })
            .collect();
        let p = profile(&x, &x, sr);
        assert!(p.side_db < -100.0, "mono");
        // A 3 ms window is shorter than a 50 Hz cycle, so the envelope ripples
        // by a few dB on a held sub; the references were measured the same way.
        assert!(p.env_db[3] > -8.0 && p.env_db[4] > -8.0, "held through 100 ms: {:?}", p.env_db);
        // Held to 100 ms, then 40 dB at a 20 ms time constant is 92 ms more.
        assert!((150.0..215.0).contains(&p.t40_ms), "{}", p.t40_ms);
        let f100 = p.f0[4].unwrap();
        // 50 + 100·e^(-100/30) = 53.6 Hz, over the period that ends there.
        assert!((52.0..57.0).contains(&f100), "nearly settled: {f100}");
        let f10 = p.f0[1].unwrap();
        assert!(f10 > 100.0, "still high at 10 ms: {f10}");
        assert!(p.bands[1] > 0.5, "most energy 40-80 Hz: {:?}", p.bands);
    }
}
