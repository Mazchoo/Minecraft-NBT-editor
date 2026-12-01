use std::collections::BTreeMap;

use crate::constants::{
    AXIS_PROPERTY, DEFAULT_NAMESPACE, FACING_PROPERTY, ROTATION_PROPERTY, ROTATION_STEPS,
};
use crate::models::Face;

/// One entry of a structure's `palette`: the block's `Name` and `Properties`,
/// exactly as they are written to the NBT file.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockState {
    /// Namespaced block id, e.g. `minecraft:oak_log`.
    pub name: String,
    /// Blockstate properties, e.g. `axis` -> `x`. Empty for the block's
    /// default state, in which case the NBT entry has no `Properties` tag.
    pub properties: BTreeMap<String, String>,
}

impl BlockState {
    /// The default state of block `id`. An id without a namespace, such as a
    /// right-sidebar model stem, is taken to be in `minecraft`.
    #[cfg(test)]
    pub fn default_of(id: &str) -> Self {
        Self::new(id, BTreeMap::new())
    }

    /// The state of block `id` with `properties`. An id without a namespace
    /// is taken to be in `minecraft`.
    pub fn new(id: &str, properties: BTreeMap<String, String>) -> Self {
        let name = if id.contains(':') {
            id.to_owned()
        } else {
            format!("{DEFAULT_NAMESPACE}:{id}")
        };
        Self { name, properties }
    }

    /// This state turned about the axis through `about`, clockwise as seen
    /// looking at that face from outside: the next of the three quarter
    /// turns that its properties can express and that changes them. `None`
    /// when there is none.
    pub fn rotated(&self, about: Face) -> Option<Self> {
        (1..=3)
            .filter_map(|quarter_turns| turned(&self.properties, about, quarter_turns))
            .find(|properties| *properties != self.properties)
            .map(|properties| Self {
                name: self.name.clone(),
                properties,
            })
    }
}

