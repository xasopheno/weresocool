//! Regression tests for drum note → silence transitions.
//!
//! Drum envelopes are functions of time-since-note-on, but ops restart their
//! sample clock at 0. Before the persistent drum note clock, a drum followed
//! by a silence op (`Seq [bd, Fm 0, bd]`) replayed its entire attack inside
//! the "silence" — a loud ghost hit fading over the ~11 ms gain smoothing —
//! while a spurious self-crossfade double-ran every stateful drum filter.
//! These tests render that exact shape and assert the silence region contains
//! only a smoothly decaying tail.

#[cfg(test)]
mod drum_transition_tests {
    use crate::generation::{RenderReturn, RenderType};
    use crate::interpretable::{InputType::Language, Interpretable};
    use weresocool_shared::Settings;

    const TRANSITION_COMPOSITION: &str = "
        { f: 55, l: 1/2, g: 1, p: 0 }

        bd = {
            Kick {
                pitch_decay: 0.015,
                pitch_range: 2.2,
                amp_decay: 0.55,
                hump: 2.85,
                ks_mix: 0.95
            }
        }

        main = {
            Seq [bd, Fm 0, bd, Silence 1, bd]
        }
    ";

    fn render_mono(language: &str) -> (Vec<f64>, f64) {
        let render_return = Language(language)
            .make(RenderType::StereoWaveform, None)
            .expect("Failed to render test composition");

        let sw = match render_return {
            RenderReturn::StereoWaveform(sw) => sw,
            _ => panic!("Expected StereoWaveform from render"),
        };

        let mono: Vec<f64> = sw
            .l_buffer
            .iter()
            .zip(sw.r_buffer.iter())
            .map(|(l, r)| (l + r) / 2.0)
            .collect();
        (mono, Settings::global().sample_rate)
    }

    /// The silence after a drum hit must contain only the hit's decaying
    /// tail: no retriggered attack (peak spike) and no discontinuities
    /// (sample-to-sample jumps).
    #[test]
    fn drum_tail_rings_through_silence_without_retrigger() {
        let (mono, sample_rate) = render_mono(TRANSITION_COMPOSITION);

        // Note grid: bd 0–0.5s, Fm 0 0.5–1.0s, bd 1.0–1.5s,
        // Silence 1.5–2.0s, bd 2.0–2.5s.
        for (start, end, label) in [(0.5, 1.0, "Fm 0"), (1.5, 2.0, "Silence")] {
            let a = (start * sample_rate) as usize;
            let b = (end * sample_rate) as usize;
            let region = &mono[a..b];

            // Tail level just before the boundary — the silence region may
            // never exceed it. A retriggered attack was ~10x louder.
            let pre_window = &mono[a.saturating_sub((0.01 * sample_rate) as usize)..a];
            let pre_peak = pre_window.iter().fold(0.0_f64, |m, s| m.max(s.abs()));
            let region_peak = region.iter().fold(0.0_f64, |m, s| m.max(s.abs()));
            assert!(
                region_peak <= pre_peak * 1.5 + 1e-6,
                "Drum retriggered inside {label} region: \
                 peak {region_peak:.4} vs pre-boundary tail {pre_peak:.4}"
            );

            // No clicks: max sample-to-sample jump stays tiny. The old
            // retrigger produced jumps > 0.02 at the boundary.
            let max_jump = region
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0_f64, f64::max);
            assert!(
                max_jump < 0.005,
                "Click in {label} region: max sample-to-sample jump {max_jump:.5}"
            );
        }
    }

    /// Note-ons out of silence must keep their instant transient — the
    /// fade machinery added for tails must not soften real hits.
    #[test]
    fn drum_note_on_keeps_transient_after_silence() {
        let (mono, sample_rate) = render_mono(TRANSITION_COMPOSITION);

        for note_start in [1.0, 2.0] {
            let a = (note_start * sample_rate) as usize;
            let attack = &mono[a..a + (0.01 * sample_rate) as usize];
            let attack_peak = attack.iter().fold(0.0_f64, |m, s| m.max(s.abs()));
            assert!(
                attack_peak > 0.05,
                "Drum transient buried at {note_start}s: \
                 first 10 ms peak only {attack_peak:.4}"
            );
        }
    }
}

#[cfg(test)]
mod drum_typed_rest_tests {
    use crate::generation::{RenderReturn, RenderType};
    use crate::interpretable::{InputType::Language, Interpretable};
    use weresocool_shared::Settings;

