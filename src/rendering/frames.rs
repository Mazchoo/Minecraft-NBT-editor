//! Wire frames around cells: the blocks of the selection, and where a paste
//! would put its blocks. Drawn as lines with the grid's pipeline.

use std::sync::Arc;

use eframe::egui;
use eframe::egui_wgpu::{self, RenderState, wgpu};
use glam::{IVec3, Vec3};

use crate::config::Config;

use super::grid::GridRenderer;
use super::grid_mesh::Vertex;

/// Vertices the buffer starts with room for. It grows when more are needed.
const INITIAL_VERTICES: usize = 24 * 64;

/// The two corners of each of a unit cube's twelve edges.
const EDGES: [([f32; 3], [f32; 3]); 12] = [
    ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
    ([0.0, 1.0, 0.0], [1.0, 1.0, 0.0]),
    ([0.0, 0.0, 1.0], [1.0, 0.0, 1.0]),
    ([0.0, 1.0, 1.0], [1.0, 1.0, 1.0]),
    ([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    ([1.0, 0.0, 0.0], [1.0, 1.0, 0.0]),
    ([0.0, 0.0, 1.0], [0.0, 1.0, 1.0]),
    ([1.0, 0.0, 1.0], [1.0, 1.0, 1.0]),
    ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    ([1.0, 0.0, 0.0], [1.0, 0.0, 1.0]),
    ([0.0, 1.0, 0.0], [0.0, 1.0, 1.0]),
    ([1.0, 1.0, 0.0], [1.0, 1.0, 1.0]),
];

/// A frame around each of `cells` moved by `offset`, in one RGBA colour.
#[derive(Debug, Clone)]
pub struct Frames {
    pub cells: Arc<[IVec3]>,
    pub offset: IVec3,
    pub color: [f32; 4],
}

impl PartialEq for Frames {
    /// The cells are compared by identity: a changed set of cells is a new
    /// allocation.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cells, &other.cells)
            && self.offset == other.offset
            && self.color == other.color
    }
}

/// Line vertices of the frames of `frames`, each a little larger than its
/// cell so it does not fight the block's own edges over the depth buffer.
pub(super) fn vertices(frames: &[Frames]) -> Vec<Vertex> {
    let outset = Config::FRAME_OUTSET;
    let mut vertices = Vec::with_capacity(frames.iter().map(|f| f.cells.len() * 24).sum());
    for group in frames {
        for cell in group.cells.iter() {
            let origin = (*cell + group.offset).as_vec3() - Vec3::splat(outset);
            let corner = |c: [f32; 3]| Vertex {
                position: (origin + Vec3::from_array(c) * (1.0 + 2.0 * outset)).to_array(),
                color: group.color,
            };
            for (a, b) in EDGES {
                vertices.push(corner(a));
                vertices.push(corner(b));
            }
        }
    }
    vertices
}

/// GPU resources for the frames. The pipeline and camera matrix are the
/// grid's.
pub struct FrameRenderer {
    vertex_buffer: wgpu::Buffer,
    /// Vertices `vertex_buffer` has room for.
    vertex_capacity: usize,
    vertex_count: u32,
    /// The frames the vertex buffer holds, which is rebuilt only when they
    /// change.
    drawn: Vec<Frames>,
}

impl FrameRenderer {
    fn create_vertex_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame_vertices"),
            size: (std::mem::size_of::<Vertex>() * capacity) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub fn init(render_state: &RenderState) {
        let vertex_buffer = Self::create_vertex_buffer(&render_state.device, INITIAL_VERTICES);
        render_state
            .renderer
            .write()
            .callback_resources
            .insert(FrameRenderer {
                vertex_buffer,
                vertex_capacity: INITIAL_VERTICES,
                vertex_count: 0,
                drawn: Vec::new(),
            });
    }
}

/// Per-frame paint callback. Must be painted after the grid's, which uploads
/// the camera matrix both use.
pub struct FrameCallback {
    pub frames: Vec<Frames>,
}

impl egui_wgpu::CallbackTrait for FrameCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &egui_wgpu::ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let renderer: &mut FrameRenderer = callback_resources
            .get_mut()
            .expect("FrameRenderer not initialized");
        if self.frames == renderer.drawn {
            return Vec::new();
        }
        renderer.drawn = self.frames.clone();
        let vertices = vertices(&self.frames);
        if vertices.len() > renderer.vertex_capacity {
            renderer.vertex_capacity = vertices.len().next_power_of_two();
            renderer.vertex_buffer =
                FrameRenderer::create_vertex_buffer(device, renderer.vertex_capacity);
        }
        queue.write_buffer(&renderer.vertex_buffer, 0, bytemuck::cast_slice(&vertices));
        renderer.vertex_count = vertices.len() as u32;
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &egui_wgpu::CallbackResources,
    ) {
        let renderer: &FrameRenderer = callback_resources
            .get()
            .expect("FrameRenderer not initialized");
        if renderer.vertex_count == 0 {
            return;
        }
        let grid: &GridRenderer = callback_resources
            .get()
            .expect("GridRenderer not initialized");
        grid.bind(render_pass);
        render_pass.set_vertex_buffer(0, renderer.vertex_buffer.slice(..));
        render_pass.draw(0..renderer.vertex_count, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_cell_gets_twelve_edges_around_it_where_it_is_moved_to() {
        let frames = [Frames {
            cells: Arc::from([IVec3::ZERO, IVec3::new(4, 0, 0)]),
            offset: IVec3::new(0, 2, 0),
            color: [1.0; 4],
        }];
        let vertices = vertices(&frames);
        assert_eq!(vertices.len(), 2 * 12 * 2);
        let outset = Config::FRAME_OUTSET;
        for vertex in &vertices[..24] {
            let [x, y, z] = vertex.position;
            assert!([-outset, 1.0 + outset].contains(&x));
            assert!([2.0 - outset, 3.0 + outset].contains(&y));
            assert!([-outset, 1.0 + outset].contains(&z));
        }
    }
}
