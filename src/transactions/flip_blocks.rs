use glam::IVec3;

use super::Transaction;
use crate::models::Face;
use crate::world::{BlockState, World};

/// Places a mirror image of the blocks in a set of cells beside them along
/// one axis, each block in its own cell where that cell is empty.
///
/// The mirror plane is the outer face of the box around the blocks on the
/// side the image goes, so with no offset the image touches them; the offset
/// moves it that many cells further away. Each block's state is flipped too
/// ([`BlockState::flipped`]) where it can be.
pub struct FlipBlocks {
    cells: Vec<IVec3>,
    axis: usize,
    positive: bool,
    offset: i32,
    /// The blocks `apply` placed, in their cells, for undo.
    placed: Vec<(IVec3, BlockState)>,
}

impl FlipBlocks {
    /// `cells` are the cells whose blocks are mirrored; empty ones are
    /// ignored. `axis` is 0, 1 or 2 for X, Y or Z, and the image goes toward
    /// its `positive` or negative end. `offset` is the gap in cells between
    /// the blocks and their image.
    pub fn new(cells: Vec<IVec3>, axis: usize, positive: bool, offset: i32) -> Self {
        Self {
            cells,
            axis,
            positive,
            offset,
            placed: Vec::new(),
        }
    }

    /// The mirror image as `world` stands: the cells it covers and the state
    /// for each, whether or not the cell is empty.
    pub fn image(&self, world: &World) -> Vec<(IVec3, BlockState)> {
        let axis = self.axis;
        let blocks: Vec<(IVec3, &BlockState)> = self
            .cells
            .iter()
            .filter_map(|cell| Some((*cell, world.get(*cell)?)))
            .collect();
        let along = blocks.iter().map(|(cell, _)| cell[axis]);
        let (Some(min), Some(max)) = (along.clone().min(), along.max()) else {
            return Vec::new();
        };
        // A cell and its image are the same distance either side of the
        // plane, so their coordinates add up to this.
        let sum = if self.positive {
            (2 * max + 1).saturating_add(self.offset)
        } else {
            (2 * min - 1).saturating_sub(self.offset)
        };
        let across = [Face::East, Face::Up, Face::South][axis];
        blocks
            .into_iter()
            .map(|(mut cell, state)| {
                cell[axis] = sum.saturating_sub(cell[axis]);
                (cell, state.flipped(across).unwrap_or_else(|| state.clone()))
            })
            .collect()
    }
}

impl Transaction for FlipBlocks {
    /// Occupied cells are left as they are. Returns `false` when none of the
    /// cells holds a block or every cell of the image is occupied.
    fn apply(&mut self, world: &mut World) -> bool {
        self.placed = self.image(world);
        self.placed
            .retain(|(cell, state)| world.place(*cell, state));
        !self.placed.is_empty()
    }

