use std::collections::BTreeMap;

use glam::IVec3;

use crate::models::has_fence_structure::has_fence_structure;
use crate::models::has_rail_structure::has_rail_structure;
use crate::models::has_stairs_structure::has_stairs_structure;
use crate::models::has_wall_structure::has_wall_structure;
use crate::models::{Face, StateRotation};
use crate::resource_id::resource_id;
use crate::variants_constants::{
    AXIS_PROPERTY, FACING_PROPERTY, FALSE_VALUE, FLIPPED_VALUES, HALF_BOTTOM, HALF_PROPERTY,
    HALF_TOP, IMPLICIT_FACINGS, RAIL_ASCENDING_PREFIX, RAIL_DEFAULT_SHAPE, RAIL_EAST_WEST,
    RAIL_NORTH_SOUTH, ROTATION_PROPERTY, ROTATION_STEPS, SHAPE_PROPERTY, SIDE_PROPERTIES,
    STAIR_INNER_LEFT, STAIR_INNER_RIGHT, STAIR_OUTER_LEFT, STAIR_OUTER_RIGHT, STAIR_STRAIGHT,
    TRUE_VALUE, TURN_PROPERTY, UP_PROPERTY, WALL_JOINED_HEIGHT, WALL_NONE,
};

/// One entry of a structure's `palette`: the block's `Name` and `Properties`,
/// exactly as they are written to the NBT file.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockState {
    /// Namespaced block id, e.g. `minecraft:oak_log`.
    pub name: String,
    /// Blockstate properties, e.g. `axis` -> `x`. Empty for the block's
    /// default state, in which case the NBT entry has no `Properties` tag.
    pub properties: BTreeMap<String, String>,
}

impl BlockState {
    /// The default state of block `id`. An id without a namespace, such as a
    /// name typed in a test, is taken to be in `minecraft`.
    #[cfg(test)]
    pub fn default_of(id: &str) -> Self {
        Self::new(id, BTreeMap::new())
    }

    /// The state of block `id` with `properties`. An id without a namespace
    /// is taken to be in `minecraft`.
    pub fn new(id: &str, properties: BTreeMap<String, String>) -> Self {
        Self {
            name: resource_id(id),
            properties,
        }
    }

    /// This state turned about the axis through `about`, clockwise as seen
    /// looking at that face from outside: the next of the three quarter
    /// turns that its properties can express and that changes them. `None`
    /// when there is none.
    pub fn rotated(&self, about: Face) -> Option<Self> {
        (1..=3)
            .filter_map(|quarter_turns| turned(&self.properties, about, quarter_turns))
            .find(|properties| *properties != self.properties)
            .map(|properties| Self {
                name: self.name.clone(),
                properties,
            })
    }

    /// The free turn the Rotate tool gave this block ([`TURN_PROPERTY`]).
    pub fn turn(&self) -> StateRotation {
        StateRotation::from_turn_property(&self.properties)
    }

    /// This state as it is written to NBT: without [`TURN_PROPERTY`], and
    /// with the free turn written into the blockstate instead. `facing`
    /// takes the direction the turn moves it to, whether or not the block
    /// has a variant for it: a door laid flat is `facing=up`. A state
    /// without `facing` has its `axis` turned, or failing that gains a
    /// `facing` naming where its top points, when that is no longer up. A
    /// turn about the direction the block faces is not written.
    pub fn exported(&self) -> Self {
        let turn = self.turn();
        let mut out = self.with_turn(StateRotation::IDENTITY);
        if turn.is_identity() {
            return out;
        }
        let property = |name: &str| self.properties.get(name).map(String::as_str);
        if let Some(facing) = property(FACING_PROPERTY).and_then(Face::from_name) {
            out.properties.insert(
                FACING_PROPERTY.to_owned(),
                facing.rotate(turn).name().to_owned(),
            );
        } else if let Some(axis) = property(AXIS_PROPERTY).and_then(Face::from_axis_name) {
            out.properties.insert(
                AXIS_PROPERTY.to_owned(),
                axis.rotate(turn).axis_name().to_owned(),
            );
        } else if Face::Up.rotate(turn) != Face::Up {
            out.properties.insert(
                FACING_PROPERTY.to_owned(),
                Face::Up.rotate(turn).name().to_owned(),
            );
        }
        out
    }

    /// This state with its free turn set to `turn`.
    pub fn with_turn(&self, turn: StateRotation) -> Self {
        let mut out = self.clone();
        if turn.is_identity() {
            out.properties.remove(TURN_PROPERTY);
        } else {
            out.properties
                .insert(TURN_PROPERTY.to_owned(), turn.turn_value());
        }
        out
    }