/// `properties` after `quarter_turns` quarter turns about `about`. `facing`
/// and `axis` take the turned direction, `rotation` steps about the vertical
/// only, and properties named after a face move to the face they turn to.
/// `None` when one of those would land on a face the state has no property
/// for.
fn turned(
    properties: &BTreeMap<String, String>,
    about: Face,
    quarter_turns: u8,
) -> Option<BTreeMap<String, String>> {
    let turn = |face: Face| (0..quarter_turns).fold(face, |face, _| face.turned_about(about));
    let mut out = properties.clone();
    if let Some(face) = properties
        .get(FACING_PROPERTY)
        .and_then(|value| Face::from_name(value))
    {
        out.insert(FACING_PROPERTY.to_owned(), turn(face).name().to_owned());
    }
    if let Some(face) = properties
        .get(AXIS_PROPERTY)
        .and_then(|value| Face::from_axis_name(value))
    {
        out.insert(AXIS_PROPERTY.to_owned(), turn(face).axis_name().to_owned());
    }
    if let Some(step) = properties
        .get(ROTATION_PROPERTY)
        .and_then(|value| value.parse::<u8>().ok())
    {
        let quarter = ROTATION_STEPS / 4 * quarter_turns;
        let step = step % ROTATION_STEPS;
        let step = match about {
            Face::Up => step + quarter,
            Face::Down => step + ROTATION_STEPS - quarter,
            _ => step,
        };
        out.insert(
            ROTATION_PROPERTY.to_owned(),
            (step % ROTATION_STEPS).to_string(),
        );
    }
    for face in Face::ALL {
        if let Some(value) = properties.get(face.name()) {
            let target = turn(face).name();
            if !properties.contains_key(target) {
                return None;
            }
            out.insert(target.to_owned(), value.clone());
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_of_adds_the_minecraft_namespace_only_when_missing() {
        assert_eq!(BlockState::default_of("stone").name, "minecraft:stone");
        assert_eq!(
            BlockState::default_of("create:cogwheel").name,
            "create:cogwheel"
        );
        assert!(BlockState::default_of("stone").properties.is_empty());
    }

    fn props(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn state(pairs: &[(&str, &str)]) -> BlockState {
        BlockState::new("block", props(pairs))
    }

    #[test]
    fn facing_turns_clockwise_seen_from_the_clicked_face() {
        for (about, from, to) in [
            (Face::Up, "north", "east"),
            (Face::Up, "east", "south"),
            (Face::Down, "north", "west"),
            (Face::East, "up", "north"),
            (Face::East, "north", "down"),
            (Face::West, "up", "south"),
            (Face::South, "up", "east"),
            (Face::North, "up", "west"),
        ] {
            assert_eq!(
                state(&[("facing", from)]).rotated(about),
                Some(state(&[("facing", to)])),
                "{from} about {about:?}"
            );
        }
    }

    #[test]
    fn four_turns_return_to_the_start() {
        for about in Face::ALL {
            let start = state(&[("facing", "north"), ("axis", "x"), ("lit", "true")]);
            let mut turned = start.clone();
            for _ in 0..4 {
                turned = turned.rotated(about).unwrap_or(turned);
            }
            assert_eq!(turned, start);
        }
    }

    #[test]
    fn facing_along_the_turn_axis_does_not_change() {
        assert_eq!(state(&[("facing", "up")]).rotated(Face::Up), None);
        assert_eq!(state(&[("facing", "west")]).rotated(Face::East), None);
        assert_eq!(state(&[]).rotated(Face::Up), None);
    }

    #[test]
    fn axis_swaps_the_two_axes_across_the_turn() {
        assert_eq!(
            state(&[("axis", "x")]).rotated(Face::Up),
            Some(state(&[("axis", "z")]))
        );
        assert_eq!(
            state(&[("axis", "y")]).rotated(Face::North),
            Some(state(&[("axis", "x")]))
        );
        assert_eq!(state(&[("axis", "y")]).rotated(Face::Down), None);
    }

    #[test]
    fn other_properties_are_kept() {
        assert_eq!(
            state(&[("facing", "north"), ("waterlogged", "true")]).rotated(Face::Up),
            Some(state(&[("facing", "east"), ("waterlogged", "true")]))
        );
    }

    #[test]
    fn rotation_steps_about_the_vertical_only() {
        assert_eq!(
            state(&[("rotation", "14")]).rotated(Face::Up),
            Some(state(&[("rotation", "2")]))
        );
        assert_eq!(
            state(&[("rotation", "2")]).rotated(Face::Down),
            Some(state(&[("rotation", "14")]))
        );
        assert_eq!(state(&[("rotation", "2")]).rotated(Face::East), None);
    }

    #[test]
    fn side_properties_move_to_the_side_they_turn_to() {
        let fence = state(&[
            ("north", "true"),
            ("east", "false"),
            ("south", "false"),
            ("west", "false"),
        ]);
        let turned = fence.rotated(Face::Up).unwrap();
        assert_eq!(
            turned,
            state(&[
                ("north", "false"),
                ("east", "true"),
                ("south", "false"),
                ("west", "false"),
            ])
        );
        // A fence has no `up`, so about a horizontal axis only the half turn
        // exists.
        assert_eq!(
            fence.rotated(Face::East),
            Some(state(&[
                ("north", "false"),
                ("east", "false"),
                ("south", "true"),
                ("west", "false"),
            ]))
        );
    }

    #[test]
    fn a_side_with_no_property_to_turn_to_blocks_the_turn() {
        // No `down`, so nothing about a horizontal axis is expressible.
        let wall = state(&[("up", "true"), ("north", "low"), ("south", "none")]);
        assert_eq!(wall.rotated(Face::East), None);
        assert_eq!(
            wall.rotated(Face::Up),
            Some(state(&[
                ("up", "true"),
                ("north", "none"),
                ("south", "low")
            ]))
        );
    }
}
