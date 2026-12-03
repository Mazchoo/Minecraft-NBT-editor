//! Geometry helpers shared between renderers.

use glam::IVec3;

use crate::config::Config;
use crate::models::Face;
use crate::shapes::oval_runs;

use super::grid_mesh::Vertex;

/// [`face_triangles`] for each run of cells of the oval inscribed in the box
/// between `from` and `to` ([`oval_runs`]), which together cover the oval.
pub(super) fn oval_face_triangles(
    face: Face,
    from: IVec3,
    to: IVec3,
    color: [f32; 4],
) -> Vec<Vertex> {
    oval_runs(from, to)
        .into_iter()
        .flat_map(|(start, end)| face_triangles(face, start, end, color))
        .collect()
}

/// Two triangles covering `face` of the box of cells with opposite corner
/// cells `from` and `to` (the same cell for one block), in `color` and lifted
/// off the surface by the highlight outset.
pub(super) fn face_triangles(face: Face, from: IVec3, to: IVec3, color: [f32; 4]) -> [Vertex; 6] {
    let min = from.min(to).as_vec3();
    let size = (from.max(to) - from.min(to) + IVec3::ONE).as_vec3();
    let outset = face.offset().as_vec3() * Config::HIGHLIGHT_OUTSET;
    // The unit cube's face, stretched over the box.
    let q = face
        .world_quad(IVec3::ZERO, 0.0)
        .map(|corner| (min + glam::Vec3::from_array(corner) * size + outset).to_array());
    let v = |p: [f32; 3]| Vertex { position: p, color };
    [v(q[0]), v(q[1]), v(q[2]), v(q[0]), v(q[2]), v(q[3])]
}