    /// This state with the orientation it is drawn in written out. A state
    /// may leave out `rotation` or `facing` although its block is drawn by
    /// them. Each one that is missing is added when the block is drawn
    /// differently for some of its values, set to the value the block is
    /// drawn the same with. `draws_alike` tells whether a state is drawn the
    /// same as this one.
    pub fn with_implicit_orientation(&self, draws_alike: impl Fn(&Self) -> bool) -> Self {
        let quarter = usize::from(ROTATION_STEPS / 4);
        let rotations = (0..ROTATION_STEPS)
            .step_by(quarter)
            .map(|step| step.to_string());
        let facings = IMPLICIT_FACINGS.iter().map(|facing| (*facing).to_owned());
        let mut out = self.clone();
        for (property, values) in [
            (ROTATION_PROPERTY, rotations.collect::<Vec<_>>()),
            (FACING_PROPERTY, facings.collect()),
        ] {
            if out.properties.contains_key(property) {
                continue;
            }
            let alike: Vec<bool> = values
                .iter()
                .map(|value| {
                    let mut candidate = out.clone();
                    candidate
                        .properties
                        .insert(property.to_owned(), value.clone());
                    draws_alike(&candidate)
                })
                .collect();
            if let Some(implicit) = alike.iter().position(|&alike| alike)
                && alike.contains(&false)
            {
                out.properties
                    .insert(property.to_owned(), values[implicit].clone());
            }
        }
        out
    }

    /// This stair shaped to sit in `part` of its cell: -1, 0 or 1 per axis,
    /// 0 being the middle. A corner gives the outer corner whose raised
    /// quarter is there. The middle of a horizontal edge gives the straight
    /// stair whose step runs along it, and of a vertical edge the inner
    /// corner around it, in the half the state already has. `None` for a
    /// part on neither a corner nor an edge, or a state that is not a stair.
    pub fn stairs_in(&self, part: IVec3) -> Option<Self> {
        if !has_stairs_structure(&self.properties) {
            return None;
        }
        let (facing, shape) = match (sides_of(part), part.y) {
            ([Some(facing), None] | [None, Some(facing)], side) if side != 0 => {
                (facing, STAIR_STRAIGHT)
            }
            ([Some(facing), Some(side)], level) => {
                // Left of `facing` is a quarter turn anticlockwise from above.
                let left = facing.turned_about(Face::Down) == side;
                let shape = match (level != 0, left) {
                    (true, true) => STAIR_OUTER_LEFT,
                    (true, false) => STAIR_OUTER_RIGHT,
                    (false, true) => STAIR_INNER_LEFT,
                    (false, false) => STAIR_INNER_RIGHT,
                };
                (facing, shape)
            }
            _ => return None,
        };
        let mut out = self.clone();
        let mut set = |property: &str, value: &str| {
            out.properties.insert(property.to_owned(), value.to_owned());
        };
        set(FACING_PROPERTY, facing.name());
        set(SHAPE_PROPERTY, shape);
        match part.y {
            0 => {}
            level if level < 0 => set(HALF_PROPERTY, HALF_BOTTOM),
            _ => set(HALF_PROPERTY, HALF_TOP),
        }
        Some(out)
    }

    /// This fence joined to sit in `part` of its cell: -1, 0 or 1 per axis,
    /// 0 being the middle. A corner gives the two arms that go around it,
    /// and so does the middle of a vertical edge. The middle of a
    /// horizontal edge gives a post with one arm reaching towards that
    /// edge, and the middle of a face a lone post. `None` for a state that
    /// is not a fence.
    pub fn fence_in(&self, part: IVec3) -> Option<Self> {
        if !has_fence_structure(&self.properties) {
            return None;
        }
        let joined = joined_sides(part);
        let mut out = self.clone();
        for side in SIDE_PROPERTIES {
            let on = joined.iter().any(|face| face.name() == side);
            let value = if on { TRUE_VALUE } else { FALSE_VALUE };
            out.properties.insert(side.to_owned(), value.to_owned());
        }
        Some(out)
    }

    /// This wall joined to sit in `part` of its cell, by the same parts as a
    /// fence ([`Self::fence_in`]): its post is raised and each arm is
    /// [`WALL_JOINED_HEIGHT`]. `None` for a state that is not a wall.
    pub fn wall_in(&self, part: IVec3) -> Option<Self> {
        if !has_wall_structure(&self.properties) {
            return None;
        }
        let joined = joined_sides(part);
        let mut out = self.clone();
        out.properties
            .insert(UP_PROPERTY.to_owned(), TRUE_VALUE.to_owned());
        for side in SIDE_PROPERTIES {
            let on = joined.iter().any(|face| face.name() == side);
            let value = if on { WALL_JOINED_HEIGHT } else { WALL_NONE };
            out.properties.insert(side.to_owned(), value.to_owned());
        }
        Some(out)
    }

