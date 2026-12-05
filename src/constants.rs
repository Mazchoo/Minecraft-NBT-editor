//! Fixed values baked into the build. Anything a user could reasonably tune
//! belongs in `config` instead.

/// WGSL source for textured blocks, embedded at compile time. The path is
/// relative to this file.
pub const BLOCKS_SHADER: &str = include_str!("rendering/shaders/blocks.wgsl");

/// WGSL source for per-vertex-coloured geometry: the reference grid and the
/// placement highlight.
pub const GRID_SHADER: &str = include_str!("rendering/shaders/grid.wgsl");

/// File name of the texture cache manifest at the repository root.
pub const TEXTURES_MANIFEST_FILE: &str = "_textures.cache.json";

/// File name of the model cache manifest at the repository root.
pub const MODELS_MANIFEST_FILE: &str = "_models.cache.json";

/// File name of the blockstate cache manifest at the repository root.
pub const BLOCKSTATES_MANIFEST_FILE: &str = "_blockstates.cache.json";

/// Share of the hotbar's remaining width a label may fill before it is cut
/// off, leaving room for the labels after it.
pub const HOTBAR_LABEL_WIDTH_FRACTION: f32 = 0.5;

/// Blockstate property naming the axis a block lies along.
pub const AXIS_PROPERTY: &str = "axis";

/// Value sets of blockstate properties whose multipart conditions do not
/// test every value: booleans, wall heights, redstone wire sides and bamboo
/// leaves. A
/// property whose tested values all fall in one set can take any of its
/// values, in this order.
pub const PROPERTY_VALUE_SETS: [&[&str]; 4] = [
    &["false", "true"],
    &["none", "low", "tall"],
    &["none", "side", "up"],
    &["none", "small", "large"],
];

/// Multipart property joining a block to the block below (chorus plant, glow
/// lichen). The picker lists its `true` states first, so a picked block
/// starts attached to the ground.
pub const DOWN_PROPERTY: &str = "down";

/// Value of a boolean blockstate property that is on.
pub const TRUE_VALUE: &str = "true";

/// Value of a boolean blockstate property that is off.
pub const FALSE_VALUE: &str = "false";

/// Blockstate properties joining a fence to the block on that side.
pub const SIDE_PROPERTIES: [&str; 4] = ["north", "east", "south", "west"];

/// The straight runs of a fence, as the sides each joins, in the order its
/// variants list them after the lone post: horizontal (east to west) and
/// then vertical (north to south), as seen from above with north up.
pub const FENCE_RUNS: [[&str; 2]; 2] = [["east", "west"], ["north", "south"]];

/// Blockstate property joining a vine or fire to the block above, or raising
/// a wall's post.
pub const UP_PROPERTY: &str = "up";

/// Blockstate property naming the direction a block points.
pub const FACING_PROPERTY: &str = "facing";

/// Values of [`FACING_PROPERTY`], in the order they are tried when working
/// out which one a state without the property is drawn as.
pub const IMPLICIT_FACINGS: [&str; 6] = ["north", "east", "south", "west", "up", "down"];

/// Blockstate property turning a free-standing sign, banner or head about
/// the vertical, clockwise from above.
pub const ROTATION_PROPERTY: &str = "rotation";

/// Property the editor adds to a block the Rotate tool turned to an
/// orientation none of its states draws: the faces its top and north side
/// point to, as `{top}_{north}`. It is not a blockstate property and is left
/// out of exported NBT.
pub const TURN_PROPERTY: &str = "editor_turn";

/// Number of values [`ROTATION_PROPERTY`] takes for a full turn.
pub const ROTATION_STEPS: u8 = 16;

/// Blockstate property naming which half of a double chest a block is.
pub const CHEST_TYPE_PROPERTY: &str = "type";

/// Blockstate property naming which half of its cell a slab fills.
pub const SLAB_TYPE_PROPERTY: &str = "type";

/// Blockstate property naming which half of its cell a stair or trapdoor
/// fills.
pub const HALF_PROPERTY: &str = "half";

/// Blockstate property naming how a stair joins its neighbours, or which way
/// a rail runs.
pub const SHAPE_PROPERTY: &str = "shape";

/// Values of [`HALF_PROPERTY`].
pub const HALF_BOTTOM: &str = "bottom";
pub const HALF_TOP: &str = "top";

/// Values of [`SHAPE_PROPERTY`] for a stair: a straight run, a corner with
/// one raised quarter (outer) and a corner with three (inner). The corner is
/// to the left or right of `facing`, seen from above with `facing` ahead.
pub const STAIR_STRAIGHT: &str = "straight";
pub const STAIR_OUTER_LEFT: &str = "outer_left";
pub const STAIR_OUTER_RIGHT: &str = "outer_right";
pub const STAIR_INNER_LEFT: &str = "inner_left";
pub const STAIR_INNER_RIGHT: &str = "inner_right";

