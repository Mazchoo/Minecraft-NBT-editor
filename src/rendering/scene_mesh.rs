use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use glam::IVec3;

use crate::block_models::ModelLibrary;
use crate::config::Config;
use crate::models::{Block, Face};
use crate::textures::TextureLibrary;
use crate::world::{Changes, World};

use super::block_mesh::BlockMesh;
use super::blocks::{TexturePages, pack_pages};

/// One step that brings the meshes on the GPU up to date with the world.
pub struct MeshUpdate {
    /// Drop every chunk already on the GPU before applying `chunks`.
    pub reset: bool,
    /// The new mesh of each chunk that changed, by chunk coordinate. An empty
    /// mesh removes the chunk.
    pub chunks: Vec<(IVec3, BlockMesh)>,
    /// Every texture tile, when one was used for the first time.
    pub textures: Option<TexturePages>,
}

/// Updates waiting to be uploaded, in the order they were made. Shared with
/// the paint callback, so an update survives a frame that is never drawn.
#[derive(Clone, Default)]
pub struct MeshUpdates(Arc<Mutex<Vec<MeshUpdate>>>);

impl MeshUpdates {
    fn push(&self, update: MeshUpdate) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(update);
    }

    pub(super) fn take(&self) -> Vec<MeshUpdate> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Keeps the block meshes in step with a [`World`].
///
/// Cells are grouped into cubic chunks of `Config::MESH_CHUNK_SIZE`, each
/// with a mesh of its own. A changed cell rebuilds its chunk, plus the chunk
/// of each cell sharing a side with it; everything else stays as it is on
/// the GPU.
pub struct SceneMesh {
    /// Per palette index seen so far, the drawable block and the sides of its
    /// cell it hides.
    blocks: Vec<Option<(Block, Occlusion)>>,
    /// Texture tile of every texture key a resolved block draws. Tile 0 is
    /// the missing texture, under the empty key.
    tiles: BTreeMap<String, u32>,
    /// Whether `tiles` gained a key since the texture pages were last packed.
    tiles_changed: bool,
    updates: MeshUpdates,
}

/// The sides of its cell a block hides, as [`Face::bit`]s.
#[derive(Clone, Copy)]
struct Occlusion {
    /// Hidden from every neighbour.
    any: u8,
    /// Hidden from a neighbour of the same block.
    same_block: u8,
}

impl SceneMesh {
    pub fn new() -> Self {
        Self {
            blocks: Vec::new(),
            tiles: BTreeMap::from([(String::new(), 0)]),
            tiles_changed: false,
            updates: MeshUpdates::default(),
        }
    }

    /// The queue [`Self::update`] adds to.
    pub fn updates(&self) -> MeshUpdates {
        self.updates.clone()
    }

    /// Takes the changes made to `world` since the last call and queues the
    /// meshes they alter.
    pub fn update(&mut self, world: &mut World, models: &ModelLibrary, textures: &TextureLibrary) {
        let (reset, chunks) = match world.take_changes() {
            Changes::Cells(cells) if cells.is_empty() => return,
            Changes::Cells(cells) => {
                let mut stale = HashSet::new();
                for cell in cells {
                    if let Some(index) = world.state_index(cell) {
                        self.resolve(index, world, models, textures);
                    }
                    mark_around(&mut stale, cell);
                }
                let chunks = stale
                    .into_iter()
                    .map(|chunk| (chunk, self.mesh(world, chunk_cells(world, chunk))))
                    .collect();
                (false, chunks)
            }
            Changes::All => (true, self.rebuild(world, models, textures)),
        };
        let textures = std::mem::take(&mut self.tiles_changed).then(|| self.pack(textures));
        self.updates.push(MeshUpdate {
            reset,
            chunks,
            textures,
        });
    }

