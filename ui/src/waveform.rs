//! A piece's waveform, drawn at the cost of the pixels it covers.
//!
//! The sound is kept as peaks: the lowest and highest sample in every run
//! of [`BASE`] samples, then in every two of those, every four, and so on
//! up to one bin for the whole piece. To draw, the level is chosen whose
//! bins are no wider than a pixel column, so a column reads at most three
//! bins whether the view is the whole piece or one bar of it. Ten minutes
//! of sound and one second of it cost the same to draw. Closer than one
//! finest bin to a column there is nothing more to show: see [`Peaks::closest`].
//!
//! Pure data and one painter: any host with an egui context can draw it.

/// Samples in a bin of the finest level.
pub const BASE: usize = 16;

const MAGIC: &[u8; 8] = b"wscpeak1";

/// The lowest and highest sample in a run of samples.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bin {
    pub lo: f32,
    pub hi: f32,
}

impl Bin {
    const NONE: Bin = Bin { lo: f32::INFINITY, hi: f32::NEG_INFINITY };
    const FLAT: Bin = Bin { lo: 0.0, hi: 0.0 };

    fn with(self, other: Bin) -> Bin {
        Bin { lo: self.lo.min(other.lo), hi: self.hi.max(other.hi) }
    }

    fn or_flat(self) -> Bin {
        if self.lo > self.hi { Bin::FLAT } else { self }
    }
}

/// A piece's sound as peaks at every width.
#[derive(Clone, Debug, PartialEq)]
pub struct Peaks {
    /// `levels[k]` has one bin per `BASE << k` samples.
    levels: Vec<Vec<Bin>>,
    /// How many samples the piece is.
    pub samples: usize,
    pub rate: f32,
    /// The loudest sample, either way.
    pub peak: f32,
}

/// Takes the sound as it is rendered, a block at a time.
pub struct PeaksBuilder {
    base: Vec<Bin>,
    open: Bin,
    in_open: usize,
    samples: usize,
}

impl Default for PeaksBuilder {
    fn default() -> Self {
        PeaksBuilder { base: Vec::new(), open: Bin::NONE, in_open: 0, samples: 0 }
    }
}

impl PeaksBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// The next block: left and right, heard as their mean.
    pub fn push(&mut self, l: &[f64], r: &[f64]) {
        let n = l.len().min(r.len());
        self.base.reserve(n / BASE + 1);
        let mut at = 0;
        while at < n {
            let take = (BASE - self.in_open).min(n - at);
            let (mut lo, mut hi) = (self.open.lo, self.open.hi);
            for i in at..at + take {
                let v = ((l[i] + r[i]) * 0.5) as f32;
                lo = lo.min(v);
                hi = hi.max(v);
            }
            self.open = Bin { lo, hi };
            self.in_open += take;
            at += take;
            if self.in_open == BASE {
                self.base.push(self.open);
                self.open = Bin::NONE;
                self.in_open = 0;
            }
        }
        self.samples += n;
    }

    pub fn finish(mut self, rate: f32) -> Peaks {
        if self.in_open > 0 {
            self.base.push(self.open);
        }
        Peaks::from_base(self.base, self.samples, rate)
    }
}

impl Peaks {
    /// The wider levels, each from the one below it.
    pub fn from_base(base: Vec<Bin>, samples: usize, rate: f32) -> Peaks {
        let peak = base.iter().fold(0.0f32, |p, b| p.max(b.lo.abs()).max(b.hi.abs()));
        let mut levels = vec![base];
        while levels.last().is_some_and(|l| l.len() > 1) {
            let below = levels.last().unwrap();
            let above: Vec<Bin> = below.chunks(2).map(|pair| pair.iter().fold(Bin::NONE, |a, b| a.with(*b))).collect();
            levels.push(above);
        }
        Peaks { levels, samples, rate, peak }
    }

    pub fn from_stereo(l: &[f64], r: &[f64], rate: f32) -> Peaks {
        let mut builder = PeaksBuilder::new();
        builder.push(l, r);
        builder.finish(rate)
    }

    pub fn seconds(&self) -> f32 {
        self.samples as f32 / self.rate.max(1.0)
    }

    /// The narrowest view worth drawing in `columns` columns, as a fraction
    /// of the piece: one finest bin to a column.
    pub fn closest(&self, columns: usize) -> f64 {
        ((columns * BASE) as f64 / self.samples.max(1) as f64).min(1.0)
    }

    pub fn levels(&self) -> usize {
        self.levels.len()
    }

    /// The level to read when a pixel column covers `per_column` samples:
    /// the widest whose bins are no wider than the column.
    fn level_for(&self, per_column: f64) -> usize {
        if per_column <= BASE as f64 {
            return 0;
        }
        let k = (per_column / BASE as f64).log2().floor() as usize;
        k.min(self.levels.len().saturating_sub(1))
    }

