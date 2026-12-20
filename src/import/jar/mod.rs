//! Importing textures, block models and blockstates from a Minecraft client jar.

pub(crate) mod models;
pub(crate) mod textures;

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use crate::block_models::{BlockDefinition, BlockModel};
use crate::resource_id::cache_file;
use crate::textures::Texture;

use self::models::{
    fill_elements_from, ingest_blockstate, ingest_model, match_block_model, match_blockstate,
    remove_stale_cache_files, write_blockstates_manifest, write_manifest as write_models_manifest,
};

/// Characters a namespace or a path segment may not hold: they would name
/// something other than a file inside the cache directory.
const UNSAFE_PATH_CHARS: [char; 8] = ['\\', ':', '*', '?', '"', '<', '>', '|'];

/// A jar entry `assets/{namespace}/{kind}/{path}.{extension}`, taken apart.
/// `path` may run through folders.
pub(crate) struct AssetPath {
    pub namespace: String,
    pub path: String,
    pub extension: String,
}

impl AssetPath {
    /// Takes `entry_name` apart when it is an asset of `kind` (`models`,
    /// `textures`, `blockstates`). `None` for any other entry, and for one
    /// whose namespace or path could not be a file inside a cache directory.
    pub(crate) fn parse(entry_name: &str, kind: &str) -> Option<Self> {
        let name = entry_name.replace('\\', "/");
        let mut parts = name.splitn(4, '/');
        let (assets, namespace, found, rest) =
            (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        if assets != "assets" || found != kind {
            return None;
        }
        let safe = |segment: &str| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && !segment.contains(UNSAFE_PATH_CHARS)
                && !segment.contains(char::is_control)
        };
        if !safe(namespace) || !rest.split('/').all(safe) {
            return None;
        }
        let (path, extension) = rest.rsplit_once('.')?;
        if path.is_empty() || path.ends_with('/') || extension.contains('/') {
            return None;
        }
        Some(Self {
            namespace: namespace.to_owned(),
            path: path.to_owned(),
            extension: extension.to_owned(),
        })
    }

    /// Whether the asset is inside the folder `dir` of its kind, at any
    /// depth.
    pub(crate) fn is_in(&self, dir: &str) -> bool {
        self.path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
    }

    /// The resource id of the asset: `{namespace}:{path}`.
    pub(crate) fn id(&self) -> String {
        format!("{}:{}", self.namespace, self.path)
    }

    /// The asset as a cache entry: keyed by its id, in the folders its id
    /// names, under its own extension.
    pub(crate) fn cache_entry(&self) -> CacheEntry {
        CacheEntry::new(self.id(), &self.extension)
    }
}

/// A file to keep in a cache directory: the library key it is kept under,
/// and its path inside the directory, with forward slashes.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CacheEntry {
    pub key: String,
    pub file_name: String,
}

impl CacheEntry {
    /// The entry of the resource `key`, whose file has `extension`.
    pub(crate) fn new(key: String, extension: &str) -> Self {
        let file_name = cache_file(&key, extension);
        Self { key, file_name }
    }
}

/// Writes `bytes` to `file_name` inside `cache_dir`, creating the folders on
/// the way when they are not there yet.
pub(crate) fn write_cache_file(cache_dir: &Path, file_name: &str, bytes: &[u8]) -> io::Result<()> {
    let dest = cache_dir.join(file_name);
    match fs::write(&dest, bytes) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&dest, bytes)
        }
        result => result,
    }
}

/// Removes every file under `cache_dir`, at any depth, whose path inside it
/// is not in `keep`, and the folders that leaves empty. The files named in
/// `manifests` are kept when they sit directly in `cache_dir`.
pub(crate) fn remove_stale_files(cache_dir: &Path, keep: &HashSet<&str>, manifests: &[&str]) {
    remove_stale_in(cache_dir, "", keep, manifests);
}

