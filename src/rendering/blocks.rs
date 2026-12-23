use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui;
use eframe::egui_wgpu::{self, RenderState, wgpu};
use eframe::wgpu::util::DeviceExt;
use glam::{IVec3, Mat4};
use image::RgbaImage;

use crate::config::Config;
use crate::constants;
use crate::textures::TextureLibrary;

use super::block_mesh::{BlockMesh, BlockVertex};
use super::scene_mesh::{MeshUpdate, MeshUpdates};

/// Tiles held by one texture page: a layer of the texture array holding a
/// square grid of tiles.
const TILES_PER_PAGE: usize = (Config::TEXTURE_PAGE_TILES * Config::TEXTURE_PAGE_TILES) as usize;

/// Where the pixels of a page of tiles `tile_size` pixels wide sit in packed
/// page data.
#[derive(Debug, Clone, Copy)]
struct PageLayout {
    tile_size: usize,
    /// Side length, in pixels, of one page.
    page_size: u32,
    /// Bytes in one row of a page, padded for `write_texture`.
    row_pitch: usize,
    /// Bytes in one packed page.
    page_bytes: usize,
}

impl PageLayout {
    fn new(tile_size: u32) -> Self {
        let page_size = tile_size * Config::TEXTURE_PAGE_TILES;
        let row_pitch =
            (page_size as usize * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize);
        Self {
            tile_size: tile_size as usize,
            page_size,
            row_pitch,
            page_bytes: row_pitch * page_size as usize,
        }
    }

    /// Offset of the first pixel of tile `tile`.
    fn tile_offset(&self, tile: usize) -> usize {
        let page_tiles = Config::TEXTURE_PAGE_TILES as usize;
        let slot = tile % TILES_PER_PAGE;
        (tile / TILES_PER_PAGE) * self.page_bytes
            + (slot / page_tiles) * self.tile_size * self.row_pitch
            + (slot % page_tiles) * self.tile_size * 4
    }
}

/// Packed pixels of the texture pages: `page_count` layers of the texture
/// array, one after another, each a grid of tiles `tile_size` pixels wide.
#[derive(Debug, Clone)]
pub struct TexturePages {
    pub data: Vec<u8>,
    pub page_count: u32,
    pub tile_size: u32,
}

/// Bytes of the shader's uniforms: the view-projection matrix, then a vector
/// whose first component is the gamma.
const UNIFORM_BYTES: u64 = (std::mem::size_of::<Mat4>() + std::mem::size_of::<[f32; 4]>()) as u64;

/// Vertex and index buffers of one mesh chunk.
struct ChunkBuffers {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
}

/// GPU resources for textured block meshes, stored in egui_wgpu's `CallbackResources`.
pub struct BlockRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    bind_group_layout: wgpu::BindGroupLayout,
    uniform_buffer: wgpu::Buffer,
    texture: wgpu::Texture,
    /// Buffers of every chunk that draws anything, by chunk coordinate.
    chunks: HashMap<IVec3, ChunkBuffers>,
}

impl BlockRenderer {
    pub fn init(render_state: &RenderState, textures: &TextureLibrary) {
        let device = &render_state.device;
        let queue = &render_state.queue;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blocks_shader"),
            source: wgpu::ShaderSource::Wgsl(blocks_shader_source().into()),
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("blocks_uniforms"),
            size: UNIFORM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blocks_bind_group_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let missing = textures.missing_image();
        let pages = pack_pages(std::slice::from_ref(&missing));
        let layout = PageLayout::new(pages.tile_size);
        let texture = create_texture_array(device, layout, pages.page_count);
        write_texture_array(queue, &texture, &pages.data, layout, pages.page_count);
        let bind_group = make_bind_group(device, &bind_group_layout, &uniform_buffer, &texture);

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blocks_pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blocks_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<BlockVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Uint32, 3 => Unorm8x4],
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
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: Some(wgpu::Face::Back),
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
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
            .insert(BlockRenderer {
                pipeline,
                bind_group,
                bind_group_layout,
                uniform_buffer,
                texture,
                chunks: HashMap::new(),
            });
    }

    fn apply(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, update: MeshUpdate) {
        if update.reset {
            self.chunks.clear();
        }
        if let Some(pages) = &update.textures {
            self.upload_textures(device, queue, pages);
        }
        for (chunk, mesh) in update.chunks {
            match ChunkBuffers::new(device, &mesh) {
                Some(buffers) => self.chunks.insert(chunk, buffers),
                None => self.chunks.remove(&chunk),
            };
        }
    }

    fn upload_textures(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pages: &TexturePages,
    ) {
        let max_pages = device.limits().max_texture_array_layers;
        let page_count = pages.page_count.min(max_pages);
        if page_count < pages.page_count {
            log::error!(
                "{} texture pages exceed the device limit of {max_pages}; later textures are dropped",
                pages.page_count
            );
        }
        let layout = PageLayout::new(pages.tile_size);
        let data = &pages.data[..layout.page_bytes * page_count as usize];
        self.texture = create_texture_array(device, layout, page_count);
        write_texture_array(queue, &self.texture, data, layout, page_count);
        self.bind_group = make_bind_group(
            device,
            &self.bind_group_layout,
            &self.uniform_buffer,
            &self.texture,
        );
    }
}

