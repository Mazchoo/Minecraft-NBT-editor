//! Recognises free-standing and ceiling-hung signs by the block tags their
//! jar puts them in rather than their name.
//!
//! A sign's blockstate file lists one state with no properties, and its
//! model holds a `particle` texture and no geometry, as a chest's and a
//! banner's do. What says it is a sign is its jar's tags: vanilla lists its
//! signs in them, and a mod adds its own to the same ones.

use std::collections::BTreeSet;

use crate::constants::{CEILING_HANGING_SIGNS_TAG, STANDING_SIGNS_TAG};

/// Whether `tags`, the tags a block is in, are those of a sign standing on a
/// post, which its `rotation` turns.
pub fn has_sign_structure(tags: &BTreeSet<String>) -> bool {
    tags.contains(STANDING_SIGNS_TAG)
}

/// Whether `tags` are those of a sign hanging on chains below a ceiling,
/// which its `rotation` turns.
pub fn has_hanging_sign_structure(tags: &BTreeSet<String>) -> bool {
    tags.contains(CEILING_HANGING_SIGNS_TAG)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn standing_and_hanging_signs_are_told_apart_by_their_tags() {
        let standing = tags(&[
            "minecraft:all_signs",
            "minecraft:signs",
            "minecraft:standing_signs",
        ]);
        assert!(has_sign_structure(&standing));
        assert!(!has_hanging_sign_structure(&standing));
        let hanging = tags(&["minecraft:all_signs", "minecraft:ceiling_hanging_signs"]);
        assert!(has_hanging_sign_structure(&hanging));
        assert!(!has_sign_structure(&hanging));
    }

    #[test]
    fn wall_signs_and_other_blocks_are_not_standing_signs() {
        for other in [
            tags(&["minecraft:signs", "minecraft:wall_signs"]),
            tags(&["minecraft:wall_hanging_signs"]),
            tags(&["cobblemon:standing_signs"]),
            tags(&["minecraft:banners"]),
            tags(&[]),
        ] {
            assert!(!has_sign_structure(&other), "{other:?}");
            assert!(!has_hanging_sign_structure(&other), "{other:?}");
        }
    }
}
