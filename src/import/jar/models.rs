use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::block_models::{BlockDefinition, BlockModel};
use crate::constants::{BLOCK_ASSET_DIR, BLOCKSTATES_MANIFEST_FILE, MODELS_MANIFEST_FILE};
use crate::resource_id::resource_id;

use super::{AssetPath, CacheEntry, JarError, remove_stale_files, write_cache_file};

/// Maximum parent-chain length when computing `elements_from`.
const PARENT_CHAIN_LIMIT: usize = 32;

/// Extracts `assets/{namespace}/models/block/**/*.json` into `cache_dir`.
///
/// Each matching entry is written to `{namespace}/block/...`, as in the jar,
/// and keyed by its id (`minecraft:block/stone`). `elements_from` is filled
/// in a second pass after every model has been seen.
pub fn extract_from_jar(
    jar_path: &Path,
    cache_dir: &Path,
) -> Result<HashMap<String, BlockModel>, JarError> {
    fs::create_dir_all(cache_dir)?;
    let file = File::open(jar_path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    let mut models = HashMap::new();
    let mut has_elements = HashMap::new();

    for index in 0..archive.len() {
        let Some(cached) = archive.name_for_index(index).and_then(match_block_model) else {
            continue;
        };
        let file_name = &cached.file_name;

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
            log::warn!("failed to read {file_name} from jar: {err}");
            continue;
        }
        drop(entry);

        if let Some((key, model, elements)) = ingest_model(cache_dir, cached, &bytes) {
            has_elements.insert(key.clone(), elements);
            models.insert(key, model);
        }
    }

    fill_elements_from(&mut models, &has_elements);
    remove_stale_cache_files(cache_dir, &models);
    Ok(models)
}

/// Extracts models, writes the manifest, and returns the new library map.
pub(crate) fn import_into_cache(
    jar_path: &Path,
    cache_dir: &Path,
) -> Result<HashMap<String, BlockModel>, JarError> {
    let models = extract_from_jar(jar_path, cache_dir)?;
    write_manifest(
        &cache_dir.join(crate::constants::MODELS_MANIFEST_FILE),
        &models,
    )?;
    Ok(models)
}

/// Matches `assets/{namespace}/models/block/{path}.json`, at any depth under
/// `block/`: the model `{namespace}:block/{path}`.
pub(crate) fn match_block_model(entry_name: &str) -> Option<CacheEntry> {
    let asset = match_json_asset(entry_name, "models")?;
    asset.is_in(BLOCK_ASSET_DIR).then(|| asset.cache_entry())
}

/// Matches `assets/{namespace}/blockstates/{path}.json` and returns the id of
/// the block it defines, `{namespace}:{path}`.
pub(crate) fn match_blockstate(entry_name: &str) -> Option<String> {
    Some(match_json_asset(entry_name, "blockstates")?.id())
}

/// Matches `assets/{namespace}/{kind}/{path}.json`.
fn match_json_asset(entry_name: &str, kind: &str) -> Option<AssetPath> {
    AssetPath::parse(entry_name, kind).filter(|asset| asset.extension.eq_ignore_ascii_case("json"))
}

/// Parses the blockstate JSON of the block `block` and returns
/// `(block id, definition)`.
pub(crate) fn ingest_blockstate(block: String, bytes: &[u8]) -> Option<(String, BlockDefinition)> {
    match BlockDefinition::from_json(bytes) {
        Ok(definition) => Some((block, definition)),
        Err(err) => {
            log::warn!("failed to parse blockstate {block}: {err}");
            None
        }
    }
}

/// Parses a model JSON, writes it to the cache, and returns `(id, record, has_elements)`.
pub(crate) fn ingest_model(
    cache_dir: &Path,
    entry: CacheEntry,
    bytes: &[u8],
) -> Option<(String, BlockModel, bool)> {
    let CacheEntry { key, file_name } = entry;
    let parsed: ModelHeader = match serde_json::from_slice(bytes) {
        Ok(parsed) => parsed,
        Err(err) => {
            log::warn!("failed to parse model {file_name}: {err}");
            return None;
        }
    };

    if let Err(err) = write_cache_file(cache_dir, &file_name, bytes) {
        log::warn!("failed to write {file_name} to the model cache: {err}");
        return None;
    }

    let has_elements = parsed.has_elements();
    let parent = parsed
        .parent
        .as_deref()
        .filter(|parent| !parent.is_empty())
        .map(resource_id);
    let textures = parsed
        .textures
        .into_iter()
        .map(|(slot, value)| (slot, resource_id(&value)))
        .collect();
    let model = BlockModel::new(file_name, parent, textures, None);
    Some((key, model, has_elements))
}

