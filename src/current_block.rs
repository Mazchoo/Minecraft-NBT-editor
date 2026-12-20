//! The current block: the last block placed, which the Place, Square, Oval,
//! Cube and Ellipsoid tools place again exactly as it is, variant and
//! rotation included. The hotbar shows it at its left end.

use std::collections::BTreeMap;

use eframe::egui;

use crate::block_models::ModelLibrary;
use crate::models::{Block, Face, StateRotation};
use crate::resource_id::{display_name, resource_id};
use crate::textures::TextureLibrary;
use crate::variants_constants::TURN_PROPERTY;
use crate::world::BlockState;

/// The sides of a block looked at for the texture of its icon, first match
/// first: a side before the top, and north first as that is where a block
/// with a front has it.
const ICON_FACES: [Face; 6] = [
    Face::North,
    Face::South,
    Face::East,
    Face::West,
    Face::Up,
    Face::Down,
];

pub struct CurrentBlock {
    /// The id of the block chosen in the block picker.
    picked: Option<String>,
    /// Every state of [`Self::picked`]. Tab steps through them.
    variants: Vec<BTreeMap<String, String>>,
    variant_index: usize,
    /// The block `variants` was listed for. `None` forces a new listing.
    variants_block: Option<String>,
    /// Tab presses not yet applied: +1 each, -1 with Shift.
    variant_steps: i32,
    /// The last block placed, or the picked block in its chosen variant
    /// until one is: the state the placing tools place.
    state: Option<BlockState>,
    /// The icon of a state, kept until [`Self::state`] is another one.
    icon: Option<(BlockState, egui::TextureHandle)>,
}

impl CurrentBlock {
    pub fn new() -> Self {
        Self {
            picked: None,
            variants: Vec::new(),
            variant_index: 0,
            variants_block: None,
            variant_steps: 0,
            state: None,
            icon: None,
        }
    }

    /// The block chosen in the block picker, for the picker to change.
    pub fn picked_mut(&mut self) -> &mut Option<String> {
        &mut self.picked
    }

    /// Moves `steps` variants on, or back when negative, at the next
    /// [`Self::update`].
    pub fn step_variant(&mut self, steps: i32) {
        self.variant_steps += steps;
    }

    /// Called when the model or texture caches were replaced. Drops a block
    /// they no longer list, lists the variants again in case they changed,
    /// and draws the icon again.
    pub fn caches_changed(&mut self, models: &ModelLibrary) {
        if let Some(picked) = &self.picked
            && !models.has_block(picked)
        {
            self.picked = None;
            self.variants.clear();
            self.state = None;
        }
        self.variants_block = None;
        self.icon = None;
    }

    /// Lists the variants of a newly picked block, then applies pending Tab
    /// presses, wrapping at either end. Picking a block or changing its
    /// variant makes that the current block, without a rotation.
    pub fn update(&mut self, models: &ModelLibrary) {
        let mut chosen = false;
        if self.variants_block != self.picked {
            (self.variants, self.variant_index) = match &self.picked {
                Some(block) => models.variants(block),
                None => (Vec::new(), 0),
            };
            self.variants_block = self.picked.clone();
            chosen = true;
        }
        let steps = std::mem::take(&mut self.variant_steps);
        if steps != 0 && !self.variants.is_empty() {
            let count = self.variants.len() as i64;
            self.variant_index =
                (self.variant_index as i64 + steps as i64).rem_euclid(count) as usize;
            chosen = true;
        }
        if chosen {
            self.state = self.chosen_state();
        }
    }

    /// The last block placed: what the Place, Square, Oval, Cube and
    /// Ellipsoid tools place.
    pub fn state(&self) -> Option<&BlockState> {
        self.state.as_ref()
    }

    /// The picked block in the variant chosen with Tab, as the Extend tool
    /// starts from before it shapes and turns the block.
    pub fn chosen_state(&self) -> Option<BlockState> {
        let block = self.picked.as_deref()?;
        Some(BlockState::new(block, self.variant_at(0)?.clone()))
    }

    /// Makes `state`, a block a tool has just placed or changed, the current
    /// block.
    /// One of another block than the picked one picks that block, when the
    /// block picker lists it, and is ignored otherwise. Returns whether the
    /// current block changed.
    pub fn placed(&mut self, state: &BlockState, models: &ModelLibrary) -> bool {
        if self.state.as_ref() == Some(state) {
            return false;
        }
        let block = resource_id(&state.name);
        if self.picked.as_deref() != Some(block.as_str()) {
            if !models.has_block(&block) {
                return false;
            }
            let (variants, start) = models.variants(&block);
            self.variant_index = variants
                .iter()
                .position(|variant| is_variant_of(variant, state))
                .unwrap_or(start);
            self.variants = variants;
            self.picked = Some(block);
            self.variants_block = self.picked.clone();
        }
        self.state = Some(state.clone());
        true
    }

