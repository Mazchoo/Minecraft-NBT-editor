//! Writing a [`World`] to a Minecraft structure `.nbt` file.
//!
//! The export starts from the file the world was imported from and replaces
//! only what the world holds: `size`, the palette and `blocks`. Every other
//! tag, the order of the tags and the order of the blocks are the file's, so
//! a world that was not edited is written back byte for byte.
//!
//! The editor can turn a block in ways Minecraft has no blockstate for.
//! Such a block is written twice:
//!
//! - in the palette, as the closest blockstate Minecraft does have, so the
//!   file still loads in Minecraft;
//! - in the `nbt_editor_states` tag, exactly as the editor holds it.
//!   Minecraft ignores this tag. The editor reads it on import and restores
//!   the block's exact turn.
//!
//! The palette entry of such a block is chosen on every export, so it is
//! not copied from the file.
//!
//! Positions in a structure start at zero, so a world with blocks below
//! zero on an axis is written moved up that axis. How far is written in the
//! `nbt_editor_offset` tag, which Minecraft also ignores, and an import moves
//! the blocks back.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::Write;
use std::path::Path;

use flate2::{Compression, GzBuilder};
use glam::IVec3;

use crate::block_models::ModelLibrary;
use crate::constants::{
    BLOCK_ENTITY_TAG, BLOCK_POS_TAG, BLOCK_STATE_TAG, ENTITY_BLOCK_POS_TAG, ENTITY_POS_TAG,
    EXPORT_DATA_VERSION, PALETTE_NAME_TAG, PALETTE_PROPERTIES_TAG, STRUCTURE_BLOCKS_TAG,
    STRUCTURE_DATA_VERSION_TAG, STRUCTURE_ENTITIES_TAG, STRUCTURE_PALETTE_TAG,
    STRUCTURE_PALETTES_TAG, STRUCTURE_SIZE_TAG,
};
use crate::custom_export_keys::{
    EDITOR_STATE_PALETTE_INDEX_TAG, STRUCTURE_EDITOR_OFFSET_TAG, STRUCTURE_EDITOR_STATES_TAG,
};
use crate::import::nbt::{
    StructureError, block_entries, block_state, editor_offset, has_several_palettes, is_air,
    palette_entries, read_block,
};
use crate::models::{Block, BlockType};
use crate::nbt::{Compound, Document, List, Tag};
use crate::rendering::{drawn_faces, drawn_shape};
use crate::variants_constants::{
    FACING_PROPERTY, IMPLICIT_FACINGS, ROTATION_PROPERTY, ROTATION_STEPS,
};
use crate::world::{BlockState, World};

/// Writes `world` to `path` as a gzipped structure file. `source` is the
/// file the world was imported from, if it was. A state the editor added is
/// written as the blockstate `models` draws the same ([`written_state`]).
pub fn save(
    world: &World,
    source: Option<&Document>,
    path: &Path,
    models: &ModelLibrary,
) -> Result<(), StructureError> {
    let written = |state: &BlockState| written_state(state, models);
    fs::write(path, gzipped(&to_document_as(world, source, &written)?)?)?;
    Ok(())
}

/// `world` as a gzipped structure file, compressed the way Minecraft
/// compresses it.
#[cfg(test)]
pub fn to_bytes(world: &World, source: Option<&Document>) -> Result<Vec<u8>, StructureError> {
    gzipped(&to_document(world, source)?)
}

fn gzipped(document: &Document) -> Result<Vec<u8>, StructureError> {
    let raw = document.to_bytes()?;
    let mut encoder = GzBuilder::new().write(Vec::new(), Compression::default());
    encoder.write_all(&raw)?;
    Ok(encoder.finish()?)
}

/// `world` as a structure, starting from `source`, with no model library
/// to choose blockstates by ([`BlockState::exported`]).
#[cfg(test)]
pub fn to_document(world: &World, source: Option<&Document>) -> Result<Document, StructureError> {
    to_document_as(world, source, &BlockState::exported)
}

