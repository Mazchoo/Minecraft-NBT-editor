use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use crate::config::Config;
use crate::custom_block_keys::CustomBlockKey;
use crate::import::jar::JarError;
use crate::import::jar::models::import_into_cache;
use crate::import::jar::tags::{self, BlockTags};
use crate::models::has_sign_structure::has_hanging_sign_structure;
use crate::models::has_wall_sign_structure::has_wall_hanging_sign_structure;
use crate::models::{Face, StateRotation};
use crate::resource_id::{block_asset, block_of_asset, resource_id, split, vanilla_block_asset};
use crate::variants_constants::{AXIS_PROPERTY, FACING_PROPERTY, TURN_PROPERTY};

use super::block_definition::{AppliedModel, BlockDefinition};
use super::block_model::BlockModel;
use super::model_json::{ModelElement, ModelFace, ModelFile, ModelRotation};

/// Guards against parent cycles in a modified jar.
const PARENT_CHAIN_LIMIT: usize = 32;

/// In-memory dictionary of cached block models, backed by the cache manifest.
pub struct ModelLibrary {
    cache_dir: PathBuf,
    manifest_path: PathBuf,
    models: HashMap<String, BlockModel>,
    /// Sorted cache keys, rebuilt whenever the dictionary is replaced.
    names: Vec<String>,
    /// Last observed mtime of [`Self::manifest_path`]. `None` if the file is missing.
    manifest_mtime: Option<SystemTime>,
    definitions_path: PathBuf,
    /// Blockstate definitions by block id.
    definitions: HashMap<String, BlockDefinition>,
    /// Sorted block ids for the picker, rebuilt with the dictionaries.
    block_names: Vec<String>,
    /// Last observed mtime of [`Self::definitions_path`].
    definitions_mtime: Option<SystemTime>,
    /// What each block tag lists, as the jars wrote it.
    tags: BlockTags,
    /// Every tag each block is in, by block id, worked out from `tags`.
    block_tags: BTreeMap<String, BTreeSet<String>>,
    resolved: RefCell<HashMap<ResolveKey, Arc<ResolvedBlock>>>,
    /// Parsed geometry of the model files read so far, by model id. Filled
    /// ahead of use by [`Self::apply_preloaded`], so that resolving a block
    /// does not wait on the disk.
    geometry: RefCell<HashMap<String, Arc<Vec<ModelElement>>>>,
}

/// Geometry of model files parsed off the UI thread by
/// [`ModelLibrary::parse_geometry`].
pub struct ModelFiles(Vec<(String, Arc<Vec<ModelElement>>)>);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ResolveKey {
    name: String,
    properties: BTreeMap<String, String>,
}

/// One palette entry after parent-chain merge and texture binding.
#[derive(Debug, Clone)]
#[allow(dead_code)] // consumed by `Block::from_resolved` once the viewport draws blocks
pub struct ResolvedBlock {
    pub properties: BTreeMap<String, String>,
    /// The block tags the block is in, which tell what kind of block it is
    /// when its model does not.
    pub tags: BTreeSet<String>,
    /// Id of the immediate parent model, used to classify
    /// [`crate::models::BlockType`].
    pub parent_stem: Option<String>,
    /// The chain's `particle` texture, if the merged dictionary has one.
    pub particle_texture: Option<String>,
    /// The chain block's texture, set only for hanging signs, which draw chains
    /// their own model does not describe.
    pub chain_texture: Option<String>,
    /// True when the block's definition does not orient it by `axis` or
    /// `facing`, so those properties turn it by the fixed table instead.
    pub property_rotation: bool,
    pub parts: Vec<ResolvedPart>,
}

/// Geometry and orientation for one model that makes up a block.
#[derive(Debug, Clone)]
#[allow(dead_code)] // consumed by `Block::from_resolved` once the viewport draws blocks
pub struct ResolvedPart {
    /// Id of the model this part resolved to.
    pub model: String,
    pub elements: Vec<ResolvedElement>,
    /// True when the chain has no geometry (block-entity placeholder).
    pub block_entity: bool,
    /// Rotation the blockstate gives this model, in degrees.
    pub x: u16,
    pub y: u16,
    pub uvlock: bool,
}

/// An element whose face textures are already `TextureLibrary` keys (or empty).
#[derive(Debug, Clone)]
#[allow(dead_code)] // consumed by `Block::from_resolved` once the viewport draws blocks
pub struct ResolvedElement {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub rotation: Option<ModelRotation>,
    pub faces: BTreeMap<String, ResolvedFace>,
    pub shade: bool,
}

#[derive(Debug, Clone)]
#[allow(dead_code)] // consumed by `Block::from_resolved` once the viewport draws blocks
pub struct ResolvedFace {
    /// `TextureLibrary` key, or `None` if the slot did not resolve.
    pub texture: Option<String>,
    pub uv: Option<[f32; 4]>,
    pub rotation: Option<u32>,
    pub cullface: Option<String>,
    pub tintindex: Option<i32>,
}

impl ModelLibrary {
    /// Loads the cache manifest if present. Missing or invalid manifests start empty.
    pub fn load() -> Self {
        Self::from_paths(
            Config::model_cache_dir().to_path_buf(),
            Config::models_manifest_path(),
            Config::blockstates_manifest_path(),
            &Config::block_tags_manifest_path(),
        )
    }

    fn from_paths(
        cache_dir: PathBuf,
        manifest_path: PathBuf,
        definitions_path: PathBuf,
        tags_path: &Path,
    ) -> Self {
        let tags = tags::load_manifest(tags_path);
        let block_tags = tags::tags_of_blocks(&tags);
        let models = load_manifest(&manifest_path);
        let names = sorted_names(&models);
        let manifest_mtime = file_mtime(&manifest_path);
        let definitions = try_load_definitions(&definitions_path).unwrap_or_default();
        let definitions_mtime = file_mtime(&definitions_path);
        let mut library = Self {
            cache_dir,
            manifest_path,
            models,
            names,
            manifest_mtime,
            definitions_path,
            definitions,
            block_names: Vec::new(),
            definitions_mtime,
            tags,
            block_tags,
            resolved: RefCell::new(HashMap::new()),
            geometry: RefCell::new(HashMap::new()),
        };
        library.rebuild_block_names();
        library
    }

