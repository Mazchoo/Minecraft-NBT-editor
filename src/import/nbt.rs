//! Reading a Minecraft structure `.nbt` file into a [`World`].

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::Path;

use flate2::read::GzDecoder;
use glam::IVec3;

use crate::constants::{
    BLOCK_POS_TAG, BLOCK_STATE_TAG, GZIP_MAGIC, PALETTE_NAME_TAG, PALETTE_PROPERTIES_TAG,
    STRUCTURE_BLOCKS_TAG, STRUCTURE_PALETTE_TAG, STRUCTURE_PALETTES_TAG,
};
use crate::custom_block_keys::CustomBlockKey;
use crate::custom_export_keys::{
    EDITOR_STATE_PALETTE_INDEX_TAG, STRUCTURE_EDITOR_OFFSET_TAG, STRUCTURE_EDITOR_STATES_TAG,
};
use crate::nbt::{Compound, Document, List, NbtError, Tag};
use crate::world::{BlockState, World};

#[derive(Debug)]
pub enum StructureError {
    Io(io::Error),
    Nbt(NbtError),
    /// A tag the structure needs is missing or of the wrong type.
    InvalidTag(&'static str),
    /// A block's `pos` does not have exactly three coordinates.
    InvalidPos {
        block: usize,
        len: usize,
    },
    /// A block's `state` is not an index into the palette.
    InvalidState {
        block: usize,
        state: i32,
        palette_len: usize,
    },
}

impl fmt::Display for StructureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "{err}"),
            Self::Nbt(err) => write!(f, "not a structure NBT file: {err}"),
            Self::InvalidTag(name) => write!(f, "tag `{name}` is missing or of the wrong type"),
            Self::InvalidPos { block, len } => {
                write!(f, "block {block} has a pos of {len} values, expected 3")
            }
            Self::InvalidState {
                block,
                state,
                palette_len,
            } => write!(
                f,
                "block {block} has state {state}, outside the palette of {palette_len} entries"
            ),
        }
    }
}

impl std::error::Error for StructureError {}

impl From<io::Error> for StructureError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<NbtError> for StructureError {
    fn from(err: NbtError) -> Self {
        Self::Nbt(err)
    }
}

/// A structure file as read: the world built from it, and the whole file,
/// which an export of that world starts from.
pub struct Imported {
    pub world: World,
    pub document: Document,
}

/// Reads the structure file at `path`.
pub fn load(path: &Path) -> Result<Imported, StructureError> {
    from_bytes(&fs::read(path)?)
}

/// Parses a structure file, gzipped or not.
pub fn from_bytes(bytes: &[u8]) -> Result<Imported, StructureError> {
    let document = if bytes.starts_with(&GZIP_MAGIC) {
        let mut raw = Vec::new();
        GzDecoder::new(bytes).read_to_end(&mut raw)?;
        Document::from_bytes(&raw)?
    } else {
        Document::from_bytes(bytes)?
    };

    let mut palette: Vec<BlockState> = palette_entries(&document.root)?
        .iter()
        .map(block_state)
        .collect::<Result<_, _>>()?;
    // A state the editor could not write into the palette as it is takes
    // the place of the one written there. One for another block is from a
    // palette that was changed since and is left out.
    for entry in list(&document.root, STRUCTURE_EDITOR_STATES_TAG)? {
        let index = entry
            .as_compound()
            .and_then(|entry| entry.get(EDITOR_STATE_PALETTE_INDEX_TAG))
            .and_then(Tag::as_int)
            .ok_or(StructureError::InvalidTag(STRUCTURE_EDITOR_STATES_TAG))?;
        let state = block_state(entry)?;
        if let Some(written) = usize::try_from(index)
            .ok()
            .and_then(|index| palette.get_mut(index))
            && written.name == state.name
        {
            *written = state;
        }
    }

    // Blocks the editor moved up to start at zero go back where they were.
    let offset = editor_offset(&document.root)?;
    let mut blocks = Vec::new();
    for (index, entry) in block_entries(&document.root)?.iter().enumerate() {
        let (cell, state) = read_block(index, entry, palette.len())?;
        if !is_air(&palette[state]) {
            blocks.push((cell - offset, state as u32));
        }
    }

    Ok(Imported {
        world: World::from_structure(palette, blocks),
        document,
    })
}

