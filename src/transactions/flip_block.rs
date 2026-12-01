use glam::IVec3;

use super::Transaction;
use crate::models::Face;
use crate::world::{BlockState, World};

/// Mirrors the block in one cell across the plane through its centre
/// parallel to one of its faces, so that face and its opposite swap, by
/// changing its blockstate properties ([`BlockState::flipped`]).
pub struct FlipBlock {
    cell: IVec3,
    across: Face,
    /// The block before and after the flip, captured by `apply` for undo.
    flipped: Option<(BlockState, BlockState)>,
}

impl FlipBlock {
    /// `across` is the clicked face of the block in `cell`.
    pub fn new(cell: IVec3, across: Face) -> Self {
        Self {
            cell,
            across,
            flipped: None,
        }
    }
}

impl Transaction for FlipBlock {
    /// Does nothing and returns `false` when `cell` is empty or its block
    /// has no flipped state across that face.
    fn apply(&mut self, world: &mut World) -> bool {
        let Some(before) = world.get(self.cell).cloned() else {
            return false;
        };
        let Some(after) = before.flipped(self.across) else {
            return false;
        };
        world.remove(self.cell);
        world.place(self.cell, &after);
        self.flipped = Some((before, after));
        true
    }

    /// Puts the block back as it was. Left alone if the cell no longer holds
    /// the flipped block.
    fn undo(&self, world: &mut World) {
        if let Some((before, after)) = &self.flipped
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
    use crate::constants::FACING_PROPERTY;
    use crate::transactions::History;
    use crate::transactions::testing::{assert_reversible, snapshot};

    fn state(id: &str, pairs: &[(&str, &str)]) -> BlockState {
        let mut state = BlockState::default_of(id);
        for (name, value) in pairs {
            state.properties.insert((*name).into(), (*value).into());
        }
        state
    }

    fn stairs() -> BlockState {
        state(
            "oak_stairs",
            &[
                (FACING_PROPERTY, "north"),
                ("half", "bottom"),
                ("shape", "outer_left"),
            ],
        )
    }

    #[test]
    fn flipping_across_every_face_is_reversible() {
        for across in Face::ALL {
            let mut world = World::new();
            world.place(IVec3::ZERO, &stairs());
            world.place(IVec3::Y, &BlockState::default_of("stone"));
            assert_reversible(&mut world, FlipBlock::new(IVec3::ZERO, across));
        }
    }

    #[test]
    fn sets_the_flipped_state_and_reports_the_cell_changed() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &stairs());
        world.take_changes();
        assert!(FlipBlock::new(IVec3::ZERO, Face::Up).apply(&mut world));
        assert_eq!(
            world.get(IVec3::ZERO),
            Some(&state(
                "oak_stairs",
                &[
                    (FACING_PROPERTY, "north"),
                    ("half", "top"),
                    ("shape", "outer_left"),
                ],
            ))
        );
        let crate::world::Changes::Cells(cells) = world.take_changes() else {
            panic!("only the flipped cell changes");
        };
        assert!(!cells.is_empty() && cells.iter().all(|cell| *cell == IVec3::ZERO));
    }

    #[test]
    fn empty_cell_or_symmetric_block_changes_nothing() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &BlockState::default_of("stone"));
        let before = snapshot(&world);
        assert!(!FlipBlock::new(IVec3::ZERO, Face::Up).apply(&mut world));
        assert!(!FlipBlock::new(IVec3::X, Face::Up).apply(&mut world));
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn flips_undo_one_at_a_time() {
        let mut world = World::new();
        let mut history = History::new(10);
        world.place(IVec3::ZERO, &stairs());
        let mut seen = vec![snapshot(&world)];
        for across in [Face::Up, Face::North, Face::East] {
            assert!(history.execute(&mut world, FlipBlock::new(IVec3::ZERO, across)));
            seen.push(snapshot(&world));
        }
        for expected in seen.iter().rev().skip(1) {
            assert!(history.undo(&mut world));
            assert_eq!(&snapshot(&world), expected);
        }
    }

    #[test]
    fn undo_leaves_a_block_changed_since() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &stairs());
        let mut flip = FlipBlock::new(IVec3::ZERO, Face::Up);
        flip.apply(&mut world);
        world.remove(IVec3::ZERO);
        world.place(IVec3::ZERO, &BlockState::default_of("dirt"));
        flip.undo(&mut world);
        assert_eq!(
            world.get(IVec3::ZERO),
            Some(&BlockState::default_of("dirt"))
        );
    }
}
