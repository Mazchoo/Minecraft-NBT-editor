use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::time::Duration;

use crate::constants;

/// Mutable app settings. Access via [`CONFIG`].
pub struct Config {
    major_line_block_spacing: AtomicI32,
    undo_history_limit: AtomicUsize,
}

impl Config {
    const DEFAULT_MAJOR_LINE_BLOCK_SPACING: i32 = 8;
    const DEFAULT_UNDO_HISTORY_LIMIT: usize = 100;

    // Texture memory of one page, a layer of the GPU texture array:
    // 4 bytes for rgba * tile side^2 * 16^2 (TEXTURE_PAGE_TILES): 256 KiB
    // with 16 pixel tiles, 16 MiB with 128 pixel ones. Only the textures of
    // blocks in the design take up tiles.

    /// Width and height, in pixels, of a vanilla block texture, and the
    /// smallest size of a texture tile on the GPU. The tiles are as large
    /// as the largest texture in use needs, so that none loses pixels.
    pub const TEXTURE_SIZE: u32 = 16;

    /// Largest width and height, in pixels, of a texture tile on the GPU.
    /// Only a texture larger than this is scaled down.
    pub const MAX_TEXTURE_SIZE: u32 = 128;

    /// Block textures across (and down) each layer of the GPU texture array.
    /// Max textures = TEXTURE_PAGE_TILES² × 256 (the device's texture array layer limit).
    pub const TEXTURE_PAGE_TILES: u32 = 16;

    /// Width, height and depth, in blocks, of one mesh chunk. Changing a
    /// block rebuilds only the chunks it can affect.
    pub const MESH_CHUNK_SIZE: i32 = 16;

    /// RGBA colour of the ordinary reference-grid lines.
    pub const GRID_MINOR_COLOR: [f32; 4] = [0.45, 0.45, 0.48, 1.0];

    /// RGBA colour of the brighter grid lines drawn every major spacing.
    pub const GRID_MAJOR_COLOR: [f32; 4] = [0.8, 0.8, 0.8, 1.0];

    /// RGBA colours of the world axes through the origin.
    pub const GRID_X_AXIS_COLOR: [f32; 4] = [0.85, 0.28, 0.30, 1.0];
    pub const GRID_Y_AXIS_COLOR: [f32; 4] = [0.42, 0.75, 0.25, 1.0];
    pub const GRID_Z_AXIS_COLOR: [f32; 4] = [0.25, 0.45, 0.90, 1.0];

    /// Blocks of reference grid and axis kept on every side of each placed
    /// block.
    pub const GRID_BLOCK_MARGIN: i32 = 4;

    /// Blocks the grid and axes reach from the origin, in every direction,
    /// before any block is placed.
    pub const GRID_DEFAULT_EXTENT: i32 = 8;

    /// RGBA colour of the square around the marked ground (View > Mark
    /// Ground).
    pub const GRID_MARK_COLOR: [f32; 4] = [0.72, 0.32, 0.95, 1.0];

    /// The corner cells, as (x, z), of the marked ground until the user picks
    /// others.
    pub const GRID_MARK_DEFAULT_START: [i32; 2] = [0, 0];
    pub const GRID_MARK_DEFAULT_END: [i32; 2] = [7, 7];

    /// Size, in points, of the numbers along the sides of the marked ground.
    pub const GROUND_LABEL_SIZE: f32 = 13.0;

    /// Least distance, in points, between the centres of two neighbouring
    /// numbers along a side of the marked ground. Numbers are left out, in
    /// a regular pattern, to keep them this far apart.
    pub const GROUND_LABEL_SPACING: f32 = 26.0;

    /// RGBA colour of the overlay on the block face a placement would target.
    pub const HIGHLIGHT_COLOR: [f32; 4] = [1.0, 0.92, 0.2, 0.42];

    /// RGBA colour of the placement overlay while facing mode (toggled by E)
    /// is on, when a click places the block with its bottom facing the
    /// highlighted face.
    pub const HIGHLIGHT_FACING_COLOR: [f32; 4] = [0.25, 0.8, 1.0, 0.45];

    /// RGBA colour of the overlay on the block face a click with the Rotate
    /// tool would turn the block about.
    pub const HIGHLIGHT_ROTATE_COLOR: [f32; 4] = [1.0, 0.45, 0.85, 0.45];

    /// RGBA colour of the overlay on the block a click with the Variant tool
    /// would change to its next variant.
    pub const HIGHLIGHT_VARIANT_COLOR: [f32; 4] = [0.4, 1.0, 0.45, 0.45];

    /// RGBA colour of the overlay on the block face a click with the Push
    /// tool would push the block away from.
    pub const HIGHLIGHT_PUSH_COLOR: [f32; 4] = [1.0, 0.55, 0.15, 0.45];

