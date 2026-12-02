pub mod camera;
mod key_events;
pub mod raycast;

use eframe::egui;
use glam::{IVec3, Vec3};

use camera::Camera;
use key_events::{cursor_ndc, handle_input};

use crate::block_models::ModelLibrary;
use crate::config::Config;
use crate::models::{Block, Face};
use crate::rendering::{self, Highlight, Scene, SceneMesh};
use crate::textures::TextureLibrary;
use crate::transactions::{
    ChangeVariant, History, PlaceBlock, PlaceBlockFacing, PushBlocks, RemoveBlock,
};
use crate::ui::left_panel::Tool;
use crate::world::{BlockState, World};

use raycast::FaceHit;

pub struct Viewport {
    camera: Camera,
    /// World pivot captured when a middle-mouse orbit drag starts.
    orbit_pivot: Option<Vec3>,
    /// Block meshes of the world being shown.
    scene_mesh: SceneMesh,
}

impl Viewport {
    pub fn new() -> Self {
        Self {
            camera: Camera::default(),
            orbit_pivot: None,
            scene_mesh: SceneMesh::new(),
        }
    }

    /// Points the camera at everything in `world`. Does nothing when it is
    /// empty.
    pub fn frame_world(&mut self, world: &World) {
        if let Some((min, max)) = world.bounds() {
            // A cell spans one unit from its position.
            self.camera.frame(min.as_vec3(), (max + 1).as_vec3());
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        world: &mut World,
        history: &mut History,
        tool: Tool,
        selected_state: Option<&BlockState>,
        models: &ModelLibrary,
        textures: &TextureLibrary,
    ) {
        let (rect, response) =
            ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        if rect.width() < 1.0 || rect.height() < 1.0 {
            return;
        }
        let aspect = rect.width() / rect.height();

        handle_input(
            &mut self.camera,
            &mut self.orbit_pivot,
            ui,
            &response,
            rect,
            aspect,
            world,
        );

        // Middle double-click: snap the camera square-on to the face under
        // the cursor.
        if response.double_clicked_by(egui::PointerButton::Middle)
            && let Some(pos) = response.interact_pointer_pos()
            && let Some(target) = face_at(&self.camera, pos, rect, aspect, world)
        {
            self.camera
                .view_face(target.face_centre(), target.face.offset().as_vec3());
        }

        // The Rotate, Variant, Push, Flip and Duplicate tools act on blocks
        // only, so they ignore the ground.
        let hit = placement_hit(&self.camera, &response, rect, aspect, world)
            .filter(|hit| !tool.targets_blocks_only() || world.is_occupied(hit.cell));

        // Q: return the camera to the view it starts with.
        if key_pressed(ui, egui::Key::Q) {
            self.camera = Camera::default();
            self.orbit_pivot = None;
        }

        if response.clicked()
            && let Some(hit) = hit
        {
            match (tool, selected_state.cloned()) {
                (Tool::Rotate, _) => {
                    let turned = world
                        .get(hit.cell)
                        .and_then(|state| rotated(state, hit.face, models));
                    if let Some(turned) = turned {
                        history.execute(world, ChangeVariant::new(hit.cell, turned.properties));
                    }
                }
                (Tool::Push, _) => {
                    history.execute(world, PushBlocks::new(hit.cell, hit.face));
                }
                (Tool::Flip, _) => {
                    // The copy is the block's mirror image across the hit
                    // face; a block whose state cannot express the mirror is
                    // copied unchanged.
                    if let Some(state) = world.get(hit.cell).cloned() {
                        let mirrored = state.flipped(hit.face).unwrap_or(state);
                        history.execute(world, PlaceBlock::new(hit.placement_cell(), mirrored));
                    }
                }
                (Tool::Duplicate, _) => {
                    if let Some(state) = world.get(hit.cell).cloned() {
                        history.execute(world, PlaceBlock::new(hit.placement_cell(), state));
                    }
                }
                (Tool::Variant, _) => {
                    let next = world
                        .get(hit.cell)
                        .and_then(|state| models.next_variant(&state.name, &state.properties));
                    if let Some(properties) = next {
                        history.execute(world, ChangeVariant::new(hit.cell, properties));
                    }
                }
                (Tool::Place, Some(state)) => {
                    // A full block clicked onto the ground sinks into the
                    // virtual cell below it, level with the ground.
                    let on_ground = !world.is_occupied(hit.cell);
                    let cell = if on_ground && is_full_block(&state, models) {
                        hit.cell
                    } else {
                        hit.placement_cell()
                    };
                    history.execute(world, PlaceBlock::new(cell, state));
                }
                (Tool::Extend, Some(state)) => {
                    let cell = hit.placement_cell();
                    // Without a pointer position the part is the middle one.
                    let part = response.interact_pointer_pos().map_or(IVec3::ZERO, |pos| {
                        hit.placement_part(hit_point(&self.camera, pos, rect, aspect, hit))
                    });
                    history.execute(world, PlaceBlockFacing::new(cell, state, hit.face, part));
                }
                (Tool::Place | Tool::Extend, None) => {}
            }
        }

        // Right click deletes the highlighted block. A ground hit targets the
        // virtual cell at `y = -1`, which is never occupied, so it is a no-op.
        let mut hit = hit;
        if response.secondary_clicked()
            && let Some(target) = hit
            && history.execute(world, RemoveBlock::new(target.cell))
        {
            hit = None;
            ui.ctx().request_repaint();
        }

        self.scene_mesh.update(world, models, textures);

        rendering::paint(
            ui.painter(),
            rect,
            Scene {
                view_proj: self.camera.view_proj(aspect),
                mesh_updates: self.scene_mesh.updates(),
                grid_bounds: world.grid_bounds(),
                highlight: hit.map(|hit| Highlight {
                    cell: hit.cell,
                    face: hit.face,
                    color: match tool {
                        Tool::Place => Config::HIGHLIGHT_COLOR,
                        Tool::Extend => Config::HIGHLIGHT_FACING_COLOR,
                        Tool::Rotate => Config::HIGHLIGHT_ROTATE_COLOR,
                        Tool::Variant => Config::HIGHLIGHT_VARIANT_COLOR,
                        Tool::Push => Config::HIGHLIGHT_PUSH_COLOR,
                        Tool::Flip => Config::HIGHLIGHT_FLIP_COLOR,
                        Tool::Duplicate => Config::HIGHLIGHT_DUPLICATE_COLOR,
                    },
                }),
            },
        );
    }
}

/// Whether `key` went down this frame. Key repeat is ignored, and so is any
/// key while a text field has keyboard focus, so typing in the search box does
/// not trigger viewport shortcuts.
pub fn key_pressed(ui: &egui::Ui, key: egui::Key) -> bool {
    if ui.ctx().egui_wants_keyboard_input() {
        return false;
    }
    ui.input(|input| {
        input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key {
                    key: pressed_key,
                    pressed: true,
                    repeat: false,
                    ..
                } if *pressed_key == key
            )
        })
    })
}

