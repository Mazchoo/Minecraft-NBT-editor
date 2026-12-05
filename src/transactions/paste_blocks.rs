use glam::IVec3;

use super::Transaction;
use crate::world::{BlockState, World};

/// Places a copied selection: each of its blocks in its own cell, where that
/// cell is empty.
pub struct PasteBlocks {
    blocks: Vec<(IVec3, BlockState)>,
    /// Indices into `blocks` of the ones `apply` placed, for undo.
    placed: Vec<usize>,
}

impl PasteBlocks {
    /// `blocks` are the cells to paste into and the block state for each.
    pub fn new(blocks: Vec<(IVec3, BlockState)>) -> Self {
        Self {
            blocks,
            placed: Vec::new(),
        }
    }
}

impl Transaction for PasteBlocks {
    /// Occupied cells are left as they are. Returns `false` when every cell
    /// pasted into is occupied.
    fn apply(&mut self, world: &mut World) -> bool {
        self.placed.clear();
        for (index, (cell, state)) in self.blocks.iter().enumerate() {
            if world.place(*cell, state) {
                self.placed.push(index);
            }
        }
        !self.placed.is_empty()
    }

    /// Removes the pasted blocks. A cell that no longer holds its block is
    /// left alone.
    fn undo(&self, world: &mut World) {
        for &index in &self.placed {
            let (cell, state) = &self.blocks[index];
            if world.get(*cell) == Some(state) {
                world.remove(*cell);
            }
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

    fn blocks() -> Vec<(IVec3, BlockState)> {
        vec![
            (IVec3::new(0, 0, 0), state("stone")),
            (IVec3::new(1, 0, 0), state("dirt")),
            (IVec3::new(1, 2, -1), state("stone")),
        ]
    }

    #[test]
    fn pasting_is_reversible() {
        let mut world = World::new();
        assert_reversible(&mut world, PasteBlocks::new(blocks()));
    }

    #[test]
    fn every_block_goes_in_its_cell() {
        let mut world = World::new();
        assert!(PasteBlocks::new(blocks()).apply(&mut world));
        assert_eq!(world.blocks().count(), 3);
        for (cell, state) in blocks() {
            assert_eq!(world.get(cell), Some(&state));
        }
    }

    #[test]
    fn occupied_cells_are_kept_and_survive_undo() {
        let mut world = World::new();
        world.place(IVec3::new(1, 0, 0), &state("glass"));
        // The same state as the paste: it was not placed by it, so it stays.
        world.place(IVec3::ZERO, &state("stone"));
        let before = snapshot(&world);
        let mut paste = PasteBlocks::new(blocks());
        assert!(paste.apply(&mut world));
        assert_eq!(world.get(IVec3::new(1, 0, 0)), Some(&state("glass")));
        assert_eq!(world.blocks().count(), 3);
        paste.undo(&mut world);
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn pasting_onto_occupied_cells_only_changes_nothing() {
        let mut world = World::new();
        for (cell, _) in blocks() {
            world.place(cell, &state("glass"));
        }
        let before = snapshot(&world);
        assert!(!PasteBlocks::new(blocks()).apply(&mut world));
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn the_whole_paste_is_one_undo_step() {
        let mut world = World::new();
        let mut history = History::new(10);
        assert!(history.execute(&mut world, PasteBlocks::new(blocks())));
        assert!(history.undo(&mut world));
        assert_eq!(world.blocks().count(), 0);
        assert!(!history.undo(&mut world));
    }

    #[test]
    fn undo_leaves_a_cell_that_was_changed_since() {
        let mut world = World::new();
        let mut paste = PasteBlocks::new(blocks());
        paste.apply(&mut world);
        world.remove(IVec3::ZERO);
        world.place(IVec3::ZERO, &state("glass"));
        paste.undo(&mut world);
        assert_eq!(world.get(IVec3::ZERO), Some(&state("glass")));
        assert_eq!(world.blocks().count(), 1);
    }
}
