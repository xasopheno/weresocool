//! One table per effect block.
//!
//! `Reverb { size: 3/4, damp: 1/2 }` is a name and a list of `key: value`
//! pairs, and every such block is read the same way: each key is looked up
//! BY NAME, checked to be a number or a word as its field wants, and put in
//! the field of the same name. So an effect says what its keys are once,
//!
//! ```text
//! effect_block!(RingParams, "Ring", RING_KEYS, [fm, depth]);
//! ```
//!
//! and from that one line come the key list the grammar's errors print, the
//! reading of the pairs into the struct, the list of its numbers for the
//! control surface to label, and the resolving of those numbers at a visit.
//! The struct itself, its defaults and its hash stay written by hand beside
//! the table: they are what the sound is, and nothing here touches them.

use crate::effects::{DriveShape, FilterMode, ModParam, ModeSet};

/// One `key: value` inside an effect block: a (modulatable) number, or a
/// word such as `Bandpass` or `Fold`.
#[derive(Debug, Clone, PartialEq)]
pub enum EffectVal {
    Mod(ModParam),
    Word(&'static str),
    /// `from: "sub"`: a name in quotes.
    Str(String),
}

/// What was written in one `Name { key: value, … }` block, held by key.
///
/// Reading it checks every key against the block's own list, so a key that
/// is not the block's and a key given twice are errors before any value is
/// looked at. After that a value is asked for by its name and never by its
/// place in the list.
pub struct Written<'k> {
    op: &'k str,
    keys: &'k [&'k str],
    values: Vec<Option<EffectVal>>,
}

impl<'k> Written<'k> {
    pub fn read(
        op: &'k str,
        keys: &'k [&'k str],
        pairs: Vec<(String, EffectVal)>,
    ) -> Result<Self, String> {
        let mut values: Vec<Option<EffectVal>> = vec![None; keys.len()];
        for (name, value) in pairs {
            let Some(at) = keys.iter().position(|k| *k == name) else {
                return Err(format!("unknown {} key `{}` — keys: {}", op, name, keys.join(", ")));
            };
            if values[at].is_some() {
                return Err(format!("{} key `{}` given twice", op, name));
            }
            values[at] = Some(value);
        }
        Ok(Written { op, keys, values })
    }

    /// The block's name, as errors say it.
    pub fn op(&self) -> &'k str {
        self.op
    }

    /// The value written for `key`, once: asking again finds nothing.
    /// `key` must be one of the block's own.
    pub fn take(&mut self, key: &str) -> Option<EffectVal> {
        let at = self.keys.iter().position(|k| *k == key);
        debug_assert!(at.is_some(), "`{key}` is not a key of {}", self.op);
        at.and_then(|at| self.values[at].take())
    }

    /// `key` as a number, `None` when it was not written.
    pub fn number(&mut self, key: &str) -> Result<Option<ModParam>, String> {
        match self.take(key) {
            Some(EffectVal::Mod(m)) => Ok(Some(m)),
            Some(EffectVal::Word(w)) => Err(format!("{} `{}` wants a number, not `{}`", self.op, key, w)),
            Some(EffectVal::Str(w)) => Err(format!("{} `{}` wants a number, not `\"{}\"`", self.op, key, w)),
            None => Ok(None),
        }
    }

    /// `key` as one of the `allowed` words, `None` when it was not written.
    pub fn word(&mut self, key: &str, allowed: &[&str]) -> Result<Option<&'static str>, String> {
        let op = self.op;
        let one_of = || allowed.join(", ");
        match self.take(key) {
            Some(EffectVal::Word(w)) if allowed.contains(&w) => Ok(Some(w)),
            Some(EffectVal::Word(w)) => Err(format!("{} `{}` is one of {}, not `{}`", op, key, one_of(), w)),
            Some(EffectVal::Mod(_)) => Err(format!("{} `{}` is one of {}, not a number", op, key, one_of())),
            Some(EffectVal::Str(w)) => Err(format!("{} `{}` is one of {}, not `\"{}\"`", op, key, one_of(), w)),
            None => Ok(None),
        }
    }

    /// `key` as whatever the field it is going into wants.
    pub fn field<F: ParamField>(&mut self, key: &str) -> Result<F, String> {
        F::read(self, key)
    }
}

/// A field of an effect's parameters: how it is read from what was written
/// under its key, and whether it is a number (a slot that can move, be
/// knobbed and be resolved) or a word.
pub trait ParamField: Sized {
    fn read(written: &mut Written, key: &str) -> Result<Self, String>;

    /// The number in this field, when it is a number and was written.
    fn number(&self) -> Option<&ModParam> {
        None
    }

    /// As [`ParamField::number`], to change it in place.
    fn number_mut(&mut self) -> Option<&mut ModParam> {
        None
    }
}

