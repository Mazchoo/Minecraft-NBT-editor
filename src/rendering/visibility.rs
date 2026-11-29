use std::collections::HashMap;

use glam::IVec3;

use crate::config::Config;
use crate::models::Face;

/// Grid flag for a cell the exterior flood fill reached. The low six bits of a
/// grid byte hold the cell's occlusion mask (see [`Face::bit`]).
const REACHED: u8 = 1 << 6;

/// Answers "can this face ever be seen from outside the structure?".
///
/// Built from each cell's occlusion mask: bit [`Face::bit`] is set when the
/// block fully covers that side of its cell with opaque pixels. Two things
/// hide a face:
///
/// * the neighbour it points at covers the shared side, or
/// * the space it looks into is sealed off from the exterior. Open space is
///   flood-filled from outside the bounding box, moving between cells only
///   where neither side of the shared boundary is covered; anything the fill
///   never reaches is an enclosed cavity.
///
/// [`Self::compute`] builds it for a whole structure and [`Self::set_mask`]
/// keeps it in step with single-cell edits.
#[derive(Debug, Default)]
pub struct Visibility {
    occluders: HashMap<IVec3, u8>,
    /// Box holding every occluder. Grows with the structure and only shrinks
    /// back when the last occluder goes.
    bounds: Option<(IVec3, IVec3)>,
    exterior: Exterior,
}

#[derive(Debug, Default)]
enum Exterior {
    /// Nothing can enclose a cavity, or the volume is too large to flood:
    /// every cell counts as exposed.
    #[default]
    Open,
    Flooded(Grid),
}

/// Dense grid over the occluders' bounding box, padded on every side. The
/// outermost layer of cells never holds an occluder, so it is a connected
/// shell the flood always reaches.
#[derive(Debug)]
struct Grid {
    min: IVec3,
    size: IVec3,
    cells: Vec<u8>,
}

impl Visibility {
    /// `cells` yields every occupied cell with its occlusion mask. Cells with
    /// an empty mask may be omitted.
    pub fn compute(cells: impl IntoIterator<Item = (IVec3, u8)>) -> Self {
        let occluders: HashMap<IVec3, u8> =
            cells.into_iter().filter(|(_, mask)| *mask != 0).collect();
        let bounds = occluders
            .keys()
            .fold(None, |bounds, &cell| grow(bounds, cell));
        let exterior = Exterior::flood(&occluders, bounds);
        Self {
            occluders,
            bounds,
            exterior,
        }
    }

    /// Sets the occlusion mask of `cell`; zero for an empty cell or a block
    /// that hides nothing. Returns whether the mask changed.
    ///
    /// `exposure_changed` is called for every cell whose [`Self::is_exposed`]
    /// answer changed as a result, possibly more than once per cell. The work
    /// is local to `cell` unless the edit may have sealed a cavity; then the
    /// whole volume is flooded again. A block outside the flooded volume
    /// enlarges it without flooding.
    pub fn set_mask(
        &mut self,
        cell: IVec3,
        mask: u8,
        exposure_changed: &mut impl FnMut(IVec3),
    ) -> bool {
        let old = self.mask(cell);
        if old == mask {
            return false;
        }
        let had_occluders = !self.occluders.is_empty();
        if mask == 0 {
            self.occluders.remove(&cell);
        } else {
            self.occluders.insert(cell, mask);
            self.bounds = grow(self.bounds, cell);
        }
        // A block past the flooded volume: enlarge the grid around it rather
        // than flooding again. Only a new occluder can lie out there.
        if let Exterior::Flooded(grid) = &mut self.exterior
            && !grid.is_interior(cell)
            && let Some((lo, hi)) = self.bounds
            && let Some(regrown) = grid.regrown(lo, hi)
        {
            *grid = regrown;
        }
        let updated = match &mut self.exterior {
            Exterior::Flooded(grid) => grid.set_mask(cell, old, mask, &mut *exposure_changed),
            // Open with occluders present means the volume was too large to
            // flood, and it has not shrunk since.
            Exterior::Open => had_occluders,
        };
        if !updated {
            let exterior = Exterior::flood(&self.occluders, self.bounds);
            self.exterior.for_each_sealed(|sealed| {
                if exterior.is_exposed(sealed) {
                    exposure_changed(sealed);
                }
            });
            exterior.for_each_sealed(|sealed| {
                if self.exterior.is_exposed(sealed) {
                    exposure_changed(sealed);
                }
            });
            self.exterior = exterior;
        }
        if self.occluders.is_empty() {
            self.bounds = None;
        }
        true
    }

