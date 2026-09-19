#[cfg(test)]
pub mod tests {
    extern crate num_rational;
    use crate::{NameSet, NormalForm, Normalize, Op::*, OscType, PointOp, Term::*, Defs};
    use num_rational::{Ratio, Rational64};

    fn make_parse_table() -> Defs {
        Default::default()
    }

    fn mock_names() -> (NameSet, NameSet) {
        let mut names_bar = NameSet::new();
        names_bar.insert("bar".to_string());
        let mut names_foo_bar = NameSet::new();
        names_foo_bar.insert("foo".to_string());
        names_foo_bar.insert("bar".to_string());

        (names_bar, names_foo_bar)
    }

    fn mock() -> NormalForm {
        let mut a = NormalForm::init();
        let mut b = NormalForm::init();
        let mut pt = make_parse_table();

        let foo_tag = Op(Compose {
            operations: vec![
                Op(TransposeM {
                    m: crate::effects::ModParam::constant(Rational64::new(5, 4)),
                }),
                Op(Tag("foo".to_string())),
            ],
        });

        let bar_tag = Op(Compose {
            operations: vec![
                Op(Tag("bar".to_string())),
                Op(Sequence {
                    operations: vec![
                        Op(TransposeM {
                            m: crate::effects::ModParam::constant(Rational64::new(3, 2)),
                                }),
                        Op(Id("foo".to_string())),
                        Op(Length {
                            m: Rational64::new(2, 1).into(),
                                }),
                    ],
                }),
            ],
        });

        pt.ops.insert("global", "foo", foo_tag);
        pt.ops.insert("global", "bar", bar_tag.clone());

        bar_tag.apply_to_normal_form(&mut a, &mut pt).unwrap();

        Sequence {
            operations: vec![
                Op(AsIs),
                Op(TransposeA {
                    a: crate::effects::ModParam::constant(Rational64::new(2, 1)),
                }),
                Op(Length {
                    m: Rational64::new(2, 1).into(),
                }),
            ],
        }
        .apply_to_normal_form(&mut b, &mut pt)
        .unwrap();

        a * b
    }

    #[test]
    fn normal_form_partition_named() {
        let nf = mock();
        let (named, _rest) = nf.partition("foo".to_string());
        let (_names_bar, names_foo_bar) = mock_names();

        let expected = NormalForm {
            operations: vec![vec![
                PointOp {
                    fm: Ratio::new(5, 4),
                    names: names_foo_bar.clone(),
                    ..PointOp::init()
                },
                PointOp {
                    fm: Ratio::new(5, 4),
                    fa: Ratio::new(2, 1),
                    names: names_foo_bar.clone(),
                    ..PointOp::init()
                },
                PointOp {
                    fm: Ratio::new(5, 4),
                    l: Ratio::new(2, 1),
                    names: names_foo_bar,
                    ..PointOp::init()
                },
            ]],
            start_at: None,
            length_ratio: Ratio::new(8, 1),
        };

        assert_eq!(named, expected)
    }

