//! Writing a [`World`] to a binary glTF `.glb` model.
//!
//! The model holds the surface [`surface::build`] gives, as one mesh with a
//! primitive per material. Everything is in the one file: the textures are
//! embedded as PNGs.

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufWriter, Cursor, Write};
use std::path::Path;

use image::{ImageFormat, RgbaImage};
use serde_json::{Value, json};

use crate::block_models::ModelLibrary;
use crate::constants::{
    GLB_ALIGNMENT, GLB_BIN_CHUNK, GLB_JSON_CHUNK, GLB_MAGIC, GLB_VERSION, GLTF_ARRAY_BUFFER,
    GLTF_ELEMENT_ARRAY_BUFFER, GLTF_FLOAT, GLTF_NEAREST, GLTF_UNSIGNED_INT,
};
use crate::export::surface::{self, SurfaceModel, blocks, index_of};
use crate::textures::TextureLibrary;
use crate::world::World;

/// Corners of a quad that make up its two triangles.
const QUAD_TRIANGLES: [usize; 6] = [0, 1, 2, 0, 2, 3];

/// Writes `world` to `path` as a GLB model. Returns the number of faces
/// written.
pub fn save(
    world: &World,
    models: &ModelLibrary,
    textures: &TextureLibrary,
    path: &Path,
) -> io::Result<usize> {
    let model = surface::build(world, models, textures);
    let mut file = BufWriter::new(fs::File::create(path)?);
    write_glb(&model, textures, &surface::file_stem(path), &mut file)?;
    file.flush()?;
    Ok(model.face_count())
}

/// Writes `model` as a GLB file whose mesh is called `name`.
fn write_glb(
    model: &SurfaceModel,
    textures: &TextureLibrary,
    name: &str,
    out: &mut impl Write,
) -> io::Result<()> {
    let mut buffer = Buffer::default();
    let mut primitives = Vec::new();
    let mut materials = Vec::new();
    let mut images = Vec::new();
    let mut gltf_textures = Vec::new();
    for (index, (material, material_name)) in model
        .materials
        .iter()
        .zip(model.material_names())
        .enumerate()
    {
        // glTF indexes a position and its texture coordinate together, so
        // each distinct pair is a vertex.
        let mut corner_indices = HashMap::new();
        let mut corners: Vec<[u32; 2]> = Vec::new();
        let mut indices = Vec::with_capacity(material.faces.len() * QUAD_TRIANGLES.len());
        for face in &material.faces {
            let quad = face.map(|corner| index_of(&mut corner_indices, &mut corners, corner));
            indices.extend(QUAD_TRIANGLES.map(|corner| quad[corner]));
        }
        let positions: Vec<[f32; 3]> = corners
            .iter()
            .map(|&[position, _]| model.positions[position as usize].map(|s| blocks(s) as f32))
            .collect();
        // glTF puts `v = 0` at the top of the texture, as the model does.
        let uvs: Vec<[f32; 2]> = corners
            .iter()
            .map(|&[_, uv]| model.uvs[uv as usize].map(|s| blocks(s) as f32))
            .collect();
        let (min, max) = positions.iter().fold(
            ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]),
            |(min, max), position| {
                (
                    std::array::from_fn(|axis| min[axis].min(position[axis])),
                    std::array::from_fn(|axis| max[axis].max(position[axis])),
                )
            },
        );

        let position_accessor = buffer.push_accessor(
            &le_bytes(positions.as_flattened(), f32::to_le_bytes),
            GLTF_ARRAY_BUFFER,
            json!({
                "componentType": GLTF_FLOAT, "count": positions.len(), "type": "VEC3",
                "min": min, "max": max,
            }),
        );
        let uv_accessor = buffer.push_accessor(
            &le_bytes(uvs.as_flattened(), f32::to_le_bytes),
            GLTF_ARRAY_BUFFER,
            json!({ "componentType": GLTF_FLOAT, "count": uvs.len(), "type": "VEC2" }),
        );
        let index_accessor = buffer.push_accessor(
            &le_bytes(&indices, u32::to_le_bytes),
            GLTF_ELEMENT_ARRAY_BUFFER,
            json!({
                "componentType": GLTF_UNSIGNED_INT, "count": indices.len(), "type": "SCALAR",
            }),
        );
        primitives.push(json!({
            "attributes": { "POSITION": position_accessor, "TEXCOORD_0": uv_accessor },
            "indices": index_accessor,
            "material": index,
        }));

        let image = material.image(textures);
        let mut png = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .map_err(io::Error::other)?;
        let image_view = buffer.push_view(&png, None);
        images.push(json!({
            "name": material_name, "bufferView": image_view, "mimeType": "image/png",
        }));
        gltf_textures.push(json!({ "sampler": 0, "source": index }));
        materials.push(json!({
            "name": material_name,
            "pbrMetallicRoughness": {
                "baseColorTexture": { "index": index },
                "metallicFactor": 0.0,
                "roughnessFactor": 1.0,
            },
            "alphaMode": alpha_mode(&image),
        }));
    }

    let mut root = json!({
        "asset": { "version": "2.0", "generator": env!("CARGO_PKG_NAME") },
    });
    // glTF does not allow empty lists, so an empty model is the asset alone.
    if !primitives.is_empty() {
        root["scene"] = json!(0);
        root["scenes"] = json!([{ "nodes": [0] }]);
        root["nodes"] = json!([{ "name": name, "mesh": 0 }]);
        root["meshes"] = json!([{ "name": name, "primitives": primitives }]);
        root["materials"] = materials.into();
        root["textures"] = gltf_textures.into();
        root["images"] = images.into();
        root["samplers"] = json!([{ "magFilter": GLTF_NEAREST, "minFilter": GLTF_NEAREST }]);
        root["accessors"] = buffer.accessors.into();
        root["bufferViews"] = buffer.views.into();
        root["buffers"] = json!([{ "byteLength": buffer.bytes.len() }]);
    }
    let mut json = serde_json::to_vec(&root)?;
    json.resize(json.len().next_multiple_of(GLB_ALIGNMENT), b' ');

    const HEADER_LEN: usize = 12;
    const CHUNK_HEADER_LEN: usize = 8;
    let chunks: Vec<(u32, &[u8])> = [(GLB_JSON_CHUNK, &json[..]), (GLB_BIN_CHUNK, &buffer.bytes)]
        .into_iter()
        .filter(|(_, bytes)| !bytes.is_empty())
        .collect();
    let length = HEADER_LEN
        + chunks
            .iter()
            .map(|(_, bytes)| CHUNK_HEADER_LEN + bytes.len())
            .sum::<usize>();
    let length_u32 = |length: usize| u32::try_from(length).map_err(io::Error::other);
    out.write_all(&GLB_MAGIC.to_le_bytes())?;
    out.write_all(&GLB_VERSION.to_le_bytes())?;
    out.write_all(&length_u32(length)?.to_le_bytes())?;
    for (kind, bytes) in chunks {
        out.write_all(&length_u32(bytes.len())?.to_le_bytes())?;
        out.write_all(&kind.to_le_bytes())?;
        out.write_all(bytes)?;
    }
    Ok(())
}

