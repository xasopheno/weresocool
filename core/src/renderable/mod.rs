#[cfg(test)]
mod tests {
    use crate::{
        generation::{sum_all_waveforms, RenderReturn, RenderType},
        interpretable::{InputType::Filename, Interpretable},
    };
    use num_rational::Rational64;
    use pretty_assertions::assert_eq;
    use weresocool_ast::{OscType, PointOp, ASR};
    use weresocool_instrument::{
        renderable::{
            calculate_fgpl, m_a_and_basis_to_f64, nf_to_vec_renderable,
            render_voice::renderables_to_render_voices, RenderOp,
        },
        Basis, StereoWaveform,
    };
    use weresocool_shared::{helpers::cmp_f64, Settings};

    #[test]
    fn test_calculate_fgpl() {
        Settings::init_test();

        let basis = Basis {
            frame: Default::default(),
            f: Rational64::new(100, 1),
            g: Rational64::new(1, 1),
            p: Rational64::new(0, 1),
            l: Rational64::new(1, 1),
            x: Rational64::new(0, 1),
            y: Rational64::new(0, 1),
            z: Rational64::new(1, 1),
            a: Rational64::new(1, 1),
            d: Rational64::new(1, 1),
        };

        let mut point_op = PointOp::init();

        //Simple case
        point_op.fm = Rational64::new(1, 1);
        point_op.g = Rational64::new(1, 1);
        let result = calculate_fgpl(&basis, &point_op);
        let expected = (100.0, (0.5, 0.5), 0.0, 1.0);
        assert_eq!(result, expected);

        //Should be zero if frequency is zero
        point_op.fm = Rational64::new(0, 1);
        point_op.g = Rational64::new(1, 1);
        let result = calculate_fgpl(&basis, &point_op);
        let expected = (0.0, (0.0, 0.0), 0.0, 1.0);
        assert_eq!(result, expected);

        //Should be zero if gain is zero
        point_op.fm = Rational64::new(1, 1);
        point_op.g = Rational64::new(0, 1);
        let result = calculate_fgpl(&basis, &point_op);
        let expected = (0.0, (0.0, 0.0), 0.0, 1.0);
        assert_eq!(result, expected);

        //Should be zero if freq less than 20
        point_op.fm = Rational64::new(1, 6);
        point_op.g = Rational64::new(1, 1);
        let result = calculate_fgpl(&basis, &point_op);
        let expected = (0.0, (0.0, 0.0), 0.0, 1.0);
        assert_eq!(result, expected);
    }

    #[test]
    fn test_m_a_and_basis_to_f64() {
        let result = m_a_and_basis_to_f64(
            Rational64::new(2, 1),
            Rational64::new(300, 1),
            Rational64::new(4, 1),
        );
        let expected = 604.0;
        assert!(cmp_f64(result, expected));
    }

    #[test]
    fn test_nf_to_vec_renderable() {
        Settings::init_test();
        let (nf, basis, mut table) =
            match Filename("../src/testing/snapshot_tests/render_op.socool")
                .make(RenderType::NfBasisAndTable, None)
                .unwrap()
            {
                RenderReturn::NfBasisAndTable(nf, basis, table) => (nf, basis, table),
                _ => {
                    panic!("missing src/testing/snapshot_tests/render_op.socool");
                }
            };
        let result = nf_to_vec_renderable(&nf, &mut table, &basis).unwrap();
        let expected: Vec<Vec<RenderOp>> = vec![vec![
            RenderOp {
                f: 220.0,
                p: 0.0,
                g: (0.5, 0.5),
                l: 1.0,
                t: 0.0,
                reverb: None,
                attack: 44_100.0,
                decay: 44_100.0,
                asr: ASR::Long,
                samples: 44_100,
                total_samples: 44_100,
                index: 0,
                voice: 0,
                event: 0,
                portamento: 1024,
                osc_type: OscType::None,
                next_l_silent: false,
                beside: (0, 44100),
                next_r_silent: false,
                names: vec![],
                filters: vec![],
                bodies: vec![],
                groups: vec!["thing1".to_string()],
                lag: Default::default(),
                backwards: false,
                next_out: false,
                gain_scalar: 1.0,
                distortions: vec![],
                effects: vec![],
                modulations: vec![],
                placement: None,
                binaural: false,
                ext: Default::default(),
                initial_phase: None,
                note_clock_offset: 0,
                room_send: None,
                unit_g: (0.5, 0.5),
            },
            RenderOp {
                f: 330.0,
                p: 0.0,
                l: 1.0,
                g: (0.5, 0.5),
                t: 1.0,
                reverb: None,
                attack: 44_100.0,
                decay: 44_100.0,
                asr: ASR::Long,
                samples: 44_100,
                total_samples: 44_100,
                index: 0,
                voice: 0,
                event: 1,
                portamento: 1024,
                osc_type: OscType::None,
                // the following op is the zero-gain terminator
                next_l_silent: true,
                beside: (44100, 0),
                next_r_silent: true,
                names: vec![],
                filters: vec![],
                bodies: vec![],
                groups: vec!["thing1".to_string()],
                lag: Default::default(),
                backwards: false,
                next_out: false,
                gain_scalar: 1.0,
                distortions: vec![],
                effects: vec![],
                modulations: vec![],
                placement: None,
                binaural: false,
                ext: Default::default(),
                initial_phase: None,
                note_clock_offset: 0,
                room_send: None,
                unit_g: (0.5, 0.5),
            },
            // The end pad: the last note's release. It starts where the piece
            // left off, and continues that note's clock.
            RenderOp {
                f: 0.0,
                p: 0.0,
                l: 1.0,
                g: (0.0, 0.0),
                t: 2.0,
                reverb: None,
                attack: 44_100.0,
                decay: 44_100.0,
                asr: ASR::Long,
                samples: 44_100,
                index: 0,
                total_samples: 44_100,
                voice: 0,
                event: 0,
                portamento: 1024,
                osc_type: OscType::None,
                next_l_silent: true,
                beside: (0, 0),
                next_r_silent: true,
                names: vec![],
                filters: vec![],
                bodies: vec![],
                groups: Default::default(),
                lag: Default::default(),
                backwards: false,
                next_out: false,
                gain_scalar: 0.0,
                distortions: vec![],
                effects: vec![],
                modulations: vec![],
                placement: None,
                binaural: false,
                ext: Default::default(),
                initial_phase: None,
                note_clock_offset: 44_100,
                room_send: None,
                unit_g: (0.5, 0.5),
            },
        ]];
        assert_eq!(result, expected);
    }