impl ParamField for Option<ModParam> {
    fn read(written: &mut Written, key: &str) -> Result<Self, String> {
        written.number(key)
    }

    fn number(&self) -> Option<&ModParam> {
        self.as_ref()
    }

    fn number_mut(&mut self) -> Option<&mut ModParam> {
        self.as_mut()
    }
}

/// `shape: Tanh | Fold | Clip` on anything with a drive.
impl ParamField for Option<DriveShape> {
    fn read(written: &mut Written, key: &str) -> Result<Self, String> {
        Ok(written.word(key, &["Tanh", "Fold", "Clip"])?.map(|w| match w {
            "Fold" => DriveShape::Fold,
            "Clip" => DriveShape::Clip,
            _ => DriveShape::Tanh,
        }))
    }
}

/// `mode: Lowpass | Bandpass | …` on a bus filter.
impl ParamField for Option<FilterMode> {
    fn read(written: &mut Written, key: &str) -> Result<Self, String> {
        Ok(written.word(key, FilterMode::NAMES)?.and_then(FilterMode::from_name))
    }
}

/// `ratios: Free | Bar | Marimba | Bell | Drum` on a body or a resonator.
impl ParamField for Option<ModeSet> {
    fn read(written: &mut Written, key: &str) -> Result<Self, String> {
        Ok(written.word(key, ModeSet::NAMES)?.and_then(ModeSet::from_name))
    }
}

