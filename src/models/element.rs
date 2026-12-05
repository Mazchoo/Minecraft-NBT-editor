#![allow(dead_code)] // consumed by the viewport once textured block drawing lands

use std::collections::BTreeMap;

use glam::{IVec3, Vec3};

use super::block::Face;
use crate::constants::{
    AGE_PROPERTY, FOLIAGE_TINT, GRASS_TINT, LILY_PAD_TINT, NO_TINT, POWER_PROPERTY, STEM_TINTS,
    WATER_TINT,
};
use crate::custom_block_keys::CustomBlockKey;
use crate::variants_constants::TURN_PROPERTY;

/// A single-axis rotation in model space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

/// One box in model space (0-16 per axis, permitted range -16..32) with up to six faces.
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    from: Vec3,
    to: Vec3,
    rotation: Option<ElementRotation>,
    faces: [Option<ElementFace>; 6],
    shade: bool,
}

/// Per-element rotation about one axis, applied before the block origin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ElementRotation {
    origin: Vec3,
    axis: Axis,
    angle: f32,
    rescale: bool,
}

/// One face of an element. Absent faces are not drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct ElementFace {
    texture: String,
    uv: [f32; 4],
    uv_rotation: u16,
    cullface: Option<Face>,
    tint_index: Option<u8>,
}

/// Orientation of a part, in 90 degree steps about the block centre: one of
/// the 24 ways to turn a cube. Two rotations are equal when they turn the
/// block the same way, however they were built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateRotation {
    /// Where the model's +X, +Y and +Z directions point after the rotation.
    axes: [IVec3; 3],
}

impl Default for StateRotation {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Element {
    pub(crate) fn new(
        from: Vec3,
        to: Vec3,
        rotation: Option<ElementRotation>,
        faces: [Option<ElementFace>; 6],
        shade: bool,
    ) -> Self {
        Self {
            from,
            to,
            rotation,
            faces,
            shade,
        }
    }

    pub fn from(&self) -> Vec3 {
        self.from
    }

    pub fn to(&self) -> Vec3 {
        self.to
    }

    pub fn rotation(&self) -> Option<ElementRotation> {
        self.rotation
    }

    pub fn faces(&self) -> &[Option<ElementFace>; 6] {
        &self.faces
    }

    pub fn shade(&self) -> bool {
        self.shade
    }

    /// True when this face's two spanning axes have extent, so it is not a collapsed plane.
    pub fn face_has_area(&self, face: Face) -> bool {
        const EPS: f32 = 1e-6;
        let dx = (self.to.x - self.from.x).abs() > EPS;
        let dy = (self.to.y - self.from.y).abs() > EPS;
        let dz = (self.to.z - self.from.z).abs() > EPS;
        match face {
            Face::Down | Face::Up => dx && dz,
            Face::North | Face::South => dx && dy,
            Face::West | Face::East => dy && dz,
        }
    }
}

impl ElementRotation {
    pub(crate) fn new(origin: Vec3, axis: Axis, angle: f32, rescale: bool) -> Self {
        Self {
            origin,
            axis,
            angle,
            rescale,
        }
    }

    #[allow(dead_code)] // inspected by the properties panel and orientation debug
    pub fn origin(&self) -> Vec3 {
        self.origin
    }

    #[allow(dead_code)]
    pub fn axis(&self) -> Axis {
        self.axis
    }

    #[allow(dead_code)]
    pub fn angle(&self) -> f32 {
        self.angle
    }

    #[allow(dead_code)]
    pub fn rescale(&self) -> bool {
        self.rescale
    }