    #[test]
    fn test_get_batch() {
        let filename =
            "../src/testing/snapshot_tests/render_op_get_batch_simple.socool".to_string();
        let (nf, basis, mut table) = match Filename(&filename)
            .make(RenderType::NfBasisAndTable, None)
            .unwrap()
        {
            RenderReturn::NfBasisAndTable(nf, basis, table) => (nf, basis, table),
            _ => {
                panic!();
            }
        };
        let renderables = nf_to_vec_renderable(&nf, &mut table, &basis).unwrap();
        let voices = renderables_to_render_voices(renderables);
        let mut voice = voices[0].clone();
        let batch = voice.get_batch(44_000, None, false).unwrap();
        assert_eq!(batch.len(), 1);
        //Use the rest of the first op and start the second op;
        let batch = voice.get_batch(200, None, false).unwrap();
        assert_eq!(batch.len(), 2);

        assert_eq!(batch[0].samples, 100);
        assert_eq!(batch[0].index, 44_000);
        assert!(cmp_f64(batch[0].f, 220.0));

        assert_eq!(batch[1].samples, 100);
        assert_eq!(batch[1].index, 0);
        assert!(cmp_f64(batch[1].f, 247.5));

        //let _ = voice.get_batch(44_000, None);
        //let batch = voice.get_batch(200, None);

        //Expect the voice to wrap around when it runs out of ops
        //assert_eq!(batch[0].samples, 200);
        //assert_eq!(batch[0].index, 0);
        //assert_eq!(batch[0].f, 220.0);
    }

    #[test]
    fn test_small_and_large_render_batch_same_result() {
        let filename =
            "../src/testing/snapshot_tests/render_op_get_batch_simple.socool".to_string();
        let (nf, basis, mut table) = match Filename(&filename)
            .make(RenderType::NfBasisAndTable, None)
            .unwrap()
        {
            RenderReturn::NfBasisAndTable(nf, basis, table) => (nf, basis, table),
            _ => {
                panic!();
            }
        };

        let renderables = nf_to_vec_renderable(&nf, &mut table, &basis).unwrap();
        let mut voices1 = renderables_to_render_voices(renderables);
        let mut voices2 = voices1.clone();

        let mut short_r = vec![];
        let mut short_l = vec![];

        for _ in 0..20 {
            let r: Vec<StereoWaveform> = voices1
                .iter_mut()
                .flat_map(|voice| voice.render_batch(1024, None))
                .collect();

            let r = sum_all_waveforms(r);
            short_r.push(r.r_buffer);
            short_l.push(r.l_buffer);
        }

        let r_buffer: Vec<f64> = short_r.iter().flatten().cloned().collect();
        let l_buffer: Vec<f64> = short_l.iter().flatten().cloned().collect();
        let short = StereoWaveform { l_buffer, r_buffer };

        let long: Vec<StereoWaveform> = voices2
            .iter_mut()
            .flat_map(|voice| voice.render_batch(20480, None))
            .collect();
        let long = sum_all_waveforms(long);
        for (a, b) in short.l_buffer.iter().zip(&long.l_buffer) {
            dbg!(a - b);
            assert!(a - b < 0.00001);
        }
    }
}
