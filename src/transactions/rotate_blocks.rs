use std::collections::{HashMap, HashSet};

use glam::IVec3;

use super::Transaction;
use crate::models::Face;
use crate::world::{BlockState, World};

/// Turns the blocks in a set of cells about one axis by any angle,
/// clockwise as seen looking at the positive end of the axis from outside,
/// as the Rotate tool turns a block clicked on that face. A block that is
/// not turned and stands in a cell a turned block lands in is replaced by it.
///
/// Nothing is kept between one rotation and the next: each is worked out
/// from the blocks as they stand.
///
/// **The pivot.** The axis goes through the blocks' centre of gravity, to
/// the nearest half cell ([`snapped_centre`]): the middle of a block, of an
/// edge between two or of a corner between four. A half turn about any of
/// those puts blocks in whole cells, so it leaves a shape that looks the
/// same from both sides exactly where it was. A quarter turn needs the
/// middle of a block or a corner: a shape centred on an edge turns about the
/// block beside it and then about the corner beside that, in turn
/// ([`quarter_pivot`]), so two quarter turns are the half turn.
/// [`Self::with_pivot`] gives the middle of a block to turn about instead.
///
/// **Between quarter turns** the blocks move around the pivot in square
/// rings, each by the angle's share of its ring to the nearest cell
/// ([`turn_in_rings`]). Every block has a cell of its own, and a row through
/// the pivot stays an unbroken line.
///
/// **Adding up.** Rounding to whole cells does not add up by itself, so a
/// rotation first works out how far the blocks already are from standing
/// square to the grid ([`rest_pose`]): it turns them back by each sixth of a
/// quarter turn and measures the fourth moment of the shape about its centre
/// of gravity, which is real when the shape is square to the grid. From that
/// pose it turns them by the angle they had and the angle asked for
/// together. So three turns of 30 degrees are one of 90, three of
/// 60 are one of 180, and two of 45 are one of 90.
///
/// That holds for a shape that has a pose square to the grid, such as a
/// row, a wall or a box. A lopsided shape has no such pose and is taken from
/// the pose in which its blocks line up best, which is right for most
/// things built of rows and walls but is a judgement. A shape only a block
/// or two across has too few places to go: three blocks in a row cannot
/// show a turn of 30 degrees and one of 60 apart, and a turn of 15 degrees
/// needs a shape reaching three blocks from its pivot. Blocks of several
/// kinds filling whole rings look the same in every pose. For those, and
/// for angles that are not multiples of 15 degrees, turns add up only
/// nearly. Quarter and half turns are always exact.
///
/// A block's state turns a quarter turn each time the block passes a corner
/// of its ring ([`Turned::quarter_turns`]). The state placed is the one
/// [`Self::with_states`] gives for the block's state and its quarter turns,
/// which the caller turns about [`Self::about`]; a state it has none for is
/// kept.
pub struct RotateBlocks {
    cells: Vec<IVec3>,
    axis: usize,
    degrees: f64,
    /// The cell the axis goes through. `None` for the blocks' centre of
    /// gravity.
    pivot: Option<IVec3>,
    /// The state a block state becomes after a number of quarter turns.
    turned: HashMap<(BlockState, u8), BlockState>,
    /// The blocks `apply` took out of their cells, for undo.
    lifted: Vec<(IVec3, BlockState)>,
    /// The blocks `apply` put down, in their cells, for undo.
    placed: Vec<(IVec3, BlockState)>,
    /// The blocks the placed ones replaced, in the cells they stood in,
    /// captured by `apply` for undo.
    replaced: Vec<(IVec3, BlockState)>,
}

/// Where a rotation takes one block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turned {
    /// The cell the block is in.
    pub from: IVec3,
    /// The cell it goes to.
    pub to: IVec3,
    /// How many quarter turns its state takes, clockwise as seen looking at
    /// [`RotateBlocks::about`]: 0 to 3.
    pub quarter_turns: u8,
}

impl RotateBlocks {
    /// `cells` are the cells whose blocks turn; empty ones are ignored.
    /// `axis` is 0, 1 or 2 for X, Y or Z.
    pub fn new(cells: Vec<IVec3>, axis: usize, degrees: f64) -> Self {
        Self {
            cells,
            axis,
            degrees: if degrees.is_finite() { degrees } else { 0.0 },
            pivot: None,
            turned: HashMap::new(),
            lifted: Vec::new(),
            placed: Vec::new(),
            replaced: Vec::new(),
        }
    }

    /// This rotation with its axis through the centre of the cell `pivot`
    /// instead of the blocks' centre of gravity. Only its two coordinates
    /// across the axis matter.
    pub fn with_pivot(mut self, pivot: IVec3) -> Self {
        self.pivot = Some(pivot);
        self
    }

    /// The cell nearest the centre of gravity of `cells`, each counted once.
    /// Half way between two cells it is the higher one. `None` when there
    /// are no cells.
    pub fn centre(cells: &[IVec3]) -> Option<IVec3> {
        let count = i64::try_from(cells.len()).ok().filter(|count| *count > 0)?;
        let sum = cells
            .iter()
            .fold(glam::I64Vec3::ZERO, |sum, cell| sum + cell.as_i64vec3());
        // The mean to the nearest whole cell.
        let nearest = (sum * 2 + count).div_euclid(glam::I64Vec3::splat(2 * count));
        Some(nearest.as_ivec3())
    }

    /// This rotation placing `turned[(state, quarter_turns)]` for a block in
    /// `state` that takes that many quarter turns.
    pub fn with_states(mut self, turned: HashMap<(BlockState, u8), BlockState>) -> Self {
        self.turned = turned;
        self
    }

    /// The face block states turn about: the positive end of the axis.
    pub fn about(&self) -> Face {
        [Face::East, Face::Up, Face::South][self.axis]
    }