/// The binary chunk of a GLB file, with the buffer views and accessors that
/// describe what is in it.
#[derive(Default)]
struct Buffer {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Buffer {
    /// Appends `bytes`, padded to [`GLB_ALIGNMENT`], and returns the index of
    /// the view onto them.
    fn push_view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        let mut view = json!({
            "buffer": 0, "byteOffset": self.bytes.len(), "byteLength": bytes.len(),
        });
        if let Some(target) = target {
            view["target"] = target.into();
        }
        self.bytes.extend_from_slice(bytes);
        self.bytes
            .resize(self.bytes.len().next_multiple_of(GLB_ALIGNMENT), 0);
        self.views.push(view);
        self.views.len() - 1
    }

    /// Appends `bytes` and returns the index of `accessor`, which reads them.
    fn push_accessor(&mut self, bytes: &[u8], target: u32, mut accessor: Value) -> usize {
        accessor["bufferView"] = self.push_view(bytes, Some(target)).into();
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }
}

/// `values` as little-endian bytes, the order glTF buffers are in.
fn le_bytes<T: Copy, const N: usize>(values: &[T], bytes: fn(T) -> [u8; N]) -> Vec<u8> {
    values.iter().flat_map(|&value| bytes(value)).collect()
}

/// How a material drawn with `image` treats alpha: cut out when every pixel
/// is either clear or solid, blended when some are in between.
fn alpha_mode(image: &RgbaImage) -> &'static str {
    let mut mode = "OPAQUE";
    for pixel in image.pixels() {
        match pixel.0[3] {
            u8::MAX => {}
            0 => mode = "MASK",
            _ => return "BLEND",
        }
    }
    mode
}

#[cfg(test)]
mod tests {
    use glam::{IVec3, Vec3};