    #[test]
    fn normal_form_partition_rest() {
        let nf = mock();
        let (_named, rest) = nf.partition("foo".to_string());
        let (names_bar, names_foo_bar) = mock_names();

        let expected = NormalForm {
            operations: vec![
                vec![
                    PointOp {
                        fm: Ratio::new(3, 2),
                        names: names_bar.clone(),
                        ..PointOp::init()
                    },
                    PointOp {
                        fm: Ratio::new(3, 2),
                        fa: Ratio::new(2, 1),
                        names: names_bar.clone(),
                        ..PointOp::init()
                    },
                    PointOp {
                        fm: Ratio::new(3, 2),
                        l: Ratio::new(2, 1),
                        names: names_bar.clone(),
                        ..PointOp::init()
                    },
                ],
                vec![
                    PointOp {
                        fm: Ratio::new(0, 1),
                        g: Ratio::new(0, 1),
                        names: names_foo_bar.clone(),
                        ..PointOp::init()
                    },
                    PointOp {
                        fm: Ratio::new(0, 1),
                        g: Ratio::new(0, 1),
                        names: names_foo_bar.clone(),
                        ..PointOp::init()
                    },
                    PointOp {
                        fm: Ratio::new(0, 1),
                        g: Ratio::new(0, 1),
                        l: Ratio::new(2, 1),
                        names: names_foo_bar,
                        ..PointOp::init()
                    },
                ],
                vec![
                    PointOp {
                        l: Ratio::new(2, 1),
                        names: names_bar.clone(),
                        ..PointOp::init()
                    },
                    PointOp {
                        fa: Ratio::new(2, 1),
                        l: Ratio::new(2, 1),
                        names: names_bar.clone(),
                        ..PointOp::init()
                    },
                    PointOp {
                        l: Ratio::new(4, 1),
                        names: names_bar,
                        ..PointOp::init()
                    },
                ],
            ],
            start_at: None,
            length_ratio: Ratio::new(8, 1),
        };

        assert_eq!(rest, expected)
    }
    #[test]
    fn point_op_mod_by_mul() {
        let mut names_a = NameSet::new();
        names_a.insert("foo".to_string());
        let mut a = PointOp {
            fm: Ratio::new(3, 2),
            pm: Ratio::new(1, 1),
            pa: Ratio::new(2, 1),
            g: Ratio::new(1, 2),
            l: Ratio::new(5, 2),
            names: names_a,
            ..PointOp::init()
        };

        let mut names_b = NameSet::new();
        names_b.insert("bar".to_string());
        let b = PointOp {
            fm: Ratio::new(2, 1),
            fa: Ratio::new(2, 1),
            pm: Ratio::new(1, 2),
            pa: Ratio::new(1, 2),
            g: Ratio::new(1, 2),
            l: Ratio::new(2, 1),
            osc_type: OscType::Noise,
            names: names_b,
            ..PointOp::init()
        };

        a.mod_by(b, a.l);

        let mut names_expected = NameSet::new();
        names_expected.insert("foo".to_string());
        names_expected.insert("bar".to_string());
        let expected = PointOp {
            fm: Ratio::new(3, 1),
            fa: Ratio::new(2, 1),
            pm: Ratio::new(1, 2),
            pa: Ratio::new(5, 2),
            g: Ratio::new(1, 4),
            l: Ratio::new(5, 2),
            osc_type: OscType::Noise,
            names: names_expected,
            ..PointOp::init()
        };

        assert_eq!(a, expected)
    }

    #[test]
    fn point_op_phase_composition() {
        // Phase carries through the op algebra with "outer wins if set, else
        // carry": exactly the rule used for `reverb`/`osc_type`. This keeps
        // analyzer-seeded phase intact under composition with phase-less ops.
        let with_phase = PointOp {
            phase: Some(Ratio::new(1, 4)),
            ..PointOp::init()
        };
        let no_phase = PointOp::init();
        assert_eq!(no_phase.phase, None);

        // outer (rhs) carries the inner (lhs) phase when the outer is None
        assert_eq!((&with_phase * &no_phase).phase, Some(Ratio::new(1, 4)));
        // outer wins when it sets a phase
        let other_phase = PointOp {
            phase: Some(Ratio::new(1, 2)),
            ..PointOp::init()
        };
        assert_eq!((&with_phase * &other_phase).phase, Some(Ratio::new(1, 2)));
        // two phase-less ops stay phase-less (legacy behavior unchanged)
        assert_eq!((&no_phase * &no_phase).phase, None);

        // mod_by and MulAssign follow the same rule
        let mut m = no_phase.clone();
        m.mod_by(with_phase.clone(), m.l);
        assert_eq!(m.phase, Some(Ratio::new(1, 4)));
        let mut ma = with_phase.clone();
        ma *= no_phase.clone();
        assert_eq!(ma.phase, Some(Ratio::new(1, 4)));
    }

    #[test]
    fn normal_form_mul() {
        let (names_bar, names_foo_bar) = mock_names();

        let expected = NormalForm {
            operations: vec![
                vec![
                    PointOp {
                        fm: Ratio::new(3, 2),
                        names: names_bar.clone(),
                        ..PointOp::init()
                    },
                    PointOp {
                        fm: Ratio::new(3, 2),
                        fa: Ratio::new(2, 1),
                        names: names_bar.clone(),
                        ..PointOp::init()
                    },
                    PointOp {
                        fm: Ratio::new(3, 2),
                        l: Ratio::new(2, 1),
                        names: names_bar.clone(),
                        ..PointOp::init()
                    },
                ],
                vec![
                    PointOp {
                        fm: Ratio::new(5, 4),
                        names: names_foo_bar.clone(),
                        ..PointOp::init()
                    },
                    PointOp {
                        fm: Ratio::new(5, 4),
                        fa: Ratio::new(2, 1),
                        names: names_foo_bar.clone(),
                        ..PointOp::init()
                    },
                    PointOp {
                        fm: Ratio::new(5, 4),
                        l: Ratio::new(2, 1),
                        names: names_foo_bar,
                        ..PointOp::init()
                    },
                ],
                vec![
                    PointOp {
                        l: Ratio::new(2, 1),
                        names: names_bar.clone(),
                        ..PointOp::init()
                    },
                    PointOp {
                        fa: Ratio::new(2, 1),
                        l: Ratio::new(2, 1),
                        names: names_bar.clone(),
                        ..PointOp::init()
                    },
                    PointOp {
                        fm: Ratio::new(1, 1),
                        l: Ratio::new(4, 1),
                        names: names_bar,
                        ..PointOp::init()
                    },
                ],
            ],
            start_at: None,
            length_ratio: Ratio::new(8, 1),
        };

        assert_eq!(mock(), expected)
    }