/// [`remove_stale_files`] for the folder `dir`, whose path inside the cache
/// directory is `prefix` (empty, or ending in a slash). Returns whether the
/// folder is left empty.
fn remove_stale_in(dir: &Path, prefix: &str, keep: &HashSet<&str>, manifests: &[&str]) -> bool {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) => {
            log::warn!("could not list cache directory {}: {err}", dir.display());
            return false;
        }
    };
    let mut empty = true;
    for entry in entries {
        let Ok(entry) = entry else {
            empty = false;
            continue;
        };
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            empty = false;
            continue;
        };
        let inside = format!("{prefix}{name}");
        let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_dir {
            if remove_stale_in(&path, &format!("{inside}/"), keep, manifests)
                && fs::remove_dir(&path).is_ok()
            {
                continue;
            }
            empty = false;
            continue;
        }
        if (prefix.is_empty() && manifests.contains(&name)) || keep.contains(inside.as_str()) {
            empty = false;
            continue;
        }
        if let Err(err) = fs::remove_file(&path) {
            log::warn!(
                "failed to remove stale cache file {}: {err}",
                path.display()
            );
            empty = false;
        }
    }
    empty
}
use self::textures::{
    EndPortalSources, ingest_entity_atlas, ingest_texture, match_block_texture, match_entity_atlas,
    remove_stale_cache_files as remove_stale_textures, write_manifest as write_textures_manifest,
};

/// Result of a single pass over a Minecraft client jar.
pub struct ImportedAssets {
    pub textures: HashMap<String, Texture>,
    pub models: HashMap<String, BlockModel>,
    pub definitions: HashMap<String, BlockDefinition>,
}

/// Failure opening a jar, creating the cache, or writing the manifest.
#[derive(Debug)]
pub enum JarError {
    Io(io::Error),
    Zip(zip::result::ZipError),
    Json(serde_json::Error),
}

impl std::fmt::Display for JarError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(err) => write!(f, "{err}"),
            Self::Zip(err) => write!(f, "{err}"),
            Self::Json(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for JarError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Zip(err) => Some(err),
            Self::Json(err) => Some(err),
        }
    }
}

impl From<io::Error> for JarError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<zip::result::ZipError> for JarError {
    fn from(err: zip::result::ZipError) -> Self {
        Self::Zip(err)
    }
}

impl From<serde_json::Error> for JarError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err)
    }
}

