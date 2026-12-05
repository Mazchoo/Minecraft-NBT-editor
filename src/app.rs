use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak, mpsc};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui;
use image::RgbaImage;

use crate::block_models::{ModelFiles, ModelLibrary};
use crate::cache_bundle;
use crate::config::{CONFIG, Config};
use crate::constants::HOTBAR_LABEL_WIDTH_FRACTION;
use crate::export;
use crate::import::jar::{ImportedAssets, JarError, import_from_jar};
use crate::import::nbt::{self, Imported, StructureError};
use crate::nbt::Document;
use crate::rendering;
use crate::textures::TextureLibrary;
use crate::transactions::History;
use crate::ui::left_panel::{self, Tool};
use crate::ui::ribbon;
use crate::ui::right_panel;
use crate::viewport::{self, Viewport};
use crate::world::{BlockState, World};

struct PendingJarImport {
    path: PathBuf,
    rx: mpsc::Receiver<Result<ImportedAssets, JarError>>,
}

struct PendingNbtImport {
    path: PathBuf,
    rx: mpsc::Receiver<Result<Imported, StructureError>>,
}

/// A batch of cached files read by the preload worker.
enum Preloaded {
    Models(ModelFiles),
    Textures(Vec<(String, Arc<RgbaImage>)>),
}

pub struct App {
    active_tool: Tool,
    search_text: String,
    selected_block: Option<String>,
    /// Every state of [`Self::selected_block`], and the one a click places.
    variants: Vec<BTreeMap<String, String>>,
    variant_index: usize,
    /// The block `variants` was listed for. `None` forces a new listing.
    variants_block: Option<String>,
    /// Tab presses not yet applied: +1 each, -1 with Shift.
    variant_steps: i32,
    viewport: Viewport,
    world: World,
    /// The structure file `world` was imported from, which an export starts
    /// from. `None` for a world that was not imported.
    source: Option<Document>,
    history: History,
    textures: TextureLibrary,
    models: ModelLibrary,
    jar_import: Option<PendingJarImport>,
    nbt_import: Option<PendingNbtImport>,
    /// Batches from the worker reading every cached model and texture ahead
    /// of use. `None` once it has finished.
    preload: Option<mpsc::Receiver<Preloaded>>,
    /// Wakes the editor from a worker thread when its result is ready.
    ctx: egui::Context,
    /// The answer to the dialog that is open, from the worker showing it.
    dialog: Option<mpsc::Receiver<Option<ribbon::Action>>>,
    /// Set by the manifest watcher when a cache manifest changed on disk.
    manifests_changed: Arc<AtomicBool>,
    /// When the last frame finished, for reporting a late one.
    last_frame_end: Option<Instant>,
}