    #[test]
    fn normalize_asis() {
        let mut input = NormalForm::init();
        let mut pt = make_parse_table();
        AsIs.apply_to_normal_form(&mut input, &mut pt).unwrap();
        let expected = NormalForm {
            operations: vec![vec![PointOp::init()]],
            start_at: None,
            length_ratio: Ratio::new(1, 1),
        };

        assert_eq!(input, expected);
    }
    #[test]
    fn normalize_sine_and_noise() {
        let mut input = NormalForm::init();
        let mut pt = make_parse_table();
        Noise.apply_to_normal_form(&mut input, &mut pt).unwrap();

        let expected = NormalForm {
            start_at: None,
            length_ratio: Ratio::new(1, 1),
            operations: vec![vec![PointOp {
                osc_type: OscType::Noise,
                ..PointOp::init()
            }]],
        };

        assert_eq!(input, expected);

        Sine { pow: None }
            .apply_to_normal_form(&mut input, &mut pt)
            .unwrap();

        let expected = NormalForm {
            start_at: None,
            length_ratio: Ratio::new(1, 1),
            operations: vec![vec![PointOp {
                osc_type: OscType::Sine { pow: None },
                ..PointOp::init()
            }]],
        };

        assert_eq!(input, expected);
    }

    #[test]
    fn normalize_tm() {
        let mut input = NormalForm::init();
        let mut pt = make_parse_table();
        TransposeM {
            m: crate::effects::ModParam::constant(Ratio::new(2, 1)),
        }
        .apply_to_normal_form(&mut input, &mut pt)
        .unwrap();

        let expected = NormalForm {
            start_at: None,
            length_ratio: Ratio::new(1, 1),
            operations: vec![vec![PointOp {
                fm: Ratio::new(2, 1),
                ..PointOp::init()
            }]],
        };

        assert_eq!(input, expected);
    }

    #[test]
    fn normalize_portamento() {
        let mut input = NormalForm::init();
        let mut pt = make_parse_table();
        Portamento {
            m: Ratio::new(2, 1),
        }
        .apply_to_normal_form(&mut input, &mut pt)
        .unwrap();

        let expected = NormalForm {
            start_at: None,
            length_ratio: Ratio::new(1, 1),
            operations: vec![vec![PointOp {
                portamento: Ratio::new(2, 1),
                ..PointOp::init()
            }]],
        };

        assert_eq!(input, expected);
    }

    #[test]
    fn normalize_ta() {
        let mut input = NormalForm::init();
        let mut pt = make_parse_table();
        TransposeA {
            a: crate::effects::ModParam::constant(Ratio::new(2, 1)),
        }
        .apply_to_normal_form(&mut input, &mut pt)
        .unwrap();

        let expected = NormalForm {
            start_at: None,
            length_ratio: Ratio::new(1, 1),
            operations: vec![vec![PointOp {
                fa: Ratio::new(2, 1),
                ..PointOp::init()
            }]],
        };

        assert_eq!(input, expected);
    }