    /// Whether a face of the block in `cell` should be drawn.
    ///
    /// `toward` is the side of the cell the face lies on or is culled against,
    /// or `None` for geometry strictly inside the cell.
    pub fn face_visible(&self, cell: IVec3, toward: Option<Face>) -> bool {
        let Some(face) = toward else {
            return self.is_exposed(cell);
        };
        let neighbour = cell + face.offset();
        if self.mask(neighbour) & face.opposite().bit() != 0 {
            return false;
        }
        // The cell's own exposure keeps recessed faces that carry a cullface
        // drawn when the block is seen from another side.
        self.is_exposed(neighbour) || self.is_exposed(cell)
    }

    /// Whether open space in `cell` connects to the outside of the structure.
    pub fn is_exposed(&self, cell: IVec3) -> bool {
        self.exterior.is_exposed(cell)
    }

    fn mask(&self, cell: IVec3) -> u8 {
        self.occluders.get(&cell).copied().unwrap_or(0)
    }
}

fn grow(bounds: Option<(IVec3, IVec3)>, cell: IVec3) -> Option<(IVec3, IVec3)> {
    Some(match bounds {
        Some((lo, hi)) => (lo.min(cell), hi.max(cell)),
        None => (cell, cell),
    })
}

impl Exterior {
    /// Floods the space around `occluders`, all of which lie within `bounds`.
    fn flood(occluders: &HashMap<IVec3, u8>, bounds: Option<(IVec3, IVec3)>) -> Self {
        let Some((lo, hi)) = bounds else {
            return Self::Open;
        };
        let Some(mut grid) = Grid::new(lo, hi) else {
            log::warn!(
                "structure bounds {lo}..={hi} are too large to flood-fill; \
                 enclosed cavities will not be culled"
            );
            return Self::Open;
        };
        for (cell, mask) in occluders {
            let i = grid.index(*cell).expect("occluder inside its bounds");
            grid.cells[i] = *mask;
        }
        grid.cells[0] |= REACHED;
        let start = grid.min;
        grid.spread(vec![start], &mut |_| {});
        Self::Flooded(grid)
    }

    fn is_exposed(&self, cell: IVec3) -> bool {
        match self {
            Self::Open => true,
            Self::Flooded(grid) => grid
                .index(cell)
                .is_none_or(|i| grid.cells[i] & REACHED != 0),
        }
    }

    /// Calls `visit` for every cell that is not exposed.
    fn for_each_sealed(&self, mut visit: impl FnMut(IVec3)) {
        let Self::Flooded(grid) = self else {
            return;
        };
        let mut cells = grid.cells.iter();
        for z in 0..grid.size.z {
            for y in 0..grid.size.y {
                for x in 0..grid.size.x {
                    if cells.next().is_some_and(|cell| cell & REACHED == 0) {
                        visit(grid.min + IVec3::new(x, y, z));
                    }
                }
            }
        }
    }
}

impl Grid {
    /// An unflooded grid around the box `lo..=hi`, with spare room when the
    /// flood limit allows it. `None` when even a tight fit exceeds the limit.
    fn new(lo: IVec3, hi: IVec3) -> Option<Self> {
        [Config::CAVITY_GRID_MARGIN, 1]
            .into_iter()
            .find_map(|margin| {
                let dims: [i64; 3] =
                    std::array::from_fn(|i| hi[i] as i64 - lo[i] as i64 + 1 + 2 * margin as i64);
                let volume = dims
                    .iter()
                    .try_fold(1i64, |volume, dim| volume.checked_mul(*dim))
                    .filter(|volume| *volume <= Config::MAX_CAVITY_FLOOD_CELLS)?;
                Some(Self {
                    min: lo - IVec3::splat(margin),
                    size: IVec3::new(dims[0] as i32, dims[1] as i32, dims[2] as i32),
                    cells: vec![0; volume as usize],
                })
            })
    }

