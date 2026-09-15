#[cfg(test)]
mod tests {
    use crate::*;
    use weresocool_shared::Settings;

    #[test]
    fn test_biquad_filter_process() {
        let mut filter =
            BiquadFilter::new("test".to_string(), [-1.0, 1.0, -1.0], [-1.0, 1.0, -1.0]);
        let output = filter.process(1.0);

        assert_eq!(output, -1.0);
        assert_eq!(filter.input_history, [1.0, 0.0]);
        assert_eq!(filter.output_history, [-1.0, 0.0]);
    }

    #[test]
    fn test_biquad_filter_update_history() {
        Settings::init_test();
        let mut filter = BiquadFilter::new("test".to_string(), [0.0, 0.0, 1.0], [0.0, 1.0, 1.0]);
        filter.update_history(1.0, 1.0);

        assert_eq!(filter.input_history, [1.0, 0.0]);
        assert_eq!(filter.output_history, [1.0, 0.0]);
    }

    #[test]
    fn test_biquad_filter_def_to_filter() {
        Settings::init_test();
        let def = BiquadFilterDef {
            hash: "test".to_string(),
            filter_type: BiquadFilterType::Lowpass,
            cutoff_frequency: Rational64::new(3, 2),
            q_factor: Rational64::new(1, 1),
        };
        let filter = def.to_filter();

        assert_eq!(filter.hash, "test".to_string());
    }

    #[test]
    fn test_biquad_filter_ord() {
        let filter_1 = BiquadFilter::new("test".to_string(), [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]);
        let filter_2 = BiquadFilter::new("test".to_string(), [1.0, 0.0, 0.0], [0.0, 0.0, 0.0]);

        assert!(filter_1 < filter_2);
    }

    #[test]
    fn test_biquad_filter_hash() {
        let filter = BiquadFilter::new("test".to_string(), [1.0, 2.0, 3.0], [4.0, 5.0, 6.0]);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        filter.hash(&mut hasher);
        let hash_code = hasher.finish();

        assert!(hash_code != 0);
    }

    #[test]
    fn test_biquad_filter_eq() {
        let filter_1 = BiquadFilter::new("test".to_string(), [1.0, 2.0, 3.0], [4.0, 5.0, 6.0]);
        let filter_2 = BiquadFilter::new("test".to_string(), [1.0, 2.0, 3.0], [4.0, 5.0, 6.0]);

        assert_eq!(filter_1, filter_2);
    }
}

#[cfg(test)]
mod dispatch_tests {
    use crate::*;
    use num_rational::Rational64;
    use weresocool_shared::Settings;

    fn def(filter_type: BiquadFilterType, cutoff: i64) -> BiquadFilterDef {
        BiquadFilterDef {
            hash: "test".to_string(),
            filter_type,
            cutoff_frequency: Rational64::new(cutoff, 1),
            q_factor: Rational64::new(707, 1000),
        }
    }

    /// RMS of a sine at `hz` after the filter, relative to its input.
    fn response(filter_type: BiquadFilterType, cutoff: i64, hz: f64) -> f64 {
        Settings::init_test();
        let sr = Settings::global().sample_rate;
        let n = sr as usize;
        let mut f = def(filter_type, cutoff).to_filter();
        let out: Vec<f64> = (0..n)
            .map(|i| f.process((std::f64::consts::TAU * hz * i as f64 / sr).sin()))
            .collect();
        // second half only: the filter's state has settled by then
        let tail = &out[n / 2..];
        (tail.iter().map(|x| x * x).sum::<f64>() / tail.len() as f64).sqrt()
    }

    /// `Bandpass` used to dispatch to `highpass_filter`, so it passed everything
    /// above the cutoff instead of a band around it. The giveaway is the octave
    /// ABOVE centre: a bandpass rejects it, a highpass passes it untouched.
    #[test]
    fn bandpass_is_a_band_and_not_a_highpass() {
        let below = response(BiquadFilterType::Bandpass, 1000, 125.0);
        let centre = response(BiquadFilterType::Bandpass, 1000, 1000.0);
        let above = response(BiquadFilterType::Bandpass, 1000, 8000.0);

        assert!(centre > 0.6, "centre passes: {centre}");
        assert!(below < 0.2, "an octave-and-more below is rejected: {below}");
        assert!(
            above < 0.2,
            "and so is above — this is the assertion the old dispatch failed: {above}"
        );
    }

    #[test]
    fn lowpass_and_highpass_still_point_at_themselves() {
        assert!(response(BiquadFilterType::Lowpass, 1000, 125.0) > 0.6);
        assert!(response(BiquadFilterType::Lowpass, 1000, 8000.0) < 0.2);
        assert!(response(BiquadFilterType::Highpass, 1000, 125.0) < 0.2);
        assert!(response(BiquadFilterType::Highpass, 1000, 8000.0) > 0.6);
    }
}