    #[cfg(test)]
    pub(crate) fn from_cache_dir(cache_dir: impl Into<PathBuf>) -> Self {
        let cache_dir = cache_dir.into();
        let manifest_path = cache_dir.join(crate::constants::MODELS_MANIFEST_FILE);
        let definitions_path = cache_dir.join(crate::constants::BLOCKSTATES_MANIFEST_FILE);
        let tags_path = cache_dir.join(crate::constants::BLOCK_TAGS_MANIFEST_FILE);
        Self::from_paths(cache_dir, manifest_path, definitions_path, &tags_path)
    }

    /// Extracts block models from a Minecraft client jar into the cache and rewrites the manifest.
    #[allow(dead_code)]
    pub fn import_jar(&mut self, jar_path: &Path) -> Result<usize, JarError> {
        let models = import_into_cache(jar_path, &self.cache_dir)?;
        let count = models.len();
        self.replace_models(models);
        self.manifest_mtime = file_mtime(&self.manifest_path);
        Ok(count)
    }

    pub(crate) fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Every model record and blockstate definition, by key, and what each
    /// block tag lists: what an import layered onto the cache starts from.
    pub(crate) fn records(
        &self,
    ) -> (
        &HashMap<String, BlockModel>,
        &HashMap<String, BlockDefinition>,
        &BlockTags,
    ) {
        (&self.models, &self.definitions, &self.tags)
    }

    pub(crate) fn apply_import(
        &mut self,
        models: HashMap<String, BlockModel>,
        definitions: HashMap<String, BlockDefinition>,
        tags: BlockTags,
    ) {
        self.block_tags = tags::tags_of_blocks(&tags);
        self.tags = tags;
        self.replace_models(models);
        self.manifest_mtime = file_mtime(&self.manifest_path);
        self.replace_definitions(definitions);
        self.definitions_mtime = file_mtime(&self.definitions_path);
    }

    /// Every model file that holds geometry, by model id: the files read
    /// ahead of use and handed to [`Self::parse_geometry`].
    pub fn geometry_files(&self) -> Vec<(String, PathBuf)> {
        let stems: HashSet<&str> = self
            .models
            .values()
            .filter_map(BlockModel::elements_from)
            .collect();
        stems
            .into_iter()
            .filter_map(|stem| {
                let record = self.models.get(stem)?;
                Some((stem.to_owned(), self.cache_dir.join(record.file_name())))
            })
            .collect()
    }

    /// Parses the bytes of model files (those of [`Self::geometry_files`]),
    /// by model id. Meant for a worker thread. A file that cannot be
    /// parsed is left out, and is read again, and reported, when a block
    /// first needs it.
    pub fn parse_geometry(files: &[(String, Vec<u8>)]) -> ModelFiles {
        ModelFiles(
            files
                .iter()
                .filter_map(|(stem, bytes)| {
                    let file: ModelFile = serde_json::from_slice(bytes).ok()?;
                    Some((stem.clone(), Arc::new(file.elements)))
                })
                .collect(),
        )
    }

    /// Keeps geometry parsed by [`Self::parse_geometry`]. Must not be
    /// given files listed before the models were last replaced.
    pub fn apply_preloaded(&mut self, files: ModelFiles) {
        let mut geometry = self.geometry.borrow_mut();
        for (stem, elements) in files.0 {
            geometry.entry(stem).or_insert(elements);
        }
    }

    /// The manifest files [`Self::reload_if_changed`] reads.
    pub fn manifest_paths(&self) -> Vec<PathBuf> {
        vec![self.manifest_path.clone(), self.definitions_path.clone()]
    }

    /// Reloads the dictionaries when `_models.cache.json` or
    /// `_blockstates.cache.json` appears, disappears, or is rewritten.
    ///
    /// A parse or I/O error leaves the current dictionary in place so a partial write
    /// (for example during jar import) does not empty the sidebar.
    pub fn reload_if_changed(&mut self) -> bool {
        let models_changed = self.reload_models_if_changed();
        let definitions_changed = self.reload_definitions_if_changed();
        models_changed || definitions_changed
    }

    fn reload_definitions_if_changed(&mut self) -> bool {
        let mtime = file_mtime(&self.definitions_path);
        if mtime == self.definitions_mtime {
            return false;
        }
        let definitions = match try_load_definitions(&self.definitions_path) {
            Ok(definitions) => definitions,
            Err(ManifestError::NotFound) => HashMap::new(),
            Err(ManifestError::Failed) => return false,
        };
        self.definitions_mtime = mtime;
        self.replace_definitions(definitions);
        true
    }

    fn reload_models_if_changed(&mut self) -> bool {
        let mtime = file_mtime(&self.manifest_path);
        if mtime == self.manifest_mtime {
            return false;
        }
        match try_load_manifest(&self.manifest_path) {
            Ok(models) => {
                self.manifest_mtime = mtime;
                self.replace_models(models);
                true
            }
            Err(ManifestError::NotFound) => {
                self.manifest_mtime = None;
                self.replace_models(HashMap::new());
                true
            }
            Err(ManifestError::Failed) => false,
        }
    }

    /// Block ids for the picker, one per block whatever its variants,
    /// sorted by the name the picker lists them under: the id without its
    /// namespace. A cache imported before blockstates were kept has no
    /// definitions and lists the blocks its models are named after instead.
    pub fn block_names(&self) -> &[String] {
        &self.block_names
    }

    #[cfg(test)]
    pub fn get_record(&self, key: &str) -> Option<&BlockModel> {
        self.models.get(key)
    }

    /// True when models are cached but blockstates are not: the cache was
    /// imported before blockstates were kept, and the jar must be set again
    /// for blocks to find their models by name.
    pub fn needs_reimport(&self) -> bool {
        self.definitions.is_empty() && !self.models.is_empty()
    }

    /// Whether `block`, a block id, is one of [`Self::block_names`].
    pub fn has_block(&self, block: &str) -> bool {
        if self.definitions.is_empty() {
            self.models.contains_key(&block_asset(block))
        } else {
            self.definitions.contains_key(block)
        }
    }

