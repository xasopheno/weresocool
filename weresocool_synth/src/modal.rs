//! What the two modal banks — the bus `Resonator` and the voice `Body` —
//! share: where the modes of a thing sit, and how hard a strike at one
//! point sets each of them going.

use serde::{Deserialize, Serialize};

/// The mode ratios of a family of things. `Free` is `k^spread`, the
/// written exponent; the rest are measured tables, and `spread` then
/// stretches the table (`ratio^spread`, 1 as measured).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ModeSet {
    #[default]
    Free,
    /// A uniform bar, free at both ends: 1, 2.76, 5.40, 8.93 …
    Bar,
    /// A tuned bar — marimba, vibraphone — undercut to 1 : 4 : 10.
    Marimba,
    /// A church bell's partials, the prime as 1: the hum below it at
    /// 1/2, the minor third at 1.2, the fifth, the nominal at 2 …
    Bell,
    /// A circular membrane: 1, 1.59, 2.14, 2.30, 2.65 …
    Drum,
}

const BAR: [f64; 8] = [1.0, 2.756, 5.404, 8.933, 13.344, 18.638, 24.815, 31.878];
const MARIMBA: [f64; 8] = [1.0, 4.0, 10.0, 15.4, 22.1, 30.2, 39.6, 50.3];
const BELL: [f64; 11] = [0.5, 1.0, 1.2, 1.5, 2.0, 2.5, 2.667, 3.0, 4.0, 5.333, 6.0];
const DRUM: [f64; 11] = [1.0, 1.594, 2.136, 2.296, 2.653, 2.918, 3.156, 3.501, 3.6, 3.652, 4.06];

impl ModeSet {
    /// Mode `k` (from 0) as a ratio of the first, stretched by `spread`.
    /// Past the end of a table the modes go on at the table's last step.
    #[inline(always)]
    pub fn ratio(self, k: usize, spread: f64) -> f64 {
        let base = match self {
            ModeSet::Free => return ((k + 1) as f64).powf(spread),
            ModeSet::Bar => extend(&BAR, k),
            ModeSet::Marimba => extend(&MARIMBA, k),
            ModeSet::Bell => extend(&BELL, k),
            ModeSet::Drum => extend(&DRUM, k),
        };
        base.powf(spread)
    }
}

#[inline(always)]
fn extend(table: &[f64], k: usize) -> f64 {
    if k < table.len() {
        table[k]
    } else {
        let n = table.len();
        let step = table[n - 1] - table[n - 2];
        table[n - 1] + step * (k + 1 - n) as f64
    }
}

/// How much of mode `k` a strike at `at` (0..1 along the thing) sets
/// going: the mode shape `sin(π (k+1) at)` — at the middle the even modes
/// are nodes and silent, near an end everything rings. `at` 0 is unwritten
/// and weights nothing.
#[inline(always)]
pub fn strike_weight(k: usize, at: f64) -> f64 {
    if at <= 0.0 {
        return 1.0;
    }
    let at = at.clamp(0.02, 0.98);
    (std::f64::consts::PI * (k + 1) as f64 * at).sin().abs().max(0.02)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_read_as_written_and_go_on_past_their_end() {
        assert_eq!(ModeSet::Free.ratio(2, 1.0), 3.0);
        assert!((ModeSet::Free.ratio(1, 2.0) - 4.0).abs() < 1e-12);
        assert!((ModeSet::Bell.ratio(0, 1.0) - 0.5).abs() < 1e-12, "the hum");
        assert!((ModeSet::Bell.ratio(2, 1.0) - 1.2).abs() < 1e-12, "the tierce");
        assert!((ModeSet::Marimba.ratio(1, 1.0) - 4.0).abs() < 1e-12);
        let last = ModeSet::Bar.ratio(7, 1.0);
        let next = ModeSet::Bar.ratio(8, 1.0);
        assert!(next > last && next - last > 5.0, "keeps climbing: {last} → {next}");
        assert!((ModeSet::Bar.ratio(1, 0.5) - 2.756f64.sqrt()).abs() < 1e-12, "spread stretches a table");
    }

    #[test]
    fn a_strike_at_the_middle_silences_the_even_modes() {
        assert!((strike_weight(0, 0.5) - 1.0).abs() < 1e-12);
        assert!(strike_weight(1, 0.5) < 0.03, "the second mode has a node there");
        assert!((strike_weight(2, 0.5) - 1.0).abs() < 1e-12);
        assert_eq!(strike_weight(5, 0.0), 1.0, "unwritten weights nothing");
    }
}