/// Walks each model's parent chain and records the nearest ancestor that declares `elements`.
pub(crate) fn fill_elements_from(
    models: &mut HashMap<String, BlockModel>,
    has_elements: &HashMap<String, bool>,
) {
    let keys: Vec<String> = models.keys().cloned().collect();
    for key in keys {
        let source = nearest_with_elements(&key, models, has_elements);
        if let Some(model) = models.get_mut(&key) {
            model.set_elements_from(source);
        }
    }
}

fn nearest_with_elements(
    start: &str,
    models: &HashMap<String, BlockModel>,
    has_elements: &HashMap<String, bool>,
) -> Option<String> {
    let mut current = start;
    let mut seen = HashSet::new();
    for _ in 0..PARENT_CHAIN_LIMIT {
        if !seen.insert(current.to_owned()) {
            return None;
        }
        if has_elements.get(current).copied().unwrap_or(false) {
            return Some(current.to_owned());
        }
        current = models.get(current)?.parent()?;
    }
    None
}

pub(crate) fn remove_stale_cache_files(cache_dir: &Path, models: &HashMap<String, BlockModel>) {
    let keep: HashSet<&str> = models.values().map(BlockModel::file_name).collect();
    remove_stale_files(
        cache_dir,
        &keep,
        &[MODELS_MANIFEST_FILE, BLOCKSTATES_MANIFEST_FILE],
    );
}

pub(crate) fn write_manifest(
    path: &Path,
    models: &HashMap<String, BlockModel>,
) -> Result<PathBuf, JarError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut file = File::create(path)?;
    let ordered: BTreeMap<_, _> = models.iter().collect();
    serde_json::to_writer_pretty(&mut file, &ordered)?;
    file.flush()?;
    file.sync_all()?;
    Ok(path.to_path_buf())
}

/// Writes every blockstate definition into one manifest, keyed by block id.
pub(crate) fn write_blockstates_manifest(
    path: &Path,
    definitions: &HashMap<String, BlockDefinition>,
) -> Result<(), JarError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let mut file = File::create(path)?;
    let ordered: BTreeMap<_, _> = definitions.iter().collect();
    serde_json::to_writer(&mut file, &ordered)?;
    file.flush()?;
    file.sync_all()?;
    Ok(())
}

/// Lightweight header used at extraction time so malformed `elements` do not drop the model.
#[derive(serde::Deserialize)]
struct ModelHeader {
    #[serde(default)]
    parent: Option<String>,
    #[serde(default)]
    textures: BTreeMap<String, String>,
    #[serde(default)]
    elements: Option<serde_json::Value>,
}

