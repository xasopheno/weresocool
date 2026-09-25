//! Names of the built-in drum presets.
//!
//! Only the NAMES live here — the parser validates preset tokens against
//! these lists at parse time (so typos are errors with suggestions, not
//! silent fallbacks). The actual preset VALUES live in
//! `weresocool_synth::presets`, which depends on this crate; a test there
//! asserts the two stay in sync.
//!
//! Naming philosophy: one decision gets a great sound. `wsc` is the
//! signature WereSoCool voicing and is also what a bare `Kick` / `Snare` /
//! `HiHat` resolves to.

/// The five "character" drumsets shared across every drum family, each
/// occupying a deliberately distinct synthesis space (not just a different
/// EQ of the same drum): `glass` (bright crystalline tonal ring — pitched
/// modes dominate, noise near-zero), `doom` (deep dark cavernous boom —
/// sub-dominant, low-tuned, very long, dark filters), `crush` (distorted
/// bit-crushed industrial — saturation/drive pushed to clipping), `air`
/// (soft breathy brushed wash — broadband noise only, NO transient), `snap`
/// (ultra-tight dry gated click — transient only, NO tail). `air` and
/// `snap` are opposites; so are `glass` and `doom`.
pub const CHARACTER: &[&str] = &["glass", "doom", "crush", "air", "snap"];

/// Kick presets: `wsc` (signature), `808` (long sub boom), `909` (hard
/// beater click, tight), `knock` (trap: short, driven, speaker-knock),
/// `acoustic` (shell ring, low saturation), `dust` (lofi: dark, soft),
/// plus the five [`CHARACTER`] drumsets.
pub const KICK_PRESETS: &[&str] = &[
    "wsc", "808", "909", "knock", "acoustic", "dust", "glass", "doom", "crush", "air", "snap",
    "pop", "hiphop", "club", "sub",
];

/// Snare presets: `wsc` (signature crack), `808` (tight dark snap),
/// `909` (tonal body + bright burst), `trap` (bright aggressive mid-crack),
/// `brush` (head-dominant, soft beater), `dust` (lofi: dark wires), plus
/// the five [`CHARACTER`] drumsets.
pub const SNARE_PRESETS: &[&str] = &[
    "wsc", "808", "909", "trap", "brush", "dust", "glass", "doom", "crush", "air", "snap",
    "pop", "hiphop", "club",
];

/// HiHat presets (shared by `HiHat` and `OpenHat`): `wsc` (signature),
/// `808` (dark metallic), `909` (bright sizzle), `trap` (tight tick),
/// `acoustic` (loose, beating), `dust` (lofi: dark, airless), plus the
/// five [`CHARACTER`] drumsets.
pub const HIHAT_PRESETS: &[&str] = &[
    "wsc", "808", "909", "trap", "acoustic", "dust", "glass", "doom", "crush", "air", "snap",
    "pop", "hiphop", "club",
];

/// Clap presets: `wsc` (signature), `808` (the iconic spread clap),
/// `909` (tighter, noisier), `trap` (bright layered snap), `dust`
/// (lofi: dark, papery), plus the five [`CHARACTER`] drumsets.
pub const CLAP_PRESETS: &[&str] = &[
    "wsc", "808", "909", "trap", "dust", "glass", "doom", "crush", "air", "snap",
    "pop", "hiphop", "club",
];

/// Rimshot presets: `wsc` (signature), `808` (tonal ping), `909`
/// (brighter click), `acoustic` (woody side-stick), plus the five
/// [`CHARACTER`] drumsets.
pub const RIMSHOT_PRESETS: &[&str] = &[
    "wsc", "808", "909", "acoustic", "glass", "doom", "crush", "air", "snap",
    "pop", "hiphop", "club",
];

/// Tom presets: `wsc` (signature), `808` (long tuned sine boom), `909`
/// (punchy synthetic), `acoustic` (a real struck drum — modes and shell),
/// `conga` (high hand drum, dry), `dust` (lofi: dark, damped), plus the
/// five [`CHARACTER`] drumsets.
pub const TOM_PRESETS: &[&str] = &[
    "wsc", "808", "909", "acoustic", "conga", "dust", "glass", "doom", "crush", "air", "snap",
];

/// Ride presets: `wsc` (signature), `909` (bright machine ride),
/// `acoustic` (jazz ride — pingy, complex wash), `bell` (bell-forward),
/// `dark` (low, dry, washy), plus the five [`CHARACTER`] drumsets.
pub const RIDE_PRESETS: &[&str] = &[
    "wsc", "909", "acoustic", "bell", "dark", "glass", "doom", "crush", "air", "snap",
];

/// Crash presets: `wsc` (signature), `909` (bright machine crash),
/// `acoustic` (big struck plate), `splash` (small, fast, bright),
/// `china` (trashy, very inharmonic), plus the five [`CHARACTER`] drumsets.
pub const CRASH_PRESETS: &[&str] = &[
    "wsc", "909", "acoustic", "splash", "china", "glass", "doom", "crush", "air", "snap",
];

/// Shaker presets: `wsc` (signature), `tambourine` (jingle rings),
/// `maraca` (dry, woody, seed-rattle), `cabasa` (gritty bead-on-metal),
/// `808` (the machine's band-limited tick), plus the five [`CHARACTER`]
/// drumsets.
pub const SHAKER_PRESETS: &[&str] = &[
    "wsc", "tambourine", "maraca", "cabasa", "808", "glass", "doom", "crush", "air", "snap",
];

/// Cowbell presets: `wsc` (signature), `808` (the iconic pair of detuned
/// squares), `acoustic` (clangy struck metal), plus the five [`CHARACTER`]
/// drumsets.
pub const COWBELL_PRESETS: &[&str] = &[
    "wsc", "808", "acoustic", "glass", "doom", "crush", "air", "snap",
];

/// Keep the doc comment honest: every family exposes the character set.
#[cfg(test)]
mod character_coverage {
    use super::*;
    #[test]
    fn every_family_has_the_character_drumsets() {
        for fam in [
            KICK_PRESETS,
            SNARE_PRESETS,
            HIHAT_PRESETS,
            CLAP_PRESETS,
            RIMSHOT_PRESETS,
            TOM_PRESETS,
            RIDE_PRESETS,
            CRASH_PRESETS,
            SHAKER_PRESETS,
            COWBELL_PRESETS,
        ] {
            for c in CHARACTER {
                assert!(fam.contains(c), "family missing character preset `{}`", c);
            }
        }
    }
}

/// Every macro name, in the order `ModTarget::Macro(k)` indexes.
pub const MACROS: [&str; 8] = ["attack", "body", "tone", "length", "wires", "metal", "spread", "density"];

pub fn macro_index(key: &str) -> Option<u8> {
    MACROS.iter().position(|m| *m == key).map(|i| i as u8)
}

/// The macro knobs of a drum: the two to four numbers that shape the
/// whole voicing, as against the specific overrides underneath them.
/// These are read at each note's start rather than at parse, so turning
/// one is heard on the next hit and the piece is not reparsed.
pub fn is_macro(op: &str, key: &str) -> bool {
    matches!(
        (op, key),
        ("Kick" | "Tom", "attack" | "body" | "tone" | "length")
            | ("Snare", "attack" | "wires" | "tone" | "length")
            | ("HiHat" | "OpenHat" | "Ride" | "Crash", "attack" | "metal" | "length")
            | ("Clap", "attack" | "spread" | "tone" | "length")
            | ("Rimshot" | "Cowbell", "tone" | "length")
            | ("Shaker", "attack" | "tone" | "length" | "density")
    )
}
