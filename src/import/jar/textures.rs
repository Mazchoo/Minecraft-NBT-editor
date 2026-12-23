use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use image::RgbaImage;

use crate::config::Config;
use crate::constants::{
    BLOCK_ASSET_DIR, DEFAULT_NAMESPACE, END_PORTAL_SKY_TEXTURE, END_PORTAL_STARS_TEXTURE,
    END_PORTAL_SURFACE_TEXTURE, ENTITY_TEXTURE_DIR, TEXTURES_MANIFEST_FILE,
};
use crate::models::end_portal::bake_surface;
use crate::models::entity_model::{EntityAtlas, entity_atlas};
use crate::textures::{ImageFormat, Texture, inspect_alpha};

use super::{
    AssetPath, CacheEntry, JarError, for_each_jar_file, remove_stale_files, write_cache_file,
};

/// Extension of the textures the editor makes itself.
const PNG_EXTENSION: &str = "png";

/// Extracts `assets/{namespace}/textures/block/**/*.{png,bmp,jpg}` into `cache_dir`,
/// plus the tiles cut from the entity atlases the editor draws blocks from and
/// the end portal surface baked from its star and sky textures.
///
/// Each block texture is written to `{namespace}/block/...`, as in the jar. The
/// returned map is keyed by texture id (e.g. `minecraft:block/glass`).
pub fn extract_from_jar(
    jar_path: &Path,
    cache_dir: &Path,
) -> Result<HashMap<String, Texture>, JarError> {
    fs::create_dir_all(cache_dir)?;
    let mut textures = HashMap::new();
    let mut end_portal = EndPortalSources::default();
    for_each_jar_file(jar_path, |name, bytes| {
        if let Some((path, atlas)) = match_entity_atlas(name) {
            textures.extend(ingest_entity_atlas(cache_dir, &path, &atlas, &bytes));
        }
        end_portal.offer(name, &bytes);
        let Some((entry, format)) = match_block_texture(name) else {
            return;
        };
        if let Some((key, texture)) = ingest_texture(cache_dir, entry, format, &bytes) {
            textures.insert(key, texture);
        }
    })?;
    textures.extend(end_portal.ingest(cache_dir));
    remove_stale_cache_files(cache_dir, &textures);
    Ok(textures)
}

/// Writes a matched texture into `cache_dir` and returns `(key, record)`.
pub(crate) fn ingest_texture(
    cache_dir: &Path,
    entry: CacheEntry,
    format: ImageFormat,
    bytes: &[u8],
) -> Option<(String, Texture)> {
    let CacheEntry { key, file_name } = entry;
    if let Err(err) = write_cache_file(cache_dir, &file_name, bytes) {
        log::warn!("failed to write {file_name} to the texture cache: {err}");
        return None;
    }
    let has_alpha = inspect_alpha(bytes, format);
    Some((key, Texture::new(file_name, format, has_alpha)))
}

/// Extracts textures, writes the manifest, and returns the new library map.
pub(crate) fn import_into_cache(
    jar_path: &Path,
    cache_dir: &Path,
) -> Result<HashMap<String, Texture>, JarError> {
    let textures = extract_from_jar(jar_path, cache_dir)?;
    write_manifest(
        &cache_dir.join(crate::constants::TEXTURES_MANIFEST_FILE),
        &textures,
    )?;
    Ok(textures)
}

/// Matches `assets/{namespace}/textures/block/{path}.{png|bmp|jpg}`, at any
/// depth under `block/`: the texture `{namespace}:block/{path}`.
pub(crate) fn match_block_texture(entry_name: &str) -> Option<(CacheEntry, ImageFormat)> {
    let asset = AssetPath::parse(entry_name, "textures")?;
    if !asset.is_in(BLOCK_ASSET_DIR) {
        return None;
    }
    let format = ImageFormat::from_extension(&asset.extension)?;
    Some((asset.cache_entry(), format))
}