/// Whether the structure writes `palettes` instead of `palette`.
pub(crate) fn has_several_palettes(root: &Compound) -> Result<bool, StructureError> {
    Ok(list(root, STRUCTURE_PALETTE_TAG)?.is_empty()
        && !list(root, STRUCTURE_PALETTES_TAG)?.is_empty())
}

/// The palette `state` indices refer to: `palette`, or the first of
/// `palettes` when that is written instead.
pub(crate) fn palette_entries(root: &Compound) -> Result<&[Tag], StructureError> {
    if !has_several_palettes(root)? {
        return list(root, STRUCTURE_PALETTE_TAG);
    }
    list(root, STRUCTURE_PALETTES_TAG)?[0]
        .as_list()
        .map(List::items)
        .ok_or(StructureError::InvalidTag(STRUCTURE_PALETTES_TAG))
}

/// How far the editor moved the structure up each axis when it wrote the
/// file: a block's cell in the world is its `pos` less this. Zero for a file
/// without the tag.
pub(crate) fn editor_offset(root: &Compound) -> Result<IVec3, StructureError> {
    let Some(offset) = root.get(STRUCTURE_EDITOR_OFFSET_TAG) else {
        return Ok(IVec3::ZERO);
    };
    let offset: Option<Vec<i32>> = offset
        .as_list()
        .and_then(|offset| offset.items().iter().map(Tag::as_int).collect());
    match offset.as_deref() {
        Some(&[x, y, z]) => Ok(IVec3::new(x, y, z)),
        _ => Err(StructureError::InvalidTag(STRUCTURE_EDITOR_OFFSET_TAG)),
    }
}

/// The entries of `blocks`, in file order.
pub(crate) fn block_entries(root: &Compound) -> Result<&[Tag], StructureError> {
    list(root, STRUCTURE_BLOCKS_TAG)
}

/// The cell and palette index of entry `index` of `blocks`.
pub(crate) fn read_block(
    index: usize,
    entry: &Tag,
    palette_len: usize,
) -> Result<(IVec3, usize), StructureError> {
    let entry = entry
        .as_compound()
        .ok_or(StructureError::InvalidTag(STRUCTURE_BLOCKS_TAG))?;
    let pos: Vec<i32> = entry
        .get(BLOCK_POS_TAG)
        .and_then(Tag::as_list)
        .and_then(|pos| pos.items().iter().map(Tag::as_int).collect())
        .ok_or(StructureError::InvalidTag(BLOCK_POS_TAG))?;
    let &[x, y, z] = pos.as_slice() else {
        return Err(StructureError::InvalidPos {
            block: index,
            len: pos.len(),
        });
    };
    let state = entry
        .get(BLOCK_STATE_TAG)
        .and_then(Tag::as_int)
        .ok_or(StructureError::InvalidTag(BLOCK_STATE_TAG))?;
    let state = usize::try_from(state)
        .ok()
        .filter(|&state| state < palette_len)
        .ok_or(StructureError::InvalidState {
            block: index,
            state,
            palette_len,
        })?;
    Ok((IVec3::new(x, y, z), state))
}

/// Whether cells of `state` are left empty in the world.
pub(crate) fn is_air(state: &BlockState) -> bool {
    CustomBlockKey::from_name(&state.name).is_some_and(CustomBlockKey::is_air)
}

/// The items of the list called `name`. A structure without it has none.
fn list<'a>(root: &'a Compound, name: &'static str) -> Result<&'a [Tag], StructureError> {
    match root.get(name) {
        None => Ok(&[]),
        Some(Tag::List(list)) => Ok(list.items()),
        Some(_) => Err(StructureError::InvalidTag(name)),
    }
}