    /// RGBA colour of the overlay on the block face a click with the Flip
    /// tool would place the block's mirror image across.
    pub const HIGHLIGHT_FLIP_COLOR: [f32; 4] = [0.6, 0.45, 1.0, 0.45];

    /// RGBA colour of the overlay on the block face a click with the
    /// Duplicate tool would copy the block out of.
    pub const HIGHLIGHT_DUPLICATE_COLOR: [f32; 4] = [1.0, 0.9, 0.2, 0.45];

    /// RGBA colour of the overlay on the face the Square tool would start a
    /// rectangle on, and on the rectangle a second click would fill.
    pub const HIGHLIGHT_SQUARE_COLOR: [f32; 4] = [0.2, 0.9, 0.8, 0.45];

    /// RGBA colour of the overlay on the rectangle or oval of blocks a
    /// second right click with the Square or Oval tool would remove, and on
    /// the cuboid or ellipsoid a third right click with the Cube or
    /// Ellipsoid tool would remove.
    pub const HIGHLIGHT_DELETE_COLOR: [f32; 4] = [1.0, 0.1, 0.1, 0.6];

    /// RGBA colour of the overlay on the face the Oval tool would start an
    /// oval on, and on the oval a second click would fill.
    pub const HIGHLIGHT_OVAL_COLOR: [f32; 4] = [0.95, 0.35, 0.35, 0.45];

    /// RGBA colour of the overlay on the face the Cube tool would start a
    /// cuboid on, on its base rectangle, and on the cuboid a third click
    /// would fill.
    pub const HIGHLIGHT_CUBE_COLOR: [f32; 4] = [0.6, 0.95, 0.3, 0.45];

    /// RGBA colour of the overlay on the face the Ellipsoid tool would start
    /// an ellipsoid on, on the oval of its base, and on the ellipsoid a
    /// third click would fill.
    pub const HIGHLIGHT_ELLIPSOID_COLOR: [f32; 4] = [0.95, 0.4, 0.85, 0.45];

    /// RGBA colour of the overlay on the block a click with the Select tool
    /// would select.
    pub const HIGHLIGHT_SELECT_COLOR: [f32; 4] = [1.0, 0.85, 0.1, 0.3];

    /// RGBA colour of the frames around the blocks selected with the Select
    /// tool.
    pub const SELECTION_FRAME_COLOR: [f32; 4] = [1.0, 0.85, 0.1, 1.0];

    /// RGBA colour of the frames around the cells a paste would put its
    /// blocks in.
    pub const PASTE_FRAME_COLOR: [f32; 4] = [0.3, 1.0, 0.95, 1.0];

    /// Distance, in blocks, a frame stands off the cell it is around, so it
    /// does not fight the block's edges over the depth buffer.
    pub const FRAME_OUTSET: f32 = 0.01;

    /// Longest side, in blocks, of a rectangle the Square tool fills or
    /// clears, of the rectangle around an oval the Oval tool fills or
    /// clears, of a cuboid the Cube tool fills or clears, and of the cuboid
    /// around an ellipsoid the Ellipsoid tool fills or clears.
    pub const MAX_SQUARE_SIDE: i32 = 128;

    /// Distance, in blocks, the placement overlay floats above the face it
    /// marks. The overlay is coplanar with that face, so without a small gap
    /// the two fight over the depth buffer and the overlay flickers.
    pub const HIGHLIGHT_OUTSET: f32 = 0.008;

    /// Depth, in blocks, of the slab of its cell behind each face in which
    /// what a block draws counts as lying against that face, when telling
    /// which face the block is fixed to. Just under one model pixel: a
    /// ladder is 0.8 of a pixel off its wall, and the sides of a chest, a
    /// pixel in from every side, lie against none.
    pub const HANGING_TOLERANCE: f32 = 0.06;

    /// How many times more of a block has to lie against one face of its
    /// cell than against any other for the block to be fixed to that face.
    pub const HANGING_FACE_RATIO: f32 = 10.0;

    /// Closest, in blocks, the camera gets when framing an imported
    /// structure, so a single block is not viewed from up close.
    pub const MIN_FRAME_DISTANCE: f32 = 4.0;

    /// Distance, in blocks, the camera sits from a face it is snapped to
    /// look at by a middle double-click.
    pub const FACE_VIEW_DISTANCE: f32 = 2.0;

    /// Blocks per second the camera moves while a WASD key is held.
    pub const PAN_SPEED: f32 = 24.0;

    /// Blocks the camera moves along the cursor ray per point of scroll.
    pub const ZOOM_SPEED: f32 = 0.05;

    /// Closest, in blocks, zooming in brings the camera to the point under
    /// the cursor.
    pub const MIN_ZOOM_DISTANCE: f32 = 0.5;

    /// Radians the camera turns per pixel of middle-mouse drag.
    pub const ORBIT_SENSITIVITY: f32 = 0.008;

