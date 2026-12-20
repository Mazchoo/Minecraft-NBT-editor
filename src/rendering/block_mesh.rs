use glam::{IVec3, Vec3};

use crate::models::block::{Block, FACE_CORNERS, Face, element_covers_face};
use crate::models::block_type::BlockType;
use crate::models::element::{Element, ElementFace, StateRotation};

/// GPU vertex for a block face corner.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable, Debug)]
pub struct BlockVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
    /// Index of the texture tile in the block texture pages.
    pub tile: u32,
    /// Tint multiplied by directional shading. White when untinted and unshaded.
    pub color: [u8; 4],
}

/// CPU-side vertex and index buffers produced by placing blocks into a mesh.
#[derive(Debug, Clone, Default)]
pub struct BlockMesh {
    pub vertices: Vec<BlockVertex>,
    pub indices: Vec<u32>,
    /// Leaves directional shading out of the vertex colours.
    unshaded: bool,
}

impl BlockMesh {
    /// An empty mesh whose vertex colours are the tint alone, with no
    /// directional shading.
    pub fn unshaded() -> Self {
        Self {
            unshaded: true,
            ..Self::default()
        }
    }

    /// `shade`, or none for an unshaded mesh.
    fn shade(&self, shade: f32) -> f32 {
        if self.unshaded { 1.0 } else { shade }
    }

    /// Appends `block` occupying the cell whose min corner is `origin`.
    ///
    /// `tile_of` maps a `TextureLibrary` key to a texture tile. Unknown
    /// keys (including the empty missing-texture key) should return 0.
    ///
    /// `hidden` holds the [`Face::bit`] of every side of the cell, in world
    /// directions, that the neighbour there covers. Faces lying on or culled
    /// against those sides are skipped.
    pub fn place(
        &mut self,
        block: &Block,
        origin: IVec3,
        tile_of: impl Fn(&str) -> u32,
        hidden: u8,
    ) {
        match block.block_type() {
            BlockType::Invisible => {}
            BlockType::Basic(_) => emit_basic(self, block, origin, tile_of, hidden),
            BlockType::Elements
            | BlockType::Sign(_)
            | BlockType::Banner(_)
            | BlockType::Chest(_)
            | BlockType::Head(_)
            | BlockType::Bed
            | BlockType::Conduit
            | BlockType::EndPortal(_)
            | BlockType::Liquid
            | BlockType::BlockEntity => {
                emit_parts(self, block, origin, tile_of, hidden);
            }
        }
    }
}

/// One drawn face of a block for [`drawn_faces`]: its texture and tint, and
/// its four corners in a fixed order, each a position and a texture
/// coordinate in whole steps.
pub type DrawnFace = (u32, [u8; 4], [[i32; 5]; 4]);

/// Steps per block of a [`DrawnFace`] position, and per texture of its
/// texture coordinate.
const DRAWN_FACE_STEPS: f32 = 1024.0;

/// Every face `block` draws with nothing around it, in a fixed order, so two
/// blocks that look the same give the same list whatever states, models and
/// rotations they are made of. With `textured` false the texture coordinates
/// are left out: the faces then tell where each texture is drawn but not
/// which way up.
pub fn drawn_faces(block: &Block, textured: bool) -> Vec<DrawnFace> {
    // Textures are told apart by name, so no texture library is needed.
    let tile_of = |texture: &str| {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        texture.hash(&mut hasher);
        hasher.finish() as u32
    };
    let mut mesh = BlockMesh::unshaded();
    mesh.place(block, IVec3::ZERO, tile_of, 0);
    let step = |value: f32| (value * DRAWN_FACE_STEPS).round() as i32;
    let mut faces: Vec<DrawnFace> = mesh
        .vertices
        .chunks_exact(4)
        .map(|quad| {
            let mut corners: [[i32; 5]; 4] = std::array::from_fn(|i| {
                let [x, y, z] = quad[i].position.map(step);
                let [u, v] = if textured {
                    quad[i].uv.map(step)
                } else {
                    [0, 0]
                };
                [x, y, z, u, v]
            });
            corners.sort_unstable();
            (quad[0].tile, quad[0].color, corners)
        })
        .collect();
    faces.sort_unstable();
    faces
}