    /// Starts over from the whole of `world`. Returns the mesh of every chunk
    /// that draws anything.
    fn rebuild(
        &mut self,
        world: &World,
        models: &ModelLibrary,
        textures: &TextureLibrary,
    ) -> Vec<(IVec3, BlockMesh)> {
        self.blocks.clear();
        self.tiles = BTreeMap::from([(String::new(), 0)]);
        self.tiles_changed = true;

        let mut chunks: HashMap<IVec3, Vec<(IVec3, u32)>> = HashMap::new();
        for (cell, index) in world.blocks() {
            self.resolve(index, world, models, textures);
            chunks
                .entry(chunk_of(cell))
                .or_default()
                .push((cell, index));
        }

        chunks
            .into_iter()
            .map(|(chunk, cells)| (chunk, self.mesh(world, cells)))
            .filter(|(_, mesh)| !mesh.indices.is_empty())
            .collect()
    }

    /// Resolves palette entry `index` into a drawable block the first time it
    /// is asked for.
    fn resolve(
        &mut self,
        index: u32,
        world: &World,
        models: &ModelLibrary,
        textures: &TextureLibrary,
    ) {
        let slot = index as usize;
        if self.blocks.len() <= slot {
            self.blocks.resize_with(slot + 1, || None);
        }
        if self.blocks[slot].is_some() {
            return;
        }
        let state = &world.palette()[slot];
        let block = Block::from_resolved(
            state.name.as_str(),
            &models.resolve(&state.name, &state.properties),
        );
        for key in block.texture_keys() {
            let next_tile = self.tiles.len() as u32;
            if let std::collections::btree_map::Entry::Vacant(entry) = self.tiles.entry(key) {
                entry.insert(next_tile);
                self.tiles_changed = true;
            }
        }
        let occlusion = Occlusion {
            any: block.occlusion_mask(|key| textures.has_alpha(key)),
            same_block: block.same_block_occlusion_mask(),
        };
        self.blocks[slot] = Some((block, occlusion));
    }

    /// Mesh of `cells`, each with its palette index. Faces covered by the
    /// neighbouring cell are left out.
    fn mesh(&self, world: &World, cells: impl IntoIterator<Item = (IVec3, u32)>) -> BlockMesh {
        let mut mesh = BlockMesh::default();
        for (cell, index) in cells {
            let Some((block, _)) = self.blocks.get(index as usize).and_then(Option::as_ref) else {
                continue;
            };
            mesh.place(
                block,
                cell,
                |key| self.tiles.get(key).copied().unwrap_or(0),
                self.hidden_sides(world, cell, block),
            );
        }
        mesh
    }

    /// The sides of `cell`, as [`Face::bit`]s, that the neighbour there hides
    /// from `block`.
    fn hidden_sides(&self, world: &World, cell: IVec3, block: &Block) -> u8 {
        Face::ALL
            .into_iter()
            .filter(|face| {
                world
                    .state_index(cell + face.offset())
                    .and_then(|index| self.blocks.get(index as usize)?.as_ref())
                    .is_some_and(|(neighbour, occlusion)| {
                        let hides = if neighbour.name() == block.name() {
                            occlusion.any | occlusion.same_block
                        } else {
                            occlusion.any
                        };
                        hides & face.opposite().bit() != 0
                    })
            })
            .fold(0, |hidden, face| hidden | face.bit())
    }

    /// Pixels of every tile in `tiles`, packed into pages.
    fn pack(&self, textures: &TextureLibrary) -> TexturePages {
        let mut images = vec![textures.missing_image(); self.tiles.len()];
        for (key, tile) in &self.tiles {
            if *tile != 0 {
                images[*tile as usize] = textures.get(key);
            }
        }
        pack_pages(&images)
    }
}

/// Coordinate of the chunk holding `cell`.
fn chunk_of(cell: IVec3) -> IVec3 {
    cell.div_euclid(IVec3::splat(Config::MESH_CHUNK_SIZE))
}