    /// Every state `block`, a block id, can be placed in, as property maps, and the index
    /// of the one a newly picked block starts in. A block without a
    /// definition has only its default state. Properties the editor's own
    /// geometry reads and the definition does not list
    /// ([`CustomBlockKey::unlisted_properties`]) multiply the states.
    pub fn variants(&self, block: &str) -> (Vec<BTreeMap<String, String>>, usize) {
        let definition = self.definitions.get(block);
        let (mut variants, mut start) = match definition {
            Some(definition) => {
                let variants = definition.variants(Config::MAX_BLOCK_VARIANTS);
                let start = definition.default_variant(&variants);
                (variants, start)
            }
            None => (Vec::new(), 0),
        };
        if variants.is_empty() {
            variants.push(BTreeMap::new());
        }
        let unlisted =
            CustomBlockKey::from_name(block).map_or(&[][..], |key| key.unlisted_properties());
        for &(property, values) in unlisted {
            if definition.is_some_and(|definition| definition.mentions(property)) {
                continue;
            }
            start *= values.len();
            variants = variants
                .iter()
                .flat_map(|base| {
                    values.iter().map(move |value| {
                        let mut next = base.clone();
                        next.insert(property.to_owned(), (*value).to_owned());
                        next
                    })
                })
                .take(Config::MAX_BLOCK_VARIANTS)
                .collect();
        }
        let start = start.min(variants.len() - 1);
        (variants, start)
    }

    /// Whether the block `name` has a blockstate definition.
    pub fn is_defined(&self, name: &str) -> bool {
        self.definitions.contains_key(&resource_id(name))
    }

    /// The [`Self::variants`] of the block `name`.
    pub fn states(&self, name: &str) -> Vec<BTreeMap<String, String>> {
        self.variants(&resource_id(name)).0
    }

    /// The properties of the state after the one with `properties` in the
    /// [`Self::variants`] of block `name`, wrapping. Properties the variants
    /// do not list are kept. A state that matches no variant goes to the
    /// first. `None` when the block has no other state.
    pub fn next_variant(
        &self,
        name: &str,
        properties: &BTreeMap<String, String>,
    ) -> Option<BTreeMap<String, String>> {
        self.stepped_variant(name, properties, false)
    }

    /// As [`Self::next_variant`], but the state before: the cycle run
    /// backwards. A state that matches no variant goes to the last.
    pub fn previous_variant(
        &self,
        name: &str,
        properties: &BTreeMap<String, String>,
    ) -> Option<BTreeMap<String, String>> {
        self.stepped_variant(name, properties, true)
    }

    fn stepped_variant(
        &self,
        name: &str,
        properties: &BTreeMap<String, String>,
        backwards: bool,
    ) -> Option<BTreeMap<String, String>> {
        let (variants, _) = self.variants(&resource_id(name));
        let matches = |variant: &BTreeMap<String, String>| {
            variant
                .iter()
                .all(|(name, value)| properties.get(name) == Some(value))
        };
        let last = variants.len() - 1;
        let next = match (variants.iter().position(matches), backwards) {
            (Some(current), false) => (current + 1) % variants.len(),
            (Some(current), true) => current.checked_sub(1).unwrap_or(last),
            (None, false) => 0,
            (None, true) => last,
        };
        let mut out = properties.clone();
        out.extend(
            variants[next]
                .iter()
                .map(|(name, value)| (name.clone(), value.clone())),
        );
        (out != *properties).then_some(out)
    }

    pub fn len(&self) -> usize {
        self.models.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.models.is_empty()
    }

    fn replace_models(&mut self, models: HashMap<String, BlockModel>) {
        self.models = models;
        self.names = sorted_names(&self.models);
        self.rebuild_block_names();
        self.resolved.borrow_mut().clear();
        self.geometry.borrow_mut().clear();
    }

    fn replace_definitions(&mut self, definitions: HashMap<String, BlockDefinition>) {
        self.definitions = definitions;
        self.rebuild_block_names();
        self.resolved.borrow_mut().clear();
    }

    fn rebuild_block_names(&mut self) {
        let mut names: Vec<String> = if self.definitions.is_empty() {
            self.names
                .iter()
                .filter_map(|model| block_of_asset(model))
                .collect()
        } else {
            self.definitions.keys().cloned().collect()
        };
        // Blocks of the same name stay in the order of their namespaces.
        names.sort_by(|a, b| {
            let ((a_namespace, a_path), (b_namespace, b_path)) = (split(a), split(b));
            (a_path, a_namespace).cmp(&(b_path, b_namespace))
        });
        self.block_names = names;
    }

    /// Resolves one NBT palette entry into geometry. Always returns a usable block;
    /// unknown names and broken chains fall back to a full cube with a missing texture.
    #[allow(dead_code)] // consumed by `Block::from_resolved` once the viewport draws blocks
    pub fn resolve(&self, name: &str, properties: &BTreeMap<String, String>) -> Arc<ResolvedBlock> {
        let key = ResolveKey {
            name: name.to_owned(),
            properties: properties.clone(),
        };
        if let Some(cached) = self.resolved.borrow().get(&key) {
            return Arc::clone(cached);
        }
        let resolved = Arc::new(self.resolve_uncached(name, properties));
        self.resolved
            .borrow_mut()
            .insert(key, Arc::clone(&resolved));
        resolved
    }