impl ChunkBuffers {
    /// `None` when `mesh` draws nothing.
    fn new(device: &wgpu::Device, mesh: &BlockMesh) -> Option<Self> {
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            return None;
        }
        Some(Self {
            vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("blocks_vertices"),
                contents: bytemuck::cast_slice(&mesh.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("blocks_indices"),
                contents: bytemuck::cast_slice(&mesh.indices),
                usage: wgpu::BufferUsages::INDEX,
            }),
            index_count: mesh.indices.len() as u32,
        })
    }
}

pub struct BlockCallback {
    pub view_proj: Mat4,
    /// Gamma the block colours are drawn with; 1 leaves them as they are.
    pub gamma: f32,
    /// Mesh changes to upload before drawing.
    pub updates: MeshUpdates,
}

impl egui_wgpu::CallbackTrait for BlockCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &egui_wgpu::ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let renderer: &mut BlockRenderer = callback_resources
            .get_mut()
            .expect("BlockRenderer not initialized");
        let mut uniforms = [0.0f32; 20];
        uniforms[..16].copy_from_slice(&self.view_proj.to_cols_array());
        uniforms[16] = self.gamma;
        queue.write_buffer(&renderer.uniform_buffer, 0, bytemuck::cast_slice(&uniforms));
        for update in self.updates.take() {
            renderer.apply(device, queue, update);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &egui_wgpu::CallbackResources,
    ) {
        let renderer: &BlockRenderer = callback_resources
            .get()
            .expect("BlockRenderer not initialized");
        if renderer.chunks.is_empty() {
            return;
        }
        render_pass.set_pipeline(&renderer.pipeline);
        render_pass.set_bind_group(0, &renderer.bind_group, &[]);
        for chunk in renderer.chunks.values() {
            render_pass.set_vertex_buffer(0, chunk.vertices.slice(..));
            render_pass.set_index_buffer(chunk.indices.slice(..), wgpu::IndexFormat::Uint32);
            render_pass.draw_indexed(0..chunk.index_count, 0, 0..1);
        }
    }
}

fn create_texture_array(
    device: &wgpu::Device,
    layout: PageLayout,
    page_count: u32,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("block_texture_array"),
        size: wgpu::Extent3d {
            width: layout.page_size,
            height: layout.page_size,
            depth_or_array_layers: page_count.max(1),
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn write_texture_array(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    data: &[u8],
    layout: PageLayout,
    page_count: u32,
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(layout.row_pitch as u32),
            rows_per_image: Some(layout.page_size),
        },
        wgpu::Extent3d {
            width: layout.page_size,
            height: layout.page_size,
            depth_or_array_layers: page_count.max(1),
        },
    );
}

fn make_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    texture: &wgpu::Texture,
) -> wgpu::BindGroup {
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some("block_texture_array_view"),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("blocks_bind_group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&view),
            },
        ],
    })
}

/// The block shader with the tile layout prepended as a WGSL constant.
fn blocks_shader_source() -> String {
    format!(
        "const PAGE_TILES: u32 = {}u;\n{}",
        Config::TEXTURE_PAGE_TILES,
        constants::BLOCKS_SHADER
    )
}

/// Side length, in pixels, of the tiles that hold `tiles` without losing a
/// pixel of any: the smallest tile, doubled until the largest image fits, up
/// to [`Config::MAX_TEXTURE_SIZE`]. Only the first frame of an animation
/// strip counts.
fn tile_size_for(tiles: &[Arc<RgbaImage>]) -> u32 {
    let largest = tiles
        .iter()
        .map(|img| img.width().max(frame_height(img)))
        .max()
        .unwrap_or(0);
    let mut size = Config::TEXTURE_SIZE;
    while size < largest && size < Config::MAX_TEXTURE_SIZE {
        size *= 2;
    }
    size
}

/// Height of the part of `img` a tile shows: all of it, or the first frame
/// of an animation strip, whose frames are square and stacked downwards.
fn frame_height(img: &RgbaImage) -> u32 {
    img.height().min(img.width()).max(1)
}