    #[test]
    fn normalize_pan_m() {
        let mut input = NormalForm::init();
        let mut pt = make_parse_table();
        PanM {
            m: Ratio::new(2, 1).into(),
        }
        .apply_to_normal_form(&mut input, &mut pt)
        .unwrap();

        let expected = NormalForm {
            start_at: None,
            length_ratio: Ratio::new(1, 1),
            operations: vec![vec![PointOp {
                pm: Ratio::new(2, 1),
                ..PointOp::init()
            }]],
        };

        assert_eq!(input, expected);
    }
    #[test]
    fn normalize_pan_a() {
        let mut input = NormalForm::init();
        let mut pt = make_parse_table();
        PanA {
            a: crate::effects::ModParam::constant(Ratio::new(2, 1)),
        }
        .apply_to_normal_form(&mut input, &mut pt)
        .unwrap();

        let expected = NormalForm {
            start_at: None,
            length_ratio: Ratio::new(1, 1),
            operations: vec![vec![PointOp {
                pa: Ratio::new(2, 1),
                ..PointOp::init()
            }]],
        };

        assert_eq!(input, expected);
    }
    #[test]
    fn normalize_gain() {
        let mut input = NormalForm::init();
        let mut pt = make_parse_table();
        Gain {
            m: crate::effects::ModParam::constant(Ratio::new(2, 1)),
        }
        .apply_to_normal_form(&mut input, &mut pt)
        .unwrap();

        let expected = NormalForm {
            start_at: None,
            length_ratio: Ratio::new(1, 1),
            operations: vec![vec![PointOp {
                g: Ratio::new(2, 1),
                ..PointOp::init()
            }]],
        };

        assert_eq!(input, expected);
    }
    #[test]
    fn normalize_silence() {
        let mut input = NormalForm::init();
        let mut pt = make_parse_table();
        Silence {
            m: Ratio::new(2, 1).into(),
        }
        .apply_to_normal_form(&mut input, &mut pt)
        .unwrap();

        let expected = NormalForm {
            start_at: None,
            length_ratio: Ratio::new(2, 1),
            operations: vec![vec![PointOp {
                fm: Ratio::new(0, 1),
                g: Ratio::new(0, 1),
                l: Ratio::new(2, 1),
                ..PointOp::init()
            }]],
        };

        assert_eq!(input, expected);
    }

    #[test]
    fn normalize_length() {
        let mut input = NormalForm::init();
        let mut pt = make_parse_table();
        Length {
            m: Ratio::new(2, 1).into(),
        }
        .apply_to_normal_form(&mut input, &mut pt)
        .unwrap();

        let expected = NormalForm {
            start_at: None,
            length_ratio: Ratio::new(2, 1),
            operations: vec![vec![PointOp {
                l: Ratio::new(2, 1),
                ..PointOp::init()
            }]],
        };

        assert_eq!(input, expected);
    }

    #[test]
    fn normalize_compose() {
        let mut input = NormalForm::init();
        let mut pt = make_parse_table();

        Compose {
            operations: vec![
                Op(TransposeM {
                    m: crate::effects::ModParam::constant(Ratio::new(2, 1)),
                }),
                Op(Length {
                    m: Ratio::new(2, 1).into(),
                }),
            ],
        }
        .apply_to_normal_form(&mut input, &mut pt)
        .unwrap();

        let expected = NormalForm {
            start_at: None,
            length_ratio: Ratio::new(2, 1),
            operations: vec![vec![PointOp {
                fm: Ratio::new(2, 1),
                l: Ratio::new(2, 1),
                ..PointOp::init()
            }]],
        };

        assert_eq!(input, expected);
    }

    #[test]
    fn normalize_sequence() {
        let mut input = NormalForm::init();
        let mut pt = make_parse_table();

        Sequence {
            operations: vec![
                Op(TransposeM {
                    m: crate::effects::ModParam::constant(Ratio::new(2, 1)),
                }),
                Op(Length {
                    m: Ratio::new(2, 1).into(),
                }),
            ],
        }
        .apply_to_normal_form(&mut input, &mut pt)
        .unwrap();

        let expected = NormalForm {
            start_at: None,
            length_ratio: Ratio::new(3, 1),
            operations: vec![vec![
                PointOp {
                    fm: Ratio::new(2, 1),
                    ..PointOp::init()
                },
                PointOp {
                    fm: Ratio::new(1, 1),
                    l: Ratio::new(2, 1),
                    ..PointOp::init()
                },
            ]],
        };

        assert_eq!(input, expected);
    }

    #[test]
    fn normalize_overlay() {
        let mut input = NormalForm::init();
        let mut pt = make_parse_table();

        Overlay {
            operations: vec![
                Op(TransposeM {
                    m: crate::effects::ModParam::constant(Ratio::new(2, 1)),
                }),
                Op(Length {
                    m: Ratio::new(2, 1).into(),
                }),
            ],
        }
        .apply_to_normal_form(&mut input, &mut pt)
        .unwrap();

        let expected = NormalForm {
            start_at: None,
            length_ratio: Ratio::new(2, 1),
            operations: vec![
                vec![
                    PointOp {
                        fm: Ratio::new(2, 1),
                        ..PointOp::init()
                    },
                    PointOp {
                        fm: Ratio::new(0, 1),
                        g: Ratio::new(0, 1),
                        ..PointOp::init()
                    },
                ],
                vec![PointOp {
                    fm: Ratio::new(1, 1),
                    l: Ratio::new(2, 1),
                    ..PointOp::init()
                }],
            ],
        };

        assert_eq!(input, expected);
    }

