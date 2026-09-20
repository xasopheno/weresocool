pub mod test {
    use crate::{
        imports::{get_filepath_and_import_name, is_as_import, is_import},
        parser::*,
    };
    use num_rational::Ratio;
    use weresocool_ast::{ExtOp, Op, Op::*, Term::*};

    fn mock_init() -> String {
        "{ f: 200, l: 1.0, g: 1.0, p: 0.0 }
            main = {"
            .to_string()
    }

    fn test_parsed_operation(mut parse_str: String, expected: Op) {
        let mut defs: weresocool_ast::Defs = Default::default();

        parse_str.push_str("}");

        let _result = socool::SoCoolParser::new().parse(&mut defs, &parse_str);

        let main = defs.ops.get("main").unwrap();
        assert_eq!(*main, Op(expected));
    }

    fn test_data() -> Vec<String> {
        let import_str = "   import standard ".to_string();
        let import_as_str = "import  standard as std".to_string();
        let not_import_as_str = "import standardasstd  ".to_string();
        let not_import = " not an  import".to_string();
        vec![import_str, import_as_str, not_import_as_str, not_import]
    }

    #[test]
    fn test_import_strings() {
        let lines = test_data();
        let starts_with_import: Vec<bool> = lines
            .iter()
            .map(|line| is_import(line.to_string()))
            .collect();

        let is_as_import: Vec<bool> = lines
            .iter()
            .map(|line| is_as_import(line.to_string()))
            .collect();

        assert_eq!(starts_with_import, vec![true, true, true, false]);
        assert_eq!(is_as_import, vec![false, true, false, false]);
    }

    #[test]
    fn test_get_filename_and_import_name() {
        let tests = vec![
            "import songs/wip/test.socool  as other_name".to_string(),
            "import ../songs/test.socool  ".to_string(),
            "import test.socool".to_string(),
        ];

        let result: Vec<(String, String)> = tests
            .iter()
            .map(|test| get_filepath_and_import_name(test.to_string()))
            .collect();

        let expected: Vec<(String, String)> = vec![
            ("songs/wip/test.socool", "other_name"),
            ("../songs/test.socool", "test"),
            ("test.socool", "test"),
        ]
        .iter()
        .map(|(a, b)| ((a.to_string(), b.to_string())))
        .collect();

        assert_eq!(result, expected)
    }

    #[test]
    fn init_test() {
        let mut parse_str = mock_init();
        let mut defs: weresocool_ast::Defs = Default::default();
        parse_str.push_str("AsIs }");
        let init = socool::SoCoolParser::new()
            .parse(&mut defs, &parse_str)
            .unwrap();
        assert_eq!(
            init,
            Init {
                f: Ratio::from_integer(200),
                l: Ratio::from_integer(1),
                g: Ratio::from_integer(1),
                p: Ratio::from_integer(0), x: None, y: None, z: None,
                background_color: None,
                // the visual basis is optional and absent here — this header
                // declares only the audio one
                w: None,
                h: None,
                d: None,
                light: None,
                rand_seed: None,
            }
        );
    }

    #[test]
    fn tm_test() {
        let mut parse_str = mock_init();
        parse_str.push_str("Tm 3/2");
        test_parsed_operation(
            parse_str,
            TransposeM { m: weresocool_ast::ModParam::constant(Ratio::new(3, 2)) },
        );
    }

    #[test]
    fn ta_test() {
        let mut parse_str = mock_init();
        parse_str.push_str("Ta 2.0");
        test_parsed_operation(
            parse_str,
            TransposeA { a: weresocool_ast::ModParam::constant(Ratio::new(2, 1)) },
        );
    }

    #[test]
    fn pan_a_test() {
        let mut parse_str = mock_init();
        parse_str.push_str("PanA 2.0");
        test_parsed_operation(
            parse_str,
            PanA { a: weresocool_ast::ModParam::constant(Ratio::new(2, 1)) },
        );
    }

    #[test]
    fn pan_m_test() {
        let mut parse_str = mock_init();
        parse_str.push_str("PanM 3/2");
        test_parsed_operation(
            parse_str,
            PanM { m: Ratio::new(3, 2).into() },
        );
    }

    #[test]
    fn gain_test() {
        let mut parse_str = mock_init();
        parse_str.push_str("Gain 0.25");
        test_parsed_operation(
            parse_str,
            Gain { m: weresocool_ast::ModParam::constant(Ratio::new(1, 4)) },
        );
    }

    #[test]
    fn length_test() {
        let mut parse_str = mock_init();
        parse_str.push_str("Length 0.5");
        test_parsed_operation(
            parse_str,
            Length { m: Ratio::new(1, 2).into() },
        );
    }

    #[test]
    fn reverse_test() {
        let mut parse_str = mock_init();
        parse_str.push_str("Reverse");
        test_parsed_operation(parse_str, Reverse);
    }

    #[test]
    fn asis_test() {
        let mut parse_str = mock_init();
        parse_str.push_str("AsIs");
        test_parsed_operation(parse_str, AsIs);
    }

    #[test]
    fn sequence_test() {
        let mut parse_str = mock_init();
        parse_str.push_str(
            "
                    Sequence [
                        AsIs,
                        Tm 3/2,
                    ]
                ",
        );
        test_parsed_operation(
            parse_str,
            Sequence {
                operations: vec![
                    Op(AsIs),
                    Op(TransposeM { m: weresocool_ast::ModParam::constant(Ratio::new(3, 2)) }),
                ],
            },
        );
    }

    #[test]
    fn overlay_test() {
        let mut parse_str = mock_init();
        parse_str.push_str(
            "
                    Overlay [
                        AsIs,
                        Tm 3/2,
                    ]
                ",
        );
        test_parsed_operation(
            parse_str,
            Overlay {
                operations: vec![
                    Op(AsIs),
                    Op(TransposeM { m: weresocool_ast::ModParam::constant(Ratio::new(3, 2)) }),
                ],
            },
        );
    }

    #[test]
    fn o_test() {
        let mut parse_str = mock_init();
        parse_str.push_str(
            "
                    O[(3/2, 3.0, 1.0, 0.3),
                      (1, 0.0, 0.5, 0.0)]
                ",
        );
        test_parsed_operation(
            parse_str,
            Overlay {
                operations: vec![
                    Op(Compose {
                        operations: vec![
                            Op(TransposeM { m: weresocool_ast::ModParam::constant(Ratio::new(3, 2)) }),
                            Op(TransposeA { a: weresocool_ast::ModParam::constant(Ratio::new(3, 1)) }),
                            Op(Gain { m: weresocool_ast::ModParam::constant(Ratio::new(1, 1)) }),
                            Op(PanA { a: weresocool_ast::ModParam::constant(Ratio::new(3, 10)) }),
                        ],
                    }),
                    Op(Compose {
                        operations: vec![
                            Op(TransposeM { m: weresocool_ast::ModParam::constant(Ratio::new(1, 1)) }),
                            Op(TransposeA { a: weresocool_ast::ModParam::constant(Ratio::new(0, 1)) }),
                            Op(Gain { m: weresocool_ast::ModParam::constant(Ratio::new(1, 2)) }),
                            Op(PanA { a: weresocool_ast::ModParam::constant(Ratio::new(0, 1)) }),
                        ],
                    }),
                ],
            },
        );
    }

    #[test]
    fn let_insert() {
        let mut defs: weresocool_ast::Defs = Default::default();
        socool::SoCoolParser::new()
            .parse(
                &mut defs,
                "
                    { f: 200, l: 1.0, g: 1.0, p: 0.0 }

                    thing = {
                        Tm 3/2
                        | Gain 0.3
                    }
                    ",
            )
            .unwrap();
        let thing = defs.ops.get("thing").unwrap();
        assert_eq!(
            *thing,
            Op(Compose {
                operations: vec![
                    Op(TransposeM { m: weresocool_ast::ModParam::constant(Ratio::new(3, 2)) }),
                    Op(Gain { m: weresocool_ast::ModParam::constant(Ratio::new(3, 10)) })
                ]
            })
        )
    }

    //        #[test]
    //        fn let_get() {
    //            let mut defs: Defs<Term> = Default::default();
    //            socool::SoCoolParser::new()
    //                .parse(
    //                    &mut defs,
    //                    "
    //                        { f: 200, l: 1.0, g: 1.0, p: 0.0 }
    //
    //                        thing = {
    //                            Tm 3/2
    //                            | Gain 0.3
    //                        }
    //
    //                        main = { thing }
    //                        ",
    //                )
    //                .unwrap();
    //        }

    #[test]
    fn fit_length_test() {
        let mut defs: weresocool_ast::Defs = Default::default();

        let _result = socool::SoCoolParser::new().parse(
            &mut defs,
            "
                            { f: 200, l: 1.0, g: 1.0, p: 0.0 }

                            thing = {
                                Sequence [
                                 AsIs,
                                 Tm 3/2
                                 | Length 2.0
                                ]
                            }

                            main = {
                                Sequence [
                                    Tm 5/4,
                                    Tm 3/2
                                ]
                                | Repeat 2
                                | FitLength thing
                            }
                        ",
        );
        let thing = defs.ops.get("main").unwrap();
        assert_eq!(
            *thing,
            Op(Compose {
                operations: vec![Op(Compose {
                    operations: vec![
                        Op(Compose {
                            operations: vec![
                                Op(Repeat {
                                    operations: vec![Op(Sequence {
                                        operations: vec![
                                            Op(TransposeM { m: weresocool_ast::ModParam::constant(Ratio::new(5, 4)) }),
                                            Op(TransposeM { m: weresocool_ast::ModParam::constant(Ratio::new(3, 2)) })
                                        ]
                                    })],
                                    count: 2
                                })
                            ]
                        }),
                        Op(WithLengthRatioOf {
                            with_length_of: Box::new(Op(Id("thing".to_string()))),
                            main: Some(Box::new(Op(Compose {
                                operations: vec![
                                    Op(Repeat {
                                        operations: vec![Op(Sequence {
                                            operations: vec![
                                                Op(TransposeM { m: weresocool_ast::ModParam::constant(Ratio::new(5, 4)) }),
                                                Op(TransposeM { m: weresocool_ast::ModParam::constant(Ratio::new(3, 2)) })
                                            ]
                                        })],
                                        count: 2
                                    })
                                ]
                            })))
                        })
                    ]
                })]
            })
        )
    }

    #[test]
    fn wgsl_test() {
        let mut parse_str = mock_init();
        parse_str.push_str(
            r#"
                WGSL {
                    // Spiral effect with time-based variations
                    var new_x = x;
                    var new_y = y;
                    var new_z = z;

                    // Apply spiral effect
                    let angle = time * 0.1;
                    new_x = x * cos(angle) - y * sin(angle);
                    new_y = x * sin(angle) + y * cos(angle);

                    // Apply modifications
                    x = new_x;
                    y = new_y;
                    z = new_z;
                }
            "#,
        );
        
        // We can only test that it's a WGSL operation, but can't test the exact code_id
        // since it's dynamically generated
        let mut defs: weresocool_ast::Defs = Default::default();
        parse_str.push_str("}");

        // Process WGSL blocks before parsing (skip validation in test)
        let (processed, _source_map) = process_wgsl_blocks(&parse_str, &mut defs, true, true).unwrap();

        let result = socool::SoCoolParser::new().parse(&mut defs, &processed);
        assert!(result.is_ok(), "Parse failed: {:?}", result);

        let main = defs.ops.get("main").expect("main not found in defs");
        
        // Verify that an ID was assigned for the WGSL code
        if let Op(Ext(ExtOp::WGSL(id))) = main {
            assert!(*id > 0, "WGSL id should be greater than 0");
        } else {
            panic!("Expected WGSL operation, got something else")
        }
    }

    // ── Bus effects ──────────────────────────────────────────────────────

    fn r(n: i64, d: i64) -> num_rational::Rational64 {
        num_rational::Rational64::new(n, d)
    }

    fn constant(n: i64, d: i64) -> Option<weresocool_ast::ModParam> {
        Some(weresocool_ast::ModParam::constant(r(n, d)))
    }

    #[test]
    fn delay_bare() {
        let mut s = mock_init();
        s.push_str("Delay");
        test_parsed_operation(s, Delay { params: Default::default() });
    }

    #[test]
    fn delay_with_params() {
        let mut s = mock_init();
        s.push_str("Delay { time: 3/8, feedback: 1/2, cross: 1 }");
        test_parsed_operation(
            s,
            Delay {
                params: weresocool_ast::DelayParams {
                    time: constant(3, 8),
                    feedback: constant(1, 2),
                    cross: constant(1, 1),
                    drive: None,
                    ..Default::default()
                },
            },
        );
    }

    #[test]
    fn reverb_legacy_rational_is_mix() {
        let mut s = mock_init();
        s.push_str("Reverb 1/2");
        test_parsed_operation(
            s,
            Reverb {
                params: weresocool_ast::ReverbParams {
                    mix: constant(1, 2),
                    ..Default::default()
                },
            },
        );
    }

    #[test]
    fn param_with_lfo() {
        let mut s = mock_init();
        s.push_str("Reverb { size: 1/2 ~ Lfo { rate: 1/4, depth: 1/8, shape: Tri, phase: 1/4 } }");
        test_parsed_operation(
            s,
            Reverb {
                params: weresocool_ast::ReverbParams {
                    size: Some(weresocool_ast::ModParam {
                        base: r(1, 2),
                        lfo: Some(weresocool_ast::Lfo {
                            rate: r(1, 4),
                            depth: r(1, 8),
                            shape: weresocool_ast::LfoShape::Triangle,
                            phase: r(1, 4),
                            clock: weresocool_ast::LfoClock::Piece,
                            ctl: Default::default(),
                        }),
                        knobs: vec![],
                        later: vec![],
                    }),
                    ..Default::default()
                },
            },
        );
    }

    fn parse_error_message(body: &str) -> String {
        let mut defs: weresocool_ast::Defs = Default::default();
        let mut s = mock_init();
        s.push_str(body);
        s.push('}');
        match socool::SoCoolParser::new().parse(&mut defs, &s) {
            Ok(_) => panic!("`{}` should not parse", body),
            Err(lalrpop_util::ParseError::User { error }) => error,
            Err(e) => panic!("`{}`: expected a User error, got {:?}", body, e),
        }
    }

    #[test]
    fn unknown_effect_key_is_an_error_naming_the_keys() {
        let msg = parse_error_message("Delay { tiem: 1/4 }");
        assert!(msg.contains("unknown Delay key `tiem`"), "{msg}");
        assert!(msg.contains("time, feedback, mix, damp, cross"), "{msg}");
    }

    #[test]
    fn lfo_requires_rate_and_depth() {
        let msg = parse_error_message("Delay { time: 1/4 ~ Lfo { depth: 1/8 } }");
        assert!(msg.contains("needs `rate`"), "{msg}");
        let msg = parse_error_message("Delay { time: 1/4 ~ Lfo { rate: 1/8 } }");
        assert!(msg.contains("needs `depth`"), "{msg}");
    }

    #[test]
    fn duplicate_key_is_an_error() {
        let msg = parse_error_message("Reverb { mix: 1/4, mix: 1/2 }");
        assert!(msg.contains("given twice"), "{msg}");
    }

    #[test]
    fn filter_with_mode_word() {
        let mut s = mock_init();
        s.push_str("Filter { cutoff: 4 ~ Lfo { rate: 1/4, depth: 3, shape: Sh }, res: 4/5, mode: Bandpass }");
        test_parsed_operation(
            s,
            Filter {
                params: weresocool_ast::FilterParams {
                    cutoff: Some(weresocool_ast::ModParam {
                        base: r(4, 1),
                        lfo: Some(weresocool_ast::Lfo {
                            rate: r(1, 4),
                            depth: r(3, 1),
                            shape: weresocool_ast::LfoShape::SampleHold,
                            phase: r(0, 1),
                            clock: weresocool_ast::LfoClock::Piece,
                            ctl: Default::default(),
                        }),
                        knobs: vec![],
                        later: vec![],
                    }),
                    res: constant(4, 5),
                    drive: None,
                    mode: Some(weresocool_ast::FilterMode::Bandpass),
                    gain: None,
                    shape: None,
                },
            },
        );
    }

    #[test]
    fn drive_and_ring() {
        let mut s = mock_init();
        s.push_str("Drive { gain: 4, shape: Fold }");
        test_parsed_operation(
            s,
            Drive {
                params: weresocool_ast::DriveParams {
                    gain: constant(4, 1),
                    out: None,
                    shape: Some(weresocool_ast::DriveShape::Fold),
                },
            },
        );
        let mut s = mock_init();
        s.push_str("Ring { fm: 7/4, depth: 1/2 }");
        test_parsed_operation(
            s,
            Ring {
                params: weresocool_ast::RingParams {
                    fm: constant(7, 4),
                    depth: constant(1, 2),
                },
            },
        );
    }

    #[test]
    fn a_word_where_a_number_belongs_is_an_error() {
        let msg = parse_error_message("Filter { cutoff: Bandpass }");
        assert!(msg.contains("wants a number"), "{msg}");
        let msg = parse_error_message("Filter { mode: 3 }");
        assert!(msg.contains("is one of Lowpass, Bandpass, Highpass"), "{msg}");
        let msg = parse_error_message("Drive { shape: Lowpass }");
        assert!(msg.contains("not `Lowpass`"), "{msg}");
    }


    #[test]
    fn comb_crush_grain_and_walk() {
        let mut s = mock_init();
        s.push_str("Grain { size: 1/8, density: 8, pitch: -1, spray: 1/2 ~ Lfo { rate: 1/16, depth: 1/4, shape: Walk }, freeze: 1 }");
        test_parsed_operation(
            s,
            Grain {
                params: weresocool_ast::GrainParams {
                    size: constant(1, 8),
                    density: constant(8, 1),
                    pitch: constant(-1, 1),
                    spray: Some(weresocool_ast::ModParam {
                        base: r(1, 2),
                        lfo: Some(weresocool_ast::Lfo { rate: r(1, 16), depth: r(1, 4), shape: weresocool_ast::LfoShape::Walk, phase: r(0, 1), clock: weresocool_ast::LfoClock::Piece, ctl: Default::default() }),
                        knobs: vec![],
                        later: vec![],
                    }),
                    freeze: constant(1, 1),
                    mix: None,
                },
            },
        );
        let mut s = mock_init();
        s.push_str("Comb { fm: 3/2, feedback: 19/20 }");
        test_parsed_operation(s, Comb { params: weresocool_ast::CombParams { fm: constant(3, 2), feedback: constant(19, 20), damp: None, mix: None, drive: None, shape: None } });
        let mut s = mock_init();
        s.push_str("Crush { bits: 6, rate: 8 }");
        test_parsed_operation(s, Crush { params: weresocool_ast::CrushParams { bits: constant(6, 1), rate: constant(8, 1), mix: None } });
    }


    #[test]
    fn limit_params_parse() {
        let mut s = mock_init();
        s.push_str("Limit { gain: 2, ceiling: 49/50, release: 1/16, lookahead: 1/64 }");
        test_parsed_operation(
            s,
            Limit {
                params: weresocool_ast::LimitParams {
                    gain: constant(2, 1),
                    ceiling: constant(49, 50),
                    release: constant(1, 16),
                    lookahead: constant(1, 64),
                },
            },
        );
        let msg = parse_error_message("Limit { cieling: 1/2 }");
        assert!(msg.contains("unknown Limit key `cieling`"), "{msg}");
        assert!(msg.contains("gain, ceiling, release, lookahead"), "{msg}");
    }


    /// A modulated argument is the op with a wobbled value. `Gm Lfo { base: 1, … }`
    /// IS `Gain { m: 1 + lfo }`, and the legacy `Mod { on: Gm, … }` parses to
    /// exactly the same op, so nothing downstream can tell them apart.
    #[test]
    fn a_modulated_argument_is_the_op_with_a_wobbled_value() {
        let expected = Gain {
            m: weresocool_ast::ModParam {
                base: r(1, 1),
                lfo: Some(weresocool_ast::Lfo {
                    rate: r(1, 4),
                    depth: r(1, 8),
                    shape: weresocool_ast::LfoShape::Triangle,
                    phase: r(1, 4),
                    clock: weresocool_ast::LfoClock::Piece,
                    ctl: Default::default(),
                }),
                knobs: vec![],
                later: vec![],
            },
        };
        let mut s = mock_init();
        s.push_str("Gm Lfo { base: 1, rate: 1/4, depth: 1/8, shape: Tri, phase: 1/4 }");
        test_parsed_operation(s, expected.clone());
        let mut s = mock_init();
        s.push_str("Mod { on: Gm, rate: 1/4, depth: 1/8, shape: Tri, phase: 1/4 }");
        test_parsed_operation(s, expected);
    }

    #[test]
    fn the_note_clock_parses_on_an_op_and_on_a_bus_effect() {
        let mut s = mock_init();
        s.push_str("Fa Lfo { rate: 1, depth: 55, clock: Note }");
        test_parsed_operation(
            s,
            TransposeA {
                a: weresocool_ast::ModParam {
                    base: r(0, 1),
                    lfo: Some(weresocool_ast::Lfo {
                        rate: r(1, 1),
                        depth: r(55, 1),
                        shape: weresocool_ast::LfoShape::Sine,
                        phase: r(0, 1),
                        clock: weresocool_ast::LfoClock::Note,
                        ctl: Default::default(),
                    }),
                    knobs: vec![],
                    later: vec![],
                },
            },
        );
        // A bus stage's key takes the note clock too: the bus hands it the note.
        let mut s = mock_init();
        s.push_str("Reverb { size: Lfo { base: 1/2, rate: 1, depth: 1/4, clock: Note } } }");
        assert!(crate::parser::parse_file(crate::parser::language_to_vec_string(&s), None, None, None).is_ok(), "a note-clock Lfo on a bus key parses");
    }

    #[test]
    fn mod_insists_on_a_target_and_a_size() {
        let msg = parse_error_message("Mod { rate: 1/4, depth: 1/8 }");
        assert!(msg.contains("needs `on`"), "{msg}");
        let msg = parse_error_message("Mod { on: Fm, depth: 1/8 }");
        assert!(msg.contains("needs `rate`"), "{msg}");
        let msg = parse_error_message("Mod { on: Fm, rate: 1/4 }");
        assert!(msg.contains("needs `depth`"), "{msg}");
        let msg = parse_error_message("Mod { on: Lowpass, rate: 1, depth: 1 }");
        assert!(msg.contains("is one of Fm, Fa, Gm, Pa"), "{msg}");
    }

}

mod tests {
    use crate::parser::process_wgsl_blocks;
    use weresocool_ast::{Defs, ExtOp, Op, Op::Ext, Term::Op as TermOp};
    
    #[test]
    fn test_wgsl_parsing() {
        // Test WGSL block parsing
        let mut defs = Defs::default();
        let input = r#"
            WGSL {
                @compute @workgroup_size(1) 
                fn main() {
                    let x = 42;
                }
            }
        "#;
        
        // Skip validation - this test is only about extraction
        let (processed, _source_map) = process_wgsl_blocks(input, &mut defs, true, true).unwrap();

        // Verify that the WGSL code was extracted and replaced with a token
        assert!(!processed.contains("WGSL {"));
        assert!(processed.contains("@WGSL@"));

        // Verify that the WGSL code was inserted into the defs.wgsl map
        assert_eq!(defs.wgsl.map.len(), 1);
    }

}