/// Packs tiles into pages row by row; tile `i` sits on page
/// `i / TILES_PER_PAGE`. Every tile is as large as the largest image needs
/// ([`tile_size_for`]); a smaller image is scaled up to fill its tile.
pub(super) fn pack_pages(tiles: &[Arc<RgbaImage>]) -> TexturePages {
    let tile_size = tile_size_for(tiles);
    let layout = PageLayout::new(tile_size);
    let page_count = tiles.len().div_ceil(TILES_PER_PAGE).max(1);
    let size = tile_size as usize;
    let mut data = vec![0u8; layout.page_bytes * page_count];
    for (i, img) in tiles.iter().enumerate() {
        let base = layout.tile_offset(i);
        let width = img.width().max(1);
        let frame = frame_height(img);
        for y in 0..size {
            let sy = (y as u32 * frame / tile_size).min(img.height().saturating_sub(1));
            let dst = base + y * layout.row_pitch;
            for x in 0..size {
                let sx = (x as u32 * width / tile_size).min(width - 1);
                let o = dst + x * 4;
                data[o..o + 4].copy_from_slice(&img.get_pixel(sx, sy).0);
            }
        }
    }
    TexturePages {
        data,
        page_count: page_count as u32,
        tile_size,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(rgba: [u8; 4]) -> Arc<RgbaImage> {
        Arc::new(RgbaImage::from_pixel(
            Config::TEXTURE_SIZE,
            Config::TEXTURE_SIZE,
            image::Rgba(rgba),
        ))
    }

    /// Pixel (`x`, `y`) of tile `tile`, read back from packed pages.
    fn tile_pixel(pages: &TexturePages, tile: usize, x: usize, y: usize) -> [u8; 4] {
        let layout = PageLayout::new(pages.tile_size);
        let o = layout.tile_offset(tile) + y * layout.row_pitch + x * 4;
        pages.data[o..o + 4].try_into().unwrap()
    }

    #[test]
    fn tiles_fill_pages_in_order() {
        let count = TILES_PER_PAGE + 2;
        let tiles: Vec<_> = (0..count).map(|i| solid([i as u8, 0, 0, 255])).collect();
        let pages = pack_pages(&tiles);
        assert_eq!(pages.page_count, 2);
        assert_eq!(pages.tile_size, Config::TEXTURE_SIZE);
        let layout = PageLayout::new(pages.tile_size);
        assert_eq!(pages.data.len(), layout.page_bytes * 2);
        for i in [
            0,
            1,
            Config::TEXTURE_PAGE_TILES as usize,
            TILES_PER_PAGE - 1,
            count - 1,
        ] {
            assert_eq!(tile_pixel(&pages, i, 0, 0), [i as u8, 0, 0, 255]);
        }
    }

    /// An image whose every pixel records its own position.
    fn positions(width: u32, height: u32) -> Arc<RgbaImage> {
        Arc::new(RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba([x as u8, y as u8, 0, 255])
        }))
    }

    #[test]
    fn a_larger_texture_keeps_every_pixel() {
        // As a mod's 32x32 texture beside vanilla's 16x16 ones.
        let pages = pack_pages(&[solid([9, 9, 9, 255]), positions(32, 32)]);
        assert_eq!(pages.tile_size, 32);
        for (x, y) in [(0, 0), (1, 0), (17, 5), (31, 31)] {
            assert_eq!(tile_pixel(&pages, 1, x, y), [x as u8, y as u8, 0, 255]);
        }
        // The smaller texture fills its tile, each pixel doubled.
        assert_eq!(tile_pixel(&pages, 0, 31, 31), [9, 9, 9, 255]);
        let pages = pack_pages(&[positions(16, 16), positions(32, 32)]);
        assert_eq!(tile_pixel(&pages, 0, 5, 30), [2, 15, 0, 255]);
    }

    #[test]
    fn an_animation_strip_shows_its_first_frame_at_its_own_size() {
        let pages = pack_pages(&[positions(16, 64)]);
        assert_eq!(pages.tile_size, 16);
        assert_eq!(tile_pixel(&pages, 0, 3, 15), [3, 15, 0, 255]);
        // A texture wider than it is tall is not a strip.
        let pages = pack_pages(&[positions(32, 16)]);
        assert_eq!(pages.tile_size, 32);
        assert_eq!(tile_pixel(&pages, 0, 31, 31), [31, 15, 0, 255]);
    }

    #[test]
    fn a_texture_over_the_largest_tile_is_scaled_down() {
        let side = Config::MAX_TEXTURE_SIZE * 2;
        let pages = pack_pages(&[positions(side, side)]);
        assert_eq!(pages.tile_size, Config::MAX_TEXTURE_SIZE);
        assert_eq!(tile_pixel(&pages, 0, 3, 1), [6, 2, 0, 255]);
    }

    #[test]
    fn block_shader_validates() {
        use wgpu::naga;
        let module = naga::front::wgsl::parse_str(&blocks_shader_source()).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }
}