    /// A grid around the box `lo..=hi`, which holds every occluder, keeping
    /// this grid's cells where the two overlap. Cells this grid does not
    /// cover lie outside every occluder it was flooded around, so they are
    /// reached. `None` when the box exceeds the flood limit.
    fn regrown(&self, lo: IVec3, hi: IVec3) -> Option<Self> {
        let mut grid = Self::new(lo, hi)?;
        grid.cells.fill(REACHED);
        let from = self.min.max(grid.min);
        let to = (self.min + self.size).min(grid.min + grid.size);
        if from.cmplt(to).all() {
            let len = (to.x - from.x) as usize;
            for z in from.z..to.z {
                for y in from.y..to.y {
                    let row = IVec3::new(from.x, y, z);
                    let src = self.index(row).expect("row in the old grid");
                    let dst = grid.index(row).expect("row in the new grid");
                    grid.cells[dst..dst + len].copy_from_slice(&self.cells[src..src + len]);
                }
            }
        }
        Some(grid)
    }

    fn index(&self, cell: IVec3) -> Option<usize> {
        let p = cell - self.min;
        if p.cmplt(IVec3::ZERO).any() || p.cmpge(self.size).any() {
            return None;
        }
        let (sx, sy) = (self.size.x as usize, self.size.y as usize);
        Some(p.x as usize + sx * (p.y as usize + sy * p.z as usize))
    }

    /// Whether `cell` is in the grid and off its outermost layer.
    fn is_interior(&self, cell: IVec3) -> bool {
        let p = cell - self.min;
        p.cmpge(IVec3::ONE).all() && p.cmplt(self.size - IVec3::ONE).all()
    }

    /// Index of the neighbour on the `face` side of `cell`, when both are in
    /// the grid and neither covers the boundary between them.
    fn passage(&self, cell: IVec3, face: Face) -> Option<usize> {
        if self.cells[self.index(cell)?] & face.bit() != 0 {
            return None;
        }
        let i = self.index(cell + face.offset())?;
        (self.cells[i] & face.opposite().bit() == 0).then_some(i)
    }

    /// Continues the flood from the reached cells in `stack`, calling
    /// `reached` for each cell it newly reaches.
    fn spread(&mut self, mut stack: Vec<IVec3>, reached: &mut impl FnMut(IVec3)) {
        while let Some(cell) = stack.pop() {
            let here = self.cells[self.index(cell).expect("stacked cell in bounds")];
            for face in Face::ALL {
                if here & face.bit() != 0 {
                    continue;
                }
                let next = cell + face.offset();
                let Some(i) = self.index(next) else {
                    continue;
                };
                let there = self.cells[i];
                if there & (REACHED | face.opposite().bit()) != 0 {
                    continue;
                }
                self.cells[i] = there | REACHED;
                reached(next);
                stack.push(next);
            }
        }
    }

