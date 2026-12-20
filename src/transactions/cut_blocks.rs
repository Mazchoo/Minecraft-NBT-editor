use glam::IVec3;

use super::Transaction;
use crate::world::{BlockState, World};

/// Removes the block in every occupied cell of a set of cells: the selection
/// being cut.
pub struct CutBlocks {
    cells: Vec<IVec3>,
    /// The cells `apply` emptied and the block each held, for undo.
    removed: Vec<(IVec3, BlockState)>,
}

impl CutBlocks {
    pub fn new(cells: Vec<IVec3>) -> Self {
        Self {
            cells,
            removed: Vec::new(),
        }
    }
}

impl Transaction for CutBlocks {
    /// Returns `false` when every cell is empty.
    fn apply(&mut self, world: &mut World) -> bool {
        self.removed.clear();
        for &cell in &self.cells {
            if let Some(state) = world.get(cell).cloned() {
                world.remove(cell);
                self.removed.push((cell, state));
            }
        }
        !self.removed.is_empty()
    }

    /// Puts the removed blocks back. A cell that has since been filled is
    /// left alone.
    fn undo(&self, world: &mut World) {
        for (cell, state) in &self.removed {
            world.place(*cell, state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transactions::History;
    use crate::transactions::testing::{assert_reversible, snapshot};

    fn state(id: &str) -> BlockState {
        BlockState::default_of(id)
    }

    fn world() -> World {
        let mut world = World::new();
        world.place(IVec3::ZERO, &state("stone"));
        world.place(IVec3::X, &state("dirt"));
        world.place(IVec3::new(1, 2, -1), &state("glass"));
        world
    }

    #[test]
    fn removing_blocks_is_reversible() {
        let mut world = world();
        assert_reversible(
            &mut world,
            CutBlocks::new(vec![IVec3::ZERO, IVec3::new(1, 2, -1)]),
        );
    }

    #[test]
    fn only_the_given_cells_are_emptied() {
        let mut world = world();
        // One of the cells is empty already.
        let mut remove = CutBlocks::new(vec![IVec3::ZERO, IVec3::Y, IVec3::new(1, 2, -1)]);
        assert!(remove.apply(&mut world));
        assert_eq!(world.blocks().count(), 1);
        assert_eq!(world.get(IVec3::X), Some(&state("dirt")));
    }

    #[test]
    fn removing_from_empty_cells_changes_nothing() {
        let mut world = world();
        let before = snapshot(&world);
        assert!(!CutBlocks::new(vec![IVec3::Y, IVec3::Z]).apply(&mut world));
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn the_whole_removal_is_one_undo_step() {
        let mut world = world();
        let before = snapshot(&world);
        let mut history = History::new(10);
        assert!(history.execute(&mut world, CutBlocks::new(vec![IVec3::ZERO, IVec3::X])));
        assert_eq!(world.blocks().count(), 1);
        assert!(history.undo(&mut world));
        assert_eq!(snapshot(&world), before);
        assert!(!history.undo(&mut world));
    }

    #[test]
    fn undo_leaves_a_block_placed_since() {
        let mut world = world();
        let mut remove = CutBlocks::new(vec![IVec3::ZERO, IVec3::X]);
        remove.apply(&mut world);
        world.place(IVec3::ZERO, &state("oak_planks"));
        remove.undo(&mut world);
        assert_eq!(world.get(IVec3::ZERO), Some(&state("oak_planks")));
        assert_eq!(world.get(IVec3::X), Some(&state("dirt")));
    }
}
