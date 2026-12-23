//! Blockstate definitions: which models each state of a block draws.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::models::has_fence_structure::has_fence_structure;
use crate::models::has_stairs_structure::has_stairs_structure;
use crate::models::has_wall_structure::has_wall_structure;
use crate::resource_id::resource_id;
use crate::variants_constants::{
    DOWN_PROPERTY, FACING_PROPERTY, FENCE_RUNS, PROPERTY_VALUE_SETS, SHAPE_PROPERTY,
    SIDE_PROPERTIES, STAIR_SHAPES, STAIR_STRAIGHT, TRUE_VALUE, UP_PROPERTY, WALL_JOINED_HEIGHT,
    WALL_NONE,
};

/// One `assets/{namespace}/blockstates/{block}.json`, reduced to what the
/// editor uses. Model ids have their namespace written out; weighted model lists keep their first
/// entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockDefinition {
    /// Each state draws exactly one model.
    Variants(Vec<Variant>),
    /// Each state draws every case whose condition holds.
    Multipart(Vec<Case>),
}

/// A model placed by a blockstate, with its rotation in degrees.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppliedModel {
    pub model: String,
    #[serde(default)]
    pub x: u16,
    #[serde(default)]
    pub y: u16,
    #[serde(default)]
    pub uvlock: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Variant {
    /// The property values this variant is for. Empty for a block with a
    /// single state.
    pub properties: BTreeMap<String, String>,
    pub apply: AppliedModel,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Case {
    /// `None` applies to every state.
    pub when: Option<Condition>,
    pub apply: AppliedModel,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    /// Every listed property has one of its listed values.
    Properties(BTreeMap<String, Vec<String>>),
    Or(Vec<Condition>),
    And(Vec<Condition>),
}

impl AppliedModel {
    /// `model` with no rotation.
    pub fn unrotated(model: String) -> Self {
        Self {
            model,
            x: 0,
            y: 0,
            uvlock: false,
        }
    }

    fn is_unrotated(&self) -> bool {
        self.x.is_multiple_of(360) && self.y.is_multiple_of(360)
    }
}

impl Variant {
    /// Whether the state with `properties` has every value this variant is
    /// for.
    fn names(&self, properties: &BTreeMap<String, String>) -> bool {
        self.properties
            .iter()
            .all(|(name, value)| properties.get(name) == Some(value))
    }
}

impl Condition {
    fn holds(&self, properties: &BTreeMap<String, String>) -> bool {
        match self {
            Self::Properties(wanted) => wanted.iter().all(|(name, values)| {
                properties
                    .get(name)
                    .is_some_and(|value| values.contains(value))
            }),
            Self::Or(any) => any.iter().any(|condition| condition.holds(properties)),
            Self::And(all) => all.iter().all(|condition| condition.holds(properties)),
        }
    }

    fn collect_values(&self, into: &mut BTreeMap<String, BTreeSet<String>>) {
        match self {
            Self::Properties(wanted) => {
                for (name, values) in wanted {
                    into.entry(name.clone())
                        .or_default()
                        .extend(values.iter().cloned());
                }
            }
            Self::Or(list) | Self::And(list) => {
                for condition in list {
                    condition.collect_values(into);
                }
            }
        }
    }
}

impl BlockDefinition {
    /// Parses a blockstate JSON from a jar.
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        let raw: RawFile = serde_json::from_slice(bytes).map_err(|err| err.to_string())?;
        if let Some(variants) = raw.variants {
            let variants = variants
                .0
                .into_iter()
                .filter_map(|(key, apply)| {
                    Some(Variant {
                        properties: parse_variant_key(&key),
                        apply: apply.first()?,
                    })
                })
                .collect();
            return Ok(Self::Variants(variants));
        }
        let Some(multipart) = raw.multipart else {
            return Err("neither `variants` nor `multipart`".to_owned());
        };
        let mut cases = Vec::new();
        for case in multipart {
            let when = match &case.when {
                Some(value) => Some(parse_condition(value).ok_or("malformed `when`")?),
                None => None,
            };
            if let Some(apply) = case.apply.first() {
                cases.push(Case { when, apply });
            }
        }
        Ok(Self::Multipart(cases))
    }

    /// The models the state with `properties` draws.
    ///
    /// A `Variants` state that names no variant exactly (for example one
    /// with no properties at all) takes the first variant it does not
    /// contradict, preferring an unrotated one.
    pub fn select(&self, properties: &BTreeMap<String, String>) -> Vec<&AppliedModel> {
        match self {
            Self::Variants(variants) => self
                .variant_index(properties)
                .map(|index| &variants[index].apply)
                .into_iter()
                .collect(),
            Self::Multipart(cases) => cases
                .iter()
                .filter(|case| case.when.as_ref().is_none_or(|when| when.holds(properties)))
                .map(|case| &case.apply)
                .collect(),
        }
    }

    /// The `facing` to draw the state with `properties` in when the block
    /// has no variant for the `facing` it gives: the first one, in the
    /// order of the variants, that the block does have a variant for with
    /// the state's other properties. A door given `facing=up` by a mod that
    /// lays doors flat is drawn from its `facing=east` variant, turned.
    /// `None` when the state has a variant as it is, has no `facing`, or no
    /// other `facing` gives it one.
    pub fn stand_in_facing(&self, properties: &BTreeMap<String, String>) -> Option<&str> {
        let Self::Variants(variants) = self else {
            return None;
        };
        if !properties.contains_key(FACING_PROPERTY)
            || variants.iter().any(|variant| variant.names(properties))
        {
            return None;
        }
        let mut standing_in = properties.clone();
        variants
            .iter()
            .filter_map(|variant| variant.properties.get(FACING_PROPERTY))
            .find(|facing| {
                standing_in.insert(FACING_PROPERTY.to_owned(), (*facing).clone());
                variants.iter().any(|variant| variant.names(&standing_in))
            })
            .map(String::as_str)
    }

    /// Whether any variant or condition reads `property`.
    pub fn mentions(&self, property: &str) -> bool {
        match self {
            Self::Variants(variants) => variants
                .iter()
                .any(|variant| variant.properties.contains_key(property)),
            Self::Multipart(_) => self.multipart_values().contains_key(property),
        }
    }

    /// Every state the block can be placed in, as property maps, at most
    /// `limit` of them.
    ///
    /// A stair lists the shapes of each facing and half in the order of
    /// [`STAIR_SHAPES`], so outer corners come before inner ones.
    ///
    /// A multipart block lists every combination of the property values its
    /// conditions test. [`DOWN_PROPERTY`] varies slowest, `true` first, so the
    /// states attached to the block below come first. A fence lists its lone
    /// post first and then the straight runs of [`FENCE_RUNS`], and so does
    /// a wall, with tall arms and its post raised.
    pub fn variants(&self, limit: usize) -> Vec<BTreeMap<String, String>> {
        match self {
            Self::Variants(variants) => {
                let mut listed: Vec<BTreeMap<String, String>> = variants
                    .iter()
                    .map(|variant| variant.properties.clone())
                    .collect();
                order_stair_shapes(&mut listed);
                listed.truncate(limit);
                listed
            }
            Self::Multipart(_) => {
                let mut axes: Vec<(String, Vec<String>)> = self
                    .multipart_values()
                    .into_iter()
                    .map(|(name, seen)| (name, complete_values(seen)))
                    .collect();
                if let Some(index) = axes.iter().position(|(name, _)| name == DOWN_PROPERTY) {
                    let (name, mut values) = axes.remove(index);
                    if let Some(on) = values.iter().position(|value| value == TRUE_VALUE) {
                        let on = values.remove(on);
                        values.insert(0, on);
                    }
                    axes.insert(0, (name, values));
                }
                let mut combinations = vec![BTreeMap::new()];
                for (name, values) in &axes {
                    combinations = combinations
                        .iter()
                        .flat_map(|base| {
                            values.iter().map(move |value| {
                                let mut next = base.clone();
                                next.insert(name.clone(), value.clone());
                                next
                            })
                        })
                        .take(limit)
                        .collect();
                }
                order_fence_joins(&mut combinations);
                order_wall_joins(&mut combinations);
                combinations
            }
        }
    }

    /// Index into `variants` (from [`Self::variants`]) of the state a newly
    /// picked block starts in: an unrotated variant, straightened if it is a
    /// stair, or the first multipart combination that draws anything.
    pub fn default_variant(&self, variants: &[BTreeMap<String, String>]) -> usize {
        match self {
            Self::Variants(defined) => self
                .variant_index(&BTreeMap::new())
                .and_then(|index| {
                    let mut start = defined[index].properties.clone();
                    if has_stairs_structure(&start) {
                        start.insert(SHAPE_PROPERTY.to_owned(), STAIR_STRAIGHT.to_owned());
                    }
                    variants.iter().position(|listed| *listed == start)
                })
                .unwrap_or(0),
            Self::Multipart(_) => variants
                .iter()
                .position(|properties| !self.select(properties).is_empty())
                .unwrap_or(0),
        }
    }

    fn variant_index(&self, properties: &BTreeMap<String, String>) -> Option<usize> {
        let Self::Variants(variants) = self else {
            return None;
        };
        let exact = variants
            .iter()
            .position(|variant| variant.names(properties));
        if exact.is_some() {
            return exact;
        }
        let compatible = |variant: &Variant| {
            variant
                .properties
                .iter()
                .all(|(name, value)| properties.get(name).is_none_or(|given| given == value))
        };
        variants
            .iter()
            .position(|variant| compatible(variant) && variant.apply.is_unrotated())
            .or_else(|| variants.iter().position(compatible))
            .or(if variants.is_empty() { None } else { Some(0) })
    }

    fn multipart_values(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut values = BTreeMap::new();
        if let Self::Multipart(cases) = self {
            for case in cases {
                if let Some(when) = &case.when {
                    when.collect_values(&mut values);
                }
            }
        }
        values
    }
}

