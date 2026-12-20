//! Recognises blocks that hang on a wall by what they draw rather than their
//! name.
//!
//! Their blockstate properties do not tell them apart, which is why this is
//! not a `has_*_structure`. In a structure file a wall sign, a wall banner
//! and a wall head carry no properties the editor keeps, as a standing sign,
//! a chest and an ender chest do. A wall torch, a wall coral fan and a ladder
//! carry a sideways `facing` and nothing else, as an anvil, a loom, a carved
//! pumpkin and glazed terracotta do, and a redstone wall torch carries
//! `facing` and `lit`, as a furnace does. Only a button, a lever and a
//! grindstone (`face`) and a bell (`attachment`) say what they are fixed to.

use glam::Vec3;

use super::block::Face;
use crate::config::Config;

/// How much of what a block draws lies against `face` of its cell: the area,
/// seen square on to the face, of the parts of `quads` inside the slab of
/// the cell [`Config::HANGING_TOLERANCE`] deep behind that face. Faces that
/// overlap as seen from there each count.
fn area_against(face: Face, quads: &[[Vec3; 4]]) -> f32 {
    let normal = face.offset().as_vec3();
    let axis = normal.abs().max_position();
    // The slab's bounds along each axis: the whole cell, but along the
    // face's own only the part next to the face.
    let mut low = Vec3::ZERO;
    let mut high = Vec3::ONE;
    if normal[axis] > 0.0 {
        low[axis] = 1.0 - Config::HANGING_TOLERANCE;
    } else {
        high[axis] = Config::HANGING_TOLERANCE;
    }
    quads
        .iter()
        .map(|quad| {
            let mut polygon = quad.to_vec();
            for cut in 0..3 {
                polygon = clipped(&polygon, cut, low[cut], true);
                polygon = clipped(&polygon, cut, high[cut], false);
            }
            // Half the sum of the cross products of a polygon's corners is
            // its area along each axis.
            let area: Vec3 = (0..polygon.len())
                .map(|i| polygon[i].cross(polygon[(i + 1) % polygon.len()]))
                .sum();
            area[axis].abs() * 0.5
        })
        .sum()
}

/// The part of the convex `polygon` on one side of the plane square to
/// `axis` at `bound`: at or above it when `above`, else at or below it.
fn clipped(polygon: &[Vec3], axis: usize, bound: f32, above: bool) -> Vec<Vec3> {
    let inside = |point: Vec3| {
        if above {
            point[axis] >= bound
        } else {
            point[axis] <= bound
        }
    };
    let mut out = Vec::with_capacity(polygon.len() + 1);
    for (i, &from) in polygon.iter().enumerate() {
        let to = polygon[(i + 1) % polygon.len()];
        if inside(from) {
            out.push(from);
        }
        if inside(from) != inside(to) {
            out.push(from.lerp(to, (bound - from[axis]) / (to[axis] - from[axis])));
        }
    }
    out
}

/// The face of its cell a block is fixed to, given every face it draws as
/// `quads`, each four corners in order around the face, in blocks from the
/// low corner of its cell. It is the face the block lies against
/// ([`area_against`]) [`Config::HANGING_FACE_RATIO`] times more than against
/// any other. `None` when no face stands out so: a full cube, a slab, a
/// door, which lies against the floor and the ceiling too.
fn attached_face(quads: &[[Vec3; 4]]) -> Option<Face> {
    let areas = Face::ALL.map(|face| (face, area_against(face, quads)));
    let (face, most) = areas.into_iter().max_by(|(_, a), (_, b)| a.total_cmp(b))?;
    let next = areas
        .into_iter()
        .filter(|(other, _)| *other != face)
        .map(|(_, area)| area)
        .fold(0.0, f32::max);
    (most > 0.0 && most >= next * Config::HANGING_FACE_RATIO).then_some(face)
}

/// The side of its cell a block hangs on, given every face it draws
/// ([`attached_face`]). `None` when it is fixed to no one face, or to the
/// floor or the ceiling. A wall sign, a wall torch, a ladder and a button on
/// a wall hang on a side. A floor torch, a lantern under a ceiling, a door
/// and a full cube do not.
pub fn wall_hanging_side(quads: &[[Vec3; 4]]) -> Option<Face> {
    attached_face(quads).filter(|face| face.offset().y == 0)
}