    /// Rotates `point` about [`Self::origin`], then optionally rescales by `1 / cos(angle)`.
    pub fn apply(self, point: Vec3) -> Vec3 {
        let rel = point - self.origin;
        let rad = self.angle.to_radians();
        let (sin, cos) = rad.sin_cos();
        let mut q = match self.axis {
            Axis::X => Vec3::new(rel.x, rel.y * cos - rel.z * sin, rel.y * sin + rel.z * cos),
            Axis::Y => Vec3::new(rel.x * cos + rel.z * sin, rel.y, -rel.x * sin + rel.z * cos),
            Axis::Z => Vec3::new(rel.x * cos - rel.y * sin, rel.x * sin + rel.y * cos, rel.z),
        };
        if self.rescale {
            let scale = 1.0 / cos.abs().max(1e-6);
            match self.axis {
                Axis::X => {
                    q.y *= scale;
                    q.z *= scale;
                }
                Axis::Y => {
                    q.x *= scale;
                    q.z *= scale;
                }
                Axis::Z => {
                    q.x *= scale;
                    q.y *= scale;
                }
            }
        }
        q + self.origin
    }
}

impl ElementFace {
    pub(crate) fn new(
        texture: String,
        uv: [f32; 4],
        uv_rotation: u16,
        cullface: Option<Face>,
        tint_index: Option<u8>,
    ) -> Self {
        Self {
            texture,
            uv,
            uv_rotation,
            cullface,
            tint_index,
        }
    }

    pub fn texture(&self) -> &str {
        &self.texture
    }

    pub fn uv(&self) -> [f32; 4] {
        self.uv
    }

    pub fn uv_rotation(&self) -> u16 {
        self.uv_rotation
    }

    pub fn cullface(&self) -> Option<Face> {
        self.cullface
    }

    pub fn tint_index(&self) -> Option<u8> {
        self.tint_index
    }
}

impl StateRotation {
    pub const IDENTITY: Self = Self {
        axes: [IVec3::X, IVec3::Y, IVec3::Z],
    };

    /// A blockstate's model rotation in degrees: X first, then Y.
    pub fn new(x: u16, y: u16) -> Self {
        Self::of(|v| rotate_y_steps(rotate_x_steps(v, x), y))
    }

    /// The rotation that moves each direction as `turn` does.
    fn of(turn: impl Fn(Vec3) -> Vec3) -> Self {
        Self {
            axes: Self::IDENTITY
                .axes
                .map(|axis| turn(axis.as_vec3()).round().as_ivec3()),
        }
    }

    /// A quarter turn about the axis through `about`, clockwise as seen
    /// looking at that face from outside the block ([`Face::turned_about`]).
    pub fn quarter_turn(about: Face) -> Self {
        let n = about.offset().as_vec3();
        Self::of(|v| v.cross(n) + n * n.dot(v))
    }

    /// This rotation followed by `next`.
    pub fn then(self, next: Self) -> Self {
        Self::of(|v| next.turn(self.turn(v)))
    }

    /// The smallest rotation that turns the direction `from` to `to`: none,
    /// a quarter turn, or a half turn about the vertical (about east when
    /// `from` is itself vertical).
    pub fn between(from: Face, to: Face) -> Self {
        if from == to {
            return Self::IDENTITY;
        }
        if let Some(quarter) = Face::ALL
            .into_iter()
            .map(Self::quarter_turn)
            .find(|quarter| from.rotate(*quarter) == to)
        {
            return quarter;
        }
        let quarter = Self::quarter_turn(match from {
            Face::Up | Face::Down => Face::East,
            _ => Face::Up,
        });
        quarter.then(quarter)
    }

    /// This rotation as it looks mirrored across the plane through the block
    /// centre parallel to `across`.
    pub fn mirrored_across(self, across: Face) -> Self {
        let n = across.offset().as_vec3();
        let mirror = |v: Vec3| v - 2.0 * n * n.dot(v);
        Self::of(|v| mirror(self.turn(mirror(v))))
    }

    /// The rotation written as [`Self::turn_value`]. `None` when `value` is
    /// not one.
    pub fn from_turn_value(value: &str) -> Option<Self> {
        let (up, north) = value.split_once('_')?;
        let up = Face::from_name(up)?.offset();
        let north = Face::from_name(north)?.offset();
        if up.dot(north) != 0 {
            return None;
        }
        Some(Self {
            axes: [up.cross(-north), up, -north],
        })
    }

    /// The faces the model's top and north side point to after the rotation,
    /// as `{top}_{north}`: `up_north` for no rotation.
    pub fn turn_value(self) -> String {
        let face = |direction: IVec3| {
            Face::ALL
                .into_iter()
                .find(|face| face.offset() == direction)
                .map_or("", Face::name)
        };
        format!("{}_{}", face(self.axes[1]), face(-self.axes[2]))
    }