/// Watches the modification times of `paths` from a worker thread, so the
/// editor never waits on the disk to learn that nothing changed. A change
/// sets `changed` and wakes the editor. Ends when `changed` is dropped.
fn watch_manifests(paths: Vec<PathBuf>, changed: Weak<AtomicBool>, ctx: egui::Context) {
    let modified = |paths: &[PathBuf]| -> Vec<Option<SystemTime>> {
        paths
            .iter()
            .map(|path| std::fs::metadata(path).ok()?.modified().ok())
            .collect()
    };
    std::thread::spawn(move || {
        let mut seen = modified(&paths);
        let mut checks_left = 0;
        loop {
            std::thread::sleep(Config::MANIFEST_POLL_INTERVAL);
            let Some(changed) = changed.upgrade() else {
                return;
            };
            let now = modified(&paths);
            if now != seen {
                seen = now;
                checks_left = 1 + Config::MANIFEST_SETTLE_CHECKS;
            }
            if checks_left > 0 {
                checks_left -= 1;
                changed.store(true, Ordering::Relaxed);
                ctx.request_repaint();
            }
        }
    });
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let textures = TextureLibrary::load();
        rendering::init(cc, &textures);
        let models = ModelLibrary::load();
        if models.needs_reimport() {
            log::warn!(
                "{} is missing; blocks without a model of their own name draw as fallback cubes until File > Set Minecraft Jar is run again",
                Config::blockstates_manifest_path().display()
            );
        }

        let mut app = Self {
            active_tool: Tool::Place,
            search_text: String::new(),
            selected_block: None,
            variants: Vec::new(),
            variant_index: 0,
            variants_block: None,
            variant_steps: 0,
            viewport: Viewport::new(),
            world: World::new(),
            source: None,
            history: History::new(CONFIG.undo_history_limit()),
            textures,
            models,
            jar_import: None,
            nbt_import: None,
            preload: None,
            ctx: cc.egui_ctx.clone(),
            dialog: None,
            manifests_changed: Arc::new(AtomicBool::new(false)),
            last_frame_end: None,
        };
        watch_manifests(
            app.models.manifest_paths(),
            Arc::downgrade(&app.manifests_changed),
            cc.egui_ctx.clone(),
        );
        app.start_preload();
        app
    }

    /// Reads every cached model and texture file on a worker thread, so that
    /// placing or rotating a block for the first time does not wait on the
    /// disk. A block used before its files arrive reads them itself.
    ///
    /// The files are read from the one-file bundle of each cache
    /// ([`cache_bundle`]) when it is up to date, which takes a moment where
    /// opening thousands of small files can take over a minute.
    ///
    /// Called whenever the libraries are replaced: dropping the previous
    /// receiver discards what the old worker read and stops it.
    fn start_preload(&mut self) {
        let model_files = self.models.geometry_files();
        let texture_files = self.textures.files();
        let ctx = self.ctx.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let started = Instant::now();
            // Set once the editor has replaced its libraries and dropped
            // the receiver: nothing more is wanted from this worker.
            let mut stopped = false;
            cache_bundle::read_all(
                &Config::models_bundle_path(),
                &Config::models_manifest_path(),
                &model_files,
                Config::PRELOAD_BATCH_FILES,
                |batch| {
                    let parsed = ModelLibrary::parse_geometry(batch);
                    stopped = tx.send(Preloaded::Models(parsed)).is_err();
                    ctx.request_repaint();
                    !stopped
                },
            );
            if stopped {
                return;
            }
            cache_bundle::read_all(
                &Config::textures_bundle_path(),
                &Config::textures_manifest_path(),
                &texture_files,
                Config::PRELOAD_BATCH_FILES,
                |batch| {
                    let decoded = TextureLibrary::decode(batch);
                    stopped = tx.send(Preloaded::Textures(decoded)).is_err();
                    ctx.request_repaint();
                    !stopped
                },
            );
            if !stopped {
                log::info!(
                    "preloaded {} model and {} texture files in {:.1?}",
                    model_files.len(),
                    texture_files.len(),
                    started.elapsed()
                );
            }
        });
        self.preload = Some(rx);
    }

    /// Takes in the batches the preload worker has finished.
    fn poll_preload(&mut self) {
        let Some(rx) = &self.preload else {
            return;
        };
        loop {
            match rx.try_recv() {
                Ok(Preloaded::Models(files)) => self.models.apply_preloaded(files),
                Ok(Preloaded::Textures(images)) => self.textures.apply_preloaded(images),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.preload = None;
                    return;
                }
            }
        }
    }

    fn poll_jar_import(&mut self) {
        let received = self
            .jar_import
            .as_ref()
            .map(|pending| pending.rx.try_recv());
        match received {
            None | Some(Err(mpsc::TryRecvError::Empty)) => {}
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.jar_import = None;
                log::error!("jar import thread exited unexpectedly");
            }
            Some(Ok(result)) => {
                let path = self.jar_import.take().expect("pending import").path;
                match result {
                    Ok(imported) => {
                        log::info!(
                            "imported {} block textures, {} block models and {} blockstates from {}",
                            imported.textures.len(),
                            imported.models.len(),
                            imported.definitions.len(),
                            path.display()
                        );
                        self.textures.apply_import(imported.textures);
                        self.models
                            .apply_import(imported.models, imported.definitions);
                        self.prune_selected_block();
                        self.world.mark_dirty();
                        self.start_preload();
                    }
                    Err(err) => log::error!("failed to import jar {}: {err}", path.display()),
                }
            }
        }
    }

    /// Reloads the block picker when the manifest watcher saw a cache
    /// manifest change on disk. Put off while a jar import is in flight; that
    /// path already applies the new map.
    fn poll_model_manifest(&mut self) {
        if self.jar_import.is_some() || !self.manifests_changed.swap(false, Ordering::Relaxed) {
            return;
        }
        if self.models.reload_if_changed() {
            log::info!("reloaded {} models from cache manifest", self.models.len());
            self.prune_selected_block();
            self.world.mark_dirty();
            self.start_preload();
        }
    }

    /// Drops a selection the reloaded caches no longer list, and lists the
    /// variants again in case they changed.
    fn prune_selected_block(&mut self) {
        if let Some(selected) = &self.selected_block
            && !self.models.has_block(selected)
        {
            self.selected_block = None;
        }
        self.variants_block = None;
    }

    /// Lists the variants of a newly selected block, then applies pending
    /// Tab presses, wrapping at either end.
    fn update_variant(&mut self) {
        if self.variants_block != self.selected_block {
            (self.variants, self.variant_index) = match &self.selected_block {
                Some(block) => self.models.variants(block),
                None => (Vec::new(), 0),
            };
            self.variants_block = self.selected_block.clone();
        }
        let steps = std::mem::take(&mut self.variant_steps);
        if !self.variants.is_empty() {
            let count = self.variants.len() as i64;
            self.variant_index =
                (self.variant_index as i64 + steps as i64).rem_euclid(count) as usize;
        }
    }

    /// Variant `offset` steps from the current one, wrapping.
    fn variant_at(&self, offset: i64) -> Option<&BTreeMap<String, String>> {
        let count = self.variants.len() as i64;
        (count > 0).then(|| {
            &self.variants[(self.variant_index as i64 + offset).rem_euclid(count) as usize]
        })
    }

    /// The block state a click places: the selected block in its current variant.
    fn selected_state(&self) -> Option<BlockState> {
        let block = self.selected_block.as_deref()?;
        Some(BlockState::new(block, self.variant_at(0)?.clone()))
    }

    fn start_jar_import(&mut self, path: PathBuf) {
        if self.jar_import.is_some() {
            return;
        }
        let texture_cache = self.textures.cache_dir().to_path_buf();
        let model_cache = self.models.cache_dir().to_path_buf();
        let textures_manifest = Config::textures_manifest_path();
        let models_manifest = Config::models_manifest_path();
        let blockstates_manifest = Config::blockstates_manifest_path();
        let jar_path = path.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(import_from_jar(
                &jar_path,
                &texture_cache,
                &model_cache,
                &textures_manifest,
                &models_manifest,
                &blockstates_manifest,
            ));
        });
        self.jar_import = Some(PendingJarImport { path, rx });
    }

    /// Reads the structure file at `path` on a worker thread. Ignored while
    /// another structure is being read.
    fn start_nbt_import(&mut self, path: PathBuf) {
        if self.nbt_import.is_some() {
            return;
        }
        let file_path = path.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(nbt::load(&file_path));
        });
        self.nbt_import = Some(PendingNbtImport { path, rx });
    }

    /// Once the worker has read the structure, replaces the world with it and
    /// points the camera at it. The undo history belongs to the old world and
    /// is dropped. On failure the current world is kept.
    fn poll_nbt_import(&mut self) {
        let received = self
            .nbt_import
            .as_ref()
            .map(|pending| pending.rx.try_recv());
        match received {
            None | Some(Err(mpsc::TryRecvError::Empty)) => {}
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.nbt_import = None;
                log::error!("nbt import thread exited unexpectedly");
            }
            Some(Ok(result)) => {
                let path = self.nbt_import.take().expect("pending import").path;
                match result {
                    Ok(imported) => {
                        log::info!(
                            "imported {} blocks from {}",
                            imported.world.blocks().count(),
                            path.display()
                        );
                        self.world = imported.world;
                        self.source = Some(imported.document);
                        self.history.clear();
                        self.viewport.frame_world(&self.world);
                    }
                    Err(err) => log::error!("failed to import {}: {err}", path.display()),
                }
            }
        }
    }

    /// Carries out a menu command. One that needs an answer from the user
    /// shows its dialog on a worker thread, so the editor keeps drawing
    /// while the dialog opens and stays open; [`Self::poll_dialog`] takes
    /// the answer.
    fn run_command(
        &mut self,
        command: ribbon::Command,
        frame: &eframe::Frame,
        ctx: &egui::Context,
    ) {
        let design_empty = self.world.blocks().next().is_none();
        match command {
            ribbon::Command::ResetView => self.viewport.reset_view(),
            // There are no blocks to lose, so nothing to confirm.
            ribbon::Command::ClearDesign if design_empty => self.clear_design(),
            _ if self.dialog.is_some() => {}
            _ => {
                let dialog = command.dialog(frame);
                let ctx = ctx.clone();
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(dialog());
                    ctx.request_repaint();
                });
                self.dialog = Some(rx);
            }
        }
    }

    /// Acts on the answer to the open dialog once the user has given it.
    fn poll_dialog(&mut self) {
        let Some(rx) = &self.dialog else {
            return;
        };
        let answer = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => None,
            Ok(answer) => answer,
        };
        self.dialog = None;
        match answer {
            Some(ribbon::Action::SetJar(path)) => self.start_jar_import(path),
            Some(ribbon::Action::ImportNbt(path)) => self.start_nbt_import(path),
            Some(ribbon::Action::ExportNbt(path)) => self.export_nbt(&path),
            Some(ribbon::Action::ExportObj(path)) => self.export_obj(&path),
            Some(ribbon::Action::ExportGlb(path)) => self.export_glb(&path),
            Some(ribbon::Action::ClearDesign) => self.clear_design(),
            Some(ribbon::Action::ResetView) => self.viewport.reset_view(),
            None => {}
        }
    }

    /// Empties the world. The imported file and the undo history belong to
    /// the old world and are dropped, so the next export starts from an empty
    /// structure. The camera stays where it is.
    fn clear_design(&mut self) {
        log::info!("cleared {} blocks", self.world.blocks().count());
        self.world = World::new();
        self.source = None;
        self.history.clear();
    }

    /// Writes the world to `path` as a structure file.
    fn export_nbt(&self, path: &Path) {
        match export::nbt::save(&self.world, self.source.as_ref(), path, &self.models) {
            Ok(()) => log::info!(
                "exported {} blocks to {}",
                self.world.blocks().count(),
                path.display()
            ),
            Err(err) => log::error!("failed to export {}: {err}", path.display()),
        }
    }

    /// Writes the surface of the world seen from outside to `path` as an OBJ
    /// model.
    fn export_obj(&self, path: &Path) {
        let result = export::obj::save(&self.world, &self.models, &self.textures, path);
        log_model_export(result, path);
    }

    /// Writes the surface of the world seen from outside to `path` as a GLB
    /// model.
    fn export_glb(&self, path: &Path) {
        let result = export::glb::save(&self.world, &self.models, &self.textures, path);
        log_model_export(result, path);
    }

    /// Ctrl+Z undoes the last transaction. Left to the focused widget while
    /// one is taking keyboard input, so text fields keep their own undo.
    fn handle_undo_shortcut(&mut self, ui: &mut egui::Ui) {
        const UNDO: egui::KeyboardShortcut =
            egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Z);
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        if ui.input_mut(|input| input.consume_shortcut(&UNDO)) {
            self.history.undo(&mut self.world);
        }
    }

    /// P switches to the Place tool, E to the Extend tool, R to the Rotate
    /// tool, V to the Variant tool, T to the Push tool, F to the Flip tool,
    /// G to the Duplicate tool, H to the Square tool, J to the Oval tool,
    /// K to the Cube tool and L to the Ellipsoid tool.
    fn handle_tool_shortcuts(&mut self, ui: &egui::Ui) {
        if viewport::key_pressed(ui, egui::Key::L) {
            self.active_tool = Tool::Ellipsoid;
        }
        if viewport::key_pressed(ui, egui::Key::K) {
            self.active_tool = Tool::Cube;
        }
        if viewport::key_pressed(ui, egui::Key::J) {
            self.active_tool = Tool::Oval;
        }
        if viewport::key_pressed(ui, egui::Key::H) {
            self.active_tool = Tool::Square;
        }
        if viewport::key_pressed(ui, egui::Key::G) {
            self.active_tool = Tool::Duplicate;
        }
        if viewport::key_pressed(ui, egui::Key::F) {
            self.active_tool = Tool::Flip;
        }
        if viewport::key_pressed(ui, egui::Key::T) {
            self.active_tool = Tool::Push;
        }
        if viewport::key_pressed(ui, egui::Key::V) {
            self.active_tool = Tool::Variant;
        }
        if viewport::key_pressed(ui, egui::Key::R) {
            self.active_tool = Tool::Rotate;
        }
        if viewport::key_pressed(ui, egui::Key::P) {
            self.active_tool = Tool::Place;
        }
        if viewport::key_pressed(ui, egui::Key::E) {
            self.active_tool = Tool::Extend;
        }
    }
}

