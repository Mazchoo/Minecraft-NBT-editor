//! The overlay of [`HighlightShape::Rectangle`](super::HighlightShape).

use glam::IVec3;

use crate::models::Face;
use crate::rendering::common::face_triangles;
use crate::rendering::grid_mesh::Vertex;

/// Triangles covering `face` of the box of cells between `from` and `to`.
pub(super) fn vertices(face: Face, from: IVec3, to: IVec3, color: [f32; 4]) -> Vec<Vertex> {
    face_triangles(face, from, to, color).to_vec()
}
