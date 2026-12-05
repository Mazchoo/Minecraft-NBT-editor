pub mod camera;
mod key_events;
pub mod raycast;

use eframe::egui;
use glam::{IVec3, Vec3};

use camera::Camera;
use key_events::{cursor_ndc, handle_input};

use crate::block_models::ModelLibrary;
use crate::config::Config;
use crate::models::{Block, BlockType, Face, StateRotation};
use crate::rendering::{self, Highlight, HighlightShape, Scene, SceneMesh, drawn_faces};
use crate::textures::TextureLibrary;
use crate::transactions::{
    ChangeVariant, History, PlaceBlock, PlaceBlockFacing, PlaceCuboid, PlaceEllipsoid, PlaceOval,
    PlaceSquare, PushBlocks, RemoveBlock, RemoveCuboid, RemoveEllipsoid, RemoveOval, RemoveSquare,
};
use crate::ui::left_panel::Tool;
use crate::variants_constants::{AXIS_PROPERTY, FACING_PROPERTY, ROTATION_PROPERTY};
use crate::world::{BlockState, World};

use raycast::FaceHit;

pub struct Viewport {
    camera: Camera,
    /// World pivot captured when a middle-mouse orbit drag starts.
    orbit_pivot: Option<Vec3>,
    /// Block meshes of the world being shown.
    scene_mesh: SceneMesh,
    /// The face the first click of an area tool (Square, Oval, Cube or
    /// Ellipsoid) landed on, and which tool it was, while it waits for the
    /// second. The rectangle lies in that face's plane.
    square_anchor: Option<(Tool, FaceHit)>,
    /// The corner cell the second click of the Cube or Ellipsoid tool landed
    /// on, opposite the anchor in its layer, while the cuboid waits for its
    /// height.
    cube_base: Option<IVec3>,
    /// The face the first right click of an area tool landed on, and which
    /// tool it was, while the rectangle of blocks to remove waits for the
    /// second. The rectangle is in the layer of that face's cell.
    delete_anchor: Option<(Tool, FaceHit)>,
    /// The corner cell the second right click of the Cube or Ellipsoid tool
    /// landed on, opposite the delete anchor in its layer, while the cuboid
    /// of blocks to remove waits for its height.
    delete_base: Option<IVec3>,
}