/// Matches `assets/minecraft/textures/entity/{path}.png` when it is an
/// atlas the editor cuts into tiles, returning the path under `textures/`
/// (`entity/chest/normal_left`) and the atlas.
pub(crate) fn match_entity_atlas(entry_name: &str) -> Option<(String, EntityAtlas)> {
    let path = texture_path(entry_name)?;
    if !path.starts_with(ENTITY_TEXTURE_DIR) {
        return None;
    }
    let atlas = entity_atlas(&path)?;
    Some((path, atlas))
}

/// The path under `textures/`, without extension, of the vanilla texture
/// `assets/minecraft/textures/{path}.png`. The textures the editor draws
/// vanilla's blocks from are never taken from another namespace.
fn texture_path(entry_name: &str) -> Option<String> {
    let asset = AssetPath::parse(entry_name, "textures")?;
    (asset.namespace == DEFAULT_NAMESPACE && asset.extension == "png").then_some(asset.path)
}

/// The jar entries the end portal surface is baked from, gathered during a
/// walk of the jar.
#[derive(Default)]
pub(crate) struct EndPortalSources {
    stars: Option<Vec<u8>>,
    sky: Option<Vec<u8>>,
}

impl EndPortalSources {
    /// Keeps `bytes` when `entry_name` is one of the sources.
    pub(crate) fn offer(&mut self, entry_name: &str, bytes: &[u8]) {
        match texture_path(entry_name).as_deref() {
            Some(END_PORTAL_STARS_TEXTURE) => self.stars = Some(bytes.to_vec()),
            Some(END_PORTAL_SKY_TEXTURE) => self.sky = Some(bytes.to_vec()),
            _ => {}
        }
    }

    /// Whether neither source has been seen.
    pub(crate) fn is_empty(&self) -> bool {
        self.stars.is_none() && self.sky.is_none()
    }

    /// Bakes the surface into `cache_dir`. `None`, with a warning, when a
    /// source is missing or unreadable.
    pub(crate) fn ingest(self, cache_dir: &Path) -> Option<(String, Texture)> {
        let (Some(stars), Some(sky)) = (self.stars, self.sky) else {
            log::warn!(
                "{END_PORTAL_STARS_TEXTURE} or {END_PORTAL_SKY_TEXTURE} is not in the jar; \
                 the end portal surface is not baked"
            );
            return None;
        };
        ingest_end_portal_surface(cache_dir, &stars, &sky)
    }
}

/// Bakes the end portal surface from the PNG bytes of its star and sky
/// textures and writes it into `cache_dir`.
fn ingest_end_portal_surface(
    cache_dir: &Path,
    stars: &[u8],
    sky: &[u8],
) -> Option<(String, Texture)> {
    let decode =
        |bytes, path| match image::load_from_memory_with_format(bytes, image::ImageFormat::Png) {
            Ok(image) => Some(image.to_rgba8()),
            Err(err) => {
                log::warn!("failed to decode {path}: {err}");
                None
            }
        };
    let surface = bake_surface(
        &decode(sky, END_PORTAL_SKY_TEXTURE)?,
        &decode(stars, END_PORTAL_STARS_TEXTURE)?,
    );
    let mut encoded = Vec::new();
    if let Err(err) = surface.write_to(&mut Cursor::new(&mut encoded), image::ImageFormat::Png) {
        log::warn!("failed to encode {END_PORTAL_SURFACE_TEXTURE}: {err}");
        return None;
    }
    ingest_texture(
        cache_dir,
        CacheEntry::new(END_PORTAL_SURFACE_TEXTURE.to_owned(), PNG_EXTENSION),
        ImageFormat::Png,
        &encoded,
    )
}