impl ModelHeader {
    fn has_elements(&self) -> bool {
        match &self.elements {
            Some(serde_json::Value::Array(items)) => !items.is_empty(),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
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

    #[test]
    fn match_block_model_accepts_client_layout() {
        let glass = || CacheEntry {
            key: "minecraft:block/glass".to_owned(),
            file_name: "minecraft/block/glass.json".to_owned(),
        };
        assert_eq!(
            match_block_model("assets/minecraft/models/block/glass.json"),
            Some(glass())
        );
        assert!(match_block_model("assets/minecraft/textures/block/glass.png").is_none());
        assert!(match_block_model("assets/minecraft/models/item/stick.json").is_none());
        assert!(match_block_model("assets/minecraft/models/block.json").is_none());
        assert!(match_block_model("assets/minecraft/models/block/glass.png").is_none());
        assert_eq!(
            match_block_model("assets\\minecraft\\models\\block\\glass.json"),
            Some(glass())
        );
    }

    #[test]
    fn match_block_model_keeps_the_namespace_and_folders() {
        assert_eq!(
            match_block_model("assets/create/models/block/casing/andesite.json"),
            Some(CacheEntry {
                key: "create:block/casing/andesite".to_owned(),
                file_name: "create/block/casing/andesite.json".to_owned(),
            })
        );
        assert_eq!(
            match_blockstate("assets/create/blockstates/andesite_casing.json").as_deref(),
            Some("create:andesite_casing")
        );
        assert!(match_blockstate("assets/create/models/block/casing.json").is_none());
    }

    #[test]
    fn extract_writes_block_models_and_computes_elements_from() {
        let dir = temp_dir("model-jar-extract");
        let jar_path = dir.join("client.jar");
        let cache_dir = dir.join("cache");

        let cube = r##"{
            "elements": [{
                "from": [0, 0, 0],
                "to": [16, 16, 16],
                "faces": { "up": { "texture": "#up" } }
            }]
        }"##;
        let cube_all = r##"{
            "parent": "minecraft:block/cube",
            "textures": {
                "down": "#all", "east": "#all", "north": "#all", "particle": "#all",
                "south": "#all", "up": "#all", "west": "#all"
            }
        }"##;
        let quartz = r#"{
            "parent": "minecraft:block/cube_column",
            "textures": {
                "end": "minecraft:block/quartz_pillar_top",
                "side": "minecraft:block/quartz_pillar"
            }
        }"#;
        let cube_column = r##"{
            "parent": "minecraft:block/cube",
            "textures": { "down": "#end", "up": "#end", "side": "#side" }
        }"##;
        let chest = r#"{
            "textures": { "particle": "minecraft:block/oak_planks" }
        }"#;

        {
            let file = File::create(&jar_path).unwrap();
            let mut zip = ZipWriter::new(file);
            let options =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            zip.start_file("assets/minecraft/models/block/cube.json", options)
                .unwrap();
            zip.write_all(cube.as_bytes()).unwrap();
            zip.start_file("assets/minecraft/models/block/cube_all.json", options)
                .unwrap();
            zip.write_all(cube_all.as_bytes()).unwrap();
            zip.start_file("assets/minecraft/models/block/cube_column.json", options)
                .unwrap();
            zip.write_all(cube_column.as_bytes()).unwrap();
            zip.start_file("assets/minecraft/models/block/quartz_pillar.json", options)
                .unwrap();
            zip.write_all(quartz.as_bytes()).unwrap();
            zip.start_file("assets/minecraft/models/block/chest.json", options)
                .unwrap();
            zip.write_all(chest.as_bytes()).unwrap();
            zip.start_file("assets/minecraft/textures/block/stone.png", options)
                .unwrap();
            zip.write_all(&[0]).unwrap();
            zip.start_file("assets/minecraft/models/block/nested/deep.json", options)
                .unwrap();
            zip.write_all(br#"{"parent": "block/cube_all"}"#).unwrap();
            zip.start_file("assets/minecraft/models/item/skip.json", options)
                .unwrap();
            zip.write_all(b"{}").unwrap();
            zip.finish().unwrap();
        }

        fs::create_dir_all(&cache_dir).unwrap();
        fs::write(cache_dir.join("leftover.json"), b"stale").unwrap();

        let models = extract_from_jar(&jar_path, &cache_dir).unwrap();
        let cube_id = "minecraft:block/cube";
        let model = |stem: &str| &models[&format!("minecraft:block/{stem}")];
        assert_eq!(models.len(), 6);
        assert_eq!(model("cube").elements_from(), Some(cube_id));
        assert_eq!(model("cube").file_name(), "minecraft/block/cube.json");
        assert_eq!(model("cube_all").parent(), Some(cube_id));
        assert_eq!(model("cube_all").elements_from(), Some(cube_id));
        assert_eq!(model("cube_all").textures()["down"], "#all");
        assert_eq!(
            model("quartz_pillar").parent(),
            Some("minecraft:block/cube_column")
        );
        assert_eq!(
            model("quartz_pillar").textures()["end"],
            "minecraft:block/quartz_pillar_top"
        );
        assert_eq!(model("quartz_pillar").elements_from(), Some(cube_id));
        assert_eq!(model("chest").parent(), None);
        assert_eq!(model("chest").elements_from(), None);
        assert_eq!(
            model("chest").textures()["particle"],
            "minecraft:block/oak_planks"
        );
        // A model in a folder under `block/` is kept, folder and all.
        assert_eq!(
            model("nested/deep").file_name(),
            "minecraft/block/nested/deep.json"
        );
        assert_eq!(model("nested/deep").elements_from(), Some(cube_id));
        assert!(cache_dir.join("minecraft/block/nested/deep.json").is_file());
        assert!(cache_dir.join("minecraft/block/cube_all.json").is_file());
        assert!(!cache_dir.join("minecraft/block/stone.png").exists());
        assert!(!cache_dir.join("minecraft/item").exists());
        assert!(!cache_dir.join("leftover.json").exists());

        fs::remove_dir_all(dir).ok();
    }
}