/// Whether a block that draws `quads` hangs on a side of its cell
/// ([`wall_hanging_side`]).
pub fn has_wall_hanging_geometry(quads: &[[Vec3; 4]]) -> bool {
    wall_hanging_side(quads).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::block::FACE_CORNERS;

    /// The six faces of a box given in sixteenths of a block, as models are.
    fn cuboid(min: [f32; 3], max: [f32; 3]) -> Vec<[Vec3; 4]> {
        let (min, max) = (Vec3::from_array(min) / 16.0, Vec3::from_array(max) / 16.0);
        FACE_CORNERS
            .iter()
            .map(|(_, corners)| corners.map(|c| min + (max - min) * Vec3::new(c[0], c[1], c[2])))
            .collect()
    }

    fn side(min: [f32; 3], max: [f32; 3]) -> Option<Face> {
        wall_hanging_side(&cuboid(min, max))
    }

    #[test]
    fn a_block_lying_against_one_side_hangs_on_it() {
        // A wall sign's board, facing south and then east, west and north.
        assert_eq!(
            side([0.0, 4.33, 0.33], [16.0, 12.33, 1.67]),
            Some(Face::North)
        );
        assert_eq!(
            side([0.33, 4.33, 0.0], [1.67, 12.33, 16.0]),
            Some(Face::West)
        );
        assert_eq!(
            side([14.33, 4.33, 0.0], [15.67, 12.33, 16.0]),
            Some(Face::East)
        );
        assert_eq!(
            side([0.0, 4.33, 14.33], [16.0, 12.33, 15.67]),
            Some(Face::South)
        );
        // A ladder: a sheet just off the south side, down to the floor.
        assert_eq!(
            side([0.0, 0.0, 15.2], [16.0, 16.0, 15.2]),
            Some(Face::South)
        );
        // A wall head, and a wall banner's bar with its flag hanging into
        // the cell below.
        assert_eq!(side([4.0, 4.0, 0.0], [12.0, 12.0, 8.0]), Some(Face::North));
        let mut banner = cuboid([1.33, 12.33, 0.33], [14.67, 13.67, 1.67]);
        banner.extend(cuboid([1.33, -13.0, 1.67], [14.67, 13.67, 2.33]));
        assert_eq!(wall_hanging_side(&banner), Some(Face::North));
        assert!(has_wall_hanging_geometry(&banner));
    }

    #[test]
    fn a_block_fixed_to_the_floor_or_the_ceiling_does_not_hang_on_a_side() {
        // A floor torch and a floor head.
        assert_eq!(
            attached_face(&cuboid([7.0, 0.0, 7.0], [9.0, 10.0, 9.0])),
            Some(Face::Down)
        );
        assert_eq!(side([7.0, 0.0, 7.0], [9.0, 10.0, 9.0]), None);
        assert_eq!(side([4.0, 0.0, 4.0], [12.0, 8.0, 12.0]), None);
        // A lantern under a ceiling.
        assert_eq!(
            attached_face(&cuboid([5.0, 1.0, 5.0], [11.0, 16.0, 11.0])),
            Some(Face::Up)
        );
        assert_eq!(side([5.0, 1.0, 5.0], [11.0, 16.0, 11.0]), None);
    }

    #[test]
    fn a_block_lying_against_several_faces_is_fixed_to_none() {
        // A door: all of the west side, but a strip of four others too.
        assert_eq!(
            attached_face(&cuboid([0.0, 0.0, 0.0], [3.0, 16.0, 16.0])),
            None
        );
        // A full cube, a bottom slab and a top slab.
        assert_eq!(attached_face(&cuboid([0.0; 3], [16.0; 3])), None);
        assert_eq!(attached_face(&cuboid([0.0; 3], [16.0, 8.0, 16.0])), None);
        assert_eq!(attached_face(&cuboid([0.0, 8.0, 0.0], [16.0; 3])), None);
        // A standing sign's board on its post reaches two sides alike.
        let mut sign = cuboid([0.0, 9.33, 7.33], [16.0, 17.33, 8.67]);
        sign.extend(cuboid([7.33, 0.0, 7.33], [8.67, 9.33, 8.67]));
        assert_eq!(wall_hanging_side(&sign), None);
        // Nothing drawn, and a block in the middle of its cell.
        assert_eq!(attached_face(&[]), None);
        assert_eq!(attached_face(&cuboid([4.0; 3], [12.0; 3])), None);
    }
}
