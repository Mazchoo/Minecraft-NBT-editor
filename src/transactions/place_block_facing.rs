use glam::IVec3;

use super::{PlaceBlock, Transaction};
use crate::models::Face;
use crate::models::has_stairs_structure::has_stairs_structure;
use crate::variants_constants::{AXIS_PROPERTY, FACING_PROPERTY};
use crate::world::{BlockState, World};

/// Places one block in an empty cell with its bottom facing the block it was
/// placed against. A block with an `axis` property (logs, pillars) lies along
/// the axis through the clicked face. A stair takes the shape that sits in
/// the clicked part of the cell ([`BlockState::stairs_in`]), and is placed
/// unchanged when that part is the middle of the face. A fence is joined
/// to sit in the clicked part the same way ([`BlockState::fence_in`]): a
/// post in the middle of the face, a post with one arm towards an edge, two
/// arms around a corner. A wall is joined by the same parts
/// ([`BlockState::wall_in`]), its arms tall. Any other block has `facing` set to the clicked face, so it points away from it. Undo is the
/// same as for [`PlaceBlock`].
pub struct PlaceBlockFacing {
    placement: PlaceBlock,
}

impl PlaceBlockFacing {
    /// `state` is the palette entry to put in `cell`; `facing` is the face of
    /// the neighbouring block that `cell` sits against; `part` is the part
    /// of `cell` that was clicked ([`FaceHit::placement_part`]).
    ///
    /// [`FaceHit::placement_part`]: crate::viewport::raycast::FaceHit::placement_part
    pub fn new(cell: IVec3, mut state: BlockState, facing: Face, part: IVec3) -> Self {
        if has_stairs_structure(&state.properties) {
            if let Some(shaped) = state.stairs_in(part) {
                state = shaped;
            }
        } else if let Some(joined) = state.fence_in(part).or_else(|| state.wall_in(part)) {
            state = joined;
        } else if state.properties.contains_key(AXIS_PROPERTY) {
            state
                .properties
                .insert(AXIS_PROPERTY.to_owned(), facing.axis_name().to_owned());
        } else {
            state
                .properties
                .insert(FACING_PROPERTY.to_owned(), facing.name().to_owned());
        }
        Self {
            placement: PlaceBlock::new(cell, state),
        }
    }
}

impl Transaction for PlaceBlockFacing {
    /// Does nothing and returns `false` when `cell` is already occupied.
    fn apply(&mut self, world: &mut World) -> bool {
        self.placement.apply(world)
    }