/// Whether `state` fills its whole cell.
fn is_full_block(state: &BlockState, models: &ModelLibrary) -> bool {
    drawn(state, models).is_full_block()
}

/// The block `state` is drawn as.
fn drawn(state: &BlockState, models: &ModelLibrary) -> Block {
    Block::from_resolved(
        state.name.as_str(),
        &models.resolve(&state.name, &state.properties),
    )
}

/// `state` turned about the axis through `about` ([`BlockState::rotated`]),
/// starting from the orientation it is drawn in
/// ([`BlockState::with_implicit_orientation`]).
fn rotated(state: &BlockState, about: Face, models: &ModelLibrary) -> Option<BlockState> {
    let before = drawn(state, models);
    state
        .with_implicit_orientation(|candidate| drawn(candidate, models).draws_like(&before))
        .rotated(about)
}

fn placement_hit(
    camera: &Camera,
    response: &egui::Response,
    rect: egui::Rect,
    aspect: f32,
    world: &World,
) -> Option<FaceHit> {
    let pos = if response.clicked() || response.secondary_clicked() {
        response.interact_pointer_pos()
    } else {
        response.hover_pos()
    }?;
    face_at(camera, pos, rect, aspect, world)
}

/// The face under screen position `pos`, if it is inside the viewport.
fn face_at(
    camera: &Camera,
    pos: egui::Pos2,
    rect: egui::Rect,
    aspect: f32,
    world: &World,
) -> Option<FaceHit> {
    if !rect.contains(pos) {
        return None;
    }
    let origin = camera.eye();
    let dir = camera.cursor_ray(cursor_ndc(rect, pos), aspect);
    raycast::pick(origin, dir, |cell| world.is_occupied(cell))
}

