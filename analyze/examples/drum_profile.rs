//! Print a `DrumProfile` for each 32-bit float WAVE given (what `afconvert -f
//! WAVE -d LEF32` writes), so a reference one-shot can be measured with
//! exactly the code the drum tests use.
//!
//!     cargo run --release -p weresocool_analyze --example drum_profile -- a.wav b.wav
use weresocool_analyze::drum_profile::profile;

fn read_f32_wav(path: &str) -> (f64, Vec<f64>, Vec<f64>) {
    let b = std::fs::read(path).expect(path);
    let u16_at = |p: usize| u16::from_le_bytes([b[p], b[p + 1]]);
    let u32_at = |p: usize| u32::from_le_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]]);
    let (mut p, mut ch, mut sr, mut tag) = (12, 2usize, 48_000.0, 3u16);
    loop {
        let id = &b[p..p + 4];
        let sz = u32_at(p + 4) as usize;
        let body = p + 8;
        if id == b"fmt " {
            tag = u16_at(body);
            ch = u16_at(body + 2) as usize;
            sr = u32_at(body + 4) as f64;
            if tag == 0xFFFE {
                tag = u16_at(body + 24);
            }
        } else if id == b"data" {
            assert_eq!(tag, 3, "{path}: not float");
            let n = sz / 4 / ch;
            let s = |i: usize| f32::from_le_bytes(b[body + 4 * i..body + 4 * i + 4].try_into().unwrap()) as f64;
            let l = (0..n).map(|i| s(i * ch)).collect();
            let r = (0..n).map(|i| s(i * ch + ch - 1)).collect();
            return (sr, l, r);
        }
        p = body + sz + (sz & 1);
    }
}

fn main() {
    for path in std::env::args().skip(1) {
        let (sr, l, r) = read_f32_wav(&path);
        let name = std::path::Path::new(&path).file_name().unwrap().to_string_lossy().to_string();
        println!("{:34} {}", &name[..name.len().min(34)], profile(&l, &r, sr));
    }
}
