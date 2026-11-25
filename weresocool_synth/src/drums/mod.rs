pub mod clap;
pub mod cowbell;
pub mod crash;
pub(crate) mod dsp;
pub mod hihat;
pub mod kick;
pub mod resolve;
pub mod ride;
pub mod rimshot;
pub mod shaker;
pub mod snare;
pub(crate) mod state;
pub mod tom;

pub use self::{clap::*, cowbell::*, crash::*, hihat::*, kick::*, resolve::*, ride::*, rimshot::*, shaker::*, snare::*, tom::*};

#[cfg(test)]
mod tests {
    use super::*;
    use weresocool_ast::KickParams;
    use weresocool_ast::drum_presets::{
        CLAP_PRESETS, COWBELL_PRESETS, CRASH_PRESETS, HIHAT_PRESETS, KICK_PRESETS, RIDE_PRESETS,
        RIMSHOT_PRESETS, SHAKER_PRESETS, SNARE_PRESETS, TOM_PRESETS,
    };

    /// The parser validates preset names against the lists in the ast
    /// crate; every listed name must resolve to a DISTINCT table here
    /// (except `wsc`, which is the fallback identity).
    #[test]
    fn tables_match_ast_names() {
        for name in KICK_PRESETS {
            let preset = kick_preset(Some(name));
            // A produced preset (`crate::produced`) has its own synthesis and
            // leaves this table at the fallback.
            if *name != "wsc" && !crate::produced::KICK.contains(name) {
                assert_ne!(preset, &KICK_WSC, "Kick preset `{}` is not distinct", name);
            }
        }
        for name in SNARE_PRESETS {
            let preset = snare_preset(Some(name));
            // A produced preset (`crate::produced`) has its own synthesis and
            // leaves this table at the fallback.
            if *name != "wsc" && !crate::produced::SNARE.contains(name) {
                assert_ne!(preset, &SNARE_WSC, "Snare preset `{}` is not distinct", name);
            }
        }
        for name in HIHAT_PRESETS {
            let preset = hihat_preset(Some(name));
            // A produced preset (`crate::produced`) has its own synthesis and
            // leaves this table at the fallback.
            if *name != "wsc" && !crate::produced::HIHAT.contains(name) {
                assert_ne!(preset, &HIHAT_WSC, "HiHat preset `{}` is not distinct", name);
            }
        }
        for name in CLAP_PRESETS {
            let preset = clap_preset(Some(name));
            // A produced preset (`crate::produced`) has its own synthesis and
            // leaves this table at the fallback.
            if *name != "wsc" && !crate::produced::CLAP.contains(name) {
                assert_ne!(preset, &CLAP_WSC, "Clap preset `{}` is not distinct", name);
            }
        }
        for name in RIMSHOT_PRESETS {
            let preset = rimshot_preset(Some(name));
            // A produced preset (`crate::produced`) has its own synthesis and
            // leaves this table at the fallback.
            if *name != "wsc" && !crate::produced::RIMSHOT.contains(name) {
                assert_ne!(preset, &RIMSHOT_WSC, "Rimshot preset `{}` is not distinct", name);
            }
        }
        for name in TOM_PRESETS {
            let preset = tom_preset(Some(name));
            if *name != "wsc" {
                assert_ne!(preset, &TOM_WSC, "Tom preset `{}` is not distinct", name);
            }
        }
        for name in RIDE_PRESETS {
            let preset = ride_preset(Some(name));
            if *name != "wsc" {
                assert_ne!(preset, &RIDE_WSC, "Ride preset `{}` is not distinct", name);
            }
        }
        for name in CRASH_PRESETS {
            let preset = crash_preset(Some(name));
            if *name != "wsc" {
                assert_ne!(preset, &CRASH_WSC, "Crash preset `{}` is not distinct", name);
            }
        }
        for name in SHAKER_PRESETS {
            let preset = shaker_preset(Some(name));
            if *name != "wsc" {
                assert_ne!(preset, &SHAKER_WSC, "Shaker preset `{}` is not distinct", name);
            }
        }
        for name in COWBELL_PRESETS {
            let preset = cowbell_preset(Some(name));
            if *name != "wsc" {
                assert_ne!(preset, &COWBELL_WSC, "Cowbell preset `{}` is not distinct", name);
            }
        }
    }

    /// Bare drums (no params) resolve to exactly the wsc voicing.
    #[test]
    fn bare_drum_is_wsc() {
        let rk = resolve_kick(None);
        assert_eq!(rk.internal, &KICK_WSC);
        // Spot-check the formula evaluation at macro centers matches the
        // engine's historical defaults.
        assert!((rk.amp_decay - 0.625).abs() < 1e-12); // 0.35 + 0.5*0.55
        assert!((rk.click_amount - 0.275).abs() < 1e-12); // 0.10 + 0.5*0.35
        assert!((rk.click_freq - 2350.0).abs() < 1e-9); // 1700 + 0.5*1300
    }

    /// Explicit params override preset formulas.
    #[test]
    fn explicit_params_override_preset() {
        use num_rational::Rational64;
        let params = KickParams {
            preset: Some("808".to_string()),
            click_freq: Some(Rational64::new(2000, 1)),
            ..Default::default()
        };
        let rk = resolve_kick(Some(&params));
        assert_eq!(rk.internal, &KICK_808);
        assert!((rk.click_freq - 2000.0).abs() < 1e-12);
        // Un-overridden fields come from the 808 table.
        assert!((rk.pitch_decay - 0.060).abs() < 1e-12);
    }
}