/// The world point on the block face or ground under screen position `pos`,
/// if it is inside the viewport and over either.
fn point_at(
    camera: &Camera,
    pos: egui::Pos2,
    rect: egui::Rect,
    aspect: f32,
    world: &World,
) -> Option<Vec3> {
    let hit = face_at(camera, pos, rect, aspect, world)?;
    Some(hit_point(camera, pos, rect, aspect, hit))
}

/// The world point where the cursor ray through screen position `pos`
/// crosses the plane of the face `hit`.
fn hit_point(
    camera: &Camera,
    pos: egui::Pos2,
    rect: egui::Rect,
    aspect: f32,
    hit: FaceHit,
) -> Vec3 {
    let dir = camera.cursor_ray(cursor_ndc(rect, pos), aspect);
    hit.point_on_ray(camera.eye(), dir)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    /// A library holding a stone cube and, as in vanilla, heads, signs and
    /// chests whose only state names a model without geometry.
    fn models() -> ModelLibrary {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "minecraft-nbt-editor-viewport-rotate-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("cube.json"),
            r##"{"elements": [{"from": [0, 0, 0], "to": [16, 16, 16], "faces": {
                "down": {"texture": "#all"}, "up": {"texture": "#all"},
                "north": {"texture": "#all"}, "south": {"texture": "#all"},
                "west": {"texture": "#all"}, "east": {"texture": "#all"}
            }}]}"##,
        )
        .unwrap();
        std::fs::write(
            dir.join(crate::constants::MODELS_MANIFEST_FILE),
            r#"{
                "cube": {"file_name": "cube.json", "parent": null, "textures": {},
                         "elements_from": "cube"},
                "stone": {"file_name": "stone.json", "parent": "cube",
                          "textures": {"all": "stone"}, "elements_from": "cube"},
                "skull": {"file_name": "skull.json", "parent": null,
                          "textures": {"particle": "soul_sand"}, "elements_from": null}
            }"#,
        )
        .unwrap();
        let entity = r#"{"variants": [{"properties": {}, "apply": {"model": "skull"}}]}"#;
        std::fs::write(
            dir.join(crate::constants::BLOCKSTATES_MANIFEST_FILE),
            format!(
                r#"{{
                    "stone": {{"variants": [{{"properties": {{}}, "apply": {{"model": "stone"}}}}]}},
                    "creeper_head": {entity}, "creeper_wall_head": {entity},
                    "oak_sign": {entity}, "chest": {entity}
                }}"#
            ),
        )
        .unwrap();
        let models = ModelLibrary::from_cache_dir(&dir);
        std::fs::remove_dir_all(dir).ok();
        models
    }

    fn state(id: &str, pairs: &[(&str, &str)]) -> BlockState {
        let properties: BTreeMap<String, String> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        BlockState::new(id, properties)
    }

    #[test]
    fn a_block_without_orientation_properties_turns_from_how_it_is_drawn() {
        let models = models();
        for (id, about, property, value) in [
            ("creeper_head", Face::Up, "rotation", "4"),
            ("creeper_head", Face::Down, "rotation", "12"),
            ("oak_sign", Face::Up, "rotation", "4"),
            ("creeper_wall_head", Face::Up, "facing", "east"),
            ("chest", Face::Down, "facing", "west"),
            ("stone", Face::East, "facing", "north"),
        ] {
            assert_eq!(
                rotated(&state(id, &[]), about, &models),
                Some(state(id, &[(property, value)])),
                "{id} about {about:?}"
            );
        }
    }

    #[test]
    fn a_block_turns_only_about_the_axis_through_the_hit_face() {
        let models = models();
        // `rotation` is about the vertical: a side face does not turn it.
        for about in [Face::North, Face::East, Face::South, Face::West] {
            assert_eq!(rotated(&state("creeper_head", &[]), about, &models), None);
        }
        assert_eq!(rotated(&state("stone", &[]), Face::Up, &models), None);
        assert_eq!(
            rotated(&state("creeper_wall_head", &[]), Face::East, &models),
            Some(state("creeper_wall_head", &[("facing", "down")]))
        );
    }

    #[test]
    fn four_turns_return_to_the_same_drawing() {
        let models = models();
        for id in ["creeper_head", "creeper_wall_head", "chest", "stone"] {
            let start = state(id, &[]);
            let about = if id == "stone" { Face::East } else { Face::Up };
            let mut turned = start.clone();
            for _ in 0..4 {
                turned = rotated(&turned, about, &models).expect(id);
            }
            assert!(
                drawn(&turned, &models).draws_like(&drawn(&start, &models)),
                "{id}"
            );
        }
    }
}
