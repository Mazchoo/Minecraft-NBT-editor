use glam::IVec3;

use super::Transaction;
use crate::models::Face;
use crate::world::{BlockState, World};

/// Moves the block in one cell one cell away from one of its faces, together
/// with the unbroken row of blocks behind it in that direction.
pub struct PushBlocks {
    cell: IVec3,
    from: Face,
    /// The cells the pushed blocks left, nearest first, with their blocks,
    /// captured by `apply` for undo.
    pushed: Vec<(IVec3, BlockState)>,
}

impl PushBlocks {
    /// `from` is the clicked face of the block in `cell`; the blocks move
    /// away from it.
    pub fn new(cell: IVec3, from: Face) -> Self {
        Self {
            cell,
            from,
            pushed: Vec::new(),
        }
    }

    fn direction(&self) -> IVec3 {
        -self.from.offset()
    }
}

impl Transaction for PushBlocks {
    /// Does nothing and returns `false` when `cell` is empty.
    fn apply(&mut self, world: &mut World) -> bool {
        let direction = self.direction();
        self.pushed = std::iter::successors(Some(self.cell), |cell| Some(*cell + direction))
            .map_while(|cell| world.get(cell).cloned().map(|state| (cell, state)))
            .collect();
        // Farthest first, so each block moves into a cell already emptied.
        for (cell, state) in self.pushed.iter().rev() {
            world.remove(*cell);
            world.place(*cell + direction, state);
        }
        !self.pushed.is_empty()
    }

    /// Moves the blocks back. Left alone unless every pushed block is still
    /// where it was pushed to and the cell the row started in is still empty.
    fn undo(&self, world: &mut World) {
        let direction = self.direction();
        let unchanged = !world.is_occupied(self.cell)
            && self
                .pushed
                .iter()
                .all(|(cell, state)| world.get(*cell + direction) == Some(state));
        if !unchanged {
            return;
        }
        // Nearest first, so each block moves back into a cell already emptied.
        for (cell, state) in &self.pushed {
            world.remove(*cell + direction);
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
    fn pushing_from_every_face_is_reversible() {
        for from in Face::ALL {
            let mut world = World::new();
            world.place(IVec3::ZERO, &state("stone"));
            world.place(-from.offset(), &state("dirt"));
            world.place(IVec3::ONE * 5, &state("oak_planks"));
            assert_reversible(&mut world, PushBlocks::new(IVec3::ZERO, from));
        }
    }

    #[test]
    fn moves_the_row_behind_the_block_and_nothing_past_a_gap() {
        let mut world = World::new();
        world.place(x(0), &state("stone"));
        world.place(x(1), &state("dirt"));
        world.place(x(2), &state("oak_planks"));
        world.place(x(4), &state("glass"));
        world.place(x(-1), &state("sand"));
        // Clicking the west face pushes east.
        assert!(PushBlocks::new(x(0), Face::West).apply(&mut world));
        assert_eq!(world.get(x(-1)), Some(&state("sand")));
        assert!(!world.is_occupied(x(0)));
        assert_eq!(world.get(x(1)), Some(&state("stone")));
        assert_eq!(world.get(x(2)), Some(&state("dirt")));
        assert_eq!(world.get(x(3)), Some(&state("oak_planks")));
        assert_eq!(world.get(x(4)), Some(&state("glass")));
        assert_eq!(world.blocks().count(), 5);
    }

    #[test]
    fn keeps_block_properties() {
        let mut world = World::new();
        let mut log = state("oak_log");
        log.properties.insert("axis".into(), "x".into());
        world.place(IVec3::ZERO, &log);
        assert!(PushBlocks::new(IVec3::ZERO, Face::Up).apply(&mut world));
        assert_eq!(world.get(IVec3::NEG_Y), Some(&log));
    }

    #[test]
    fn empty_cell_changes_nothing() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &state("stone"));
        let before = snapshot(&world);
        assert!(!PushBlocks::new(x(-1), Face::West).apply(&mut world));
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn pushes_undo_one_at_a_time() {
        let mut world = World::new();
        let mut history = History::new(10);
        world.place(x(0), &state("stone"));
        world.place(x(1), &state("dirt"));
        let mut seen = vec![snapshot(&world)];
        for start in 0..3 {
            assert!(history.execute(&mut world, PushBlocks::new(x(start), Face::West)));
            seen.push(snapshot(&world));
        }
        for expected in seen.iter().rev().skip(1) {
            assert!(history.undo(&mut world));
            assert_eq!(&snapshot(&world), expected);
        }
    }

    #[test]
    fn undo_leaves_blocks_changed_since() {
        let mut world = World::new();
        world.place(x(0), &state("stone"));
        world.place(x(1), &state("dirt"));
        let mut push = PushBlocks::new(x(0), Face::West);
        push.apply(&mut world);
        world.remove(x(2));
        world.place(x(2), &state("glass"));
        let before = snapshot(&world);
        push.undo(&mut world);
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn undo_leaves_a_block_placed_in_the_emptied_cell() {
        let mut world = World::new();
        world.place(x(0), &state("stone"));
        let mut push = PushBlocks::new(x(0), Face::West);
        push.apply(&mut world);
        world.place(x(0), &state("glass"));
        let before = snapshot(&world);
        push.undo(&mut world);
        assert_eq!(snapshot(&world), before);
    }
}
