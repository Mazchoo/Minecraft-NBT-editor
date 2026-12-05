use glam::{IVec3, Vec3};

use crate::models::Face;
use crate::variants_constants::STAIR_PLACEMENT_PARTS;

/// Maximum ray travel, in blocks, for placement picking.
const MAX_DISTANCE: f32 = 256.0;
const DIR_EPS: f32 = 1e-8;
const T_EPS: f32 = 1e-5;

/// A face the cursor ray hit: an occupied cell, or the ground plane treated as
/// a face of the virtual cell on its far side: seen from above, the `Up` face
/// of the cell at `y = -1`; seen from below, the `Down` face of the cell at
/// `y = 0`. Either way the placement cell is the one against the ground on
/// the viewer's side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaceHit {
    pub cell: IVec3,
    pub face: Face,
}

impl FaceHit {
    /// Empty neighbour on the outward side of the hit face.
    pub fn placement_cell(self) -> IVec3 {
        self.cell + self.face.offset()
    }

    /// World-space centre of the hit face.
    pub fn face_centre(self) -> Vec3 {
        self.cell.as_vec3() + Vec3::splat(0.5) + self.face.offset().as_vec3() * 0.5
    }

    /// Which part of the placement cell `point`, on the hit face, touches,
    /// with the cell cut into [`STAIR_PLACEMENT_PARTS`] along each side:
    /// -1, 0 or 1 per axis, 0 being the middle. Along the face normal it is
    /// always the part against the hit cell.
    pub fn placement_part(self, point: Vec3) -> IVec3 {
        let local = point - self.placement_cell().as_vec3();
        let part = |v: f32| {
            ((v * STAIR_PLACEMENT_PARTS as f32).floor() as i32).clamp(0, STAIR_PLACEMENT_PARTS - 1)
                - STAIR_PLACEMENT_PARTS / 2
        };
        let normal = self.face.offset();
        IVec3::new(part(local.x), part(local.y), part(local.z)) * (IVec3::ONE - normal.abs())
            - normal
    }

    /// The cell in the hit cell's layer, the slab of cells whose faces share
    /// the hit face's plane, that the ray `origin + t * dir` crosses that
    /// plane in. `None` when the ray runs along the plane, points away from
    /// it, or meets it farther off than the picking range.
    pub fn layer_cell_on_ray(self, origin: Vec3, dir: Vec3) -> Option<IVec3> {
        let normal = self.face.offset();
        let denom = dir.dot(normal.as_vec3());
        if denom.abs() < DIR_EPS {
            return None;
        }
        let t = (self.face_centre() - origin).dot(normal.as_vec3()) / denom;
        if !(T_EPS..=MAX_DISTANCE).contains(&t) {
            return None;
        }
        let point = origin + dir * t;
        let across = IVec3::new(floor_i(point.x), floor_i(point.y), floor_i(point.z));
        // Along the normal the point sits on a cell boundary, so that
        // coordinate is the hit cell's.
        Some(across * (IVec3::ONE - normal.abs()) + self.cell * normal.abs())
    }

    /// The layer of cells the ray `origin + t * dir` points at along the
    /// line through the centre of the hit face and square to it: the layer
    /// holding the point of that line the ray passes closest to. Layers are
    /// counted outwards from the hit cell's own, which is 0. `None` when the
    /// ray runs along the line or passes closest to it behind `origin`.
    pub fn layer_on_normal(self, origin: Vec3, dir: Vec3) -> Option<i32> {
        let normal = self.face.offset().as_vec3();
        let to_line = self.face_centre() - origin;
        let along = normal.dot(dir);
        let length_squared = dir.length_squared();
        let denom = length_squared - along * along;
        if denom < DIR_EPS * length_squared.max(1.0) {
            return None;
        }
        // Distance out from the face, in blocks, of the line's nearest point.
        let height = (along * dir.dot(to_line) - length_squared * normal.dot(to_line)) / denom;
        if dir.dot(to_line) + along * height < 0.0 {
            return None;
        }
        Some(floor_i(height.clamp(-MAX_DISTANCE, MAX_DISTANCE)) + 1)
    }

