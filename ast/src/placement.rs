use crate::modulation::ModParam;
use serde::{Deserialize, Serialize};

/// LEGACY. `At { x: 1/2, y: 0, z: 2 }` is `Xa 1/2 | Ya 0 | Za 1 | Binaural`:
/// position is three slots on the point with the offset law, and `Binaural`
/// is the marker that renders them for a head. `z` here is ABSOLUTE, as it
/// always was, so it becomes an offset from the reference distance of 1.
/// Still parses; nothing prints it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize, Default)]
pub struct Placement {
    pub x: Option<ModParam>,
    pub y: Option<ModParam>,
    pub z: Option<ModParam>,
}