    /// Changes the mask of `cell` from `old` to `new` and repairs the flood
    /// around it. Returns `false` when that takes a fresh flood: the cell is
    /// outside the grid's interior (the grid could not be enlarged), or
    /// covering its sides may have cut some space off from the exterior.
    fn set_mask(
        &mut self,
        cell: IVec3,
        old: u8,
        new: u8,
        exposure_changed: &mut impl FnMut(IVec3),
    ) -> bool {
        if !self.is_interior(cell) {
            return false;
        }
        let i = self.index(cell).expect("interior cell in bounds");
        let was_reached = self.cells[i] & REACHED != 0;

        // Cells the flood passed between by way of a boundary this change
        // covers. All space stays reachable as long as these still connect
        // to each other some other way.
        let mut severed: Vec<IVec3> = Vec::new();
        if was_reached {
            for face in Face::ALL {
                if new & !old & face.bit() != 0 && self.passage(cell, face).is_some() {
                    severed.push(cell + face.offset());
                }
            }
        }
        self.cells[i] = new | (self.cells[i] & REACHED);
        if was_reached {
            if Face::ALL
                .into_iter()
                .any(|face| self.passage(cell, face).is_some())
            {
                severed.push(cell);
            } else {
                self.cells[i] &= !REACHED;
                exposure_changed(cell);
            }
            if !self.connected_nearby(cell, &severed) {
                return false;
            }
        }

        // Uncovered sides let the flood into the cell, and on through it.
        if self.cells[i] & REACHED == 0
            && Face::ALL.into_iter().any(|face| {
                self.passage(cell, face)
                    .is_some_and(|n| self.cells[n] & REACHED != 0)
            })
        {
            self.cells[i] |= REACHED;
            exposure_changed(cell);
        }
        if self.cells[i] & REACHED != 0 {
            self.spread(vec![cell], exposure_changed);
        }
        true
    }