/// Sorts the states of a stair so that those differing only in shape keep
/// their place as a group and follow the order of [`STAIR_SHAPES`]. States of
/// any other block are left as they are.
fn order_stair_shapes(variants: &mut Vec<BTreeMap<String, String>>) {
    if !variants.iter().all(has_stairs_structure) {
        return;
    }
    let mut groups: Vec<BTreeMap<String, String>> = Vec::new();
    let mut keyed: Vec<((usize, usize), BTreeMap<String, String>)> = variants
        .drain(..)
        .map(|variant| {
            let mut rest = variant.clone();
            rest.remove(SHAPE_PROPERTY);
            let group = groups
                .iter()
                .position(|seen| *seen == rest)
                .unwrap_or_else(|| {
                    groups.push(rest);
                    groups.len() - 1
                });
            let shape = STAIR_SHAPES
                .iter()
                .position(|shape| variant.get(SHAPE_PROPERTY).is_some_and(|own| own == shape))
                .unwrap_or(STAIR_SHAPES.len());
            ((group, shape), variant)
        })
        .collect();
    keyed.sort_by_key(|(key, _)| *key);
    variants.extend(keyed.into_iter().map(|(_, variant)| variant));
}

/// Sorts the states of a fence so that the lone post comes first, then the
/// straight runs of [`FENCE_RUNS`] in that order, then every other state in
/// the order it already had. States of any other block are left as they are.
fn order_fence_joins(variants: &mut [BTreeMap<String, String>]) {
    if !variants.iter().all(has_fence_structure) {
        return;
    }
    variants.sort_by_key(|variant| join_rank(variant, TRUE_VALUE).unwrap_or(LAST_JOIN_RANK));
}