/// The blockstate `state` is written as: one Minecraft has, drawn like the
/// state is in the editor.
///
/// A state that is one of the block's own and has no free turn is written
/// as it is. Otherwise, of the block's states, the one drawn the same is
/// written: with the same textures in the same places if there is one, or
/// else the same faces whichever way up their textures are, or else filling
/// the same space ([`drawn_shape`]), and of several the one that changes the
/// fewest properties. A trapdoor turned to stand against a wall is written
/// `open=true`, a log laid down with its `axis`, a stair turned onto its
/// back as the upside-down stair it then is. When no state of the block
/// fills the space it does, the free turn is written into `facing` or
/// `axis` ([`BlockState::exported`]).
///
/// A block built by hand (a sign, a head, a chest) is drawn by `facing` or
/// `rotation` although its blockstate file lists neither. Its states with
/// each value of those are tried as well, and a state that leaves the
/// property out is turned from the value it is drawn with: a wall sign with
/// no `facing`, turned to hang on another wall, is written with the `facing`
/// that hangs it there.
pub fn written_state(state: &BlockState, models: &ModelLibrary) -> BlockState {
    let base = state.with_turn(crate::models::StateRotation::IDENTITY);
    let variants = models.states(&state.name);
    let is_variant = |candidate: &BlockState| {
        variants.iter().any(|variant| {
            variant
                .iter()
                .all(|(name, value)| candidate.properties.get(name) == Some(value))
        })
    };
    if base == *state && is_variant(state) {
        return base;
    }
    let drawn = |state: &BlockState| {
        Block::from_resolved(
            state.name.as_str(),
            &models.resolve(&state.name, &state.properties),
        )
    };
    let mut candidates: Vec<BlockState> = variants
        .iter()
        .map(|variant| {
            let mut candidate = base.clone();
            candidate.properties.extend(variant.clone());
            candidate
        })
        .collect();
    // The state with the orientation it is drawn in written out, for a
    // block whose blockstate file does not list it.
    let before = drawn(&base);
    let from_models = matches!(
        before.block_type(),
        BlockType::Basic(_) | BlockType::Elements
    );
    let oriented = if from_models && models.is_defined(&state.name) {
        base.clone()
    } else {
        base.with_implicit_orientation(|candidate| drawn(candidate).draws_like(&before))
    };
    let rotations = (0..ROTATION_STEPS).map(|step| step.to_string());
    let facings = IMPLICIT_FACINGS.iter().map(|facing| (*facing).to_owned());
    for (property, values) in [
        (FACING_PROPERTY, facings.collect::<Vec<_>>()),
        (ROTATION_PROPERTY, rotations.collect()),
    ] {
        if !oriented.properties.contains_key(property) || base.properties.contains_key(property) {
            continue;
        }
        candidates.extend(values.into_iter().map(|value| {
            let mut candidate = oriented.clone();
            candidate.properties.insert(property.to_owned(), value);
            candidate
        }));
    }
    let changes = |candidate: &BlockState| {
        candidate
            .properties
            .iter()
            .filter(|(name, value)| base.properties.get(*name) != Some(*value))
            .count()
    };
    candidates.sort_by_key(changes);
    let target = drawn(state);
    [true, false]
        .into_iter()
        .find_map(|textured| {
            let wanted = drawn_faces(&target, textured);
            candidates
                .iter()
                .find(|candidate| drawn_faces(&drawn(candidate), textured) == wanted)
        })
        .or_else(|| {
            let wanted = drawn_shape(&target);
            candidates
                .iter()
                .find(|candidate| !wanted.is_empty() && drawn_shape(&drawn(candidate)) == wanted)
        })
        .cloned()
        .unwrap_or_else(|| oriented.with_turn(state.turn()).exported())
}