    /// The view from `from` to `to`, as fractions of the piece, in `n`
    /// columns, written into `out`. Returns how many bins were read: at
    /// most three a column.
    pub fn columns(&self, from: f64, to: f64, n: usize, out: &mut Vec<Bin>) -> usize {
        out.clear();
        if n == 0 || self.samples == 0 || self.levels.is_empty() || to <= from {
            out.resize(n, Bin::FLAT);
            return 0;
        }
        let first = from * self.samples as f64;
        let per_column = (to - from) * self.samples as f64 / n as f64;
        let k = self.level_for(per_column);
        let level = &self.levels[k];
        let width = (BASE << k) as f64;
        let mut read = 0;
        for i in 0..n {
            let s0 = first + i as f64 * per_column;
            let s1 = s0 + per_column;
            if s1 <= 0.0 || s0 >= self.samples as f64 {
                out.push(Bin::FLAT);
                continue;
            }
            let b0 = ((s0.max(0.0) / width).floor() as usize).min(level.len() - 1);
            let b1 = ((s1 / width).ceil() as usize).clamp(b0 + 1, level.len());
            let mut bin = Bin::NONE;
            for b in &level[b0..b1] {
                bin = bin.with(*b);
            }
            read += b1 - b0;
            out.push(bin.or_flat());
        }
        read
    }

    /// The peaks as a file: the finest level, from which the rest follow.
    pub fn to_bytes(&self) -> Vec<u8> {
        let base = self.levels.first().map(Vec::as_slice).unwrap_or(&[]);
        let mut out = Vec::with_capacity(24 + base.len() * 8);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&(self.samples as u64).to_le_bytes());
        out.extend_from_slice(&self.rate.to_le_bytes());
        out.extend_from_slice(&(base.len() as u32).to_le_bytes());
        for bin in base {
            out.extend_from_slice(&bin.lo.to_le_bytes());
            out.extend_from_slice(&bin.hi.to_le_bytes());
        }
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Peaks> {
        if bytes.len() < 24 || &bytes[..8] != MAGIC {
            return None;
        }
        let samples = u64::from_le_bytes(bytes[8..16].try_into().ok()?) as usize;
        let rate = f32::from_le_bytes(bytes[16..20].try_into().ok()?);
        let bins = u32::from_le_bytes(bytes[20..24].try_into().ok()?) as usize;
        let body = &bytes[24..];
        if body.len() != bins * 8 {
            return None;
        }
        let f = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let base = body.chunks_exact(8).map(|c| Bin { lo: f(&c[..4]), hi: f(&c[4..]) }).collect();
        Some(Peaks::from_base(base, samples, rate))
    }
}

