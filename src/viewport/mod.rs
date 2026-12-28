pub mod camera;
mod key_events;
pub mod raycast;
mod selection;

use eframe::egui;
use glam::{IVec3, Vec3};

use camera::Camera;
use key_events::{cursor_ndc, handle_input};

use crate::block_models::ModelLibrary;
use crate::config::Config;
use crate::current_block::CurrentBlock;
use crate::modals::{FlipModal, GammaModal, MarkGridModal, OffsetModal, Outcome, RotateModal};
use crate::models::has_wall_hanging_geometry::{has_wall_hanging_geometry, wall_hanging_side};
use crate::models::{Block, BlockType, Face, StateRotation};
use crate::rendering::{
    self, Frames, Highlight, HighlightShape, Scene, SceneMesh, drawn_faces, drawn_quads,
};
use crate::shapes::oval_runs;
use crate::textures::TextureLibrary;
use crate::transactions::{
    ChangeVariant, CutBlocks, History, MoveBlocks, PasteBlocks, PlaceBlock, PlaceCuboid,
    PlaceEllipsoid, PlaceOval, PlaceSquare, PushBlocks, RemoveBlock, RemoveCuboid, RemoveEllipsoid,
    RemoveOval, RemoveSquare, RotateBlocks,
};
use crate::ui::left_panel::Tool;
use crate::user_settings::UserSettings;
use crate::variants_constants::{
    AXIS_PROPERTY, FACING_PROPERTY, RAIL_DEFAULT_SHAPE, ROTATION_PROPERTY, SHAPE_PROPERTY,
};
use crate::world::{BlockState, World};

