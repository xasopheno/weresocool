//! A note's release belongs in the same space as the note.
//!
//! `create_render_ops` appends a silent pad op so the last note can ring out.
//! That pad carried the previous op's FILTERS forward but not its bus chain,
//! so the release left the effects and landed dry on the master. It was
//! invisible until a limiter went on: the note obeyed the ceiling and the
//! note's own tail sailed over it.

use weresocool_core::generation::parsed_to_render::render_from_voices;
use weresocool_core::generation::{RenderReturn, RenderType};
use weresocool_core::interpretable::{InputType, Interpretable};
use weresocool_instrument::renderable::{nf_to_vec_renderable, RenderOp};
use weresocool_instrument::renderables_to_render_voices;
use weresocool_shared::Settings;

fn ops(src: &str) -> Vec<Vec<RenderOp>> {
    Settings::init(48_000.0, 1024);
    let (nf, basis, mut defs) = match InputType::Language(src)
        .make(RenderType::NfBasisAndTable, None)
        .expect("parses")
    {
        RenderReturn::NfBasisAndTable(nf, b, d) => (nf, b, d),
        _ => unreachable!(),
    };
    nf_to_vec_renderable(&nf, &mut defs, &basis).expect("renderable")
}

fn peak(src: &str) -> f64 {
    let out = render_from_voices(renderables_to_render_voices(ops(src)));
    out.l_buffer
        .iter()
        .chain(out.r_buffer.iter())
        .fold(0.0f64, |a, x| a.max(x.abs()))
}

const HOT: &str = "{ f: 110, l: 1/4, g: 1, p: 0 }\nmain = { Sine | Gm 3 | Lm 8 | Limit { gain: 1, ceiling: 1/4 } }\n";

#[test]
fn the_pad_op_inherits_the_chain_it_is_releasing() {
    let voices = ops(HOT);
    let last = voices[0].last().expect("a pad op");
    assert!(
        !last.effects.is_empty(),
        "the release op left the bus chain behind: {:?}",
        last.effects
    );
    let first = &voices[0][0];
    assert_eq!(
        first.effects.iter().map(|f| f.id).collect::<Vec<_>>(),
        last.effects.iter().map(|f| f.id).collect::<Vec<_>>(),
        "and it must be the SAME instance, not a second one"
    );
}

#[test]
fn a_ceiling_holds_over_the_whole_render() {
    // Gain 3 into a sine is well over full scale before the wall.
    assert!(peak(HOT) <= 0.25 + 1e-9, "peak {}", peak(HOT));
}

#[test]
fn the_ceiling_is_the_knob() {
    for (written, ceiling) in [("1/8", 0.125), ("1/2", 0.5), ("9/10", 0.9)] {
        let src = format!(
            "{{ f: 110, l: 1/4, g: 1, p: 0 }}\nmain = {{ Sine | Gm 3 | Lm 8 | Limit {{ gain: 1, ceiling: {written} }} }}\n"
        );
        let p = peak(&src);
        assert!(p <= ceiling + 1e-9, "ceiling {ceiling}: peak {p}");
        assert!(p > ceiling * 0.9, "and it actually reaches it: peak {p}");
    }
}