    fn undo(&self, world: &mut World) {
        self.placement.undo(world);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transactions::testing::assert_reversible;

    fn state(id: &str) -> BlockState {
        BlockState::default_of(id)
    }

    #[test]
    fn sets_facing_to_the_clicked_face() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &state("stone"));
        PlaceBlockFacing::new(IVec3::X, state("end_rod"), Face::East, IVec3::ZERO)
            .apply(&mut world);
        let placed = world.get(IVec3::X).unwrap();
        assert_eq!(placed.name, "minecraft:end_rod");
        assert_eq!(
            placed.properties.get(FACING_PROPERTY).map(String::as_str),
            Some("east")
        );
    }

    #[test]
    fn log_lies_along_the_axis_through_the_clicked_face() {
        for (face, axis) in [
            (Face::Down, "y"),
            (Face::Up, "y"),
            (Face::North, "z"),
            (Face::South, "z"),
            (Face::West, "x"),
            (Face::East, "x"),
        ] {
            let mut log = state("oak_log");
            log.properties
                .insert(AXIS_PROPERTY.to_owned(), "y".to_owned());
            let mut world = World::new();
            PlaceBlockFacing::new(IVec3::ZERO, log, face, IVec3::ZERO).apply(&mut world);
            let placed = world.get(IVec3::ZERO).unwrap();
            assert_eq!(
                placed.properties.get(AXIS_PROPERTY).map(String::as_str),
                Some(axis)
            );
            assert!(!placed.properties.contains_key(FACING_PROPERTY));
        }
    }

    #[test]
    fn replaces_a_facing_already_on_the_state() {
        let mut selected = state("end_rod");
        selected
            .properties
            .insert(FACING_PROPERTY.to_owned(), "north".to_owned());
        let mut world = World::new();
        PlaceBlockFacing::new(IVec3::ZERO, selected, Face::Down, IVec3::ZERO).apply(&mut world);
        assert_eq!(
            world
                .get(IVec3::ZERO)
                .unwrap()
                .properties
                .get(FACING_PROPERTY),
            Some(&"down".to_owned())
        );
    }

    fn stairs() -> BlockState {
        BlockState::new(
            "oak_stairs",
            [("facing", "east"), ("half", "top"), ("shape", "inner_left")]
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .into(),
        )
    }

    #[test]
    fn a_stair_takes_the_shape_of_the_clicked_part() {
        let mut world = World::new();
        let part = IVec3::new(-1, -1, 0);
        assert_reversible(
            &mut world,
            PlaceBlockFacing::new(IVec3::ZERO, stairs(), Face::Up, part),
        );
        PlaceBlockFacing::new(IVec3::ZERO, stairs(), Face::Up, part).apply(&mut world);
        assert_eq!(world.get(IVec3::ZERO), stairs().stairs_in(part).as_ref());
        assert_ne!(world.get(IVec3::ZERO), Some(&stairs()));
    }

    #[test]
    fn a_stair_clicked_in_the_middle_of_a_face_is_placed_unchanged() {
        let mut world = World::new();
        PlaceBlockFacing::new(IVec3::ZERO, stairs(), Face::Up, IVec3::NEG_Y).apply(&mut world);
        assert_eq!(world.get(IVec3::ZERO), Some(&stairs()));
    }

    #[test]
    fn a_fence_is_joined_by_the_clicked_part_and_gains_no_facing() {
        let fence = BlockState::new(
            "oak_fence",
            ["north", "east", "south", "west"]
                .map(|side| (side.to_owned(), "true".to_owned()))
                .into(),
        );
        let mut world = World::new();
        let part = IVec3::new(1, -1, -1);
        assert_reversible(
            &mut world,
            PlaceBlockFacing::new(IVec3::ZERO, fence.clone(), Face::Up, part),
        );
        PlaceBlockFacing::new(IVec3::ZERO, fence.clone(), Face::Up, part).apply(&mut world);
        let placed = world.get(IVec3::ZERO).unwrap();
        assert_eq!(Some(placed), fence.fence_in(part).as_ref());
        let joined = |side: &str| placed.properties.get(side).map(String::as_str);
        assert_eq!(
            ["north", "east", "south", "west"].map(joined),
            [Some("true"), Some("true"), Some("false"), Some("false")]
        );
        assert!(!placed.properties.contains_key(FACING_PROPERTY));
    }

    #[test]
    fn a_wall_is_joined_by_the_clicked_part_and_gains_no_facing() {
        let wall = BlockState::new(
            "cobblestone_wall",
            ["north", "east", "south", "west"]
                .map(|side| (side.to_owned(), "low".to_owned()))
                .into_iter()
                .chain([("up".to_owned(), "false".to_owned())])
                .collect(),
        );
        let mut world = World::new();
        let part = IVec3::new(0, -1, -1);
        assert_reversible(
            &mut world,
            PlaceBlockFacing::new(IVec3::ZERO, wall.clone(), Face::Up, part),
        );
        PlaceBlockFacing::new(IVec3::ZERO, wall.clone(), Face::Up, part).apply(&mut world);
        let placed = world.get(IVec3::ZERO).unwrap();
        let value = |name: &str| placed.properties.get(name).map(String::as_str);
        assert_eq!(
            ["north", "east", "south", "west", "up"].map(value),
            [
                Some("tall"),
                Some("none"),
                Some("none"),
                Some("none"),
                Some("true")
            ]
        );
        assert!(!placed.properties.contains_key(FACING_PROPERTY));
    }

    #[test]
    fn placing_against_every_face_is_reversible() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &state("stone"));
        for face in Face::ALL {
            assert_reversible(
                &mut world,
                PlaceBlockFacing::new(face.offset(), state("end_rod"), face, IVec3::ZERO),
            );
        }
    }

    #[test]
    fn placing_in_occupied_cell_changes_nothing() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &state("stone"));
        assert!(
            !PlaceBlockFacing::new(IVec3::ZERO, state("end_rod"), Face::Up, IVec3::ZERO)
                .apply(&mut world)
        );
        assert_eq!(world.get(IVec3::ZERO), Some(&state("stone")));
    }

    #[test]
    fn undo_leaves_the_block_unfaced_by_another_edit() {
        let mut world = World::new();
        let mut placement =
            PlaceBlockFacing::new(IVec3::ZERO, state("end_rod"), Face::West, IVec3::ZERO);
        placement.apply(&mut world);
        world.remove(IVec3::ZERO);
        world.place(IVec3::ZERO, &state("end_rod"));
        placement.undo(&mut world);
        assert_eq!(world.get(IVec3::ZERO), Some(&state("end_rod")));
    }
}
