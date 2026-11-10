//! Render a .socool through the real-time path (`RenderManager::read` in
//! blocks of the configured buffer size) and write the result as a WAV,
//! so block-boundary behaviour can be inspected offline.
//!
//!     cargo run --release --example rt_dump -p weresocool_core -- piece.socool out.wav [buffer_size]

use std::path::PathBuf;
use weresocool_core::interpretable::InputType::Filename;
use weresocool_core::manager::{prepare_render_outside, RenderManager};
use weresocool_instrument::Offset;
use weresocool_shared::Settings;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let file = &args[1];
    let out = &args[2];
    let mut rm = RenderManager::init(None, None, false, None);
    let buffer: usize = args
        .get(3)
        .and_then(|s| s.parse().ok())
        .unwrap_or(Settings::global().buffer_size);
    let sample_rate = Settings::global().sample_rate;
    eprintln!("buffer {} sample_rate {}", buffer, sample_rate);

    let path = PathBuf::from(file);
    let dir = path.parent().map(|p| p.to_path_buf()).filter(|p| !p.as_os_str().is_empty());
    let (voices, _) = prepare_render_outside(Filename(file), dir).expect("prepare");
    rm.push_render(voices, false);

    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: sample_rate as u32,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(out, spec).expect("wav");
    let mut blocks = 0usize;
    while let Some((sw, ramp, _)) = rm.read(buffer, Offset::default()) {
        for i in 0..sw.l_buffer.len() {
            let g = ramp.get(i).copied().unwrap_or(1.0) as f64;
            w.write_sample((sw.l_buffer[i] * g) as f32).unwrap();
            w.write_sample((sw.r_buffer[i] * g) as f32).unwrap();
        }
        blocks += 1;
    }
    w.finalize().unwrap();
    eprintln!("wrote {} blocks", blocks);
}
