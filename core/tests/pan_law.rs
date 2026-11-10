//! There is one pan law: `pa × pm + basis.p`.
//!
//! There used to be three. The gains used this one, the reported `RenderOp.p`
//! used `basis.p × pm + pa`, and the visualiser used `(basis.p + pa) × pm`.
//! They agreed only when `basis.p = 0` and `pm = 1`, which is why nobody
//! noticed. This pins the two audio-side values against each other under a
//! header pan and a non-unit `Pm`, where the old formulas disagree.

use weresocool_core::generation::{RenderReturn, RenderType};
use weresocool_core::interpretable::{InputType, Interpretable};
use weresocool_instrument::renderable::nf_to_vec_renderable;
use weresocool_shared::Settings;

#[test]
fn the_reported_pan_is_the_pan_the_gains_used() {
    Settings::init(48_000.0, 1024);
    // pan = pa × pm + basis.p = 1/4 × 2 + 1/8 = 5/8
    let src = "{ f: 220, l: 1, g: 1, p: 1/8 }\nmain = { Sine | Pa 1/4 | Pm 2 }\n";
    let (nf, basis, mut defs) = match InputType::Language(src)
        .make(RenderType::NfBasisAndTable, None)
        .expect("parses")
    {
        RenderReturn::NfBasisAndTable(nf, b, d) => (nf, b, d),
        _ => unreachable!(),
    };
    let renderables = nf_to_vec_renderable(&nf, &mut defs, &basis).expect("renderable");
    let op = renderables
        .iter()
        .flatten()
        .find(|op| op.f > 0.0)
        .expect("the sounding op");
    let expected = 0.625;
    assert!((op.p - expected).abs() < 1e-12, "reported pan {} vs {expected}", op.p);
    let (l, r) = op.g;
    let from_gains = (r - l) / (l + r);
    assert!(
        (from_gains - expected).abs() < 1e-12,
        "the gains encode the same pan: {from_gains} vs {expected}"
    );
    // And the old common-mode ripple is gone: the two gains sum to exactly the
    // point's gain, whatever the pitch.
    assert!((l + r - 1.0).abs() < 1e-12, "l + r = g, no pitch-dependent term: {}", l + r);
}

#[test]
fn a_positive_pan_is_the_right_ear() {
    Settings::init(48_000.0, 1024);
    for (pa, right) in [("1", true), ("-1", false), ("1/2", true)] {
        let src = format!("{{ f: 220, l: 1, g: 1, p: 0 }}\nmain = {{ Sine | Pa {pa} }}\n");
        let (nf, basis, mut defs) = match InputType::Language(&src)
            .make(RenderType::NfBasisAndTable, None)
            .expect("parses")
        {
            RenderReturn::NfBasisAndTable(nf, b, d) => (nf, b, d),
            _ => unreachable!(),
        };
        let renderables = nf_to_vec_renderable(&nf, &mut defs, &basis).expect("renderable");
        let op = renderables.iter().flatten().find(|op| op.f > 0.0).expect("the sounding op");
        let (l, r) = op.g;
        assert_eq!(r > l, right, "Pa {pa}: left {l}, right {r}");
    }
}
