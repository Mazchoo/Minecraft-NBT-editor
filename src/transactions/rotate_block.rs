use glam::IVec3;

use super::Transaction;
use crate::models::Face;
use crate::world::{BlockState, World};

/// Turns the block in one cell a quarter turn about the axis through one of
/// its faces, clockwise as seen looking at that face, by changing its
/// blockstate properties ([`BlockState::rotated`]).
pub struct RotateBlock {
    cell: IVec3,
    about: Face,
    /// The block before and after the turn, captured by `apply` for undo.
    turned: Option<(BlockState, BlockState)>,
}

impl RotateBlock {
    /// `about` is the clicked face of the block in `cell`.
    pub fn new(cell: IVec3, about: Face) -> Self {
        Self {
            cell,
            about,
            turned: None,
        }
    }
}

impl Transaction for RotateBlock {
    /// Does nothing and returns `false` when `cell` is empty or its block has
    /// no other state about that axis.
    fn apply(&mut self, world: &mut World) -> bool {
        let Some(before) = world.get(self.cell).cloned() else {
            return false;
        };
        let Some(after) = before.rotated(self.about) else {
            return false;
        };
        world.remove(self.cell);
        world.place(self.cell, &after);
        self.turned = Some((before, after));
        true
    }

    /// Puts the block back as it was. Left alone if the cell no longer holds
    /// the turned block.
    fn undo(&self, world: &mut World) {
        if let Some((before, after)) = &self.turned
            && world.get(self.cell) == Some(after)
        {
            world.remove(self.cell);
            world.place(self.cell, before);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::{AXIS_PROPERTY, FACING_PROPERTY};
    use crate::transactions::History;
    use crate::transactions::testing::{assert_reversible, snapshot};

    fn state(id: &str, property: &str, value: &str) -> BlockState {
        let mut state = BlockState::default_of(id);
        state.properties.insert(property.into(), value.into());
        state
    }

    #[test]
    fn turning_about_every_face_is_reversible() {
        for about in Face::ALL {
            let mut world = World::new();
            world.place(IVec3::ZERO, &state("end_rod", FACING_PROPERTY, "north"));
            world.place(IVec3::X, &state("oak_log", AXIS_PROPERTY, "y"));
            world.place(IVec3::Y, &BlockState::default_of("stone"));
            // Each block lies along one axis, so one of the two always turns.
            let cell = if matches!(about, Face::North | Face::South) {
                IVec3::X
            } else {
                IVec3::ZERO
            };
            assert_reversible(&mut world, RotateBlock::new(cell, about));
        }
    }

    #[test]
    fn sets_the_turned_state_and_reports_the_cell_changed() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &state("end_rod", FACING_PROPERTY, "north"));
        world.take_changes();
        assert!(RotateBlock::new(IVec3::ZERO, Face::Up).apply(&mut world));
        assert_eq!(
            world.get(IVec3::ZERO),
            Some(&state("end_rod", FACING_PROPERTY, "east"))
        );
        let crate::world::Changes::Cells(cells) = world.take_changes() else {
            panic!("only the turned cell changes");
        };
        assert!(!cells.is_empty() && cells.iter().all(|cell| *cell == IVec3::ZERO));
    }

    #[test]
    fn empty_cell_or_block_without_orientation_changes_nothing() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &BlockState::default_of("stone"));
        let before = snapshot(&world);
        assert!(!RotateBlock::new(IVec3::ZERO, Face::Up).apply(&mut world));
        assert!(!RotateBlock::new(IVec3::X, Face::Up).apply(&mut world));
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn four_turns_undo_one_at_a_time() {
        let mut world = World::new();
        let mut history = History::new(10);
        let start = state("end_rod", FACING_PROPERTY, "north");
        world.place(IVec3::ZERO, &start);
        let mut seen = vec![snapshot(&world)];
        for _ in 0..4 {
            assert!(history.execute(
                &mut world,
                RotateBlock::new(IVec3::ZERO, Face::Up)
            ));
            seen.push(snapshot(&world));
        }
        assert_eq!(world.get(IVec3::ZERO), Some(&start));
        for expected in seen.iter().rev().skip(1) {
            assert!(history.undo(&mut world));
            assert_eq!(&snapshot(&world), expected);
        }
    }

    #[test]
    fn undo_leaves_a_block_changed_since() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &state("end_rod", FACING_PROPERTY, "north"));
        let mut turn = RotateBlock::new(IVec3::ZERO, Face::Up);
        turn.apply(&mut world);
        world.remove(IVec3::ZERO);
        world.place(IVec3::ZERO, &BlockState::default_of("dirt"));
        turn.undo(&mut world);
        assert_eq!(
            world.get(IVec3::ZERO),
            Some(&BlockState::default_of("dirt"))
        );
    }
}