use raycast::FaceHit;
use selection::Selection;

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
    /// The size in cells of the shape an area tool is setting out, as the
    /// hotbar states it. `None` while no shape is being set out.
    shape_size: Option<String>,
    /// The blocks selected with the Select tool, and the copy of them being pasted.
    selection: Selection,
    /// The area tool whose shape the Select tool is setting out, after
    /// Ctrl+H, J, K or L: the blocks in the shape join the selection.
    select_shape: Option<Tool>,
    /// The Offset Selection modal, while it is open.
    offset_modal: Option<OffsetModal>,
    /// How many times the Offset Selection, Flip Selection, Rotate Selection
    /// or Mark Ground modal has been opened.
    offset_modal_opens: u32,
    /// The Flip Selection modal, while it is open.
    flip_modal: Option<FlipModal>,
    /// The Rotate Selection modal, while it is open.
    rotate_modal: Option<RotateModal>,
    /// The Adjust Gamma modal, while it is open.
    gamma_modal: Option<GammaModal>,
    /// The Mark Ground modal, while it is open.
    mark_grid_modal: Option<MarkGridModal>,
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
            shape_size: None,
            selection: Selection::new(),
            select_shape: None,
            offset_modal: None,
            offset_modal_opens: 0,
            flip_modal: None,
            rotate_modal: None,
            gamma_modal: None,
            mark_grid_modal: None,
        }
    }

    /// Whether any of the viewport's modals is open.
    fn modal_open(&self) -> bool {
        self.selection_modal_open() || self.gamma_modal.is_some() || self.mark_grid_modal.is_some()
    }

    /// Whether a modal that acts on the selection is open: Offset, Flip or
    /// Rotate Selection.
    fn selection_modal_open(&self) -> bool {
        self.offset_modal.is_some() || self.flip_modal.is_some() || self.rotate_modal.is_some()
    }

    /// Opens the modal that asks for an X, Y and Z offset and moves the
    /// selected blocks by it on Enter or OK; Escape, Cancel or a click
    /// outside closes it and moves nothing. Does nothing while no block is
    /// selected.
    pub fn begin_offset_selection(&mut self) {
        if !self.selection.is_empty() && !self.selection_modal_open() {
            self.select_shape = None;
            self.selection.end_paste();
            self.offset_modal = Some(OffsetModal::new(self.offset_modal_opens));
            self.offset_modal_opens = self.offset_modal_opens.wrapping_add(1);
        }
    }

    /// Draws the Offset Selection modal while it is open, and moves the
    /// selected blocks and the selection with them once it is confirmed.
    fn show_offset_modal(&mut self, ctx: &egui::Context, world: &mut World, history: &mut History) {
        let Some(modal) = &mut self.offset_modal else {
            return;
        };
        match modal.show(ctx, self.selection.frames().len()) {
            Outcome::Open => {}
            Outcome::Cancelled => self.offset_modal = None,
            Outcome::Confirmed => {
                let offset = modal.offset();
                self.offset_modal = None;
                if history.execute(world, MoveBlocks::new(self.selection.cells(), offset)) {
                    self.selection.shift(offset);
                }
            }
        }
    }

    /// Opens the modal that asks for an axis, a direction along it and an
    /// offset, and on Enter or OK places a mirror image of the selected
    /// blocks beside them in that direction; Escape, Cancel or a click
    /// outside closes it and places nothing. Does nothing while no block is
    /// selected.
    pub fn begin_flip_selection(&mut self) {
        if !self.selection.is_empty() && !self.selection_modal_open() {
            self.select_shape = None;
            self.selection.end_paste();
            self.flip_modal = Some(FlipModal::new(self.offset_modal_opens));
            self.offset_modal_opens = self.offset_modal_opens.wrapping_add(1);
        }
    }

    /// Draws the Flip Selection modal while it is open, and places the
    /// mirror image once it is confirmed: the selection moves to the blocks
    /// placed. Returns the cells the mirror image would fill, to be framed
    /// while the modal is open.
    fn show_flip_modal(
        &mut self,
        ctx: &egui::Context,
        world: &mut World,
        history: &mut History,
    ) -> Option<std::sync::Arc<[IVec3]>> {
        let modal = self.flip_modal.as_mut()?;
        let outcome = modal.show(ctx, self.selection.frames().len());
        let flip = modal.flip(self.selection.cells());
        let blocks = flip.image(world);
        match outcome {
            Outcome::Open => return Some(blocks.into_iter().map(|(cell, _)| cell).collect()),
            Outcome::Cancelled => self.flip_modal = None,
            Outcome::Confirmed => {
                self.flip_modal = None;
                // As with a paste: occupied cells are left alone, and only the
                // cells filled are selected.
                let placed: Vec<IVec3> = blocks
                    .iter()
                    .map(|(cell, _)| *cell)
                    .filter(|cell| !world.is_occupied(*cell))
                    .collect();
                if history.execute(world, flip) {
                    self.selection.replace(placed);
                }
            }
        }
        None
    }

    /// Opens the modal that asks for an axis and an angle, and on Enter or
    /// OK turns the selected blocks about that axis through a pivot cell,
    /// which starts at their centre of gravity and can be changed
    /// in the modal; Escape, Cancel or a click outside closes it and
    /// turns nothing. Does nothing while no block is selected.
    pub fn begin_rotate_selection(&mut self) {
        if !self.selection_modal_open()
            && let Some(pivot) = RotateBlocks::centre(&self.selection.cells())
        {
            self.select_shape = None;
            self.selection.end_paste();
            self.rotate_modal = Some(RotateModal::new(self.offset_modal_opens, pivot));
            self.offset_modal_opens = self.offset_modal_opens.wrapping_add(1);
        }
    }

    /// Draws the Rotate Selection modal while it is open, and turns the
    /// selected blocks once it is confirmed: the selection moves with them,
    /// and each block's state is turned as the Rotate tool turns it
    /// ([`rotated`]), by the quarter turns the rotation gives that block. Returns the
    /// cells the turned blocks would fill, to be framed while the modal is
    /// open.
    fn show_rotate_modal(
        &mut self,
        ctx: &egui::Context,
        world: &mut World,
        history: &mut History,
        models: &ModelLibrary,
    ) -> Option<std::sync::Arc<[IVec3]>> {
        let modal = self.rotate_modal.as_mut()?;
        let outcome = modal.show(ctx, self.selection.frames().len());
        let rotation: RotateBlocks = modal.rotation(self.selection.cells());
        let image = rotation.image(world);
        let targets = image.iter().map(|block| block.to);
        match outcome {
            Outcome::Open => return Some(targets.collect()),
            Outcome::Cancelled => self.rotate_modal = None,
            Outcome::Confirmed => {
                self.rotate_modal = None;
                let about = rotation.about();
                let mut turned = std::collections::HashMap::new();
                for block in image.iter().filter(|block| block.quarter_turns != 0) {
                    let Some(state) = world.get(block.from) else {
                        continue;
                    };
                    turned
                        .entry((state.clone(), block.quarter_turns))
                        .or_insert_with(|| {
                            (0..block.quarter_turns).fold(state.clone(), |state, _| {
                                rotated(&state, about, models).unwrap_or(state)
                            })
                        });
                }
                let targets: Vec<IVec3> = targets.collect();
                if history.execute(world, rotation.with_states(turned)) {
                    self.selection.replace(targets);
                }
            }
        }
        None
    }

    /// Opens the modal that changes the gamma the blocks are drawn with. The
    /// view follows the slider as it moves; Enter or OK keeps the new gamma
    /// and saves it for later sessions, and Escape, Cancel or a click
    /// outside goes back to the old one.
    pub fn begin_adjust_gamma(&mut self, settings: &UserSettings) {
        if !self.modal_open() {
            self.gamma_modal = Some(GammaModal::new(settings));
        }
    }

    /// Opens the modal that asks for the corner cells of the marked ground,
    /// and shows it. The view follows the fields as they change; Enter or OK
    /// keeps it shown and saves it for later sessions, and Escape, Cancel or
    /// a click outside goes back to how it was.
    pub fn begin_mark_grid(&mut self, settings: &UserSettings) {
        if !self.modal_open() {
            self.mark_grid_modal = Some(MarkGridModal::new(settings, self.offset_modal_opens));
            self.offset_modal_opens = self.offset_modal_opens.wrapping_add(1);
        }
    }

    /// Draws the Mark Ground modal while it is open.
    fn show_mark_grid_modal(&mut self, ctx: &egui::Context, settings: &mut UserSettings) {
        if let Some(modal) = &mut self.mark_grid_modal
            && modal.show(ctx, settings) != Outcome::Open
        {
            self.mark_grid_modal = None;
        }
    }

    /// Draws the Adjust Gamma modal while it is open.
    fn show_gamma_modal(&mut self, ctx: &egui::Context, settings: &mut UserSettings) {
        if let Some(modal) = &mut self.gamma_modal
            && modal.show(ctx, settings) != Outcome::Open
        {
            self.gamma_modal = None;
        }
    }

    /// Has the Select tool set out one shape as the area tool `shape` does,
    /// in the layer of the clicked block as when that tool removes blocks.
    /// The blocks in the finished shape are added to the selection. Escape
    /// or a right click drops the shape. Ignored for a tool that sets out no
    /// shape.
    pub fn begin_select_shape(&mut self, shape: Tool) {
        if shape.fills_area() {
            self.select_shape = Some(shape);
        }
    }

    /// The area tool whose shape the Select tool is setting out.
    pub fn select_shape(&self) -> Option<Tool> {
        self.select_shape
    }

    /// The size in cells of the shape an area tool is setting out to place
    /// or remove, such as `X 5 × Z 3`. `None` while no shape is being set
    /// out.
    pub fn shape_size(&self) -> Option<&str> {
        self.shape_size.as_deref()
    }

    /// Points the camera at everything in `world`. Does nothing when it is
    /// empty.
    pub fn frame_world(&mut self, world: &World) {
        if let Some((min, max)) = world.bounds() {
            // A cell spans one unit from its position.
            self.camera.frame(min.as_vec3(), (max + 1).as_vec3());
        }
    }

    /// Deselects every block, for when the world has been replaced. The
    /// copy taken with Ctrl+C is kept, so it can be pasted into the new
    /// world; a paste being positioned is dropped.
    pub fn clear_selection(&mut self) {
        self.selection.clear();
    }

    /// Selects every block in `world`. A shape the Select tool is setting
    /// out is dropped.
    pub fn select_all(&mut self, world: &World) {
        self.select_shape = None;
        self.selection.replace(world.blocks().map(|(cell, _)| cell));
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
        current_block: &mut CurrentBlock,
        models: &ModelLibrary,
        textures: &TextureLibrary,
        settings: &mut UserSettings,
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

        let hit = placement_hit(&self.camera, &response, rect, aspect, world);

        // Ctrl+C copies the selected blocks and Ctrl+V starts positioning
        // the copy: a left click pastes it against the face under the
        // cursor, a right click or Escape drops it. Until then clicks do not
        // reach the tool.
        self.selection.prune(world);
        self.show_offset_modal(ui.ctx(), world, history);
        let flip_preview = self.show_flip_modal(ui.ctx(), world, history);
        let rotate_preview = self.show_rotate_modal(ui.ctx(), world, history, models);
        self.show_gamma_modal(ui.ctx(), settings);
        self.show_mark_grid_modal(ui.ctx(), settings);
        let (copy, cut, paste) = clipboard_commands(ui);
        // A modal that acts on the selection keeps its blocks in place.
        let cut = cut && !self.selection_modal_open();
        if copy || cut {
            let count = self.selection.copy(world);
            if count > 0 {
                // Ctrl+V reaches the editor only while the system clipboard
                // holds text.
                let verb = if cut { "cut" } else { "copied" };
                ui.ctx()
                    .copy_text(format!("{count} blocks {verb} in the NBT editor"));
                // Ctrl+X takes the selected blocks out of the world and
                // goes straight to positioning them, as after Ctrl+V.
                // Dropping the paste leaves them cut: Ctrl+V picks them up
                // again and Ctrl+Z puts them back.
                if cut && history.execute(world, CutBlocks::new(self.selection.cells())) {
                    self.select_shape = None;
                    self.selection.clear();
                    self.selection.begin_paste();
                }
            }
        }
        if paste {
            self.selection.begin_paste();
        }
        let pasting = self.selection.is_pasting();
        let clicked = response.clicked() && !pasting;
        let secondary_clicked = response.secondary_clicked() && !pasting;
        let escape = key_pressed(ui, egui::Key::Escape) && !pasting;
        // A shape the Select tool is setting out is dropped by Escape, a
        // right click, or leaving the tool.
        if tool != Tool::Select {
            self.select_shape = None;
        }
        let shape_cancelled = self.select_shape.is_some() && (secondary_clicked || escape);
        if shape_cancelled {
            self.select_shape = None;
        }
        // A click with the Select tool selects the block under the cursor,
        // or nothing when there is none; with Ctrl held it adds the block to
        // the selection. While it sets out a shape, clicks go to the shape.
        if tool == Tool::Select && self.select_shape.is_none() && clicked {
            let block = hit
                .map(|hit| hit.cell)
                .filter(|cell| world.is_occupied(*cell));
            let adding = ui.input(|input| input.modifiers.command);
            self.selection.pick(block, adding);
            // A block selected on its own becomes the current block, as it
            // is: variant and rotation included.
            if !adding && let Some(state) = block.and_then(|cell| world.get(cell)).cloned() {
                current_block.placed(&state, models);
            }
        }
        let paste_origin = hit.and_then(|hit| self.selection.paste_origin(hit));
        if pasting {
            if response.secondary_clicked() || key_pressed(ui, egui::Key::Escape) {
                self.selection.end_paste();
            } else if response.clicked()
                && let Some(origin) = paste_origin
            {
                // The selection moves to the blocks the paste places: the
                // cells it fills, not the occupied ones it leaves alone.
                let blocks = self.selection.pasted_at(origin);
                let placed: Vec<IVec3> = blocks
                    .iter()
                    .map(|(cell, _)| *cell)
                    .filter(|cell| !world.is_occupied(*cell))
                    .collect();
                if history.execute(world, PasteBlocks::new(blocks)) {
                    self.selection.replace(placed);
                }
                self.selection.end_paste();
            }
        }
        let mut frames = vec![Frames {
            cells: self.selection.frames(),
            offset: IVec3::ZERO,
            color: Config::SELECTION_FRAME_COLOR,
        }];
        for cells in flip_preview.into_iter().chain(rotate_preview) {
            frames.push(Frames {
                cells,
                offset: IVec3::ZERO,
                color: Config::PASTE_FRAME_COLOR,
            });
        }
        if let (Some(cells), Some(offset)) = (self.selection.paste_frames(), paste_origin) {
            frames.push(Frames {
                cells,
                offset,
                color: Config::PASTE_FRAME_COLOR,
            });
        }

        // While the Select tool sets out a shape, the area tool it borrows
        // stands in for it. The shape is set out with left clicks, as that
        // tool sets out a shape of blocks to remove with right clicks.
        let selecting = self.select_shape.is_some();
        let tool = self.select_shape.unwrap_or(tool);

        // The Rotate, Variant, Push, Flip and Duplicate tools act on blocks
        // only, so they ignore the ground.
        let hit = hit.filter(|hit| !tool.targets_blocks_only() || world.is_occupied(hit.cell));

        // Q: return the camera to the view it starts with.
        if key_pressed(ui, egui::Key::Q) {
            self.reset_view();
        }

        // The rectangle of the Square or Oval tool, and the cuboid of the
        // Cube or Ellipsoid tool at either stage, is dropped by Escape, a
        // right click, or leaving the tool.
        let square_cancelled = self.square_anchor.is_some() && (secondary_clicked || escape);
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
        // dropped by Escape, a left click, or leaving the tool. A shape of
        // blocks to select is set out with left clicks instead.
        let delete_cancelled = self.delete_anchor.is_some() && ((clicked && !selecting) || escape);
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
        // Blocks to remove are in the layer of the clicked block. The ground
        // has none in its own virtual cells, so there it is the layer
        // outside the face: the cells against the ground on the viewer's
        // side, where blocks placed on it go.
        let delete_lift = match self.delete_anchor {
            Some((_, anchor)) if !world.is_occupied(anchor.cell) => anchor.face.offset(),
            _ => IVec3::ZERO,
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
        // The opposite corner cells of the cuboid being filled, whose base
        // is in the cells outside the face: layer 1.
        let cuboid = self
            .square_anchor
            .zip(self.cube_base)
            .and_then(|((_, anchor), base)| {
                Some((
                    anchor.cell + anchor.face.offset(),
                    far_corner(anchor, base, 1)?,
                ))
            });
        // The opposite corner cells of the cuboid of blocks being removed,
        // whose base is in the layer of the clicked block.
        let delete_cuboid =
            self.delete_anchor
                .zip(self.delete_base)
                .and_then(|((_, anchor), base)| {
                    // The base's own layer: 0 for a block's, 1 on the ground.
                    let first = delete_lift.dot(anchor.face.offset());
                    Some((anchor.cell + delete_lift, far_corner(anchor, base, first)?))
                });
        if tool.fills_area()
            && clicked
            && !selecting
            && !delete_cancelled
            && let Some(state) = current_block.state()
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
                    let lift = anchor.face.offset();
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
        } else if clicked && let Some(hit) = hit {
            // A block a tool derives and places, or changes, becomes the
            // current block.
            let mut placed = None;
            match (tool, current_block.state().cloned()) {
                // Handled above.
                (Tool::Square | Tool::Oval | Tool::Cube | Tool::Ellipsoid | Tool::Select, _) => {}
                (Tool::Rotate, _) => {
                    let turned = world
                        .get(hit.cell)
                        .and_then(|state| rotated(state, hit.face, models));
                    if let Some(turned) = turned
                        && history.execute(
                            world,
                            ChangeVariant::new(hit.cell, turned.properties.clone()),
                        )
                    {
                        placed = Some(turned);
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
                        let cell = hit.placement_cell();
                        if history.execute(world, PlaceBlock::new(cell, mirrored.clone())) {
                            placed = Some(mirrored);
                        }
                    }
                }
                (Tool::Duplicate, _) => {
                    if let Some(state) = world.get(hit.cell).cloned() {
                        let cell = hit.placement_cell();
                        if history.execute(world, PlaceBlock::new(cell, state.clone())) {
                            placed = Some(state);
                        }
                    }
                }
                (Tool::Variant, _) => {
                    let next = world.get(hit.cell).and_then(|state| {
                        let properties = models.next_variant(&state.name, &state.properties)?;
                        Some(BlockState {
                            name: state.name.clone(),
                            properties,
                        })
                    });
                    if let Some(next) = next
                        && history
                            .execute(world, ChangeVariant::new(hit.cell, next.properties.clone()))
                    {
                        placed = Some(next);
                    }
                }
                (Tool::Place, Some(state)) => {
                    history.execute(world, PlaceBlock::new(hit.placement_cell(), state));
                }
                (Tool::Extend, Some(_)) => {
                    // Shaped and turned from the variant chosen with Tab,
                    // not from the last block placed, so the bottom always
                    // goes to the hit face.
                    let Some(state) = current_block.chosen_state() else {
                        return;
                    };
                    let cell = hit.placement_cell();
                    // Without a pointer position the part is the middle one.
                    let part = response.interact_pointer_pos().map_or(IVec3::ZERO, |pos| {
                        hit.placement_part(hit_point(&self.camera, pos, rect, aspect, hit))
                    });
                    let state = resting_on(&state, hit.face, part, models);
                    if history.execute(world, PlaceBlock::new(cell, state.clone())) {
                        placed = Some(state);
                    }
                }
                (Tool::Place | Tool::Extend, None) => {}
            }
            if let Some(state) = placed
                && current_block.placed(&state, models)
            {
                // The hotbar is laid out before the viewport, so it shows
                // the new current block on the next frame.
                ui.ctx().request_repaint();
            }
        }

        let mut hit = hit;
        let area_click = if selecting {
            clicked
        } else {
            secondary_clicked && !square_cancelled && !shape_cancelled
        };
        if area_click {
            if tool.fills_area() {
                // Right click with an area tool sets out a rectangle in the
                // layer of the clicked block: the first click is one corner,
                // the second the opposite one. With the Square or Oval tool
                // the blocks in it, or in the oval inscribed in it, are
                // removed. With the Cube or Ellipsoid tool it is the base of
                // a cuboid, and a third click removes the blocks in that, or
                // in the ellipsoid inscribed in it. While the Select tool
                // sets out the shape, left clicks do, and the blocks join
                // the selection instead.
                match (self.delete_anchor, delete_corner) {
                    (None, _) => self.delete_anchor = hit.map(|hit| (tool, hit)),
                    (Some(_), corner) if tool.fills_volume() => {
                        match (self.delete_base, corner, delete_cuboid) {
                            (None, Some(corner), _) => self.delete_base = Some(corner),
                            (Some(_), _, Some((from, to))) => {
                                if selecting {
                                    self.selection.add(blocks_in(tool, from, to, world));
                                    self.select_shape = None;
                                } else if tool == Tool::Ellipsoid {
                                    history.execute(world, RemoveEllipsoid::new(from, to));
                                    hit = None;
                                } else {
                                    history.execute(world, RemoveCuboid::new(from, to));
                                    hit = None;
                                }
                                self.delete_anchor = None;
                                self.delete_base = None;
                                ui.ctx().request_repaint();
                            }
                            // The cursor gives no corner or height: keep
                            // waiting.
                            _ => {}
                        }
                    }
                    (Some((_, anchor)), Some(corner)) => {
                        let (from, to) = (anchor.cell + delete_lift, corner + delete_lift);
                        if selecting {
                            self.selection.add(blocks_in(tool, from, to, world));
                            self.select_shape = None;
                        } else if tool == Tool::Oval {
                            history.execute(world, RemoveOval::new(from, to));
                            hit = None;
                        } else {
                            history.execute(world, RemoveSquare::new(from, to));
                            hit = None;
                        }
                        self.delete_anchor = None;
                        ui.ctx().request_repaint();
                    }
                    // The cursor is off the rectangle's plane: keep waiting.
                    (Some(_), None) => {}
                }
            } else if tool == Tool::Select {
                // Right click with the Select tool deselects the block under
                // the cursor and leaves the block itself alone. The frames
                // for this frame are already collected, so the change shows
                // on the next one.
                if let Some(target) = hit
                    && self.selection.remove(target.cell)
                {
                    ui.ctx().request_repaint();
                }
            } else if tool == Tool::Variant {
                // Right click with the Variant tool runs the cycle backwards:
                // the block changes to its previous variant, and becomes the
                // current block as a left click's does.
                let previous = hit.and_then(|target| {
                    let state = world.get(target.cell)?;
                    let properties = models.previous_variant(&state.name, &state.properties)?;
                    Some((
                        target.cell,
                        BlockState {
                            name: state.name.clone(),
                            properties,
                        },
                    ))
                });
                if let Some((cell, previous)) = previous
                    && history.execute(world, ChangeVariant::new(cell, previous.properties.clone()))
                {
                    current_block.placed(&previous, models);
                    ui.ctx().request_repaint();
                }
            } else if let Some(target) = hit
                && history.execute(world, RemoveBlock::new(target.cell))
            {
                // Right click deletes the highlighted block. A ground hit
                // targets a virtual cell, which is not occupied, so it is a
                // no-op.
                hit = None;
                ui.ctx().request_repaint();
            }
        }
        let deleting = self.delete_anchor.is_some();

        self.scene_mesh.update(world, models, textures);

        // The shape being set out, to remove blocks or else to place them.
        let set_out = self
            .delete_anchor
            .map(|(_, anchor)| {
                set_out_shape(tool, anchor, delete_corner, self.delete_base, delete_cuboid)
            })
            .or(self.square_anchor.map(|(_, anchor)| {
                set_out_shape(tool, anchor, square_corner, self.cube_base, cuboid)
            }));
        let shape_size = set_out.map(|(from, to, _)| size_label(tool, from, to));
        if shape_size != self.shape_size {
            self.shape_size = shape_size;
            // The hotbar is laid out before the viewport, so it shows the
            // new size on the next frame.
            ui.ctx().request_repaint();
        }

        rendering::paint(
            ui.painter(),
            rect,
            Scene {
                view_proj: self.camera.view_proj(aspect),
                gamma: settings.gamma,
                mesh_updates: self.scene_mesh.updates(),
                grid_bounds: world.grid_bounds(),
                show_grid: settings.show_grid,
                grid_mark: settings.show_marked_ground.then_some(settings.grid_mark),
                show_axes: settings.show_axes,
                // A rectangle or oval being set out replaces the face under
                // the cursor; until the cursor is on its plane it is one
                // cell. A cuboid or ellipsoid with its base set shows as the
                // whole shape it would fill, or as its base while it has no
                // height. A shape of blocks to remove shows the same way, on
                // the faces of those blocks. A paste being positioned shows
                // its frames alone.
                highlight: set_out
                    .filter(|_| !pasting)
                    .or(hit
                        .filter(|_| !pasting)
                        .map(|hit| (hit, hit.cell, area_shape(tool))))
                    .map(|(from, to, shape)| Highlight {
                        cell: from.cell,
                        to,
                        face: from.face,
                        shape,
                        color: match tool {
                            _ if selecting => Config::HIGHLIGHT_SELECT_COLOR,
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
                            Tool::Select => Config::HIGHLIGHT_SELECT_COLOR,
                        },
                    }),
                frames,
            },
        );
    }
}