    /// The cells that hold a block in `world`, in order and once each.
    fn blocks(&self, world: &World) -> Vec<IVec3> {
        let mut blocks: Vec<IVec3> = self
            .cells
            .iter()
            .copied()
            .filter(|cell| world.is_occupied(*cell))
            .collect();
        blocks.sort_by_key(|cell| cell.to_array());
        blocks.dedup();
        blocks
    }

    /// Where the rotation takes each block as `world` stands, whether or not
    /// the cell it goes to is empty. No two blocks go to the same cell.
    pub fn image(&self, world: &World) -> Vec<Turned> {
        let blocks = self.blocks(world);
        if blocks.is_empty() {
            return Vec::new();
        }
        // The two axes of the plane of the turn, in the order that makes a
        // clockwise quarter turn take `(u, v)` to `(v, -u)` whichever axis
        // it is about.
        let plane = [(self.axis + 1) % 3, (self.axis + 2) % 3];
        let mut shape = Shape {
            at: blocks
                .iter()
                .map(|cell| [cell[plane[0]].into(), cell[plane[1]].into()])
                .collect(),
            layers: blocks.iter().map(|cell| cell[self.axis].into()).collect(),
            quarter_turns: vec![0; blocks.len()],
        };
        let given = self.pivot.map(|pivot| {
            [
                2 * i64::from(pivot[plane[0]]),
                2 * i64::from(pivot[plane[1]]),
            ]
        });
        shape.turn(self.degrees, given);
        blocks
            .into_iter()
            .zip(shape.at.iter().zip(&shape.quarter_turns))
            .map(|(from, (at, quarter_turns))| {
                let mut to = from;
                to[plane[0]] = at[0] as i32;
                to[plane[1]] = at[1] as i32;
                Turned {
                    from,
                    to,
                    quarter_turns: *quarter_turns,
                }
            })
            .collect()
    }
}

/// A place in the plane of a turn. A cell is given by its two coordinates; a
/// pivot is given in half cells, so that it can be the middle of a cell
/// (both even) or a corner between four (both odd).
type Flat = [i64; 2];

/// The angles a shape can stand at past a pose square to the grid: each
/// sixth of a quarter turn.
const POSES: [f64; 6] = [0.0, 15.0, 30.0, 45.0, 60.0, 75.0];

/// How far, in half cells, the pivot of a shape part way through a turn can
/// be from its centre of gravity.
const PIVOT_REACH: f64 = 1.7;

/// The blocks of a rotation in the plane of the turn.
struct Shape {
    /// The cell of each block.
    at: Vec<Flat>,
    /// How far along the axis each block is.
    layers: Vec<i64>,
    /// The quarter turns each block's state has taken: 0 to 3.
    quarter_turns: Vec<u8>,
}

impl Shape {
    /// Turns the blocks by `degrees`: back to their pose square to the grid
    /// ([`rest_pose`]), then on by the angle that pose was at and `degrees`
    /// together, a quarter turn at a time and then the rest. About `given`,
    /// or about the pivots their centre of gravity gives.
    fn turn(&mut self, degrees: f64, given: Option<Flat>) {
        let (pivot, pose) = rest_pose(&self.at, &self.layers, degrees, given);
        turn_in_rings(&mut self.at, &mut self.quarter_turns, pivot, -pose);
        let whole = (pose + degrees).rem_euclid(360.0);
        let mut quarters = (whole / 90.0).floor();
        let mut rest = whole - quarters * 90.0;
        // An angle a hair off a quarter turn, from the arithmetic above.
        if rest > 90.0 - 1e-9 {
            quarters += 1.0;
            rest = 0.0;
        } else if rest < 1e-9 {
            rest = 0.0;
        }
        for _ in 0..quarters as u32 % 4 {
            let pivot = given.unwrap_or_else(|| quarter_pivot(&self.at));
            turn_in_rings(&mut self.at, &mut self.quarter_turns, pivot, 90.0);
        }
        if rest > 0.0 {
            let pivot = given.unwrap_or_else(|| quarter_pivot(&self.at));
            turn_in_rings(&mut self.at, &mut self.quarter_turns, pivot, rest);
        }
    }
}

/// The centre of gravity of the blocks at `at` to the nearest half cell, in
/// half cells. Half way between a whole cell and a half it is the whole one,
/// which a quarter turn about the middle of a cell or a corner keeps so.
fn snapped_centre(at: &[Flat]) -> Flat {
    let count = at.len() as i128;
    [0, 1].map(|axis| {
        let sum: i128 = at.iter().map(|cell| i128::from(cell[axis])).sum();
        let below = (2 * sum).div_euclid(count);
        let over = 2 * (2 * sum).rem_euclid(count);
        let up = over > count || (over == count && below % 2 != 0);
        (below + i128::from(up)) as i64
    })
}

/// The point a quarter turn of the blocks at `at` is about, in half cells:
/// their centre ([`snapped_centre`]) when that is the middle of a cell or a
/// corner. A centre on the edge between two cells side by side along the
/// first axis gives the middle of the lower cell, and one on the edge
/// between two along the second gives the corner past it, so that the
/// second of two quarter turns brings the centre back to where it was.
fn quarter_pivot(at: &[Flat]) -> Flat {
    let centre = snapped_centre(at);
    match [centre[0].rem_euclid(2), centre[1].rem_euclid(2)] {
        [1, 0] => [centre[0] - 1, centre[1]],
        [0, 1] => [centre[0] + 1, centre[1]],
        _ => centre,
    }
}

