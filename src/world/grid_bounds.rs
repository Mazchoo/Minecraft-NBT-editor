use glam::IVec3;

use crate::config::Config;

/// Space the reference grid and axes cover: a box in block coordinates from
/// corner `min` to corner `max`. The grid uses x and z; the vertical axis
/// line uses y. It only ever grows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridBounds {
    pub min: IVec3,
    pub max: IVec3,
}

impl Default for GridBounds {
    /// [`Config::GRID_DEFAULT_EXTENT`] blocks from the origin in every
    /// direction.
    fn default() -> Self {
        Self {
            min: IVec3::splat(-Config::GRID_DEFAULT_EXTENT),
            max: IVec3::splat(Config::GRID_DEFAULT_EXTENT),
        }
    }
}

impl GridBounds {
    /// Grows the box so `cell` has [`Config::GRID_BLOCK_MARGIN`] blocks of
    /// room on every side.
    pub fn include(&mut self, cell: IVec3) {
        self.min = self.min.min(cell - Config::GRID_BLOCK_MARGIN);
        // A cell spans one unit from its position.
        self.max = self.max.max(cell + 1 + Config::GRID_BLOCK_MARGIN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn include_leaves_a_margin_around_the_cell() {
        let mut bounds = GridBounds::default();
        bounds.include(IVec3::new(10, 7, -13));
        assert_eq!(bounds.min, IVec3::new(-8, -8, -17));
        assert_eq!(bounds.max, IVec3::new(15, 12, 8));
    }

    #[test]
    fn default_reaches_the_same_distance_every_way() {
        let bounds = GridBounds::default();
        assert_eq!(bounds.min, IVec3::splat(-Config::GRID_DEFAULT_EXTENT));
        assert_eq!(bounds.max, IVec3::splat(Config::GRID_DEFAULT_EXTENT));
    }

    #[test]
    fn include_never_shrinks() {
        let mut bounds = GridBounds::default();
        bounds.include(IVec3::new(20, 0, 20));
        let grown = bounds;
        bounds.include(IVec3::new(5, 0, 5));
        assert_eq!(bounds, grown);
    }
}