    pub fn is_identity(self) -> bool {
        self == Self::IDENTITY
    }

    /// Derives orientation from common palette properties (`axis`, `facing`).
    pub fn from_properties(properties: &BTreeMap<String, String>) -> Self {
        if let Some(axis) = properties.get("axis") {
            return match axis.as_str() {
                "x" => Self::new(90, 90),
                "z" => Self::new(90, 0),
                _ => Self::IDENTITY,
            };
        }
        // `facing` turns the block so its top points that way and its bottom
        // rests against the neighbour on the opposite side.
        if let Some(facing) = properties.get(crate::variants_constants::FACING_PROPERTY) {
            return match facing.as_str() {
                "down" => Self::new(180, 0),
                "north" => Self::new(90, 0),
                "east" => Self::new(90, 90),
                "south" => Self::new(90, 180),
                "west" => Self::new(90, 270),
                _ => Self::IDENTITY,
            };
        }
        Self::IDENTITY
    }

    /// The free turn the Rotate tool wrote to `properties`
    /// ([`TURN_PROPERTY`]), or none.
    pub fn from_turn_property(properties: &BTreeMap<String, String>) -> Self {
        properties
            .get(TURN_PROPERTY)
            .and_then(|value| Self::from_turn_value(value))
            .unwrap_or(Self::IDENTITY)
    }

    /// Turns the direction `v`.
    fn turn(self, v: Vec3) -> Vec3 {
        self.axes[0].as_vec3() * v.x + self.axes[1].as_vec3() * v.y + self.axes[2].as_vec3() * v.z
    }

    /// The cell offset `v` after the rotation.
    pub fn turn_offset(self, v: IVec3) -> IVec3 {
        self.axes[0] * v.x + self.axes[1] * v.y + self.axes[2] * v.z
    }

    /// Rotates `point` about the block centre `(8, 8, 8)`.
    pub fn apply(self, point: Vec3) -> Vec3 {
        self.turn(point - Vec3::splat(8.0)) + Vec3::splat(8.0)
    }
}

fn rotate_x_steps(p: Vec3, degrees: u16) -> Vec3 {
    // Matching Minecraft's model `x` rotation: 90 turns north to down and up
    // to north, as [`Face::rotate`] does.
    match degrees % 360 {
        90 => Vec3::new(p.x, p.z, -p.y),
        180 => Vec3::new(p.x, -p.y, -p.z),
        270 => Vec3::new(p.x, -p.z, p.y),
        _ => p,
    }
}

fn rotate_y_steps(p: Vec3, degrees: u16) -> Vec3 {
    // Clockwise from above, matching Minecraft's model `y` rotation.
    match degrees % 360 {
        90 => Vec3::new(-p.z, p.y, p.x),
        180 => Vec3::new(-p.x, p.y, -p.z),
        270 => Vec3::new(p.z, p.y, -p.x),
        _ => p,
    }
}

/// Default UV rectangle: the element's bounds projected onto `face`, on the 0-16 scale.
pub(crate) fn default_uv(face: Face, from: Vec3, to: Vec3) -> [f32; 4] {
    match face {
        Face::Down => [from.x, 16.0 - to.z, to.x, 16.0 - from.z],
        Face::Up => [from.x, from.z, to.x, to.z],
        Face::North => [16.0 - to.x, 16.0 - to.y, 16.0 - from.x, 16.0 - from.y],
        Face::South => [from.x, 16.0 - to.y, to.x, 16.0 - from.y],
        Face::West => [from.z, 16.0 - to.y, to.z, 16.0 - from.y],
        Face::East => [16.0 - to.z, 16.0 - to.y, 16.0 - from.z, 16.0 - from.y],
    }
}

pub(crate) fn tint_color(
    name: &str,
    tint_index: Option<u8>,
    properties: &BTreeMap<String, String>,
) -> [u8; 4] {
    if tint_index.is_none() {
        return NO_TINT;
    }
    let Some(key) = CustomBlockKey::from_name(name) else {
        return NO_TINT;
    };
    let oldest_stem = STEM_TINTS.len() - 1;
    match key {
        CustomBlockKey::RedstoneWire => {
            let power = properties
                .get(POWER_PROPERTY)
                .and_then(|s| s.parse::<u8>().ok())
                .unwrap_or(0)
                .min(15);
            redstone_color(power)
        }
        CustomBlockKey::AttachedMelonStem | CustomBlockKey::AttachedPumpkinStem => {
            STEM_TINTS[oldest_stem]
        }
        CustomBlockKey::MelonStem | CustomBlockKey::PumpkinStem => {
            let age = properties
                .get(AGE_PROPERTY)
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0)
                .min(oldest_stem);
            STEM_TINTS[age]
        }
        CustomBlockKey::GrassBlock | CustomBlockKey::ShortGrass | CustomBlockKey::TallGrass => {
            GRASS_TINT
        }
        CustomBlockKey::Fern
        | CustomBlockKey::LargeFern
        | CustomBlockKey::PottedFern
        | CustomBlockKey::Vine
        | CustomBlockKey::OakLeaves
        | CustomBlockKey::SpruceLeaves
        | CustomBlockKey::BirchLeaves
        | CustomBlockKey::JungleLeaves
        | CustomBlockKey::AcaciaLeaves
        | CustomBlockKey::DarkOakLeaves
        | CustomBlockKey::MangroveLeaves
        | CustomBlockKey::CherryLeaves => FOLIAGE_TINT,
        CustomBlockKey::LilyPad => LILY_PAD_TINT,
        CustomBlockKey::WaterCauldron | CustomBlockKey::Water | CustomBlockKey::BubbleColumn => {
            WATER_TINT
        }
        _ => NO_TINT,
    }
}