    /// This rail shaped to rest on `face`, the face of the neighbouring block
    /// its cell sits against, clicked in `part` of its cell: -1, 0 or 1 per
    /// axis, 0 being the middle. On top of a block a corner gives the curve
    /// whose inner corner is there, the middle of an edge the flat rail
    /// running towards that edge, and the middle of the face
    /// [`RAIL_DEFAULT_SHAPE`]. Against a side of a block it slopes up that
    /// side, and under a block it is [`RAIL_DEFAULT_SHAPE`]. It is never
    /// turned. `None` for a state that is not a rail.
    pub fn rail_on(&self, face: Face, part: IVec3) -> Option<Self> {
        if !has_rail_structure(&self.properties) {
            return None;
        }
        let shape = match face {
            Face::Up => match sides_of(part) {
                [Some(_), None] => RAIL_NORTH_SOUTH.to_owned(),
                [None, Some(_)] => RAIL_EAST_WEST.to_owned(),
                [Some(first), Some(second)] => format!("{}_{}", first.name(), second.name()),
                [None, None] => RAIL_DEFAULT_SHAPE.to_owned(),
            },
            Face::Down => RAIL_DEFAULT_SHAPE.to_owned(),
            side => format!("{RAIL_ASCENDING_PREFIX}{}", side.opposite().name()),
        };
        let mut out = self.with_turn(StateRotation::IDENTITY);
        out.properties.insert(SHAPE_PROPERTY.to_owned(), shape);
        Some(out)
    }

    /// This state mirrored across the plane through the block's centre
    /// parallel to `across`, so that face and its opposite swap. `None` when
    /// its properties cannot express the flip or it changes nothing.
    pub fn flipped(&self, across: Face) -> Option<Self> {
        mirrored(&self.properties, across)
            .filter(|properties| *properties != self.properties)
            .map(|properties| Self {
                name: self.name.clone(),
                properties,
            })
    }
}

/// The sides of its cell that `part` lies on, north or south first and then
/// west or east: `None` where it is in the middle. The Extend tool shapes
/// stairs and fences by them.
fn sides_of(part: IVec3) -> [Option<Face>; 2] {
    [(part.z, Face::North), (part.x, Face::West)].map(|(side, low)| match side {
        0 => None,
        side if side < 0 => Some(low),
        _ => Some(low.opposite()),
    })
}

/// The sides a fence or wall in `part` of its cell is joined on: both sides
/// of a corner or of the middle of a vertical edge, the one side of the
/// middle of a horizontal edge, and none in the middle of a face.
fn joined_sides(part: IVec3) -> Vec<Face> {
    match (sides_of(part), part.y) {
        ([Some(side), None] | [None, Some(side)], level) if level != 0 => vec![side],
        ([Some(first), Some(second)], _) => vec![first, second],
        _ => Vec::new(),
    }
}

/// `properties` flipped across the plane parallel to `across`. `facing` and
/// properties named after a face take the mirrored face, `rotation` is
/// reflected about the flip axis, a free turn is mirrored, and
/// [`FLIPPED_VALUES`] swap. `axis` is unchanged. `None` when a face property would land on a face the state has
/// no property for.
fn mirrored(
    properties: &BTreeMap<String, String>,
    across: Face,
) -> Option<BTreeMap<String, String>> {
    let mut out = properties.clone();
    if let Some(face) = properties
        .get(FACING_PROPERTY)
        .and_then(|value| Face::from_name(value))
    {
        out.insert(
            FACING_PROPERTY.to_owned(),
            face.mirrored_across(across).name().to_owned(),
        );
    }
    if let Some(step) = properties
        .get(ROTATION_PROPERTY)
        .and_then(|value| value.parse::<u8>().ok())
    {
        // Step 0 faces south and steps run clockwise from above, so an
        // east-west flip negates the step and a north-south flip reflects
        // it about the half turn.
        let step = step % ROTATION_STEPS;
        let step = match across {
            Face::East | Face::West => ROTATION_STEPS - step,
            Face::North | Face::South => ROTATION_STEPS + ROTATION_STEPS / 2 - step,
            Face::Up | Face::Down => step,
        };
        out.insert(
            ROTATION_PROPERTY.to_owned(),
            (step % ROTATION_STEPS).to_string(),
        );
    }
    for face in Face::ALL {
        if let Some(value) = properties.get(face.name()) {
            let target = face.mirrored_across(across).name();
            if !properties.contains_key(target) {
                return None;
            }
            out.insert(target.to_owned(), value.clone());
        }
    }
    if properties.contains_key(TURN_PROPERTY) {
        let turn = StateRotation::from_turn_property(properties).mirrored_across(across);
        out.insert(TURN_PROPERTY.to_owned(), turn.turn_value());
    }
    let axis = across.axis_name();
    for (axes, property, a, b) in FLIPPED_VALUES {
        if !axes.contains(&axis) {
            continue;
        }
        let swapped = match properties.get(property).map(String::as_str) {
            Some(value) if value == a => b,
            Some(value) if value == b => a,
            _ => continue,
        };
        out.insert(property.to_owned(), swapped.to_owned());
    }
    Some(out)
}

