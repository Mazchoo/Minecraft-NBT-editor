use serde::{Deserialize, Serialize};

use crate::config::Config;

/// The marked ground: a rectangle of cells that View > Mark Ground draws a
/// square around, from corner cell `start` to corner cell `end`, both
/// included, each as (x, z). Either corner may be the lower one. These are
/// block positions, counted from 0; the user is shown [`cell_number`]s.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridMark {
    pub start: [i32; 2],
    pub end: [i32; 2],
}

/// The number the user is shown for the cell at `position` along an axis:
/// the cells are counted from 1, so the one at the origin is number 1.
pub fn cell_number(position: i32) -> i32 {
    position.saturating_add(1)
}

/// The position along an axis of the cell the user knows as `number`: the
/// reverse of [`cell_number`].
pub fn cell_position(number: i32) -> i32 {
    number.saturating_sub(1)
}

impl Default for GridMark {
    fn default() -> Self {
        Self {
            start: Config::GRID_MARK_DEFAULT_START,
            end: Config::GRID_MARK_DEFAULT_END,
        }
    }
}

impl GridMark {
    /// The grid lines around the rectangle, as (x, z): the lowest of each
    /// and the highest. A cell spans one unit from its position, so the
    /// highest lines are one past the highest cells.
    pub fn lines(&self) -> ([i32; 2], [i32; 2]) {
        let [x0, z0] = self.start;
        let [x1, z1] = self.end;
        ([x0.min(x1), z0.min(z1)], [x0.max(x1) + 1, z0.max(z1) + 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_surround_the_cells_whichever_corner_comes_first() {
        let mark = GridMark {
            start: [3, -2],
            end: [-1, 4],
        };
        assert_eq!(mark.lines(), ([-1, -2], [4, 5]));
    }

    #[test]
    fn cells_are_numbered_from_one_at_the_origin() {
        assert_eq!(cell_number(0), 1);
        for position in [-5, -1, 0, 7] {
            assert_eq!(cell_position(cell_number(position)), position);
        }
    }

    #[test]
    fn default_marks_eight_by_eight_cells_from_the_origin() {
        assert_eq!(GridMark::default().lines(), ([0, 0], [8, 8]));
    }
}