    /// Removes the image. A cell that no longer holds its block is left
    /// alone.
    fn undo(&self, world: &mut World) {
        for (cell, state) in &self.placed {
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
    use crate::variants_constants::FACING_PROPERTY;

    fn state(id: &str) -> BlockState {
        BlockState::default_of(id)
    }

    fn facing(value: &str) -> BlockState {
        let mut state = state("end_rod");
        state
            .properties
            .insert(FACING_PROPERTY.into(), value.into());
        state
    }

    /// An end rod facing east at x = 2 and dirt at (4, 1, 0), with their
    /// cells, and glass further along X that is not among them.
    fn rod_and_dirt() -> (World, Vec<IVec3>) {
        let mut world = World::new();
        let cells = vec![IVec3::new(2, 0, 0), IVec3::new(4, 1, 0)];
        world.place(cells[0], &facing("east"));
        world.place(cells[1], &state("dirt"));
        world.place(IVec3::new(9, 0, 0), &state("glass"));
        (world, cells)
    }

    #[test]
    fn flipping_is_reversible_along_every_axis_and_direction() {
        for axis in 0..3 {
            for positive in [true, false] {
                let (mut world, cells) = rod_and_dirt();
                assert_reversible(&mut world, FlipBlocks::new(cells, axis, positive, 1));
            }
        }
    }

    #[test]
    fn a_single_block_goes_in_the_next_cell_plus_the_offset() {
        for (axis, positive, offset, expected) in [
            (0, true, 0, IVec3::new(1, 0, 0)),
            (1, false, 0, IVec3::new(0, -1, 0)),
            (1, false, 2, IVec3::new(0, -3, 0)),
            (2, true, 3, IVec3::new(0, 0, 4)),
        ] {
            let mut world = World::new();
            world.place(IVec3::ZERO, &state("stone"));
            assert!(FlipBlocks::new(vec![IVec3::ZERO], axis, positive, offset).apply(&mut world));
            assert_eq!(world.get(IVec3::ZERO), Some(&state("stone")));
            assert_eq!(world.get(expected), Some(&state("stone")));
            assert_eq!(world.blocks().count(), 2);
        }
    }

    #[test]
    fn blocks_are_mirrored_about_their_bound_and_their_states_flipped() {
        // The plane is at x = 5: the far block lands nearest it. The glass is
        // not among the cells, so it is neither mirrored nor in the bounds.
        let (mut world, cells) = rod_and_dirt();
        assert!(FlipBlocks::new(cells, 0, true, 0).apply(&mut world));
        assert_eq!(world.get(IVec3::new(5, 1, 0)), Some(&state("dirt")));
        assert_eq!(world.get(IVec3::new(7, 0, 0)), Some(&facing("west")));
        assert_eq!(world.blocks().count(), 5);

        // The plane is at x = 2, and the image one cell further off.
        let (mut world, cells) = rod_and_dirt();
        assert!(FlipBlocks::new(cells, 0, false, 1).apply(&mut world));
        assert_eq!(world.get(IVec3::new(-2, 1, 0)), Some(&state("dirt")));
        assert_eq!(world.get(IVec3::new(0, 0, 0)), Some(&facing("west")));

        // Across another axis the facing is kept.
        let (mut world, cells) = rod_and_dirt();
        assert!(FlipBlocks::new(cells, 1, true, 0).apply(&mut world));
        assert_eq!(world.get(IVec3::new(2, 3, 0)), Some(&facing("east")));
        assert_eq!(world.get(IVec3::new(4, 2, 0)), Some(&state("dirt")));
    }

    #[test]
    fn the_image_covers_occupied_cells_too() {
        let (mut world, cells) = rod_and_dirt();
        world.place(IVec3::new(5, 1, 0), &state("glass"));
        let mut image = FlipBlocks::new(cells, 0, true, 0).image(&world);
        image.sort_by_key(|(cell, _)| cell.to_array());
        assert_eq!(
            image,
            [
                (IVec3::new(5, 1, 0), state("dirt")),
                (IVec3::new(7, 0, 0), facing("west")),
            ]
        );
    }

    #[test]
    fn occupied_cells_are_kept_and_survive_undo() {
        let (mut world, cells) = rod_and_dirt();
        world.place(IVec3::new(5, 1, 0), &state("glass"));
        // The same state as the image: it was not placed by it, so it stays.
        world.place(IVec3::new(7, 0, 0), &facing("west"));
        world.remove(IVec3::new(7, 0, 0));
        world.place(IVec3::new(7, 0, 0), &state("stone"));
        let before = snapshot(&world);
        let mut flip = FlipBlocks::new(cells.clone(), 0, true, 0);
        assert!(!flip.apply(&mut world));
        assert_eq!(snapshot(&world), before);

        world.remove(IVec3::new(7, 0, 0));
        let before = snapshot(&world);
        let mut flip = FlipBlocks::new(cells, 0, true, 0);
        assert!(flip.apply(&mut world));
        assert_eq!(world.get(IVec3::new(5, 1, 0)), Some(&state("glass")));
        flip.undo(&mut world);
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn no_blocks_changes_nothing() {
        let (mut world, _) = rod_and_dirt();
        let before = snapshot(&world);
        assert!(!FlipBlocks::new(Vec::new(), 0, true, 0).apply(&mut world));
        assert!(!FlipBlocks::new(vec![IVec3::new(0, 5, 0)], 0, true, 0).apply(&mut world));
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn the_whole_flip_is_one_undo_step() {
        let (mut world, cells) = rod_and_dirt();
        let mut history = History::new(10);
        let before = snapshot(&world);
        assert!(history.execute(&mut world, FlipBlocks::new(cells, 2, false, 0)));
        assert!(history.undo(&mut world));
        assert_eq!(snapshot(&world), before);
        assert!(!history.undo(&mut world));
    }

    #[test]
    fn undo_leaves_a_cell_that_was_changed_since() {
        let (mut world, cells) = rod_and_dirt();
        let mut flip = FlipBlocks::new(cells, 0, true, 0);
        flip.apply(&mut world);
        world.remove(IVec3::new(5, 1, 0));
        world.place(IVec3::new(5, 1, 0), &state("glass"));
        flip.undo(&mut world);
        assert_eq!(world.get(IVec3::new(5, 1, 0)), Some(&state("glass")));
        assert!(!world.is_occupied(IVec3::new(7, 0, 0)));
    }
}
