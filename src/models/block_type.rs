#![allow(dead_code)] // consumed by the viewport once textured block drawing lands

use super::banner::BannerKind;
use super::block::BasicBlock;
use super::chest::ChestKind;
use super::end_portal::EndPortalKind;
use super::head::HeadKind;
use super::sign::SignKind;
use crate::custom_block_keys::CustomBlockKey;
use std::collections::BTreeSet;

/// Classification of a resolved block. Families are opt-in specialisations;
/// anything with geometry that no family claims is [`Self::Elements`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockType {
    /// Full cube from `cube_all` / `cube_column`. Fast path, skips element parsing.
    Basic(BasicBlock),
    /// Anything else with geometry: drawn from the element list.
    Elements,
    /// A sign: no model geometry, drawn from hand-built boxes.
    Sign(SignKind),
    /// A banner: no model geometry, drawn from hand-built boxes.
    Banner(BannerKind),
    /// A chest: no model geometry, drawn from hand-built boxes.
    Chest(ChestKind),
    /// A mob head: no model geometry, drawn from hand-built boxes.
    Head(HeadKind),
    /// One half of a bed: no model geometry, drawn from hand-built boxes.
    Bed,
    /// A conduit: no model geometry, drawn from a hand-built box.
    Conduit,
    /// An end portal or end gateway: no model geometry, drawn from a
    /// hand-built box with the baked surface.
    EndPortal(EndPortalKind),
    /// Water, lava or a bubble column: no model geometry, drawn as a full cube.
    Liquid,
    /// No geometry anywhere in the model chain: drawn as an inset placeholder.
    BlockEntity,
    /// Deliberately draws nothing: air, barrier, structure void.
    Invisible,
}

impl BlockType {
    /// Classifies a resolved block. Degenerate cases first, then families,
    /// then [`Self::Elements`].
    ///
    /// `tags` are the block tags the block is in, which tell a sign.
    pub fn classify(
        name: &str,
        tags: &BTreeSet<String>,
        parent_stem: Option<&str>,
        has_geometry: bool,
    ) -> Self {
        if is_invisible(name) {
            return Self::Invisible;
        }
        if !has_geometry {
            if let Some(kind) = SignKind::from_tags(tags) {
                return Self::Sign(kind);
            }
            if let Some(kind) = BannerKind::from_name(name) {
                return Self::Banner(kind);
            }
            if let Some(kind) = ChestKind::from_name(name) {
                return Self::Chest(kind);
            }
            if let Some(kind) = HeadKind::from_name(name) {
                return Self::Head(kind);
            }
            if super::bed::is_bed(name) {
                return Self::Bed;
            }
            if super::conduit::is_conduit(name) {
                return Self::Conduit;
            }
            if let Some(kind) = EndPortalKind::from_name(name) {
                return Self::EndPortal(kind);
            }
            if super::liquid::is_liquid(name) {
                return Self::Liquid;
            }
            return Self::BlockEntity;
        }
        match parent_stem.and_then(BasicBlock::from_parent) {
            Some(basic) => Self::Basic(basic),
            None => Self::Elements,
        }
    }
}

fn is_invisible(name: &str) -> bool {
    CustomBlockKey::from_name(name).is_some_and(|key| {
        key.is_air()
            || matches!(
                key,
                CustomBlockKey::Barrier | CustomBlockKey::StructureVoid | CustomBlockKey::Light
            )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Classifies a block that is in no tag.
    fn untagged(name: &str, parent_stem: Option<&str>, has_geometry: bool) -> BlockType {
        BlockType::classify(name, &BTreeSet::new(), parent_stem, has_geometry)
    }

    fn tagged(tag: &str) -> BTreeSet<String> {
        BTreeSet::from([tag.to_owned()])
    }

    #[test]
    fn a_sign_is_told_by_its_tags_whatever_its_name_or_namespace() {
        let wall = tagged(crate::constants::WALL_SIGNS_TAG);
        for name in ["minecraft:oak_wall_sign", "cobblemon:apricorn_wall_sign"] {
            assert_eq!(
                BlockType::classify(name, &wall, None, false),
                BlockType::Sign(SignKind::Wall)
            );
            // The name alone says nothing.
            assert_eq!(untagged(name, None, false), BlockType::BlockEntity);
        }
        // A tagged block whose model has geometry is drawn from it.
        assert_eq!(
            BlockType::classify("create:sign", &wall, None, true),
            BlockType::Elements
        );
    }

    #[test]
    fn classify_order_invisible_then_entity_then_family() {
        assert_eq!(
            untagged("minecraft:air", Some("minecraft:block/cube_all"), true),
            BlockType::Invisible
        );
        assert_eq!(
            untagged("minecraft:shulker_box", None, false),
            BlockType::BlockEntity
        );
        assert_eq!(
            untagged("minecraft:trapped_chest", None, false),
            BlockType::Chest(ChestKind::Trapped)
        );
        assert_eq!(
            untagged("minecraft:red_wall_banner", None, false),
            BlockType::Banner(BannerKind::Wall)
        );
        assert_eq!(
            untagged("minecraft:dragon_wall_head", None, false),
            BlockType::Head(HeadKind {
                mob: crate::models::head::HeadMob::Dragon,
                wall: true
            })
        );
        assert_eq!(untagged("minecraft:lime_bed", None, false), BlockType::Bed);
        assert_eq!(
            untagged("minecraft:conduit", None, false),
            BlockType::Conduit
        );
        assert_eq!(
            untagged("minecraft:end_gateway", None, false),
            BlockType::EndPortal(EndPortalKind::Gateway)
        );
        assert_eq!(untagged("minecraft:water", None, false), BlockType::Liquid);
        assert_eq!(
            untagged("minecraft:stone", Some("minecraft:block/cube_all"), true),
            BlockType::Basic(BasicBlock::All)
        );
        assert_eq!(
            untagged(
                "minecraft:quartz_pillar",
                Some("minecraft:block/cube_column"),
                true
            ),
            BlockType::Basic(BasicBlock::Column)
        );
        assert_eq!(
            untagged("minecraft:oak_stairs", Some("minecraft:block/stairs"), true),
            BlockType::Elements
        );
    }
}