/// An effect whose parameters are a table of optional keys: everything the
/// grammar and the control surface need to know about it without naming a
/// key themselves. Implemented by [`effect_block!`], never by hand.
pub trait EffectBlock: Sized {
    /// The block's name in a piece: `Reverb`.
    const OP: &'static str;
    /// Its keys, in the order errors list them.
    const KEYS: &'static [&'static str];

    /// Each field from the value written under its own name.
    fn from_written(written: &mut Written) -> Result<Self, String>;

    /// The parameters a block's `key: value` pairs say, or what is wrong
    /// with them: a key that is not the block's, one given twice, a word
    /// where a number goes or a number where a word goes.
    fn from_pairs(pairs: Vec<(String, EffectVal)>) -> Result<Self, String> {
        let mut written = Written::read(Self::OP, Self::KEYS, pairs)?;
        Self::from_written(&mut written)
    }

    /// The numbers that were written, with their keys, in key order.
    fn numbers(&self) -> Vec<(&'static str, &ModParam)>;

    /// As [`EffectBlock::numbers`], to change them in place.
    fn numbers_mut(&mut self) -> Vec<(&'static str, &mut ModParam)>;
}

/// Declare an effect's keys: `effect_block!(Params, "Name", NAME_KEYS, [key, …])`.
///
/// Every key is a field of `Params` with the same name, and the field's type
/// says what the key takes (see [`ParamField`]). A field that is not a key
/// (a loop's chain) keeps its `Default`. Generates `NAME_KEYS`, the
/// [`EffectBlock`] impl, and `ResolveLater` over the block's numbers.
macro_rules! effect_block {
    ($params:ty, $op:literal, $keys:ident, [$($key:ident),* $(,)?]) => {
        #[doc = concat!("The keys of `", $op, " { … }`, in the order its errors list them.")]
        pub const $keys: &[&str] = &[$(stringify!($key)),*];

        impl $crate::effect_block::EffectBlock for $params {
            const OP: &'static str = $op;
            const KEYS: &'static [&'static str] = $keys;

            #[allow(clippy::needless_update)]
            fn from_written(written: &mut $crate::effect_block::Written) -> Result<Self, String> {
                Ok(Self {
                    $($key: written.field(stringify!($key))?,)*
                    ..Default::default()
                })
            }

            fn numbers(&self) -> Vec<(&'static str, &$crate::effects::ModParam)> {
                let mut numbers = Vec::new();
                $(
                    if let Some(number) = $crate::effect_block::ParamField::number(&self.$key) {
                        numbers.push((stringify!($key), number));
                    }
                )*
                numbers
            }

            fn numbers_mut(&mut self) -> Vec<(&'static str, &mut $crate::effects::ModParam)> {
                let mut numbers = Vec::new();
                $(
                    if let Some(number) = $crate::effect_block::ParamField::number_mut(&mut self.$key) {
                        numbers.push((stringify!($key), number));
                    }
                )*
                numbers
            }
        }

        impl $crate::effects::ResolveLater for $params {
            fn resolve_later(
                &self,
                env: &$crate::effects::ValueEnv,
                ctx: &$crate::rand_ctx::RandCtx,
                visit: u64,
            ) -> Result<Self, String> {
                use $crate::effect_block::EffectBlock;
                let mut out = self.clone();
                for (_, number) in out.numbers_mut() {
                    *number = number.resolve(env, ctx, visit)?;
                }
                Ok(out)
            }

            fn steps_by_visit(&self, env: &$crate::effects::ValueEnv) -> bool {
                use $crate::effect_block::EffectBlock;
                self.numbers().iter().any(|(_, number)| number.steps_by_visit(env))
            }
        }
    };
}
pub(crate) use effect_block;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::{FilterParams, LoopParams, ReverbParams, FILTER_KEYS, LOOP_KEYS};
    use num_rational::Rational64;

    fn number(n: i64, d: i64) -> EffectVal {
        EffectVal::Mod(ModParam::constant(Rational64::new(n, d)))
    }

    fn pairs(written: &[(&str, EffectVal)]) -> Vec<(String, EffectVal)> {
        written.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }

    #[test]
    fn a_key_lands_in_the_field_of_its_own_name_whatever_order_it_is_written_in() {
        let filter = FilterParams::from_pairs(pairs(&[
            ("shape", EffectVal::Word("Fold")),
            ("gain", number(2, 1)),
            ("mode", EffectVal::Word("Bandpass")),
            ("cutoff", number(4, 1)),
        ]))
        .unwrap();
        assert_eq!(filter.cutoff, Some(ModParam::constant(Rational64::new(4, 1))));
        assert_eq!(filter.gain, Some(ModParam::constant(Rational64::new(2, 1))));
        assert_eq!(filter.mode, FilterMode::from_name("Bandpass"));
        assert_eq!(filter.shape, Some(DriveShape::Fold));
        assert_eq!(filter.res, None);
        assert_eq!(filter.drive, None);
    }

    #[test]
    fn the_key_list_is_the_table_in_the_order_it_is_written() {
        assert_eq!(FILTER_KEYS, ["cutoff", "res", "drive", "mode", "gain", "shape"]);
        assert_eq!(LOOP_KEYS, ["time", "fm", "gain", "damp", "drive", "shape", "mix"]);
        assert_eq!(FilterParams::KEYS, FILTER_KEYS);
        assert_eq!(FilterParams::OP, "Filter");
    }

    #[test]
    fn the_numbers_are_the_written_number_keys_in_key_order() {
        let mut filter = FilterParams::from_pairs(pairs(&[
            ("gain", number(2, 1)),
            ("mode", EffectVal::Word("Bandpass")),
            ("cutoff", number(4, 1)),
        ]))
        .unwrap();
        let keys: Vec<&str> = filter.numbers().iter().map(|(k, _)| *k).collect();
        assert_eq!(keys, ["cutoff", "gain"]);
        for (_, n) in filter.numbers_mut() {
            n.base = Rational64::new(9, 1);
        }
        assert_eq!(filter.cutoff.unwrap().base, Rational64::new(9, 1));
    }

    #[test]
    fn a_field_that_is_not_a_key_keeps_its_default() {
        let looped = LoopParams::from_pairs(pairs(&[("mix", number(1, 2))])).unwrap();
        assert!(looped.chain.is_empty());
        assert_eq!(looped.mix, Some(ModParam::constant(Rational64::new(1, 2))));
    }

    #[test]
    fn what_is_wrong_with_a_block_is_said_with_its_name_and_its_keys() {
        let unknown = ReverbParams::from_pairs(pairs(&[("shine", number(1, 1))])).unwrap_err();
        assert_eq!(
            unknown,
            "unknown Reverb key `shine` — keys: size, damp, mix, decay, predelay, low, high, width, freeze, shimmer"
        );
        let twice = ReverbParams::from_pairs(pairs(&[("size", number(1, 1)), ("size", number(1, 2))])).unwrap_err();
        assert_eq!(twice, "Reverb key `size` given twice");
        let word = ReverbParams::from_pairs(pairs(&[("size", EffectVal::Word("Fold"))])).unwrap_err();
        assert_eq!(word, "Reverb `size` wants a number, not `Fold`");
        let quoted = ReverbParams::from_pairs(pairs(&[("size", EffectVal::Str("big".into()))])).unwrap_err();
        assert_eq!(quoted, "Reverb `size` wants a number, not `\"big\"`");
        let number_for_word = FilterParams::from_pairs(pairs(&[("shape", number(1, 1))])).unwrap_err();
        assert_eq!(number_for_word, "Filter `shape` is one of Tanh, Fold, Clip, not a number");
        let wrong_word = FilterParams::from_pairs(pairs(&[("shape", EffectVal::Word("Bandpass"))])).unwrap_err();
        assert_eq!(wrong_word, "Filter `shape` is one of Tanh, Fold, Clip, not `Bandpass`");
    }
}