/// `properties` after `quarter_turns` quarter turns about `about`. `facing`
/// and `axis` take the turned direction, `rotation` steps about the vertical
/// only, and properties named after a face move to the face they turn to.
/// `None` when one of those would land on a face the state has no property
/// for.
fn turned(
    properties: &BTreeMap<String, String>,
    about: Face,
    quarter_turns: u8,
) -> Option<BTreeMap<String, String>> {
    let turn = |face: Face| (0..quarter_turns).fold(face, |face, _| face.turned_about(about));
    let mut out = properties.clone();
    if let Some(face) = properties
        .get(FACING_PROPERTY)
        .and_then(|value| Face::from_name(value))
    {
        out.insert(FACING_PROPERTY.to_owned(), turn(face).name().to_owned());
    }
    if let Some(face) = properties
        .get(AXIS_PROPERTY)
        .and_then(|value| Face::from_axis_name(value))
    {
        out.insert(AXIS_PROPERTY.to_owned(), turn(face).axis_name().to_owned());
    }
    if let Some(step) = properties
        .get(ROTATION_PROPERTY)
        .and_then(|value| value.parse::<u8>().ok())
    {
        let quarter = ROTATION_STEPS / 4 * quarter_turns;
        let step = step % ROTATION_STEPS;
        let step = match about {
            Face::Up => step + quarter,
            Face::Down => step + ROTATION_STEPS - quarter,
            _ => step,
        };
        out.insert(
            ROTATION_PROPERTY.to_owned(),
            (step % ROTATION_STEPS).to_string(),
        );
    }
    for face in Face::ALL {
        if let Some(value) = properties.get(face.name()) {
            let target = turn(face).name();
            if !properties.contains_key(target) {
                return None;
            }
            out.insert(target.to_owned(), value.clone());
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_of_adds_the_minecraft_namespace_only_when_missing() {
        assert_eq!(BlockState::default_of("stone").name, "minecraft:stone");
        assert_eq!(
            BlockState::default_of("create:cogwheel").name,
            "create:cogwheel"
        );
        assert!(BlockState::default_of("stone").properties.is_empty());
    }

    fn props(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn state(pairs: &[(&str, &str)]) -> BlockState {
        BlockState::new("block", props(pairs))
    }

    fn stair(facing: &str, half: &str, shape: &str) -> BlockState {
        state(&[
            ("facing", facing),
            ("half", half),
            ("shape", shape),
            ("waterlogged", "false"),
        ])
    }

    /// A fence joined on the sides named in `joined`, e.g. `"ns"`.
    fn fence(joined: &str) -> BlockState {
        let side = |letter: char| {
            if joined.contains(letter) {
                "true"
            } else {
                "false"
            }
        };
        state(&[
            ("north", side('n')),
            ("east", side('e')),
            ("south", side('s')),
            ("west", side('w')),
        ])
    }

    fn rail(shape: &str) -> BlockState {
        state(&[("shape", shape), ("waterlogged", "false")])
    }

    #[test]
    fn a_rail_on_a_floor_is_shaped_by_the_clicked_part() {
        let selected = rail("ascending_east");
        for (x, z, shape) in [
            (0, 0, "north_south"),
            (0, -1, "north_south"),
            (0, 1, "north_south"),
            (1, 0, "east_west"),
            (-1, 0, "east_west"),
            (1, -1, "north_east"),
            (-1, -1, "north_west"),
            (1, 1, "south_east"),
            (-1, 1, "south_west"),
        ] {
            assert_eq!(
                selected.rail_on(Face::Up, IVec3::new(x, -1, z)),
                Some(rail(shape)),
                "{x} {z}"
            );
        }
    }

    #[test]
    fn a_rail_climbs_a_wall_and_lies_plain_under_a_ceiling() {
        // Clicked on a block's east face, the rail is east of it and climbs
        // towards it, westwards.
        for (face, shape) in [
            (Face::East, "ascending_west"),
            (Face::West, "ascending_east"),
            (Face::North, "ascending_south"),
            (Face::South, "ascending_north"),
        ] {
            for part in [IVec3::ZERO, IVec3::ONE, -IVec3::ONE] {
                assert_eq!(
                    rail("north_east").rail_on(face, part),
                    Some(rail(shape)),
                    "{face:?}"
                );
            }
        }
        assert_eq!(
            rail("north_east").rail_on(Face::Down, IVec3::new(1, 1, 1)),
            Some(rail("north_south"))
        );
    }

    #[test]
    fn a_rail_keeps_its_other_properties_and_loses_any_turn() {
        let powered = state(&[("powered", "true"), ("shape", "east_west")]);
        let turned = powered.with_turn(StateRotation::quarter_turn(Face::East));
        assert_eq!(
            turned.rail_on(Face::South, IVec3::ZERO),
            Some(state(&[("powered", "true"), ("shape", "ascending_north")]))
        );
    }

    #[test]
    fn only_rails_are_shaped_as_rails() {
        assert_eq!(
            stair("east", "bottom", "straight").rail_on(Face::Up, IVec3::NEG_Y),
            None
        );
        assert_eq!(state(&[]).rail_on(Face::Up, IVec3::NEG_Y), None);
        assert_eq!(fence("ns").rail_on(Face::Up, IVec3::NEG_Y), None);
    }

    #[test]
    fn a_fence_in_the_middle_of_a_face_is_a_post() {
        for face in Face::ALL {
            assert_eq!(
                fence("nesw").fence_in(face.offset()),
                Some(fence("")),
                "{face:?}"
            );
        }
        assert_eq!(fence("ns").fence_in(IVec3::ZERO), Some(fence("")));
    }

    #[test]
    fn a_fence_on_a_corner_or_a_vertical_edge_goes_around_it() {
        for (x, z, joined) in [(-1, -1, "nw"), (1, -1, "ne"), (-1, 1, "sw"), (1, 1, "se")] {
            for y in -1..=1 {
                assert_eq!(
                    fence("").fence_in(IVec3::new(x, y, z)),
                    Some(fence(joined)),
                    "{x} {y} {z}"
                );
            }
        }
    }

    #[test]
    fn a_fence_on_a_horizontal_edge_is_a_post_joined_towards_it() {
        for (x, z, joined) in [(0, -1, "n"), (0, 1, "s"), (-1, 0, "w"), (1, 0, "e")] {
            for y in [-1, 1] {
                assert_eq!(
                    fence("nesw").fence_in(IVec3::new(x, y, z)),
                    Some(fence(joined)),
                    "{x} {y} {z}"
                );
            }
        }
    }

    /// A wall with tall arms on the sides named in `joined`, its post raised
    /// or not.
    fn wall(joined: &str, up: &str) -> BlockState {
        let side = |letter: char| {
            if joined.contains(letter) {
                "tall"
            } else {
                "none"
            }
        };
        state(&[
            ("north", side('n')),
            ("east", side('e')),
            ("south", side('s')),
            ("west", side('w')),
            ("up", up),
        ])
    }

    #[test]
    fn a_wall_is_joined_by_the_same_parts_as_a_fence_with_tall_arms() {
        let selected = state(&[
            ("north", "low"),
            ("east", "low"),
            ("south", "none"),
            ("west", "tall"),
            ("up", "false"),
        ]);
        for (part, joined) in [
            (IVec3::ZERO, ""),
            (IVec3::NEG_Y, ""),
            (IVec3::X, ""),
            (IVec3::new(0, 1, -1), "n"),
            (IVec3::new(1, -1, 0), "e"),
            (IVec3::new(0, -1, 1), "s"),
            (IVec3::new(-1, 1, 0), "w"),
            (IVec3::new(1, 1, -1), "ne"),
            (IVec3::new(-1, 0, 1), "sw"),
        ] {
            assert_eq!(selected.wall_in(part), Some(wall(joined, "true")), "{part}");
        }
    }

    #[test]
    fn only_walls_are_joined_as_walls() {
        let part = IVec3::new(1, -1, 1);
        assert_eq!(fence("ns").wall_in(part), None);
        assert_eq!(state(&[]).wall_in(part), None);
        assert_eq!(wall("ns", "true").fence_in(part), None);
    }

    #[test]
    fn only_fences_are_joined() {
        let part = IVec3::new(1, -1, 1);
        assert_eq!(stair("east", "bottom", "straight").fence_in(part), None);
        assert_eq!(state(&[]).fence_in(part), None);
        // Vines join their sides as a fence does, but also the block above.
        let vine = state(&[
            ("north", "true"),
            ("east", "false"),
            ("south", "false"),
            ("west", "false"),
            ("up", "false"),
        ]);
        assert_eq!(vine.fence_in(part), None);
    }

    #[test]
    fn a_stair_in_a_corner_is_the_outer_corner_raised_there() {
        let selected = stair("east", "bottom", "straight");
        for (x, z, facing, shape) in [
            (-1, -1, "north", "outer_left"),
            (1, -1, "north", "outer_right"),
            (-1, 1, "south", "outer_right"),
            (1, 1, "south", "outer_left"),
        ] {
            for (y, half) in [(-1, "bottom"), (1, "top")] {
                assert_eq!(
                    selected.stairs_in(IVec3::new(x, y, z)),
                    Some(stair(facing, half, shape)),
                    "{x} {y} {z}"
                );
            }
        }
    }

    #[test]
    fn a_stair_on_a_horizontal_edge_is_straight_and_steps_up_to_it() {
        let selected = stair("east", "bottom", "inner_left");
        for (x, z, facing) in [
            (0, -1, "north"),
            (0, 1, "south"),
            (-1, 0, "west"),
            (1, 0, "east"),
        ] {
            for (y, half) in [(-1, "bottom"), (1, "top")] {
                assert_eq!(
                    selected.stairs_in(IVec3::new(x, y, z)),
                    Some(stair(facing, half, "straight")),
                    "{x} {y} {z}"
                );
            }
        }
    }

    #[test]
    fn a_stair_on_a_vertical_edge_is_the_inner_corner_in_its_own_half() {
        for half in ["bottom", "top"] {
            let selected = stair("east", half, "straight");
            for (x, z, facing, shape) in [
                (-1, -1, "north", "inner_left"),
                (1, -1, "north", "inner_right"),
                (-1, 1, "south", "inner_right"),
                (1, 1, "south", "inner_left"),
            ] {
                assert_eq!(
                    selected.stairs_in(IVec3::new(x, 0, z)),
                    Some(stair(facing, half, shape)),
                    "{x} {z}"
                );
            }
        }
    }

    #[test]
    fn twenty_parts_of_a_cell_shape_a_stair_each_differently() {
        let selected = stair("east", "bottom", "straight");
        let mut shaped = std::collections::BTreeSet::new();
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    let part = IVec3::new(x, y, z);
                    let on_corner_or_edge = [x, y, z].iter().filter(|side| **side != 0).count() > 1;
                    let placed = selected.stairs_in(part);
                    assert_eq!(placed.is_some(), on_corner_or_edge, "{part}");
                    shaped.extend(placed);
                }
            }
        }
        assert_eq!(shaped.len(), 20);
        assert_eq!(state(&[("facing", "north")]).stairs_in(IVec3::ONE), None);
    }

    #[test]
    fn facing_turns_clockwise_seen_from_the_clicked_face() {
        for (about, from, to) in [
            (Face::Up, "north", "east"),
            (Face::Up, "east", "south"),
            (Face::Down, "north", "west"),
            (Face::East, "up", "north"),
            (Face::East, "north", "down"),
            (Face::West, "up", "south"),
            (Face::South, "up", "east"),
            (Face::North, "up", "west"),
        ] {
            assert_eq!(
                state(&[("facing", from)]).rotated(about),
                Some(state(&[("facing", to)])),
                "{from} about {about:?}"
            );
        }
    }

    #[test]
    fn four_turns_return_to_the_start() {
        for about in Face::ALL {
            let start = state(&[("facing", "north"), ("axis", "x"), ("lit", "true")]);
            let mut turned = start.clone();
            for _ in 0..4 {
                turned = turned.rotated(about).unwrap_or(turned);
            }
            assert_eq!(turned, start);
        }
    }

    #[test]
    fn facing_along_the_turn_axis_does_not_change() {
        assert_eq!(state(&[("facing", "up")]).rotated(Face::Up), None);
        assert_eq!(state(&[("facing", "west")]).rotated(Face::East), None);
        assert_eq!(state(&[]).rotated(Face::Up), None);
    }

    #[test]
    fn a_free_turn_is_exported_as_the_orientation_it_gives() {
        let about = StateRotation::quarter_turn;
        // A door facing east laid flat by a turn about north.
        let door = state(&[("facing", "east"), ("hinge", "left")]);
        assert_eq!(
            door.with_turn(about(Face::North)).exported(),
            state(&[("facing", "up"), ("hinge", "left")])
        );
        // Spun about the way it faces, it still faces that way.
        assert_eq!(door.with_turn(about(Face::East)).exported(), door);
        assert_eq!(door.exported(), door);
        // Without `facing`, the axis turns.
        assert_eq!(
            state(&[("axis", "y")])
                .with_turn(about(Face::East))
                .exported(),
            state(&[("axis", "z")])
        );
        // With neither, `facing` names where the top points.
        assert_eq!(
            state(&[]).with_turn(about(Face::East)).exported(),
            state(&[("facing", "north")])
        );
        assert_eq!(state(&[]).with_turn(about(Face::Up)).exported(), state(&[]));
    }

    #[test]
    fn a_free_turn_is_kept_as_a_property_and_mirrors_with_the_block() {
        let plain = state(&[("facing", "north")]);
        assert_eq!(plain.turn(), StateRotation::IDENTITY);
        let quarter = StateRotation::quarter_turn(Face::East);
        let turned = plain.with_turn(quarter);
        assert_eq!(turned.properties[TURN_PROPERTY], "north_down");
        assert_eq!(turned.turn(), quarter);
        // Four quarter turns are no turn, and no turn is not written.
        let full = quarter.then(quarter).then(quarter).then(quarter);
        assert_eq!(turned.with_turn(full), plain);
        // Mirrored north-south, a turn about east runs the other way.
        let mirrored = turned.flipped(Face::North).unwrap();
        assert_eq!(mirrored.turn(), StateRotation::quarter_turn(Face::West));
    }

    #[test]
    fn axis_swaps_the_two_axes_across_the_turn() {
        assert_eq!(
            state(&[("axis", "x")]).rotated(Face::Up),
            Some(state(&[("axis", "z")]))
        );
        assert_eq!(
            state(&[("axis", "y")]).rotated(Face::North),
            Some(state(&[("axis", "x")]))
        );
        assert_eq!(state(&[("axis", "y")]).rotated(Face::Down), None);
    }

    #[test]
    fn other_properties_are_kept() {
        assert_eq!(
            state(&[("facing", "north"), ("waterlogged", "true")]).rotated(Face::Up),
            Some(state(&[("facing", "east"), ("waterlogged", "true")]))
        );
    }

    #[test]
    fn rotation_steps_about_the_vertical_only() {
        assert_eq!(
            state(&[("rotation", "14")]).rotated(Face::Up),
            Some(state(&[("rotation", "2")]))
        );
        assert_eq!(
            state(&[("rotation", "2")]).rotated(Face::Down),
            Some(state(&[("rotation", "14")]))
        );
        assert_eq!(state(&[("rotation", "2")]).rotated(Face::East), None);
    }

    #[test]
    fn implicit_orientation_is_the_value_the_block_is_drawn_with() {
        // Drawn by `rotation`, and without it as with 0.
        let by_rotation = |candidate: &BlockState| {
            candidate
                .properties
                .get("rotation")
                .is_none_or(|v| v == "0")
        };
        assert_eq!(
            state(&[]).with_implicit_orientation(by_rotation),
            state(&[("rotation", "0")])
        );
        // Drawn by `facing`, and without it as facing up.
        let by_facing =
            |candidate: &BlockState| candidate.properties.get("facing").is_none_or(|v| v == "up");
        assert_eq!(
            state(&[("lit", "true")]).with_implicit_orientation(by_facing),
            state(&[("facing", "up"), ("lit", "true")])
        );
        // Any value but a sideways one is drawn facing north.
        let sideways = |candidate: &BlockState| {
            !matches!(
                candidate.properties.get("facing").map(String::as_str),
                Some("east" | "south" | "west")
            )
        };
        assert_eq!(
            state(&[]).with_implicit_orientation(sideways),
            state(&[("facing", "north")])
        );
        // Drawn the same whatever the properties: nothing is added.
        assert_eq!(state(&[]).with_implicit_orientation(|_| true), state(&[]));
        // A property the state has is left alone.
        assert_eq!(
            state(&[("rotation", "6")]).with_implicit_orientation(|_| false),
            state(&[("rotation", "6")])
        );
    }

    #[test]
    fn side_properties_move_to_the_side_they_turn_to() {
        let fence = state(&[
            ("north", "true"),
            ("east", "false"),
            ("south", "false"),
            ("west", "false"),
        ]);
        let turned = fence.rotated(Face::Up).unwrap();
        assert_eq!(
            turned,
            state(&[
                ("north", "false"),
                ("east", "true"),
                ("south", "false"),
                ("west", "false"),
            ])
        );
        // A fence has no `up`, so about a horizontal axis only the half turn
        // exists.
        assert_eq!(
            fence.rotated(Face::East),
            Some(state(&[
                ("north", "false"),
                ("east", "false"),
                ("south", "true"),
                ("west", "false"),
            ]))
        );
    }

    #[test]
    fn a_side_with_no_property_to_turn_to_blocks_the_turn() {
        // No `down`, so nothing about a horizontal axis is expressible.
        let wall = state(&[("up", "true"), ("north", "low"), ("south", "none")]);
        assert_eq!(wall.rotated(Face::East), None);
        assert_eq!(
            wall.rotated(Face::Up),
            Some(state(&[
                ("up", "true"),
                ("north", "none"),
                ("south", "low")
            ]))
        );
    }

    #[test]
    fn facing_on_the_flip_axis_reverses() {
        for (across, from, to) in [
            (Face::Up, "up", "down"),
            (Face::Down, "down", "up"),
            (Face::North, "north", "south"),
            (Face::South, "north", "south"),
            (Face::East, "west", "east"),
        ] {
            assert_eq!(
                state(&[("facing", from)]).flipped(across),
                Some(state(&[("facing", to)])),
                "{from} across {across:?}"
            );
        }
        assert_eq!(state(&[("facing", "north")]).flipped(Face::Up), None);
        assert_eq!(state(&[("axis", "x")]).flipped(Face::East), None);
        assert_eq!(state(&[]).flipped(Face::Up), None);
    }

    #[test]
    fn flipping_twice_returns_to_the_start() {
        let start = state(&[
            ("facing", "north"),
            ("half", "bottom"),
            ("shape", "outer_left"),
            ("rotation", "3"),
            ("north", "true"),
            ("east", "false"),
            ("south", "false"),
            ("west", "true"),
        ]);
        for across in Face::ALL {
            let once = start.flipped(across).unwrap();
            assert_eq!(once.flipped(across), Some(start.clone()), "{across:?}");
        }
    }

    #[test]
    fn vertical_flip_swaps_tops_and_bottoms() {
        assert_eq!(
            state(&[
                ("facing", "east"),
                ("half", "bottom"),
                ("shape", "inner_left")
            ])
            .flipped(Face::Up),
            Some(state(&[
                ("facing", "east"),
                ("half", "top"),
                ("shape", "inner_left")
            ]))
        );
        assert_eq!(
            state(&[("type", "top")]).flipped(Face::Down),
            Some(state(&[("type", "bottom")]))
        );
        assert_eq!(state(&[("type", "double")]).flipped(Face::Up), None);
        assert_eq!(
            state(&[("face", "ceiling"), ("facing", "north")]).flipped(Face::Up),
            Some(state(&[("face", "floor"), ("facing", "north")]))
        );
        // A horizontal flip leaves them.
        assert_eq!(state(&[("half", "top")]).flipped(Face::East), None);
    }

    #[test]
    fn horizontal_flip_swaps_left_and_right() {
        assert_eq!(
            state(&[("facing", "north"), ("shape", "outer_left")]).flipped(Face::North),
            Some(state(&[("facing", "south"), ("shape", "outer_right")]))
        );
        assert_eq!(
            state(&[("facing", "north"), ("shape", "inner_right")]).flipped(Face::West),
            Some(state(&[("facing", "north"), ("shape", "inner_left")]))
        );
        assert_eq!(
            state(&[("facing", "north"), ("hinge", "left")]).flipped(Face::East),
            Some(state(&[("facing", "north"), ("hinge", "right")]))
        );
        assert_eq!(
            state(&[("type", "left")]).flipped(Face::South),
            Some(state(&[("type", "right")]))
        );
        assert_eq!(state(&[("hinge", "left")]).flipped(Face::Up), None);
    }

    #[test]
    fn rail_shapes_mirror_on_their_axis() {
        assert_eq!(
            state(&[("shape", "north_east")]).flipped(Face::East),
            Some(state(&[("shape", "north_west")]))
        );
        assert_eq!(
            state(&[("shape", "north_east")]).flipped(Face::North),
            Some(state(&[("shape", "south_east")]))
        );
        assert_eq!(
            state(&[("shape", "ascending_south")]).flipped(Face::South),
            Some(state(&[("shape", "ascending_north")]))
        );
        assert_eq!(
            state(&[("shape", "north_south")]).flipped(Face::North),
            None
        );
        assert_eq!(
            state(&[("shape", "ascending_east")]).flipped(Face::North),
            None
        );
    }

    #[test]
    fn rotation_reflects_about_the_flip_axis() {
        // 0 faces south, 4 west, 8 north, 12 east.
        for (across, from, to) in [
            (Face::East, "4", "12"),
            (Face::West, "2", "14"),
            (Face::North, "0", "8"),
            (Face::South, "2", "6"),
        ] {
            assert_eq!(
                state(&[("rotation", from)]).flipped(across),
                Some(state(&[("rotation", to)])),
                "{from} across {across:?}"
            );
        }
        assert_eq!(state(&[("rotation", "0")]).flipped(Face::East), None);
        assert_eq!(state(&[("rotation", "4")]).flipped(Face::North), None);
        assert_eq!(state(&[("rotation", "5")]).flipped(Face::Up), None);
    }

    #[test]
    fn side_properties_swap_across_the_flip() {
        let fence = state(&[
            ("north", "true"),
            ("east", "true"),
            ("south", "false"),
            ("west", "false"),
        ]);
        assert_eq!(
            fence.flipped(Face::East),
            Some(state(&[
                ("north", "true"),
                ("east", "false"),
                ("south", "false"),
                ("west", "true"),
            ]))
        );
        // A wall has no `down` for its `up` to move to.
        let wall = state(&[("up", "true"), ("north", "low"), ("south", "none")]);
        assert_eq!(wall.flipped(Face::Up), None);
        assert_eq!(
            wall.flipped(Face::South),
            Some(state(&[
                ("up", "true"),
                ("north", "none"),
                ("south", "low")
            ]))
        );
    }
}
