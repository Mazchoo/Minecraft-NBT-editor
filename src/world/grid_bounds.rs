use glam::{IVec2, IVec3};

use crate::config::Config;

/// Ground area the reference grid covers: a box on x and z, in block
/// coordinates, from corner `min` to corner `max`. It only ever grows.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GridBounds {
    pub min: IVec2,
    pub max: IVec2,
}

impl GridBounds {
    /// Grows the box so `cell` has [`Config::GRID_BLOCK_MARGIN`] blocks of
    /// grid on every side in x and z.
    pub fn include(&mut self, cell: IVec3) {
        let cell = IVec2::new(cell.x, cell.z);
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
        bounds.include(IVec3::new(10, 7, -3));
        assert_eq!(bounds.min, IVec2::new(0, -7));
        assert_eq!(bounds.max, IVec2::new(15, 2));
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