/// Draw the view from `from` to `to` (fractions of the piece) into `rect`:
/// one column per screen pixel, as one mesh. The loudest sample of the
/// piece reaches the top of the rect. Returns how many bins were read.
pub fn paint(painter: &egui::Painter, rect: egui::Rect, peaks: &Peaks, from: f64, to: f64, color: egui::Color32) -> usize {
    let per_point = painter.ctx().pixels_per_point().max(0.5);
    let n = (rect.width() * per_point).round() as usize;
    if n < 2 || rect.height() <= 0.0 {
        return 0;
    }
    let mut columns = Vec::with_capacity(n);
    let read = peaks.columns(from, to, n, &mut columns);
    let scale = rect.height() * 0.5 / peaks.peak.max(1e-4);
    let middle = rect.center().y;
    let thin = 0.5 / per_point;
    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(n * 2);
    mesh.indices.reserve(n * 6);
    for (i, bin) in columns.iter().enumerate() {
        let x = rect.left() + (i as f32 + 0.5) / per_point;
        let top = (middle - bin.hi * scale).min(middle - thin).max(rect.top());
        let bottom = (middle - bin.lo * scale).max(middle + thin).min(rect.bottom());
        mesh.colored_vertex(egui::pos2(x, top), color);
        mesh.colored_vertex(egui::pos2(x, bottom), color);
        if i > 0 {
            let a = (i as u32 - 1) * 2;
            mesh.add_triangle(a, a + 1, a + 2);
            mesh.add_triangle(a + 1, a + 3, a + 2);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
    read
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(n: usize) -> Vec<f64> {
        (0..n).map(|i| i as f64 / n as f64).collect()
    }

    #[test]
    fn every_level_holds_the_lowest_and_highest_of_what_is_under_it() {
        let l = ramp(BASE * 10 + 7);
        let peaks = Peaks::from_stereo(&l, &l, 48_000.0);
        assert_eq!(peaks.levels[0].len(), 11, "ten whole bins and the rest");
        assert_eq!(peaks.levels.last().unwrap().len(), 1);
        let top = peaks.levels.last().unwrap()[0];
        assert_eq!(top.lo, 0.0);
        assert!((top.hi - l[l.len() - 1] as f32).abs() < 1e-6);
        for k in 1..peaks.levels() {
            for (i, bin) in peaks.levels[k].iter().enumerate() {
                let under = &peaks.levels[k - 1][i * 2..(i * 2 + 2).min(peaks.levels[k - 1].len())];
                assert_eq!(bin.lo, under.iter().map(|b| b.lo).fold(f32::INFINITY, f32::min));
                assert_eq!(bin.hi, under.iter().map(|b| b.hi).fold(f32::NEG_INFINITY, f32::max));
            }
        }
    }

    #[test]
    fn blocks_of_any_size_give_the_same_peaks_as_the_whole() {
        let l: Vec<f64> = (0..10_000).map(|i| (i as f64 * 0.013).sin()).collect();
        let r: Vec<f64> = (0..10_000).map(|i| (i as f64 * 0.007).cos()).collect();
        let whole = Peaks::from_stereo(&l, &r, 44_100.0);
        let mut builder = PeaksBuilder::new();
        for (a, b) in l.chunks(37).zip(r.chunks(37)) {
            builder.push(a, b);
        }
        assert_eq!(builder.finish(44_100.0), whole);
    }

    #[test]
    fn a_column_is_the_range_of_the_samples_it_covers() {
        let l = ramp(64 * 1024);
        let peaks = Peaks::from_stereo(&l, &l, 48_000.0);
        let mut out = Vec::new();
        peaks.columns(0.0, 1.0, 16, &mut out);
        assert_eq!(out.len(), 16);
        for (i, bin) in out.iter().enumerate() {
            assert!((bin.lo - i as f32 / 16.0).abs() < 0.01, "column {i} starts at {}", bin.lo);
            assert!((bin.hi - (i + 1) as f32 / 16.0).abs() < 0.01, "column {i} ends at {}", bin.hi);
        }
        peaks.columns(0.5, 0.75, 8, &mut out);
        assert!((out[0].lo - 0.5).abs() < 0.01 && (out[7].hi - 0.75).abs() < 0.01, "a part of the piece: {out:?}");
        peaks.columns(-0.5, 0.0, 4, &mut out);
        assert!(out.iter().all(|b| *b == Bin::FLAT), "before the piece there is nothing");
    }

    #[test]
    fn a_draw_reads_at_most_three_bins_a_column_at_any_zoom() {
        let second: Vec<f64> = (0..48_000).map(|i| (i as f64 * 0.01).sin()).collect();
        let mut builder = PeaksBuilder::new();
        for _ in 0..600 {
            builder.push(&second, &second);
        }
        let peaks = builder.finish(48_000.0);
        let mut out = Vec::new();
        for width in [200usize, 1920, 3840] {
            for (from, to) in [(0.0, 1.0), (0.2, 0.7), (0.4, 0.41), (0.5, 0.5001), (0.123, 0.1230004)] {
                let read = peaks.columns(from, to, width, &mut out);
                assert!(read <= width * 3, "{read} bins for {width} columns over {from}..{to}");
            }
        }
    }

    #[test]
    fn the_file_gives_the_peaks_back() {
        let l: Vec<f64> = (0..5_000).map(|i| (i as f64 * 0.02).sin() * 0.3).collect();
        let peaks = Peaks::from_stereo(&l, &l, 44_100.0);
        assert_eq!(Peaks::from_bytes(&peaks.to_bytes()).as_ref(), Some(&peaks));
        assert_eq!(Peaks::from_bytes(b"not peaks"), None);
    }

    /// `cargo test -p weresocool_ui --release ten_minutes -- --nocapture`
    /// prints the times; the bound holds in a debug build too.
    #[test]
    fn ten_minutes_build_in_a_moment_and_draw_in_microseconds() {
        let second: Vec<f64> = (0..48_000).map(|i| (i as f64 * 0.01).sin()).collect();
        let started = std::time::Instant::now();
        let mut builder = PeaksBuilder::new();
        for _ in 0..600 {
            builder.push(&second, &second);
        }
        let peaks = builder.finish(48_000.0);
        let built = started.elapsed();
        let mut out = Vec::new();
        let started = std::time::Instant::now();
        let draws = 1000;
        for i in 0..draws {
            let from = i as f64 / draws as f64 * 0.5;
            peaks.columns(from, from + 0.5, 3840, &mut out);
        }
        let drawn = started.elapsed() / draws;
        let bytes: usize = peaks.levels.iter().map(|l| l.len() * 8).sum();
        println!("10 min at 48k stereo: built in {built:?}, {} levels, {:.1} MB; 3840 columns in {drawn:?}", peaks.levels(), bytes as f64 / 1e6);
        assert_eq!(peaks.samples, 28_800_000);
        assert!(built.as_secs_f64() < 5.0, "built in {built:?}");
        assert!(drawn.as_secs_f64() < 0.002, "drawn in {drawn:?}");
    }
}