    fn render_mono(src: &str) -> (Vec<f64>, f64) {
        let sw = match Language(src).make(RenderType::StereoWaveform, None).expect("render failed") {
            RenderReturn::StereoWaveform(sw) => sw,
            _ => panic!("expected StereoWaveform"),
        };
        let mono = sw.l_buffer.iter().zip(sw.r_buffer.iter()).map(|(l, r)| (l + r) / 2.0).collect();
        (mono, Settings::global().sample_rate)
    }

    fn peak(v: &[f64]) -> f64 {
        v.iter().fold(0.0_f64, |m, s| m.max(s.abs()))
    }

    /// `Kick 808 | Seq [Fm 1, Fm 0]`: the rest carries the drum oscillator
    /// too, so it is a drum-typed op — but it is not a hit. Its first sample
    /// used to restart the drum's note clock at 0, which replayed the attack
    /// inside the rest, faded only by the gain smoother: a 10 ms burst of
    /// kick body (or hihat air) at the head of every rest after every hit.
    /// Heard as a click on each one. The rest must hold only the tail.
    #[test]
    fn a_drum_typed_rest_does_not_restart_the_hit() {
        for (drum, label) in [("Kick 808", "kick"), ("HiHat 808", "hihat"), ("Tom 808", "tom")] {
            let src = format!(
                "{{ f: 110, l: 1/2, g: 1, p: 0 }}\n\
                 main = {{ Overlay [{drum} | Fm 1/2] | Seq [Fm 1, Fm 0, Fm 1, Fm 0] }}"
            );
            let (mono, sr) = render_mono(&src);
            // Grid: hit 0–0.5 s, rest 0.5–1.0 s, hit 1.0–1.5 s, rest 1.5–2.0 s.
            for rest_start in [0.5, 1.5] {
                let a = (rest_start * sr) as usize;
                let b = ((rest_start + 0.5) * sr) as usize;
                let pre = peak(&mono[a - (0.01 * sr) as usize..a]);
                let head = peak(&mono[a..a + (0.02 * sr) as usize]);
                assert!(
                    head <= pre * 1.5 + 1e-6,
                    "{label}: the rest at {rest_start}s re-attacks: first 20 ms peak {head:.4} vs tail before it {pre:.4}"
                );
                let max_jump = mono[a..b].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0_f64, f64::max);
                assert!(max_jump < 0.005, "{label}: click in the rest at {rest_start}s: jump {max_jump:.5}");
            }
            // The hits themselves keep their transients.
            for hit_start in [0.0, 1.0] {
                let a = (hit_start * sr) as usize;
                assert!(peak(&mono[a..a + (0.01 * sr) as usize]) > 0.02, "{label}: hit at {hit_start}s is buried");
            }
        }
    }
}

#[cfg(test)]
mod drum_choke_tests {
    use crate::generation::{RenderReturn, RenderType};
    use crate::interpretable::{InputType::Language, Interpretable};
    use weresocool_shared::Settings;

    /// A note-on that cuts a still-ringing drum must not produce a
    /// one-sample step (audible pop). The soft choke decays the cut
    /// tail over ~3 ms instead.
    #[test]
    fn choked_drums_do_not_pop() {
        let src = "
            { f: 55, l: 1/6, g: 1, p: 0 }
            bd = { Kick wsc }
            sn = { Snare wsc | Fm 3 }
            main = { Seq [bd, bd, bd, sn | Lm 1/4 | Repeat 4] }
        ";
        let render_return = Language(src)
            .make(RenderType::StereoWaveform, None)
            .expect("render failed");
        let sw = match render_return {
            RenderReturn::StereoWaveform(sw) => sw,
            _ => panic!("expected StereoWaveform"),
        };
        let mono: Vec<f64> = sw
            .l_buffer
            .iter()
            .zip(sw.r_buffer.iter())
            .map(|(l, r)| (l + r) / 2.0)
            .collect();
        let sr = Settings::global().sample_rate;
        // Kick-on-kick boundaries at 1/6 s; rolls retrigger inside slot 4.
        for k in 1..3 {
            let b = (k as f64 / 6.0 * sr) as usize;
            let jump = (mono[b] - mono[b - 1]).abs();
            assert!(
                jump < 0.02,
                "kick choke pop at boundary {}: one-sample jump {:.4}",
                k,
                jump
            );
        }
    }
}