/// The fourth moment of the blocks at `at` about their centre of gravity,
/// as the real and imaginary parts of the sum of `(u + iv)^4` over their
/// offsets from it, times the fourth power of their number so that it is
/// whole. A quarter turn leaves it as it is. It is real when the shape is
/// the same either side of a line along an axis or a diagonal, and greatest
/// when its blocks lie along the axes, as a row does. `None` when it is too
/// large to work out.
fn fourth_moment(at: &[Flat]) -> Option<(i128, i128)> {
    let count = at.len() as i128;
    let sum = [0, 1].map(|axis| at.iter().map(|cell| i128::from(cell[axis])).sum::<i128>());
    let mut moment = (0i128, 0i128);
    for cell in at {
        let u = count.checked_mul(cell[0].into())? - sum[0];
        let v = count.checked_mul(cell[1].into())? - sum[1];
        let (uu, vv) = (u.checked_mul(u)?, v.checked_mul(v)?);
        let real = uu
            .checked_mul(uu)?
            .checked_add(vv.checked_mul(vv)?)?
            .checked_sub(uu.checked_mul(vv)?.checked_mul(6)?)?;
        let imaginary = u.checked_mul(v)?.checked_mul(4)?.checked_mul(uu - vv)?;
        moment = (
            moment.0.checked_add(real)?,
            moment.1.checked_add(imaginary)?,
        );
    }
    Some(moment)
}

/// How well the blocks at `at`, in their `layers`, line up with the grid: the
/// sum of the squares of the lengths of their unbroken runs along the two
/// axes of the plane. Blocks in straight rows score more than the same
/// blocks out of line.
fn straightness(at: &[Flat], layers: &[i64]) -> i128 {
    let blocks: HashSet<(i64, Flat)> = layers.iter().copied().zip(at.iter().copied()).collect();
    let mut sum = 0;
    for (layer, cell) in &blocks {
        for along in [[1, 0], [0, 1]] {
            let before = [cell[0] - along[0], cell[1] - along[1]];
            if blocks.contains(&(*layer, before)) {
                continue;
            }
            // The first block of a run.
            let mut length: i128 = 1;
            let mut next = [cell[0] + along[0], cell[1] + along[1]];
            while blocks.contains(&(*layer, next)) {
                length += 1;
                next = [next[0] + along[0], next[1] + along[1]];
            }
            sum += length * length;
        }
    }
    sum
}

/// The pose the blocks at `at`, in their `layers`, are a turn on from, for a
/// rotation by `degrees`: the pivot they were turned about, in half cells,
/// and the angle they were turned by, one of [`POSES`]. Turning them back by
/// that angle about that pivot gives the pose.
///
/// Of the poses they could have come from, one square to the grid is taken:
/// where the fourth moment is real ([`fourth_moment`]), and the one where it
/// is greatest, which is where the blocks lie most along the axes. A
/// lopsided shape has no such pose, and the pose in which its blocks line up
/// best is taken ([`straightness`]). When several poses are as good, as for
/// a shape too small to show every angle, the angle that is a whole number
/// of turns by `degrees` is taken before the others, and the smaller before
/// the larger.
///
/// With no pivot `given`, the pivot of a pose is the one a quarter turn of
/// it is about ([`quarter_pivot`]), found by trying those within
/// [`PIVOT_REACH`] of the blocks' centre of gravity.
fn rest_pose(at: &[Flat], layers: &[i64], degrees: f64, given: Option<Flat>) -> (Flat, f64) {
    let own = given.unwrap_or_else(|| quarter_pivot(at));
    if fourth_moment(at).is_none() {
        return (own, 0.0);
    }
    let count = at.len() as f64;
    let centre =
        [0, 1].map(|axis| 2.0 * at.iter().map(|cell| cell[axis] as f64).sum::<f64>() / count);
    // The angles reached by turning by `degrees` over and over.
    let part = degrees.rem_euclid(90.0);
    let step = ((part - part.round()).abs() < 1e-9).then(|| gcd(part.round() as i64, 90));

    let mut best: Option<((u8, i128, bool, usize, i64, Flat), Flat, f64)> = None;
    let mut turned = Vec::with_capacity(at.len());
    let mut unused = vec![0; at.len()];
    for (index, pose) in POSES.into_iter().enumerate() {
        let pivots: Vec<Flat> = if given.is_some() || index == 0 {
            vec![own]
        } else {
            let low = [centre[0].floor() as i64, centre[1].floor() as i64];
            (low[0] - 2..=low[0] + 3)
                .flat_map(|u| (low[1] - 2..=low[1] + 3).map(move |v| [u, v]))
                .filter(|pivot| (pivot[0] - pivot[1]) % 2 == 0)
                .filter(|pivot| distance_squared(*pivot, centre) <= PIVOT_REACH * PIVOT_REACH)
                .collect()
        };
        for pivot in pivots {
            turned.clear();
            turned.extend_from_slice(at);
            turn_in_rings(&mut turned, &mut unused, pivot, -pose);
            if given.is_none() && index != 0 && quarter_pivot(&turned) != pivot {
                continue;
            }
            let Some((real, imaginary)) = fourth_moment(&turned) else {
                continue;
            };
            // Least is best.
            let (rank, worth) = if imaginary == 0 {
                (0, -real)
            } else {
                (1, -straightness(&turned, layers))
            };
            let off_step = step.is_none_or(|step| (pose.round() as i64) % step != 0);
            let far = (distance_squared(pivot, centre) * 1e9).round() as i64;
            let key = (rank, worth, off_step, index, far, pivot);
            if best.as_ref().is_none_or(|(least, ..)| key < *least) {
                best = Some((key, pivot, pose));
            }
        }
    }
    best.map_or((own, 0.0), |(_, pivot, pose)| (pivot, pose))
}

/// The square of the distance from `pivot` to `centre`, both in half cells.
fn distance_squared(pivot: Flat, centre: [f64; 2]) -> f64 {
    (pivot[0] as f64 - centre[0]).powi(2) + (pivot[1] as f64 - centre[1]).powi(2)
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a.abs() } else { gcd(b, a % b) }
}

