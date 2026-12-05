//! Recognises fences by their blockstate properties rather than their name.

use std::collections::BTreeMap;

use crate::variants_constants::{
    DOWN_PROPERTY, FALSE_VALUE, SIDE_PROPERTIES, TRUE_VALUE, UP_PROPERTY,
};

/// Whether `properties` are those of a fence: a boolean for each of the four
/// sides and none for above or below. Glass panes and iron bars join their
/// neighbours the same way and count as fences. Walls give their sides a
/// height instead, and vines, fire and chorus plants also join upwards or
/// downwards.
pub fn has_fence_structure(properties: &BTreeMap<String, String>) -> bool {
    !properties.contains_key(UP_PROPERTY)
        && !properties.contains_key(DOWN_PROPERTY)
        && SIDE_PROPERTIES.iter().all(|side| {
            properties
                .get(*side)
                .is_some_and(|value| value == TRUE_VALUE || value == FALSE_VALUE)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn properties(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn fences_are_recognised_however_they_are_joined() {
        assert!(has_fence_structure(&properties(&[
            ("north", "false"),
            ("east", "false"),
            ("south", "false"),
            ("west", "false"),
        ])));
        assert!(has_fence_structure(&properties(&[
            ("north", "true"),
            ("east", "false"),
            ("south", "true"),
            ("west", "false"),
            ("waterlogged", "false"),
        ])));
    }

    #[test]
    fn walls_vines_and_plain_blocks_are_not_fences() {
        assert!(!has_fence_structure(&properties(&[
            ("north", "low"),
            ("east", "none"),
            ("south", "tall"),
            ("west", "none"),
            ("up", "true"),
        ])));
        assert!(!has_fence_structure(&properties(&[
            ("north", "true"),
            ("east", "false"),
            ("south", "false"),
            ("west", "false"),
            ("up", "false"),
        ])));
        assert!(!has_fence_structure(&properties(&[
            ("north", "true"),
            ("south", "true"),
        ])));
        assert!(!has_fence_structure(&properties(&[("facing", "north")])));
        assert!(!has_fence_structure(&BTreeMap::new()));
    }
}