/// Values of [`SHAPE_PROPERTY`] a stair takes, in the order its variants
/// list them. No other block takes them.
pub const STAIR_SHAPES: [&str; 5] = [
    STAIR_STRAIGHT,
    STAIR_OUTER_LEFT,
    STAIR_OUTER_RIGHT,
    STAIR_INNER_LEFT,
    STAIR_INNER_RIGHT,
];

/// Parts along each side of a cell that the Extend tool tells apart when it
/// places a stair: 27 in all, the 20 on a corner or an edge each a placement.
/// A fence is joined by the same parts, the 6 in the middle of a face each a
/// post.
pub const STAIR_PLACEMENT_PARTS: i32 = 3;

/// Blockstate values a flip swaps besides directions and sides: the axes
/// (`x`, `y`, `z`) whose flip swaps them, the property and its two values.
/// A vertical flip swaps tops and bottoms; a horizontal one swaps left and
/// right, and the rail shapes that mirror on that axis.
pub const FLIPPED_VALUES: [(&[&str], &str, &str, &str); 15] = [
    (&["y"], HALF_PROPERTY, "top", "bottom"),
    (&["y"], SLAB_TYPE_PROPERTY, "top", "bottom"),
    (&["y"], "face", "floor", "ceiling"),
    (&["y"], "attachment", "floor", "ceiling"),
    (&["y"], "vertical_direction", "up", "down"),
    (&["x", "z"], CHEST_TYPE_PROPERTY, "left", "right"),
    (&["x", "z"], "hinge", "left", "right"),
    (&["x", "z"], SHAPE_PROPERTY, "inner_left", "inner_right"),
    (&["x", "z"], SHAPE_PROPERTY, "outer_left", "outer_right"),
    (&["x"], SHAPE_PROPERTY, "ascending_east", "ascending_west"),
    (&["x"], SHAPE_PROPERTY, "north_east", "north_west"),
    (&["x"], SHAPE_PROPERTY, "south_east", "south_west"),
    (&["z"], SHAPE_PROPERTY, "ascending_north", "ascending_south"),
    (&["z"], SHAPE_PROPERTY, "north_east", "south_east"),
    (&["z"], SHAPE_PROPERTY, "north_west", "south_west"),
];

/// Side length, in texels, of the layout chest atlases are drawn on. A larger
/// atlas is the same layout scaled up.
pub const CHEST_ATLAS_SIZE: u32 = 64;

/// Prefix of the texture keys of tiles cut from chest atlases.
pub const CHEST_TILE_PREFIX: &str = "chest";

/// Folder, under `textures/`, of the entity textures cut into tiles.
pub const ENTITY_TEXTURE_DIR: &str = "entity";

/// Chest atlases, under `textures/`; one file per material and half.
pub const CHEST_TEXTURE_DIR: &str = "entity/chest";

/// Bed atlases, under `textures/`; one file per colour.
pub const BED_TEXTURE_DIR: &str = "entity/bed";

/// Side length, in texels, of the layout bed atlases are drawn on.
pub const BED_ATLAS_SIZE: u32 = 64;

/// Prefix of the texture keys of tiles cut from bed atlases.
pub const BED_TILE_PREFIX: &str = "bed";

/// Blockstate property naming which half of a bed a block is.
pub const BED_PART_PROPERTY: &str = "part";

/// Value of [`BED_PART_PROPERTY`] for the half with the pillow.
pub const BED_HEAD_PART: &str = "head";

/// Value of [`BED_PART_PROPERTY`] for the other half, a bed's default state.
pub const BED_FOOT_PART: &str = "foot";

/// Colour of a bed or banner whose block name carries none.
pub const DEFAULT_DYE_COLOUR: &str = "white";

/// Atlas of an inactive conduit's shell, under `textures/`.
pub const CONDUIT_TEXTURE: &str = "entity/conduit/base";

/// Width, in texels, of the layout the conduit atlas is drawn on.
pub const CONDUIT_ATLAS_SIZE: u32 = 32;

/// Prefix of the texture keys of tiles cut from the conduit atlas.
pub const CONDUIT_TILE_PREFIX: &str = "conduit";

/// Star layers of the end portal and end gateway surface, under `textures/`.
pub const END_PORTAL_STARS_TEXTURE: &str = "entity/end_portal";

/// Backdrop of the end portal and end gateway surface, under `textures/`.
pub const END_PORTAL_SKY_TEXTURE: &str = "environment/end_sky";

/// Texture key of the surface baked from [`END_PORTAL_STARS_TEXTURE`] and
/// [`END_PORTAL_SKY_TEXTURE`].
pub const END_PORTAL_SURFACE_TEXTURE: &str = "end_portal_surface";

