//! Writing a [`World`] to a Wavefront `.obj` model.
//!
//! The model holds the surface [`surface::build`] gives. Beside the `.obj`
//! go a `.mtl` material library and a folder holding one PNG per material.

use std::fs;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use crate::block_models::ModelLibrary;
use crate::constants::{MODEL_UNITS_PER_BLOCK, OBJ_MATERIAL_EXTENSION, OBJ_TEXTURES_DIR_SUFFIX};
use crate::export::surface::{self, SurfaceModel, blocks};
use crate::textures::TextureLibrary;
use crate::world::World;

/// Writes `world` to `path` as an OBJ model, with its material library and
/// textures beside it. Returns the number of faces written.
pub fn save(
    world: &World,
    models: &ModelLibrary,
    textures: &TextureLibrary,
    path: &Path,
) -> io::Result<usize> {
    let model = surface::build(world, models, textures);
    let names = model.material_names();
    let stem = surface::file_stem(path);
    let material_path = path.with_extension(OBJ_MATERIAL_EXTENSION);
    let material_file = material_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let textures_dir_name = format!("{stem}{OBJ_TEXTURES_DIR_SUFFIX}");
    let textures_dir = path.with_file_name(&textures_dir_name);

    let mut obj = BufWriter::new(fs::File::create(path)?);
    write_obj(&model, &mut obj, &names, &stem, &material_file)?;
    obj.flush()?;

    fs::create_dir_all(&textures_dir)?;
    let mut library = BufWriter::new(fs::File::create(&material_path)?);
    for (material, name) in model.materials.iter().zip(&names) {
        let image = material.image(textures);
        let file = format!("{name}.png");
        image
            .save(textures_dir.join(&file))
            .map_err(io::Error::other)?;
        let texture = format!("{textures_dir_name}/{file}");
        writeln!(library, "newmtl {name}")?;
        writeln!(library, "Kd 1 1 1")?;
        writeln!(library, "map_Kd {texture}")?;
        if image.pixels().any(|pixel| pixel.0[3] < u8::MAX) {
            writeln!(library, "map_d {texture}")?;
        }
        writeln!(library)?;
    }
    library.flush()?;
    Ok(model.face_count())
}

/// Writes `model` as OBJ text. `names` holds the name of each material and
/// `material_file` the library that defines them.
fn write_obj(
    model: &SurfaceModel,
    out: &mut impl Write,
    names: &[String],
    object: &str,
    material_file: &str,
) -> io::Result<()> {
    writeln!(out, "mtllib {material_file}")?;
    writeln!(out, "o {object}")?;
    for [x, y, z] in model.positions.iter().map(|position| position.map(blocks)) {
        writeln!(out, "v {x} {y} {z}")?;
    }
    // OBJ puts `v = 0` at the bottom of the texture.
    let top = MODEL_UNITS_PER_BLOCK as i32;
    for [u, v] in model.uvs.iter().map(|&[u, v]| [u, top - v].map(blocks)) {
        writeln!(out, "vt {u} {v}")?;
    }
    for (material, name) in model.materials.iter().zip(names) {
        writeln!(out, "usemtl {name}")?;
        for face in &material.faces {
            write!(out, "f")?;
            // OBJ indices start at one.
            for [position, uv] in face {
                write!(out, " {}/{}", position + 1, uv + 1)?;
            }
            writeln!(out)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use glam::{IVec3, Vec3};

    use super::*;
    use crate::export::surface::fixtures::{libraries, temp_dir};
    use crate::world::BlockState;

    #[test]
    fn save_writes_the_model_its_materials_and_textures() {
        let (models, textures) = libraries();
        let dir = temp_dir("obj-save");
        let path = dir.join("box.obj");
        let mut world = World::new();
        world.place(IVec3::ZERO, &BlockState::default_of("stone"));
        assert_eq!(save(&world, &models, &textures, &path).unwrap(), 6);

        let obj = fs::read_to_string(&path).unwrap();
        let count = |prefix: &str| obj.lines().filter(|line| line.starts_with(prefix)).count();
        assert!(obj.starts_with("mtllib box.mtl\no box\n"));
        assert_eq!(count("v "), 8);
        assert_eq!(count("vt "), 4);
        assert_eq!(count("f "), 6);
        assert!(obj.contains("usemtl stone\n"));
        // Each face is wound counter-clockwise seen from outside the cube.
        let positions: Vec<Vec3> = obj
            .lines()
            .filter_map(|line| line.strip_prefix("v "))
            .map(|line| {
                let mut values = line.split(' ').map(|value| value.parse().unwrap());
                Vec3::new(
                    values.next().unwrap(),
                    values.next().unwrap(),
                    values.next().unwrap(),
                )
            })
            .collect();
        for line in obj.lines().filter_map(|line| line.strip_prefix("f ")) {
            let corners: Vec<Vec3> = line
                .split(' ')
                .map(|corner| {
                    let index: usize = corner.split('/').next().unwrap().parse().unwrap();
                    positions[index - 1]
                })
                .collect();
            let normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
            assert!(normal.dot(corners[0] - Vec3::splat(0.5)) > 0.0, "{line}");
        }

        let library = fs::read_to_string(dir.join("box.mtl")).unwrap();
        assert!(library.contains("newmtl stone\n"));
        assert!(library.contains("map_Kd box_textures/stone.png\n"));
        assert!(dir.join("box_textures").join("stone.png").is_file());
        fs::remove_dir_all(dir).ok();
    }
}
