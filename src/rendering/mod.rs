//! Everything that draws the 3D viewport: mesh building, face culling, GPU
//! pipelines and shaders. The rest of the editor describes *what* to draw
//! through [`init`], [`SceneMesh`] and [`paint`], and never touches wgpu.

mod block_mesh;
mod blocks;
mod common;
mod frames;
mod grid;
mod grid_mesh;
mod highlight;
mod scene_mesh;

use eframe::egui;
use eframe::egui_wgpu::Callback;
use glam::Mat4;

use crate::textures::TextureLibrary;
use crate::world::GridBounds;

pub use block_mesh::{BlockMesh, BlockVertex, drawn_faces, drawn_quads, drawn_shape};
pub use frames::Frames;
pub use highlight::{Highlight, HighlightShape};
pub use scene_mesh::{MeshUpdates, SceneMesh};

/// What the viewport shows this frame.
pub struct Scene {
    pub view_proj: Mat4,
    /// Gamma the blocks are drawn with; 1 leaves their colours as they are.
    pub gamma: f32,
    /// Block mesh changes to upload before drawing.
    pub mesh_updates: MeshUpdates,
    /// Ground area the reference grid covers.
    pub grid_bounds: GridBounds,
    /// Whether the reference grid lines are drawn.
    pub show_grid: bool,
    /// Whether the world axes are drawn.
    pub show_axes: bool,
    /// Block face to overlay as the placement target.
    pub highlight: Option<Highlight>,
    /// Cells to draw a wire frame around.
    pub frames: Vec<Frames>,
}

/// Creates the GPU resources once at startup.
pub fn init(cc: &eframe::CreationContext<'_>, textures: &TextureLibrary) {
    let render_state = cc
        .wgpu_render_state
        .as_ref()
        .expect("the wgpu renderer is required (NativeOptions::renderer)");
    grid::GridRenderer::init(render_state);
    blocks::BlockRenderer::init(render_state, textures);
    highlight::HighlightRenderer::init(render_state);
    frames::FrameRenderer::init(render_state);
}

/// Queues the scene for drawing into `rect`: blocks, then the reference grid,
/// then the frames, then the placement highlight.
pub fn paint(painter: &egui::Painter, rect: egui::Rect, scene: Scene) {
    let Scene {
        view_proj,
        gamma,
        mesh_updates,
        grid_bounds,
        show_grid,
        show_axes,
        highlight,
        frames,
    } = scene;
    painter.add(Callback::new_paint_callback(
        rect,
        blocks::BlockCallback {
            view_proj,
            gamma,
            updates: mesh_updates,
        },
    ));
    // Queued even with the grid and axes hidden: the frames are drawn with
    // the camera matrix it uploads.
    painter.add(Callback::new_paint_callback(
        rect,
        grid::GridCallback {
            view_proj,
            bounds: grid_bounds,
            show_grid,
            show_axes,
        },
    ));
    painter.add(Callback::new_paint_callback(
        rect,
        frames::FrameCallback { frames },
    ));
    painter.add(Callback::new_paint_callback(
        rect,
        highlight::HighlightCallback {
            view_proj,
            target: highlight,
        },
    ));
}
