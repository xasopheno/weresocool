#[macro_use]
extern crate serde;
pub mod ast;
pub mod color;
pub mod control;
pub mod datagen;
pub mod drum_presets;
pub mod drums;
pub mod effect_block;
pub mod effects;
pub mod fn_expr;
pub mod modulation;
pub mod nameset;
pub mod operations;
pub mod placement;
pub mod rand_ctx;
pub mod term;
pub mod value;
pub use crate::{
    ast::{
        ClapParams, CowbellParams, CrashParams, Distortion, ExtOp, ExtOp::*, FmOscDef, FunDef,
        HiHatParams, KickParams, Op, Op::*, OscType, RideParams, RimshotParams, ShakerParams,
        SnareParams, TomParams, ASR, DrumArg, DrumArgs, DrumWaves,
    },
    color::{
        CssOrHex, Color, ColorMap, ColorSet, ColorSets, ColorValue, GradientColor, GenColor,
        RandColor, RandColorSet,
    },
    datagen::{Axis, Scale},
    effects::{PluginParams, ResonatorParams, CombParams, CrushParams, DelayParams, DriveParams, DriveShape, EffectDef, FilterMode, ModeSet, FilterParams, GrainParams, Const, KnobTerm, Later, LaterKind, Lfo, LfoClock, LfoCtl, LfoShape, LimitParams, LoopParams, ModParam, ModTarget, Placement, Term as ModTerm, Value, VoiceBody, Wave, WaveCtl, ReverbParams, RoomParams, RingParams},
    nameset::{Groups, NameSet},
    operations::{
        helpers::{handle_id_error, join_sequence},
        substitute::substitute_operations,
        GetLengthRatio, NormalForm, Normalize, PointOp, Substitute,
        Defs, RecordingRegistry, Span, SpanMap, Values,
        Ext, ExtensionPayload, MidiExt, VisualExt,
    },
    term::Term,
};