    /// Steepest tilt, in radians up or down, a middle-mouse drag reaches.
    pub const MAX_ORBIT_PITCH: f32 = 89.0 * std::f32::consts::PI / 180.0;

    /// Model or texture files the background preload reads between
    /// hand-overs to the editor, so the first ones are usable early.
    pub const PRELOAD_BATCH_FILES: usize = 64;

    /// How often the background watcher checks whether the cache manifests
    /// changed on disk.
    pub const MANIFEST_POLL_INTERVAL: Duration = Duration::from_millis(500);

    /// Checks the watcher asks for after it sees a manifest change, in case
    /// the file was still being written at the first.
    pub const MANIFEST_SETTLE_CHECKS: u32 = 2;

    /// Whether the log is written to `./editor.log` instead of the console.
    /// A release build has no console, so this is the only way to see its
    /// log, slow frames included.
    pub const LOG_TO_FILE: bool = true;

    /// A frame that takes longer than this, or that arrives this long after
    /// it was asked for, is reported in the log with where the time went.
    pub const SLOW_FRAME: Duration = Duration::from_millis(50);

    /// Gamma the blocks are drawn with until View > Adjust Gamma changes it
    /// and it is saved in the user's settings: their colours as they are.
    pub const DEFAULT_GAMMA: f32 = 1.0;

    /// Lowest and highest gamma View > Adjust Gamma offers.
    pub const MIN_GAMMA: f32 = 0.2;
    pub const MAX_GAMMA: f32 = 3.0;

    /// Most variants of one block the picker cycles through with Tab.
    pub const MAX_BLOCK_VARIANTS: usize = 1024;

    pub const fn new() -> Self {
        Self {
            major_line_block_spacing: AtomicI32::new(Self::DEFAULT_MAJOR_LINE_BLOCK_SPACING),
            undo_history_limit: AtomicUsize::new(Self::DEFAULT_UNDO_HISTORY_LIMIT),
        }
    }

    /// Directory that holds extracted block textures.
    pub fn texture_cache_dir() -> &'static Path {
        Path::new("./texture_cache")
    }

    /// Manifest mapping texture keys to cached files.
    pub fn textures_manifest_path() -> PathBuf {
        Path::new(".").join(constants::TEXTURES_MANIFEST_FILE)
    }

    /// Fallback image used when a texture key cannot be resolved.
    pub fn missing_texture_path() -> &'static Path {
        Path::new("./assets/image-missing.png")
    }

    /// Directory that holds extracted block model JSONs.
    pub fn model_cache_dir() -> &'static Path {
        Path::new("./model_cache")
    }

    /// Manifest mapping model keys to cached files.
    pub fn models_manifest_path() -> PathBuf {
        Path::new(".").join(constants::MODELS_MANIFEST_FILE)
    }

    /// One-file copy of the model cache directory, read at startup in place
    /// of its many small files.
    pub fn models_bundle_path() -> PathBuf {
        Path::new(".").join(constants::MODELS_BUNDLE_FILE)
    }

    /// One-file copy of the texture cache directory.
    pub fn textures_bundle_path() -> PathBuf {
        Path::new(".").join(constants::TEXTURES_BUNDLE_FILE)
    }

    /// Manifest mapping block names to their blockstate definitions.
    pub fn blockstates_manifest_path() -> PathBuf {
        Path::new(".").join(constants::BLOCKSTATES_MANIFEST_FILE)
    }

    /// Manifest mapping block tags to the blocks and tags they list.
    pub fn block_tags_manifest_path() -> PathBuf {
        Path::new(".").join(constants::BLOCK_TAGS_MANIFEST_FILE)
    }

    /// The user's settings kept between sessions.
    pub fn user_settings_path() -> PathBuf {
        Path::new(".").join(constants::USER_SETTINGS_FILE)
    }

    /// Blocks between brighter major grid lines.
    pub fn major_line_block_spacing(&self) -> i32 {
        self.major_line_block_spacing.load(Ordering::Relaxed)
    }

    /// Sets major-line spacing in blocks. Values below 1 are clamped to 1.
    #[allow(dead_code)] // wired up when settings UI lands
    pub fn set_major_line_block_spacing(&self, value: i32) {
        self.major_line_block_spacing
            .store(value.max(1), Ordering::Relaxed);
    }

    /// Number of most recent transactions kept for undo.
    pub fn undo_history_limit(&self) -> usize {
        self.undo_history_limit.load(Ordering::Relaxed)
    }

    /// Sets how many transactions are kept for undo. Zero disables undo.
    #[allow(dead_code)] // wired up when settings UI lands
    pub fn set_undo_history_limit(&self, value: usize) {
        self.undo_history_limit.store(value, Ordering::Relaxed);
    }
}

pub static CONFIG: Config = Config::new();
