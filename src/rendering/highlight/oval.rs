//! The overlay of [`HighlightShape::Oval`](super::HighlightShape).

use glam::IVec3;

use crate::models::Face;
use crate::rendering::common::face_triangles;
use crate::rendering::grid_mesh::Vertex;
use crate::shapes::oval_runs;

/// Triangles covering `face` of each run of cells of the oval inscribed in
/// the box between `from` and `to` ([`oval_runs`]), which together cover the
/// oval.
pub(super) fn vertices(face: Face, from: IVec3, to: IVec3, color: [f32; 4]) -> Vec<Vertex> {
    oval_runs(from, to)
        .into_iter()
        .flat_map(|(start, end)| face_triangles(face, start, end, color))
        .collect()
}
