//! The blocks picked with the Select tool, the copy of them taken with Ctrl+C
//! or Ctrl+X, and the paste of that copy being positioned after Ctrl+V or
//! Ctrl+X.

use std::collections::HashSet;
use std::sync::Arc;

use glam::IVec3;

use super::raycast::FaceHit;
use crate::world::{BlockState, World};

/// A copy of selected blocks, positioned from the smallest corner of the box
/// around them.
struct Copied {
    /// Each block's offset from that corner, and its state.
    blocks: Vec<(IVec3, BlockState)>,
    /// The offsets alone, for the frames of a paste.
    offsets: Arc<[IVec3]>,
    /// Cells the box spans on each axis.
    size: IVec3,
}

pub struct Selection {
    cells: HashSet<IVec3>,
    /// The selected cells as the renderer takes them: a new allocation each
    /// time the selection changes.
    frames: Arc<[IVec3]>,
    copied: Option<Copied>,
    /// Whether the copy is being positioned for a paste.
    pasting: bool,
}

impl Selection {
    pub fn new() -> Self {
        Self {
            cells: HashSet::new(),
            frames: Arc::from([]),
            copied: None,
            pasting: false,
        }
    }

    /// The selected cells.
    pub fn frames(&self) -> Arc<[IVec3]> {
        self.frames.clone()
    }

    fn refresh_frames(&mut self) {
        self.frames = self.cells.iter().copied().collect();
    }

    /// A click on the block in `cell`, or on none. On its own the block
    /// becomes the whole selection, and no block clears it. With `append`
    /// the block is added to the selection, and no block changes nothing.
    pub fn pick(&mut self, cell: Option<IVec3>, append: bool) {
        match (cell, append) {
            (Some(cell), true) => {
                self.cells.insert(cell);
            }
            (Some(cell), false) => {
                self.cells.clear();
                self.cells.insert(cell);
            }
            (None, true) => return,
            (None, false) => self.cells.clear(),
        }
        self.refresh_frames();
    }

    /// Adds `cells` to the selection.
    pub fn add(&mut self, cells: impl IntoIterator<Item = IVec3>) {
        let before = self.cells.len();
        self.cells.extend(cells);
        if self.cells.len() != before {
            self.refresh_frames();
        }
    }

    /// Deselects the block in `cell`. Returns whether it was selected.
    pub fn remove(&mut self, cell: IVec3) -> bool {
        let removed = self.cells.remove(&cell);
        if removed {
            self.refresh_frames();
        }
        removed
    }

