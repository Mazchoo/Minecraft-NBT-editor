use std::collections::HashSet;

use glam::IVec3;

use super::Transaction;
use crate::world::{BlockState, World};

/// Moves the blocks in a set of cells by one offset. A block that is not
/// moved and stands in a cell a moved block lands in is replaced by it.
pub struct MoveBlocks {
    cells: Vec<IVec3>,
    offset: IVec3,
    /// The cells the moved blocks left, with their blocks, captured by
    /// `apply` for undo.
    moved: Vec<(IVec3, BlockState)>,
    /// The blocks the moved ones replaced, in the cells they stood in,
    /// captured by `apply` for undo.
    replaced: Vec<(IVec3, BlockState)>,
}

impl MoveBlocks {
    /// `cells` are the cells whose blocks move; empty ones are ignored.
    pub fn new(cells: Vec<IVec3>, offset: IVec3) -> Self {
        Self {
            cells,
            offset,
            moved: Vec::new(),
            replaced: Vec::new(),
        }
    }
}

impl Transaction for MoveBlocks {
    /// Does nothing and returns `false` when the offset is zero or none of
    /// the cells holds a block.
    fn apply(&mut self, world: &mut World) -> bool {
        self.moved.clear();
        self.replaced.clear();
        if self.offset == IVec3::ZERO {
            return false;
        }
        let cells: HashSet<IVec3> = self.cells.iter().copied().collect();
        self.moved = cells
            .into_iter()
            .filter_map(|cell| Some((cell, world.get(cell)?.clone())))
            .collect();
        // Every moved block is lifted before any is put down, so one may
        // land in a cell another left.
        for (cell, _) in &self.moved {
            world.remove(*cell);
        }
        for (cell, state) in &self.moved {
            let target = *cell + self.offset;
            if let Some(standing) = world.get(target).cloned() {
                world.remove(target);
                self.replaced.push((target, standing));
            }
            world.place(target, state);
        }
        !self.moved.is_empty()
    }

    /// Moves the blocks back and restores the ones they replaced. Left alone
    /// unless every moved block is still where it was moved to and the cells
    /// they left are still empty.
    fn undo(&self, world: &mut World) {
        let targets: HashSet<IVec3> = self
            .moved
            .iter()
            .map(|(cell, _)| *cell + self.offset)
            .collect();
        let unchanged = self.moved.iter().all(|(cell, state)| {
            world.get(*cell + self.offset) == Some(state)
                && (targets.contains(cell) || !world.is_occupied(*cell))
        });
        if !unchanged {
            return;
        }
        for target in &targets {
            world.remove(*target);
        }
        for (cell, state) in self.replaced.iter().chain(&self.moved) {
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

    fn x(x: i32) -> IVec3 {
        IVec3::new(x, 0, 0)
    }

    #[test]
    fn moving_is_reversible() {
        let mut world = World::new();
        world.place(x(0), &state("stone"));
        world.place(x(1), &state("dirt"));
        world.place(x(5), &state("glass"));
        assert_reversible(
            &mut world,
            MoveBlocks::new(vec![x(0), x(1)], IVec3::new(3, 2, -1)),
        );
    }

    #[test]
    fn blocks_keep_their_arrangement_and_others_stay() {
        let mut world = World::new();
        world.place(x(0), &state("stone"));
        world.place(x(1), &state("dirt"));
        world.place(x(5), &state("glass"));
        // The empty cell is ignored.
        let cells = vec![x(0), x(1), x(9)];
        assert!(MoveBlocks::new(cells, IVec3::new(0, 2, -1)).apply(&mut world));
        assert_eq!(world.get(IVec3::new(0, 2, -1)), Some(&state("stone")));
        assert_eq!(world.get(IVec3::new(1, 2, -1)), Some(&state("dirt")));
        assert_eq!(world.get(x(5)), Some(&state("glass")));
        assert_eq!(world.blocks().count(), 3);
    }

    #[test]
    fn a_move_shorter_than_the_selection_overlaps_itself() {
        let mut world = World::new();
        world.place(x(0), &state("stone"));
        world.place(x(1), &state("dirt"));
        world.place(x(2), &state("glass"));
        let before = snapshot(&world);
        let mut moving = MoveBlocks::new(vec![x(0), x(1), x(2)], IVec3::X);
        assert!(moving.apply(&mut world));
        assert!(!world.is_occupied(x(0)));
        assert_eq!(world.get(x(1)), Some(&state("stone")));
        assert_eq!(world.get(x(2)), Some(&state("dirt")));
        assert_eq!(world.get(x(3)), Some(&state("glass")));
        moving.undo(&mut world);
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn a_block_in_the_way_is_replaced_and_comes_back_on_undo() {
        let mut world = World::new();
        world.place(x(0), &state("stone"));
        world.place(x(2), &state("glass"));
        let before = snapshot(&world);
        let mut moving = MoveBlocks::new(vec![x(0)], IVec3::X * 2);
        assert!(moving.apply(&mut world));
        assert_eq!(world.get(x(2)), Some(&state("stone")));
        assert_eq!(world.blocks().count(), 1);
        moving.undo(&mut world);
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn a_zero_offset_or_no_blocks_changes_nothing() {
        let mut world = World::new();
        world.place(x(0), &state("stone"));
        let before = snapshot(&world);
        assert!(!MoveBlocks::new(vec![x(0)], IVec3::ZERO).apply(&mut world));
        assert!(!MoveBlocks::new(vec![x(3)], IVec3::Y).apply(&mut world));
        assert!(!MoveBlocks::new(Vec::new(), IVec3::Y).apply(&mut world));
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn the_whole_move_is_one_undo_step() {
        let mut world = World::new();
        let mut history = History::new(10);
        world.place(x(0), &state("stone"));
        world.place(x(1), &state("dirt"));
        let before = snapshot(&world);
        assert!(history.execute(&mut world, MoveBlocks::new(vec![x(0), x(1)], IVec3::Y)));
        assert!(history.undo(&mut world));
        assert_eq!(snapshot(&world), before);
        assert!(!history.undo(&mut world));
    }

    #[test]
    fn undo_leaves_blocks_changed_since() {
        let mut world = World::new();
        world.place(x(0), &state("stone"));
        world.place(x(1), &state("dirt"));
        let mut moving = MoveBlocks::new(vec![x(0), x(1)], IVec3::Y * 3);
        moving.apply(&mut world);
        world.remove(IVec3::new(1, 3, 0));
        let before = snapshot(&world);
        moving.undo(&mut world);
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn undo_leaves_a_block_placed_in_a_cell_that_was_left() {
        let mut world = World::new();
        world.place(x(0), &state("stone"));
        let mut moving = MoveBlocks::new(vec![x(0)], IVec3::Y * 3);
        moving.apply(&mut world);
        world.place(x(0), &state("glass"));
        let before = snapshot(&world);
        moving.undo(&mut world);
        assert_eq!(snapshot(&world), before);
    }
}
