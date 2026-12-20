//! Recognises rails by their blockstate properties rather than their name.

use std::collections::BTreeMap;

use crate::variants_constants::{RAIL_SHAPES, SHAPE_PROPERTY};

/// Whether `properties` are those of a rail: one of the rail shapes. Stairs
/// share the shape property but none of its rail values.
pub fn has_rail_structure(properties: &BTreeMap<String, String>) -> bool {
    properties
        .get(SHAPE_PROPERTY)
        .is_some_and(|shape| RAIL_SHAPES.contains(&shape.as_str()))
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
    fn rails_of_every_shape_are_recognised() {
        for shape in RAIL_SHAPES {
            assert!(has_rail_structure(&properties(&[
                ("shape", shape),
                ("waterlogged", "false"),
            ])));
            assert!(has_rail_structure(&properties(&[
                ("powered", "true"),
                ("shape", shape),
            ])));
        }
    }

    #[test]
    fn stairs_and_plain_blocks_are_not_rails() {
        assert!(!has_rail_structure(&properties(&[
            ("facing", "north"),
            ("half", "bottom"),
            ("shape", "straight"),
        ])));
        assert!(!has_rail_structure(&properties(&[("facing", "north")])));
        assert!(!has_rail_structure(&BTreeMap::new()));
    }
}