    /// Where the ray `origin + t * dir` crosses the plane of the hit face.
    pub fn point_on_ray(self, origin: Vec3, dir: Vec3) -> Vec3 {
        let normal = self.face.offset().as_vec3();
        let t = (self.face_centre() - origin).dot(normal) / dir.dot(normal);
        origin + dir * t
    }
}

/// Hit along `origin + t * dir` (`dir` need not be normalised, `t > 0`).
///
/// The nearest block on the ray always wins, from either side of the ground:
/// the ground plane does not occlude and is hit only when the ray reaches no
/// block.
pub fn pick(origin: Vec3, dir: Vec3, occupied: impl Fn(IVec3) -> bool) -> Option<FaceHit> {
    if dir.length_squared() < DIR_EPS * DIR_EPS {
        return None;
    }
    voxel_hit(origin, dir, &occupied)
        .or_else(|| ground_hit(origin, dir, &occupied))
        .map(|(_, hit)| hit)
}

fn ground_hit(origin: Vec3, dir: Vec3, occupied: impl Fn(IVec3) -> bool) -> Option<(f32, FaceHit)> {
    if dir.y.abs() < DIR_EPS {
        return None;
    }
    let t = -origin.y / dir.y;
    if t < T_EPS || t > MAX_DISTANCE {
        return None;
    }
    let hit = origin + dir * t;
    // A falling ray sees the ground from above, a rising one from below.
    let (y, face) = if dir.y < 0.0 {
        (-1, Face::Up)
    } else {
        (0, Face::Down)
    };
    let hit = FaceHit {
        cell: IVec3::new(floor_i(hit.x), y, floor_i(hit.z)),
        face,
    };
    if occupied(hit.placement_cell()) {
        return None;
    }
    Some((t, hit))
}

fn voxel_hit(origin: Vec3, dir: Vec3, occupied: impl Fn(IVec3) -> bool) -> Option<(f32, FaceHit)> {
    let mut x = floor_i(origin.x);
    let mut y = floor_i(origin.y);
    let mut z = floor_i(origin.z);

    let step_x = sign(dir.x);
    let step_y = sign(dir.y);
    let step_z = sign(dir.z);

    let t_delta_x = inv_abs(dir.x);
    let t_delta_y = inv_abs(dir.y);
    let t_delta_z = inv_abs(dir.z);

    let mut t_max_x = t_to_boundary(origin.x, dir.x, x, step_x);
    let mut t_max_y = t_to_boundary(origin.y, dir.y, y, step_y);
    let mut t_max_z = t_to_boundary(origin.z, dir.z, z, step_z);

    // The voxel containing the eye is skipped; we report the first cell entered.
    for _ in 0..512 {
        let (t, axis, step) = if t_max_x <= t_max_y && t_max_x <= t_max_z {
            let t = t_max_x;
            t_max_x += t_delta_x;
            x += step_x;
            (t, 0, step_x)
        } else if t_max_y <= t_max_z {
            let t = t_max_y;
            t_max_y += t_delta_y;
            y += step_y;
            (t, 1, step_y)
        } else {
            let t = t_max_z;
            t_max_z += t_delta_z;
            z += step_z;
            (t, 2, step_z)
        };
        if t > MAX_DISTANCE {
            return None;
        }
        if occupied(IVec3::new(x, y, z)) {
            return Some((
                t,
                FaceHit {
                    cell: IVec3::new(x, y, z),
                    face: entered_face(axis, step),
                },
            ));
        }
    }
    None
}

fn entered_face(axis: i32, step: i32) -> Face {
    match (axis, step > 0) {
        (0, true) => Face::West,
        (0, false) => Face::East,
        (1, true) => Face::Down,
        (1, false) => Face::Up,
        (2, true) => Face::North,
        _ => Face::South,
    }
}

fn floor_i(v: f32) -> i32 {
    v.floor() as i32
}

fn sign(v: f32) -> i32 {
    if v > DIR_EPS {
        1
    } else if v < -DIR_EPS {
        -1
    } else {
        0
    }
}

