use glam::IVec3;

use super::Transaction;
use crate::shapes::oval_runs;
use crate::world::{BlockState, World};

/// Places one block state in every empty cell of the oval inscribed in a box
/// of cells ([`oval_runs`]).
pub struct PlaceOval {
    from: IVec3,
    to: IVec3,
    state: BlockState,
    /// The cells `apply` put a block in, for undo.
    placed: Vec<IVec3>,
}

impl PlaceOval {
    /// `from` and `to` are opposite corner cells of the box, both inside it,
    /// in any order. `state` is the palette entry to fill the oval with.
    pub fn new(from: IVec3, to: IVec3, state: BlockState) -> Self {
        Self {
            from,
            to,
            state,
            placed: Vec::new(),
        }
    }
}

impl Transaction for PlaceOval {
    /// Occupied cells are left as they are. Returns `false` when every cell
    /// of the oval is occupied.
    fn apply(&mut self, world: &mut World) -> bool {
        self.placed.clear();
        for (start, end) in oval_runs(self.from, self.to) {
            for x in start.x..=end.x {
                for y in start.y..=end.y {
                    for z in start.z..=end.z {
                        let cell = IVec3::new(x, y, z);
                        if world.place(cell, &self.state) {
                            self.placed.push(cell);
                        }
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
    fn filling_an_oval_is_reversible() {
        let mut world = World::new();
        assert_reversible(
            &mut world,
            PlaceOval::new(IVec3::new(4, 0, -1), IVec3::new(-2, 0, 3), state("stone")),
        );
    }

    #[test]
    fn the_corners_of_the_box_are_left_empty() {
        let mut world = World::new();
        let mut fill = PlaceOval::new(IVec3::new(6, 0, 0), IVec3::new(0, 0, 6), state("stone"));
        assert!(fill.apply(&mut world));
        assert_eq!(world.blocks().count(), 3 + 5 + 7 + 7 + 7 + 5 + 3);
        for corner in [(0, 0), (6, 0), (0, 6), (6, 6), (1, 0), (0, 1)] {
            assert_eq!(world.get(IVec3::new(corner.0, 0, corner.1)), None);
        }
        for edge in [(3, 0), (0, 3), (6, 3), (3, 6), (3, 3)] {
            assert_eq!(
                world.get(IVec3::new(edge.0, 0, edge.1)),
                Some(&state("stone"))
            );
        }
    }

    #[test]
    fn occupied_cells_are_kept_and_survive_undo() {
        let mut world = World::new();
        world.place(IVec3::new(1, 0, 1), &state("dirt"));
        // The same state as the fill: it was not placed by it, so it stays.
        world.place(IVec3::new(2, 0, 2), &state("stone"));
        let before = snapshot(&world);
        let mut fill = PlaceOval::new(IVec3::ZERO, IVec3::new(4, 0, 4), state("stone"));
        assert!(fill.apply(&mut world));
        assert_eq!(world.get(IVec3::new(1, 0, 1)), Some(&state("dirt")));
        assert_eq!(world.blocks().count(), 25 - 4);
        fill.undo(&mut world);
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn filling_a_full_oval_changes_nothing() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &state("dirt"));
        let before = snapshot(&world);
        assert!(!PlaceOval::new(IVec3::ZERO, IVec3::ZERO, state("stone")).apply(&mut world));
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn the_whole_oval_is_one_undo_step() {
        let mut world = World::new();
        let mut history = History::new(10);
        assert!(history.execute(
            &mut world,
            PlaceOval::new(IVec3::ZERO, IVec3::new(5, 0, 3), state("stone")),
        ));
        assert!(history.undo(&mut world));
        assert_eq!(world.blocks().count(), 0);
        assert!(!history.undo(&mut world));
    }

    #[test]
    fn undo_leaves_a_cell_that_was_changed_since() {
        let mut world = World::new();
        let mut fill = PlaceOval::new(IVec3::ZERO, IVec3::new(1, 0, 0), state("stone"));
        fill.apply(&mut world);
        world.remove(IVec3::ZERO);
        world.place(IVec3::ZERO, &state("dirt"));
        fill.undo(&mut world);
        assert_eq!(world.get(IVec3::ZERO), Some(&state("dirt")));
        assert_eq!(world.blocks().count(), 1);
    }
}
