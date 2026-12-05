use glam::IVec3;

use super::Transaction;
use crate::world::{BlockState, World};

/// Removes the block in every occupied cell of a cuboid of cells.
pub struct RemoveCuboid {
    min: IVec3,
    max: IVec3,
    /// The cells `apply` emptied and the block each held, for undo.
    removed: Vec<(IVec3, BlockState)>,
}

impl RemoveCuboid {
    /// `from` and `to` are opposite corner cells of the cuboid, both inside
    /// it, in any order.
    pub fn new(from: IVec3, to: IVec3) -> Self {
        Self {
            min: from.min(to),
            max: from.max(to),
            removed: Vec::new(),
        }
    }
}

impl Transaction for RemoveCuboid {
    /// Returns `false` when every cell of the cuboid is empty.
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

    /// A world with a 4 x 4 x 4 block of stone at the origin, one cell of it
    /// dirt.
    fn block() -> World {
        let mut world = World::new();
        for x in 0..4 {
            for y in 0..4 {
                for z in 0..4 {
                    world.place(IVec3::new(x, y, z), &state("stone"));
                }
            }
        }
        world.remove(IVec3::new(1, 1, 1));
        world.place(IVec3::new(1, 1, 1), &state("dirt"));
        world
    }

    #[test]
    fn clearing_a_cuboid_is_reversible() {
        let mut world = block();
        assert_reversible(
            &mut world,
            RemoveCuboid::new(IVec3::new(2, 3, 0), IVec3::new(0, 1, 2)),
        );
    }

    #[test]
    fn every_block_between_the_corners_is_removed_and_no_other() {
        let mut world = block();
        let mut clear = RemoveCuboid::new(IVec3::new(2, 3, 1), IVec3::new(1, 1, 3));
        assert!(clear.apply(&mut world));
        assert_eq!(world.blocks().count(), 64 - 2 * 3 * 3);
        for x in 0..4 {
            for y in 0..4 {
                for z in 0..4 {
                    let inside =
                        (1..=2).contains(&x) && (1..=3).contains(&y) && (1..=3).contains(&z);
                    assert_eq!(
                        world.is_occupied(IVec3::new(x, y, z)),
                        !inside,
                        "{x} {y} {z}"
                    );
                }
            }
        }
    }

    #[test]
    fn clearing_an_empty_cuboid_changes_nothing() {
        let mut world = block();
        let before = snapshot(&world);
        let mut clear = RemoveCuboid::new(IVec3::new(0, 4, 0), IVec3::new(3, 6, 3));
        assert!(!clear.apply(&mut world));
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn the_whole_cuboid_is_one_undo_step() {
        let mut world = block();
        let before = snapshot(&world);
        let mut history = History::new(10);
        assert!(history.execute(&mut world, RemoveCuboid::new(IVec3::ZERO, IVec3::splat(3)),));
        assert_eq!(world.blocks().count(), 0);
        assert!(history.undo(&mut world));
        assert_eq!(snapshot(&world), before);
        assert!(!history.undo(&mut world));
    }

    #[test]
    fn undo_leaves_a_block_placed_since() {
        let mut world = block();
        let mut clear = RemoveCuboid::new(IVec3::ZERO, IVec3::splat(1));
        clear.apply(&mut world);
        world.place(IVec3::ZERO, &state("oak_planks"));
        clear.undo(&mut world);
        assert_eq!(world.get(IVec3::ZERO), Some(&state("oak_planks")));
        assert_eq!(world.get(IVec3::new(1, 1, 1)), Some(&state("dirt")));
        assert_eq!(world.blocks().count(), 64);
    }
}