fn inv_abs(v: f32) -> f32 {
    if v.abs() < DIR_EPS {
        f32::INFINITY
    } else {
        1.0 / v.abs()
    }
}

fn t_to_boundary(origin: f32, dir: f32, voxel: i32, step: i32) -> f32 {
    if step == 0 {
        return f32::INFINITY;
    }
    let boundary = if step > 0 {
        voxel as f32 + 1.0
    } else {
        voxel as f32
    };
    (boundary - origin) / dir
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: IVec3) -> bool {
        false
    }

    #[test]
    fn downward_ray_hits_ground_cell() {
        let hit = pick(Vec3::new(0.5, 10.0, 0.5), Vec3::NEG_Y, none).unwrap();
        assert_eq!(hit.cell, IVec3::new(0, -1, 0));
        assert_eq!(hit.face, Face::Up);
        assert_eq!(hit.placement_cell(), IVec3::ZERO);
    }

    #[test]
    fn negative_xz_ground_uses_floor() {
        let hit = pick(Vec3::new(-0.25, 4.0, -1.75), Vec3::NEG_Y, none).unwrap();
        assert_eq!(hit.placement_cell(), IVec3::new(-1, 0, -2));
    }

    #[test]
    fn a_level_ray_points_at_the_layer_at_its_own_height() {
        // The top face of the cell at the origin is at y = 1.
        let hit = FaceHit {
            cell: IVec3::ZERO,
            face: Face::Up,
        };
        let layer = |eye_y: f32| hit.layer_on_normal(Vec3::new(-5.0, eye_y, 0.5), Vec3::X);
        assert_eq!(layer(0.5), Some(0));
        assert_eq!(layer(1.5), Some(1));
        assert_eq!(layer(4.25), Some(4));
        assert_eq!(layer(-2.5), Some(-3));
    }

    #[test]
    fn a_ray_along_or_away_from_the_normal_line_points_at_no_layer() {
        let hit = FaceHit {
            cell: IVec3::ZERO,
            face: Face::Up,
        };
        assert_eq!(
            hit.layer_on_normal(Vec3::new(-5.0, 9.0, 0.5), Vec3::NEG_Y),
            None
        );
        assert_eq!(
            hit.layer_on_normal(Vec3::new(-5.0, 2.5, 0.5), Vec3::NEG_X),
            None
        );
    }

    #[test]
    fn block_top_face_places_above() {
        let occupied = |c: IVec3| c == IVec3::ZERO;
        let hit = pick(Vec3::new(0.5, 10.0, 0.5), Vec3::NEG_Y, occupied).unwrap();
        assert_eq!(hit.cell, IVec3::ZERO);
        assert_eq!(hit.face, Face::Up);
        assert_eq!(hit.placement_cell(), IVec3::Y);
    }

    #[test]
    fn block_east_face_places_to_the_east() {
        let occupied = |c: IVec3| c == IVec3::ZERO;
        let hit = pick(Vec3::new(5.5, 0.5, 0.5), Vec3::NEG_X, occupied).unwrap();
        assert_eq!(hit.cell, IVec3::ZERO);
        assert_eq!(hit.face, Face::East);
        assert_eq!(hit.placement_cell(), IVec3::X);
    }

    #[test]
    fn ground_under_an_occupied_cell_is_ignored() {
        let occupied = |c: IVec3| c == IVec3::new(2, 0, 3);
        // Looking straight down onto that column still hits the block, not the ground.
        let hit = pick(Vec3::new(2.5, 8.0, 3.5), Vec3::NEG_Y, occupied).unwrap();
        assert_eq!(hit.cell, IVec3::new(2, 0, 3));
        assert_eq!(hit.face, Face::Up);
    }

    #[test]
    fn from_below_ground_a_block_beyond_the_ground_wins() {
        let occupied = |c: IVec3| c == IVec3::new(0, 3, 0);
        let hit = pick(Vec3::new(0.5, -5.0, 0.5), Vec3::Y, occupied).unwrap();
        assert_eq!(hit.cell, IVec3::new(0, 3, 0));
        assert_eq!(hit.face, Face::Down);
    }

    #[test]
    fn from_above_ground_a_block_beyond_the_ground_wins() {
        let occupied = |c: IVec3| c == IVec3::new(0, -4, 0);
        let hit = pick(Vec3::new(0.5, 5.0, 0.5), Vec3::NEG_Y, occupied).unwrap();
        assert_eq!(hit.cell, IVec3::new(0, -4, 0));
        assert_eq!(hit.face, Face::Up);
    }

    #[test]
    fn from_below_ground_without_a_block_the_ground_is_hit() {
        let hit = pick(Vec3::new(0.5, -5.0, 0.5), Vec3::Y, none).unwrap();
        assert_eq!(hit.cell, IVec3::ZERO);
        assert_eq!(hit.face, Face::Down);
        assert_eq!(hit.placement_cell(), IVec3::new(0, -1, 0));
        assert_eq!(hit.face_centre().y, 0.0);
    }

    #[test]
    fn placement_part_is_the_third_of_the_face_under_the_point() {
        let top = FaceHit {
            cell: IVec3::ZERO,
            face: Face::Up,
        };
        for (point, part) in [
            (Vec3::new(0.1, 1.0, 0.1), IVec3::new(-1, -1, -1)),
            (Vec3::new(0.5, 1.0, 0.1), IVec3::new(0, -1, -1)),
            (Vec3::new(0.9, 1.0, 0.5), IVec3::new(1, -1, 0)),
            (Vec3::new(0.5, 1.0, 0.5), IVec3::new(0, -1, 0)),
            (Vec3::new(1.0, 1.0, 0.0), IVec3::new(1, -1, -1)),
        ] {
            assert_eq!(top.placement_part(point), part, "{point}");
        }
        // The cell east of the block at (-3, 2, 5): the point is on its west side.
        let east = FaceHit {
            cell: IVec3::new(-3, 2, 5),
            face: Face::East,
        };
        assert_eq!(
            east.placement_part(Vec3::new(-2.0, 2.9, 5.5)),
            IVec3::new(-1, 1, 0)
        );
        assert_eq!(
            east.placement_part(Vec3::new(-2.0, 2.5, 5.9)),
            IVec3::new(-1, 0, 1)
        );
    }

    #[test]
    fn layer_cell_is_where_the_ray_crosses_the_face_plane() {
        let ground = FaceHit {
            cell: IVec3::new(0, -1, 0),
            face: Face::Up,
        };
        assert_eq!(
            ground.layer_cell_on_ray(Vec3::new(3.5, 10.0, -2.5), Vec3::NEG_Y),
            Some(IVec3::new(3, -1, -3))
        );
        // The east face of the block at the origin is the plane x = 1.
        let east = FaceHit {
            cell: IVec3::ZERO,
            face: Face::East,
        };
        assert_eq!(
            east.layer_cell_on_ray(Vec3::new(6.0, 4.5, -7.5), Vec3::NEG_X),
            Some(IVec3::new(0, 4, -8))
        );
        // From behind the plane the same cells are found.
        assert_eq!(
            east.layer_cell_on_ray(Vec3::new(-6.0, 4.5, -7.5), Vec3::X),
            Some(IVec3::new(0, 4, -8))
        );
    }

    #[test]
    fn layer_cell_is_none_when_the_ray_does_not_reach_the_plane() {
        let ground = FaceHit {
            cell: IVec3::new(0, -1, 0),
            face: Face::Up,
        };
        let eye = Vec3::new(0.5, 10.0, 0.5);
        assert_eq!(ground.layer_cell_on_ray(eye, Vec3::Y), None);
        assert_eq!(ground.layer_cell_on_ray(eye, Vec3::X), None);
        assert_eq!(
            ground.layer_cell_on_ray(eye, Vec3::new(1.0, -0.001, 0.0)),
            None
        );
    }

    #[test]
    fn skyward_ray_misses_empty_world() {
        assert!(pick(Vec3::new(0.5, 2.0, 0.5), Vec3::Y, none).is_none());
    }
}