/// Turns the blocks at `at` about `pivot`, given in half cells, by `degrees`
/// from -90 to 90, and adds the quarter turns each block's state takes to
/// `quarter_turns`.
///
/// The cells around the pivot lie in square rings. The ring whose sides are
/// `ring` half cells from the pivot has `ring` cells a side, and a block
/// moves around its own ring by the angle's share of it to the nearest cell:
/// a whole side for a quarter turn, which is the exact quarter turn. A turn
/// back is the same number of cells the other way, so it undoes the turn
/// forward by the same angle exactly.
///
/// A cell's place on its ring is counted clockwise from the corner where
/// both coordinates are greatest, so each side starts at a corner. The
/// state takes a quarter turn for each corner the block passes. A block on
/// the pivot stays put, and its state takes the quarter turn nearest the
/// angle.
fn turn_in_rings(at: &mut [Flat], quarter_turns: &mut [u8], pivot: Flat, degrees: f64) {
    let share = degrees / 90.0;
    for (cell, quarter_turns) in at.iter_mut().zip(quarter_turns) {
        let (u, v) = (2 * cell[0] - pivot[0], 2 * cell[1] - pivot[1]);
        let ring = u.abs().max(v.abs());
        let passed = if ring == 0 {
            share.abs().round() as i64 * if share < 0.0 { -1 } else { 1 }
        } else {
            let place = if u == ring && v > -ring {
                (ring - v) / 2
            } else if v == -ring && u > -ring {
                ring + (ring - u) / 2
            } else if u == -ring && v < ring {
                2 * ring + (ring + v) / 2
            } else {
                3 * ring + (ring + u) / 2
            };
            let steps = (ring as f64 * share.abs()).round() as i64;
            let moved = place + if share < 0.0 { -steps } else { steps };
            let along = 2 * moved.rem_euclid(ring);
            let side = moved.div_euclid(ring);
            let (u, v) = match side.rem_euclid(4) {
                0 => (ring, ring - along),
                1 => (ring - along, -ring),
                2 => (-ring, along - ring),
                _ => (along - ring, ring),
            };
            *cell = [(u + pivot[0]) / 2, (v + pivot[1]) / 2];
            side - place / ring
        };
        *quarter_turns = (i64::from(*quarter_turns) + passed).rem_euclid(4) as u8;
    }
}

impl Transaction for RotateBlocks {
    /// Does nothing and returns `false` when none of the cells holds a block
    /// or the rotation leaves every block where and as it is.
    fn apply(&mut self, world: &mut World) -> bool {
        self.replaced.clear();
        self.lifted.clear();
        self.placed.clear();
        for block in self.image(world) {
            let Some(before) = world.get(block.from).cloned() else {
                continue;
            };
            let after = self
                .turned
                .get(&(before.clone(), block.quarter_turns))
                .unwrap_or(&before)
                .clone();
            self.lifted.push((block.from, before));
            self.placed.push((block.to, after));
        }
        if self.lifted == self.placed {
            self.lifted.clear();
            self.placed.clear();
            return false;
        }
        // Every block is lifted before any is put down, so one may land in
        // a cell another left.
        for (cell, _) in &self.lifted {
            world.remove(*cell);
        }
        for (cell, state) in &self.placed {
            if let Some(standing) = world.get(*cell).cloned() {
                world.remove(*cell);
                self.replaced.push((*cell, standing));
            }
            world.place(*cell, state);
        }
        true
    }