/// Whether the keyboard belongs to something other than the editor's
/// shortcuts: a text field has keyboard focus, or a modal is open.
pub fn keyboard_taken(ctx: &egui::Context) -> bool {
    ctx.egui_wants_keyboard_input() || ctx.memory(|memory| memory.top_modal_layer().is_some())
}

/// Whether `key` went down this frame. Key repeat is ignored, and so is any
/// key while a text field has keyboard focus or a modal is open, so typing in
/// the search box does not trigger viewport shortcuts.
pub fn key_pressed(ui: &egui::Ui, key: egui::Key) -> bool {
    if keyboard_taken(ui.ctx()) {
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

/// Whether Ctrl+C, Ctrl+X and Ctrl+V were pressed this frame. egui reports
/// them as copy, cut and paste events, not as keys. All are left to a text
/// field that has keyboard focus.
fn clipboard_commands(ui: &egui::Ui) -> (bool, bool, bool) {
    if keyboard_taken(ui.ctx()) {
        return (false, false, false);
    }
    ui.input(|input| {
        let any = |wanted: fn(&egui::Event) -> bool| input.events.iter().any(wanted);
        (
            any(|event| matches!(event, egui::Event::Copy)),
            any(|event| matches!(event, egui::Event::Cut)),
            any(|event| matches!(event, egui::Event::Paste(_))),
        )
    })
}

/// The occupied cells of the shape the area tool `tool` fills in the box of
/// cells with opposite corner cells `from` and `to`, in any order: the whole
/// box, or the oval or ellipsoid inscribed in it.
fn blocks_in(tool: Tool, from: IVec3, to: IVec3, world: &World) -> Vec<IVec3> {
    let runs = if tool.fills_round() {
        oval_runs(from, to)
    } else {
        vec![(from.min(to), from.max(to))]
    };
    let mut cells = Vec::new();
    for (start, end) in runs {
        for x in start.x..=end.x {
            for y in start.y..=end.y {
                for z in start.z..=end.z {
                    let cell = IVec3::new(x, y, z);
                    if world.is_occupied(cell) {
                        cells.push(cell);
                    }
                }
            }
        }
    }
    cells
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

/// The size in cells of the shape `tool` is setting out between the cell of
/// `from` and the cell `to`, one count for each axis it spans: `X 5 × Z 3`
/// for a flat shape on the ground, `X 5 × Y 2 × Z 3` for one with a height.
/// A flat shape leaves out the axis square to the face it lies on.
fn size_label(tool: Tool, from: FaceHit, to: IVec3) -> String {
    let size = (to - from.cell).abs() + IVec3::ONE;
    let normal = from.face.offset();
    (0..3)
        .filter(|axis| tool.fills_volume() || normal[*axis] == 0)
        .map(|axis| format!("{} {}", ["X", "Y", "Z"][axis], size[axis]))
        .collect::<Vec<_>>()
        .join(" × ")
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

/// `state` as the Extend tool places it against `face`, the face of the
/// neighbouring block its cell sits against: always with the bottom of the
/// block on that face. `part` is the part of the cell that was clicked
/// ([`FaceHit::placement_part`]).
///
/// The block is first stood upright ([`upright`]) and shaped as if `face`
/// were the floor under it: a stair takes the shape that sits in the clicked
/// part ([`BlockState::stairs_in`]), a fence or wall is joined towards it
/// ([`BlockState::fence_in`], [`BlockState::wall_in`]). It is then turned as
/// it is drawn ([`rotated`]) so its bottom goes from the floor to `face`: not
/// at all on top of a block, a quarter turn against a side, a half turn
/// under one. A turn no blockstate draws is kept as a free turn.
///
/// A block that is drawn hanging on a side of its cell ([`hanging_side`])
/// is the exception: against a side face it is hung on that wall instead
/// ([`hung_on`]). A rail is another: it is only shaped, never turned
/// ([`rail_resting_on`]).
fn resting_on(state: &BlockState, face: Face, part: IVec3, models: &ModelLibrary) -> BlockState {
    if let Some(rail) = rail_resting_on(state, face, part, models) {
        return rail;
    }
    if let Some(hung) = hung_on(state, face, models) {
        return hung;
    }
    let (about, quarter_turns) = floor_turn(face);
    // The clicked part as the block sees it before it is turned.
    let back = StateRotation::quarter_turn(about.opposite());
    let part = (0..quarter_turns).fold(part, |part, _| back.turn_offset(part));

    let mut placed = upright(state, models);
    if let Some(shaped) = placed
        .stairs_in(part)
        .or_else(|| placed.fence_in(part))
        .or_else(|| placed.wall_in(part))
    {
        placed = shaped;
    }
    for _ in 0..quarter_turns {
        if let Some(turned) = rotated(&placed, about, models) {
            placed = turned;
        }
    }
    placed
}

/// `state` as the Extend tool lays it on `face` when it is a rail
/// ([`BlockState::rail_on`]), clicked in `part` of its cell as the world
/// sees it. A shape the block has no variant for (powered, detector and
/// activator rails have no curves) gives [`RAIL_DEFAULT_SHAPE`] instead.
/// `None` for a state that is not a rail.
fn rail_resting_on(
    state: &BlockState,
    face: Face,
    part: IVec3,
    models: &ModelLibrary,
) -> Option<BlockState> {
    let mut rail = state.rail_on(face, part)?;
    let states = models.states(&rail.name);
    let shape = rail.properties.get(SHAPE_PROPERTY);
    if !states.is_empty()
        && !states
            .iter()
            .any(|variant| variant.get(SHAPE_PROPERTY) == shape)
    {
        rail.properties
            .insert(SHAPE_PROPERTY.to_owned(), RAIL_DEFAULT_SHAPE.to_owned());
    }
    Some(rail)
}

/// The side of its cell that `block` is drawn hanging on
/// ([`wall_hanging_side`]).
fn hanging_side(block: &Block) -> Option<Face> {
    wall_hanging_side(&drawn_quads(block))
}

/// `state` as the Extend tool hangs it on the side `face` of the block
/// beside it: turned about the vertical as it is drawn ([`rotated`]) until
/// the side it hangs on ([`hanging_side`]) is the one against `face`. `None`
/// for a block that is not drawn hanging on a side, for one no turn brings
/// to that side, and for the top or bottom of a block, which nothing hangs
/// on.
fn hung_on(state: &BlockState, face: Face, models: &ModelLibrary) -> Option<BlockState> {
    if face.offset().y != 0 {
        return None;
    }
    let mut hung = state.with_turn(StateRotation::IDENTITY);
    if !has_wall_hanging_geometry(&drawn_quads(&drawn(&hung, models))) {
        return None;
    }
    for _ in 0..4 {
        if hanging_side(&drawn(&hung, models)) == Some(face.opposite()) {
            return Some(hung);
        }
        hung = rotated(&hung, Face::Up, models)?;
    }
    None
}

/// The quarter turns that carry a block's bottom from the floor to `face` of
/// the block beside it: the axis they are about ([`rotated`]) and how many.
fn floor_turn(face: Face) -> (Face, usize) {
    match face {
        Face::Up => (Face::East, 0),
        Face::Down => (Face::East, 2),
        side => (
            Face::ALL
                .into_iter()
                .find(|about| Face::Up.turned_about(*about) == side)
                .unwrap_or(Face::East),
            1,
        ),
    }
}

/// `state` standing upright, when the block has a state that says so: `axis`
/// set to `y`, or else `facing` set to `up`. A block whose `facing` only
/// turns it about the vertical (a furnace, a door, a stair) is upright as
/// it is.
fn upright(state: &BlockState, models: &ModelLibrary) -> BlockState {
    let states = models.states(&state.name);
    for (property, value) in [(AXIS_PROPERTY, "y"), (FACING_PROPERTY, "up")] {
        if state.properties.contains_key(property) {
            let mut out = state.clone();
            if states
                .iter()
                .any(|variant| variant.get(property).is_some_and(|v| v == value))
            {
                out.properties.insert(property.to_owned(), value.to_owned());
            }
            return out;
        }
    }
    state.clone()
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
                "minecraft:block/cube": {"file_name": "cube.json", "parent": null, "textures": {},
                         "elements_from": "minecraft:block/cube"},
                "minecraft:block/stone": {"file_name": "stone.json", "parent": "minecraft:block/cube",
                          "textures": {"all": "minecraft:block/stone"}, "elements_from": "minecraft:block/cube"},
                "minecraft:block/skull": {"file_name": "skull.json", "parent": null,
                          "textures": {"particle": "minecraft:block/soul_sand"}, "elements_from": null}
            }"#,
        )
        .unwrap();
        let entity =
            r#"{"variants": [{"properties": {}, "apply": {"model": "minecraft:block/skull"}}]}"#;
        std::fs::write(
            dir.join(crate::constants::BLOCKSTATES_MANIFEST_FILE),
            format!(
                r#"{{
                    "minecraft:stone": {{"variants": [{{"properties": {{}}, "apply": {{"model": "minecraft:block/stone"}}}}]}},
                    "minecraft:creeper_head": {entity}, "minecraft:creeper_wall_head": {entity},
                    "minecraft:oak_sign": {entity}, "minecraft:oak_wall_sign": {entity},
                    "minecraft:chest": {entity}
                }}"#
            ),
        )
        .unwrap();
        // The signs are in the tags vanilla lists them in.
        std::fs::write(
            dir.join(crate::constants::BLOCK_TAGS_MANIFEST_FILE),
            r#"{
                "minecraft:standing_signs": ["minecraft:oak_sign"],
                "minecraft:wall_signs": ["minecraft:oak_wall_sign"]
            }"#,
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
    fn a_selection_shape_takes_the_blocks_in_it_and_no_empty_cell() {
        let mut world = World::new();
        for x in 0..7 {
            for z in 0..7 {
                world.place(IVec3::new(x, 0, z), &state("stone", &[]));
            }
        }
        let (from, to) = (IVec3::new(6, 0, 0), IVec3::new(0, 1, 6));
        // The layer above is empty.
        assert_eq!(blocks_in(Tool::Cube, from, to, &world).len(), 49);
        assert_eq!(
            blocks_in(Tool::Square, from, IVec3::new(2, 0, 1), &world).len(),
            10
        );
        let oval = blocks_in(Tool::Oval, from, IVec3::new(0, 0, 6), &world);
        assert_eq!(oval.len(), 3 + 5 + 7 + 7 + 7 + 5 + 3);
        assert!(!oval.contains(&IVec3::ZERO));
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
            r#"{"minecraft:block/door": {"file_name": "door.json", "parent": null,
                "textures": {"edge": "minecraft:block/edge", "top": "minecraft:block/top", "back": "minecraft:block/back", "front": "minecraft:block/front"},
                "elements_from": "minecraft:block/door"}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join(crate::constants::BLOCKSTATES_MANIFEST_FILE),
            r#"{"minecraft:door": {"variants": [
                {"properties": {"facing": "east"}, "apply": {"model": "minecraft:block/door"}},
                {"properties": {"facing": "south"}, "apply": {"model": "minecraft:block/door", "y": 90}},
                {"properties": {"facing": "west"}, "apply": {"model": "minecraft:block/door", "y": 180}},
                {"properties": {"facing": "north"}, "apply": {"model": "minecraft:block/door", "y": 270}}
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
    fn extend_rests_the_bottom_of_a_door_on_every_face() {
        let (models, dir) = door_models();
        let door = state("door", &[("facing", "south"), ("powered", "false")]);
        for face in Face::ALL {
            let placed = resting_on(&door, face, -face.offset(), &models);
            // The door keeps its state, and its bottom is against the face.
            assert_eq!(placed.with_turn(StateRotation::IDENTITY), door, "{face:?}");
            assert_eq!(
                Face::Down.rotate(placed.turn()),
                face.opposite(),
                "{face:?}"
            );
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn extend_shapes_a_fence_by_the_clicked_part_before_turning_it() {
        let models = models();
        let fence = BlockState::new(
            "oak_fence",
            ["north", "east", "south", "west"]
                .map(|side| (side.to_owned(), "false".to_owned()))
                .into(),
        );
        // On top of a block: joined towards the clicked edge, not turned.
        let part = IVec3::new(1, -1, 0);
        assert_eq!(
            Some(resting_on(&fence, Face::Up, part, &models)),
            fence.fence_in(part)
        );
        // Against the east face, clicked at its top edge: the post sticks
        // out of the face and its one arm points up.
        let placed = resting_on(&fence, Face::East, IVec3::new(-1, 1, 0), &models);
        assert_eq!(Face::Down.rotate(placed.turn()), Face::West);
        let arms: Vec<Face> = Face::ALL
            .into_iter()
            .filter(|side| {
                placed
                    .properties
                    .get(side.name())
                    .is_some_and(|v| v == "true")
            })
            .collect();
        assert_eq!(arms.len(), 1);
        assert_eq!(arms[0].rotate(placed.turn()), Face::Up);
    }

    #[test]
    fn extend_lays_a_rail_by_its_shape_and_never_turns_it() {
        // A powered rail as in vanilla: straights and slopes, no curves.
        let dir = std::env::temp_dir().join(format!(
            "minecraft-nbt-editor-viewport-rail-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(crate::constants::MODELS_MANIFEST_FILE), "{}").unwrap();
        let variants: Vec<String> = ["true", "false"]
            .iter()
            .flat_map(|powered| {
                [
                    "north_south",
                    "east_west",
                    "ascending_east",
                    "ascending_west",
                    "ascending_north",
                    "ascending_south",
                ]
                .map(|shape| {
                    format!(
                        r#"{{"properties": {{"powered": "{powered}", "shape": "{shape}"}}, "apply": {{"model": "minecraft:block/powered_rail"}}}}"#
                    )
                })
            })
            .collect();
        std::fs::write(
            dir.join(crate::constants::BLOCKSTATES_MANIFEST_FILE),
            format!(
                r#"{{"minecraft:powered_rail": {{"variants": [{}]}}}}"#,
                variants.join(",")
            ),
        )
        .unwrap();
        let models = ModelLibrary::from_cache_dir(&dir);
        let rail = |shape: &str| state("powered_rail", &[("powered", "false"), ("shape", shape)]);
        let selected = rail("east_west");

        // A corner would be a curve, which this rail has none of.
        assert_eq!(
            resting_on(&selected, Face::Up, IVec3::new(1, -1, 1), &models),
            rail("north_south")
        );
        assert_eq!(
            resting_on(&selected, Face::Up, IVec3::new(1, -1, 0), &models),
            rail("east_west")
        );
        // Against a side: climbs it, with no free turn.
        for face in [Face::North, Face::East, Face::South, Face::West] {
            let placed = resting_on(&selected, face, -face.offset(), &models);
            assert!(placed.turn().is_identity(), "{face:?}");
            assert_eq!(
                placed,
                rail(&format!("ascending_{}", face.opposite().name())),
                "{face:?}"
            );
        }
        assert_eq!(
            resting_on(&selected, Face::Down, IVec3::Y, &models),
            rail("north_south")
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn extend_hangs_a_block_drawn_on_a_wall_by_the_side_it_hangs_on() {
        let models = models();
        // Vanilla's default wall head faces north: it hangs on the south.
        let head = state("creeper_wall_head", &[]);
        assert_eq!(hanging_side(&drawn(&head, &models)), Some(Face::South));
        for face in [Face::North, Face::East, Face::South, Face::West] {
            let placed = resting_on(&head, face, IVec3::ZERO, &models);
            // Upright, against the hit face.
            assert!(placed.turn().is_identity(), "{face:?}");
            assert_eq!(
                hanging_side(&drawn(&placed, &models)),
                Some(face.opposite()),
                "{face:?}"
            );
            // Nothing hangs on a floor or a ceiling.
            assert_eq!(hung_on(&head, Face::Up, &models), None);
        }
        // A block that stands on the floor or fills its cell does not hang.
        for id in ["creeper_head", "oak_sign", "chest", "stone"] {
            let block = drawn(&state(id, &[]), &models);
            assert_eq!(hanging_side(&block), None, "{id}");
        }
    }

    #[test]
    fn extend_hangs_a_ladder_on_the_wall_behind_it() {
        // As in vanilla: a sheet just off the south side, facing north.
        let dir = std::env::temp_dir().join(format!(
            "minecraft-nbt-editor-viewport-ladder-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("ladder.json"),
            r##"{"elements": [{"from": [0, 0, 15.2], "to": [16, 16, 15.2], "faces": {
                "north": {"texture": "#texture"}, "south": {"texture": "#texture"}
            }}]}"##,
        )
        .unwrap();
        std::fs::write(
            dir.join(crate::constants::MODELS_MANIFEST_FILE),
            r#"{"minecraft:block/ladder": {"file_name": "ladder.json", "parent": null,
                "textures": {"texture": "minecraft:block/ladder"}, "elements_from": "minecraft:block/ladder"}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join(crate::constants::BLOCKSTATES_MANIFEST_FILE),
            r#"{"minecraft:ladder": {"variants": [
                {"properties": {"facing": "north"}, "apply": {"model": "minecraft:block/ladder"}},
                {"properties": {"facing": "east"}, "apply": {"model": "minecraft:block/ladder", "y": 90}},
                {"properties": {"facing": "south"}, "apply": {"model": "minecraft:block/ladder", "y": 180}},
                {"properties": {"facing": "west"}, "apply": {"model": "minecraft:block/ladder", "y": 270}}
            ]}}"#,
        )
        .unwrap();
        let models = ModelLibrary::from_cache_dir(&dir);
        let ladder = state("ladder", &[("facing", "north")]);
        assert_eq!(hanging_side(&drawn(&ladder, &models)), Some(Face::South));
        for face in [Face::North, Face::East, Face::South, Face::West] {
            // Upright against the hit face, facing out of the wall.
            let placed = resting_on(&ladder, face, IVec3::ZERO, &models);
            assert_eq!(
                placed,
                state("ladder", &[("facing", face.name())]),
                "{face:?}"
            );
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_door_against_a_side_of_its_cell_stands_and_does_not_hang() {
        let (models, dir) = door_models();
        let door = drawn(&state("door", &[("facing", "east")]), &models);
        assert_eq!(hanging_side(&door), None);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn extend_stands_a_block_upright_only_when_it_has_that_state() {
        let (models, dir) = door_models();
        // A door has no `facing=up`: it keeps the way it faces.
        let door = state("door", &[("facing", "west")]);
        assert_eq!(upright(&door, &models), door);
        assert_eq!(resting_on(&door, Face::Up, IVec3::NEG_Y, &models), door);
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

    /// A library holding a stair as in vanilla: a slab with a step on its
    /// east half, with a variant for each sideways `facing` and each `half`.
    /// The directory is returned to be removed once the stair has been drawn.
    fn stair_models() -> (ModelLibrary, std::path::PathBuf) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "minecraft-nbt-editor-viewport-stair-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let faces = r##""faces": {
            "down": {"texture": "#bottom"}, "up": {"texture": "#top"},
            "north": {"texture": "#side"}, "south": {"texture": "#side"},
            "west": {"texture": "#side"}, "east": {"texture": "#side"}
        }"##;
        std::fs::write(
            dir.join("stairs.json"),
            format!(
                r#"{{"elements": [
                    {{"from": [0, 0, 0], "to": [16, 8, 16], {faces}}},
                    {{"from": [8, 8, 0], "to": [16, 16, 16], {faces}}}
                ]}}"#
            ),
        )
        .unwrap();
        std::fs::write(
            dir.join(crate::constants::MODELS_MANIFEST_FILE),
            r#"{"minecraft:block/stairs": {"file_name": "stairs.json", "parent": null,
                "textures": {"bottom": "minecraft:block/bottom", "top": "minecraft:block/top", "side": "minecraft:block/side"},
                "elements_from": "minecraft:block/stairs"}}"#,
        )
        .unwrap();
        let mut variants = Vec::new();
        for (half, x) in [("bottom", 0), ("top", 180)] {
            for (facing, y) in [("east", 0), ("south", 90), ("west", 180), ("north", 270)] {
                variants.push(format!(
                    r#"{{"properties": {{"facing": "{facing}", "half": "{half}",
                        "shape": "straight"}},
                        "apply": {{"model": "minecraft:block/stairs", "x": {x}, "y": {y}}}}}"#
                ));
            }
        }
        std::fs::write(
            dir.join(crate::constants::BLOCKSTATES_MANIFEST_FILE),
            format!(
                r#"{{"minecraft:stairs": {{"variants": [{}]}}}}"#,
                variants.join(",")
            ),
        )
        .unwrap();
        (ModelLibrary::from_cache_dir(&dir), dir)
    }

    #[test]
    fn a_turned_block_is_exported_as_the_state_that_fills_the_same_space() {
        use crate::export::nbt::written_state;
        use crate::rendering::drawn_shape;
        let (models, dir) = stair_models();
        let stair = |facing, half| {
            state(
                "stairs",
                &[("facing", facing), ("half", half), ("shape", "straight")],
            )
        };
        // Turned onto its back, a stair is an upside-down stair, though its
        // slab and step are not the boxes that variant is built from.
        let on_its_back =
            stair("east", "bottom").with_turn(StateRotation::quarter_turn(Face::North));
        let written = written_state(&on_its_back, &models);
        assert_eq!(
            written.properties.get("half").map(String::as_str),
            Some("top")
        );

        // Whichever way a stair is turned, when one of the stair's own
        // states fills the space it does, it is written as such a state. A
        // stair rolled onto its side fills a space none of them does.
        let turns: Vec<StateRotation> = Face::ALL
            .into_iter()
            .flat_map(|about| {
                let quarter = StateRotation::quarter_turn(about);
                [
                    quarter,
                    quarter.then(quarter),
                    quarter.then(quarter).then(quarter),
                ]
            })
            .collect();
        let variants = models.states("minecraft:stairs");
        let shape_of = |state: &BlockState| drawn_shape(&drawn(state, &models));
        let mut matched = 0;
        for half in ["bottom", "top"] {
            for facing in ["east", "south", "west", "north"] {
                for turn in &turns {
                    let turned = stair(facing, half).with_turn(*turn);
                    let written = written_state(&turned, &models);
                    assert!(written.turn().is_identity(), "{turned:?}");
                    let has_state = variants.iter().any(|variant| {
                        shape_of(&BlockState::new("stairs", variant.clone())) == shape_of(&turned)
                    });
                    if has_state {
                        matched += 1;
                        assert!(variants.contains(&written.properties), "{turned:?}");
                        assert!(shape_of(&written) == shape_of(&turned), "{turned:?}");
                    }
                }
            }
        }
        // Of the 18 turns of each stair, the 4 quarter turns about the way
        // it faces roll it onto its side. The rest leave it a stair.
        assert_eq!(matched, 8 * 14);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_turned_block_is_exported_as_the_state_drawn_like_it() {
        use crate::export::nbt::written_state;
        let (models, dir) = door_models();
        let door = state("door", &[("facing", "east")]);
        // Turned about the vertical: the variant that draws it.
        let spun = door.with_turn(StateRotation::quarter_turn(Face::Up));
        assert_eq!(
            written_state(&spun, &models),
            state("door", &[("facing", "south")])
        );
        // A `facing` the door has no variant for, turned back upright.
        let stood = state("door", &[("facing", "up")])
            .with_turn(StateRotation::between(Face::Up, Face::East));
        assert_eq!(written_state(&stood, &models), door);
        // Laid flat: no variant draws it, so the turn goes into `facing`.
        let flat = door.with_turn(StateRotation::quarter_turn(Face::North));
        assert_eq!(written_state(&flat, &models), flat.exported());
        // A variant as it is stays as it is.
        assert_eq!(written_state(&door, &models), door);
        std::fs::remove_dir_all(dir).ok();

        // A cube keeps its shape however it is turned: no `facing` is added.
        let models = self::models();

        // A wall sign is drawn by `facing`, which its blockstate file does
        // not list. Without it the sign faces north.
        let sign = state("oak_wall_sign", &[]);
        let facing = |facing| state("oak_wall_sign", &[("facing", facing)]);
        assert_eq!(written_state(&sign, &models), sign);
        let mut turned = sign.clone();
        for wall in ["east", "south", "west"] {
            turned = turned.with_turn(turned.turn().then(StateRotation::quarter_turn(Face::Up)));
            assert_eq!(written_state(&turned, &models), facing(wall));
        }
        assert_eq!(
            written_state(
                &facing("west").with_turn(StateRotation::quarter_turn(Face::Up)),
                &models
            ),
            facing("north")
        );
        // Upside down on the east wall: no state draws it, and it is
        // written facing the way it does.
        let upside_down = state("oak_wall_sign", &[("editor_turn", "down_east")]);
        assert_eq!(written_state(&upside_down, &models), facing("east"));
        // A standing sign turned about the vertical takes a `rotation`.
        let standing = state("oak_sign", &[]).with_turn(StateRotation::quarter_turn(Face::Up));
        assert_eq!(
            written_state(&standing, &models),
            state("oak_sign", &[("rotation", "4")])
        );
        let stone = state("stone", &[]);
        let turned = stone.with_turn(StateRotation::quarter_turn(Face::East));
        assert_eq!(written_state(&turned, &models), stone);
    }
}