/// Opens `jar_path` and yields each file entry's path and bytes.
pub(crate) fn for_each_jar_file(
    jar_path: &Path,
    mut visit: impl FnMut(&str, Vec<u8>),
) -> Result<(), JarError> {
    let file = File::open(jar_path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    for index in 0..archive.len() {
        let Some(name) = archive.name_for_index(index).map(str::to_owned) else {
            continue;
        };
        let mut entry = match archive.by_index(index) {
            Ok(entry) => entry,
            Err(err) => {
                log::warn!("skipping jar entry {index}: {err}");
                continue;
            }
        };
        if !entry.is_file() {
            continue;
        }
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        if let Err(err) = entry.read_to_end(&mut bytes) {
            log::warn!("failed to read {name} from jar: {err}");
            continue;
        }
        drop(entry);
        visit(&name, bytes);
    }
    Ok(())
}

/// Opens the jar once and offers every entry to the texture, model and blockstate matchers.
pub fn import_from_jar(
    jar_path: &Path,
    texture_cache_dir: &Path,
    model_cache_dir: &Path,
    textures_manifest: &Path,
    models_manifest: &Path,
    blockstates_manifest: &Path,
) -> Result<ImportedAssets, JarError> {
    fs::create_dir_all(texture_cache_dir)?;
    fs::create_dir_all(model_cache_dir)?;

    let mut textures = HashMap::new();
    let mut models = HashMap::new();
    let mut has_elements = HashMap::new();
    let mut definitions = HashMap::new();
    let mut end_portal = EndPortalSources::default();

    for_each_jar_file(jar_path, |name, bytes| {
        end_portal.offer(name, &bytes);
        if let Some((entry, format)) = match_block_texture(name)
            && let Some((key, texture)) = ingest_texture(texture_cache_dir, entry, format, &bytes)
        {
            textures.insert(key, texture);
        }
        if let Some((path, atlas)) = match_entity_atlas(name) {
            textures.extend(ingest_entity_atlas(
                texture_cache_dir,
                &path,
                &atlas,
                &bytes,
            ));
        }
        if let Some(entry) = match_block_model(name)
            && let Some((key, model, elements)) = ingest_model(model_cache_dir, entry, &bytes)
        {
            has_elements.insert(key.clone(), elements);
            models.insert(key, model);
        }
        if let Some(block) = match_blockstate(name)
            && let Some((key, definition)) = ingest_blockstate(block, &bytes)
        {
            definitions.insert(key, definition);
        }
    })?;
    textures.extend(end_portal.ingest(texture_cache_dir));

    // Textures are complete after the walk. Write that manifest before model
    // parent-chain work and stale-file scans, which can take a long time.
    write_textures_manifest(textures_manifest, &textures)?;
    remove_stale_textures(texture_cache_dir, &textures);

    write_blockstates_manifest(blockstates_manifest, &definitions)?;

    fill_elements_from(&mut models, &has_elements);
    remove_stale_cache_files(model_cache_dir, &models);
    write_models_manifest(models_manifest, &models)?;

    Ok(ImportedAssets {
        textures,
        models,
        definitions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};
    use std::io::{Cursor, Write};
    use std::path::PathBuf;
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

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

    fn encode_png(color: [u8; 4]) -> Vec<u8> {
        let img = RgbaImage::from_pixel(2, 2, Rgba(color));
        let mut bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn import_from_jar_fills_both_caches_in_one_pass() {
        let dir = temp_dir("jar-import-both");
        let jar_path = dir.join("client.jar");
        let texture_cache = dir.join("textures");
        let model_cache = dir.join("models");
        let textures_manifest = dir.join(crate::constants::TEXTURES_MANIFEST_FILE);
        let models_manifest = dir.join(crate::constants::MODELS_MANIFEST_FILE);
        let blockstates_manifest = dir.join(crate::constants::BLOCKSTATES_MANIFEST_FILE);
        let png = encode_png([10, 20, 30, 255]);

        {
            let file = fs::File::create(&jar_path).unwrap();
            let mut zip = ZipWriter::new(file);
            let options =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            zip.start_file("assets/minecraft/textures/block/stone.png", options)
                .unwrap();
            zip.write_all(&png).unwrap();
            zip.start_file("assets/minecraft/models/block/stone.json", options)
                .unwrap();
            zip.write_all(
                br#"{"parent":"minecraft:block/cube_all","textures":{"all":"minecraft:block/stone"}}"#,
            )
            .unwrap();
            zip.start_file("assets/minecraft/blockstates/stone.json", options)
                .unwrap();
            zip.write_all(br#"{"variants":{"":{"model":"minecraft:block/stone"}}}"#)
                .unwrap();
            zip.start_file("assets/minecraft/models/block/cube.json", options)
                .unwrap();
            zip.write_all(
                br##"{"elements":[{"from":[0,0,0],"to":[16,16,16],"faces":{"up":{"texture":"#up"}}}]}"##,
            )
            .unwrap();
            zip.finish().unwrap();
        }

        let imported = import_from_jar(
            &jar_path,
            &texture_cache,
            &model_cache,
            &textures_manifest,
            &models_manifest,
            &blockstates_manifest,
        )
        .unwrap();
        assert_eq!(imported.textures.len(), 1);
        assert!(imported.textures.contains_key("minecraft:block/stone"));
        assert_eq!(imported.models.len(), 2);
        assert_eq!(
            imported.models["minecraft:block/stone"].parent(),
            Some("minecraft:block/cube_all")
        );
        assert_eq!(
            imported.models["minecraft:block/cube"].elements_from(),
            Some("minecraft:block/cube")
        );
        assert!(texture_cache.join("minecraft/block/stone.png").is_file());
        assert!(model_cache.join("minecraft/block/stone.json").is_file());
        assert!(textures_manifest.is_file());
        assert!(models_manifest.is_file());
        assert_eq!(imported.definitions.len(), 1);
        assert!(imported.definitions.contains_key("minecraft:stone"));
        assert!(blockstates_manifest.is_file());

        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn import_from_jar_bakes_the_end_portal_surface() {
        let dir = temp_dir("jar-import-end-portal");
        let jar_path = dir.join("client.jar");
        let texture_cache = dir.join("textures");
        let png = encode_png([10, 20, 30, 255]);
        {
            let file = fs::File::create(&jar_path).unwrap();
            let mut zip = ZipWriter::new(file);
            let options =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            for path in [
                crate::constants::END_PORTAL_STARS_TEXTURE,
                crate::constants::END_PORTAL_SKY_TEXTURE,
            ] {
                zip.start_file(format!("assets/minecraft/textures/{path}.png"), options)
                    .unwrap();
                zip.write_all(&png).unwrap();
            }
            zip.finish().unwrap();
        }

        let imported = import_from_jar(
            &jar_path,
            &texture_cache,
            &dir.join("models"),
            &dir.join(crate::constants::TEXTURES_MANIFEST_FILE),
            &dir.join(crate::constants::MODELS_MANIFEST_FILE),
            &dir.join(crate::constants::BLOCKSTATES_MANIFEST_FILE),
        )
        .unwrap();
        let surface = crate::constants::END_PORTAL_SURFACE_TEXTURE;
        assert_eq!(imported.textures.len(), 1);
        assert!(imported.textures.contains_key(surface));
        assert!(texture_cache.join(cache_file(surface, "png")).is_file());

        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn import_from_jar_replaces_previous_cache() {
        let dir = temp_dir("jar-import-replace");
        let jar_path = dir.join("client.jar");
        let texture_cache = dir.join("textures");
        let model_cache = dir.join("models");
        let textures_manifest = dir.join(crate::constants::TEXTURES_MANIFEST_FILE);
        let models_manifest = dir.join(crate::constants::MODELS_MANIFEST_FILE);
        let blockstates_manifest = dir.join(crate::constants::BLOCKSTATES_MANIFEST_FILE);
        let png = encode_png([10, 20, 30, 255]);

        fs::create_dir_all(&texture_cache).unwrap();
        fs::create_dir_all(&model_cache).unwrap();
        // A file of a cache from before the folders, one in a folder still
        // in use, and one in a folder nothing is left in.
        let stale_textures = [
            "leftover.png",
            "minecraft/block/leftover.png",
            "gone/block/leftover.png",
        ];
        for stale in stale_textures {
            let path = texture_cache.join(stale);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"stale").unwrap();
        }
        fs::write(model_cache.join("leftover.json"), b"stale").unwrap();
        fs::write(
            &textures_manifest,
            r#"{"leftover":{"file_name":"leftover.png","format":"png","has_alpha":false}}"#,
        )
        .unwrap();
        fs::write(
            &models_manifest,
            r#"{"leftover":{"file_name":"leftover.json","parent":null,"textures":{},"elements_from":null}}"#,
        )
        .unwrap();

        {
            let file = fs::File::create(&jar_path).unwrap();
            let mut zip = ZipWriter::new(file);
            let options =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            zip.start_file("assets/minecraft/textures/block/stone.png", options)
                .unwrap();
            zip.write_all(&png).unwrap();
            zip.start_file("assets/minecraft/models/block/stone.json", options)
                .unwrap();
            zip.write_all(
                br#"{"parent":"minecraft:block/cube_all","textures":{"all":"minecraft:block/stone"}}"#,
            )
            .unwrap();
            zip.finish().unwrap();
        }

        let imported = import_from_jar(
            &jar_path,
            &texture_cache,
            &model_cache,
            &textures_manifest,
            &models_manifest,
            &blockstates_manifest,
        )
        .unwrap();
        assert!(!imported.textures.contains_key("leftover"));
        assert!(!imported.models.contains_key("leftover"));
        for stale in stale_textures {
            assert!(!texture_cache.join(stale).exists(), "{stale}");
        }
        assert!(!texture_cache.join("gone").exists());
        assert!(!model_cache.join("leftover.json").exists());
        assert!(texture_cache.join("minecraft/block/stone.png").is_file());
        assert!(model_cache.join("minecraft/block/stone.json").is_file());

        let textures_json: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&textures_manifest).unwrap()).unwrap();
        assert!(textures_json.get("leftover").is_none());
        assert!(textures_json.get("minecraft:block/stone").is_some());

        let models_json: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&models_manifest).unwrap()).unwrap();
        assert!(models_json.get("leftover").is_none());
        assert!(models_json.get("minecraft:block/stone").is_some());

        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn two_namespaces_keep_files_of_the_same_name_apart() {
        let dir = temp_dir("jar-import-namespaces");
        let jar_path = dir.join("mod.jar");
        let texture_cache = dir.join("textures");
        let model_cache = dir.join("models");
        {
            let file = fs::File::create(&jar_path).unwrap();
            let mut zip = ZipWriter::new(file);
            let options =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            for (namespace, color) in [("minecraft", 10), ("create", 200)] {
                zip.start_file(
                    format!("assets/{namespace}/textures/block/casing.png"),
                    options,
                )
                .unwrap();
                zip.write_all(&encode_png([color, 0, 0, 255])).unwrap();
                zip.start_file(
                    format!("assets/{namespace}/models/block/casing.json"),
                    options,
                )
                .unwrap();
                zip.write_all(br#"{"textures":{"all":"block/casing"}}"#)
                    .unwrap();
                zip.start_file(
                    format!("assets/{namespace}/blockstates/casing.json"),
                    options,
                )
                .unwrap();
                let state =
                    format!(r#"{{"variants":{{"":{{"model":"{namespace}:block/casing"}}}}}}"#);
                zip.write_all(state.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }

        let imported = import_from_jar(
            &jar_path,
            &texture_cache,
            &model_cache,
            &dir.join(crate::constants::TEXTURES_MANIFEST_FILE),
            &dir.join(crate::constants::MODELS_MANIFEST_FILE),
            &dir.join(crate::constants::BLOCKSTATES_MANIFEST_FILE),
        )
        .unwrap();
        assert_eq!(imported.textures.len(), 2);
        assert_eq!(imported.models.len(), 2);
        assert_eq!(imported.definitions.len(), 2);
        for (namespace, color) in [("minecraft", 10), ("create", 200)] {
            let key = format!("{namespace}:block/casing");
            let texture = &imported.textures[&key];
            assert_eq!(texture.file_name(), format!("{namespace}/block/casing.png"));
            let image = image::open(texture_cache.join(texture.file_name()))
                .unwrap()
                .to_rgba8();
            assert_eq!(image.get_pixel(0, 0).0[0], color);
            assert_eq!(
                imported.models[&key].file_name(),
                format!("{namespace}/block/casing.json")
            );
            assert!(
                model_cache
                    .join(imported.models[&key].file_name())
                    .is_file()
            );
            assert!(
                imported
                    .definitions
                    .contains_key(&format!("{namespace}:casing"))
            );
        }
        // A reference without a namespace is to `minecraft`, whichever
        // namespace the model that makes it is in.
        assert_eq!(
            imported.models["create:block/casing"].textures()["all"],
            "minecraft:block/casing"
        );

        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn asset_paths_that_would_leave_the_cache_are_refused() {
        let parse = |name: &str| AssetPath::parse(name, "textures").map(|asset| asset.id());
        assert_eq!(
            parse("assets/create/textures/block/palettes/tile.png").as_deref(),
            Some("create:block/palettes/tile")
        );
        assert_eq!(parse("assets/create/models/block/tile.json"), None);
        assert_eq!(parse("assets/create/textures/block/../../tile.png"), None);
        assert_eq!(parse("assets/../textures/block/tile.png"), None);
        assert_eq!(parse("assets/create/textures/block//tile.png"), None);
        assert_eq!(parse("assets/create/textures/c:/tile.png"), None);
        assert_eq!(parse("assets/create/textures/block/tile"), None);
        assert_eq!(parse("assets/create/textures/block/.png"), None);
    }
}
