use glam::IVec3;

use super::Transaction;
use crate::world::{BlockState, World};

/// Removes the block in every occupied cell of a box of cells.
pub struct RemoveSquare {
    min: IVec3,
    max: IVec3,
    /// The cells `apply` emptied and the block each held, for undo.
    removed: Vec<(IVec3, BlockState)>,
}

impl RemoveSquare {
    /// `from` and `to` are opposite corner cells of the box, both inside it,
    /// in any order.
    pub fn new(from: IVec3, to: IVec3) -> Self {
        Self {
            min: from.min(to),
            max: from.max(to),
            removed: Vec::new(),
        }
    }
}

impl Transaction for RemoveSquare {
    /// Returns `false` when every cell of the box is empty.
    fn apply(&mut self, world: &mut World) -> bool {
        self.removed.clear();
        for x in self.min.x..=self.max.x {
            for y in self.min.y..=self.max.y {
                for z in self.min.z..=self.max.z {
                    let cell = IVec3::new(x, y, z);
                    if let Some(state) = world.get(cell).cloned() {
                        world.remove(cell);
                        self.removed.push((cell, state));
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

    /// A world with a 4 x 4 floor of stone at `y = 0`, one cell of it dirt.
    fn floor() -> World {
        let mut world = World::new();
        for x in 0..4 {
            for z in 0..4 {
                world.place(IVec3::new(x, 0, z), &state("stone"));
            }
        }
        world.remove(IVec3::new(1, 0, 1));
        world.place(IVec3::new(1, 0, 1), &state("dirt"));
        world
    }

    #[test]
    fn clearing_a_square_is_reversible() {
        let mut world = floor();
        assert_reversible(
            &mut world,
            RemoveSquare::new(IVec3::new(2, 0, 0), IVec3::new(0, 0, 2)),
        );
    }

    #[test]
    fn every_block_between_the_corners_is_removed_and_no_other() {
        let mut world = floor();
        world.place(IVec3::new(1, 1, 1), &state("stone"));
        let mut clear = RemoveSquare::new(IVec3::new(2, 0, 1), IVec3::new(1, 0, 3));
        assert!(clear.apply(&mut world));
        assert_eq!(world.blocks().count(), 16 + 1 - 2 * 3);
        for x in 1..=2 {
            for z in 1..=3 {
                assert_eq!(world.get(IVec3::new(x, 0, z)), None);
            }
        }
        // The layer above is outside the box.
        assert_eq!(world.get(IVec3::new(1, 1, 1)), Some(&state("stone")));
    }

    #[test]
    fn clearing_an_empty_box_changes_nothing() {
        let mut world = floor();
        let before = snapshot(&world);
        let mut clear = RemoveSquare::new(IVec3::new(0, 1, 0), IVec3::new(3, 1, 3));
        assert!(!clear.apply(&mut world));
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn the_whole_square_is_one_undo_step() {
        let mut world = floor();
        let before = snapshot(&world);
        let mut history = History::new(10);
        assert!(history.execute(
            &mut world,
            RemoveSquare::new(IVec3::ZERO, IVec3::new(3, 0, 3)),
        ));
        assert_eq!(world.blocks().count(), 0);
        assert!(history.undo(&mut world));
        assert_eq!(snapshot(&world), before);
        assert!(!history.undo(&mut world));
    }

    #[test]
    fn undo_leaves_a_block_placed_since() {
        let mut world = floor();
        let mut clear = RemoveSquare::new(IVec3::ZERO, IVec3::new(1, 0, 1));
        clear.apply(&mut world);
        world.place(IVec3::ZERO, &state("oak_planks"));
        clear.undo(&mut world);
        assert_eq!(world.get(IVec3::ZERO), Some(&state("oak_planks")));
        assert_eq!(world.get(IVec3::new(1, 0, 1)), Some(&state("dirt")));
        assert_eq!(world.blocks().count(), 16);
    }
}
