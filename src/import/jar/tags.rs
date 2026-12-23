//! Block tags: the lists in `data/{namespace}/tags/blocks/` by which a jar
//! says what its blocks are. A mod adds its own blocks to vanilla's tags,
//! so a tag is the same for every jar's blocks.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use serde::Deserialize;

use crate::constants::BLOCK_TAG_DIRS;
use crate::resource_id::resource_id;

use super::{AssetPath, JarError};

/// What each block tag lists, by tag id (`minecraft:wall_signs`): block ids,
/// and other tags written `#minecraft:signs`, in the order the jars list
/// them.
pub type BlockTags = BTreeMap<String, Vec<String>>;

/// Matches `data/{namespace}/tags/blocks/{path}.json` (`tags/block/` from
/// Minecraft 1.21) and returns the id of the tag, `{namespace}:{path}`.
pub(crate) fn match_block_tag(entry_name: &str) -> Option<String> {
    let asset = AssetPath::parse_in("data", entry_name, "tags")?;
    if !asset.extension.eq_ignore_ascii_case("json") {
        return None;
    }
    let path = BLOCK_TAG_DIRS
        .iter()
        .find_map(|dir| asset.path.strip_prefix(dir)?.strip_prefix('/'))?;
    Some(format!("{}:{path}", asset.namespace))
}

/// Adds what the tag file `bytes` lists to the tag `tag`, after what the
/// jars before it listed, or in place of that when the file says `replace`.
pub(crate) fn ingest_block_tag(tags: &mut BlockTags, tag: String, bytes: &[u8]) {
    let file: TagFile = match serde_json::from_slice(bytes) {
        Ok(file) => file,
        Err(err) => {
            log::warn!("failed to parse block tag {tag}: {err}");
            return;
        }
    };
    let listed = tags.entry(tag).or_default();
    if file.replace {
        listed.clear();
    }
    for value in file.values {
        let entry = value.entry();
        if !listed.contains(&entry) {
            listed.push(entry);
        }
    }
}

/// Every tag each block is in, by block id, with the tags a tag lists
/// followed through to their blocks.
pub fn tags_of_blocks(tags: &BlockTags) -> BTreeMap<String, BTreeSet<String>> {
    let mut of_blocks: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for tag in tags.keys() {
        let mut blocks = BTreeSet::new();
        collect_blocks(tags, tag, &mut BTreeSet::new(), &mut blocks);
        for block in blocks {
            of_blocks.entry(block).or_default().insert(tag.clone());
        }
    }
    of_blocks
}

/// Adds the blocks of `tag` to `blocks`. `seen` holds the tags already
/// followed, so tags that list each other end.
fn collect_blocks(
    tags: &BlockTags,
    tag: &str,
    seen: &mut BTreeSet<String>,
    blocks: &mut BTreeSet<String>,
) {
    if !seen.insert(tag.to_owned()) {
        return;
    }
    for entry in tags.get(tag).into_iter().flatten() {
        match entry.strip_prefix('#') {
            Some(listed) => collect_blocks(tags, listed, seen, blocks),
            None => {
                blocks.insert(entry.clone());
            }
        }
    }
}

/// Writes every block tag into one manifest, keyed by tag id.
pub(crate) fn write_manifest(path: &Path, tags: &BlockTags) -> Result<(), JarError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut file = File::create(path)?;
    serde_json::to_writer(&mut file, tags)?;
    file.flush()?;
    file.sync_all()?;
    Ok(())
}

/// The tag manifest at `path`. Empty when it is missing, as for a cache
/// imported before tags were kept, or cannot be read.
pub fn load_manifest(path: &Path) -> BlockTags {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return BlockTags::new(),
        Err(err) => {
            log::error!("failed to read {}: {err}", path.display());
            return BlockTags::new();
        }
    };
    serde_json::from_str(&text).unwrap_or_else(|err| {
        log::error!("failed to parse {}: {err}", path.display());
        BlockTags::new()
    })
}

/// One `data/{namespace}/tags/blocks/{tag}.json`.
#[derive(Deserialize)]
struct TagFile {
    #[serde(default)]
    replace: bool,
    #[serde(default)]
    values: Vec<TagValue>,
}

/// An entry of a tag file: an id, or an id that may be missing.
#[derive(Deserialize)]
#[serde(untagged)]
enum TagValue {
    Id(String),
    Optional { id: String },
}

impl TagValue {
    /// The entry with its namespace written out, a tag keeping its `#`.
    fn entry(self) -> String {
        let (Self::Id(id) | Self::Optional { id }) = self;
        match id.strip_prefix('#') {
            Some(tag) => format!("#{}", resource_id(tag)),
            None => resource_id(&id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_tags_are_matched_in_both_folder_names() {
        assert_eq!(
            match_block_tag("data/minecraft/tags/blocks/wall_signs.json").as_deref(),
            Some("minecraft:wall_signs")
        );
        assert_eq!(
            match_block_tag("data/minecraft/tags/block/mineable/axe.json").as_deref(),
            Some("minecraft:mineable/axe")
        );
        assert_eq!(
            match_block_tag("data/minecraft/tags/items/signs.json"),
            None
        );
        assert_eq!(
            match_block_tag("assets/minecraft/tags/blocks/signs.json"),
            None
        );
        assert_eq!(
            match_block_tag("data/minecraft/tags/blocks/signs.txt"),
            None
        );
    }

    #[test]
    fn a_later_jar_adds_to_a_tag_unless_it_replaces_it() {
        let mut tags = BlockTags::new();
        let tag = || "minecraft:standing_signs".to_owned();
        ingest_block_tag(&mut tags, tag(), br#"{"values": ["minecraft:oak_sign"]}"#);
        ingest_block_tag(
            &mut tags,
            tag(),
            br##"{"replace": false, "values": ["#cobblemon:standing_signs", "oak_sign"]}"##,
        );
        assert_eq!(
            tags["minecraft:standing_signs"],
            ["minecraft:oak_sign", "#cobblemon:standing_signs"]
        );
        ingest_block_tag(
            &mut tags,
            tag(),
            br#"{"replace": true, "values": [{"id": "create:sign", "required": false}]}"#,
        );
        assert_eq!(tags["minecraft:standing_signs"], ["create:sign"]);
        // A file that cannot be read leaves the tag as it was.
        ingest_block_tag(&mut tags, tag(), b"not json");
        assert_eq!(tags["minecraft:standing_signs"], ["create:sign"]);
    }

    #[test]
    fn a_block_is_in_every_tag_that_reaches_it() {
        let tags: BlockTags = [
            (
                "minecraft:signs",
                vec!["#minecraft:standing_signs", "#minecraft:signs"],
            ),
            (
                "minecraft:standing_signs",
                vec!["minecraft:oak_sign", "#cobblemon:standing_signs"],
            ),
            (
                "cobblemon:standing_signs",
                vec!["cobblemon:apricorn_sign", "#gone:tag"],
            ),
        ]
        .into_iter()
        .map(|(tag, listed)| {
            (
                tag.to_owned(),
                listed.into_iter().map(str::to_owned).collect(),
            )
        })
        .collect();
        let of_blocks = tags_of_blocks(&tags);
        let apricorn: Vec<&str> = of_blocks["cobblemon:apricorn_sign"]
            .iter()
            .map(String::as_str)
            .collect();
        assert_eq!(
            apricorn,
            [
                "cobblemon:standing_signs",
                "minecraft:signs",
                "minecraft:standing_signs"
            ]
        );
        assert_eq!(of_blocks["minecraft:oak_sign"].len(), 2);
    }
}
