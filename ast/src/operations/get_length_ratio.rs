//! The length of an op is what it does to a unit input. There is one
//! evaluator of the language, `apply_to_normal_form`; this asks it. The
//! second interpreter that used to live here re-derived every op's length
//! from the AST and had to agree with normalization about `Repeat`,
//! `Choose`, `FitLength`, visits and draws — it does now by construction.

use crate::ast::Op;
use crate::operations::{GetLengthRatio, NormalForm, Normalize, Defs};
use num_rational::Rational64;
use weresocool_error::Error;

impl GetLengthRatio for Op {
    fn get_length_ratio(
        &self,
        _normal_form: &NormalForm,
        defs: &mut Defs,
    ) -> Result<Rational64, Error> {
        let mut nf = NormalForm::init();
        self.apply_to_normal_form(&mut nf, defs)?;
        Ok(nf.length_ratio)
    }
}