/// Adds the chunk of `cell` and of each cell sharing a side with it: the
/// cells whose faces depend on what `cell` hides.
fn mark_around(stale: &mut HashSet<IVec3>, cell: IVec3) {
    stale.insert(chunk_of(cell));
    for face in Face::ALL {
        stale.insert(chunk_of(cell + face.offset()));
    }
}

/// Every occupied cell of `chunk` with its palette index.
fn chunk_cells(world: &World, chunk: IVec3) -> impl Iterator<Item = (IVec3, u32)> + '_ {
    let size = Config::MESH_CHUNK_SIZE;
    let min = chunk * size;
    (0..size.pow(3)).filter_map(move |i| {
        let cell = min + IVec3::new(i % size, i / size % size, i / (size * size));
        world.state_index(cell).map(|index| (cell, index))
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::world::BlockState;

    /// Libraries in which `stone` is an opaque full cube.
    fn libraries() -> (ModelLibrary, TextureLibrary) {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "minecraft-nbt-editor-scene-mesh-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("cube.json"),
            r##"{
                "elements": [{
                    "from": [0, 0, 0],
                    "to": [16, 16, 16],
                    "faces": {
                        "down":  { "texture": "#down", "cullface": "down" },
                        "up":    { "texture": "#up", "cullface": "up" },
                        "north": { "texture": "#north", "cullface": "north" },
                        "south": { "texture": "#south", "cullface": "south" },
                        "west":  { "texture": "#west", "cullface": "west" },
                        "east":  { "texture": "#east", "cullface": "east" }
                    }
                }]
            }"##,
        )
        .unwrap();
        fs::write(
            dir.join(crate::constants::MODELS_MANIFEST_FILE),
            r##"{
                "minecraft:block/cube": {
                    "file_name": "cube.json",
                    "parent": null,
                    "textures": {},
                    "elements_from": "minecraft:block/cube"
                },
                "minecraft:block/cube_all": {
                    "file_name": "cube_all.json",
                    "parent": "minecraft:block/cube",
                    "textures": {
                        "down": "#all", "east": "#all", "north": "#all", "particle": "#all",
                        "south": "#all", "up": "#all", "west": "#all"
                    },
                    "elements_from": "minecraft:block/cube"
                },
                "minecraft:block/stone": {
                    "file_name": "stone.json",
                    "parent": "minecraft:block/cube_all",
                    "textures": { "all": "minecraft:block/stone" },
                    "elements_from": "minecraft:block/cube"
                },
                "minecraft:block/glass": {
                    "file_name": "glass.json",
                    "parent": "minecraft:block/cube_all",
                    "textures": { "all": "minecraft:block/glass" },
                    "elements_from": "minecraft:block/cube"
                },
                "minecraft:block/oak_leaves": {
                    "file_name": "oak_leaves.json",
                    "parent": "minecraft:block/cube_all",
                    "textures": { "all": "minecraft:block/oak_leaves" },
                    "elements_from": "minecraft:block/cube"
                }
            }"##,
        )
        .unwrap();
        fs::write(
            dir.join(crate::constants::TEXTURES_MANIFEST_FILE),
            r#"{
                "minecraft:block/stone": { "file_name": "stone.png", "format": "png", "has_alpha": false },
                "minecraft:block/glass": { "file_name": "glass.png", "format": "png", "has_alpha": true },
                "minecraft:block/oak_leaves": { "file_name": "oak_leaves.png", "format": "png", "has_alpha": true }
            }"#,
        )
        .unwrap();
        let libraries = (
            ModelLibrary::from_cache_dir(&dir),
            TextureLibrary::from_paths(&dir, Config::missing_texture_path()),
        );
        // Resolving reads the model files; once cached the directory can go.
        for name in ["stone", "glass", "oak_leaves"] {
            let state = BlockState::default_of(name);
            libraries.0.resolve(&state.name, &state.properties);
        }
        fs::remove_dir_all(dir).ok();
        libraries
    }

    fn stone() -> BlockState {
        BlockState::default_of("stone")
    }

    /// Applies every queued update the way the GPU side does, leaving the
    /// mesh each chunk currently draws.
    fn drawn(scene: &SceneMesh, chunks: &mut HashMap<IVec3, BlockMesh>) -> Vec<IVec3> {
        let mut touched = Vec::new();
        for update in scene.updates().take() {
            if update.reset {
                chunks.clear();
            }
            for (chunk, mesh) in update.chunks {
                touched.push(chunk);
                if mesh.indices.is_empty() {
                    chunks.remove(&chunk);
                } else {
                    chunks.insert(chunk, mesh);
                }
            }
        }
        touched
    }

    fn quads(chunks: &HashMap<IVec3, BlockMesh>) -> usize {
        chunks.values().map(|mesh| mesh.vertices.len() / 4).sum()
    }

    /// Quad count of a scene built from scratch for `world`'s blocks.
    fn fresh_quads(world: &World, models: &ModelLibrary, textures: &TextureLibrary) -> usize {
        let mut copy =
            World::from_structure(world.palette().to_vec(), world.blocks().collect::<Vec<_>>());
        let mut scene = SceneMesh::new();
        scene.update(&mut copy, models, textures);
        let mut chunks = HashMap::new();
        drawn(&scene, &mut chunks);
        quads(&chunks)
    }

    #[test]
    fn nothing_is_queued_when_nothing_changed() {
        let (models, textures) = libraries();
        let mut world = World::new();
        let mut scene = SceneMesh::new();
        scene.update(&mut world, &models, &textures);
        assert!(scene.updates().take().is_empty());
    }

    #[test]
    fn placing_a_block_rebuilds_only_its_chunk() {
        let (models, textures) = libraries();
        let size = Config::MESH_CHUNK_SIZE;
        let far = IVec3::splat(size * 5 + 3);
        let mut world = World::from_structure(vec![stone()], [(far, 0)]);
        let mut scene = SceneMesh::new();
        let mut chunks = HashMap::new();
        scene.update(&mut world, &models, &textures);
        assert_eq!(drawn(&scene, &mut chunks), [IVec3::splat(5)]);

        world.place(IVec3::splat(3), &stone());
        scene.update(&mut world, &models, &textures);
        assert_eq!(drawn(&scene, &mut chunks), [IVec3::ZERO]);
        assert_eq!(quads(&chunks), 12);
    }

    #[test]
    fn a_block_on_a_chunk_edge_rebuilds_the_chunk_it_touches() {
        let (models, textures) = libraries();
        let mut world = World::new();
        let mut scene = SceneMesh::new();
        let mut chunks = HashMap::new();
        world.place(IVec3::new(-1, 3, 3), &stone());
        scene.update(&mut world, &models, &textures);
        drawn(&scene, &mut chunks);
        assert_eq!(quads(&chunks), 6);

        // The new block hides the face its neighbour in the next chunk shows.
        world.place(IVec3::new(0, 3, 3), &stone());
        scene.update(&mut world, &models, &textures);
        let mut touched = drawn(&scene, &mut chunks);
        touched.sort_by_key(|chunk| chunk.x);
        assert_eq!(touched, [IVec3::new(-1, 0, 0), IVec3::ZERO]);
        assert_eq!(quads(&chunks), 10);
    }

    #[test]
    fn transparent_blocks_hide_faces_only_of_their_own_kind() {
        let (models, textures) = libraries();
        let glass = BlockState::default_of("glass");
        let leaves = BlockState::default_of("oak_leaves");
        let column = |blocks: [&BlockState; 2], step: IVec3| {
            let mut world = World::new();
            world.place(IVec3::ZERO, blocks[0]);
            world.place(step, blocks[1]);
            fresh_quads(&world, &models, &textures)
        };
        for step in [IVec3::X, IVec3::Y, IVec3::Z] {
            // A transparent block hides the face it shares with its own kind.
            // Stone hides glass's face and keeps its own.
            assert_eq!(column([&glass, &glass], step), 10, "{step}");
            assert_eq!(column([&glass, &stone()], step), 11, "{step}");
            assert_eq!(column([&leaves, &leaves], step), 10, "{step}");
            assert_eq!(column([&glass, &leaves], step), 12, "{step}");
        }
    }

    #[test]
    fn a_block_drawn_with_the_missing_texture_hides_what_that_texture_hides() {
        let (models, _) = libraries();
        let unknown = BlockState::default_of("no_such_block");
        let mut world = World::new();
        world.place(IVec3::ZERO, &stone());
        world.place(IVec3::Y, &unknown);
        let dir = std::env::temp_dir().join(format!(
            "minecraft-nbt-editor-missing-alpha-{}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        for (alpha, quads) in [(u8::MAX, 10), (0, 11)] {
            let path = dir.join(format!("missing-{alpha}.png"));
            image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 255, alpha]))
                .save(&path)
                .unwrap();
            fs::write(
                dir.join(crate::constants::TEXTURES_MANIFEST_FILE),
                r#"{ "minecraft:block/stone": { "file_name": "stone.png", "format": "png", "has_alpha": false } }"#,
            )
            .unwrap();
            let textures = TextureLibrary::from_paths(&dir, &path);
            assert_eq!(fresh_quads(&world, &models, &textures), quads, "{alpha}");
        }
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn removing_the_last_block_of_a_chunk_removes_its_mesh() {
        let (models, textures) = libraries();
        let mut world = World::new();
        let mut scene = SceneMesh::new();
        let mut chunks = HashMap::new();
        world.place(IVec3::splat(3), &stone());
        scene.update(&mut world, &models, &textures);
        drawn(&scene, &mut chunks);
        world.remove(IVec3::splat(3));
        scene.update(&mut world, &models, &textures);
        drawn(&scene, &mut chunks);
        assert!(chunks.is_empty());
    }

    #[test]
    fn textures_are_sent_only_when_a_new_one_is_used() {
        let (models, textures) = libraries();
        let mut world = World::new();
        let mut scene = SceneMesh::new();
        world.place(IVec3::ZERO, &stone());
        scene.update(&mut world, &models, &textures);
        world.place(IVec3::X, &stone());
        scene.update(&mut world, &models, &textures);
        let sent: Vec<bool> = scene
            .updates()
            .take()
            .iter()
            .map(|update| update.textures.is_some())
            .collect();
        assert_eq!(sent, [true, false]);
    }

    #[test]
    fn edits_leave_the_same_faces_as_building_from_scratch() {
        let (models, textures) = libraries();
        let mut world = World::new();
        let mut scene = SceneMesh::new();
        let mut chunks = HashMap::new();
        // A hollow box straddling eight chunks, built block by block, then
        // opened and closed again.
        let lid = IVec3::new(0, 2, 0);
        let mut shell = Vec::new();
        for x in -2..3 {
            for y in -2..3 {
                for z in -2..3 {
                    let cell = IVec3::new(x, y, z);
                    if cell.abs().max_element() == 2 {
                        shell.push(cell);
                    }
                }
            }
        }
        for cell in shell {
            world.place(cell, &stone());
            scene.update(&mut world, &models, &textures);
            drawn(&scene, &mut chunks);
            assert_eq!(quads(&chunks), fresh_quads(&world, &models, &textures));
        }
        // The 5x5 outer and 3x3 inner faces of the six sides are left.
        assert_eq!(quads(&chunks), 6 * (25 + 9));
        world.remove(lid);
        scene.update(&mut world, &models, &textures);
        drawn(&scene, &mut chunks);
        assert_eq!(quads(&chunks), fresh_quads(&world, &models, &textures));
        // The lid's two faces go; the four sides of its hole appear.
        assert_eq!(quads(&chunks), 6 * (25 + 9) + 2);
        world.place(lid, &stone());
        scene.update(&mut world, &models, &textures);
        drawn(&scene, &mut chunks);
        assert_eq!(quads(&chunks), 6 * (25 + 9));
    }
}