    /// The variants Shift+Tab and Tab move to, when the picked block has
    /// more than one.
    pub fn neighbours(&self) -> Option<(&BTreeMap<String, String>, &BTreeMap<String, String>)> {
        if self.variants.len() < 2 {
            return None;
        }
        self.variant_at(-1).zip(self.variant_at(1))
    }

    /// Variant `offset` steps from the chosen one, wrapping.
    fn variant_at(&self, offset: i64) -> Option<&BTreeMap<String, String>> {
        let count = self.variants.len() as i64;
        (count > 0).then(|| {
            &self.variants[(self.variant_index as i64 + offset).rem_euclid(count) as usize]
        })
    }

    /// The current block as the hotbar states it: its name, without the
    /// `minecraft` namespace, its variant,
    /// with its position among the variants while it is the one chosen with
    /// Tab, and its rotation.
    pub fn label(&self) -> String {
        let Some(state) = &self.state else {
            return "Block: none".to_owned();
        };
        let mut properties = state.properties.clone();
        properties.remove(TURN_PROPERTY);
        let position = match self.variant_at(0) {
            Some(chosen) if self.variants.len() > 1 && *chosen == properties => {
                format!(" ({}/{})", self.variant_index + 1, self.variants.len())
            }
            _ => String::new(),
        };
        format!(
            "{}{position} [{}], rotation: {}",
            display_name(&state.name),
            variant_label(&properties),
            rotation_label(state.turn())
        )
    }

    /// The icon of the current block: the texture of one of its sides.
    /// `None` when there is no current block.
    pub fn icon(
        &mut self,
        ctx: &egui::Context,
        models: &ModelLibrary,
        textures: &TextureLibrary,
    ) -> Option<&egui::TextureHandle> {
        let state = self.state.as_ref()?;
        if self.icon.as_ref().is_none_or(|(drawn, _)| drawn != state) {
            let image = icon_image(state, models, textures);
            let texture = ctx.load_texture("current_block", image, egui::TextureOptions::NEAREST);
            self.icon = Some((state.clone(), texture));
        }
        self.icon.as_ref().map(|(_, texture)| texture)
    }
}

/// Whether `state` has every property of `variant` with the same value.
fn is_variant_of(variant: &BTreeMap<String, String>, state: &BlockState) -> bool {
    variant
        .iter()
        .all(|(name, value)| state.properties.get(name) == Some(value))
}

