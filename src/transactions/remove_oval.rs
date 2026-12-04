use glam::IVec3;

use super::Transaction;
use crate::shapes::oval_runs;
use crate::world::{BlockState, World};

/// Removes the block in every occupied cell of the oval inscribed in a box
/// of cells ([`oval_runs`]).
pub struct RemoveOval {
    from: IVec3,
    to: IVec3,
    /// The cells `apply` emptied and the block each held, for undo.
    removed: Vec<(IVec3, BlockState)>,
}

impl RemoveOval {
    /// `from` and `to` are opposite corner cells of the box, both inside it,
    /// in any order.
    pub fn new(from: IVec3, to: IVec3) -> Self {
        Self {
            from,
            to,
            removed: Vec::new(),
        }
    }
}

impl Transaction for RemoveOval {
    /// Returns `false` when every cell of the oval is empty.
    fn apply(&mut self, world: &mut World) -> bool {
        self.removed.clear();
        for (start, end) in oval_runs(self.from, self.to) {
            for x in start.x..=end.x {
                for y in start.y..=end.y {
                    for z in start.z..=end.z {
                        let cell = IVec3::new(x, y, z);
                        if let Some(state) = world.get(cell).cloned() {
                            world.remove(cell);
                            self.removed.push((cell, state));
                        }
                    }
                }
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

    /// A world with a 7 x 7 floor of stone at `y = 0`, one cell of it dirt.
    fn floor() -> World {
        let mut world = World::new();
        for x in 0..7 {
            for z in 0..7 {
                world.place(IVec3::new(x, 0, z), &state("stone"));
            }
        }
        world.remove(IVec3::new(3, 0, 3));
        world.place(IVec3::new(3, 0, 3), &state("dirt"));
        world
    }

    #[test]
    fn clearing_an_oval_is_reversible() {
        let mut world = floor();
        assert_reversible(
            &mut world,
            RemoveOval::new(IVec3::new(6, 0, 0), IVec3::new(0, 0, 4)),
        );
    }

    #[test]
    fn every_block_in_the_oval_is_removed_and_no_other() {
        let mut world = floor();
        world.place(IVec3::new(3, 1, 3), &state("stone"));
        let mut clear = RemoveOval::new(IVec3::new(6, 0, 0), IVec3::new(0, 0, 6));
        assert!(clear.apply(&mut world));
        let oval = 3 + 5 + 7 + 7 + 7 + 5 + 3;
        assert_eq!(world.blocks().count(), 49 + 1 - oval);
        // The corners of the box are outside the oval.
        for corner in [(0, 0), (6, 0), (0, 6), (6, 6), (1, 0), (0, 1)] {
            assert_eq!(
                world.get(IVec3::new(corner.0, 0, corner.1)),
                Some(&state("stone"))
            );
        }
        for edge in [(3, 0), (0, 3), (6, 3), (3, 6), (3, 3)] {
            assert_eq!(world.get(IVec3::new(edge.0, 0, edge.1)), None);
        }
        // The layer above is outside the box.
        assert_eq!(world.get(IVec3::new(3, 1, 3)), Some(&state("stone")));
    }

    #[test]
    fn clearing_an_empty_oval_changes_nothing() {
        let mut world = floor();
        let before = snapshot(&world);
        let mut clear = RemoveOval::new(IVec3::new(0, 1, 0), IVec3::new(6, 1, 6));
        assert!(!clear.apply(&mut world));
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn the_whole_oval_is_one_undo_step() {
        let mut world = floor();
        let before = snapshot(&world);
        let mut history = History::new(10);
        assert!(history.execute(
            &mut world,
            RemoveOval::new(IVec3::ZERO, IVec3::new(6, 0, 6)),
        ));
        assert_eq!(world.blocks().count(), 49 - 37);
        assert!(history.undo(&mut world));
        assert_eq!(snapshot(&world), before);
        assert!(!history.undo(&mut world));
    }

    #[test]
    fn undo_leaves_a_block_placed_since() {
        let mut world = floor();
        let mut clear = RemoveOval::new(IVec3::ZERO, IVec3::new(6, 0, 6));
        clear.apply(&mut world);
        world.place(IVec3::new(2, 0, 2), &state("oak_planks"));
        clear.undo(&mut world);
        assert_eq!(world.get(IVec3::new(2, 0, 2)), Some(&state("oak_planks")));
        assert_eq!(world.get(IVec3::new(3, 0, 3)), Some(&state("dirt")));
        assert_eq!(world.blocks().count(), 49);
    }
}
