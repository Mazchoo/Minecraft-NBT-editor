//! Recognises signs fixed to a wall by the block tags their jar puts them in
//! rather than their name. See [`super::has_sign_structure`] for why the
//! tags are what tells.

use std::collections::BTreeSet;

use crate::constants::{WALL_HANGING_SIGNS_TAG, WALL_SIGNS_TAG};

/// Whether `tags`, the tags a block is in, are those of a sign flat against
/// a wall, which its `facing` turns.
pub fn has_wall_sign_structure(tags: &BTreeSet<String>) -> bool {
    tags.contains(WALL_SIGNS_TAG)
}

/// Whether `tags` are those of a sign hanging on chains below a bar that
/// juts from a wall, which its `facing` turns.
pub fn has_wall_hanging_sign_structure(tags: &BTreeSet<String>) -> bool {
    tags.contains(WALL_HANGING_SIGNS_TAG)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn wall_signs_and_wall_hanging_signs_are_told_apart_by_their_tags() {
        let wall = tags(&[
            "minecraft:all_signs",
            "minecraft:signs",
            "minecraft:wall_signs",
        ]);
        assert!(has_wall_sign_structure(&wall));
        assert!(!has_wall_hanging_sign_structure(&wall));
        let hanging = tags(&[
            "minecraft:all_hanging_signs",
            "minecraft:wall_hanging_signs",
        ]);
        assert!(has_wall_hanging_sign_structure(&hanging));
        assert!(!has_wall_sign_structure(&hanging));
    }

    #[test]
    fn standing_signs_and_other_blocks_are_not_wall_signs() {
        for other in [
            tags(&["minecraft:signs", "minecraft:standing_signs"]),
            tags(&["minecraft:ceiling_hanging_signs"]),
            tags(&["cobblemon:wall_signs"]),
            tags(&["minecraft:walls"]),
            tags(&[]),
        ] {
            assert!(!has_wall_sign_structure(&other), "{other:?}");
            assert!(!has_wall_hanging_sign_structure(&other), "{other:?}");
        }
    }
}