/// Colour of the backdrop, then of each star layer, as vanilla's end portal
/// shader weights them.
pub const END_PORTAL_LAYER_COLOURS: [[f32; 3]; 16] = [
    [0.022087, 0.098399, 0.110818],
    [0.011892, 0.095924, 0.089485],
    [0.027636, 0.101689, 0.100326],
    [0.046564, 0.109883, 0.114838],
    [0.064901, 0.117696, 0.097189],
    [0.063761, 0.086895, 0.123646],
    [0.084817, 0.111994, 0.166380],
    [0.097489, 0.154120, 0.091064],
    [0.106152, 0.131144, 0.195191],
    [0.097721, 0.110188, 0.187229],
    [0.133516, 0.138278, 0.148582],
    [0.070006, 0.243332, 0.235792],
    [0.196766, 0.142899, 0.214696],
    [0.047281, 0.315338, 0.321970],
    [0.204675, 0.390010, 0.302066],
    [0.080955, 0.314821, 0.661491],
];

/// Side, in star-texture texels, of the square each surface texel takes the
/// brightest of, so single-texel stars survive the bake.
pub const END_PORTAL_STAR_POOL: u32 = 2;

/// Bottom and top of the end portal's surface, in model units.
pub const END_PORTAL_BOTTOM: f32 = 6.0;
pub const END_PORTAL_TOP: f32 = 12.0;

/// Mob head atlases, under `textures/`.
pub const SKELETON_SKULL_TEXTURE: &str = "entity/skeleton/skeleton";
pub const WITHER_SKELETON_SKULL_TEXTURE: &str = "entity/skeleton/wither_skeleton";
pub const ZOMBIE_HEAD_TEXTURE: &str = "entity/zombie/zombie";
pub const CREEPER_HEAD_TEXTURE: &str = "entity/creeper/creeper";
pub const PIGLIN_HEAD_TEXTURE: &str = "entity/piglin/piglin";
pub const DRAGON_HEAD_TEXTURE: &str = "entity/enderdragon/dragon";
/// The default skin a player head without an owner shows: `wide/steve` from
/// 1.19.3, `steve` before.
pub const PLAYER_HEAD_TEXTURES: [&str; 2] = ["entity/player/wide/steve", "entity/steve"];

/// Width, in texels, of the layout mob head atlases other than the dragon's
/// are drawn on.
pub const HEAD_ATLAS_SIZE: u32 = 64;

/// Width, in texels, of the layout the dragon atlas is drawn on.
pub const DRAGON_ATLAS_SIZE: u32 = 256;

/// Prefix of the texture keys of tiles cut from mob head atlases.
pub const HEAD_TILE_PREFIX: &str = "head";

/// Height, in model units, at which a floor dragon head's model origin sits:
/// vanilla lifts the 3/4-scale model by 0.374375 blocks.
pub const DRAGON_HEAD_LIFT: f32 = 5.99;

/// Scale vanilla draws the dragon head at.
pub const DRAGON_HEAD_SCALE: f32 = 0.75;

/// How much the hat layer of a zombie or player head stands off the head.
pub const HEAD_HAT_INFLATE: f32 = 0.25;

/// Block texture of the top of a bell: 8x8 texels at the top-left.
pub const BELL_TOP_TEXTURE: &str = "bell_top";

/// Block texture of a side of a bell: the 6x7 body above the 8x2 lip.
pub const BELL_SIDE_TEXTURE: &str = "bell_side";

/// Block texture of the underside of a bell: 8x8 texels at the top-left.
pub const BELL_BOTTOM_TEXTURE: &str = "bell_bottom";

/// Namespace assumed for a block id written without one, as Minecraft does.
pub const DEFAULT_NAMESPACE: &str = "minecraft";

/// Blockstate property naming a crop's growth stage.
pub const AGE_PROPERTY: &str = "age";

/// Blockstate property naming the signal strength in redstone wire.
pub const POWER_PROPERTY: &str = "power";

/// Tint that leaves a texture's own colours unchanged.
pub const NO_TINT: [u8; 4] = [255; 4];

/// Tint of grass.
pub const GRASS_TINT: [u8; 4] = [145, 189, 89, 255];

/// Tint of leaves, vines and ferns.
pub const FOLIAGE_TINT: [u8; 4] = [72, 181, 24, 255];

/// Tint of lily pads.
pub const LILY_PAD_TINT: [u8; 4] = [32, 128, 48, 255];

/// Tint of water.
pub const WATER_TINT: [u8; 4] = [63, 118, 228, 255];

