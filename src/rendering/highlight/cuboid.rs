//! The overlay of [`HighlightShape::Box`](super::HighlightShape).

use glam::IVec3;

use crate::models::Face;
use crate::rendering::common::face_triangles;
use crate::rendering::grid_mesh::Vertex;

/// Triangles covering every face of the box of cells between `from` and
/// `to`.
pub(super) fn vertices(from: IVec3, to: IVec3, color: [f32; 4]) -> Vec<Vertex> {
    Face::ALL
        .into_iter()
        .flat_map(|side| face_triangles(side, from, to, color))
        .collect()
}
