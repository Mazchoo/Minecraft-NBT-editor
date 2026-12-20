//! The surface of a [`World`] that the model exports write.
//!
//! Only the surface that can be seen from outside the structure is kept. A
//! cavity, a space no path from outside leads into, is left out along with
//! every face and block inside it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use glam::{IVec3, Vec3};
use image::RgbaImage;

use crate::block_models::ModelLibrary;
use crate::constants::{MODEL_MISSING_MATERIAL_NAME, MODEL_SIDE_TOLERANCE, MODEL_UNITS_PER_BLOCK};
use crate::models::{Block, Face};
use crate::rendering::{BlockMesh, BlockVertex};
use crate::resource_id::short_name;
use crate::textures::TextureLibrary;
use crate::world::World;

/// The surface of `world` that can be seen from outside it.
pub fn build(world: &World, models: &ModelLibrary, textures: &TextureLibrary) -> SurfaceModel {
    let mut model = SurfaceModel::default();
    let shapes: Vec<Shape> = world
        .palette()
        .iter()
        .map(|state| {
            let block = Block::from_resolved(
                state.name.as_str(),
                &models.resolve(&state.name, &state.properties),
            );
            Shape {
                hides: block.occlusion_mask(|key| textures.has_alpha(key)),
                hides_same: block.same_block_occlusion_mask(),
                block,
            }
        })
        .collect();
    let Some(outside) = Outside::flood(world, &shapes) else {
        return model;
    };

    // Tile 0 is the missing texture, under the empty key.
    let mut tile_keys = vec![String::new()];
    let mut tiles = HashMap::from([(String::new(), 0u32)]);
    for shape in &shapes {
        for key in shape.block.texture_keys() {
            if !tiles.contains_key(&key) {
                tiles.insert(key.clone(), tile_keys.len() as u32);
                tile_keys.push(key);
            }
        }
    }

    let mut cells: Vec<(IVec3, u32)> = world.blocks().collect();
    cells.sort_by_key(|(cell, _)| (cell.y, cell.x, cell.z));
    let mut mesh = BlockMesh::unshaded();
    for (cell, index) in cells {
        let shape = &shapes[index as usize];
        // A side is hidden when the neighbour there covers it, or when it
        // faces a cavity.
        let hidden = Face::ALL
            .into_iter()
            .filter(|face| {
                let next = cell + face.offset();
                let covered = world.state_index(next).is_some_and(|neighbour| {
                    let neighbour = &shapes[neighbour as usize];
                    let hides = if neighbour.block.name() == shape.block.name() {
                        neighbour.hides | neighbour.hides_same
                    } else {
                        neighbour.hides
                    };
                    hides & face.opposite().bit() != 0
                });
                covered || !outside.contains(next)
            })
            .fold(0, |hidden, face| hidden | face.bit());
        let open: Vec<Face> = Face::ALL
            .into_iter()
            .filter(|face| hidden & face.bit() == 0)
            .collect();
        // A cell outside cannot get into is closed off on each side that
        // faces outside. Only what lies on those sides can be seen; the rest
        // of the block is in a cavity.
        let enclosed = !outside.contains(cell);
        if enclosed && open.is_empty() {
            continue;
        }
        mesh.vertices.clear();
        mesh.indices.clear();
        mesh.place(
            &shape.block,
            cell,
            |key| tiles.get(key).copied().unwrap_or(0),
            hidden,
        );
        for quad in mesh.vertices.chunks_exact(4) {
            if enclosed && !open.iter().any(|&face| lies_on_side(quad, cell, face)) {
                continue;
            }
            model.push(quad, &tile_keys[quad[0].tile as usize]);
        }
    }
    model
}

/// A palette entry as the export sees it.
struct Shape {
    block: Block,
    /// Sides of its cell the block closes off, as [`Face::bit`]s.
    hides: u8,
    /// Sides on which it also hides the face of a neighbour of the same block.
    hides_same: u8,
}

/// The cells a path from outside the structure leads into.
///
/// A path steps from a cell to the one sharing a side with it, unless the
/// block in either cell closes that side off.
struct Outside {
    /// Smallest cell of the region searched: the structure and one cell
    /// around it. Every cell beyond the region is outside.
    min: IVec3,
    size: IVec3,
    cells: Vec<bool>,
}