/// Tint of a melon or pumpkin stem at each growth stage, youngest first. A
/// stem joined to its fruit takes the last.
pub const STEM_TINTS: [[u8; 4]; 8] = [
    [0, 255, 0, 255],
    [32, 247, 4, 255],
    [64, 239, 8, 255],
    [96, 231, 12, 255],
    [128, 223, 16, 255],
    [160, 215, 20, 255],
    [192, 207, 24, 255],
    [224, 199, 28, 255],
];

/// First two bytes of a gzip stream. Structure files are normally gzipped.
pub const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];

/// Deepest nesting of tags read from an NBT file, as in Minecraft.
pub const NBT_MAX_DEPTH: usize = 512;

/// Structure file tag: the structure's extent on each axis.
pub const STRUCTURE_SIZE_TAG: &str = "size";

/// Structure file tag: the block states `blocks` refer to.
pub const STRUCTURE_PALETTE_TAG: &str = "palette";

/// Structure file tag: several palettes, written instead of `palette` by
/// structures with random variants.
pub const STRUCTURE_PALETTES_TAG: &str = "palettes";

/// Structure file tag: the placed blocks.
pub const STRUCTURE_BLOCKS_TAG: &str = "blocks";

/// Structure file tag: the entities.
pub const STRUCTURE_ENTITIES_TAG: &str = "entities";

/// Structure file tag: the Minecraft data version the file was saved by.
pub const STRUCTURE_DATA_VERSION_TAG: &str = "DataVersion";

/// Palette entry tag: the namespaced block id.
pub const PALETTE_NAME_TAG: &str = "Name";

/// Palette entry tag: the blockstate properties.
pub const PALETTE_PROPERTIES_TAG: &str = "Properties";

/// Block tag: the cell, as three integers.
pub const BLOCK_POS_TAG: &str = "pos";

/// Block tag: the index of the block's palette entry.
pub const BLOCK_STATE_TAG: &str = "state";

/// Block tag: the block entity's data.
pub const BLOCK_ENTITY_TAG: &str = "nbt";

/// Entity tag: the exact position, as three doubles.
pub const ENTITY_POS_TAG: &str = "pos";

/// Entity tag: the cell, as three integers.
pub const ENTITY_BLOCK_POS_TAG: &str = "blockPos";

/// `DataVersion` written for a structure that was not imported from a file:
/// Minecraft 1.20.1.
pub const EXPORT_DATA_VERSION: i32 = 3465;

/// File name suggested when exporting a structure.
pub const EXPORT_FILE_NAME: &str = "structure.nbt";

/// File name suggested when exporting an OBJ model.
pub const OBJ_EXPORT_FILE_NAME: &str = "structure.obj";

/// Extension of the material library written beside an OBJ model.
pub const OBJ_MATERIAL_EXTENSION: &str = "mtl";

/// Added to the OBJ file's stem to name the folder its textures are written to.
pub const OBJ_TEXTURES_DIR_SUFFIX: &str = "_textures";

/// File name suggested when exporting a GLB model.
pub const GLB_EXPORT_FILE_NAME: &str = "structure.glb";

/// First four bytes of a GLB file: `glTF`.
pub const GLB_MAGIC: u32 = 0x4654_6C67;

/// Version of the GLB container written.
pub const GLB_VERSION: u32 = 2;

/// Type of the GLB chunk holding the glTF JSON: `JSON`.
pub const GLB_JSON_CHUNK: u32 = 0x4E4F_534A;

/// Type of the GLB chunk holding the binary buffer: `BIN`.
pub const GLB_BIN_CHUNK: u32 = 0x004E_4942;

/// Byte boundary GLB chunks and the buffer views in them are padded to.
pub const GLB_ALIGNMENT: usize = 4;

/// glTF component type of a 32-bit float.
pub const GLTF_FLOAT: u32 = 5126;

/// glTF component type of an unsigned 32-bit integer.
pub const GLTF_UNSIGNED_INT: u32 = 5125;

/// glTF buffer view target for vertex attributes.
pub const GLTF_ARRAY_BUFFER: u32 = 34962;

/// glTF buffer view target for vertex indices.
pub const GLTF_ELEMENT_ARRAY_BUFFER: u32 = 34963;

/// glTF sampler filter that takes the nearest pixel, keeping textures sharp.
pub const GLTF_NEAREST: u32 = 9728;

/// Material name of faces drawn with the missing texture in a model export.
pub const MODEL_MISSING_MATERIAL_NAME: &str = "missing";

/// Steps per block that exported positions and texture coordinates are
/// rounded to. Vertices that round to the same step are written once.
pub const MODEL_UNITS_PER_BLOCK: f64 = 100_000.0;

/// How far, in blocks, a vertex may be from a side of its cell and still
/// count as lying on it.
pub const MODEL_SIDE_TOLERANCE: f32 = 1e-4;