    /// Makes `cells` the whole selection.
    pub fn replace(&mut self, cells: impl IntoIterator<Item = IVec3>) {
        self.cells.clear();
        self.cells.extend(cells);
        self.refresh_frames();
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// The selected cells, in no particular order.
    pub fn cells(&self) -> Vec<IVec3> {
        self.cells.iter().copied().collect()
    }

    /// Moves the selection by `offset`, for when its blocks have been moved
    /// by it.
    pub fn shift(&mut self, offset: IVec3) {
        self.cells = self.cells.iter().map(|cell| *cell + offset).collect();
        self.refresh_frames();
    }

    /// Deselects every block and stops positioning a paste. The copy is
    /// kept.
    pub fn clear(&mut self) {
        self.cells.clear();
        self.refresh_frames();
        self.pasting = false;
    }

    /// Drops selected cells that no longer hold a block.
    pub fn prune(&mut self, world: &World) {
        let before = self.cells.len();
        self.cells.retain(|cell| world.is_occupied(*cell));
        if self.cells.len() != before {
            self.refresh_frames();
        }
    }

    /// Copies the selected blocks. An empty selection leaves the last copy
    /// as it is. Returns how many blocks were copied.
    pub fn copy(&mut self, world: &World) -> usize {
        let blocks: Vec<(IVec3, &BlockState)> = self
            .cells
            .iter()
            .filter_map(|cell| Some((*cell, world.get(*cell)?)))
            .collect();
        let Some(min) = blocks.iter().map(|(cell, _)| *cell).reduce(IVec3::min) else {
            return 0;
        };
        let max = blocks.iter().map(|(cell, _)| *cell).fold(min, IVec3::max);
        let blocks: Vec<(IVec3, BlockState)> = blocks
            .into_iter()
            .map(|(cell, state)| (cell - min, state.clone()))
            .collect();
        let count = blocks.len();
        self.copied = Some(Copied {
            offsets: blocks.iter().map(|(offset, _)| *offset).collect(),
            blocks,
            size: max - min + IVec3::ONE,
        });
        count
    }

    /// Starts positioning the copy for a paste. Does nothing without a copy.
    pub fn begin_paste(&mut self) {
        self.pasting = self.copied.is_some();
    }

    pub fn end_paste(&mut self) {
        self.pasting = false;
    }

    pub fn is_pasting(&self) -> bool {
        self.pasting
    }

    /// The copied blocks' offsets from the corner [`Self::paste_origin`]
    /// gives, while a paste is being positioned.
    pub fn paste_frames(&self) -> Option<Arc<[IVec3]>> {
        self.copied
            .as_ref()
            .filter(|_| self.pasting)
            .map(|copied| copied.offsets.clone())
    }

    /// Where a paste against the face `hit` puts the smallest corner of the
    /// box around the copy: the box rests against the face, outside it, and
    /// is centred on the hit cell across it.
    pub fn paste_origin(&self, hit: FaceHit) -> Option<IVec3> {
        let copied = self.copied.as_ref().filter(|_| self.pasting)?;
        let normal = hit.face.offset();
        let cell = hit.placement_cell();
        let reach = copied.size - IVec3::ONE;
        Some(IVec3::from_array(std::array::from_fn(
            |axis| match normal[axis] {
                0 => cell[axis] - reach[axis] / 2,
                1 => cell[axis],
                _ => cell[axis] - reach[axis],
            },
        )))
    }

    /// The copied blocks in the cells a paste with its corner at `origin`
    /// puts them in.
    pub fn pasted_at(&self, origin: IVec3) -> Vec<(IVec3, BlockState)> {
        self.copied
            .iter()
            .flat_map(|copied| &copied.blocks)
            .map(|(offset, state)| (origin + *offset, state.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Face;

    fn state(id: &str) -> BlockState {
        BlockState::default_of(id)
    }

    fn selected(selection: &Selection) -> Vec<[i32; 3]> {
        let mut cells: Vec<[i32; 3]> = selection.frames().iter().map(|c| c.to_array()).collect();
        cells.sort();
        cells
    }

    #[test]
    fn a_pick_on_its_own_replaces_the_selection() {
        let mut selection = Selection::new();
        selection.pick(Some(IVec3::ZERO), false);
        selection.pick(Some(IVec3::X), false);
        assert_eq!(selected(&selection), [[1, 0, 0]]);
        selection.pick(None, false);
        assert!(selected(&selection).is_empty());
    }

    #[test]
    fn an_appending_pick_adds_a_block() {
        let mut selection = Selection::new();
        selection.pick(Some(IVec3::ZERO), false);
        selection.pick(Some(IVec3::X), true);
        assert_eq!(selected(&selection), [[0, 0, 0], [1, 0, 0]]);
        selection.pick(None, true);
        assert_eq!(selected(&selection).len(), 2);
        selection.pick(Some(IVec3::ZERO), true);
        assert_eq!(selected(&selection).len(), 2);
    }

    #[test]
    fn added_cells_join_the_selection() {
        let mut selection = Selection::new();
        selection.pick(Some(IVec3::ZERO), false);
        selection.add([IVec3::X, IVec3::ZERO, IVec3::Y]);
        assert_eq!(selected(&selection), [[0, 0, 0], [0, 1, 0], [1, 0, 0]]);
    }

    #[test]
    fn a_removed_cell_leaves_the_selection() {
        let mut selection = Selection::new();
        selection.pick(Some(IVec3::ZERO), false);
        selection.pick(Some(IVec3::X), true);
        assert!(selection.remove(IVec3::ZERO));
        assert_eq!(selected(&selection), [[1, 0, 0]]);
        assert!(!selection.remove(IVec3::Y));
        assert_eq!(selected(&selection), [[1, 0, 0]]);
    }

    #[test]
    fn replacing_the_selection_drops_what_was_selected() {
        let mut selection = Selection::new();
        selection.pick(Some(IVec3::ZERO), false);
        selection.replace([IVec3::X, IVec3::Y]);
        assert_eq!(selected(&selection), [[0, 1, 0], [1, 0, 0]]);
    }

    #[test]
    fn a_shift_moves_every_selected_cell() {
        let mut selection = Selection::new();
        selection.pick(Some(IVec3::ZERO), false);
        selection.pick(Some(IVec3::X), true);
        selection.shift(IVec3::new(1, 2, -3));
        assert_eq!(selected(&selection), [[1, 2, -3], [2, 2, -3]]);
    }

    #[test]
    fn removed_blocks_leave_the_selection() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &state("stone"));
        world.place(IVec3::X, &state("stone"));
        let mut selection = Selection::new();
        selection.pick(Some(IVec3::ZERO), false);
        selection.pick(Some(IVec3::X), true);
        world.remove(IVec3::ZERO);
        selection.prune(&world);
        assert_eq!(selected(&selection), [[1, 0, 0]]);
    }

    #[test]
    fn a_paste_rests_the_copy_against_the_hit_face() {
        let mut world = World::new();
        // Three wide, two high, one deep.
        let cells = [IVec3::new(5, 5, 5), IVec3::new(7, 6, 5)];
        world.place(cells[0], &state("stone"));
        world.place(cells[1], &state("dirt"));
        let mut selection = Selection::new();
        selection.pick(Some(cells[0]), false);
        selection.pick(Some(cells[1]), true);

        // Nothing to paste until a copy is taken.
        selection.begin_paste();
        assert!(!selection.is_pasting());
        assert_eq!(selection.copy(&world), 2);
        selection.begin_paste();
        assert!(selection.is_pasting());

        let hit = |face| FaceHit {
            cell: IVec3::ZERO,
            face,
        };
        // On top: the bottom layer is the one above the face, centred.
        assert_eq!(
            selection.paste_origin(hit(Face::Up)),
            Some(IVec3::new(-1, 1, 0))
        );
        // Underneath: the top layer is the one below the face.
        assert_eq!(
            selection.paste_origin(hit(Face::Down)),
            Some(IVec3::new(-1, -2, 0))
        );
        // Against a side: the whole width is outside the face.
        assert_eq!(
            selection.paste_origin(hit(Face::East)),
            Some(IVec3::new(1, 0, 0))
        );
        assert_eq!(
            selection.paste_origin(hit(Face::West)),
            Some(IVec3::new(-3, 0, 0))
        );

        let mut pasted = selection.pasted_at(IVec3::new(-1, 1, 0));
        pasted.sort_by_key(|(cell, _)| cell.to_array());
        assert_eq!(
            pasted,
            [
                (IVec3::new(-1, 1, 0), state("stone")),
                (IVec3::new(1, 2, 0), state("dirt")),
            ]
        );

        selection.end_paste();
        assert_eq!(selection.paste_origin(hit(Face::Up)), None);
    }

    #[test]
    fn copying_nothing_keeps_the_last_copy() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &state("stone"));
        let mut selection = Selection::new();
        selection.pick(Some(IVec3::ZERO), false);
        assert_eq!(selection.copy(&world), 1);
        selection.pick(None, false);
        assert_eq!(selection.copy(&world), 0);
        assert_eq!(selection.pasted_at(IVec3::Y), [(IVec3::Y, state("stone"))]);
    }
}
