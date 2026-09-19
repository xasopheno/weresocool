#[cfg(test)]
mod generated_tests {
    use crate::{
        generation::{RenderReturn, RenderType},
        interpretable::{InputType::Filename, Interpretable},
    };
    use weresocool_ast::Term;
    use weresocool_error::Error;

    /// Function for testing a transformation .socool files are equivilant.
    /// ```
    /// # use weresocool::testing::expect::{expect};
    /// fn test_expect_eq() {
    ///     expect("mocks/input.socool");
    /// }
    /// ```
    fn expect_eq_internal(input: &str) -> Result<(), Error> {
        let input_render_return = Filename(input).make(RenderType::NfBasisAndTable, None)?;

        let (nf, _basis, defs) = match input_render_return {
            RenderReturn::NfBasisAndTable(nf, basis, defs) => (nf, basis, defs),
            _ => panic!(),
        };

        let expect_term = defs.ops
            .get("expect")
            .unwrap_or_else(|| panic!("\n\n  No expect in: \n  {}\n\n", input));

        let expected = match expect_term {
            Term::Nf(nf) => nf,
            _ => unimplemented!(),
        };

        println!("\n\n\t{}\n\n", input);
        assert_eq!(nf, expected.clone());
        Ok(())
    }

    pub fn expect(input: &str) {
        let result = expect_eq_internal(input);
        match result {
            Ok(_) => {}
            _ => panic!(),
        }
    }

    #[test]
    fn test_expect() {
        expect("src/testing/expect_tests/mod_mocks/simple.socool");
    }

    #[test]
    #[should_panic]
    fn test_expect_fail() {
        expect("src/testing/expect_tests/mod_mocks/simple_fail.socool");
    }

    /// Run `expect` over every `.socool` in `dir`, collecting failures so one bad
    /// mock does not hide the others. Replaces the old `test_resources` proc-macro
    /// (which pinned syn 0.15 / proc-macro2 0.4 into the build).
    fn run_mock_dir(dir: &str) {
        let mut paths: Vec<String> = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("cannot read {dir}: {e}"))
            .map(|entry| entry.unwrap().path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "socool"))
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        paths.sort();
        assert!(!paths.is_empty(), "no .socool mocks in {dir}");

        let mut failures = Vec::new();
        for path in &paths {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                expect_eq_internal(path)
            }));
            if !matches!(outcome, Ok(Ok(()))) {
                failures.push(path.clone());
            }
        }
        assert!(
            failures.is_empty(),
            "{} expect failure(s) in {dir}:\n  {}",
            failures.len(),
            failures.join("\n  ")
        );
    }

    // mocks/fit_gain is intentionally not run (was commented out before too).

    #[test]
    fn filter_generated() {
        run_mock_dir("mocks/filter");
    }

    #[test]
    fn effects_generated() {
        run_mock_dir("mocks/effects");
    }

    #[test]
    fn tags_generated() {
        run_mock_dir("mocks/tags");
    }

    #[test]
    fn ops_generated() {
        run_mock_dir("mocks/ops");
    }

    #[test]
    fn data_generated() {
        run_mock_dir("mocks/data");
    }

    #[test]
    fn lambda_generated() {
        run_mock_dir("mocks/lambda");
    }

    #[test]
    fn waveform_generated() {
        run_mock_dir("mocks/waveform");
    }

    #[test]
    fn imports_generated() {
        run_mock_dir("mocks/imports");
    }

    #[test]
    fn accum_generated() {
        run_mock_dir("mocks/accum");
    }

    #[test]
    fn cells_generated() {
        run_mock_dir("mocks/cells");
    }

    #[test]
    fn random_generated() {
        run_mock_dir("mocks/random");
    }

    #[test]
    fn values_generated() {
        run_mock_dir("mocks/values");
    }

    #[test]
    fn function_generated() {
        run_mock_dir("mocks/function");
    }

    #[test]
    fn modby_generated() {
        run_mock_dir("mocks/modby");
    }
}