    fn resolve_uncached(&self, name: &str, properties: &BTreeMap<String, String>) -> ResolvedBlock {
        let id = resource_id(name);
        // A `facing` the block has no variant for is drawn from one it has,
        // turned to face the way the state says.
        let stood_in = self
            .definitions
            .get(&id)
            .and_then(|definition| stand_in(definition, properties));
        let properties = stood_in.as_ref().unwrap_or(properties);
        let (applied, property_rotation): (Vec<AppliedModel>, bool) =
            match self.definitions.get(&id) {
                Some(definition) => (
                    definition.select(properties).into_iter().cloned().collect(),
                    !definition.mentions(AXIS_PROPERTY) && !definition.mentions(FACING_PROPERTY),
                ),
                None => (
                    vec![AppliedModel::unrotated(self.undefined_model(&id))],
                    true,
                ),
            };

        let tags = self.block_tags.get(&id).cloned().unwrap_or_default();
        let hanging_sign =
            has_hanging_sign_structure(&tags) || has_wall_hanging_sign_structure(&tags);
        let mut block = ResolvedBlock {
            properties: properties.clone(),
            tags,
            parent_stem: None,
            particle_texture: None,
            chain_texture: None,
            property_rotation,
            parts: Vec::with_capacity(applied.len()),
        };
        for (index, model) in applied.iter().enumerate() {
            let (part, parent_stem, particle_texture) = self.resolve_part(model);
            if index == 0 {
                block.particle_texture = particle_texture;
                // Only a block made of one model can take a full-cube fast path.
                if applied.len() == 1 {
                    block.parent_stem = parent_stem;
                }
            }
            block.parts.push(part);
        }
        if hanging_sign && block.parts.first().is_some_and(|part| part.block_entity) {
            block.chain_texture = self.chain_texture();
        }
        block
    }

    /// Model for the block `block` when it has no blockstate definition:
    /// the model of the same name. Wall signs and banners have none of
    /// their own and share the standing sign's model and the one `banner`
    /// model.
    fn undefined_model(&self, block: &str) -> String {
        let own = block_asset(block);
        match shared_model(block) {
            Some(shared) if !self.models.contains_key(&own) => shared,
            _ => own,
        }
    }

    /// Resolves one model a blockstate applies. Returns the part with the
    /// model's parent stem and `particle` texture. An unknown model or a
    /// broken chain gives a full cube with the missing texture.
    fn resolve_part(
        &self,
        applied: &AppliedModel,
    ) -> (ResolvedPart, Option<String>, Option<String>) {
        let stem = applied.model.as_str();
        let part = |elements, block_entity| ResolvedPart {
            model: stem.to_owned(),
            elements,
            block_entity,
            x: applied.x,
            y: applied.y,
            uvlock: applied.uvlock,
        };
        let Some(record) = self.models.get(stem) else {
            log::warn!("model `{stem}` is not in the library; using fallback cube");
            return (fallback_part(), None, None);
        };
        let Some(merged) = self.merge_textures(stem) else {
            log::warn!("model `{stem}` parent chain exceeded depth limit; using fallback cube");
            return (fallback_part(), None, None);
        };
        let particle_texture = merged.get("particle").cloned();
        let parent_stem = record.parent().map(str::to_owned);

        let Some(elements_from) = record.elements_from() else {
            return (part(Vec::new(), true), parent_stem, particle_texture);
        };
        match self.read_and_bind_elements(elements_from, &merged) {
            Ok(elements) => (part(elements, false), parent_stem, particle_texture),
            Err(err) => {
                log::warn!(
                    "model `{stem}` geometry from `{elements_from}` could not be read: {err}; using fallback cube"
                );
                (fallback_part(), None, None)
            }
        }
    }

    /// Texture of the chain block, whose model is `chain` before 1.21.9 and
    /// `iron_chain` after.
    fn chain_texture(&self) -> Option<String> {
        [CustomBlockKey::Chain, CustomBlockKey::IronChain]
            .into_iter()
            .find_map(|chain| {
                self.merge_textures(&vanilla_block_asset(chain.key()))?
                    .remove("particle")
            })
    }

    /// Child-first texture merge. Returns `None` when the parent chain exceeds the depth cap.
    fn merge_textures(&self, stem: &str) -> Option<BTreeMap<String, String>> {
        let mut chain = Vec::new();
        let mut current = Some(stem);
        let mut seen = HashSet::new();
        for _ in 0..PARENT_CHAIN_LIMIT {
            let Some(key) = current else {
                return Some(collapse_slots(merge_chain(&chain)));
            };
            if !seen.insert(key.to_owned()) {
                log::warn!("model `{stem}` has a parent cycle");
                return None;
            }
            let Some(model) = self.models.get(key) else {
                return Some(collapse_slots(merge_chain(&chain)));
            };
            chain.push(model);
            current = model.parent();
        }
        if current.is_some() {
            None
        } else {
            Some(collapse_slots(merge_chain(&chain)))
        }
    }

    fn read_and_bind_elements(
        &self,
        elements_from: &str,
        merged: &BTreeMap<String, String>,
    ) -> Result<Vec<ResolvedElement>, String> {
        let elements = self.elements_of(elements_from)?;
        Ok(elements
            .iter()
            .map(|element| bind_element(element.clone(), merged))
            .collect())
    }

    /// Geometry of the model `stem`, read from its file the first time
    /// unless it was preloaded.
    fn elements_of(&self, stem: &str) -> Result<Arc<Vec<ModelElement>>, String> {
        if let Some(cached) = self.geometry.borrow().get(stem) {
            return Ok(Arc::clone(cached));
        }
        let record = self
            .models
            .get(stem)
            .ok_or_else(|| format!("`{stem}` is not in the library"))?;
        let elements = Arc::new(read_elements(&self.cache_dir.join(record.file_name()))?);
        self.geometry
            .borrow_mut()
            .insert(stem.to_owned(), Arc::clone(&elements));
        Ok(elements)
    }
}

/// The elements of the model JSON at `path`.
fn read_elements(path: &Path) -> Result<Vec<ModelElement>, String> {
    let text = fs::read_to_string(path).map_err(|err| err.to_string())?;
    let file: ModelFile = serde_json::from_str(&text).map_err(|err| err.to_string())?;
    Ok(file.elements)
}

/// `properties` rewritten so the block has a variant for them, when it has
/// none for their `facing` ([`BlockDefinition::stand_in_facing`]): the
/// `facing` it stands in with, and a free turn ([`TURN_PROPERTY`]) from that
/// direction to the one given, before any free turn the state already has.
fn stand_in(
    definition: &BlockDefinition,
    properties: &BTreeMap<String, String>,
) -> Option<BTreeMap<String, String>> {
    let drawn = definition.stand_in_facing(properties)?;
    let given = Face::from_name(properties.get(FACING_PROPERTY)?)?;
    let turn = StateRotation::between(Face::from_name(drawn)?, given)
        .then(StateRotation::from_turn_property(properties));
    let mut out = properties.clone();
    out.insert(FACING_PROPERTY.to_owned(), drawn.to_owned());
    out.insert(TURN_PROPERTY.to_owned(), turn.turn_value());
    Some(out)
}

