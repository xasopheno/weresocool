#[cfg(test)]
mod csv2d_tests {
    use num_rational::Rational64;

    use crate::datagen::*;

    #[test]
    fn test_get_data_2d() {
        let result = get_data2d("./src/datagen/2d_test_data.csv".to_string()).unwrap();

        let expected = vec![vec![2.5, 1.0], vec![1.0, 2.0], vec![1.5, 2.0]];

        assert_eq!(result, expected);
    }

    #[test]
    fn test_point_to_point_op() {
        let result = point_to_point_op(
            &vec![1.0, 2.0],
            None,
            &vec![
                Scale {
                    axis: Axis::F,
                    value: Rational64::new(2, 1),
                },
                Scale {
                    axis: Axis::L,
                    value: Rational64::new(1, 2),
                },
            ],
            "2d_test_data.csv",
        )
        .unwrap();
        let expected = Term::Op(Op::Compose {
            operations: vec![
                Term::Op(Op::TransposeA {
                    a: crate::effects::ModParam::constant(Rational64::new(2, 1)),
                }),
                Term::Op(Op::Length {
                    m: Rational64::new(2, 1).into(),
                }),
            ],
        });

        assert_eq!(result, expected);
    }

    #[test]
    fn test_csv_data_to_normal_form() {
        let csv_data = vec![vec![1.0, 1.0], vec![1.0, 1.0], vec![1.0, 1.0]];

        let scales = vec![
            Scale {
                axis: Axis::F,
                value: Rational64::new(2, 1),
            },
            Scale {
                axis: Axis::L,
                value: Rational64::new(1, 2),
            },
        ];

        let result = csv_data_to_normal_form(&csv_data, scales, "2d_test_data.csv").unwrap();
        let expected = Term::Op(Op::Sequence {
            operations: vec![
                Term::Op(Op::Compose {
                    operations: vec![
                        Term::Op(Op::TransposeA {
                            a: crate::effects::ModParam::constant(Rational64::new(2, 1)),
                                }),
                        Term::Op(Op::Length {
                            m: Rational64::new(1, 1).into(),
                                }),
                    ],
                }),
                Term::Op(Op::Compose {
                    operations: vec![
                        Term::Op(Op::TransposeA {
                            a: crate::effects::ModParam::constant(Rational64::new(2, 1)),
                                }),
                        Term::Op(Op::Length {
                            m: Rational64::new(1, 1).into(),
                                }),
                    ],
                }),
                Term::Op(Op::Compose {
                    operations: vec![
                        Term::Op(Op::TransposeA {
                            a: crate::effects::ModParam::constant(Rational64::new(2, 1)),
                                }),
                        Term::Op(Op::Length {
                            m: Rational64::new(1, 1).into(),
                                }),
                    ],
                }),
            ],
        });

        assert_eq!(result, expected);
    }

    #[test]
    fn test_csv1d_to_normalform() {
        let scales = vec![
            Scale {
                axis: Axis::F,
                value: Rational64::new(2, 1),
            },
            Scale {
                axis: Axis::L,
                value: Rational64::new(1, 2),
            },
        ];

        let result = csv2d_to_normalform("./src/datagen/2d_test_data.csv", scales).unwrap();

        let expected = Term::Op(Op::Sequence {
            operations: vec![
                Term::Op(Op::Compose {
                    operations: vec![
                        Term::Op(Op::TransposeA {
                            a: crate::effects::ModParam::constant(Rational64::new(5, 1)),
                                }),
                        Term::Op(Op::Length {
                            m: Rational64::new(1, 1).into(),
                                }),
                    ],
                }),
                Term::Op(Op::Compose {
                    operations: vec![
                        Term::Op(Op::TransposeA {
                            a: crate::effects::ModParam::constant(Rational64::new(2, 1)),
                                }),
                        Term::Op(Op::Length {
                            m: Rational64::new(2, 1).into(),
                                }),
                    ],
                }),
                Term::Op(Op::Compose {
                    operations: vec![
                        Term::Op(Op::TransposeA {
                            a: crate::effects::ModParam::constant(Rational64::new(3, 1)),
                                }),
                        Term::Op(Op::Length {
                            m: Rational64::new(2, 1).into(),
                                }),
                    ],
                }),
            ],
        });
        assert_eq!(result, expected);
    }

    fn a_frequency_and_a_length() -> Vec<Scale> {
        vec![
            Scale { axis: Axis::F, value: Rational64::new(2, 1) },
            Scale { axis: Axis::L, value: Rational64::new(1, 2) },
        ]
    }

    #[test]
    fn a_row_with_too_few_columns_is_an_error_that_names_the_row() {
        let rows = vec![vec![1.0, 1.0], vec![1.0]];
        let error = csv_data_to_normal_form(&rows, a_frequency_and_a_length(), "short.csv").unwrap_err();
        let said = error.to_string();
        assert!(said.contains("short.csv"), "{said}");
        assert!(said.contains("row 2"), "{said}");
        assert!(said.contains("1 columns"), "{said}");
    }

    #[test]
    fn a_data_file_read_with_one_scale_is_an_error() {
        let one_scale = vec![Scale { axis: Axis::F, value: Rational64::new(2, 1) }];
        assert!(point_to_point_op(&[1.0, 2.0], None, &one_scale, "a.csv").is_err());
        assert!(point_to_point_op(&[1.0, 2.0], None, &[], "a.csv").is_err());
    }

    #[test]
    fn a_number_too_large_to_hold_is_zero() {
        assert_eq!(f32_to_rational(-1.0e30), Rational64::new(0, 1));
        assert_eq!(f32_to_rational(f32::NAN), Rational64::new(0, 1));
        assert_eq!(f32_to_rational(1.5), Rational64::new(3, 2));
    }
}