    #[test]
    fn normalize_with_lr_of() {
        let mut pt = make_parse_table();
        let mut input = NormalForm::init();

        TransposeM {
            m: crate::effects::ModParam::constant(Ratio::new(3, 2)),
        }
        .apply_to_normal_form(&mut input, &mut pt)
        .unwrap();

        WithLengthRatioOf {
            with_length_of: Box::new(Op(Sequence {
                operations: vec![
                    Op(Length {
                        m: Ratio::new(2, 1).into(),
                        }),
                    Op(Length {
                        m: Ratio::new(4, 1).into(),
                        }),
                    Op(Length {
                        m: Ratio::new(3, 1).into(),
                        }),
                ],
                })),
            main: Some(Box::new(Op(TransposeM {
                m: crate::effects::ModParam::constant(Ratio::new(2, 1)),
                }))),
        }
        .apply_to_normal_form(&mut input, &mut pt)
        .unwrap();

        let expected = NormalForm {
            start_at: None,
            length_ratio: Ratio::new(9, 1),
            operations: vec![vec![PointOp {
                fm: Ratio::new(3, 2),
                l: Ratio::new(9, 1),
                ..PointOp::init()
            }]],
        };

        assert_eq!(input, expected);
    }

    #[test]
    fn normalize_invert() {
        let mut input = NormalForm::init();
        let mut pt = make_parse_table();

        Compose {
            operations: vec![
                Op(Sequence {
                    operations: vec![
                        Op(TransposeM {
                            m: crate::effects::ModParam::constant(Ratio::new(1, 1)),
                                }),
                        Op(TransposeM {
                            m: crate::effects::ModParam::constant(Ratio::new(9, 8)),
                                }),
                        Op(TransposeM {
                            m: crate::effects::ModParam::constant(Ratio::new(5, 4)),
                                }),
                    ],
                }),
                Op(FInvert),
            ],
        }
        .apply_to_normal_form(&mut input, &mut pt)
        .unwrap();

        let expected = NormalForm {
            start_at: None,
            length_ratio: Ratio::new(3, 1),
            operations: vec![vec![
                PointOp {
                    fm: Ratio::new(1, 1),
                    ..PointOp::init()
                },
                PointOp {
                    fm: Ratio::new(8, 9),
                    ..PointOp::init()
                },
                PointOp {
                    fm: Ratio::new(4, 5),
                    ..PointOp::init()
                },
            ]],
        };

        assert_eq!(input, expected);
    }

    #[test]
    fn normalize_modulate_by() {
        let mut pt = make_parse_table();
        let mut input = NormalForm::init();
        Sequence {
            operations: vec![
                Op(TransposeM {
                    m: crate::effects::ModParam::constant(Ratio::new(1, 1)),
                }),
                Op(TransposeM {
                    m: crate::effects::ModParam::constant(Ratio::new(9, 8)),
                }),
                Op(TransposeM {
                    m: crate::effects::ModParam::constant(Ratio::new(5, 4)),
                }),
            ],
        }
        .apply_to_normal_form(&mut input, &mut pt)
        .unwrap();

        let modulator = ModulateBy {
            operations: vec![
                Op(Gain {
                    m: crate::effects::ModParam::constant(Ratio::new(1, 1)),
                }),
                Op(Gain {
                    m: crate::effects::ModParam::constant(Ratio::new(1, 2)),
                }),
            ],
            output: None,
        };

        modulator.apply_to_normal_form(&mut input, &mut pt).unwrap();

        let expected = NormalForm {
            start_at: None,
            length_ratio: Ratio::new(3, 1),
            operations: vec![vec![
                PointOp {
                    fm: Ratio::new(1, 1),
                    ..PointOp::init()
                },
                PointOp {
                    fm: Ratio::new(9, 8),
                    l: Ratio::new(1, 2),
                    ..PointOp::init()
                },
                PointOp {
                    fm: Ratio::new(9, 8),
                    g: Ratio::new(1, 2),
                    l: Ratio::new(1, 2),
                    ..PointOp::init()
                },
                PointOp {
                    fm: Ratio::new(5, 4),
                    g: Ratio::new(1, 2),
                    ..PointOp::init()
                },
            ]],
        };

        assert_eq!(input, expected);
    }
}
