//! Recognises stairs by their blockstate properties rather than their name.

use std::collections::BTreeMap;

use crate::variants_constants::{FACING_PROPERTY, HALF_PROPERTY, SHAPE_PROPERTY, STAIR_SHAPES};

/// Whether `properties` are those of a stair: a facing, a half and one of the
/// stair shapes. Rails share the shape property but none of its stair values,
/// and trapdoors have a facing and a half but no shape.
pub fn has_stairs_structure(properties: &BTreeMap<String, String>) -> bool {
    properties.contains_key(FACING_PROPERTY)
        && properties.contains_key(HALF_PROPERTY)
        && properties
            .get(SHAPE_PROPERTY)
            .is_some_and(|shape| STAIR_SHAPES.contains(&shape.as_str()))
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
    fn stairs_of_every_shape_are_recognised() {
        for shape in STAIR_SHAPES {
            assert!(has_stairs_structure(&properties(&[
                ("facing", "north"),
                ("half", "bottom"),
                ("shape", shape),
                ("waterlogged", "false"),
            ])));
        }
    }

    #[test]
    fn rails_trapdoors_and_plain_blocks_are_not_stairs() {
        assert!(!has_stairs_structure(&properties(&[(
            "shape",
            "north_south"
        )])));
        assert!(!has_stairs_structure(&properties(&[
            ("facing", "north"),
            ("half", "top"),
            ("open", "false"),
        ])));
        assert!(!has_stairs_structure(&properties(&[("shape", "straight")])));
        assert!(!has_stairs_structure(&BTreeMap::new()));
    }
}
