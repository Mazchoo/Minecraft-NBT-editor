//! Blockstate properties and values the editor reads
//! All blocks should have all variants findable with the variant tool
//! However, for convience sometimes a block falls into a certain like a fence or stairs
//! In this case blocks that fall into that pattern will place variants according
//! to sub-block locations and have an ordering that makes it easier for the
//! user to find variants.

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

/// The straight runs of a fence or wall, as the sides each joins, in the
/// order its variants list them after the lone post: horizontal (east to west) and
/// then vertical (north to south), as seen from above with north up.
pub const FENCE_RUNS: [[&str; 2]; 2] = [["east", "west"], ["north", "south"]];

/// Values of a wall's [`SIDE_PROPERTIES`]: no arm, an arm that stops short
/// of the top of the cell, and one that reaches it.
pub const WALL_NONE: &str = "none";
pub const WALL_LOW: &str = "low";
pub const WALL_TALL: &str = "tall";

/// Every height a side of a wall takes.
pub const WALL_HEIGHTS: [&str; 3] = [WALL_NONE, WALL_LOW, WALL_TALL];

/// Height of the arms the editor gives a wall it joins itself.
pub const WALL_JOINED_HEIGHT: &str = WALL_TALL;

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

/// Values of [`SHAPE_PROPERTY`] for a flat, straight rail.
pub const RAIL_NORTH_SOUTH: &str = "north_south";
pub const RAIL_EAST_WEST: &str = "east_west";

/// Shape a rail takes when nothing else picks one: in the middle of a floor
/// or on a ceiling.
pub const RAIL_DEFAULT_SHAPE: &str = RAIL_NORTH_SOUTH;

/// Start of the [`SHAPE_PROPERTY`] value of a rail sloping up towards a
/// side, followed by the side's name.
pub const RAIL_ASCENDING_PREFIX: &str = "ascending_";

/// Values of [`SHAPE_PROPERTY`] a rail takes. A curve is named by the two
/// sides it joins, north or south first. No other block takes them; powered,
/// detector and activator rails have no curves.
pub const RAIL_SHAPES: [&str; 10] = [
    RAIL_NORTH_SOUTH,
    RAIL_EAST_WEST,
    "ascending_east",
    "ascending_west",
    "ascending_north",
    "ascending_south",
    "south_east",
    "south_west",
    "north_west",
    "north_east",
];

/// Parts along each side of a cell that the Extend tool tells apart when it
/// places a stair: 27 in all, the 20 on a corner or an edge each a placement.
/// A fence or wall is joined by the same parts, the 6 in the middle of a face
/// each a post.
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