fn redstone_color(power: u8) -> [u8; 4] {
    let t = power as f32 / 15.0;
    let r = 77.0 + t * (255.0 - 77.0);
    let g = t * 43.0;
    let b = t * 13.0;
    [r as u8, g as u8, b as u8, 255]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_uv_of_full_cube_is_the_whole_texture() {
        let from = Vec3::ZERO;
        let to = Vec3::splat(16.0);
        assert_eq!(default_uv(Face::Up, from, to), [0.0, 0.0, 16.0, 16.0]);
        assert_eq!(default_uv(Face::Down, from, to), [0.0, 0.0, 16.0, 16.0]);
        assert_eq!(default_uv(Face::North, from, to), [0.0, 0.0, 16.0, 16.0]);
        assert_eq!(default_uv(Face::South, from, to), [0.0, 0.0, 16.0, 16.0]);
        assert_eq!(default_uv(Face::West, from, to), [0.0, 0.0, 16.0, 16.0]);
        assert_eq!(default_uv(Face::East, from, to), [0.0, 0.0, 16.0, 16.0]);
    }

    #[test]
    fn axis_x_is_90_90() {
        let mut props = BTreeMap::new();
        props.insert("axis".into(), "x".into());
        assert_eq!(
            StateRotation::from_properties(&props),
            StateRotation::new(90, 90)
        );
    }

    #[test]
    fn x_rotation_matches_face_rotation() {
        for x in [90, 180, 270] {
            let rotation = StateRotation::new(x, 0);
            for face in Face::ALL {
                assert_eq!(
                    face.after_geometry_rotation(rotation),
                    face.rotate(rotation)
                );
            }
        }
        // `x: 90` hangs a north-pointing arm downwards (chorus plant `down`).
        let rotation = StateRotation::new(90, 0);
        assert_eq!(Face::North.after_geometry_rotation(rotation), Face::Down);
        assert_eq!(Face::Up.after_geometry_rotation(rotation), Face::North);
    }

    #[test]
    fn facing_points_the_top_that_way_and_the_bottom_the_other() {
        for face in Face::ALL {
            let mut props = BTreeMap::new();
            props.insert("facing".into(), face.name().into());
            let rotation = StateRotation::from_properties(&props);
            assert_eq!(Face::Up.after_geometry_rotation(rotation), face);
            assert_eq!(
                Face::Down.after_geometry_rotation(rotation),
                face.opposite()
            );
        }
    }
}