/// Every face `block` draws with nothing around it, each as its four
/// corners in order around the face, in blocks from the low corner of its
/// cell.
pub fn drawn_quads(block: &Block) -> Vec<[Vec3; 4]> {
    let mut mesh = BlockMesh::unshaded();
    mesh.place(block, IVec3::ZERO, |_| 0, 0);
    mesh.vertices
        .chunks_exact(4)
        .map(|quad| std::array::from_fn(|i| Vec3::from_array(quad[i].position)))
        .collect()
}

/// The space `block` fills, as cells one sixteenth of a block across: for
/// each of its elements, every cell the box around the element reaches
/// into. An element turned within its model, such as a lever's handle,
/// counts as the box around it. Two blocks that fill the same space give
/// the same set however their models cut it into elements and whatever
/// textures they draw on it: a stair turned onto its back and the
/// upside-down stair, which are the same solid built from different boxes.
pub fn drawn_shape(block: &Block) -> std::collections::BTreeSet<[i16; 3]> {
    let mut cells = std::collections::BTreeSet::new();
    for part in block.parts() {
        for element in part.elements() {
            let (from, to) = (element.from(), element.to());
            let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
            for corner in 0..8 {
                let pick = |axis: usize| {
                    if corner >> axis & 1 == 0 {
                        from[axis]
                    } else {
                        to[axis]
                    }
                };
                let mut p = Vec3::new(pick(0), pick(1), pick(2));
                if let Some(rotation) = element.rotation() {
                    p = rotation.apply(p);
                }
                p = part.rotation().apply(p);
                min = min.min(p);
                max = max.max(p);
            }
            let first = min.floor().as_ivec3();
            // A flat element still fills one layer of cells.
            let end = max.ceil().as_ivec3().max(first + IVec3::ONE);
            for x in first.x..end.x {
                for y in first.y..end.y {
                    for z in first.z..end.z {
                        cells.insert([x as i16, y as i16, z as i16]);
                    }
                }
            }
        }
    }
    cells
}

fn emit_basic(
    mesh: &mut BlockMesh,
    block: &Block,
    origin: IVec3,
    tile_of: impl Fn(&str) -> u32,
    hidden: u8,
) {
    let origin = origin.as_vec3();
    let Some(part) = block.parts().first() else {
        return;
    };
    for (face, corners) in FACE_CORNERS {
        if hidden & face.bit() != 0 {
            continue;
        }
        let texture = face_texture(part.elements(), face);
        let tint = face_tint(block, part.elements(), face);
        let shade = mesh.shade(shade_factor(part.elements().first(), face));
        let color = shade_color(tint, shade);
        let tile = tile_of(texture);
        emit_quad(mesh, origin, corners, tile, color);
    }
}