/// Logs how exporting a model to `path` went. `result` holds the number of
/// faces written.
fn log_model_export(result: std::io::Result<usize>, path: &Path) {
    match result {
        Ok(faces) => log::info!("exported {faces} faces to {}", path.display()),
        Err(err) => log::error!("failed to export {}: {err}", path.display()),
    }
}

/// How a variant is shown in the hotbar: `axis=x, half=top`.
fn variant_label(properties: &BTreeMap<String, String>) -> String {
    if properties.is_empty() {
        return "default".to_owned();
    }
    properties
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A single-line label cut off with an ellipsis at `max_width`. Hovering a
/// cut-off label shows its full text.
fn truncated_label(ui: &mut egui::Ui, text: String, max_width: f32) {
    ui.scope(|ui| {
        ui.set_max_width(max_width);
        ui.add(egui::Label::new(text).truncate());
    });
}

impl eframe::App for App {
    /// Takes Tab and Shift+Tab for variant cycling before egui uses them to
    /// move keyboard focus. Left alone while a text field is being typed in.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        raw_input.events.retain(|event| match event {
            egui::Event::Key {
                key: egui::Key::Tab,
                pressed,
                modifiers,
                ..
            } => {
                if *pressed {
                    self.variant_steps += if modifiers.shift { -1 } else { 1 };
                }
                false
            }
            _ => true,
        });
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let frame_start = Instant::now();
        if let Some(ended) = self.last_frame_end
            && ui.ctx().requested_repaint_last_pass()
        {
            let waited = frame_start.duration_since(ended);
            if waited > Config::SLOW_FRAME {
                log::warn!(
                    "stall: {waited:.0?} between frames although a repaint was asked for at once; the time went outside the editor's own code (uploading to the GPU, presenting, the graphics driver or the system), or the window was hidden"
                );
            }
        }
        self.poll_dialog();
        self.poll_jar_import();
        self.poll_nbt_import();
        self.poll_model_manifest();
        self.poll_preload();
        self.history.set_limit(CONFIG.undo_history_limit());
        self.handle_undo_shortcut(ui);
        self.handle_tool_shortcuts(ui);
        let busy = ribbon::Busy {
            jar: self.jar_import.is_some(),
            nbt: self.nbt_import.is_some(),
            dialog: self.dialog.is_some(),
        };
        let polled = Instant::now();

        egui::Panel::top("ribbon").resizable(false).show(ui, |ui| {
            let Some(command) = ribbon::show(ui, busy, self.models.needs_reimport()) else {
                return;
            };
            self.run_command(command, frame, ui.ctx());
            ui.ctx().request_repaint();
        });

        egui::Panel::left("tools_panel")
            .resizable(false)
            .exact_size(56.0)
            .show(ui, |ui| {
                left_panel::show(ui, &mut self.active_tool);
            });

        egui::Panel::right("blocks_panel")
            .default_size(240.0)
            .show(ui, |ui| {
                right_panel::show(
                    ui,
                    &mut self.search_text,
                    &mut self.selected_block,
                    self.models.block_names(),
                );
            });
        self.update_variant();
        let selected_state = self.selected_state();

        egui::Panel::bottom("hotbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!("Tool: {}", self.active_tool.name()));
                ui.separator();
                let block_text = match (&self.selected_block, self.variant_at(0)) {
                    (Some(block), Some(variant)) if self.variants.len() > 1 => format!(
                        "Block: {block} ({}/{}) [{}]",
                        self.variant_index + 1,
                        self.variants.len(),
                        variant_label(variant)
                    ),
                    (Some(block), _) => format!("Block: {block}"),
                    (None, _) => "Block: none".to_owned(),
                };
                if self.variants.len() > 1
                    && let (Some(previous), Some(next)) = (self.variant_at(-1), self.variant_at(1))
                {
                    // Each label takes at most a share of the space left, so
                    // the three always fit however long the variants are.
                    let share = ui.available_width() * HOTBAR_LABEL_WIDTH_FRACTION;
                    truncated_label(ui, block_text, share);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let share = ui.available_width() * HOTBAR_LABEL_WIDTH_FRACTION;
                        truncated_label(ui, format!("Tab: {}", variant_label(next)), share);
                        ui.separator();
                        let rest = ui.available_width();
                        truncated_label(
                            ui,
                            format!("Shift+Tab: {}", variant_label(previous)),
                            rest,
                        );
                    });
                } else {
                    let rest = ui.available_width();
                    truncated_label(ui, block_text, rest);
                }
            });
        });

        let panels = Instant::now();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(egui::Color32::from_rgb(24, 24, 27)))
            .show(ui, |ui| {
                self.viewport.show(
                    ui,
                    &mut self.world,
                    &mut self.history,
                    self.active_tool,
                    selected_state.as_ref(),
                    &self.models,
                    &self.textures,
                );
            });

        let frame_end = Instant::now();
        let took = frame_end.duration_since(frame_start);
        if took > Config::SLOW_FRAME {
            log::warn!(
                "slow frame: {took:.0?} (background results {:.0?}, menus and panels {:.0?}, viewport edits and meshing {:.0?})",
                polled.duration_since(frame_start),
                panels.duration_since(polled),
                frame_end.duration_since(panels),
            );
        }
        self.last_frame_end = Some(frame_end);

        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
}