    /// Whether the reached cells in `terminals`, all within one step of
    /// `centre` on every axis, connect to each other through reached cells
    /// that are also within one step of it.
    fn connected_nearby(&self, centre: IVec3, terminals: &[IVec3]) -> bool {
        let Some(&first) = terminals.first() else {
            return true;
        };
        let nearby = |cell: IVec3| (cell - centre).abs().max_element() <= 1;
        let bit = |cell: IVec3| {
            let d = cell - centre + IVec3::ONE;
            1u32 << (d.x + 3 * d.y + 9 * d.z)
        };
        let mut seen = bit(first);
        let mut stack = vec![first];
        while let Some(cell) = stack.pop() {
            for face in Face::ALL {
                let next = cell + face.offset();
                if !nearby(next) || seen & bit(next) != 0 {
                    continue;
                }
                if self
                    .passage(cell, face)
                    .is_some_and(|i| self.cells[i] & REACHED != 0)
                {
                    seen |= bit(next);
                    stack.push(next);
                }
            }
        }
        terminals.iter().all(|cell| seen & bit(*cell) != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: u8 = 0b11_1111;

    /// 3x3x3 block of full cubes with the centre cell left empty.
    fn hollow_shell() -> Vec<(IVec3, u8)> {
        let mut cells = Vec::new();
        for x in 0..3 {
            for y in 0..3 {
                for z in 0..3 {
                    let cell = IVec3::new(x, y, z);
                    if cell != IVec3::ONE {
                        cells.push((cell, FULL));
                    }
                }
            }
        }
        cells
    }

    #[test]
    fn empty_world_exposes_everything() {
        let vis = Visibility::compute([]);
        assert!(vis.is_exposed(IVec3::ZERO));
        assert!(vis.face_visible(IVec3::ZERO, Some(Face::Up)));
        assert!(vis.face_visible(IVec3::ZERO, None));
    }

    #[test]
    fn facing_full_blocks_hide_their_shared_faces() {
        let vis = Visibility::compute([(IVec3::ZERO, FULL), (IVec3::X, FULL)]);
        assert!(!vis.face_visible(IVec3::ZERO, Some(Face::East)));
        assert!(!vis.face_visible(IVec3::X, Some(Face::West)));
        for face in [Face::West, Face::Up, Face::Down, Face::North, Face::South] {
            assert!(vis.face_visible(IVec3::ZERO, Some(face)), "{face:?}");
        }
    }

    #[test]
    fn neighbour_only_hides_the_side_it_covers() {
        // The neighbour to the east covers only its own east side.
        let vis = Visibility::compute([(IVec3::ZERO, FULL), (IVec3::X, Face::East.bit())]);
        assert!(vis.face_visible(IVec3::ZERO, Some(Face::East)));
    }

    #[test]
    fn sealed_cavity_hides_the_faces_lining_it() {
        let vis = Visibility::compute(hollow_shell());
        assert!(!vis.is_exposed(IVec3::ONE));
        // Faces looking into the cavity.
        assert!(!vis.face_visible(IVec3::new(0, 1, 1), Some(Face::East)));
        assert!(!vis.face_visible(IVec3::new(1, 2, 1), Some(Face::Down)));
        // Outer faces of the same blocks.
        assert!(vis.face_visible(IVec3::new(0, 1, 1), Some(Face::West)));
        assert!(vis.face_visible(IVec3::new(1, 2, 1), Some(Face::Up)));
        // A non-occluding block sitting inside the cavity is hidden entirely.
        assert!(!vis.face_visible(IVec3::ONE, None));
    }

    #[test]
    fn opening_the_cavity_reveals_its_lining() {
        let mut cells = hollow_shell();
        cells.retain(|(cell, _)| *cell != IVec3::new(1, 2, 1));
        let vis = Visibility::compute(cells);
        assert!(vis.is_exposed(IVec3::ONE));
        assert!(vis.face_visible(IVec3::new(0, 1, 1), Some(Face::East)));
        assert!(vis.face_visible(IVec3::ONE, None));
    }

    #[test]
    fn non_occluding_block_does_not_seal_a_cavity() {
        let mut cells = hollow_shell();
        for (cell, mask) in &mut cells {
            if *cell == IVec3::new(1, 2, 1) {
                *mask = 0; // e.g. glass or a fence
            }
        }
        let vis = Visibility::compute(cells);
        assert!(vis.is_exposed(IVec3::ONE));
        assert!(vis.face_visible(IVec3::new(0, 1, 1), Some(Face::East)));
    }

    #[test]
    fn partial_occluder_seals_through_its_covered_side() {
        // The lid covers only its top side (like an upper slab): the cavity
        // and the lid's own cell are sealed, but the lid's top stays visible.
        let lid = IVec3::new(1, 2, 1);
        let mut cells = hollow_shell();
        for (cell, mask) in &mut cells {
            if *cell == lid {
                *mask = Face::Up.bit();
            }
        }
        let vis = Visibility::compute(cells);
        assert!(!vis.is_exposed(IVec3::ONE));
        assert!(!vis.is_exposed(lid));
        assert!(!vis.face_visible(lid, None));
        assert!(!vis.face_visible(IVec3::new(0, 1, 1), Some(Face::East)));
        assert!(vis.face_visible(lid, Some(Face::Up)));
    }

    #[test]
    fn oversized_bounds_fall_back_to_neighbour_culling() {
        let far = IVec3::new(1_000_000, 1_000_000, 1_000_000);
        let vis = Visibility::compute([(IVec3::ZERO, FULL), (IVec3::X, FULL), (far, FULL)]);
        assert!(vis.is_exposed(IVec3::new(5, 5, 5)));
        assert!(!vis.face_visible(IVec3::ZERO, Some(Face::East)));
        assert!(vis.face_visible(IVec3::ZERO, Some(Face::West)));
    }

    /// Checks `vis` against a fresh computation from `cells` over the box
    /// `lo..hi`, and that `reported` names every cell whose exposure differs
    /// from `before`. Returns the exposure of each cell in the box.
    fn assert_matches_fresh(
        vis: &Visibility,
        cells: &HashMap<IVec3, u8>,
        (lo, hi): (i32, i32),
        before: &HashMap<IVec3, bool>,
        reported: &[IVec3],
    ) -> HashMap<IVec3, bool> {
        let fresh = Visibility::compute(cells.iter().map(|(cell, mask)| (*cell, *mask)));
        let mut exposure = HashMap::new();
        for x in lo..hi {
            for y in lo..hi {
                for z in lo..hi {
                    let cell = IVec3::new(x, y, z);
                    let exposed = vis.is_exposed(cell);
                    assert_eq!(exposed, fresh.is_exposed(cell), "exposure of {cell}");
                    if before.get(&cell).is_some_and(|was| *was != exposed) {
                        assert!(reported.contains(&cell), "{cell} changed unreported");
                    }
                    for face in Face::ALL {
                        assert_eq!(
                            vis.face_visible(cell, Some(face)),
                            fresh.face_visible(cell, Some(face)),
                            "{face:?} of {cell}"
                        );
                    }
                    exposure.insert(cell, exposed);
                }
            }
        }
        exposure
    }

    #[test]
    fn single_cell_edits_match_a_fresh_computation() {
        // A small deterministic generator keeps the edits repeatable.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |bound: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % bound
        };
        let mut cells: HashMap<IVec3, u8> = HashMap::new();
        let mut vis = Visibility::default();
        let mut exposure = HashMap::new();
        for _ in 0..600 {
            // Mostly a tight 4x4x4 box, so cavities form and open often.
            let span = if next(20) == 0 { 5 } else { 4 };
            let cell = IVec3::new(next(span) as i32, next(span) as i32, next(span) as i32);
            let mask = match next(8) {
                0..=3 => FULL,
                4 | 5 => 0,
                6 => Face::Up.bit(),
                _ => next(64) as u8,
            };
            let mut reported = Vec::new();
            let changed = vis.set_mask(cell, mask, &mut |cell| reported.push(cell));
            assert_eq!(changed, cells.get(&cell).copied().unwrap_or(0) != mask);
            if mask == 0 {
                cells.remove(&cell);
            } else {
                cells.insert(cell, mask);
            }
            exposure = assert_matches_fresh(&vis, &cells, (-1, 6), &exposure, &reported);
        }
    }

    #[test]
    fn sealing_and_opening_a_cavity_reports_its_cells() {
        let lid = IVec3::new(1, 2, 1);
        let mut vis = Visibility::compute(hollow_shell());
        let mut reported = Vec::new();
        assert!(vis.set_mask(lid, 0, &mut |cell| reported.push(cell)));
        assert!(reported.contains(&IVec3::ONE));
        assert!(reported.contains(&lid));
        assert!(vis.is_exposed(IVec3::ONE));

        reported.clear();
        assert!(vis.set_mask(lid, FULL, &mut |cell| reported.push(cell)));
        assert!(reported.contains(&IVec3::ONE));
        assert!(!vis.is_exposed(IVec3::ONE));
    }

    #[test]
    fn unchanged_mask_reports_nothing() {
        let mut vis = Visibility::compute(hollow_shell());
        let mut reported = Vec::new();
        assert!(!vis.set_mask(IVec3::ZERO, FULL, &mut |cell| reported.push(cell)));
        assert!(!vis.set_mask(IVec3::ONE, 0, &mut |cell| reported.push(cell)));
        assert!(reported.is_empty());
    }

    #[test]
    fn building_past_the_flooded_volume_keeps_cavities_sealed() {
        let mut cells: HashMap<IVec3, u8> = hollow_shell().into_iter().collect();
        let mut vis = Visibility::compute(hollow_shell());
        let mut exposure = HashMap::new();
        // Each step lands well outside the grid the last flood allocated.
        for step in 1..4 {
            let cell = IVec3::splat(step * 3 * Config::CAVITY_GRID_MARGIN);
            let mut reported = Vec::new();
            assert!(vis.set_mask(cell, FULL, &mut |cell| reported.push(cell)));
            cells.insert(cell, FULL);
            assert!(!vis.is_exposed(IVec3::ONE));
            let hi = cell.x + 2;
            exposure = assert_matches_fresh(&vis, &cells, (-2, hi), &exposure, &reported);
        }
    }

    #[test]
    fn building_onto_an_oversized_structure_keeps_neighbour_culling() {
        let far = IVec3::new(1_000_000, 1_000_000, 1_000_000);
        let mut vis = Visibility::compute([(IVec3::ZERO, FULL), (far, FULL)]);
        assert!(vis.set_mask(IVec3::X, FULL, &mut |_| {}));
        assert!(!vis.face_visible(IVec3::ZERO, Some(Face::East)));
        assert!(vis.is_exposed(IVec3::ONE));
    }
}