/// Cuts the entity texture at `path` into one tile per drawn box face and
/// writes each into `cache_dir`, at the top-left of a square the size of a
/// block texture so a tile's texels line up with model units. Returns
/// `(key, record)` per tile.
pub(crate) fn ingest_entity_atlas(
    cache_dir: &Path,
    path: &str,
    layout: &EntityAtlas,
    bytes: &[u8],
) -> Vec<(String, Texture)> {
    let atlas = match image::load_from_memory_with_format(bytes, image::ImageFormat::Png) {
        Ok(image) => image.to_rgba8(),
        Err(err) => {
            log::warn!("failed to decode entity texture {path}: {err}");
            return Vec::new();
        }
    };
    let scale = (atlas.width() / layout.size).max(1);
    let side = Config::TEXTURE_SIZE * scale;
    let mut textures = Vec::new();
    for tile in &layout.tiles {
        let [x, y, width, height] = tile.region.map(|v| v * scale);
        if x + width > atlas.width() || y + height > atlas.height() {
            log::warn!("entity texture {path} is too small for {}", tile.key);
            continue;
        }
        let mut canvas = RgbaImage::new(side, side);
        let face = image::imageops::crop_imm(&atlas, x, y, width, height).to_image();
        image::imageops::replace(&mut canvas, &face, 0, 0);
        let mut encoded = Vec::new();
        if let Err(err) = canvas.write_to(&mut Cursor::new(&mut encoded), image::ImageFormat::Png) {
            log::warn!("failed to encode {}: {err}", tile.key);
            continue;
        }
        textures.extend(ingest_texture(
            cache_dir,
            CacheEntry::new(tile.key.clone(), PNG_EXTENSION),
            ImageFormat::Png,
            &encoded,
        ));
    }
    textures
}

pub(crate) fn remove_stale_cache_files(cache_dir: &Path, textures: &HashMap<String, Texture>) {
    let keep: HashSet<&str> = textures.values().map(Texture::file_name).collect();
    remove_stale_files(cache_dir, &keep, &[TEXTURES_MANIFEST_FILE]);
}