/// Sorts the states of a wall as [`order_fence_joins`] does those of a
/// fence: the lone post, then the straight runs with their post raised and
/// arms of [`WALL_JOINED_HEIGHT`], then every other state in the order it
/// already had. States of any other block are left as they are.
fn order_wall_joins(variants: &mut [BTreeMap<String, String>]) {
    if !variants.iter().all(has_wall_structure) {
        return;
    }
    variants.sort_by_key(|variant| {
        let raised = variant.get(UP_PROPERTY).is_some_and(|up| up == TRUE_VALUE);
        let plain = SIDE_PROPERTIES.iter().all(|side| {
            variant
                .get(*side)
                .is_some_and(|height| height == WALL_NONE || height == WALL_JOINED_HEIGHT)
        });
        join_rank(variant, WALL_JOINED_HEIGHT)
            .filter(|_| raised && plain)
            .unwrap_or(LAST_JOIN_RANK)
    });
}

/// Place in a fence's or wall's variants of every state that is neither the
/// lone post nor one of [`FENCE_RUNS`].
const LAST_JOIN_RANK: usize = FENCE_RUNS.len() + 1;

/// Place in a fence's or wall's variants of the state joined on exactly the
/// sides whose property is `on`: 0 for the lone post, then the runs of
/// [`FENCE_RUNS`]. `None` for any other set of sides.
fn join_rank(variant: &BTreeMap<String, String>, on: &str) -> Option<usize> {
    let joined: Vec<&str> = SIDE_PROPERTIES
        .into_iter()
        .filter(|side| variant.get(*side).is_some_and(|value| value == on))
        .collect();
    if joined.is_empty() {
        return Some(0);
    }
    FENCE_RUNS
        .iter()
        .position(|run| joined.len() == run.len() && run.iter().all(|side| joined.contains(side)))
        .map(|run| run + 1)
}