fn emit_parts(
    mesh: &mut BlockMesh,
    block: &Block,
    origin: IVec3,
    tile_of: impl Fn(&str) -> u32,
    hidden: u8,
) {
    let origin = origin.as_vec3();
    for part in block.parts() {
        for element in part.elements() {
            emit_element(
                mesh,
                element,
                origin,
                part.rotation(),
                part.uvlock(),
                block,
                &tile_of,
                hidden,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_element(
    mesh: &mut BlockMesh,
    element: &Element,
    origin: Vec3,
    state: StateRotation,
    uvlock: bool,
    block: &Block,
    tile_of: &impl Fn(&str) -> u32,
    hidden: u8,
) {
    for (face, unit_corners) in FACE_CORNERS {
        let Some(face_data) = element.faces()[face.index()].as_ref() else {
            continue;
        };
        if !element.face_has_area(face) {
            continue;
        }
        // A face is tested against a neighbour when the model declares a
        // cullface, or when it spans a whole side of the cell without one.
        let toward = face_data
            .cullface()
            .or_else(|| element_covers_face(element, face).then_some(face))
            .map(|dir| dir.after_geometry_rotation(state));
        if toward.is_some_and(|side| hidden & side.bit() != 0) {
            continue;
        }
        let shade = mesh.shade(if element.shade() { face.shade() } else { 1.0 });
        let color = shade_color(block.tint(face_data.tint_index()), shade);
        let tile = tile_of(face_data.texture());
        let uv_rotation = face_data.uv_rotation();
        let mut corners = [[0.0f32; 5]; 4];
        for (i, unit) in unit_corners.iter().enumerate() {
            let mut p = map_unit_to_element(unit, element.from(), element.to());
            if let Some(rotation) = element.rotation() {
                p = rotation.apply(p);
            }
            p = state.apply(p);
            let world = origin + p / 16.0;
            let mut uv = apply_uv(face_data, unit[3], unit[4], uv_rotation);
            if uvlock {
                uv = lock_uv(uv, face, state);
            }
            corners[i] = [world.x, world.y, world.z, uv[0], uv[1]];
        }
        emit_quad_abs(mesh, corners, tile, color);
    }
}

fn emit_quad(
    mesh: &mut BlockMesh,
    origin: Vec3,
    corners: [[f32; 5]; 4],
    tile: u32,
    color: [u8; 4],
) {
    let mut abs = [[0.0f32; 5]; 4];
    for (i, c) in corners.iter().enumerate() {
        abs[i] = [
            origin.x + c[0],
            origin.y + c[1],
            origin.z + c[2],
            c[3],
            c[4],
        ];
    }
    emit_quad_abs(mesh, abs, tile, color);
}

fn emit_quad_abs(mesh: &mut BlockMesh, corners: [[f32; 5]; 4], tile: u32, color: [u8; 4]) {
    let base = mesh.vertices.len() as u32;
    for c in corners {
        mesh.vertices.push(BlockVertex {
            position: [c[0], c[1], c[2]],
            uv: [c[3], c[4]],
            tile,
            color,
        });
    }
    mesh.indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

fn map_unit_to_element(unit: &[f32; 5], from: Vec3, to: Vec3) -> Vec3 {
    Vec3::new(
        from.x + (to.x - from.x) * unit[0],
        from.y + (to.y - from.y) * unit[1],
        from.z + (to.z - from.z) * unit[2],
    )
}

fn apply_uv(face: &ElementFace, s: f32, t: f32, uv_rotation: u16) -> [f32; 2] {
    let (s, t) = match uv_rotation % 360 {
        90 => (t, 1.0 - s),
        180 => (1.0 - s, 1.0 - t),
        270 => (1.0 - t, s),
        _ => (s, t),
    };
    let [u1, v1, u2, v2] = face.uv();
    [(u1 + (u2 - u1) * s) / 16.0, (v1 + (v2 - v1) * t) / 16.0]
}

/// World directions in which U and V grow across `face`, matching the
/// projection of [`crate::models::element::default_uv`].
fn uv_axes(face: Face) -> (Vec3, Vec3) {
    match face {
        Face::Down => (Vec3::X, Vec3::NEG_Z),
        Face::Up => (Vec3::X, Vec3::Z),
        Face::North => (Vec3::NEG_X, Vec3::NEG_Y),
        Face::South => (Vec3::X, Vec3::NEG_Y),
        Face::West => (Vec3::Z, Vec3::NEG_Y),
        Face::East => (Vec3::NEG_Z, Vec3::NEG_Y),
    }
}

/// Turns a texture coordinate of `face` about the texture centre so the
/// texture keeps its world alignment once `state` has rotated the geometry.
///
/// The coordinate itself is turned, not the corner order, so a rectangle that
/// is not square keeps its proportions on the rotated face.
fn lock_uv(uv: [f32; 2], face: Face, state: StateRotation) -> [f32; 2] {
    if state.is_identity() {
        return uv;
    }
    let centre = Vec3::splat(8.0);
    let (u_axis, v_axis) = uv_axes(face);
    let offset = u_axis * (uv[0] - 0.5) + v_axis * (uv[1] - 0.5);
    let turned = state.apply(centre + offset) - centre;
    let (u_world, v_world) = uv_axes(face.after_geometry_rotation(state));
    [0.5 + turned.dot(u_world), 0.5 + turned.dot(v_world)]
}

fn face_texture(elements: &[Element], face: Face) -> &str {
    elements
        .first()
        .and_then(|el| el.faces()[face.index()].as_ref())
        .map(ElementFace::texture)
        .unwrap_or("")
}

fn face_tint(block: &Block, elements: &[Element], face: Face) -> [u8; 4] {
    let tint_index = elements
        .first()
        .and_then(|el| el.faces()[face.index()].as_ref())
        .and_then(ElementFace::tint_index);
    block.tint(tint_index)
}

fn shade_factor(element: Option<&Element>, face: Face) -> f32 {
    match element {
        Some(el) if !el.shade() => 1.0,
        _ => face.shade(),
    }
}

fn shade_color(tint: [u8; 4], shade: f32) -> [u8; 4] {
    [
        (tint[0] as f32 * shade) as u8,
        (tint[1] as f32 * shade) as u8,
        (tint[2] as f32 * shade) as u8,
        tint[3],
    ]
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::PathBuf;
    use std::time::SystemTime;

    use glam::IVec3;

    use crate::block_models::ModelLibrary;
    use crate::models::block::Block;
    use crate::models::block_type::BlockType;

    use super::*;

    fn place_once(block: &Block, origin: IVec3) -> BlockMesh {
        let mut mesh = BlockMesh::default();
        mesh.place(block, origin, |_| 0, 0);
        mesh
    }

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "minecraft-nbt-editor-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_model_cache(dir: &std::path::Path) {
        fs::write(
            dir.join("cube.json"),
            r##"{
                "elements": [{
                    "from": [0, 0, 0],
                    "to": [16, 16, 16],
                    "faces": {
                        "down":  { "texture": "#down", "cullface": "down" },
                        "up":    { "texture": "#up", "cullface": "up" },
                        "north": { "texture": "#north" },
                        "south": { "texture": "#south" },
                        "west":  { "texture": "#west" },
                        "east":  { "texture": "#east" }
                    }
                }]
            }"##,
        )
        .unwrap();
        fs::write(
            dir.join("cross.json"),
            r##"{
                "elements": [
                    {
                        "from": [0.8, 0, 8],
                        "to": [15.2, 16, 8],
                        "faces": {
                            "north": { "texture": "#cross" },
                            "south": { "texture": "#cross" }
                        }
                    }
                ]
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
                "minecraft:block/cube_column": {
                    "file_name": "cube_column.json",
                    "parent": "minecraft:block/cube",
                    "textures": {
                        "down": "#end", "up": "#end",
                        "north": "#side", "south": "#side", "west": "#side", "east": "#side",
                        "particle": "#side"
                    },
                    "elements_from": "minecraft:block/cube"
                },
                "minecraft:block/stone": {
                    "file_name": "stone.json",
                    "parent": "minecraft:block/cube_all",
                    "textures": { "all": "minecraft:block/stone" },
                    "elements_from": "minecraft:block/cube"
                },
                "minecraft:block/quartz_pillar": {
                    "file_name": "quartz_pillar.json",
                    "parent": "minecraft:block/cube_column",
                    "textures": { "end": "minecraft:block/quartz_pillar_top", "side": "minecraft:block/quartz_pillar" },
                    "elements_from": "minecraft:block/cube"
                },
                "minecraft:block/chest": {
                    "file_name": "chest.json",
                    "parent": null,
                    "textures": { "particle": "minecraft:block/oak_planks" },
                    "elements_from": null
                },
                "minecraft:block/shulker_box": {
                    "file_name": "shulker_box.json",
                    "parent": null,
                    "textures": { "particle": "minecraft:block/shulker_box" },
                    "elements_from": null
                },
                "minecraft:block/cross": {
                    "file_name": "cross.json",
                    "parent": null,
                    "textures": { "cross": "minecraft:block/short_grass" },
                    "elements_from": "minecraft:block/cross"
                }
            }"##,
        )
        .unwrap();
    }

    fn library() -> (PathBuf, ModelLibrary) {
        let dir = temp_dir("block-mesh");
        write_model_cache(&dir);
        let library = ModelLibrary::from_cache_dir(&dir);
        (dir, library)
    }

    fn resolve_block(
        library: &ModelLibrary,
        name: &str,
        properties: BTreeMap<String, String>,
    ) -> Block {
        Block::from_resolved(name, &library.resolve(name, &properties))
    }

    fn bounds(mesh: &BlockMesh) -> (Vec3, Vec3) {
        let mut min = Vec3::splat(f32::MAX);
        let mut max = Vec3::splat(f32::MIN);
        for v in &mesh.vertices {
            min = min.min(Vec3::from_array(v.position));
            max = max.max(Vec3::from_array(v.position));
        }
        (min, max)
    }

    #[test]
    fn place_basic_cube_at_origin_is_unit_cube() {
        let (dir, library) = library();
        let block = resolve_block(&library, "minecraft:stone", BTreeMap::new());
        assert_eq!(block.name(), "minecraft:stone");
        assert!(block.properties().is_empty());
        assert_eq!(
            block.texture_keys(),
            vec!["minecraft:block/stone".to_owned()]
        );
        assert_eq!(block.parts()[0].model(), "minecraft:block/stone");
        assert_eq!(
            block.block_type(),
            BlockType::Basic(crate::models::BasicBlock::All)
        );
        assert!(block.is_opaque());
        assert!(block.covers_full_face(crate::models::Face::Up));
        let mesh = place_once(&block, IVec3::ZERO);
        assert_eq!(mesh.vertices.len(), 24);
        assert_eq!(mesh.indices.len(), 36);
        let (min, max) = bounds(&mesh);
        assert_eq!(min, Vec3::ZERO);
        assert_eq!(max, Vec3::ONE);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn place_basic_cube_at_offset_occupies_that_cell() {
        let (dir, library) = library();
        let block = resolve_block(&library, "minecraft:stone", BTreeMap::new());
        let origin = IVec3::new(5, -2, 10);
        let mesh = place_once(&block, origin);
        let (min, max) = bounds(&mesh);
        assert_eq!(min, origin.as_vec3());
        assert_eq!(max, origin.as_vec3() + Vec3::ONE);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn place_two_blocks_appends_separate_cells() {
        let (dir, library) = library();
        let block = resolve_block(&library, "minecraft:stone", BTreeMap::new());
        let mut mesh = BlockMesh::default();
        mesh.place(&block, IVec3::ZERO, |_| 0, 0);
        mesh.place(&block, IVec3::new(1, 0, 0), |_| 0, 0);
        assert_eq!(mesh.vertices.len(), 48);
        assert_eq!(mesh.indices.len(), 72);
        assert_eq!(
            mesh.indices[36], 24,
            "second block indices start after the first"
        );
        let first = &mesh.vertices[..24];
        let second = &mesh.vertices[24..];
        assert!(
            first.iter().all(|v| (0.0..=1.0).contains(&v.position[0])),
            "first block stays in x=[0,1]"
        );
        assert!(
            second.iter().all(|v| (1.0..=2.0).contains(&v.position[0])),
            "second block stays in x=[1,2]"
        );
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn place_skips_hidden_sides() {
        let (dir, library) = library();
        let block = resolve_block(&library, "minecraft:stone", BTreeMap::new());
        let mut mesh = BlockMesh::default();
        mesh.place(&block, IVec3::ZERO, |_| 0, Face::Up.bit());
        assert_eq!(mesh.vertices.len(), 20);
        assert_eq!(mesh.indices.len(), 30);
        assert!(
            mesh.vertices
                .chunks(4)
                .all(|quad| quad.iter().any(|v| v.position[1] < 0.5)),
            "no quad lies entirely on the top of the cell"
        );
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rotated_cube_culls_by_world_direction() {
        let (dir, library) = library();
        let mut properties = BTreeMap::new();
        properties.insert("axis".into(), "x".into());
        let block = resolve_block(&library, "minecraft:quartz_pillar", properties);
        assert_eq!(block.occlusion_mask(|_| false), 0b11_1111);
        assert_eq!(block.occlusion_mask(|_| true), 0);
        assert!(block.is_full_block());
        let mut mesh = BlockMesh::default();
        mesh.place(&block, IVec3::ZERO, |_| 0, Face::East.bit());
        assert_eq!(mesh.vertices.len(), 20);
        assert!(
            mesh.vertices
                .chunks(4)
                .all(|quad| quad.iter().any(|v| v.position[0] < 0.5)),
            "the quad on the east side of the cell is the one removed"
        );
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn occlusion_mask_follows_shape_and_texture_alpha() {
        let (dir, library) = library();
        let stone = resolve_block(&library, "minecraft:stone", BTreeMap::new());
        assert_eq!(stone.occlusion_mask(|_| false), 0b11_1111);
        assert_eq!(
            stone.occlusion_mask(|key| key == "minecraft:block/stone"),
            0
        );
        let cross = resolve_block(&library, "minecraft:cross", BTreeMap::new());
        assert_eq!(cross.occlusion_mask(|_| false), 0);
        let chest = resolve_block(&library, "minecraft:chest", BTreeMap::new());
        assert_eq!(chest.occlusion_mask(|_| false), 0);
        assert!(stone.is_full_block());
        assert!(!cross.is_full_block());
        assert!(!chest.is_full_block());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn chest_draws_its_boxes_from_atlas_tiles() {
        let (dir, library) = library();
        let block = resolve_block(&library, "minecraft:chest", BTreeMap::new());
        assert!(matches!(block.block_type(), BlockType::Chest(_)));
        assert!(
            block
                .texture_keys()
                .contains(&"minecraft:entity/chest_normal_lid_up".to_owned())
        );
        // Base, lid and lock, five drawn faces each.
        let mesh = place_once(&block, IVec3::new(2, 0, 0));
        assert_eq!(mesh.vertices.len(), 60);
        let (min, max) = bounds(&mesh);
        assert!(min.x > 2.0 && min.y >= 0.0 && min.z >= 0.0);
        assert!(max.x < 3.0 && max.y < 1.0 && max.z < 1.0);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn invisible_places_nothing() {
        let (dir, library) = library();
        let block = resolve_block(&library, "minecraft:air", BTreeMap::new());
        assert_eq!(block.block_type(), BlockType::Invisible);
        let mesh = place_once(&block, IVec3::ZERO);
        assert!(mesh.vertices.is_empty());
        assert!(mesh.indices.is_empty());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn block_entity_placeholder_is_inset_inside_the_cell() {
        let (dir, library) = library();
        let block = resolve_block(&library, "minecraft:shulker_box", BTreeMap::new());
        assert_eq!(block.block_type(), BlockType::BlockEntity);
        assert_eq!(
            block.particle_texture(),
            Some("minecraft:block/shulker_box")
        );
        let mesh = place_once(&block, IVec3::new(2, 0, 0));
        assert_eq!(mesh.vertices.len(), 24);
        let (min, max) = bounds(&mesh);
        assert!(min.x > 2.0 && min.y > 0.0 && min.z > 0.0);
        assert!(max.x < 3.0 && max.y < 1.0 && max.z < 1.0);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn zero_thickness_plane_emits_two_faces() {
        let (dir, library) = library();
        let block = resolve_block(&library, "minecraft:cross", BTreeMap::new());
        assert_eq!(block.block_type(), BlockType::Elements);
        assert!(!block.is_opaque());
        assert!(!block.covers_full_face(crate::models::Face::Up));
        let mesh = place_once(&block, IVec3::ZERO);
        assert_eq!(mesh.vertices.len(), 8);
        assert_eq!(mesh.indices.len(), 12);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn axis_x_column_rotates_geometry_onto_x() {
        let (dir, library) = library();
        let mut properties = BTreeMap::new();
        properties.insert("axis".into(), "x".into());
        let block = resolve_block(&library, "minecraft:quartz_pillar", properties);
        assert_eq!(block.block_type(), BlockType::Elements);
        assert!(!block.parts()[0].rotation().is_identity());
        let mesh = place_once(&block, IVec3::ZERO);
        assert_eq!(mesh.vertices.len(), 24);
        let (min, max) = bounds(&mesh);
        assert!(
            min.abs().max_element() < 1e-5,
            "still occupies the unit cell, got min={min}"
        );
        assert!(
            (max - Vec3::ONE).abs().max_element() < 1e-5,
            "still occupies the unit cell, got max={max}"
        );
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn locked_uv_follows_the_world_position() {
        // A point on a face sits at the texture coordinate its position
        // projects to; under uvlock that must still hold after rotation.
        for face in Face::ALL {
            let (u_axis, v_axis) = uv_axes(face);
            for (x, y) in [
                (0, 0),
                (90, 0),
                (180, 0),
                (270, 0),
                (0, 90),
                (0, 270),
                (180, 90),
            ] {
                let state = StateRotation::new(x, y);
                let world_face = face.after_geometry_rotation(state);
                let (u_world, v_world) = uv_axes(world_face);
                for uv in [[0.5, 0.0], [1.0, 0.25], [0.75, 1.0]] {
                    let centre = Vec3::splat(8.0);
                    let point = centre
                        + face.offset().as_vec3() * 8.0
                        + (u_axis * (uv[0] - 0.5) + v_axis * (uv[1] - 0.5)) * 16.0;
                    let moved = state.apply(point) - centre;
                    let expected = [
                        0.5 + moved.dot(u_world) / 16.0,
                        0.5 + moved.dot(v_world) / 16.0,
                    ];
                    let locked = lock_uv(uv, face, state);
                    assert!(
                        (locked[0] - expected[0]).abs() < 1e-5
                            && (locked[1] - expected[1]).abs() < 1e-5,
                        "{face:?} x={x} y={y}: {locked:?} != {expected:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn face_corners_follow_the_default_projection() {
        // Each corner's s/t is where its position projects on that face, so
        // textures are not mirrored on any side.
        for (face, corners) in FACE_CORNERS {
            let (u_axis, v_axis) = uv_axes(face);
            for corner in corners {
                let offset = Vec3::new(corner[0], corner[1], corner[2]) - Vec3::splat(0.5);
                assert_eq!(
                    [0.5 + offset.dot(u_axis), 0.5 + offset.dot(v_axis)],
                    [corner[3], corner[4]],
                    "{face:?} corner {corner:?}"
                );
            }
        }
    }

    #[test]
    fn locked_uv_keeps_a_half_width_rectangle_in_proportion() {
        // Top step of a stair: an 8x16 strip of the texture on the up face.
        let state = StateRotation::new(0, 90);
        let corners = [[0.5, 0.0], [1.0, 0.0], [1.0, 1.0], [0.5, 1.0]];
        let locked = corners.map(|uv| lock_uv(uv, Face::Up, state));
        let width = locked.iter().map(|uv| uv[0]).fold(f32::MIN, f32::max)
            - locked.iter().map(|uv| uv[0]).fold(f32::MAX, f32::min);
        let height = locked.iter().map(|uv| uv[1]).fold(f32::MIN, f32::max)
            - locked.iter().map(|uv| uv[1]).fold(f32::MAX, f32::min);
        assert!((width - 1.0).abs() < 1e-5 && (height - 0.5).abs() < 1e-5);
    }

    #[test]
    fn west_face_winding_points_outward() {
        let (dir, library) = library();
        let block = resolve_block(&library, "minecraft:stone", BTreeMap::new());
        let mesh = place_once(&block, IVec3::ZERO);
        // First quad is West; first triangle should have a -X normal.
        let a = Vec3::from_array(mesh.vertices[0].position);
        let b = Vec3::from_array(mesh.vertices[1].position);
        let c = Vec3::from_array(mesh.vertices[2].position);
        let normal = (b - a).cross(c - a);
        assert!(normal.x < 0.0);
        assert!(normal.y.abs() < 1e-5);
        assert!(normal.z.abs() < 1e-5);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn directional_shading_darkens_down_faces() {
        let (dir, library) = library();
        let block = resolve_block(&library, "minecraft:stone", BTreeMap::new());
        let mesh = place_once(&block, IVec3::ZERO);
        // FACE_CORNERS order: West, East, Down, Up, North, South — 4 verts each.
        let down = mesh.vertices[8].color;
        let up = mesh.vertices[12].color;
        assert_eq!(down[0], 127); // 255 * 0.5
        assert_eq!(up[0], 255);
        fs::remove_dir_all(dir).ok();
    }
}
