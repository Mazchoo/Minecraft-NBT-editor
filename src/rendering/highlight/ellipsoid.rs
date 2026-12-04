//! The overlay of [`HighlightShape::Ellipsoid`](super::HighlightShape).

use glam::IVec3;

use crate::models::Face;
use crate::rendering::common::face_triangles;
use crate::rendering::grid_mesh::Vertex;
use crate::shapes::ellipsoid_shell;

/// Triangles covering each patch of the outside of the ellipsoid inscribed
/// in the box between `from` and `to` ([`ellipsoid_shell`]).
pub(super) fn vertices(from: IVec3, to: IVec3, color: [f32; 4]) -> Vec<Vertex> {
    ellipsoid_shell(from, to)
        .into_iter()
        .flat_map(|(normal, start, end)| {
            let face = Face::ALL.into_iter().find(|face| face.offset() == normal);
            face.map(|face| face_triangles(face, start, end, color))
        })
        .flatten()
        .collect()
}
