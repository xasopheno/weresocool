use crate::operations::Defs;
use crate::{NameSet, NormalForm, Normalize, Op, OscType, PointOp, Term, ASR};
use num_rational::{Ratio, Rational64};
use serde::{Deserialize, Serialize};
use weresocool_error::Error;
use weresocool_ring_buffer::RingBuffer;
use weresocool_shared::helpers::r_to_f32;

use super::{f32_to_rational, file_name, open_csv};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CsvData {
    pub data: Vec<f32>,
}

pub fn csv1d_to_normalform(filename: &str, scale: Option<Rational64>) -> Result<NormalForm, Error> {
    let data = get_data(filename.into())?;
    vec_eeg_data_to_normal_form(
        data,
        if let Some(s) = scale {
            r_to_f32(s)
        } else {
            1.0
        },
        &file_name(filename)?,
    )
}

fn vec_eeg_data_to_normal_form(
    data: Vec<CsvData>,
    scale: f32,
    filename: &str,
) -> Result<NormalForm, Error> {
    let mut nfs: Vec<NormalForm> = data
        .iter()
        .map(|stream| eeg_data_to_normal_form(stream, scale, filename))
        .collect();

    let overlay = Op::Overlay {
        operations: nfs.iter_mut().map(|nf| Term::Nf(nf.to_owned())).collect(),
    };

    let mut nf = NormalForm::init();
    overlay.apply_to_normal_form(&mut nf, &mut Defs::default())?;
    Ok(nf)
}

pub fn eeg_data_to_normal_form(data: &CsvData, scale: f32, filename: &str) -> NormalForm {
    let mut length_ratio = Rational64::new(0, 1);

    let mut buffer = RingBuffer::<f32>::new(50);

    let point_ops: Vec<PointOp> = data
        .data
        .iter()
        .map(|value| {
            let op = eeg_datum_to_point_op(*value, Some(&mut buffer), scale, filename);
            length_ratio += op.l;
            op
        })
        .collect();

    NormalForm {
        length_ratio,
        operations: vec![point_ops],
        // Datagen NFs are leaves — they never carry a Start marker.
        start_at: None,
    }
}

pub fn eeg_datum_to_point_op(
    datum: f32,
    buffer: Option<&mut RingBuffer<f32>>,
    scale: f32,
    filename: &str,
) -> PointOp {
    let mut nameset = NameSet::new();
    nameset.insert(filename.to_string());
    let mut datum = datum.abs() * scale;
    if let Some(b) = buffer {
        b.push(datum);

        let b_vec = b.to_vec();
        let sum: f32 = b_vec.iter().sum();
        datum = sum / b_vec.len() as f32;
    }

    let fa = f32_to_rational(datum);
    PointOp {
        fm: Rational64::new(1, 1),
        fa,
        l: Rational64::new(2, 100),
        g: Rational64::new(1, 1),
        pm: Rational64::new(1, 1),
        pa: Rational64::new(0, 1),
        names: nameset,
        attack: Ratio::new(1, 1),
        decay: Ratio::new(1, 1),
        asr: ASR::Long,
        portamento: Ratio::new(1, 1),
        reverb: None,
        osc_type: OscType::None,
        filters: vec![],
        bodies: vec![],
        groups: Default::default(),
        lag: Default::default(),
        from: Default::default(),
        backwards: false,
        distortions: vec![],
        effects: vec![],
        modulations: vec![],
        xa: Rational64::new(0, 1),
        xm: Rational64::new(1, 1),
        ya: Rational64::new(0, 1),
        ym: Rational64::new(1, 1),
        za: Rational64::new(0, 1),
        zm: Rational64::new(1, 1),
        ry: Rational64::new(0, 1),
        binaural: false,
        placed: false,
        is_out: false,
        ext: Default::default(),
        phase: None,
    }
}

fn get_data(filename: String) -> Result<Vec<CsvData>, Error> {
    let file = open_csv(&filename)?;
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(false)
        .delimiter(b',')
        .from_reader(file);

    rdr.deserialize::<CsvData>()
        .collect::<Result<Vec<CsvData>, _>>()
        .map_err(|e| Error::with_msg(format!("Error deserializing CSV datum: {}", e)))
}
