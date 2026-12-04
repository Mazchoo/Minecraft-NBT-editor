use glam::IVec3;

use super::Transaction;
use crate::world::{BlockState, World};

/// Places one block state in every empty cell of a cuboid of cells.
pub struct PlaceCuboid {
    min: IVec3,
    max: IVec3,
    state: BlockState,
    /// The cells `apply` put a block in, for undo.
    placed: Vec<IVec3>,
}

impl PlaceCuboid {
    /// `from` and `to` are opposite corner cells of the cuboid, both inside
    /// it, in any order. `state` is the palette entry to fill it with.
    pub fn new(from: IVec3, to: IVec3, state: BlockState) -> Self {
        Self {
            min: from.min(to),
            max: from.max(to),
            state,
            placed: Vec::new(),
        }
    }
}

impl Transaction for PlaceCuboid {
    /// Occupied cells are left as they are. Returns `false` when every cell
    /// of the cuboid is occupied.
    fn apply(&mut self, world: &mut World) -> bool {
        self.placed.clear();
        for x in self.min.x..=self.max.x {
            for y in self.min.y..=self.max.y {
                for z in self.min.z..=self.max.z {
                    let cell = IVec3::new(x, y, z);
                    if world.place(cell, &self.state) {
                        self.placed.push(cell);
                    }
                }
            }
        }
        !self.placed.is_empty()
    }

    /// Removes the placed blocks. A cell that no longer holds its block is
    /// left alone.
    fn undo(&self, world: &mut World) {
        for cell in &self.placed {
            if world.get(*cell) == Some(&self.state) {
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

    #[test]
    fn filling_a_cuboid_is_reversible() {
        let mut world = World::new();
        assert_reversible(
            &mut world,
            PlaceCuboid::new(IVec3::new(2, 3, -1), IVec3::new(-1, 0, 3), state("stone")),
        );
    }

    #[test]
    fn every_cell_between_the_corners_is_filled() {
        let mut world = World::new();
        let mut fill = PlaceCuboid::new(IVec3::new(2, 3, -1), IVec3::new(-1, 0, 3), state("stone"));
        assert!(fill.apply(&mut world));
        assert_eq!(world.blocks().count(), 4 * 4 * 5);
        for x in -1..=2 {
            for y in 0..=3 {
                for z in -1..=3 {
                    assert_eq!(world.get(IVec3::new(x, y, z)), Some(&state("stone")));
                }
            }
        }
    }

    #[test]
    fn occupied_cells_are_kept_and_survive_undo() {
        let mut world = World::new();
        world.place(IVec3::new(1, 1, 1), &state("dirt"));
        // The same state as the fill: it was not placed by it, so it stays.
        world.place(IVec3::ZERO, &state("stone"));
        let before = snapshot(&world);
        let mut fill = PlaceCuboid::new(IVec3::ZERO, IVec3::splat(2), state("stone"));
        assert!(fill.apply(&mut world));
        assert_eq!(world.get(IVec3::new(1, 1, 1)), Some(&state("dirt")));
        assert_eq!(world.blocks().count(), 27);
        fill.undo(&mut world);
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn filling_a_full_cuboid_changes_nothing() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &state("dirt"));
        let before = snapshot(&world);
        assert!(!PlaceCuboid::new(IVec3::ZERO, IVec3::ZERO, state("stone")).apply(&mut world));
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn the_whole_cuboid_is_one_undo_step() {
        let mut world = World::new();
        let mut history = History::new(10);
        assert!(history.execute(
            &mut world,
            PlaceCuboid::new(IVec3::ZERO, IVec3::splat(3), state("stone")),
        ));
        assert!(history.undo(&mut world));
        assert_eq!(world.blocks().count(), 0);
        assert!(!history.undo(&mut world));
    }

    #[test]
    fn undo_leaves_a_cell_that_was_changed_since() {
        let mut world = World::new();
        let mut fill = PlaceCuboid::new(IVec3::ZERO, IVec3::new(1, 1, 0), state("stone"));
        fill.apply(&mut world);
        world.remove(IVec3::ZERO);
        world.place(IVec3::ZERO, &state("dirt"));
        fill.undo(&mut world);
        assert_eq!(world.get(IVec3::ZERO), Some(&state("dirt")));
        assert_eq!(world.blocks().count(), 1);
    }
}