impl Outside {
    /// `None` when the world is empty.
    fn flood(world: &World, shapes: &[Shape]) -> Option<Self> {
        let (min, max) = world.bounds()?;
        let min = min - IVec3::ONE;
        let size = max + IVec3::ONE - min + IVec3::ONE;
        let count = size.x as usize * size.y as usize * size.z as usize;
        let mut outside = Self {
            min,
            size,
            cells: vec![false; count],
        };
        let hides = |cell: IVec3| {
            world
                .state_index(cell)
                .map_or(0, |index| shapes[index as usize].hides)
        };
        // The corner of the margin is never occupied.
        outside.cells[0] = true;
        let mut queue = VecDeque::from([min]);
        while let Some(cell) = queue.pop_front() {
            let from = hides(cell);
            for face in Face::ALL {
                let next = cell + face.offset();
                let Some(index) = outside.index(next) else {
                    continue;
                };
                if outside.cells[index]
                    || from & face.bit() != 0
                    || hides(next) & face.opposite().bit() != 0
                {
                    continue;
                }
                outside.cells[index] = true;
                queue.push_back(next);
            }
        }
        Some(outside)
    }

    /// Index of `cell` in `cells`, or `None` for a cell beyond the region.
    fn index(&self, cell: IVec3) -> Option<usize> {
        let at = cell - self.min;
        (at.cmpge(IVec3::ZERO).all() && at.cmplt(self.size).all()).then(|| {
            let (x, y, z) = (at.x as usize, at.y as usize, at.z as usize);
            (y * self.size.z as usize + z) * self.size.x as usize + x
        })
    }

    fn contains(&self, cell: IVec3) -> bool {
        self.index(cell).is_none_or(|index| self.cells[index])
    }
}

/// Whether every corner of `quad` lies on the `face` side of `cell`.
fn lies_on_side(quad: &[BlockVertex], cell: IVec3, face: Face) -> bool {
    let normal = face.offset();
    let side = (cell + normal.max(IVec3::ZERO)).dot(normal) as f32;
    quad.iter().all(|vertex| {
        (Vec3::from_array(vertex.position).dot(normal.as_vec3()) - side).abs()
            < MODEL_SIDE_TOLERANCE
    })
}

/// Quads grouped by material. Positions and texture coordinates are in steps
/// of `1 / MODEL_UNITS_PER_BLOCK`, each distinct one held once. Texture
/// coordinates have `v = 0` at the top of the texture.
#[derive(Default)]
pub struct SurfaceModel {
    pub(super) positions: Vec<[i32; 3]>,
    pub(super) uvs: Vec<[i32; 2]>,
    pub(super) materials: Vec<Material>,
    position_indices: HashMap<[i32; 3], u32>,
    uv_indices: HashMap<[i32; 2], u32>,
    material_indices: HashMap<(String, [u8; 3]), usize>,
}

/// A texture multiplied by a tint, and the quads drawn with it.
pub(super) struct Material {
    /// Texture key. Empty for the missing texture.
    texture: String,
    tint: [u8; 3],
    /// Per corner, the index of its position and of its texture coordinate.
    /// Corners go counter-clockwise seen from the front of the quad.
    pub(super) faces: Vec<[[u32; 2]; 4]>,
}

impl SurfaceModel {
    pub fn face_count(&self) -> usize {
        self.materials
            .iter()
            .map(|material| material.faces.len())
            .sum()
    }

    /// Adds the four corners of a quad drawn with `texture`.
    fn push(&mut self, quad: &[BlockVertex], texture: &str) {
        let [r, g, b, _] = quad[0].color;
        let key = (texture.to_owned(), [r, g, b]);
        let material = match self.material_indices.get(&key) {
            Some(&index) => index,
            None => {
                self.materials.push(Material {
                    texture: key.0.clone(),
                    tint: key.1,
                    faces: Vec::new(),
                });
                self.material_indices.insert(key, self.materials.len() - 1);
                self.materials.len() - 1
            }
        };
        let corners = std::array::from_fn(|i| {
            let vertex = &quad[i];
            let position = vertex.position.map(steps);
            let uv = vertex.uv.map(steps);
            [
                index_of(&mut self.position_indices, &mut self.positions, position),
                index_of(&mut self.uv_indices, &mut self.uvs, uv),
            ]
        });
        self.materials[material].faces.push(corners);
    }

