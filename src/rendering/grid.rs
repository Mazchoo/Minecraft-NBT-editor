use eframe::egui;
use eframe::egui_wgpu::{self, RenderState, wgpu};
use eframe::wgpu::util::DeviceExt;
use glam::Mat4;

use crate::config::CONFIG;
use crate::constants;
use crate::world::GridBounds;

use super::grid_mesh::{self as grid, Vertex};

/// GPU resources for the grid, stored in egui_wgpu's `CallbackResources`.
pub struct GridRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniform_buffer: wgpu::Buffer,
    vertex_buffer: wgpu::Buffer,
    vertex_count: u32,
    /// Bounds and major-line spacing the vertex buffer was built for.
    built_for: (GridBounds, i32),
}

/// Builds the grid's vertex buffer, returning it with its vertex count.
fn build_vertex_buffer(
    device: &wgpu::Device,
    bounds: GridBounds,
    spacing: i32,
) -> (wgpu::Buffer, u32) {
    let vertices = grid::build_vertices(bounds, spacing);
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("grid_vertices"),
        contents: bytemuck::cast_slice(&vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });
    (buffer, vertices.len() as u32)
}

impl GridRenderer {
    /// Create the pipeline once and register it with the egui_wgpu renderer.
    pub fn init(render_state: &RenderState) {
        let device = &render_state.device;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("grid_shader"),
            source: wgpu::ShaderSource::Wgsl(constants::GRID_SHADER.into()),
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("grid_uniforms"),
            size: std::mem::size_of::<Mat4>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("grid_bind_group_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("grid_bind_group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let built_for = (GridBounds::default(), CONFIG.major_line_block_spacing());
        let (vertex_buffer, vertex_count) = build_vertex_buffer(device, built_for.0, built_for.1);

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("grid_pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("grid_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: render_state.target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            // Must match the depth buffer eframe creates (NativeOptions::depth_buffer = 32).
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        render_state
            .renderer
            .write()
            .callback_resources
            .insert(GridRenderer {
                pipeline,
                bind_group,
                uniform_buffer,
                vertex_buffer,
                vertex_count,
                built_for,
            });
    }
}

impl GridRenderer {
    /// Sets the line pipeline and the camera matrix the grid was last drawn
    /// with, for other lines drawn after it in the same pass.
    pub(super) fn bind(&self, render_pass: &mut wgpu::RenderPass<'static>) {
        render_pass.set_pipeline(&self.pipeline);
        render_pass.set_bind_group(0, &self.bind_group, &[]);
    }
}

/// Per-frame paint callback carrying the camera matrix and the area to cover.
pub struct GridCallback {
    pub view_proj: Mat4,
    pub bounds: GridBounds,
    /// Whether the grid lines are drawn.
    pub show_grid: bool,
    /// Whether the world axes are drawn. With both hidden the camera matrix
    /// is still uploaded, as the frames are drawn with it.
    pub show_axes: bool,
}

impl egui_wgpu::CallbackTrait for GridCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &egui_wgpu::ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let renderer: &mut GridRenderer = callback_resources
            .get_mut()
            .expect("GridRenderer not initialized");
        // The lines are rebuilt only when the area or spacing changes, and
        // not while they are hidden.
        let wanted = (self.bounds, CONFIG.major_line_block_spacing());
        if (self.show_grid || self.show_axes) && renderer.built_for != wanted {
            (renderer.vertex_buffer, renderer.vertex_count) =
                build_vertex_buffer(device, wanted.0, wanted.1);
            renderer.built_for = wanted;
        }
        queue.write_buffer(
            &renderer.uniform_buffer,
            0,
            bytemuck::cast_slice(&self.view_proj.to_cols_array()),
        );
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &egui_wgpu::CallbackResources,
    ) {
        let renderer: &GridRenderer = callback_resources
            .get()
            .expect("GridRenderer not initialized");
        let Some(range) = grid::draw_range(renderer.vertex_count, self.show_grid, self.show_axes)
        else {
            return;
        };
        render_pass.set_pipeline(&renderer.pipeline);
        render_pass.set_bind_group(0, &renderer.bind_group, &[]);
        render_pass.set_vertex_buffer(0, renderer.vertex_buffer.slice(..));
        render_pass.draw(range, 0..1);
    }
}
