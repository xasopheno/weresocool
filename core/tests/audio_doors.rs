//! The doors into the audio grammar: the front door runs the front end
//! first, the raw door does not, and on plain audio they are the same door.

use weresocool_core::generation::{RenderReturn, RenderType};
use weresocool_core::interpretable::{
    make_already_preprocessed, make_with_recordings, InputType, Interpretable,
};

const PLAIN: &str = "{ f: 220, l: 1, g: 1, p: 0 }\nmain = { Seq [Fm 1, Fm 3/2 | Lm 2] }\n";
const WITH_A_LIGHT: &str =
    "{ f: 220, l: 1, g: 1, p: 0 }\nlight sun = { gain: 1.0 }\nmain = { Seq [Fm 1, Fm 3/2 | Lm 2] }\n";

fn normal_form(made: RenderReturn) -> weresocool_ast::NormalForm {
    match made {
        RenderReturn::NfBasisAndTable(nf, _, _) => nf,
        _ => panic!("asked for a normal form"),
    }
}

fn no_recordings() -> weresocool_ast::RecordingRegistry {
    weresocool_ast::RecordingRegistry::new()
}

#[test]
fn on_plain_audio_the_front_door_and_the_raw_door_agree() {
    let front = InputType::Language(PLAIN).make(RenderType::NfBasisAndTable, None).unwrap();
    let raw = make_already_preprocessed(
        &InputType::Language(PLAIN),
        RenderType::NfBasisAndTable,
        None,
        no_recordings(),
    )
    .unwrap();
    assert_eq!(normal_form(front), normal_form(raw));
}

#[test]
fn the_front_door_takes_the_visual_defs_out_and_the_raw_door_does_not() {
    let front = InputType::Language(WITH_A_LIGHT).make(RenderType::NfBasisAndTable, None).unwrap();
    let plain = InputType::Language(PLAIN).make(RenderType::NfBasisAndTable, None).unwrap();
    assert_eq!(normal_form(front), normal_form(plain));

    let raw = make_already_preprocessed(
        &InputType::Language(WITH_A_LIGHT),
        RenderType::NfBasisAndTable,
        None,
        no_recordings(),
    );
    assert!(raw.is_err(), "the grammar has no rule for `light`");
}

#[test]
fn the_name_hosts_call_is_the_raw_door() {
    let old_name = make_with_recordings(
        &InputType::Language(WITH_A_LIGHT),
        RenderType::NfBasisAndTable,
        None,
        no_recordings(),
    );
    assert!(old_name.is_err());
}