/// Id of the model the vanilla block `block` borrows from another. A
/// wall-mounted sign shares its free-standing counterpart's: `oak_wall_sign`
/// -> `oak_sign`, `oak_wall_hanging_sign` -> `oak_hanging_sign`. All banners
/// share one: `red_banner` and `red_wall_banner` -> `banner`.
fn shared_model(block: &str) -> Option<String> {
    let key = CustomBlockKey::from_name(block)?;
    let member = key.member(block)?;
    let shared = match key {
        CustomBlockKey::WallHangingSign => CustomBlockKey::HangingSign.of_member(member),
        CustomBlockKey::WallSign => CustomBlockKey::Sign.of_member(member),
        CustomBlockKey::WallBanner | CustomBlockKey::Banner => {
            CustomBlockKey::Banner.key().to_owned()
        }
        _ => return None,
    };
    Some(vanilla_block_asset(&shared))
}

fn merge_chain(chain: &[&BlockModel]) -> BTreeMap<String, String> {
    let mut merged = BTreeMap::new();
    for model in chain {
        for (slot, value) in model.textures() {
            merged.entry(slot.clone()).or_insert_with(|| value.clone());
        }
    }
    merged
}

fn collapse_slots(merged: BTreeMap<String, String>) -> BTreeMap<String, String> {
    let keys: Vec<String> = merged.keys().cloned().collect();
    let mut resolved = BTreeMap::new();
    for key in keys {
        if let Some(value) = follow_slot(&merged, &key) {
            resolved.insert(key, value);
        }
    }
    resolved
}

fn follow_slot(merged: &BTreeMap<String, String>, slot: &str) -> Option<String> {
    let mut current = merged.get(slot)?.as_str();
    let mut seen = HashSet::new();
    seen.insert(slot.to_owned());
    loop {
        if let Some(indirection) = current.strip_prefix('#') {
            if !seen.insert(indirection.to_owned()) {
                return None;
            }
            current = merged.get(indirection)?;
        } else {
            return Some(current.to_owned());
        }
    }
}

fn bind_element(element: ModelElement, merged: &BTreeMap<String, String>) -> ResolvedElement {
    let faces = element
        .faces
        .into_iter()
        .map(|(name, face)| (name, bind_face(face, merged)))
        .collect();
    ResolvedElement {
        from: element.from,
        to: element.to,
        rotation: element.rotation,
        faces,
        shade: element.shade,
    }
}

fn bind_face(face: ModelFace, merged: &BTreeMap<String, String>) -> ResolvedFace {
    let texture = resolve_texture_ref(&face.texture, merged);
    ResolvedFace {
        texture,
        uv: face.uv,
        rotation: face.rotation,
        cullface: face.cullface,
        tintindex: face.tintindex,
    }
}

fn resolve_texture_ref(value: &str, merged: &BTreeMap<String, String>) -> Option<String> {
    if let Some(slot) = value.strip_prefix('#') {
        follow_slot(merged, slot)
    } else if value.is_empty() {
        None
    } else {
        Some(resource_id(value))
    }
}

/// A full cube with the missing texture on every face.
fn fallback_part() -> ResolvedPart {
    let face = ResolvedFace {
        texture: None,
        uv: None,
        rotation: None,
        cullface: None,
        tintindex: None,
    };
    let mut faces = BTreeMap::new();
    for name in ["down", "up", "north", "south", "west", "east"] {
        faces.insert(name.to_owned(), face.clone());
    }
    ResolvedPart {
        model: "missing".into(),
        elements: vec![ResolvedElement {
            from: [0.0, 0.0, 0.0],
            to: [16.0, 16.0, 16.0],
            rotation: None,
            faces,
            shade: true,
        }],
        block_entity: false,
        x: 0,
        y: 0,
        uvlock: false,
    }
}

fn sorted_names(models: &HashMap<String, BlockModel>) -> Vec<String> {
    let mut names: Vec<String> = models.keys().cloned().collect();
    names.sort();
    names
}

fn file_mtime(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

enum ManifestError {
    NotFound,
    Failed,
}

fn try_load_manifest(path: &Path) -> Result<HashMap<String, BlockModel>, ManifestError> {
    match fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str(&text) {
            Ok(map) => Ok(map),
            Err(err) => {
                log::error!("failed to parse model manifest {}: {err}", path.display());
                Err(ManifestError::Failed)
            }
        },
        Err(err) if err.kind() == io::ErrorKind::NotFound => Err(ManifestError::NotFound),
        Err(err) => {
            log::error!("failed to read model manifest {}: {err}", path.display());
            Err(ManifestError::Failed)
        }
    }
}

fn try_load_definitions(path: &Path) -> Result<HashMap<String, BlockDefinition>, ManifestError> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(|err| {
            log::error!(
                "failed to parse blockstate manifest {}: {err}",
                path.display()
            );
            ManifestError::Failed
        }),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Err(ManifestError::NotFound),
        Err(err) => {
            log::error!(
                "failed to read blockstate manifest {}: {err}",
                path.display()
            );
            Err(ManifestError::Failed)
        }
    }
}

