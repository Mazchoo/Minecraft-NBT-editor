//! Namespaced resource ids, as Minecraft writes them: `minecraft:oak_log`
//! for a block, `minecraft:block/oak_log` for a block's model or texture.
//!
//! Every library key is such an id, and a cached file sits in the folders
//! its id names: `minecraft/block/oak_log.json`.

use crate::constants::{BLOCK_ASSET_DIR, DEFAULT_NAMESPACE, ENTITY_TEXTURE_DIR};

/// `id` with its namespace written out: [`DEFAULT_NAMESPACE`] when it names
/// none, as Minecraft reads it. `#slot` indirections are returned unchanged.
pub fn resource_id(id: &str) -> String {
    if id.starts_with('#') || id.contains(':') {
        id.to_owned()
    } else {
        format!("{DEFAULT_NAMESPACE}:{id}")
    }
}

/// The namespace and path of `id`. An id without a namespace is in
/// [`DEFAULT_NAMESPACE`].
pub fn split(id: &str) -> (&str, &str) {
    id.split_once(':').unwrap_or((DEFAULT_NAMESPACE, id))
}

/// The path of `id` when it is in [`DEFAULT_NAMESPACE`], and `None` for any
/// other namespace.
pub fn vanilla_path(id: &str) -> Option<&str> {
    let (namespace, path) = split(id);
    (namespace == DEFAULT_NAMESPACE).then_some(path)
}

/// The model or texture a block has under its own name: `minecraft:stone`
/// gives `minecraft:block/stone`.
pub fn block_asset(block: &str) -> String {
    let (namespace, path) = split(block);
    format!("{namespace}:{BLOCK_ASSET_DIR}/{path}")
}

/// The block a block model is named after: `minecraft:block/stone` gives
/// `minecraft:stone`. `None` for an id outside the block folder.
pub fn block_of_asset(asset: &str) -> Option<String> {
    let (namespace, path) = split(asset);
    let block = path.strip_prefix(BLOCK_ASSET_DIR)?.strip_prefix('/')?;
    Some(format!("{namespace}:{block}"))
}

/// The vanilla block model or texture called `stem`:
/// `minecraft:block/{stem}`.
pub fn vanilla_block_asset(stem: &str) -> String {
    format!("{DEFAULT_NAMESPACE}:{BLOCK_ASSET_DIR}/{stem}")
}

/// Texture key of a tile the editor cuts from a vanilla entity texture:
/// `minecraft:entity/{name}`.
pub fn entity_tile(name: &str) -> String {
    format!("{DEFAULT_NAMESPACE}:{ENTITY_TEXTURE_DIR}/{name}")
}

/// Where the file of `id` sits in its cache directory, with forward
/// slashes: `minecraft/block/stone.json` for `minecraft:block/stone`.
pub fn cache_file(id: &str, extension: &str) -> String {
    let (namespace, path) = split(id);
    format!("{namespace}/{path}.{extension}")
}

/// `id` as the editor shows it: without its namespace when that is
/// [`DEFAULT_NAMESPACE`], whole otherwise.
pub fn display_name(id: &str) -> &str {
    match id.split_once(':') {
        Some((namespace, path)) if namespace == DEFAULT_NAMESPACE => path,
        _ => id,
    }
}

/// A short name for the resource `id`, for naming things after it: its file
/// stem, after its namespace when that is not [`DEFAULT_NAMESPACE`].
/// `minecraft:block/stone` gives `stone`, `create:block/casing` gives
/// `create_casing`.
pub fn short_name(id: &str) -> String {
    let (namespace, path) = split(id);
    let stem = path.rsplit_once('/').map_or(path, |(_, stem)| stem);
    if namespace == DEFAULT_NAMESPACE {
        stem.to_owned()
    } else {
        format!("{namespace}_{stem}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_id_adds_the_default_namespace_only_when_missing() {
        assert_eq!(resource_id("block/cube"), "minecraft:block/cube");
        assert_eq!(resource_id("minecraft:block/cube"), "minecraft:block/cube");
        assert_eq!(resource_id("create:block/casing"), "create:block/casing");
        assert_eq!(resource_id("stone"), "minecraft:stone");
        assert_eq!(resource_id("#all"), "#all");
    }

    #[test]
    fn vanilla_path_is_none_for_another_namespace() {
        assert_eq!(vanilla_path("minecraft:chest"), Some("chest"));
        assert_eq!(vanilla_path("chest"), Some("chest"));
        assert_eq!(vanilla_path("create:chest"), None);
    }

    #[test]
    fn a_block_and_its_asset_name_each_other() {
        assert_eq!(block_asset("minecraft:stone"), "minecraft:block/stone");
        assert_eq!(block_asset("create:casing"), "create:block/casing");
        assert_eq!(
            block_of_asset("create:block/casing").as_deref(),
            Some("create:casing")
        );
        assert_eq!(block_of_asset("minecraft:item/stick"), None);
        assert_eq!(vanilla_block_asset("bell_top"), "minecraft:block/bell_top");
        assert_eq!(entity_tile("bed_red"), "minecraft:entity/bed_red");
    }

    #[test]
    fn cache_files_sit_in_the_folders_of_their_id() {
        assert_eq!(
            cache_file("minecraft:block/stone", "json"),
            "minecraft/block/stone.json"
        );
        assert_eq!(
            cache_file("create:block/palettes/tile", "png"),
            "create/block/palettes/tile.png"
        );
    }

    #[test]
    fn names_shown_drop_only_the_default_namespace() {
        assert_eq!(display_name("minecraft:oak_log"), "oak_log");
        assert_eq!(display_name("create:casing"), "create:casing");
        assert_eq!(short_name("minecraft:block/stone"), "stone");
        assert_eq!(short_name("create:block/palettes/tile"), "create_tile");
    }
}