/// `world` as a structure, starting from `source`. `written` gives the
/// blockstate each state the editor added is written as.
///
/// `world` must have been built from `source`: its palette starts with the
/// entries of the file's.
fn to_document_as(
    world: &World,
    source: Option<&Document>,
    written: &dyn Fn(&BlockState) -> BlockState,
) -> Result<Document, StructureError> {
    let mut document = source.cloned().unwrap_or_else(empty_structure);
    let root = &mut document.root;
    let palette = world.palette();
    let source_palette_len = palette_entries(root)?.len().min(palette.len());

    // Entries the editor added are written only when a block uses them.
    let added: BTreeSet<u32> = world
        .blocks()
        .map(|(_, state)| state)
        .filter(|&state| state as usize >= source_palette_len)
        .collect();
    let written_index = |state: u32| match added.iter().position(|&index| index == state) {
        Some(position) => (source_palette_len + position) as i32,
        None => state as i32,
    };

    // Structure positions start at zero. Blocks placed below that move the
    // whole structure up, never by less than the file was moved, so the
    // cells it covers stay covered.
    let source_shift = editor_offset(root)?;
    let bounds = world.bounds();
    let shift = bounds
        .map_or(IVec3::ZERO, |(min, _)| -min)
        .max(source_shift)
        .max(IVec3::ZERO);

    let mut cells: HashMap<IVec3, u32> = world.blocks().collect();
    let mut blocks = List::new();
    for (index, entry) in block_entries(root)?.iter().enumerate() {
        let (pos, was) = read_block(index, entry, source_palette_len)?;
        let cell = pos - source_shift;
        let now = cells.remove(&cell);
        // The world leaves air cells empty; they stay in the file until a
        // block takes their place.
        if now.is_none() && !is_air(&palette[was]) {
            continue;
        }
        let mut entry = entry.clone();
        let fields = entry.as_compound_mut().expect("read_block checked it");
        if let Some(now) = now {
            if palette[now as usize].name != palette[was].name {
                fields.remove(BLOCK_ENTITY_TAG);
            }
            fields.set(BLOCK_STATE_TAG, Tag::Int(written_index(now)));
        }
        fields.set(BLOCK_POS_TAG, pos_tag(cell + shift));
        blocks.push(entry);
    }
    let mut placed: Vec<(IVec3, u32)> = cells.into_iter().collect();
    placed.sort_by_key(|(cell, _)| (cell.y, cell.x, cell.z));
    for (cell, state) in placed {
        let mut fields = Compound::new();
        fields.set(BLOCK_STATE_TAG, Tag::Int(written_index(state)));
        fields.set(BLOCK_POS_TAG, pos_tag(cell + shift));
        blocks.push(Tag::Compound(fields));
    }
    root.set(STRUCTURE_BLOCKS_TAG, Tag::List(blocks));

    // The palette is written from the world's states: the file's, then
    // the ones the editor added. An entry of the file's is kept when it
    // already says its state.
    let states: Vec<&BlockState> = palette[..source_palette_len]
        .iter()
        .chain(added.iter().map(|&index| &palette[index as usize]))
        .collect();
    let mut lists: Vec<&mut List> = Vec::new();
    if has_several_palettes(root)? {
        let palettes = root
            .get_mut(STRUCTURE_PALETTES_TAG)
            .and_then(Tag::as_list_mut)
            .ok_or(StructureError::InvalidTag(STRUCTURE_PALETTES_TAG))?;
        for palette in palettes.items_mut() {
            lists.push(
                palette
                    .as_list_mut()
                    .ok_or(StructureError::InvalidTag(STRUCTURE_PALETTES_TAG))?,
            );
        }
    } else {
        if root.get(STRUCTURE_PALETTE_TAG).is_none() {
            root.set(STRUCTURE_PALETTE_TAG, Tag::List(List::new()));
        }
        lists.push(
            root.get_mut(STRUCTURE_PALETTE_TAG)
                .and_then(Tag::as_list_mut)
                .ok_or(StructureError::InvalidTag(STRUCTURE_PALETTE_TAG))?,
        );
    }
    for list in lists {
        for (index, state) in states.iter().enumerate() {
            if index >= list.items().len() {
                list.push(palette_tag(&written(state)));
            } else if let Some(entry) = list.items_mut().into_iter().nth(index)
                && !says(entry, state)?
            {
                *entry = palette_tag(&written(state));
            }
        }
    }

    // The state of every written palette entry that is not the state the
    // world holds for it, so that an import gets the world's back.
    let mut editor_states = List::new();
    for (index, (entry, state)) in palette_entries(root)?.iter().zip(&states).enumerate() {
        if block_state(entry)? != **state {
            let mut entry = palette_tag(state);
            let fields = entry.as_compound_mut().expect("palette_tag makes one");
            fields.set(EDITOR_STATE_PALETTE_INDEX_TAG, Tag::Int(index as i32));
            editor_states.push(entry);
        }
    }
    if editor_states.items().is_empty() {
        root.remove(STRUCTURE_EDITOR_STATES_TAG);
    } else {
        root.set(STRUCTURE_EDITOR_STATES_TAG, Tag::List(editor_states));
    }

    // Never smaller than the file's size, so its empty margins are kept.
    let mut size = size_of(root) - source_shift + shift;
    if let Some((_, max)) = bounds {
        size = size.max(max + shift + IVec3::ONE);
    }
    root.set(STRUCTURE_SIZE_TAG, pos_tag(size));

    // The file's entities are where its own shift put them.
    if shift != source_shift {
        shift_entities(root, shift - source_shift);
    }

    // The shift is written down so that an import can undo it.
    if shift == IVec3::ZERO {
        root.remove(STRUCTURE_EDITOR_OFFSET_TAG);
    } else {
        root.set(STRUCTURE_EDITOR_OFFSET_TAG, pos_tag(shift));
    }
    Ok(document)
}