fn load_manifest(path: &Path) -> HashMap<String, BlockModel> {
    try_load_manifest(path).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn write_model_cache(dir: &Path) {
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
                "minecraft:block/chest": {
                    "file_name": "chest.json",
                    "parent": null,
                    "textures": { "particle": "minecraft:block/oak_planks" },
                    "elements_from": null
                }
            }"##,
        )
        .unwrap();
    }

    #[test]
    fn load_reads_manifest() {
        let dir = temp_dir("model-library-load");
        write_model_cache(&dir);
        let library = ModelLibrary::from_cache_dir(&dir);
        assert_eq!(library.len(), 4);
        assert_eq!(
            library.block_names(),
            &[
                "minecraft:chest".to_owned(),
                "minecraft:cube".to_owned(),
                "minecraft:cube_all".to_owned(),
                "minecraft:stone".to_owned()
            ]
        );
        assert_eq!(
            library
                .get_record("minecraft:block/stone")
                .unwrap()
                .parent(),
            Some("minecraft:block/cube_all")
        );
        assert_eq!(
            library
                .get_record("minecraft:block/cube_all")
                .unwrap()
                .elements_from(),
            Some("minecraft:block/cube")
        );
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn reload_if_changed_picks_up_a_rewritten_manifest() {
        let dir = temp_dir("model-library-reload");
        write_model_cache(&dir);
        let mut library = ModelLibrary::from_cache_dir(&dir);
        assert!(!library.reload_if_changed());
        assert!(
            library
                .block_names()
                .contains(&"minecraft:stone".to_owned())
        );

        fs::write(
            dir.join(crate::constants::MODELS_MANIFEST_FILE),
            r##"{
                "minecraft:block/dirt": {
                    "file_name": "dirt.json",
                    "parent": "minecraft:block/cube_all",
                    "textures": { "all": "minecraft:block/dirt" },
                    "elements_from": "minecraft:block/cube"
                }
            }"##,
        )
        .unwrap();
        let later = SystemTime::now() + std::time::Duration::from_secs(2);
        fs::File::options()
            .write(true)
            .open(dir.join(crate::constants::MODELS_MANIFEST_FILE))
            .unwrap()
            .set_modified(later)
            .unwrap();

        assert!(library.reload_if_changed());
        assert_eq!(library.block_names(), &["minecraft:dirt".to_owned()]);
        assert!(!library.reload_if_changed());

        fs::remove_file(dir.join(crate::constants::MODELS_MANIFEST_FILE)).unwrap();
        assert!(library.reload_if_changed());
        assert!(library.block_names().is_empty());

        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn resolve_merges_texture_slots_and_binds_faces() {
        let dir = temp_dir("model-library-resolve");
        write_model_cache(&dir);
        let library = ModelLibrary::from_cache_dir(&dir);
        let empty = BTreeMap::new();
        let resolved = library.resolve("minecraft:stone", &empty);
        assert_eq!(resolved.parts.len(), 1);
        assert!(!resolved.parts[0].block_entity);
        let faces = &resolved.parts[0].elements[0].faces;
        assert_eq!(
            faces["up"].texture.as_deref(),
            Some("minecraft:block/stone")
        );
        assert_eq!(
            faces["down"].texture.as_deref(),
            Some("minecraft:block/stone")
        );
        assert_eq!(
            faces["north"].texture.as_deref(),
            Some("minecraft:block/stone")
        );
        assert_eq!(
            resolved.parent_stem.as_deref(),
            Some("minecraft:block/cube_all")
        );
        assert_eq!(
            resolved.particle_texture.as_deref(),
            Some("minecraft:block/stone")
        );
        assert!(Arc::ptr_eq(
            &resolved,
            &library.resolve("minecraft:stone", &empty)
        ));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn preloaded_geometry_is_resolved_without_reading_the_cache() {
        let dir = temp_dir("model-library-preload");
        write_model_cache(&dir);
        let mut library = ModelLibrary::from_cache_dir(&dir);
        let files = library.geometry_files();
        // `cube` is the only model with geometry of its own.
        assert_eq!(
            files,
            [("minecraft:block/cube".to_owned(), dir.join("cube.json"))]
        );
        let read: Vec<(String, Vec<u8>)> = files
            .iter()
            .map(|(stem, path)| (stem.clone(), fs::read(path).unwrap()))
            .collect();
        library.apply_preloaded(ModelLibrary::parse_geometry(&read));
        fs::remove_dir_all(dir).ok();

        let resolved = library.resolve("minecraft:stone", &BTreeMap::new());
        assert_eq!(resolved.parts[0].model, "minecraft:block/stone");
        let faces = &resolved.parts[0].elements[0].faces;
        assert_eq!(
            faces["up"].texture.as_deref(),
            Some("minecraft:block/stone")
        );
    }

    #[test]
    fn resolve_marks_block_entity_when_no_geometry() {
        let dir = temp_dir("model-library-entity");
        write_model_cache(&dir);
        let library = ModelLibrary::from_cache_dir(&dir);
        let resolved = library.resolve("minecraft:chest", &BTreeMap::new());
        assert_eq!(resolved.parts.len(), 1);
        assert!(resolved.parts[0].block_entity);
        assert!(resolved.parts[0].elements.is_empty());
        assert_eq!(
            resolved.particle_texture.as_deref(),
            Some("minecraft:block/oak_planks")
        );
        assert_eq!(resolved.parent_stem, None);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn resolve_wall_signs_share_the_standing_sign_model() {
        let dir = temp_dir("model-library-signs");
        // As vanilla and a mod list them: the mod adds its tag to vanilla's.
        fs::write(
            dir.join(crate::constants::BLOCK_TAGS_MANIFEST_FILE),
            r##"{
                "minecraft:ceiling_hanging_signs": ["minecraft:oak_hanging_sign"],
                "minecraft:wall_hanging_signs": [
                    "minecraft:oak_wall_hanging_sign",
                    "#cobblemon:wall_hanging_signs"
                ],
                "cobblemon:wall_hanging_signs": ["cobblemon:apricorn_wall_hanging_sign"]
            }"##,
        )
        .unwrap();
        fs::write(
            dir.join(crate::constants::MODELS_MANIFEST_FILE),
            r##"{
                "minecraft:block/oak_sign": {
                    "file_name": "oak_sign.json",
                    "parent": null,
                    "textures": { "particle": "minecraft:block/oak_planks" },
                    "elements_from": null
                },
                "minecraft:block/oak_hanging_sign": {
                    "file_name": "oak_hanging_sign.json",
                    "parent": null,
                    "textures": { "particle": "minecraft:block/stripped_oak_log" },
                    "elements_from": null
                },
                "minecraft:block/chain": {
                    "file_name": "chain.json",
                    "parent": null,
                    "textures": { "all": "minecraft:block/chain", "particle": "#all" },
                    "elements_from": "minecraft:block/chain"
                }
            }"##,
        )
        .unwrap();
        let library = ModelLibrary::from_cache_dir(&dir);
        let empty = BTreeMap::new();

        let wall = library.resolve("minecraft:oak_wall_sign", &empty);
        assert_eq!(wall.parts[0].model, "minecraft:block/oak_sign");
        assert!(wall.parts[0].block_entity);
        assert_eq!(
            wall.particle_texture.as_deref(),
            Some("minecraft:block/oak_planks")
        );
        assert_eq!(wall.chain_texture, None);

        let hanging = library.resolve("minecraft:oak_wall_hanging_sign", &empty);
        assert_eq!(hanging.parts[0].model, "minecraft:block/oak_hanging_sign");
        assert_eq!(
            hanging.particle_texture.as_deref(),
            Some("minecraft:block/stripped_oak_log")
        );
        assert_eq!(
            hanging.chain_texture.as_deref(),
            Some("minecraft:block/chain")
        );
        assert!(hanging.tags.contains("minecraft:wall_hanging_signs"));
        // A mod's hanging sign is in vanilla's tag through its own.
        let apricorn = library.resolve("cobblemon:apricorn_wall_hanging_sign", &empty);
        assert!(apricorn.tags.contains("minecraft:wall_hanging_signs"));
        assert!(wall.tags.is_empty());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn resolve_unknown_name_returns_fallback_cube() {
        let dir = temp_dir("model-library-missing");
        let library = ModelLibrary::from_cache_dir(&dir);
        let resolved = library.resolve("minecraft:nope", &BTreeMap::new());
        assert_eq!(resolved.parts[0].model, "missing");
        assert!(!resolved.parts[0].block_entity);
        assert_eq!(resolved.parts[0].elements[0].from, [0.0, 0.0, 0.0]);
        assert_eq!(resolved.parts[0].elements[0].to, [16.0, 16.0, 16.0]);
        assert!(
            resolved.parts[0].elements[0]
                .faces
                .values()
                .all(|face| face.texture.is_none())
        );
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn import_jar_writes_manifest() {
        use std::io::Write;
        use zip::ZipWriter;
        use zip::write::SimpleFileOptions;

        let dir = temp_dir("model-library-import");
        let jar_path = dir.join("client.jar");
        let cache_dir = dir.join("cache");
        fs::create_dir_all(&cache_dir).unwrap();

        {
            let file = fs::File::create(&jar_path).unwrap();
            let mut zip = ZipWriter::new(file);
            let options =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
            zip.start_file("assets/minecraft/models/block/stone.json", options)
                .unwrap();
            zip.write_all(br#"{"parent":"minecraft:block/cube_all","textures":{"all":"minecraft:block/stone"}}"#)
                .unwrap();
            zip.finish().unwrap();
        }

        let mut library = ModelLibrary::from_cache_dir(&cache_dir);
        assert_eq!(library.import_jar(&jar_path).unwrap(), 1);
        assert_eq!(library.len(), 1);
        assert!(
            cache_dir
                .join(crate::constants::MODELS_MANIFEST_FILE)
                .is_file()
        );
        assert_eq!(
            library
                .get_record("minecraft:block/stone")
                .unwrap()
                .parent(),
            Some("minecraft:block/cube_all")
        );
        assert_eq!(
            library
                .get_record("minecraft:block/stone")
                .unwrap()
                .textures()["all"],
            "minecraft:block/stone"
        );

        fs::remove_dir_all(dir).ok();
    }

    fn write_definitions(dir: &Path) {
        fs::write(
            dir.join(crate::constants::BLOCKSTATES_MANIFEST_FILE),
            r#"{
                "minecraft:pebble": {"variants": [
                    {"properties": {"axis": "x"}, "apply": {"model": "minecraft:block/stone", "x": 90, "y": 90}},
                    {"properties": {"axis": "y"}, "apply": {"model": "minecraft:block/stone"}}
                ]},
                "minecraft:pair": {"multipart": [
                    {"when": null, "apply": {"model": "minecraft:block/stone"}},
                    {"when": {"properties": {"on": ["true"]}},
                     "apply": {"model": "minecraft:block/chest", "y": 180, "uvlock": true}}
                ]}
            }"#,
        )
        .unwrap();
    }

    fn props(name: &str, value: &str) -> BTreeMap<String, String> {
        BTreeMap::from([(name.to_owned(), value.to_owned())])
    }

    #[test]
    fn a_facing_without_a_variant_is_drawn_from_one_the_block_has_turned() {
        let dir = temp_dir("model-library-stand-in");
        write_model_cache(&dir);
        fs::write(
            dir.join(crate::constants::BLOCKSTATES_MANIFEST_FILE),
            r#"{"minecraft:door": {"variants": [
                {"properties": {"facing": "east", "open": "false"}, "apply": {"model": "minecraft:block/stone"}},
                {"properties": {"facing": "south", "open": "false"},
                 "apply": {"model": "minecraft:block/stone", "y": 90}}
            ]}}"#,
        )
        .unwrap();
        let library = ModelLibrary::from_cache_dir(&dir);
        let door = |facing: &str| {
            BTreeMap::from([
                ("facing".to_owned(), facing.to_owned()),
                ("open".to_owned(), "false".to_owned()),
            ])
        };

        // A door a mod laid flat: the east variant, tipped to face up.
        let flat = library.resolve("minecraft:door", &door("up"));
        assert_eq!(flat.parts[0].y, 0);
        assert_eq!(flat.properties["facing"], "east");
        let turn = StateRotation::from_turn_property(&flat.properties);
        assert_eq!(Face::East.rotate(turn), Face::Up);

        // A facing the block has is drawn as it is.
        let south = library.resolve("minecraft:door", &door("south"));
        assert_eq!(south.parts[0].y, 90);
        assert_eq!(south.properties, door("south"));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn block_resolves_through_its_definition_to_differently_named_models() {
        let dir = temp_dir("model-library-definitions");
        write_model_cache(&dir);
        write_definitions(&dir);
        let library = ModelLibrary::from_cache_dir(&dir);

        let upright = library.resolve("minecraft:pebble", &props("axis", "y"));
        assert_eq!(upright.parts.len(), 1);
        assert_eq!(upright.parts[0].model, "minecraft:block/stone");
        assert_eq!(
            upright.parent_stem.as_deref(),
            Some("minecraft:block/cube_all")
        );
        assert_eq!(
            upright.particle_texture.as_deref(),
            Some("minecraft:block/stone")
        );
        // The definition reads `axis`, so it orients the block itself.
        assert!(!upright.property_rotation);

        let sideways = library.resolve("minecraft:pebble", &props("axis", "x"));
        assert_eq!((sideways.parts[0].x, sideways.parts[0].y), (90, 90));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn multipart_block_resolves_one_part_per_case_that_holds() {
        let dir = temp_dir("model-library-multipart");
        write_model_cache(&dir);
        write_definitions(&dir);
        let library = ModelLibrary::from_cache_dir(&dir);

        let off = library.resolve("minecraft:pair", &BTreeMap::new());
        assert_eq!(off.parts.len(), 1);
        assert!(off.property_rotation);

        let on = library.resolve("minecraft:pair", &props("on", "true"));
        let models: Vec<&str> = on.parts.iter().map(|part| part.model.as_str()).collect();
        assert_eq!(models, ["minecraft:block/stone", "minecraft:block/chest"]);
        assert_eq!(on.parent_stem, None);
        assert!(on.parts[1].block_entity);
        assert_eq!(on.parts[1].y, 180);
        assert!(on.parts[1].uvlock);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn picker_lists_blocks_not_models_once_definitions_exist() {
        let dir = temp_dir("model-library-picker");
        write_model_cache(&dir);
        let without = ModelLibrary::from_cache_dir(&dir);
        assert!(without.has_block("minecraft:stone"));
        assert_eq!(
            without.variants("minecraft:stone"),
            (vec![BTreeMap::new()], 0)
        );

        write_definitions(&dir);
        let library = ModelLibrary::from_cache_dir(&dir);
        assert_eq!(
            library.block_names(),
            ["minecraft:pair", "minecraft:pebble"]
        );
        assert!(library.has_block("minecraft:pebble"));
        assert!(!library.has_block("minecraft:stone"));

        // The unrotated variant is the one a newly picked block starts in.
        let (variants, start) = library.variants("minecraft:pebble");
        assert_eq!(variants, [props("axis", "x"), props("axis", "y")]);
        assert_eq!(start, 1);
        let (variants, start) = library.variants("minecraft:pair");
        assert_eq!(variants, [props("on", "false"), props("on", "true")]);
        assert_eq!(start, 0);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn picker_lists_blocks_in_the_order_of_their_names_without_namespaces() {
        let dir = temp_dir("model-library-picker-order");
        let definition =
            r#"{"variants": [{"properties": {}, "apply": {"model": "minecraft:block/stone"}}]}"#;
        let entries: Vec<String> = [
            "create:stone",
            "minecraft:birch",
            "minecraft:stone",
            "vinery:apple",
        ]
        .iter()
        .map(|block| format!("{block:?}: {definition}"))
        .collect();
        fs::write(
            dir.join(crate::constants::BLOCKSTATES_MANIFEST_FILE),
            format!("{{{}}}", entries.join(",")),
        )
        .unwrap();

        let library = ModelLibrary::from_cache_dir(&dir);
        assert_eq!(
            library.block_names(),
            [
                "vinery:apple",
                "minecraft:birch",
                "create:stone",
                "minecraft:stone"
            ]
        );

        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn next_variant_cycles_and_keeps_unlisted_properties() {
        let dir = temp_dir("model-library-next-variant");
        write_model_cache(&dir);
        write_definitions(&dir);
        let library = ModelLibrary::from_cache_dir(&dir);

        assert_eq!(
            library.next_variant("minecraft:pebble", &props("axis", "x")),
            Some(props("axis", "y"))
        );
        // The last variant wraps to the first.
        assert_eq!(
            library.next_variant("minecraft:pebble", &props("axis", "y")),
            Some(props("axis", "x"))
        );
        // A state matching no variant goes to the first.
        assert_eq!(
            library.next_variant("minecraft:pebble", &BTreeMap::new()),
            Some(props("axis", "x"))
        );
        let mut waterlogged = props("axis", "x");
        waterlogged.insert("waterlogged".to_owned(), "true".to_owned());
        let mut expected = props("axis", "y");
        expected.insert("waterlogged".to_owned(), "true".to_owned());
        assert_eq!(
            library.next_variant("minecraft:pebble", &waterlogged),
            Some(expected)
        );
        // A block with a single state has no next one.
        assert_eq!(
            library.next_variant("minecraft:unknown", &BTreeMap::new()),
            None
        );
        // Backwards, the first variant wraps to the last, and a state
        // matching no variant goes to the last.
        assert_eq!(
            library.previous_variant("minecraft:pebble", &props("axis", "y")),
            Some(props("axis", "x"))
        );
        assert_eq!(
            library.previous_variant("minecraft:pebble", &props("axis", "x")),
            Some(props("axis", "y"))
        );
        assert_eq!(
            library.previous_variant("minecraft:pebble", &BTreeMap::new()),
            Some(props("axis", "y"))
        );
        assert_eq!(
            library.previous_variant("minecraft:unknown", &BTreeMap::new()),
            None
        );
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn bed_halves_are_variants_its_definition_does_not_list() {
        let dir = temp_dir("model-library-bed");
        write_model_cache(&dir);
        let library = ModelLibrary::from_cache_dir(&dir);
        let (variants, start) = library.variants("minecraft:red_bed");
        assert_eq!(variants, [props("part", "foot"), props("part", "head")]);
        assert_eq!(start, 0);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn definitions_reload_when_their_manifest_appears() {
        let dir = temp_dir("model-library-definitions-reload");
        write_model_cache(&dir);
        let mut library = ModelLibrary::from_cache_dir(&dir);
        assert!(!library.reload_if_changed());
        write_definitions(&dir);
        assert!(library.reload_if_changed());
        assert_eq!(
            library.block_names(),
            ["minecraft:pair", "minecraft:pebble"]
        );
        assert!(!library.reload_if_changed());
        fs::remove_dir_all(dir).ok();
    }
}