    use super::*;
    use crate::export::surface::fixtures::{libraries, temp_dir};
    use crate::world::BlockState;

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    fn f32_at(bytes: &[u8], at: usize) -> f32 {
        f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    /// The chunks of a GLB file, by type.
    fn chunks(glb: &[u8]) -> Vec<(u32, &[u8])> {
        assert_eq!(u32_at(glb, 0), GLB_MAGIC);
        assert_eq!(u32_at(glb, 4), GLB_VERSION);
        assert_eq!(u32_at(glb, 8) as usize, glb.len());
        let mut chunks = Vec::new();
        let mut at = 12;
        while at < glb.len() {
            let length = u32_at(glb, at) as usize;
            assert_eq!(length % GLB_ALIGNMENT, 0);
            chunks.push((u32_at(glb, at + 4), &glb[at + 8..at + 8 + length]));
            at += 8 + length;
        }
        chunks
    }

    #[test]
    fn alpha_is_cut_out_or_blended_by_what_the_texture_holds() {
        let image = |alphas: [u8; 2]| {
            RgbaImage::from_fn(2, 1, |x, _| image::Rgba([0, 0, 0, alphas[x as usize]]))
        };
        assert_eq!(alpha_mode(&image([u8::MAX, u8::MAX])), "OPAQUE");
        assert_eq!(alpha_mode(&image([u8::MAX, 0])), "MASK");
        assert_eq!(alpha_mode(&image([0, 128])), "BLEND");
    }

    #[test]
    fn an_empty_world_is_the_asset_alone() {
        let (models, textures) = libraries();
        let model = surface::build(&World::new(), &models, &textures);
        let mut glb = Vec::new();
        write_glb(&model, &textures, "empty", &mut glb).unwrap();
        let chunks = chunks(&glb);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].0, GLB_JSON_CHUNK);
        let root: Value = serde_json::from_slice(chunks[0].1).unwrap();
        assert_eq!(root.as_object().unwrap().len(), 1);
        assert_eq!(root["asset"]["version"], "2.0");
    }

    #[test]
    fn save_writes_the_mesh_its_materials_and_textures() {
        let (models, textures) = libraries();
        let dir = temp_dir("glb-save");
        let path = dir.join("box.glb");
        let mut world = World::new();
        world.place(IVec3::ZERO, &BlockState::default_of("stone"));
        assert_eq!(save(&world, &models, &textures, &path).unwrap(), 6);

        let glb = fs::read(&path).unwrap();
        fs::remove_dir_all(dir).ok();
        let chunks = chunks(&glb);
        assert_eq!(chunks.len(), 2);
        assert_eq!((chunks[0].0, chunks[1].0), (GLB_JSON_CHUNK, GLB_BIN_CHUNK));
        let root: Value = serde_json::from_slice(chunks[0].1).unwrap();
        let bin = chunks[1].1;
        assert_eq!(root["buffers"][0]["byteLength"], bin.len());
        assert_eq!(root["nodes"][0]["name"], "box");
        assert_eq!(root["materials"][0]["name"], "stone");

        // Where an accessor's data starts, and how many elements it holds.
        let span = |accessor: &Value| {
            let accessor = &root["accessors"][accessor.as_u64().unwrap() as usize];
            let view = &root["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
            (
                view["byteOffset"].as_u64().unwrap() as usize,
                accessor["count"].as_u64().unwrap() as usize,
            )
        };
        let primitives = root["meshes"][0]["primitives"].as_array().unwrap();
        assert_eq!(primitives.len(), 1);
        let (positions_at, vertex_count) = span(&primitives[0]["attributes"]["POSITION"]);
        let (uvs_at, uv_count) = span(&primitives[0]["attributes"]["TEXCOORD_0"]);
        let (indices_at, index_count) = span(&primitives[0]["indices"]);
        assert_eq!(uv_count, vertex_count);
        assert_eq!(index_count, 6 * 6);
        let position = |index: u32| {
            let at = positions_at + index as usize * 12;
            Vec3::new(f32_at(bin, at), f32_at(bin, at + 4), f32_at(bin, at + 8))
        };
        for vertex in 0..vertex_count {
            let uv = [0, 4].map(|offset| f32_at(bin, uvs_at + vertex * 8 + offset));
            assert!(uv.iter().all(|value| (0.0..=1.0).contains(value)));
        }
        // Each triangle is wound counter-clockwise seen from outside the cube.
        for triangle in 0..index_count / 3 {
            let corners = [0, 1, 2].map(|corner| {
                let index = u32_at(bin, indices_at + (triangle * 3 + corner) * 4);
                assert!((index as usize) < vertex_count);
                position(index)
            });
            let normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
            assert!(normal.dot(corners[0] - Vec3::splat(0.5)) > 0.0);
        }

        // The texture is embedded as a PNG.
        let image = &root["images"][0];
        assert_eq!(image["mimeType"], "image/png");
        let view = &root["bufferViews"][image["bufferView"].as_u64().unwrap() as usize];
        let at = view["byteOffset"].as_u64().unwrap() as usize;
        assert_eq!(&bin[at..at + 4], b"\x89PNG");
    }
}