impl Viewport {
    pub fn new() -> Self {
        Self {
            camera: Camera::default(),
            orbit_pivot: None,
            scene_mesh: SceneMesh::new(),
            square_anchor: None,
            cube_base: None,
            delete_anchor: None,
            delete_base: None,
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

    /// Returns the camera to the view it starts with.
    pub fn reset_view(&mut self) {
        self.camera = Camera::default();
        self.orbit_pivot = None;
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
            self.reset_view();
        }

        // The rectangle of the Square or Oval tool, and the cuboid of the
        // Cube or Ellipsoid tool at either stage, is dropped by Escape, a
        // right click, or leaving the tool.
        let square_cancelled = self.square_anchor.is_some()
            && (response.secondary_clicked() || key_pressed(ui, egui::Key::Escape));
        if square_cancelled
            || self
                .square_anchor
                .is_some_and(|(started, _)| started != tool)
        {
            self.square_anchor = None;
        }
        if self.square_anchor.is_none() {
            self.cube_base = None;
        }
        // The rectangle of blocks the Square or Oval tool would remove, and
        // the cuboid of the Cube or Ellipsoid tool at either stage, is
        // dropped by Escape, a left click, or leaving the tool.
        let delete_cancelled = self.delete_anchor.is_some()
            && (response.clicked() || key_pressed(ui, egui::Key::Escape));
        if delete_cancelled
            || self
                .delete_anchor
                .is_some_and(|(started, _)| started != tool)
        {
            self.delete_anchor = None;
        }
        if self.delete_anchor.is_none() {
            self.delete_base = None;
        }
        // A rectangle's second corner follows the cursor across the plane
        // of the first click's face, over blocks and empty space alike.
        let corner_of = |anchor: FaceHit| {
            let pos = pointer_pos(&response).filter(|pos| rect.contains(*pos))?;
            let dir = self.camera.cursor_ray(cursor_ndc(rect, pos), aspect);
            let corner = anchor.layer_cell_on_ray(self.camera.eye(), dir)?;
            let reach = IVec3::splat(Config::MAX_SQUARE_SIDE - 1);
            Some(corner.clamp(anchor.cell - reach, anchor.cell + reach))
        };
        let square_corner = self.square_anchor.and_then(|(_, anchor)| corner_of(anchor));
        let delete_corner = self.delete_anchor.and_then(|(_, anchor)| corner_of(anchor));
        // As with Place, full blocks started on the ground sink into the
        // cells below it, and so does any block when the ground is seen from
        // underneath; anything else goes in the cells outside the face.
        let lift = |anchor: FaceHit, state: &BlockState| {
            let on_ground = !world.is_occupied(anchor.cell);
            let from_below = self.camera.eye().y < 0.0;
            if on_ground && (from_below || is_full_block(state, models)) {
                IVec3::ZERO
            } else {
                anchor.face.offset()
            }
        };
        // Once a cuboid has its base, its height follows the cursor along
        // the line square to the base through its second corner `base`, to
        // either side of the base. This is the cuboid's corner cell at that
        // height. Layers are counted outwards from the anchor's, and `first`
        // is the layer the base itself is in.
        let far_corner = |anchor: FaceHit, base: IVec3, first: i32| {
            let pos = pointer_pos(&response).filter(|pos| rect.contains(*pos))?;
            let dir = self.camera.cursor_ray(cursor_ndc(rect, pos), aspect);
            let corner = FaceHit {
                cell: base,
                face: anchor.face,
            };
            let layer = corner.layer_on_normal(self.camera.eye(), dir)?;
            let reach = Config::MAX_SQUARE_SIDE - 1;
            let layer = layer.clamp(first - reach, first + reach);
            Some(base + anchor.face.offset() * layer)
        };
        // The opposite corner cells of the cuboid being filled.
        let cuboid = self
            .square_anchor
            .zip(self.cube_base)
            .zip(selected_state)
            .and_then(|(((_, anchor), base), state)| {
                let lift = lift(anchor, state);
                // The base's own layer: 0 sunk into the ground, else 1.
                let first = lift.dot(anchor.face.offset());
                Some((anchor.cell + lift, far_corner(anchor, base, first)?))
            });
        // The opposite corner cells of the cuboid of blocks being removed,
        // whose base is in the layer of the clicked block.
        let delete_cuboid = self
            .delete_anchor
            .zip(self.delete_base)
            .and_then(|((_, anchor), base)| Some((anchor.cell, far_corner(anchor, base, 0)?)));
        if tool.fills_area()
            && response.clicked()
            && !delete_cancelled
            && let Some(state) = selected_state
        {
            match (self.square_anchor, square_corner) {
                (None, _) => self.square_anchor = hit.map(|hit| (tool, hit)),
                (Some(_), corner) if tool.fills_volume() => {
                    match (self.cube_base, corner, cuboid) {
                        (None, Some(corner), _) => self.cube_base = Some(corner),
                        (Some(_), _, Some((from, to))) => {
                            if tool == Tool::Ellipsoid {
                                history
                                    .execute(world, PlaceEllipsoid::new(from, to, state.clone()));
                            } else {
                                history.execute(world, PlaceCuboid::new(from, to, state.clone()));
                            }
                            self.square_anchor = None;
                            self.cube_base = None;
                        }
                        // The cursor gives no corner or height: keep waiting.
                        _ => {}
                    }
                }
                (Some((_, anchor)), Some(corner)) => {
                    let lift = lift(anchor, state);
                    let (from, to) = (anchor.cell + lift, corner + lift);
                    if tool == Tool::Oval {
                        history.execute(world, PlaceOval::new(from, to, state.clone()));
                    } else {
                        history.execute(world, PlaceSquare::new(from, to, state.clone()));
                    }
                    self.square_anchor = None;
                }
                // The cursor is off the rectangle's plane: keep waiting.
                (Some(_), None) => {}
            }
        } else if response.clicked()
            && let Some(hit) = hit
        {
            match (tool, selected_state.cloned()) {
                // Handled above.
                (Tool::Square | Tool::Oval | Tool::Cube | Tool::Ellipsoid, _) => {}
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

        let mut hit = hit;
        if response.secondary_clicked() && !square_cancelled {
            if tool.fills_area() {
                // Right click with an area tool sets out a rectangle in the
                // layer of the clicked block: the first click is one corner,
                // the second the opposite one. With the Square or Oval tool
                // the blocks in it, or in the oval inscribed in it, are
                // removed. With the Cube or Ellipsoid tool it is the base of
                // a cuboid, and a third click removes the blocks in that, or
                // in the ellipsoid inscribed in it.
                match (self.delete_anchor, delete_corner) {
                    (None, _) => self.delete_anchor = hit.map(|hit| (tool, hit)),
                    (Some(_), corner) if tool.fills_volume() => {
                        match (self.delete_base, corner, delete_cuboid) {
                            (None, Some(corner), _) => self.delete_base = Some(corner),
                            (Some(_), _, Some((from, to))) => {
                                if tool == Tool::Ellipsoid {
                                    history.execute(world, RemoveEllipsoid::new(from, to));
                                } else {
                                    history.execute(world, RemoveCuboid::new(from, to));
                                }
                                self.delete_anchor = None;
                                self.delete_base = None;
                                hit = None;
                                ui.ctx().request_repaint();
                            }
                            // The cursor gives no corner or height: keep
                            // waiting.
                            _ => {}
                        }
                    }
                    (Some((_, anchor)), Some(corner)) => {
                        if tool == Tool::Oval {
                            history.execute(world, RemoveOval::new(anchor.cell, corner));
                        } else {
                            history.execute(world, RemoveSquare::new(anchor.cell, corner));
                        }
                        self.delete_anchor = None;
                        hit = None;
                        ui.ctx().request_repaint();
                    }
                    // The cursor is off the rectangle's plane: keep waiting.
                    (Some(_), None) => {}
                }
            } else if let Some(target) = hit
                && history.execute(world, RemoveBlock::new(target.cell))
            {
                // Right click deletes the highlighted block. A ground hit
                // targets the virtual cell at `y = -1`, which is never
                // occupied, so it is a no-op.
                hit = None;
                ui.ctx().request_repaint();
            }
        }
        let deleting = self.delete_anchor.is_some();

        self.scene_mesh.update(world, models, textures);

        rendering::paint(
            ui.painter(),
            rect,
            Scene {
                view_proj: self.camera.view_proj(aspect),
                mesh_updates: self.scene_mesh.updates(),
                grid_bounds: world.grid_bounds(),
                // A rectangle or oval being set out replaces the face under
                // the cursor; until the cursor is on its plane it is one
                // cell. A cuboid or ellipsoid with its base set shows as the
                // whole shape it would fill, or as its base while it has no
                // height. A shape of blocks to remove shows the same way, on
                // the faces of those blocks.
                highlight: self
                    .delete_anchor
                    .map(|(_, anchor)| {
                        set_out_shape(tool, anchor, delete_corner, self.delete_base, delete_cuboid)
                    })
                    .or(self.square_anchor.map(|(_, anchor)| {
                        set_out_shape(tool, anchor, square_corner, self.cube_base, cuboid)
                    }))
                    .or(hit.map(|hit| (hit, hit.cell, area_shape(tool))))
                    .map(|(from, to, shape)| Highlight {
                        cell: from.cell,
                        to,
                        face: from.face,
                        shape,
                        color: match tool {
                            _ if deleting => Config::HIGHLIGHT_DELETE_COLOR,
                            Tool::Square => Config::HIGHLIGHT_SQUARE_COLOR,
                            Tool::Oval => Config::HIGHLIGHT_OVAL_COLOR,
                            Tool::Cube => Config::HIGHLIGHT_CUBE_COLOR,
                            Tool::Ellipsoid => Config::HIGHLIGHT_ELLIPSOID_COLOR,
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

/// The shape of the overlay on a face or flat area `tool` is pointed at.
fn area_shape(tool: Tool) -> HighlightShape {
    if tool.fills_round() {
        HighlightShape::Oval
    } else {
        HighlightShape::Rectangle
    }
}

/// The overlay of the shape `tool` is setting out from `anchor`, as the face
/// it starts on, its opposite corner cell and its shape. `corner` is the
/// rectangle's second corner under the cursor, `base` that corner once
/// clicked for a cuboid, and `cuboid` the cuboid's opposite corner cells
/// once it has a height.
fn set_out_shape(
    tool: Tool,
    anchor: FaceHit,
    corner: Option<IVec3>,
    base: Option<IVec3>,
    cuboid: Option<(IVec3, IVec3)>,
) -> (FaceHit, IVec3, HighlightShape) {
    match (cuboid, base) {
        (Some((from, to)), _) => {
            let from = FaceHit {
                cell: from,
                ..anchor
            };
            let shape = if tool == Tool::Ellipsoid {
                HighlightShape::Ellipsoid
            } else {
                HighlightShape::Box
            };
            (from, to, shape)
        }
        (None, Some(base)) => (anchor, base, area_shape(tool)),
        (None, None) => (anchor, corner.unwrap_or(anchor.cell), area_shape(tool)),
    }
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

/// `state` after a quarter turn about the axis through `about`, clockwise as
/// seen looking at that face. The turn is of the block as it is drawn, so it
/// is always possible:
///
/// *   When another state of the block draws the turned block, that state
///     is the result. The states tried are the block's variants, the state
///     without each of `facing`, `axis` and `rotation`, and, for a block
///     built by hand or one without a blockstate file, the state with those
///     properties turned ([`BlockState::rotated`]). Of those that draw it
///     exactly, the one that changes the fewest properties is taken.
/// *   Failing that, a state that draws the same textures in the same places
///     with only their direction differing is the result, when all such
///     states are drawn the same and the turn moves a texture at all: a log
///     on its side,
///     or stairs whose variants keep the planks running one way.
/// *   Otherwise the state keeps its properties and takes the turn as a free
///     turn ([`BlockState::with_turn`]), which is drawn but is not a
///     blockstate.
///
/// `None` only when the turned block is the state itself.
fn rotated(state: &BlockState, about: Face, models: &ModelLibrary) -> Option<BlockState> {
    let free = state.with_turn(state.turn().then(StateRotation::quarter_turn(about)));
    let target = drawn(&free, models);
    let base = state.with_turn(StateRotation::IDENTITY);

    // A block drawn from models has a variant for every state it can be
    // in, so its properties are turned only when it has no blockstate file.
    // A block built by hand (a chest, a head, a sign) reads `facing` and
    // `rotation` without its file listing them.
    let before = drawn(&base, models);
    let from_models = matches!(
        before.block_type(),
        BlockType::Basic(_) | BlockType::Elements
    );
    let mut candidates: Vec<BlockState> = Vec::new();
    if !from_models || !models.is_defined(&state.name) {
        candidates.extend(
            base.with_implicit_orientation(|candidate| {
                drawn(candidate, models).draws_like(&before)
            })
            .rotated(about),
        );
    }
    candidates.extend(models.states(&state.name).into_iter().map(|variant| {
        let mut candidate = base.clone();
        candidate.properties.extend(variant);
        candidate
    }));
    for property in [FACING_PROPERTY, AXIS_PROPERTY, ROTATION_PROPERTY] {
        let mut candidate = base.clone();
        if candidate.properties.remove(property).is_some() {
            candidates.push(candidate);
        }
    }
    // Properties a candidate sets or changes, and ones it drops.
    let changes = |candidate: &BlockState| {
        let set = candidate
            .properties
            .iter()
            .filter(|(name, value)| base.properties.get(*name) != Some(*value));
        let dropped = base
            .properties
            .keys()
            .filter(|name| !candidate.properties.contains_key(*name));
        set.count() + dropped.count()
    };
    let mut seen = std::collections::BTreeSet::new();
    candidates.retain(|candidate| seen.insert(candidate.clone()));
    candidates.sort_by_key(changes);

    let matching = |textured: bool| {
        let wanted = drawn_faces(&target, textured);
        candidates
            .iter()
            .filter(move |candidate| drawn_faces(&drawn(candidate, models), textured) == wanted)
    };
    let exact = matching(true).next();
    let alike = || {
        let moved = drawn_faces(&target, false) != drawn_faces(&drawn(state, models), false);
        let mut alike = matching(false);
        let first = alike.next().filter(|_| moved)?;
        // Several states count as one when they are drawn the same.
        let faces = drawn_faces(&drawn(first, models), true);
        alike
            .all(|other| drawn_faces(&drawn(other, models), true) == faces)
            .then_some(first)
    };
    let turned = exact.or_else(alike).cloned().unwrap_or(free);
    (turned != *state).then_some(turned)
}

fn placement_hit(
    camera: &Camera,
    response: &egui::Response,
    rect: egui::Rect,
    aspect: f32,
    world: &World,
) -> Option<FaceHit> {
    face_at(camera, pointer_pos(response)?, rect, aspect, world)
}

/// Where the pointer clicked this frame, or else where it hovers.
fn pointer_pos(response: &egui::Response) -> Option<egui::Pos2> {
    if response.clicked() || response.secondary_clicked() {
        response.interact_pointer_pos()
    } else {
        response.hover_pos()
    }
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
        ] {
            assert_eq!(
                rotated(&state(id, &[]), about, &models),
                Some(state(id, &[(property, value)])),
                "{id} about {about:?}"
            );
        }
    }

    #[test]
    fn a_turn_no_state_draws_is_kept_as_a_free_turn() {
        let models = models();
        // `rotation` is about the vertical, so a head keeps its state when
        // it is turned about a side and is drawn turned all the same.
        let head = state("creeper_head", &[]);
        for about in [Face::North, Face::East, Face::South, Face::West] {
            let turned = rotated(&head, about, &models).expect("always turns");
            assert_eq!(turned.turn(), StateRotation::quarter_turn(about));
            assert_eq!(turned.with_turn(StateRotation::IDENTITY), head);
            assert!(!drawn(&turned, &models).draws_like(&drawn(&head, &models)));
        }
        // A block drawn from a model is not given a `facing` it does not
        // have.
        assert_eq!(
            rotated(&state("stone", &[]), Face::East, &models),
            Some(state("stone", &[("editor_turn", "north_down")]))
        );
        // A wall head hangs on a side: none of its states lies on its back.
        assert_eq!(
            rotated(&state("creeper_wall_head", &[]), Face::East, &models),
            Some(state("creeper_wall_head", &[("editor_turn", "north_down")]))
        );
    }

    /// A library holding a door as in vanilla: a slab on the west side of
    /// its cell with a variant for each sideways `facing`. The directory is
    /// returned to be removed once the door has been drawn.
    fn door_models() -> (ModelLibrary, std::path::PathBuf) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "minecraft-nbt-editor-viewport-door-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("door.json"),
            r##"{"elements": [{"from": [0, 0, 0], "to": [3, 16, 16], "faces": {
                "down": {"texture": "#edge"}, "up": {"texture": "#top"},
                "north": {"texture": "#edge"}, "south": {"texture": "#edge"},
                "west": {"texture": "#back"}, "east": {"texture": "#front"}
            }}]}"##,
        )
        .unwrap();
        std::fs::write(
            dir.join(crate::constants::MODELS_MANIFEST_FILE),
            r#"{"door": {"file_name": "door.json", "parent": null,
                "textures": {"edge": "edge", "top": "top", "back": "back", "front": "front"},
                "elements_from": "door"}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join(crate::constants::BLOCKSTATES_MANIFEST_FILE),
            r#"{"door": {"variants": [
                {"properties": {"facing": "east"}, "apply": {"model": "door"}},
                {"properties": {"facing": "south"}, "apply": {"model": "door", "y": 90}},
                {"properties": {"facing": "west"}, "apply": {"model": "door", "y": 180}},
                {"properties": {"facing": "north"}, "apply": {"model": "door", "y": 270}}
            ]}}"#,
        )
        .unwrap();
        (ModelLibrary::from_cache_dir(&dir), dir)
    }

    #[test]
    fn a_door_takes_a_variant_about_the_vertical_and_a_free_turn_about_a_side() {
        let (models, dir) = door_models();
        let door = state("door", &[("facing", "east"), ("powered", "false")]);
        let facing = |facing| state("door", &[("facing", facing), ("powered", "false")]);

        // Clicked on its top: the variant that draws it turned.
        assert_eq!(rotated(&door, Face::Up, &models), Some(facing("south")));
        assert_eq!(rotated(&door, Face::Down, &models), Some(facing("north")));

        // Clicked on its front or its edge: no variant lays a door flat or
        // spins it, so it keeps its state and is drawn turned.
        for about in [Face::East, Face::West, Face::North, Face::South] {
            let mut turned = door.clone();
            for quarter_turns in 1..=3 {
                let next = rotated(&turned, about, &models).expect("always turns");
                assert!(!next.turn().is_identity(), "{about:?} {quarter_turns}");
                assert_eq!(next.with_turn(StateRotation::IDENTITY), door);
                assert_ne!(
                    drawn_faces(&drawn(&next, &models), true),
                    drawn_faces(&drawn(&turned, &models), true)
                );
                turned = next;
            }
            // The fourth turn is back at the plain state.
            assert_eq!(rotated(&turned, about, &models), Some(door.clone()));
        }

        // A door lying flat stands up again as the variant it is drawn as.
        let flat = rotated(&door, Face::North, &models).unwrap();
        let upright = rotated(&flat, Face::South, &models);
        assert_eq!(upright, Some(door.clone()));
        std::fs::remove_dir_all(dir).ok();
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