pub(crate) fn write_manifest(
    path: &Path,
    textures: &HashMap<String, Texture>,
) -> Result<PathBuf, JarError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut file = File::create(path)?;
    serde_json::to_writer_pretty(&mut file, textures)?;
    file.flush()?;
    file.sync_all()?;
    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};
    use std::io::{Cursor, Write};
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    fn encode_png(color: [u8; 4]) -> Vec<u8> {
        let img = RgbaImage::from_pixel(2, 2, Rgba(color));
        let mut bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "minecraft-nbt-editor-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn match_block_texture_accepts_client_layout() {
        let (entry, format) =
            match_block_texture("assets/minecraft/textures/block/glass.png").unwrap();
        assert_eq!(entry.key, "minecraft:block/glass");
        assert_eq!(entry.file_name, "minecraft/block/glass.png");
        assert_eq!(format, ImageFormat::Png);
        assert!(match_block_texture("assets/minecraft/models/block/glass.json").is_none());
        assert!(match_block_texture("assets/minecraft/textures/item/stick.png").is_none());
        assert!(match_block_texture("assets/minecraft/textures/block/glass.json").is_none());
        let (entry, format) =
            match_block_texture("assets\\minecraft\\textures\\block\\glass.png").unwrap();
        assert_eq!(entry.file_name, "minecraft/block/glass.png");
        assert_eq!(format, ImageFormat::Png);
    }

    #[test]
    fn match_block_texture_keeps_the_namespace_and_folders() {
        let (entry, _) =
            match_block_texture("assets/create/textures/block/palettes/tile.png").unwrap();
        assert_eq!(entry.key, "create:block/palettes/tile");
        assert_eq!(entry.file_name, "create/block/palettes/tile.png");
    }

    #[test]
    fn match_entity_atlas_accepts_only_atlases_the_editor_cuts() {
        let path = |name: &str| match_entity_atlas(name).map(|(path, _)| path);
        assert_eq!(
            path("assets/minecraft/textures/entity/chest/normal_left.png").as_deref(),
            Some("entity/chest/normal_left")
        );
        assert_eq!(
            path("assets/minecraft/textures/entity/player/wide/steve.png").as_deref(),
            Some("entity/player/wide/steve")
        );
        assert!(path("assets/minecraft/textures/entity/creeper/creeper.png").is_some());
        assert!(path("assets/minecraft/textures/entity/skeleton/stray.png").is_none());
        assert!(path("assets/minecraft/textures/entity/conduit/wind.png.mcmeta").is_none());
        assert!(path("assets/minecraft/textures/block/chest.png").is_none());
        // Vanilla's blocks are never drawn from another namespace's atlas.
        assert!(path("assets/create/textures/entity/chest/normal_left.png").is_none());
        assert!(match_block_texture("assets/minecraft/textures/entity/chest/normal.png").is_none());
    }

    #[test]
    fn chest_atlas_is_cut_into_face_tiles() {
        let dir = temp_dir("chest-atlas");
        // Every texel records its own position in the atlas.
        let atlas = RgbaImage::from_fn(64, 64, |x, y| Rgba([x as u8, y as u8, 0, 255]));
        let mut bytes = Vec::new();
        atlas
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();

        let (path, layout) =
            match_entity_atlas("assets/minecraft/textures/entity/chest/normal.png").unwrap();
        let textures: HashMap<String, Texture> = ingest_entity_atlas(&dir, &path, &layout, &bytes)
            .into_iter()
            .collect();
        assert_eq!(textures.len(), 15);
        let record = &textures["minecraft:entity/chest_normal_lid_south"];
        assert_eq!(
            record.file_name(),
            "minecraft/entity/chest_normal_lid_south.png"
        );
        let tile = image::open(dir.join(record.file_name()))
            .unwrap()
            .to_rgba8();
        assert_eq!(tile.dimensions(), (16, 16));
        // The 14x5 face sits at the top-left; the rest is transparent.
        assert_eq!(tile.get_pixel(0, 0).0, [42, 14, 0, 255]);
        assert_eq!(tile.get_pixel(13, 4).0, [55, 18, 0, 255]);
        assert_eq!(tile.get_pixel(14, 0).0[3], 0);
        assert_eq!(tile.get_pixel(0, 5).0[3], 0);

        assert!(ingest_entity_atlas(&dir, &path, &layout, b"not a png").is_empty());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn extract_writes_block_textures_and_skips_other_entries() {
        let dir = temp_dir("jar-extract");
        let jar_path = dir.join("client.jar");
        let cache_dir = dir.join("cache");

        let glass = encode_png([255, 255, 255, 128]);
        let stone = encode_png([128, 128, 128, 255]);

        {
            let file = File::create(&jar_path).unwrap();
            let mut zip = ZipWriter::new(file);
            let options =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            zip.start_file("assets/minecraft/textures/block/glass.png", options)
                .unwrap();
            zip.write_all(&glass).unwrap();
            zip.start_file("assets/minecraft/textures/block/stone.png", options)
                .unwrap();
            zip.write_all(&stone).unwrap();
            zip.start_file("assets/minecraft/models/block/glass.json", options)
                .unwrap();
            zip.write_all(b"{}").unwrap();
            zip.start_file("assets/minecraft/textures/item/stick.png", options)
                .unwrap();
            zip.write_all(&stone).unwrap();
            zip.finish().unwrap();
        }

        fs::create_dir_all(&cache_dir).unwrap();
        fs::write(cache_dir.join("leftover.png"), b"stale").unwrap();

        let textures = extract_from_jar(&jar_path, &cache_dir).unwrap();
        assert_eq!(textures.len(), 2);
        assert!(textures["minecraft:block/glass"].has_alpha());
        assert!(!textures["minecraft:block/stone"].has_alpha());
        assert_eq!(
            textures["minecraft:block/glass"].file_name(),
            "minecraft/block/glass.png"
        );
        assert!(cache_dir.join("minecraft/block/glass.png").is_file());
        assert!(cache_dir.join("minecraft/block/stone.png").is_file());
        assert!(!cache_dir.join("minecraft/item").exists());
        assert!(!cache_dir.join("minecraft/block/glass.json").exists());
        assert!(!cache_dir.join("leftover.png").exists());

        fs::remove_dir_all(dir).ok();
    }
}
