// PAGE_TILES (tiles per page side) is prepended by the renderer. The texels
// per tile side follow from the size of the pages.

struct Uniforms {
    view_proj: mat4x4<f32>,
    // x: display gamma applied to the block colours. The rest is padding.
    params: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> uniforms: Uniforms;

// One layer per page; each page is a PAGE_TILES x PAGE_TILES grid of tiles.
@group(0) @binding(1)
var tex_pages: texture_2d_array<f32>;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) tile: u32,
    @location(3) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) tile: u32,
    @location(2) color: vec4<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip_position = uniforms.view_proj * vec4<f32>(in.position, 1.0);
    out.uv = in.uv;
    out.tile = in.tile;
    out.color = in.color;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let per_page = PAGE_TILES * PAGE_TILES;
    let page = in.tile / per_page;
    let slot = in.tile % per_page;
    let size = i32(textureDimensions(tex_pages).x / PAGE_TILES);
    // Nearest texel, clamped to the tile's edge.
    let texel = clamp(vec2<i32>(floor(in.uv * f32(size))), vec2<i32>(0), vec2<i32>(size - 1));
    let origin = vec2<i32>(i32(slot % PAGE_TILES), i32(slot / PAGE_TILES)) * size;
    var color = textureLoad(tex_pages, origin + texel, page, 0);
    color *= in.color;
    if color.a < 0.1 {
        discard;
    }
    // A gamma above 1 brightens the mid-tones, one below 1 darkens them.
    let rgb = pow(max(color.rgb, vec3<f32>(0.0)), vec3<f32>(1.0 / uniforms.params.x));
    return vec4<f32>(rgb, color.a);
}