/// The block state a palette entry holds.
pub(crate) fn block_state(entry: &Tag) -> Result<BlockState, StructureError> {
    let entry = entry
        .as_compound()
        .ok_or(StructureError::InvalidTag(STRUCTURE_PALETTE_TAG))?;
    let name = entry
        .get(PALETTE_NAME_TAG)
        .and_then(Tag::as_text)
        .ok_or(StructureError::InvalidTag(PALETTE_NAME_TAG))?
        .to_str()
        .into_owned();
    let properties = match entry.get(PALETTE_PROPERTIES_TAG) {
        None => BTreeMap::new(),
        Some(properties) => properties
            .as_compound()
            .and_then(|properties| {
                properties
                    .iter()
                    .map(|(name, value)| {
                        Some((
                            name.to_str().into_owned(),
                            value.as_text()?.to_str().into_owned(),
                        ))
                    })
                    .collect()
            })
            .ok_or(StructureError::InvalidTag(PALETTE_PROPERTIES_TAG))?,
    };
    Ok(BlockState { name, properties })
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use fastnbt::nbt;
    use flate2::Compression;
    use flate2::write::GzEncoder;

    use super::*;

    fn from_bytes(bytes: &[u8]) -> Result<World, StructureError> {
        super::from_bytes(bytes).map(|imported| imported.world)
    }

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    fn sample() -> Vec<u8> {
        fastnbt::to_bytes(&nbt!({
            "DataVersion": 3700,
            "size": [2, 2, 1],
            "palette": [
                { "Name": "minecraft:quartz_block" },
                { "Name": "minecraft:oak_log", "Properties": { "axis": "x" } },
                { "Name": "minecraft:air" },
            ],
            "blocks": [
                { "pos": [0, 0, 0], "state": 0 },
                { "pos": [1, 0, 0], "state": 1 },
                { "pos": [0, 1, 0], "state": 2 },
                { "pos": [1, 1, 0], "state": 0, "nbt": { "id": "minecraft:chest" } },
            ],
            "entities": [],
        }))
        .unwrap()
    }

    #[test]
    fn reads_palette_and_blocks() {
        let world = from_bytes(&sample()).unwrap();
        let mut log_x = BlockState::default_of("oak_log");
        log_x.properties.insert("axis".into(), "x".into());

        assert_eq!(world.palette().len(), 3);
        assert_eq!(
            world.get(IVec3::ZERO),
            Some(&BlockState::default_of("quartz_block"))
        );
        assert_eq!(world.get(IVec3::X), Some(&log_x));
        assert_eq!(
            world.get(IVec3::new(1, 1, 0)),
            Some(&BlockState::default_of("quartz_block"))
        );
        assert_eq!(world.bounds(), Some((IVec3::ZERO, IVec3::new(1, 1, 0))));
    }

    #[test]
    fn air_cells_are_left_empty() {
        let world = from_bytes(&sample()).unwrap();
        assert!(!world.is_occupied(IVec3::Y));
        assert_eq!(world.blocks().count(), 3);
    }

    #[test]
    fn reads_gzipped_files() {
        let world = from_bytes(&gzip(&sample())).unwrap();
        assert_eq!(world.blocks().count(), 3);
    }

    #[test]
    fn every_example_file_is_read() {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("example_nbt");
        for entry in fs::read_dir(examples).unwrap() {
            let path = entry.unwrap().path();
            if let Err(err) = load(&path) {
                panic!("{}: {err}", path.display());
            }
        }
    }

    #[test]
    fn imported_world_needs_a_mesh_rebuild() {
        let mut world = from_bytes(&sample()).unwrap();
        assert_eq!(world.take_changes(), crate::world::Changes::All);
    }

    #[test]
    fn falls_back_to_the_first_of_several_palettes() {
        let bytes = fastnbt::to_bytes(&nbt!({
            "palettes": [
                [{ "Name": "minecraft:stone" }],
                [{ "Name": "minecraft:granite" }],
            ],
            "blocks": [{ "pos": [0, 0, 0], "state": 0 }],
        }))
        .unwrap();
        let world = from_bytes(&bytes).unwrap();
        assert_eq!(
            world.get(IVec3::ZERO),
            Some(&BlockState::default_of("stone"))
        );
    }

    #[test]
    fn rejects_state_outside_the_palette() {
        let bytes = fastnbt::to_bytes(&nbt!({
            "palette": [{ "Name": "minecraft:stone" }],
            "blocks": [{ "pos": [0, 0, 0], "state": 1 }],
        }))
        .unwrap();
        assert!(matches!(
            from_bytes(&bytes),
            Err(StructureError::InvalidState {
                block: 0,
                state: 1,
                palette_len: 1
            })
        ));
    }

    #[test]
    fn rejects_malformed_pos() {
        let bytes = fastnbt::to_bytes(&nbt!({
            "palette": [{ "Name": "minecraft:stone" }],
            "blocks": [{ "pos": [0, 0], "state": 0 }],
        }))
        .unwrap();
        assert!(matches!(
            from_bytes(&bytes),
            Err(StructureError::InvalidPos { block: 0, len: 2 })
        ));
    }

    #[test]
    fn rejects_non_nbt_data() {
        assert!(matches!(
            from_bytes(b"not nbt"),
            Err(StructureError::Nbt(_))
        ));
    }
}
