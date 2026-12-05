use std::collections::BTreeMap;

use glam::IVec3;

use super::Transaction;
use crate::world::{BlockState, World};

/// Changes the block in one cell to another state of the same block by
/// replacing its blockstate properties.
pub struct ChangeVariant {
    cell: IVec3,
    properties: BTreeMap<String, String>,
    /// The block before and after the change, captured by `apply` for undo.
    changed: Option<(BlockState, BlockState)>,
}

impl ChangeVariant {
    /// `properties` are the ones the block in `cell` ends up with.
    pub fn new(cell: IVec3, properties: BTreeMap<String, String>) -> Self {
        Self {
            cell,
            properties,
            changed: None,
        }
    }
}

impl Transaction for ChangeVariant {
    /// Does nothing and returns `false` when `cell` is empty or its block
    /// already has those properties.
    fn apply(&mut self, world: &mut World) -> bool {
        let Some(before) = world.get(self.cell).cloned() else {
            return false;
        };
        if before.properties == self.properties {
            return false;
        }
        let after = BlockState {
            name: before.name.clone(),
            properties: self.properties.clone(),
        };
        world.remove(self.cell);
        world.place(self.cell, &after);
        self.changed = Some((before, after));
        true
    }

    /// Puts the block back as it was. Left alone if the cell no longer holds
    /// the changed block.
    fn undo(&self, world: &mut World) {
        if let Some((before, after)) = &self.changed
            && world.get(self.cell) == Some(after)
        {
            world.remove(self.cell);
            world.place(self.cell, before);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transactions::History;
    use crate::transactions::testing::{assert_reversible, snapshot};
    use crate::variants_constants::AXIS_PROPERTY;

    fn axis(value: &str) -> BTreeMap<String, String> {
        BTreeMap::from([(AXIS_PROPERTY.to_owned(), value.to_owned())])
    }

    fn log(value: &str) -> BlockState {
        BlockState::new("oak_log", axis(value))
    }

    #[test]
    fn changing_the_variant_is_reversible() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &log("y"));
        world.place(IVec3::X, &BlockState::default_of("stone"));
        assert_reversible(&mut world, ChangeVariant::new(IVec3::ZERO, axis("x")));
        // Gaining properties from the default state, and losing them again.
        assert_reversible(&mut world, ChangeVariant::new(IVec3::X, axis("x")));
        assert_reversible(&mut world, ChangeVariant::new(IVec3::ZERO, BTreeMap::new()));
    }

    #[test]
    fn sets_the_properties_and_reports_the_cell_changed() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &log("y"));
        world.take_changes();
        assert!(ChangeVariant::new(IVec3::ZERO, axis("z")).apply(&mut world));
        assert_eq!(world.get(IVec3::ZERO), Some(&log("z")));
        let crate::world::Changes::Cells(cells) = world.take_changes() else {
            panic!("only the changed cell changes");
        };
        assert!(!cells.is_empty() && cells.iter().all(|cell| *cell == IVec3::ZERO));
    }

    #[test]
    fn empty_cell_or_same_properties_changes_nothing() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &log("y"));
        let before = snapshot(&world);
        assert!(!ChangeVariant::new(IVec3::ZERO, axis("y")).apply(&mut world));
        assert!(!ChangeVariant::new(IVec3::X, axis("x")).apply(&mut world));
        assert_eq!(snapshot(&world), before);
    }

    #[test]
    fn changes_undo_one_at_a_time() {
        let mut world = World::new();
        let mut history = History::new(10);
        world.place(IVec3::ZERO, &log("y"));
        let mut seen = vec![snapshot(&world)];
        for value in ["z", "x", "y"] {
            assert!(history.execute(&mut world, ChangeVariant::new(IVec3::ZERO, axis(value))));
            seen.push(snapshot(&world));
        }
        for expected in seen.iter().rev().skip(1) {
            assert!(history.undo(&mut world));
            assert_eq!(&snapshot(&world), expected);
        }
    }

    #[test]
    fn undo_leaves_a_block_changed_since() {
        let mut world = World::new();
        world.place(IVec3::ZERO, &log("y"));
        let mut change = ChangeVariant::new(IVec3::ZERO, axis("x"));
        change.apply(&mut world);
        world.remove(IVec3::ZERO);
        world.place(IVec3::ZERO, &BlockState::default_of("dirt"));
        change.undo(&mut world);
        assert_eq!(
            world.get(IVec3::ZERO),
            Some(&BlockState::default_of("dirt"))
        );
    }
}