    /// A distinct name for each material: the file stem of its texture,
    /// after the texture's namespace when that is not `minecraft`, followed
    /// by the tint when it has one.
    pub(super) fn material_names(&self) -> Vec<String> {
        let mut taken = HashSet::new();
        self.materials
            .iter()
            .map(|material| {
                let mut name: String = short_name(&material.texture)
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '-' {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect();
                if name.is_empty() {
                    name = MODEL_MISSING_MATERIAL_NAME.to_owned();
                }
                if material.tint != [u8::MAX; 3] {
                    let [r, g, b] = material.tint;
                    name = format!("{name}_{r:02x}{g:02x}{b:02x}");
                }
                let mut unique = name.clone();
                let mut copy = 1;
                while !taken.insert(unique.clone()) {
                    copy += 1;
                    unique = format!("{name}_{copy}");
                }
                unique
            })
            .collect()
    }
}

impl Material {
    /// The material's texture with the tint multiplied in. An animated
    /// texture gives its first frame.
    pub(super) fn image(&self, textures: &TextureLibrary) -> RgbaImage {
        let source = if self.texture.is_empty() {
            textures.missing_image()
        } else {
            textures.get(&self.texture)
        };
        let width = source.width();
        let height = source.height().min(width);
        let mut image = image::imageops::crop_imm(&*source, 0, 0, width, height).to_image();
        if self.tint != [u8::MAX; 3] {
            for pixel in image.pixels_mut() {
                for (channel, tint) in pixel.0.iter_mut().zip(self.tint) {
                    *channel = (u16::from(*channel) * u16::from(tint) / u16::from(u8::MAX)) as u8;
                }
            }
        }
        image
    }
}

/// The name of the file at `path` without its extension, which names the
/// exported model.
pub(super) fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `value`, in blocks, rounded to steps.
fn steps(value: f32) -> i32 {
    (f64::from(value) * MODEL_UNITS_PER_BLOCK).round() as i32
}

/// `steps` in blocks.
pub(super) fn blocks(steps: i32) -> f64 {
    f64::from(steps) / MODEL_UNITS_PER_BLOCK
}

/// Index of `value` in `values`, adding it when it is not there yet.
pub(super) fn index_of<T: Copy + Eq + std::hash::Hash>(
    indices: &mut HashMap<T, u32>,
    values: &mut Vec<T>,
    value: T,
) -> u32 {
    *indices.entry(value).or_insert_with(|| {
        values.push(value);
        (values.len() - 1) as u32
    })
}

/// Worlds and libraries the export tests build on.
#[cfg(test)]
pub(super) mod fixtures {
    use std::fs;

    use super::*;
    use crate::config::Config;
    use crate::world::BlockState;

