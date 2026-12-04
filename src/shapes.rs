//! Shapes made of cells, shared by the tools that fill them and the overlay
//! that previews them.

use std::collections::HashMap;

use glam::IVec3;

/// The cells of the oval inscribed in the box of cells with opposite corner
/// cells `from` and `to`, in any order: those whose centre is inside it or
/// on its edge. A box one cell thick holds a flat oval, a square one a
/// circle.
///
/// The cells come as runs along the box's longest axis, each a pair of end
/// cells, both inside the oval. The runs do not overlap, and a flat box has
/// one for each cell of its shorter side.
pub fn oval_runs(from: IVec3, to: IVec3) -> Vec<(IVec3, IVec3)> {
    runs_along(from, to).1
}

/// The outside of the ellipsoid inscribed in the box of cells with opposite
/// corner cells `from` and `to`, in any order: the cells of [`oval_runs`]
/// for a box of any thickness.
///
/// Each entry is the direction a patch of the surface faces and the end
/// cells of the line of cells it is that side of. Together the patches are
/// every cell face with the ellipsoid on one side only.
pub fn ellipsoid_shell(from: IVec3, to: IVec3) -> Vec<(IVec3, IVec3, IVec3)> {
    let (along, runs) = runs_along(from, to);
    let [b, c] = [(along + 1) % 3, (along + 2) % 3];
    let ends: HashMap<(i32, i32), (i32, i32)> = runs
        .iter()
        .map(|(start, end)| ((start[b], start[c]), (start[along], end[along])))
        .collect();
    let unit = |axis: usize, step: i32| {
        let mut unit = IVec3::ZERO;
        unit[axis] = step;
        unit
    };

    let mut patches = Vec::new();
    for (start, end) in &runs {
        patches.push((unit(along, -1), *start, *start));
        patches.push((unit(along, 1), *end, *end));
        for (axis, step) in [(b, -1), (b, 1), (c, -1), (c, 1)] {
            let normal = unit(axis, step);
            let mut uncovered = |first: i32, last: i32| {
                if first <= last {
                    let (mut from, mut to) = (*start, *start);
                    from[along] = first;
                    to[along] = last;
                    patches.push((normal, from, to));
                }
            };
            // The run beside this one covers the part of its side they
            // share.
            let beside = *start + normal;
            match ends.get(&(beside[b], beside[c])) {
                Some(&(first, last)) => {
                    uncovered(start[along], end[along].min(first - 1));
                    uncovered(start[along].max(last + 1), end[along]);
                }
                None => uncovered(start[along], end[along]),
            }
        }
    }
    patches
}

