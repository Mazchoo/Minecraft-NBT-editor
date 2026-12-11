//! Keys of the tags the editor adds to a structure file. Minecraft ignores
//! them.

/// List of exact editor states for the palette entries Minecraft could only
/// approximate.
pub const STRUCTURE_EDITOR_STATES_TAG: &str = "nbt_editor_states";

/// In each of those states: the palette position it goes back into.
pub const EDITOR_STATE_PALETTE_INDEX_TAG: &str = "palette_index";

/// How far the structure was moved up each axis to start at zero.
pub const STRUCTURE_EDITOR_OFFSET_TAG: &str = "nbt_editor_offset";
