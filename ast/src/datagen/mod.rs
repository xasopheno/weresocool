use crate::effects::ModParam;
use crate::{NameSet, Op, Term};
use num_rational::{Ratio, Rational64};
use serde::{Deserialize, Serialize};
use std::str::FromStr;
use std::{fs::File, path::Path};
use weresocool_error::Error;
use weresocool_ring_buffer::RingBuffer;
mod csv1d_test;
mod csv2d_test;
pub mod mod_1d;

#[cfg(feature = "from-sound")]
pub mod from_sound;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Copy)]
pub struct Point {
    fa: f32,
    t: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CsvData {
    data: Vec<f32>,
}

/// A header axis, as `Csv2d(f: 2, l: 1/2)` names one.
#[derive(Clone, Eq, PartialEq, Debug, Hash)]
pub enum Axis {
    F,
    G,
    L,
    P,
}

#[derive(Clone, PartialEq, Debug, Hash)]
pub struct Scale {
    pub axis: Axis,
    pub value: Rational64,
}

impl Scale {
    fn apply(&self, value: f32) -> Rational64 {
        self.value * f32_to_rational(value)
    }
}

pub fn csv2d_to_normalform(filename: &str, scales: Vec<Scale>) -> Result<Term, Error> {
    let data = get_data2d(filename.into())?;
    csv_data_to_normal_form(&data, scales, &file_name(filename)?)
}

/// One note per row, in sequence. A row with too few columns is an error
/// that names the file and the row.
fn csv_data_to_normal_form(data: &[Vec<f32>], scales: Vec<Scale>, filename: &str) -> Result<Term, Error> {
    let point_ops = data
        .iter()
        .enumerate()
        .map(|(row, value)| {
            point_to_point_op(value, None, &scales, filename).map_err(|reason| {
                Error::with_msg(format!("Csv2d {}, row {}: {}", filename, row + 1, reason))
            })
        })
        .collect::<Result<Vec<Term>, Error>>()?;

    Ok(Term::Op(Op::Sequence {
        operations: point_ops,
    }))
}

/// A float as a rational, to eight decimal places. A number that is not
/// finite, or too large to hold at that precision, is zero.
pub fn f32_to_rational(mut float: f32) -> Rational64 {
    if !float.is_finite() || float > 100_000_000.0 {
        float = 0.0
    }
    let float_string = format!("{:.8}", float);
    let decimal = float_string.split('.').collect::<Vec<&str>>()[1];
    let den = i64::pow(10, decimal.len() as u32);
    let num = i64::from_str(&float_string.replace('.', "")).unwrap_or(0);

    Ratio::new(num, den)
}

/// One row of a 2d data file as a note: its first column a frequency to
/// add, scaled by the first scale, and its second a length. `Err` says what
/// the row or the scales are missing.
fn point_to_point_op(
    point: &[f32],
    buffer: Option<&mut RingBuffer<f32>>,
    scales: &[Scale],
    filename: &str,
) -> Result<Term, String> {
    let mut nameset = NameSet::new();
    nameset.insert(filename.to_string());
    if scales.len() < 2 {
        return Err(format!(
            "a 2d data file is read with two scales, a frequency and a length; {} given",
            scales.len()
        ));
    }
    if point.len() < scales.len() {
        return Err(format!(
            "{} columns, and {} are read",
            point.len(),
            scales.len()
        ));
    }
    let result: &[f32] = &point[..scales.len()];

    let mut fa = result[0];
    if let Some(b) = buffer {
        b.push(fa);

        let b_vec = b.to_vec();
        let sum: f32 = b_vec.iter().sum();
        fa = sum / b_vec.len() as f32;
    }

    let lm = result[1];

    Ok(Term::Op(Op::Compose {
        operations: vec![
            Term::Op(Op::TransposeA {
                a: ModParam::constant(scales[0].apply(fa)),
            }),
            Term::Op(Op::Length {
                m: f32_to_rational(lm).into(),
            }),
        ],
    }))
}

/// The last component of a data file's path: the name its points carry.
fn file_name(filename: &str) -> Result<String, Error> {
    Path::new(filename)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .ok_or_else(|| Error::with_msg(format!("no file name in data path: {}", filename)))
}

fn open_csv(filename: &str) -> Result<File, Error> {
    let path = Path::new(filename);
    File::open(path).map_err(|e| {
        let cwd = std::env::current_dir()
            .map(|d| d.display().to_string())
            .unwrap_or_default();
        Error::with_msg(format!(
            "unable to read file: {} ({}). current working directory is: {}",
            path.display(),
            e,
            cwd
        ))
    })
}

fn get_data2d(filename: String) -> Result<Vec<Vec<f32>>, Error> {
    let file = open_csv(&filename)?;

    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(false)
        .delimiter(b',')
        .from_reader(file);

    let deserialized: Vec<Vec<f32>> = rdr
        .deserialize::<Vec<f32>>()
        .collect::<Result<Vec<Vec<f32>>, _>>()
        .map_err(|e| Error::with_msg(format!("Error deserializing CSV datum: {}", e)))?;

    Ok(deserialized)
}
