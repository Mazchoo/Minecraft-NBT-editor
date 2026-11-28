//! Hand-built geometry for liquids.
//!
//! Vanilla draws liquids with a fluid renderer; their models hold a particle
//! texture and no elements. The editor draws a liquid as a full cube faced
//! with that texture, each side culled against its neighbour.

use glam::Vec3;

use super::block::Face;
use super::element::{Element, ElementFace, default_uv};
use crate::custom_block_keys::CustomBlockKey;

/// Whether `name` is drawn as a liquid: water, lava or a bubble column.
pub fn is_liquid(name: &str) -> bool {
    matches!(
        CustomBlockKey::from_name(name),
        Some(CustomBlockKey::Water | CustomBlockKey::Lava | CustomBlockKey::BubbleColumn)
    )
}

/// A full cube faced with `texture`. Faces carry tint index 0, which
/// [`super::element::tint_color`] resolves per liquid.
pub(crate) fn elements(texture: &str) -> Vec<Element> {
    let from = Vec3::ZERO;
    let to = Vec3::splat(16.0);
    let faces = Face::ALL.map(|face| {
        Some(ElementFace::new(
            texture.to_owned(),
            default_uv(face, from, to),
            0,
            Some(face),
            Some(0),
        ))
    });
    vec![Element::new(from, to, None, faces, true)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::block::element_covers_face;

    #[test]
    fn liquid_is_a_full_cube_culled_by_neighbours() {
        assert!(is_liquid("minecraft:water"));
        assert!(is_liquid("minecraft:lava"));
        assert!(is_liquid("minecraft:bubble_column"));
        assert!(!is_liquid("minecraft:water_cauldron"));
        let elements = elements("water_still");
        assert_eq!(elements.len(), 1);
        for face in Face::ALL {
            assert!(element_covers_face(&elements[0], face), "{face:?}");
            let drawn = elements[0].faces()[face.index()].as_ref().unwrap();
            assert_eq!(drawn.texture(), "water_still");
            assert_eq!(drawn.cullface(), Some(face));
        }
    }
}