    /// Puts the blocks back as they were and restores the ones they
    /// replaced. Left alone unless every block is still where it was put
    /// and the cells they left are still empty.
    fn undo(&self, world: &mut World) {
        let targets: HashSet<IVec3> = self.placed.iter().map(|(cell, _)| *cell).collect();
        let unchanged = self
            .placed
            .iter()
            .all(|(cell, state)| world.get(*cell) == Some(state))
            && self
                .lifted
                .iter()
                .all(|(cell, _)| targets.contains(cell) || !world.is_occupied(*cell));
        if !unchanged {
            return;
        }
        for target in &targets {
            world.remove(*target);
        }
        for (cell, state) in self.replaced.iter().chain(&self.lifted) {
            world.place(*cell, state);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::transactions::History;
    use crate::transactions::testing::{assert_reversible, snapshot};

    fn state(id: &str) -> BlockState {
        BlockState::default_of(id)
    }

    /// Stone, dirt and glass in a row along X from the origin, with their
    /// cells.
    fn row() -> (World, Vec<IVec3>) {
        let mut world = World::new();
        let cells: Vec<IVec3> = (0..3).map(|x| IVec3::new(x, 0, 0)).collect();
        for (cell, id) in cells.iter().zip(["stone", "dirt", "glass"]) {
            world.place(*cell, &state(id));
        }
        (world, cells)
    }

    /// A world of scattered blocks of several kinds on three layers, none of
    /// them on an axis through the origin: a block on the axis of a turn
    /// stays put, and its state cannot take half a quarter turn.
    fn scattered() -> World {
        let mut world = World::new();
        let ids = ["stone", "dirt", "glass", "sand"];
        let mut seed = 7u32;
        for _ in 0..160 {
            let mut next = |range: i32| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                ((seed >> 16) % range as u32) as i32
            };
            let cell = IVec3::new(next(13) - 6, next(3) + 1, next(11) - 5);
            if cell.x != 0 || cell.z != 0 {
                world.place(cell, &state(ids[next(4) as usize]));
            }
        }
        world
    }

    /// `state` with the quarter turns it has taken written to it, standing
    /// in for the turn the viewport gives a real block.
    fn spun(state: &BlockState, quarter_turns: u8) -> BlockState {
        let before: u8 = state
            .properties
            .get("spin")
            .map_or(0, |spin| spin.parse().unwrap());
        let mut state = state.clone();
        match (before + quarter_turns) % 4 {
            0 => state.properties.remove("spin"),
            spin => state.properties.insert("spin".into(), spin.to_string()),
        };
        state
    }

    /// Turns every block of `world` about `axis` through the origin, one
    /// rotation for each of `angles`, with states that count their quarter
    /// turns ([`spun`]). Returns the blocks afterwards.
    fn after(mut world: World, axis: usize, angles: &[f64]) -> BTreeMap<[i32; 3], BlockState> {
        for degrees in angles {
            let cells: Vec<IVec3> = world.blocks().map(|(cell, _)| cell).collect();
            let rotation = RotateBlocks::new(cells, axis, *degrees).with_pivot(IVec3::ZERO);
            let turned = rotation
                .image(&world)
                .into_iter()
                .map(|block| {
                    let before = world.get(block.from).unwrap().clone();
                    let after = spun(&before, block.quarter_turns);
                    ((before, block.quarter_turns), after)
                })
                .collect();
            rotation.with_states(turned).apply(&mut world);
        }
        snapshot(&world)
    }

    #[test]
    fn rotating_is_reversible_about_every_axis_and_by_any_angle() {
        for axis in 0..3 {
            for degrees in [90.0, 180.0, 270.0, -90.0, 30.0, 45.0, 200.5] {
                let (mut world, mut cells) = row();
                world.place(IVec3::new(5, 4, -4), &state("sand"));
                cells.push(IVec3::new(5, 4, -4));
                // Not among the cells, and in the way of some of the turns.
                world.place(IVec3::new(2, 0, 1), &state("gravel"));
                world.place(IVec3::new(2, 1, 0), &state("gravel"));
                assert_reversible(&mut world, RotateBlocks::new(cells, axis, degrees));
            }
        }
    }

    #[test]
    fn a_quarter_turn_is_clockwise_seen_from_the_positive_end() {
        // From above, east turns to south.
        let (mut world, cells) = row();
        assert!(RotateBlocks::new(cells.clone(), 1, 90.0).apply(&mut world));
        assert_eq!(world.get(IVec3::new(1, 0, -1)), Some(&state("stone")));
        assert_eq!(world.get(IVec3::new(1, 0, 0)), Some(&state("dirt")));
        assert_eq!(world.get(IVec3::new(1, 0, 1)), Some(&state("glass")));
        assert_eq!(world.blocks().count(), 3);

        // The other way round, and three quarter turns is the same.
        for degrees in [-90.0, 270.0, 630.0] {
            let (mut world, cells) = row();
            assert!(RotateBlocks::new(cells, 1, degrees).apply(&mut world));
            assert_eq!(world.get(IVec3::new(1, 0, 1)), Some(&state("stone")));
            assert_eq!(world.get(IVec3::new(1, 0, -1)), Some(&state("glass")));
        }

        // Looking at the south face, east turns to down.
        let (mut world, cells) = row();
        assert!(RotateBlocks::new(cells.clone(), 2, 90.0).apply(&mut world));
        assert_eq!(world.get(IVec3::new(1, 1, 0)), Some(&state("stone")));
        assert_eq!(world.get(IVec3::new(1, -1, 0)), Some(&state("glass")));

        // Looking at the east face, up turns to north.
        let mut world = World::new();
        let cells: Vec<IVec3> = (0..3).map(|y| IVec3::new(0, y, 0)).collect();
        for (cell, id) in cells.iter().zip(["stone", "dirt", "glass"]) {
            world.place(*cell, &state(id));
        }
        assert!(RotateBlocks::new(cells, 0, 90.0).apply(&mut world));
        assert_eq!(world.get(IVec3::new(0, 1, -1)), Some(&state("glass")));
        assert_eq!(world.get(IVec3::new(0, 1, 1)), Some(&state("stone")));
    }

    #[test]
    fn right_angles_are_the_exact_turns() {
        // A quarter turn about Y takes (x, z) to (-z, x), and so on round.
        let world = scattered();
        let cells: Vec<IVec3> = world.blocks().map(|(cell, _)| cell).collect();
        for (degrees, turn) in [
            (90.0, (|c| IVec3::new(-c.z, c.y, c.x)) as fn(IVec3) -> IVec3),
            (180.0, |c| IVec3::new(-c.x, c.y, -c.z)),
            (270.0, |c| IVec3::new(c.z, c.y, -c.x)),
            (360.0, |c| c),
        ] {
            let rotation = RotateBlocks::new(cells.clone(), 1, degrees).with_pivot(IVec3::ZERO);
            for block in rotation.image(&world) {
                assert_eq!(block.to, turn(block.from), "{degrees}");
                assert_eq!(f64::from(block.quarter_turns), degrees / 90.0 % 4.0);
            }
        }
    }

    #[test]
    fn two_eighth_turns_are_a_quarter_turn() {
        for axis in 0..3 {
            let quarter = after(scattered(), axis, &[90.0]);
            assert_eq!(after(scattered(), axis, &[45.0, 45.0]), quarter, "{axis}");
            assert_eq!(after(scattered(), axis, &[135.0, -45.0]), quarter);
            assert_eq!(after(scattered(), axis, &[-45.0, 90.0, 45.0]), quarter);
            assert_ne!(after(scattered(), axis, &[45.0]), quarter);
        }
    }

    #[test]
    fn multiples_of_an_eighth_turn_add_up() {
        let start = after(scattered(), 1, &[]);
        assert_eq!(after(scattered(), 1, &[45.0; 8]), start);
        assert_eq!(after(scattered(), 1, &[45.0, -45.0]), start);
        assert_eq!(
            after(scattered(), 1, &[45.0; 4]),
            after(scattered(), 1, &[180.0])
        );
        assert_eq!(
            after(scattered(), 1, &[45.0, 90.0, 135.0]),
            after(scattered(), 1, &[270.0])
        );
        assert_eq!(
            after(scattered(), 1, &[225.0, 225.0]),
            after(scattered(), 1, &[90.0])
        );
    }

    #[test]
    fn every_block_is_kept_at_any_angle() {
        let world = scattered();
        let cells: Vec<IVec3> = world.blocks().map(|(cell, _)| cell).collect();
        for step in 0..72 {
            let degrees = f64::from(step) * 5.0 + 0.5;
            let rotation = RotateBlocks::new(cells.clone(), 1, degrees).with_pivot(IVec3::ZERO);
            let image = rotation.image(&world);
            let targets: HashSet<IVec3> = image.iter().map(|block| block.to).collect();
            assert_eq!(image.len(), cells.len(), "{degrees}");
            assert_eq!(targets.len(), cells.len(), "{degrees}");
            for block in image {
                // In its layer, and as far out from the pivot as it was.
                assert_eq!(block.to.y, block.from.y);
                assert_eq!(
                    block.to.x.abs().max(block.to.z.abs()),
                    block.from.x.abs().max(block.from.z.abs())
                );
            }
        }
    }

    /// A world holding a block of its own kind in each of `cells`.
    fn built(cells: &[IVec3]) -> World {
        let mut world = World::new();
        for (index, cell) in cells.iter().enumerate() {
            world.place(*cell, &state(&format!("block_{index}")));
        }
        world
    }

    /// The blocks of `world` after each of `angles` in turn, every rotation
    /// about Y, of all the blocks, and worked out from the world alone.
    fn turned_by(mut world: World, angles: &[f64]) -> BTreeMap<[i32; 3], BlockState> {
        for degrees in angles {
            let cells: Vec<IVec3> = world.blocks().map(|(cell, _)| cell).collect();
            RotateBlocks::new(cells, 1, *degrees).apply(&mut world);
        }
        snapshot(&world)
    }

    /// Whether the blocks touch one another, at least corner to corner, in
    /// one piece.
    fn in_one_piece(blocks: &BTreeMap<[i32; 3], BlockState>) -> bool {
        let Some(first) = blocks.keys().next() else {
            return true;
        };
        let mut reached = HashSet::from([*first]);
        let mut edge = vec![*first];
        while let Some(cell) = edge.pop() {
            for other in blocks.keys() {
                let near = (0..3).all(|axis| (other[axis] - cell[axis]).abs() <= 1);
                if near && reached.insert(*other) {
                    edge.push(*other);
                }
            }
        }
        reached.len() == blocks.len()
    }

    /// Rows along X and along Z of 4 to 12 blocks, away from the origin.
    fn rows() -> Vec<Vec<IVec3>> {
        (4..=12)
            .flat_map(|length| {
                [
                    (0..length).map(|x| IVec3::new(x - 3, 2, 5)).collect(),
                    (0..length).map(|z| IVec3::new(7, 2, z - 1)).collect(),
                ]
            })
            .collect()
    }

    /// Solid boxes one block high, with odd and even sides.
    fn boxes() -> Vec<Vec<IVec3>> {
        [(7, 3), (3, 7), (5, 2), (6, 4), (8, 5), (4, 11)]
            .into_iter()
            .map(|(wide, deep)| {
                (0..wide)
                    .flat_map(|x| (0..deep).map(move |z| IVec3::new(x + 2, 0, z - 4)))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn turns_of_rows_and_boxes_add_up() {
        for cells in rows().into_iter().chain(boxes()) {
            let quarter = turned_by(built(&cells), &[90.0]);
            let half = turned_by(built(&cells), &[180.0]);
            let name = format!("{} blocks from {}", cells.len(), cells[0]);
            assert_eq!(turned_by(built(&cells), &[45.0, 45.0]), quarter, "{name}");
            assert_eq!(turned_by(built(&cells), &[30.0; 3]), quarter, "{name}");
            assert_eq!(turned_by(built(&cells), &[60.0; 3]), half, "{name}");
            assert_eq!(turned_by(built(&cells), &[30.0, 60.0]), quarter, "{name}");
            assert_eq!(turned_by(built(&cells), &[60.0, 30.0]), quarter, "{name}");
            assert_eq!(turned_by(built(&cells), &[90.0, 90.0]), half, "{name}");
            assert_eq!(turned_by(built(&cells), &[45.0; 4]), half, "{name}");
            assert_eq!(turned_by(built(&cells), &[30.0; 6]), half, "{name}");
            let start = snapshot(&built(&cells));
            assert_eq!(turned_by(built(&cells), &[30.0; 12]), start, "{name}");
            assert_eq!(turned_by(built(&cells), &[60.0; 6]), start, "{name}");
            assert_eq!(turned_by(built(&cells), &[90.0; 4]), start, "{name}");
            assert_eq!(turned_by(built(&cells), &[180.0, 180.0]), start, "{name}");
        }
    }

    #[test]
    fn turns_by_a_sixth_of_a_quarter_turn_add_up_for_a_row_long_enough() {
        for cells in rows() {
            // A shorter row has too few places to go to show every sixth.
            if cells.len() < 7 {
                continue;
            }
            let quarter = turned_by(built(&cells), &[90.0]);
            let name = format!("{} blocks from {}", cells.len(), cells[0]);
            assert_eq!(turned_by(built(&cells), &[15.0; 6]), quarter, "{name}");
            assert_eq!(turned_by(built(&cells), &[75.0, 15.0]), quarter, "{name}");
            assert_eq!(turned_by(built(&cells), &[15.0, 30.0, 45.0]), quarter);
        }
    }

    #[test]
    fn a_half_turn_leaves_a_row_or_box_where_it_is() {
        for cells in rows().into_iter().chain(boxes()) {
            let mut world = built(&cells);
            RotateBlocks::new(cells.clone(), 1, 180.0).apply(&mut world);
            let mut before = cells.clone();
            let mut after: Vec<IVec3> = world.blocks().map(|(cell, _)| cell).collect();
            before.sort_by_key(|cell| cell.to_array());
            after.sort_by_key(|cell| cell.to_array());
            assert_eq!(after, before);
            // End for end.
            assert_eq!(
                world.get(cells[0]),
                Some(&state(&format!("block_{}", cells.len() - 1)))
            );
        }
    }

    #[test]
    fn a_row_stays_an_unbroken_line_at_every_step() {
        for cells in rows() {
            for degrees in [15.0, 30.0, 45.0, 60.0, 75.0] {
                let mut world = built(&cells);
                for step in 1..=6 {
                    let now: Vec<IVec3> = world.blocks().map(|(cell, _)| cell).collect();
                    RotateBlocks::new(now, 1, degrees).apply(&mut world);
                    let blocks = snapshot(&world);
                    assert_eq!(blocks.len(), cells.len());
                    assert!(in_one_piece(&blocks), "{degrees} x {step}: {blocks:?}");
                }
            }
        }
    }

    #[test]
    fn an_eighth_turn_takes_a_row_to_the_diagonal() {
        let cells: Vec<IVec3> = (0..5).map(|x| IVec3::new(x, 0, 0)).collect();
        let mut world = built(&cells);
        assert!(RotateBlocks::new(cells, 1, 45.0).apply(&mut world));
        let diagonal: Vec<[i32; 3]> = snapshot(&world).into_keys().collect();
        assert_eq!(
            diagonal,
            [[0, 0, -2], [1, 0, -1], [2, 0, 0], [3, 0, 1], [4, 0, 2]]
        );
    }

    #[test]
    fn turns_of_a_lopsided_build_add_up() {
        // An L, and the walls of a house with a doorway off centre.
        let ell: Vec<IVec3> = (0..5)
            .map(|x| IVec3::new(x, 0, 0))
            .chain((1..4).map(|z| IVec3::new(0, 0, z)))
            .collect();
        let house: Vec<IVec3> = (0..8)
            .flat_map(|x| (0..6).map(move |z| IVec3::new(x, 0, z)))
            .filter(|cell| cell.x == 0 || cell.x == 7 || cell.z == 0 || cell.z == 5)
            .filter(|cell| *cell != IVec3::new(2, 0, 0))
            .collect();
        for cells in [ell, house] {
            let quarter = turned_by(built(&cells), &[90.0]);
            let half = turned_by(built(&cells), &[180.0]);
            assert_eq!(turned_by(built(&cells), &[45.0, 45.0]), quarter);
            assert_eq!(turned_by(built(&cells), &[30.0; 3]), quarter);
            assert_eq!(turned_by(built(&cells), &[60.0; 3]), half);
            assert_eq!(turned_by(built(&cells), &[30.0, 60.0]), quarter);
        }
    }

    #[test]
    fn a_lopsided_shape_turns_exactly_by_right_angles() {
        // An L, and a box with a block missing.
        let mut shapes = vec![
            (0..5)
                .map(|x| IVec3::new(x, 0, 0))
                .chain((1..4).map(|z| IVec3::new(0, 0, z)))
                .collect::<Vec<_>>(),
        ];
        shapes.extend(boxes().into_iter().map(|mut cells| {
            cells.remove(1);
            cells
        }));
        for cells in shapes {
            let start = snapshot(&built(&cells));
            let half = turned_by(built(&cells), &[180.0]);
            assert_eq!(turned_by(built(&cells), &[90.0, 90.0]), half);
            assert_eq!(turned_by(built(&cells), &[90.0; 4]), start);
            assert_eq!(turned_by(built(&cells), &[180.0, 180.0]), start);
            assert_eq!(turned_by(built(&cells), &[270.0, 90.0]), start);
            // Every block the same distance from every other as before.
            let quarter = turned_by(built(&cells), &[90.0]);
            let spread = |blocks: &BTreeMap<[i32; 3], BlockState>| {
                let mut spread: Vec<i32> = blocks
                    .keys()
                    .flat_map(|a| {
                        blocks.keys().map(move |b| {
                            (0..3).map(|axis| (a[axis] - b[axis]).pow(2)).sum::<i32>()
                        })
                    })
                    .collect();
                spread.sort();
                spread
            };
            assert_eq!(spread(&quarter), spread(&start));
        }
    }

    #[test]
    fn states_turn_as_the_blocks_pass_a_corner() {
        // East of the pivot is the middle of a side: an eighth turn reaches
        // the corner, which starts the next side.
        let cells = vec![IVec3::new(3, 0, 0)];
        let mut world = World::new();
        world.place(cells[0], &state("stone"));
        let turns = |degrees: f64| {
            let rotation = RotateBlocks::new(cells.clone(), 1, degrees).with_pivot(IVec3::ZERO);
            let image = rotation.image(&world);
            (image[0].to, image[0].quarter_turns)
        };
        assert_eq!(turns(30.0), (IVec3::new(3, 0, 2), 0));
        assert_eq!(turns(45.0), (IVec3::new(3, 0, 3), 1));
        assert_eq!(turns(90.0), (IVec3::new(0, 0, 3), 1));
        assert_eq!(turns(135.0), (IVec3::new(-3, 0, 3), 2));
        assert_eq!(turns(-45.0), (IVec3::new(3, 0, -3), 0));
        assert_eq!(turns(-90.0), (IVec3::new(0, 0, -3), 3));

        // The block on the pivot stays, and takes the nearest quarter turn.
        let cells = vec![IVec3::ZERO];
        world.place(IVec3::ZERO, &state("dirt"));
        for (degrees, quarter_turns) in [(30.0, 0), (90.0, 1), (170.0, 2), (-90.0, 3)] {
            let rotation = RotateBlocks::new(cells.clone(), 1, degrees).with_pivot(IVec3::ZERO);
            assert_eq!(
                rotation.image(&world),
                [Turned {
                    from: IVec3::ZERO,
                    to: IVec3::ZERO,
                    quarter_turns
                }]
            );
        }
    }

    #[test]
    fn the_centre_of_gravity_is_the_pivot_unless_another_is_given() {
        let (world, cells) = row();
        assert_eq!(RotateBlocks::centre(&cells), Some(IVec3::new(1, 0, 0)));
        assert_eq!(RotateBlocks::centre(&cells[..2]), Some(IVec3::new(1, 0, 0)));
        assert_eq!(
            RotateBlocks::centre(&[IVec3::new(-3, 2, 0), IVec3::new(0, 5, 0)]),
            Some(IVec3::new(-1, 4, 0))
        );
        // It is where the weight is, not the middle of the box around them.
        let lopsided = [
            IVec3::new(0, 0, 0),
            IVec3::new(1, 0, 0),
            IVec3::new(0, 0, 1),
            IVec3::new(9, 0, 9),
        ];
        assert_eq!(RotateBlocks::centre(&lopsided), Some(IVec3::new(3, 0, 3)));
        assert_eq!(RotateBlocks::centre(&[]), None);
        let middle = RotateBlocks::new(cells.clone(), 1, 90.0);
        let given = RotateBlocks::new(cells, 1, 90.0).with_pivot(IVec3::new(1, 7, 0));
        assert_eq!(middle.image(&world), given.image(&world));
    }

    #[test]
    fn blocks_turn_about_the_pivot_given() {
        // About the first block of the row: east turns to south.
        let (mut world, cells) = row();
        let mut rotation = RotateBlocks::new(cells.clone(), 1, 90.0).with_pivot(IVec3::ZERO);
        let before = snapshot(&world);
        assert!(rotation.apply(&mut world));
        assert_eq!(world.get(IVec3::new(0, 0, 0)), Some(&state("stone")));
        assert_eq!(world.get(IVec3::new(0, 0, 1)), Some(&state("dirt")));
        assert_eq!(world.get(IVec3::new(0, 0, 2)), Some(&state("glass")));
        assert_eq!(world.blocks().count(), 3);
        rotation.undo(&mut world);
        assert_eq!(snapshot(&world), before);

        // A half turn about a pivot away from the blocks.
        let (mut world, cells) = row();
        let pivot = IVec3::new(4, 0, 1);
        assert!(
            RotateBlocks::new(cells.clone(), 1, 180.0)
                .with_pivot(pivot)
                .apply(&mut world)
        );
        assert_eq!(world.get(IVec3::new(8, 0, 2)), Some(&state("stone")));
        assert_eq!(world.get(IVec3::new(6, 0, 2)), Some(&state("glass")));

        // An eighth turn about the first block.
        let (mut world, cells) = row();
        assert!(
            RotateBlocks::new(cells.clone(), 1, 45.0)
                .with_pivot(IVec3::ZERO)
                .apply(&mut world)
        );
        assert_eq!(world.get(IVec3::new(0, 0, 0)), Some(&state("stone")));
        assert_eq!(world.get(IVec3::new(1, 0, 1)), Some(&state("dirt")));
        assert_eq!(world.get(IVec3::new(2, 0, 2)), Some(&state("glass")));

        // A full turn about any pivot moves nothing.
        let (mut world, cells) = row();
        let pivot = IVec3::new(9, 3, -4);
        assert!(
            !RotateBlocks::new(cells, 1, 360.0)
                .with_pivot(pivot)
                .apply(&mut world)
        );
    }

    #[test]
    fn states_are_replaced_by_the_turned_ones_given() {
        let (mut world, cells) = row();
        // The dirt is on the pivot and the others pass a corner.
        let turned = HashMap::from([
            ((state("dirt"), 1), state("sand")),
            ((state("glass"), 1), state("gravel")),
            ((state("stone"), 2), state("clay")),
        ]);
        let before = snapshot(&world);
        let mut rotation = RotateBlocks::new(cells.clone(), 1, 90.0).with_states(turned.clone());
        assert!(rotation.apply(&mut world));
        assert_eq!(world.get(IVec3::new(1, 0, 0)), Some(&state("sand")));
        assert_eq!(world.get(IVec3::new(1, 0, 1)), Some(&state("gravel")));
        assert_eq!(world.get(IVec3::new(1, 0, -1)), Some(&state("stone")));
        rotation.undo(&mut world);
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn replaced_blocks_come_back_on_undo() {
        let (mut world, cells) = row();
        world.place(IVec3::new(1, 0, 1), &state("gravel"));
        let before = snapshot(&world);
        let mut rotation = RotateBlocks::new(cells, 1, 90.0);
        assert!(rotation.apply(&mut world));
        assert_eq!(world.get(IVec3::new(1, 0, 1)), Some(&state("glass")));
        assert_eq!(world.blocks().count(), 3);
        rotation.undo(&mut world);
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn no_blocks_or_no_turn_changes_nothing() {
        let (mut world, cells) = row();
        let before = snapshot(&world);
        assert!(!RotateBlocks::new(Vec::new(), 1, 90.0).apply(&mut world));
        assert!(!RotateBlocks::new(vec![IVec3::new(0, 5, 0)], 1, 90.0).apply(&mut world));
        for degrees in [0.0, 360.0, -720.0, f64::NAN] {
            assert!(!RotateBlocks::new(cells.clone(), 1, degrees).apply(&mut world));
        }
        // A row along the axis it turns about stays where it is, and so
        // does every block when the angle is too small to reach another cell.
        assert!(!RotateBlocks::new(cells.clone(), 1, 5.0).apply(&mut world));
        assert!(!RotateBlocks::new(cells, 0, 90.0).apply(&mut world));
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn the_whole_rotation_is_one_undo_step() {
        let (mut world, cells) = row();
        let mut history = History::new(10);
        let before = snapshot(&world);
        assert!(history.execute(&mut world, RotateBlocks::new(cells, 1, 45.0)));
        assert!(history.undo(&mut world));
        assert_eq!(snapshot(&world), before);
        assert!(!history.undo(&mut world));
    }

    #[test]
    fn undo_leaves_blocks_changed_since() {
        let (mut world, cells) = row();
        let mut rotation = RotateBlocks::new(cells, 1, 90.0);
        rotation.apply(&mut world);
        world.remove(IVec3::new(1, 0, 1));
        let after = snapshot(&world);
        rotation.undo(&mut world);
        assert_eq!(snapshot(&world), after);
    }
}

#[cfg(test)]
#[path = "C:/Users/CYBORG/AppData/Local/Temp/claude/s/360867005049/scratchpad/qc.rs"]
mod qc;