/// The values a multipart property can take, given the ones its conditions
/// test. Conditions often leave the "off" value out (a fence only tests
/// `north=true`), so a known value set is filled in whole.
fn complete_values(seen: BTreeSet<String>) -> Vec<String> {
    PROPERTY_VALUE_SETS
        .iter()
        .find(|set| seen.iter().all(|value| set.contains(&value.as_str())))
        .map(|set| set.iter().map(|&value| value.to_owned()).collect())
        .unwrap_or_else(|| seen.into_iter().collect())
}

/// `facing=north,half=top` -> `{facing: north, half: top}`.
fn parse_variant_key(key: &str) -> BTreeMap<String, String> {
    key.split(',')
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
        .collect()
}

fn parse_condition(value: &serde_json::Value) -> Option<Condition> {
    let object = value.as_object()?;
    let list = |key: &str| -> Option<Option<Vec<Condition>>> {
        object
            .get(key)
            .map(|items| items.as_array()?.iter().map(parse_condition).collect())
    };
    if let Some(any) = list("OR") {
        return any.map(Condition::Or);
    }
    if let Some(all) = list("AND") {
        return all.map(Condition::And);
    }
    Some(Condition::Properties(
        object
            .iter()
            .map(|(name, value)| {
                let text = match value {
                    serde_json::Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                (
                    name.clone(),
                    text.split('|').map(|value| value.to_owned()).collect(),
                )
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
struct RawFile {
    #[serde(default)]
    variants: Option<RawVariants>,
    #[serde(default)]
    multipart: Option<Vec<RawCase>>,
}

/// The `variants` object of a blockstate file, its entries in the order
/// the file lists them. The order is the file's own statement of which
/// state comes first, so it is not given up for a sorted map.
struct RawVariants(Vec<(String, RawApply)>);

impl<'de> Deserialize<'de> for RawVariants {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct InFileOrder;

        impl<'de> serde::de::Visitor<'de> for InFileOrder {
            type Value = RawVariants;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("an object of blockstate variants")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::with_capacity(map.size_hint().unwrap_or(0));
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(RawVariants(entries))
            }
        }

        deserializer.deserialize_map(InFileOrder)
    }
}

#[derive(Deserialize)]
struct RawCase {
    #[serde(default)]
    when: Option<serde_json::Value>,
    apply: RawApply,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawApply {
    One(RawModel),
    Many(Vec<RawModel>),
}

#[derive(Deserialize)]
struct RawModel {
    model: String,
    #[serde(default)]
    x: u16,
    #[serde(default)]
    y: u16,
    #[serde(default)]
    uvlock: bool,
}

impl RawApply {
    fn first(self) -> Option<AppliedModel> {
        let raw = match self {
            Self::One(raw) => raw,
            Self::Many(list) => list.into_iter().next()?,
        };
        Some(AppliedModel {
            model: resource_id(&raw.model),
            x: raw.x,
            y: raw.y,
            uvlock: raw.uvlock,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|&(name, value)| (name.to_owned(), value.to_owned()))
            .collect()
    }

    fn models(definition: &BlockDefinition, pairs: &[(&str, &str)]) -> Vec<String> {
        definition
            .select(&props(pairs))
            .into_iter()
            .map(|applied| applied.model.clone())
            .collect()
    }

    fn log() -> BlockDefinition {
        BlockDefinition::from_json(
            br#"{"variants": {
                "axis=x": {"model": "minecraft:block/oak_log_horizontal", "x": 90, "y": 90},
                "axis=y": {"model": "minecraft:block/oak_log"},
                "axis=z": {"model": "minecraft:block/oak_log_horizontal", "x": 90}
            }}"#,
        )
        .unwrap()
    }

    #[test]
    fn variants_keep_the_order_of_the_file_and_start_at_its_first() {
        // As Macaw's Furniture writes a coffee table: the state with a leg
        // first, though `center` sorts before it.
        let table = BlockDefinition::from_json(
            br#"{"variants": {
                "connection=with_leg": {"model": "table", "uvlock": true},
                "connection=center": {"model": "table_middle", "uvlock": true}
            }}"#,
        )
        .unwrap();
        let variants = table.variants(usize::MAX);
        assert_eq!(
            variants,
            [
                props(&[("connection", "with_leg")]),
                props(&[("connection", "center")])
            ]
        );
        assert_eq!(table.default_variant(&variants), 0);
        assert_eq!(models(&table, &[]), ["minecraft:table"]);

        // A drawer: the first state the file lists is turned, so the block
        // starts in the first that is not.
        let drawer = BlockDefinition::from_json(
            br#"{"variants": {
                "facing=north,connection=single": {"model": "single", "y": 180},
                "facing=north,connection=left": {"model": "left", "y": 180},
                "facing=south,connection=single": {"model": "single"},
                "facing=south,connection=left": {"model": "left"}
            }}"#,
        )
        .unwrap();
        let variants = drawer.variants(usize::MAX);
        assert_eq!(
            variants[drawer.default_variant(&variants)],
            props(&[("facing", "south"), ("connection", "single")])
        );
    }

    #[test]
    fn stair_variants_list_outer_corners_before_inner_and_start_straight() {
        // As in vanilla: keys in alphabetical order, the first unrotated
        // variant an inner corner.
        let stairs = BlockDefinition::from_json(
            br#"{"variants": {
                "facing=east,half=bottom,shape=inner_left": {"model": "inner", "y": 270},
                "facing=east,half=bottom,shape=inner_right": {"model": "inner"},
                "facing=east,half=bottom,shape=outer_left": {"model": "outer", "y": 270},
                "facing=east,half=bottom,shape=outer_right": {"model": "outer"},
                "facing=east,half=bottom,shape=straight": {"model": "stairs"},
                "facing=north,half=bottom,shape=inner_left": {"model": "inner", "y": 180},
                "facing=north,half=bottom,shape=straight": {"model": "stairs", "y": 270}
            }}"#,
        )
        .unwrap();
        let variants = stairs.variants(usize::MAX);
        let listed: Vec<(&str, &str)> = variants
            .iter()
            .map(|variant| (variant["facing"].as_str(), variant["shape"].as_str()))
            .collect();
        assert_eq!(
            listed,
            [
                ("east", "straight"),
                ("east", "outer_left"),
                ("east", "outer_right"),
                ("east", "inner_left"),
                ("east", "inner_right"),
                ("north", "straight"),
                ("north", "inner_left"),
            ]
        );
        assert_eq!(stairs.default_variant(&variants), 0);
        // Other blocks keep the order of their file.
        let axes: Vec<String> = log()
            .variants(usize::MAX)
            .iter()
            .map(|variant| variant["axis"].clone())
            .collect();
        assert_eq!(axes, ["x", "y", "z"]);
        assert_eq!(log().default_variant(&log().variants(usize::MAX)), 1);
    }

    fn fence() -> BlockDefinition {
        BlockDefinition::from_json(
            br#"{"multipart": [
                {"apply": {"model": "minecraft:block/oak_fence_post"}},
                {"when": {"north": "true"},
                 "apply": {"model": "minecraft:block/oak_fence_side", "uvlock": true}},
                {"when": {"east": "true"},
                 "apply": {"model": "minecraft:block/oak_fence_side", "y": 90, "uvlock": true}}
            ]}"#,
        )
        .unwrap()
    }

    fn wire() -> BlockDefinition {
        BlockDefinition::from_json(
            br#"{"multipart": [
                {"when": {"OR": [
                    {"east": "none", "north": "none"},
                    {"east": "side|up", "north": "side|up"}
                 ]},
                 "apply": {"model": "minecraft:block/redstone_dust_dot"}},
                {"when": {"north": "side|up"},
                 "apply": {"model": "minecraft:block/redstone_dust_side0"}}
            ]}"#,
        )
        .unwrap()
    }

    #[test]
    fn variant_is_chosen_by_its_properties() {
        let log = log();
        assert_eq!(models(&log, &[("axis", "y")]), ["minecraft:block/oak_log"]);
        let applied = log.select(&props(&[("axis", "x")]))[0];
        assert_eq!(
            (applied.model.as_str(), applied.x, applied.y),
            ("minecraft:block/oak_log_horizontal", 90, 90)
        );
    }

    #[test]
    fn state_without_properties_takes_an_unrotated_variant() {
        let log = log();
        assert_eq!(models(&log, &[]), ["minecraft:block/oak_log"]);
        let variants = log.variants(100);
        assert_eq!(variants.len(), 3);
        assert_eq!(
            variants[log.default_variant(&variants)],
            props(&[("axis", "y")])
        );
    }

    #[test]
    fn weighted_model_list_keeps_its_first_entry() {
        let bamboo = BlockDefinition::from_json(
            br#"{"multipart": [{"when": {"age": "0"}, "apply": [
                {"model": "minecraft:block/bamboo1_age0"},
                {"model": "minecraft:block/bamboo2_age0"}
            ]}]}"#,
        )
        .unwrap();
        assert_eq!(
            models(&bamboo, &[("age", "0")]),
            ["minecraft:block/bamboo1_age0"]
        );
        assert!(models(&bamboo, &[("age", "1")]).is_empty());
    }

    #[test]
    fn multipart_draws_every_case_that_holds() {
        let fence = fence();
        assert_eq!(models(&fence, &[]), ["minecraft:block/oak_fence_post"]);
        assert_eq!(
            models(&fence, &[("north", "true"), ("east", "true")]),
            [
                "minecraft:block/oak_fence_post",
                "minecraft:block/oak_fence_side",
                "minecraft:block/oak_fence_side"
            ]
        );
    }

    #[test]
    fn or_conditions_and_value_alternatives_are_matched() {
        let wire = wire();
        assert_eq!(
            models(&wire, &[("east", "none"), ("north", "none")]),
            ["minecraft:block/redstone_dust_dot"]
        );
        assert_eq!(
            models(&wire, &[("east", "none"), ("north", "up")]),
            ["minecraft:block/redstone_dust_side0"]
        );
        assert_eq!(
            models(&wire, &[("east", "side"), ("north", "up")]),
            [
                "minecraft:block/redstone_dust_dot",
                "minecraft:block/redstone_dust_side0"
            ]
        );
    }

    #[test]
    fn multipart_variants_combine_completed_property_values() {
        let variants = fence().variants(100);
        assert_eq!(
            variants,
            [
                props(&[("east", "false"), ("north", "false")]),
                props(&[("east", "false"), ("north", "true")]),
                props(&[("east", "true"), ("north", "false")]),
                props(&[("east", "true"), ("north", "true")]),
            ]
        );
        assert_eq!(fence().default_variant(&variants), 0);
        assert_eq!(wire().variants(100).len(), 9);
        assert_eq!(wire().variants(4).len(), 4);
    }

    #[test]
    fn a_fence_lists_its_post_and_then_its_straight_runs() {
        let fence = BlockDefinition::from_json(
            br#"{"multipart": [
                {"apply": {"model": "post"}},
                {"when": {"north": "true"}, "apply": {"model": "side"}},
                {"when": {"east": "true"}, "apply": {"model": "side", "y": 90}},
                {"when": {"south": "true"}, "apply": {"model": "side", "y": 180}},
                {"when": {"west": "true"}, "apply": {"model": "side", "y": 270}}
            ]}"#,
        )
        .unwrap();
        let joined = |sides: &str| {
            props(&[
                ("north", if sides.contains('n') { "true" } else { "false" }),
                ("east", if sides.contains('e') { "true" } else { "false" }),
                ("south", if sides.contains('s') { "true" } else { "false" }),
                ("west", if sides.contains('w') { "true" } else { "false" }),
            ])
        };
        let variants = fence.variants(100);
        assert_eq!(variants.len(), 16);
        assert_eq!(variants[..3], [joined(""), joined("ew"), joined("ns")]);
        // The rest keep the order the combinations came in.
        assert_eq!(variants[3], joined("w"));
        assert_eq!(fence.default_variant(&variants), 0);
    }

    #[test]
    fn a_wall_lists_its_post_and_then_its_tall_straight_runs() {
        let wall = BlockDefinition::from_json(
            br#"{"multipart": [
                {"when": {"up": "true"}, "apply": {"model": "post"}},
                {"when": {"north": "low"}, "apply": {"model": "side"}},
                {"when": {"east": "low"}, "apply": {"model": "side", "y": 90}},
                {"when": {"south": "low"}, "apply": {"model": "side", "y": 180}},
                {"when": {"west": "low"}, "apply": {"model": "side", "y": 270}},
                {"when": {"north": "tall"}, "apply": {"model": "side_tall"}},
                {"when": {"east": "tall"}, "apply": {"model": "side_tall", "y": 90}},
                {"when": {"south": "tall"}, "apply": {"model": "side_tall", "y": 180}},
                {"when": {"west": "tall"}, "apply": {"model": "side_tall", "y": 270}}
            ]}"#,
        )
        .unwrap();
        let joined = |sides: &str| {
            let height = |side: char| if sides.contains(side) { "tall" } else { "none" };
            props(&[
                ("north", height('n')),
                ("east", height('e')),
                ("south", height('s')),
                ("west", height('w')),
                ("up", "true"),
            ])
        };
        let variants = wall.variants(1000);
        assert_eq!(variants.len(), 162);
        assert_eq!(variants[..3], [joined(""), joined("ew"), joined("ns")]);
        assert_eq!(wall.default_variant(&variants), 0);
    }

    #[test]
    fn states_attached_below_come_first() {
        let plant = BlockDefinition::from_json(
            br#"{"multipart": [
                {"when": {"up": "true"}, "apply": {"model": "plant_side", "x": 270}},
                {"when": {"down": "true"}, "apply": {"model": "plant_side", "x": 90}},
                {"when": {"down": "false"}, "apply": {"model": "plant_noside", "x": 90}}
            ]}"#,
        )
        .unwrap();
        let variants = plant.variants(100);
        assert_eq!(
            variants,
            [
                props(&[("down", "true"), ("up", "false")]),
                props(&[("down", "true"), ("up", "true")]),
                props(&[("down", "false"), ("up", "false")]),
                props(&[("down", "false"), ("up", "true")]),
            ]
        );
        assert_eq!(plant.default_variant(&variants), 0);
    }

    #[test]
    fn wall_heights_gain_the_untested_none() {
        let wall = BlockDefinition::from_json(
            br#"{"multipart": [
                {"when": {"east": "low"}, "apply": {"model": "wall_side"}},
                {"when": {"east": "tall"}, "apply": {"model": "wall_side_tall"}}
            ]}"#,
        )
        .unwrap();
        let variants = wall.variants(100);
        assert_eq!(
            variants,
            [
                props(&[("east", "none")]),
                props(&[("east", "low")]),
                props(&[("east", "tall")]),
            ]
        );
        // `none` draws nothing, so the block starts on the first state that does.
        assert_eq!(wall.default_variant(&variants), 1);
    }

    #[test]
    fn mentions_reports_properties_the_definition_reads() {
        assert!(log().mentions("axis"));
        assert!(!log().mentions("facing"));
        assert!(wire().mentions("north"));
        assert!(!wire().mentions("power"));
    }

    #[test]
    fn definition_round_trips_through_the_manifest_format() {
        for definition in [log(), fence(), wire()] {
            let json = serde_json::to_string(&definition).unwrap();
            assert_eq!(
                serde_json::from_str::<BlockDefinition>(&json).unwrap(),
                definition
            );
        }
    }

    #[test]
    fn rejects_files_without_variants_or_multipart() {
        assert!(BlockDefinition::from_json(b"{}").is_err());
        assert!(BlockDefinition::from_json(b"not json").is_err());
    }
}