    pub fn temp_dir(label: &str) -> std::path::PathBuf {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "minecraft-nbt-editor-export-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Libraries in which `stone` is an opaque full cube, `glass` a
    /// transparent one and `stone_slab` the bottom half of a cube.
    pub fn libraries() -> (ModelLibrary, TextureLibrary) {
        let dir = temp_dir("libraries");
        let side =
            |face: &str| format!(r##""{face}": {{ "texture": "#all", "cullface": "{face}" }}"##);
        let sides = ["north", "south", "west", "east"].map(side).join(",");
        fs::write(
            dir.join("cube.json"),
            format!(
                r##"{{ "elements": [{{
                    "from": [0, 0, 0], "to": [16, 16, 16],
                    "faces": {{ {}, {}, {sides} }}
                }}] }}"##,
                side("down"),
                side("up"),
            ),
        )
        .unwrap();
        fs::write(
            dir.join("slab.json"),
            format!(
                r##"{{ "elements": [{{
                    "from": [0, 0, 0], "to": [16, 8, 16],
                    "faces": {{ {}, "up": {{ "texture": "#all" }}, {sides} }}
                }}] }}"##,
                side("down"),
            ),
        )
        .unwrap();
        let model = |name: &str, file: &str, texture: &str| {
            format!(
                r#""minecraft:block/{name}": {{
                    "file_name": "{file}.json", "parent": null,
                    "textures": {{ "all": "minecraft:block/{texture}" }},
                    "elements_from": "minecraft:block/{file}"
                }}"#
            )
        };
        fs::write(
            dir.join(crate::constants::MODELS_MANIFEST_FILE),
            format!(
                "{{ {}, {}, {}, {}, {} }}",
                model("cube", "cube", "stone"),
                model("slab", "slab", "stone"),
                model("stone", "cube", "stone"),
                model("glass", "cube", "glass"),
                model("stone_slab", "slab", "stone"),
            ),
        )
        .unwrap();
        fs::write(
            dir.join(crate::constants::TEXTURES_MANIFEST_FILE),
            r#"{
                "minecraft:block/stone": { "file_name": "stone.png", "format": "png", "has_alpha": false },
                "minecraft:block/glass": { "file_name": "glass.png", "format": "png", "has_alpha": true }
            }"#,
        )
        .unwrap();
        let libraries = (
            ModelLibrary::from_cache_dir(&dir),
            TextureLibrary::from_paths(&dir, Config::missing_texture_path()),
        );
        // Resolving reads the model files; once cached the directory can go.
        for name in ["stone", "glass", "stone_slab"] {
            let state = BlockState::default_of(name);
            libraries.0.resolve(&state.name, &state.properties);
        }
        fs::remove_dir_all(dir).ok();
        libraries
    }

    /// A hollow box of `block` reaching `radius` cells from the origin.
    pub fn hollow_box(radius: i32, block: &str) -> World {
        let mut world = World::new();
        let state = BlockState::default_of(block);
        for x in -radius..=radius {
            for y in -radius..=radius {
                for z in -radius..=radius {
                    let cell = IVec3::new(x, y, z);
                    if cell.abs().max_element() == radius {
                        world.place(cell, &state);
                    }
                }
            }
        }
        world
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::{hollow_box, libraries};
    use super::*;
    use crate::world::BlockState;

    #[test]
    fn an_empty_world_has_no_faces() {
        let (models, textures) = libraries();
        assert_eq!(build(&World::new(), &models, &textures).face_count(), 0);
    }

    #[test]
    fn a_sealed_box_keeps_only_its_outer_faces() {
        let (models, textures) = libraries();
        let model = build(&hollow_box(2, "stone"), &models, &textures);
        assert_eq!(model.face_count(), 6 * 25);
        // Shared corners are written once: the surface points of a 6x6x6
        // lattice.
        assert_eq!(model.positions.len(), 6 * 6 * 6 - 4 * 4 * 4);
        assert_eq!(model.material_names(), ["stone"]);
    }

    #[test]
    fn an_opening_brings_the_inside_back() {
        let (models, textures) = libraries();
        let mut world = hollow_box(2, "stone");
        world.remove(IVec3::new(0, 2, 0));
        // The lid's outer face goes; the four sides of its hole and the
        // inner faces, less the lid's, appear.
        assert_eq!(
            build(&world, &models, &textures).face_count(),
            6 * (25 + 9) + 2
        );
    }

    #[test]
    fn a_space_seen_through_transparent_blocks_is_not_a_cavity() {
        let (models, textures) = libraries();
        let model = build(&hollow_box(2, "glass"), &models, &textures);
        assert_eq!(model.face_count(), 6 * (25 + 9));
    }

    #[test]
    fn blocks_inside_a_cavity_are_left_out() {
        let (models, textures) = libraries();
        let mut world = hollow_box(2, "stone");
        world.place(IVec3::ZERO, &BlockState::default_of("stone"));
        world.place(IVec3::new(0, -1, 0), &BlockState::default_of("stone_slab"));
        assert_eq!(build(&world, &models, &textures).face_count(), 6 * 25);
    }

    #[test]
    fn a_partial_block_in_the_shell_shows_only_its_outer_side() {
        let (models, textures) = libraries();
        let mut world = hollow_box(1, "stone");
        // The slab closes the floor; its top and sides are in the cavity.
        world.remove(IVec3::new(0, -1, 0));
        world.place(IVec3::new(0, -1, 0), &BlockState::default_of("stone_slab"));
        assert_eq!(build(&world, &models, &textures).face_count(), 6 * 9);
    }
}