/// What a world that was not imported is written into.
fn empty_structure() -> Document {
    let mut root = Compound::new();
    root.set(STRUCTURE_SIZE_TAG, pos_tag(IVec3::ZERO));
    root.set(STRUCTURE_BLOCKS_TAG, Tag::List(List::new()));
    root.set(STRUCTURE_PALETTE_TAG, Tag::List(List::new()));
    root.set(STRUCTURE_ENTITIES_TAG, Tag::List(List::new()));
    root.set(STRUCTURE_DATA_VERSION_TAG, Tag::Int(EXPORT_DATA_VERSION));
    Document {
        root,
        ..Document::default()
    }
}

fn pos_tag(pos: IVec3) -> Tag {
    Tag::List(pos.to_array().into_iter().map(Tag::Int).collect())
}

/// Whether the file's palette `entry` can stay where `state` is written:
/// it is that state, or it is another block, as an entry of a second
/// palette is.
fn says(entry: &Tag, state: &BlockState) -> Result<bool, StructureError> {
    let entry = block_state(entry)?;
    Ok(entry == *state || entry.name != state.name)
}

fn palette_tag(state: &BlockState) -> Tag {
    let mut entry = Compound::new();
    entry.set(PALETTE_NAME_TAG, Tag::string(&state.name));
    if !state.properties.is_empty() {
        let mut properties = Compound::new();
        for (name, value) in &state.properties {
            properties.set(name, Tag::string(value));
        }
        entry.set(PALETTE_PROPERTIES_TAG, Tag::Compound(properties));
    }
    Tag::Compound(entry)
}

/// The structure's `size`, or zero when it has none.
fn size_of(root: &Compound) -> IVec3 {
    root.get(STRUCTURE_SIZE_TAG)
        .and_then(Tag::as_list)
        .and_then(|size| match size.items() {
            [Tag::Int(x), Tag::Int(y), Tag::Int(z)] => Some(IVec3::new(*x, *y, *z)),
            _ => None,
        })
        .unwrap_or(IVec3::ZERO)
}

