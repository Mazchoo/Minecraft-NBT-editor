//! Recognises walls by their blockstate properties rather than their name.

use std::collections::BTreeMap;

use crate::variants_constants::{
    DOWN_PROPERTY, FALSE_VALUE, SIDE_PROPERTIES, TRUE_VALUE, UP_PROPERTY, WALL_HEIGHTS,
};

/// Whether `properties` are those of a wall: a height for each of the four
/// sides, a boolean raising the post and nothing joining it downwards. Fences
/// give their sides a boolean and have no post of their own, and vines and
/// fire have an `up` but boolean sides.
pub fn has_wall_structure(properties: &BTreeMap<String, String>) -> bool {
    !properties.contains_key(DOWN_PROPERTY)
        && properties
            .get(UP_PROPERTY)
            .is_some_and(|value| value == TRUE_VALUE || value == FALSE_VALUE)
        && SIDE_PROPERTIES.iter().all(|side| {
            properties
                .get(*side)
                .is_some_and(|value| WALL_HEIGHTS.contains(&value.as_str()))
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
    fn walls_are_recognised_however_they_are_joined() {
        assert!(has_wall_structure(&properties(&[
            ("north", "none"),
            ("east", "none"),
            ("south", "none"),
            ("west", "none"),
            ("up", "true"),
        ])));
        assert!(has_wall_structure(&properties(&[
            ("north", "low"),
            ("east", "none"),
            ("south", "tall"),
            ("west", "none"),
            ("up", "false"),
            ("waterlogged", "false"),
        ])));
    }

    #[test]
    fn fences_vines_and_plain_blocks_are_not_walls() {
        assert!(!has_wall_structure(&properties(&[
            ("north", "true"),
            ("east", "false"),
            ("south", "false"),
            ("west", "false"),
        ])));
        assert!(!has_wall_structure(&properties(&[
            ("north", "true"),
            ("east", "false"),
            ("south", "false"),
            ("west", "false"),
            ("up", "false"),
        ])));
        // Sides with heights but no post of its own.
        assert!(!has_wall_structure(&properties(&[
            ("north", "low"),
            ("east", "none"),
            ("south", "tall"),
            ("west", "none"),
        ])));
        assert!(!has_wall_structure(&properties(&[
            ("north", "low"),
            ("south", "low"),
            ("up", "true"),
        ])));
        assert!(!has_wall_structure(&BTreeMap::new()));
    }
}