/// How a variant is shown in the hotbar: `axis=x, half=top`.
pub fn variant_label(properties: &BTreeMap<String, String>) -> String {
    if properties.is_empty() {
        return "default".to_owned();
    }
    properties
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// How a free turn is shown in the hotbar: where it leaves the top and the
/// north side of the block, or `none`.
fn rotation_label(turn: StateRotation) -> String {
    if turn.is_identity() {
        return "none".to_owned();
    }
    let value = turn.turn_value();
    match value.split_once('_') {
        Some((top, north)) => format!("top to {top}, north to {north}"),
        None => value,
    }
}

/// The picture of `state` for its icon: the texture of the first of
/// [`ICON_FACES`] the block has, in the block's tint, or else its particle
/// texture. Only the first frame of an animated texture is taken.
fn icon_image(
    state: &BlockState,
    models: &ModelLibrary,
    textures: &TextureLibrary,
) -> egui::ColorImage {
    let block = Block::from_resolved(
        state.name.as_str(),
        &models.resolve(&state.name, &state.properties),
    );
    let face = ICON_FACES.into_iter().find_map(|side| {
        block
            .parts()
            .iter()
            .flat_map(|part| part.elements())
            .filter_map(|element| element.faces()[side.index()].as_ref())
            .find(|face| !face.texture().is_empty())
    });
    let (image, tint) = match (face, block.particle_texture()) {
        (Some(face), _) => (textures.get(face.texture()), block.tint(face.tint_index())),
        (None, Some(particle)) if !particle.is_empty() => (textures.get(particle), [u8::MAX; 4]),
        (None, _) => (textures.missing_image(), [u8::MAX; 4]),
    };
    // Frames of an animated texture are stacked downwards.
    let side = image.width().min(image.height());
    let mut pixels = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let pixel = image.get_pixel(x, y).0;
            for channel in 0..4 {
                let tinted = pixel[channel] as u16 * tint[channel] as u16 / u8::MAX as u16;
                pixels.push(tinted as u8);
            }
        }
    }
    egui::ColorImage::from_rgba_unmultiplied([side as usize; 2], &pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A library holding a log with a variant for each `axis` and a stone
    /// with one state.
    fn models() -> ModelLibrary {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "minecraft-nbt-editor-current-block-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(crate::constants::MODELS_MANIFEST_FILE), "{}").unwrap();
        std::fs::write(
            dir.join(crate::constants::BLOCKSTATES_MANIFEST_FILE),
            r#"{
                "minecraft:stone": {"variants": [{"properties": {}, "apply": {"model": "minecraft:block/stone"}}]},
                "minecraft:log": {"variants": [
                    {"properties": {"axis": "y"}, "apply": {"model": "minecraft:block/log"}},
                    {"properties": {"axis": "z"}, "apply": {"model": "minecraft:block/log", "x": 90}},
                    {"properties": {"axis": "x"}, "apply": {"model": "minecraft:block/log", "x": 90, "y": 90}}
                ]}
            }"#,
        )
        .unwrap();
        let models = ModelLibrary::from_cache_dir(&dir);
        std::fs::remove_dir_all(dir).ok();
        models
    }

    fn state(id: &str, pairs: &[(&str, &str)]) -> BlockState {
        let properties = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        BlockState::new(id, properties)
    }

    fn picked(block: &str, models: &ModelLibrary) -> CurrentBlock {
        let mut current = CurrentBlock::new();
        *current.picked_mut() = Some(block.to_owned());
        current.update(models);
        current
    }

    #[test]
    fn picking_a_block_or_a_variant_makes_it_the_current_block() {
        let models = models();
        let mut current = CurrentBlock::new();
        current.update(&models);
        assert_eq!(current.state(), None);
        assert_eq!(current.label(), "Block: none");

        *current.picked_mut() = Some("minecraft:log".to_owned());
        current.update(&models);
        let first = current.state().cloned().expect("a picked block is current");
        assert_eq!(Some(&first), current.chosen_state().as_ref());

        current.step_variant(1);
        current.update(&models);
        assert_ne!(current.state(), Some(&first));
        current.step_variant(-1);
        current.update(&models);
        assert_eq!(current.state(), Some(&first));
    }

    #[test]
    fn a_placed_block_stays_current_with_its_variant_and_rotation() {
        let models = models();
        let mut current = picked("minecraft:log", &models);
        let chosen = current.chosen_state();
        let turned =
            state("log", &[("axis", "x")]).with_turn(StateRotation::quarter_turn(Face::North));

        assert!(current.placed(&turned, &models));
        assert!(!current.placed(&turned, &models));
        assert_eq!(current.state(), Some(&turned));
        assert!(
            current
                .label()
                .starts_with("log [axis=x], rotation: top to ")
        );
        // The variant chosen with Tab is kept for the Extend tool, and
        // nothing is listed again.
        assert_eq!(current.chosen_state(), chosen);
        current.update(&models);
        assert_eq!(current.state(), Some(&turned));

        // Tab goes back to a variant of the picked block, unturned.
        current.step_variant(1);
        current.update(&models);
        assert_eq!(current.state(), current.chosen_state().as_ref());
        assert!(current.state().unwrap().turn().is_identity());
    }

    #[test]
    fn placing_another_block_picks_it_when_the_picker_lists_it() {
        let models = models();
        let mut current = picked("minecraft:stone", &models);

        let log = state("log", &[("axis", "x")]);
        assert!(current.placed(&log, &models));
        assert_eq!(current.picked_mut().as_deref(), Some("minecraft:log"));
        assert_eq!(current.chosen_state(), Some(log.clone()));
        current.update(&models);
        assert_eq!(current.state(), Some(&log));

        // A block the picker does not list leaves the current block alone.
        assert!(!current.placed(&state("mystery", &[]), &models));
        assert_eq!(current.state(), Some(&log));
    }

    #[test]
    fn a_block_the_caches_no_longer_list_is_dropped() {
        let models = models();
        let mut current = picked("minecraft:gone", &models);
        assert!(current.state().is_some());
        current.caches_changed(&models);
        current.update(&models);
        assert_eq!(current.state(), None);
    }
}