/// Moves every entity by `shift`, along with the blocks.
fn shift_entities(root: &mut Compound, shift: IVec3) {
    let Some(entities) = root
        .get_mut(STRUCTURE_ENTITIES_TAG)
        .and_then(Tag::as_list_mut)
    else {
        return;
    };
    for entity in entities.items_mut().filter_map(Tag::as_compound_mut) {
        for name in [ENTITY_POS_TAG, ENTITY_BLOCK_POS_TAG] {
            let Some(pos) = entity.get_mut(name).and_then(Tag::as_list_mut) else {
                continue;
            };
            for (coordinate, by) in pos.items_mut().zip(shift.to_array()) {
                match coordinate {
                    Tag::Int(value) => *value += by,
                    Tag::Double(value) => *value += f64::from(by),
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use fastnbt::nbt;
    use flate2::read::GzDecoder;

    use super::*;
    use crate::import::nbt::{Imported, from_bytes};

    fn example(name: &str) -> Vec<u8> {
        fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("example_nbt")
                .join(name),
        )
        .unwrap()
    }

    fn gunzip(bytes: &[u8]) -> Vec<u8> {
        let mut raw = Vec::new();
        GzDecoder::new(bytes).read_to_end(&mut raw).unwrap();
        raw
    }

    fn import(value: fastnbt::Value) -> Imported {
        from_bytes(&fastnbt::to_bytes(&value).unwrap()).unwrap()
    }

    /// The exported structure read back through fastnbt.
    fn export(world: &World, source: Option<&Document>) -> fastnbt::Value {
        fastnbt::from_bytes(&gunzip(&to_bytes(world, source).unwrap())).unwrap()
    }

    fn state(id: &str) -> BlockState {
        BlockState::default_of(id)
    }

    #[test]
    fn importing_then_exporting_gives_an_identical_file() {
        let file = example("not_much.nbt");
        let imported = from_bytes(&file).unwrap();
        let exported = to_bytes(&imported.world, Some(&imported.document)).unwrap();
        assert_eq!(exported, file);
    }

    /// The larger example holds air, block entities and properties. It was
    /// not gzipped by Minecraft (its gzip header carries a file name and a
    /// time), so the structure inside is compared.
    #[test]
    fn importing_then_exporting_every_block_gives_an_identical_structure() {
        let file = example("all_blocks.nbt");
        let imported = from_bytes(&file).unwrap();
        let exported = to_bytes(&imported.world, Some(&imported.document)).unwrap();
        assert!(gunzip(&exported) == gunzip(&file));
    }

    /// A stair stood on its side, which no blockstate of a stair says.
    fn stair_on_its_side() -> BlockState {
        let mut stair = state("mossy_stone_brick_stairs");
        for (name, value) in [
            ("facing", "west"),
            ("half", "bottom"),
            ("shape", "straight"),
        ] {
            stair.properties.insert(name.into(), value.into());
        }
        stair.with_turn(crate::models::StateRotation::quarter_turn(
            crate::models::Face::North,
        ))
    }

    #[test]
    fn a_state_minecraft_does_not_have_comes_back_as_it_was() {
        let stair = stair_on_its_side();
        let mut world = World::new();
        world.place(IVec3::ZERO, &state("stone"));
        world.place(IVec3::X, &stair);
        let file = to_bytes(&world, None).unwrap();

        // The palette holds a state without the editor's own property.
        let written = export(&world, None);
        let fastnbt::Value::Compound(root) = &written else {
            panic!("not a compound");
        };
        assert!(!format!("{:?}", root["palette"]).contains("editor_turn"));

        let imported = from_bytes(&file).unwrap();
        assert_eq!(imported.world.get(IVec3::X), Some(&stair));
        assert_eq!(imported.world.get(IVec3::ZERO), Some(&state("stone")));
        // Exported again unchanged, the file is the same.
        let again = to_bytes(&imported.world, Some(&imported.document)).unwrap();
        assert_eq!(again, file);

        // Once no block is in that state the editor's tag is gone too.
        let Imported {
            mut world,
            document,
        } = imported;
        world.remove(IVec3::X);
        let fastnbt::Value::Compound(root) = export(&world, Some(&document)) else {
            panic!("not a compound");
        };
        assert!(root.contains_key("nbt_editor_states"));
        let mut fresh = World::new();
        fresh.place(IVec3::ZERO, &state("stone"));
        let fastnbt::Value::Compound(root) = export(&fresh, None) else {
            panic!("not a compound");
        };
        assert!(!root.contains_key("nbt_editor_states"));
    }

    #[test]
    fn a_state_turned_after_import_comes_back_as_it_was() {
        let Imported {
            mut world,
            document,
        } = import(nbt!({
            "size": [1, 1, 1],
            "palette": [{ "Name": "minecraft:stone" }],
            "blocks": [{ "pos": [0, 0, 0], "state": 0 }],
        }));
        let stair = stair_on_its_side();
        world.place(IVec3::Y, &state("dirt"));
        world.remove(IVec3::Y);
        world.place(IVec3::Y, &stair);
        let file = to_bytes(&world, Some(&document)).unwrap();
        let imported = from_bytes(&file).unwrap();
        assert_eq!(imported.world.get(IVec3::Y), Some(&stair));
        assert_eq!(imported.world.blocks().count(), 2);
    }

    #[test]
    fn the_entry_of_a_state_minecraft_does_not_have_is_not_copied_from_the_file() {
        let Imported { world, document } = import(nbt!({
            "size": [2, 1, 1],
            "palette": [
                { "Name": "minecraft:stone" },
                { "Name": "minecraft:oak_wall_sign" },
            ],
            "blocks": [{ "pos": [0, 0, 0], "state": 0 }, { "pos": [1, 0, 0], "state": 1 }],
            "nbt_editor_states": [{
                "Name": "minecraft:oak_wall_sign",
                "Properties": { "editor_turn": "up_east" },
                "palette_index": 1,
            }],
        }));
        let east = |_: &BlockState| {
            let mut sign = state("oak_wall_sign");
            sign.properties.insert("facing".into(), "east".into());
            sign
        };
        let written = to_document_as(&world, Some(&document), &east).unwrap();
        let entries = palette_entries(&written.root).unwrap();
        assert_eq!(block_state(&entries[0]).unwrap(), state("stone"));
        assert_eq!(block_state(&entries[1]).unwrap(), east(&state("stone")));
        // The editor still gets its own state back.
        let again = from_bytes(&gzipped(&written).unwrap()).unwrap();
        assert_eq!(again.world.get(IVec3::X), world.get(IVec3::X));
        assert!(
            again
                .world
                .get(IVec3::X)
                .unwrap()
                .properties
                .contains_key("editor_turn")
        );
    }

    #[test]
    fn a_new_world_is_written_as_a_whole_structure() {
        let mut world = World::new();
        let mut log = state("oak_log");
        log.properties.insert("axis".into(), "x".into());
        world.place(IVec3::new(1, 0, 0), &state("stone"));
        world.place(IVec3::new(0, 0, 2), &log);
        world.place(IVec3::new(0, 1, 0), &state("stone"));
        assert_eq!(
            export(&world, None),
            nbt!({
                "size": [2, 2, 3],
                "blocks": [
                    { "state": 1, "pos": [0, 0, 2] },
                    { "state": 0, "pos": [1, 0, 0] },
                    { "state": 0, "pos": [0, 1, 0] },
                ],
                "palette": [
                    { "Name": "minecraft:stone" },
                    { "Name": "minecraft:oak_log", "Properties": { "axis": "x" } },
                ],
                "entities": [],
                "DataVersion": EXPORT_DATA_VERSION,
            })
        );
    }

    #[test]
    fn edits_change_only_the_blocks_they_touch() {
        let Imported {
            mut world,
            document,
        } = import(nbt!({
            "size": [3, 1, 1],
            "palette": [
                { "Name": "minecraft:chest" },
                { "Name": "minecraft:air" },
                { "Name": "minecraft:stone" },
            ],
            "blocks": [
                { "pos": [0, 0, 0], "state": 0, "nbt": { "id": "minecraft:chest" } },
                { "pos": [1, 0, 0], "state": 1 },
                { "pos": [2, 0, 0], "state": 2 },
            ],
            "Mod_DataVersion": 2,
        }));
        // A chest turned keeps its contents; a block placed in an air cell
        // replaces the air; a removed block is gone; an unused state added
        // by the editor is not written.
        let mut turned = state("chest");
        turned.properties.insert("facing".into(), "east".into());
        world.remove(IVec3::ZERO);
        world.place(IVec3::ZERO, &state("dirt"));
        world.remove(IVec3::ZERO);
        world.place(IVec3::ZERO, &turned);
        world.place(IVec3::X, &state("stone"));
        world.remove(IVec3::new(2, 0, 0));
        assert_eq!(
            export(&world, Some(&document)),
            nbt!({
                "size": [3, 1, 1],
                "palette": [
                    { "Name": "minecraft:chest" },
                    { "Name": "minecraft:air" },
                    { "Name": "minecraft:stone" },
                    { "Name": "minecraft:chest", "Properties": { "facing": "east" } },
                ],
                "blocks": [
                    { "pos": [0, 0, 0], "state": 3, "nbt": { "id": "minecraft:chest" } },
                    { "pos": [1, 0, 0], "state": 2 },
                ],
                "Mod_DataVersion": 2,
            })
        );
    }

    #[test]
    fn a_replaced_block_loses_its_block_entity() {
        let Imported {
            mut world,
            document,
        } = import(nbt!({
            "palette": [{ "Name": "minecraft:chest" }],
            "blocks": [{ "pos": [0, 0, 0], "state": 0, "nbt": { "id": "minecraft:chest" } }],
        }));
        world.remove(IVec3::ZERO);
        world.place(IVec3::ZERO, &state("stone"));
        assert_eq!(
            export(&world, Some(&document)),
            nbt!({
                "palette": [{ "Name": "minecraft:chest" }, { "Name": "minecraft:stone" }],
                "blocks": [{ "pos": [0, 0, 0], "state": 1 }],
                "size": [1, 1, 1],
            })
        );
    }

    #[test]
    fn blocks_below_zero_move_the_structure_up() {
        let Imported {
            mut world,
            document,
        } = import(nbt!({
            "size": [1, 1, 1],
            "palette": [{ "Name": "minecraft:stone" }],
            "blocks": [{ "pos": [0, 0, 0], "state": 0 }],
            "entities": [{ "pos": [0.5, 0.0, 0.5], "blockPos": [0, 0, 0], "nbt": {} }],
        }));
        world.place(IVec3::new(0, -2, 0), &state("stone"));
        assert_eq!(
            export(&world, Some(&document)),
            nbt!({
                "size": [1, 3, 1],
                "palette": [{ "Name": "minecraft:stone" }],
                "blocks": [
                    { "pos": [0, 2, 0], "state": 0 },
                    { "state": 0, "pos": [0, 0, 0] },
                ],
                "entities": [{ "pos": [0.5, 2.0, 0.5], "blockPos": [0, 2, 0], "nbt": {} }],
                "nbt_editor_offset": [0, 2, 0],
            })
        );
    }

    #[test]
    fn blocks_below_zero_come_back_where_they_were() {
        let mut world = World::new();
        world.place(IVec3::new(-3, -1, -2), &state("stone"));
        world.place(IVec3::new(1, 0, 4), &state("dirt"));
        let file = to_bytes(&world, None).unwrap();
        let fastnbt::Value::Compound(root) = export(&world, None) else {
            panic!("not a compound");
        };
        assert_eq!(root["size"], nbt!([5, 2, 7]));
        assert_eq!(root["nbt_editor_offset"], nbt!([3, 1, 2]));

        let Imported {
            mut world,
            document,
        } = from_bytes(&file).unwrap();
        assert_eq!(world.get(IVec3::new(-3, -1, -2)), Some(&state("stone")));
        assert_eq!(world.get(IVec3::new(1, 0, 4)), Some(&state("dirt")));
        // Exported again unchanged, the file is the same.
        assert_eq!(to_bytes(&world, Some(&document)).unwrap(), file);

        // A block placed lower still moves the structure further, and the
        // file's own blocks with it.
        world.place(IVec3::new(-3, -4, -2), &state("stone"));
        let again = from_bytes(&to_bytes(&world, Some(&document)).unwrap()).unwrap();
        assert_eq!(again.world.blocks().count(), 3);
        for cell in [IVec3::new(-3, -1, -2), IVec3::new(-3, -4, -2)] {
            assert_eq!(again.world.get(cell), Some(&state("stone")));
        }
        assert_eq!(again.world.get(IVec3::new(1, 0, 4)), Some(&state("dirt")));

        // With the blocks below zero gone the structure stays where the file
        // has it, so the cells the file covers are still covered.
        world.remove(IVec3::new(-3, -4, -2));
        world.remove(IVec3::new(-3, -1, -2));
        let fastnbt::Value::Compound(root) = export(&world, Some(&document)) else {
            panic!("not a compound");
        };
        assert_eq!(root["size"], nbt!([5, 2, 7]));
        assert_eq!(root["nbt_editor_offset"], nbt!([3, 1, 2]));
        assert_eq!(root["blocks"], nbt!([{ "state": 1, "pos": [4, 1, 6] }]));
    }

    #[test]
    fn entities_move_with_a_structure_that_is_moved_further() {
        let Imported {
            mut world,
            document,
        } = import(nbt!({
            "size": [1, 2, 1],
            "palette": [{ "Name": "minecraft:stone" }],
            "blocks": [{ "pos": [0, 0, 0], "state": 0 }, { "pos": [0, 1, 0], "state": 0 }],
            "entities": [{ "pos": [0.5, 1.0, 0.5], "blockPos": [0, 1, 0], "nbt": {} }],
            "nbt_editor_offset": [0, 1, 0],
        }));
        assert_eq!(world.bounds(), Some((IVec3::new(0, -1, 0), IVec3::ZERO)));
        world.place(IVec3::new(0, -3, 0), &state("stone"));
        assert_eq!(
            export(&world, Some(&document)),
            nbt!({
                "size": [1, 4, 1],
                "palette": [{ "Name": "minecraft:stone" }],
                "blocks": [
                    { "pos": [0, 2, 0], "state": 0 },
                    { "pos": [0, 3, 0], "state": 0 },
                    { "state": 0, "pos": [0, 0, 0] },
                ],
                "entities": [{ "pos": [0.5, 3.0, 0.5], "blockPos": [0, 3, 0], "nbt": {} }],
                "nbt_editor_offset": [0, 3, 0],
            })
        );
    }

    #[test]
    fn new_states_are_added_to_every_one_of_several_palettes() {
        let Imported {
            mut world,
            document,
        } = import(nbt!({
            "palettes": [
                [{ "Name": "minecraft:stone" }],
                [{ "Name": "minecraft:granite" }],
            ],
            "blocks": [{ "pos": [0, 0, 0], "state": 0 }],
        }));
        world.place(IVec3::X, &state("glass"));
        assert_eq!(
            export(&world, Some(&document)),
            nbt!({
                "palettes": [
                    [{ "Name": "minecraft:stone" }, { "Name": "minecraft:glass" }],
                    [{ "Name": "minecraft:granite" }, { "Name": "minecraft:glass" }],
                ],
                "blocks": [
                    { "pos": [0, 0, 0], "state": 0 },
                    { "state": 1, "pos": [1, 0, 0] },
                ],
                "size": [2, 1, 1],
            })
        );
    }
}