/// The runs of [`oval_runs`], and the axis they run along.
fn runs_along(from: IVec3, to: IVec3) -> (usize, Vec<(IVec3, IVec3)>) {
    let min = from.min(to);
    let max = from.max(to);
    let size = (max - min + IVec3::ONE).to_array().map(i64::from);
    let along = (0..3).max_by_key(|axis| size[*axis]).unwrap_or(0);
    let [b, c] = [(along + 1) % 3, (along + 2) % 3];

    // A cell's centre is `offset / size` of the way from the oval's centre
    // to the box's side on each axis, so it is inside when the squares of
    // those sum to at most 1. Both sides are multiplied by every size
    // squared to keep the sum in whole numbers.
    let weight = |cell: IVec3, axis: usize| {
        let offset = i64::from(2 * (cell[axis] - min[axis]) + 1) - size[axis];
        let others = size[(axis + 1) % 3] * size[(axis + 2) % 3];
        offset * offset * others * others
    };
    let limit = (size[0] * size[1] * size[2]).pow(2);
    let inside = |cell: IVec3| (0..3).map(|axis| weight(cell, axis)).sum::<i64>() <= limit;

    let mut runs = Vec::new();
    for at_b in min[b]..=max[b] {
        for at_c in min[c]..=max[c] {
            let cell = |at_along: i32| {
                let mut cell = IVec3::ZERO;
                cell[along] = at_along;
                cell[b] = at_b;
                cell[c] = at_c;
                cell
            };
            // The oval is convex, so the cells of a line inside it are
            // one run.
            let first = (min[along]..=max[along]).find(|at| inside(cell(*at)));
            let last = (min[along]..=max[along]).rfind(|at| inside(cell(*at)));
            if let (Some(first), Some(last)) = (first, last) {
                runs.push((cell(first), cell(last)));
            }
        }
    }
    (along, runs)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The oval between `from` and `to` in the `y = 0` layer, one string per
    /// `z`, `#` for a cell inside it.
    fn drawn(from: IVec3, to: IVec3) -> Vec<String> {
        let (min, max) = (from.min(to), from.max(to));
        let runs = oval_runs(from, to);
        (min.z..=max.z)
            .map(|z| {
                (min.x..=max.x)
                    .map(|x| {
                        let cell = IVec3::new(x, 0, z);
                        let inside = runs.iter().any(|(a, b)| {
                            cell.cmpge(a.min(*b)).all() && cell.cmple(a.max(*b)).all()
                        });
                        if inside { '#' } else { '.' }
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_square_box_holds_a_circle() {
        assert_eq!(
            drawn(IVec3::ZERO, IVec3::new(6, 0, 6)),
            [
                "..###..", ".#####.", "#######", "#######", "#######", ".#####.", "..###..",
            ]
        );
    }

    #[test]
    fn an_oblong_box_holds_an_oval_touching_every_side() {
        assert_eq!(
            drawn(IVec3::new(3, 0, 1), IVec3::new(-4, 0, -2)),
            [".######.", "########", "########", ".######."]
        );
    }

    #[test]
    fn a_box_too_small_to_round_is_filled() {
        for side in 0..3 {
            let runs = oval_runs(IVec3::ZERO, IVec3::new(side, 0, side));
            let cells: i32 = runs
                .iter()
                .map(|(a, b)| (*b - *a).abs().element_sum() + 1)
                .sum();
            assert_eq!(cells, (side + 1) * (side + 1));
        }
        // A line of cells, whichever way it runs.
        for to in [
            IVec3::new(9, 0, 0),
            IVec3::new(0, 9, 0),
            IVec3::new(0, 0, -9),
        ] {
            assert_eq!(
                oval_runs(IVec3::ZERO, to),
                [(IVec3::ZERO.min(to), IVec3::ZERO.max(to))]
            );
        }
    }

    #[test]
    fn the_oval_lies_in_the_plane_of_the_box() {
        // Standing up, in the `x = 2` layer: the same circle.
        let runs = oval_runs(IVec3::new(2, 0, 0), IVec3::new(2, 6, 6));
        let cells: i32 = runs
            .iter()
            .map(|(a, b)| (*b - *a).abs().element_sum() + 1)
            .sum();
        assert_eq!(cells, 3 + 5 + 7 + 7 + 7 + 5 + 3);
        assert!(runs.iter().all(|(a, b)| a.x == 2 && b.x == 2));
    }

    #[test]
    fn a_cubic_box_holds_a_ball() {
        let runs = oval_runs(IVec3::ZERO, IVec3::splat(6));
        let inside = |cell: IVec3| {
            runs.iter()
                .any(|(a, b)| cell.cmpge(*a).all() && cell.cmple(*b).all())
        };
        // The middle layer is the circle of a flat box, on every axis.
        for axis in 0..3 {
            let mut cells = 0;
            for u in 0..7 {
                for v in 0..7 {
                    let mut cell = IVec3::splat(3);
                    cell[(axis + 1) % 3] = u;
                    cell[(axis + 2) % 3] = v;
                    cells += i32::from(inside(cell));
                }
            }
            assert_eq!(cells, 3 + 5 + 7 + 7 + 7 + 5 + 3);
        }
        assert!(!inside(IVec3::ZERO));
        assert!(!inside(IVec3::new(0, 1, 3)));
        assert!(inside(IVec3::new(1, 1, 1)));
        assert!(inside(IVec3::new(3, 0, 3)));
    }

    #[test]
    fn the_shell_is_every_face_between_the_ellipsoid_and_outside() {
        for to in [
            IVec3::ZERO,
            IVec3::new(6, 6, 6),
            IVec3::new(8, 3, 5),
            IVec3::new(4, 0, 9),
        ] {
            let mut cells = std::collections::HashSet::new();
            for (a, b) in oval_runs(IVec3::ZERO, to) {
                for x in a.x..=b.x {
                    for y in a.y..=b.y {
                        for z in a.z..=b.z {
                            cells.insert(IVec3::new(x, y, z));
                        }
                    }
                }
            }
            let mut wanted: Vec<(IVec3, IVec3)> = Vec::new();
            for cell in &cells {
                for normal in [
                    IVec3::X,
                    IVec3::Y,
                    IVec3::Z,
                    -IVec3::X,
                    -IVec3::Y,
                    -IVec3::Z,
                ] {
                    if !cells.contains(&(*cell + normal)) {
                        wanted.push((normal, *cell));
                    }
                }
            }
            let mut found: Vec<(IVec3, IVec3)> = Vec::new();
            for (normal, a, b) in ellipsoid_shell(IVec3::ZERO, to) {
                for x in a.x..=b.x {
                    for y in a.y..=b.y {
                        for z in a.z..=b.z {
                            found.push((normal, IVec3::new(x, y, z)));
                        }
                    }
                }
            }
            let key = |(normal, cell): &(IVec3, IVec3)| (normal.to_array(), cell.to_array());
            wanted.sort_by_key(key);
            found.sort_by_key(key);
            assert_eq!(found, wanted, "{to}");
        }
    }

    #[test]
    fn the_largest_oval_does_not_overflow() {
        let side = crate::config::Config::MAX_SQUARE_SIDE - 1;
        assert_eq!(
            oval_runs(IVec3::ZERO, IVec3::new(side, 0, side)).len(),
            side as usize + 1
        );
    }
}
