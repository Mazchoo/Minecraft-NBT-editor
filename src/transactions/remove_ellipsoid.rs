use glam::IVec3;

use super::Transaction;
use crate::shapes::oval_runs;
use crate::world::{BlockState, World};

/// Removes the block in every occupied cell of the ellipsoid inscribed in a
/// box of cells ([`oval_runs`]).
pub struct RemoveEllipsoid {
    from: IVec3,
    to: IVec3,
    /// The cells `apply` emptied and the block each held, for undo.
    removed: Vec<(IVec3, BlockState)>,
}

impl RemoveEllipsoid {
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

impl Transaction for RemoveEllipsoid {
    /// Returns `false` when every cell of the ellipsoid is empty.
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

    /// A world with a 7 x 7 x 7 block of stone at the origin, its centre
    /// cell dirt.
    fn block() -> World {
        let mut world = World::new();
        for x in 0..7 {
            for y in 0..7 {
                for z in 0..7 {
                    world.place(IVec3::new(x, y, z), &state("stone"));
                }
            }
        }
        world.remove(IVec3::splat(3));
        world.place(IVec3::splat(3), &state("dirt"));
        world
    }

    #[test]
    fn clearing_an_ellipsoid_is_reversible() {
        let mut world = block();
        assert_reversible(
            &mut world,
            RemoveEllipsoid::new(IVec3::new(6, 4, 0), IVec3::new(0, 1, 5)),
        );
    }

    #[test]
    fn every_block_in_the_ellipsoid_is_removed_and_no_other() {
        let mut world = block();
        world.place(IVec3::new(3, 7, 3), &state("stone"));
        let mut clear = RemoveEllipsoid::new(IVec3::new(6, 0, 6), IVec3::new(0, 6, 0));
        assert!(clear.apply(&mut world));
        assert_eq!(world.blocks().count(), 343 + 1 - 179);
        // The corners of the box are outside the ellipsoid.
        for outside in [(0, 0, 0), (6, 6, 6), (0, 6, 0), (6, 0, 3), (0, 1, 3)] {
            assert_eq!(
                world.get(IVec3::from(outside)),
                Some(&state("stone")),
                "{outside:?}"
            );
        }
        for inside in [
            (3, 0, 3),
            (0, 3, 3),
            (3, 3, 6),
            (3, 6, 3),
            (3, 3, 3),
            (1, 1, 1),
        ] {
            assert_eq!(world.get(IVec3::from(inside)), None, "{inside:?}");
        }
        // The layer above is outside the box.
        assert_eq!(world.get(IVec3::new(3, 7, 3)), Some(&state("stone")));
    }

    #[test]
    fn clearing_an_empty_ellipsoid_changes_nothing() {
        let mut world = block();
        let before = snapshot(&world);
        let mut clear = RemoveEllipsoid::new(IVec3::new(0, 7, 0), IVec3::new(6, 12, 6));
        assert!(!clear.apply(&mut world));
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn the_whole_ellipsoid_is_one_undo_step() {
        let mut world = block();
        let before = snapshot(&world);
        let mut history = History::new(10);
        assert!(history.execute(
            &mut world,
            RemoveEllipsoid::new(IVec3::ZERO, IVec3::splat(6)),
        ));
        assert_eq!(world.blocks().count(), 343 - 179);
        assert!(history.undo(&mut world));
        assert_eq!(snapshot(&world), before);
        assert!(!history.undo(&mut world));
    }

    #[test]
    fn undo_leaves_a_block_placed_since() {
        let mut world = block();
        let mut clear = RemoveEllipsoid::new(IVec3::ZERO, IVec3::splat(6));
        clear.apply(&mut world);
        world.place(IVec3::new(2, 2, 2), &state("oak_planks"));
        clear.undo(&mut world);
        assert_eq!(world.get(IVec3::new(2, 2, 2)), Some(&state("oak_planks")));
        assert_eq!(world.get(IVec3::splat(3)), Some(&state("dirt")));
        assert_eq!(world.blocks().count(), 343);
    }
}
