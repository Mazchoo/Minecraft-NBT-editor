use std::ops::Range;

use glam::IVec3;

use crate::config::Config;
use crate::world::{GridBounds, GridMark};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub color: [f32; 4],
}

/// Expand bounds outward so min/max land on multiples of `major_line_block_spacing`.
/// Degenerate axes round up to at least one major cell so something is visible.
fn round_bounds_to_grid(bounds: GridBounds, major_line_block_spacing: i32) -> (IVec3, IVec3) {
    let spacing = major_line_block_spacing.max(1);
    let GridBounds { min, max } = bounds;
    (
        min.map(|value| align_down(value, spacing)),
        IVec3::new(
            round_up_max(min.x, max.x, spacing),
            round_up_max(min.y, max.y, spacing),
            round_up_max(min.z, max.z, spacing),
        ),
    )
}

fn round_up_max(min: i32, max: i32, spacing: i32) -> i32 {
    let lo = align_down(min, spacing);
    let hi = align_up(max, spacing);
    if hi <= lo { lo + spacing } else { hi }
}

fn align_down(value: i32, spacing: i32) -> i32 {
    value.div_euclid(spacing) * spacing
}

fn align_up(value: i32, spacing: i32) -> i32 {
    let aligned = align_down(value, spacing);
    if aligned == value {
        value
    } else {
        aligned + spacing
    }
}

/// Where each part of a [`GridVertices`] buffer starts and ends, in
/// vertices: the grid lines through the origin from 0 to `origin_end`, the
/// other grid lines to `axes_start`, the world axes to `mark_start` and the
/// mark's square to `end`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sections {
    pub origin_end: u32,
    pub axes_start: u32,
    pub mark_start: u32,
    pub end: u32,
}

/// The vertex buffer of the reference grid, world axes and marked ground.
/// See [`draw_ranges`].
pub struct GridVertices {
    pub vertices: Vec<Vertex>,
    pub sections: Sections,
}

/// The ranges of vertices of a buffer laid out as `sections` to draw for the
/// grid lines and world axes that are shown, then the mark's square, which
/// is there only while the ground is marked. The grid lines through the
/// origin lie under the X and Z axes, so they are drawn only while the axes
/// are hidden.
pub fn draw_ranges(sections: Sections, show_grid: bool, show_axes: bool) -> Vec<Range<u32>> {
    let Sections {
        origin_end,
        axes_start,
        mark_start,
        end,
    } = sections;
    let lines = match (show_grid, show_axes) {
        (true, true) => Some(origin_end..mark_start),
        (true, false) => Some(0..axes_start),
        (false, true) => Some(axes_start..mark_start),
        (false, false) => None,
    };
    lines
        .into_iter()
        .chain([mark_start..end])
        .filter(|range| !range.is_empty())
        .collect()
}

/// Pushes the vertices of the line through the points `point` gives from
/// `lo` to `hi`, in `color`. The piece from `gap.0` to `gap.1`, which lies
/// within the line, is left out: the mark's square is drawn there.
fn push_line(
    vertices: &mut Vec<Vertex>,
    point: impl Fn(i32) -> [f32; 3],
    (lo, hi): (i32, i32),
    gap: Option<(i32, i32)>,
    color: [f32; 4],
) {
    let mut piece = |from: i32, to: i32| {
        if from < to {
            vertices.push(Vertex {
                position: point(from),
                color,
            });
            vertices.push(Vertex {
                position: point(to),
                color,
            });
        }
    };
    match gap {
        Some((from, to)) => {
            piece(lo, from);
            piece(to, hi);
        }
        None => piece(lo, hi),
    }
}

/// CPU-side geometry for the reference ground grid and world axes, and the
/// square around the cells of `mark` while the ground is marked. The grid
/// grows to cover the mark, and the grid lines and axes leave out the pieces
/// the square is drawn over.
pub fn build_vertices(
    mut bounds: GridBounds,
    major_line_block_spacing: i32,
    mark: Option<GridMark>,
) -> GridVertices {
    // The lines around the mark, as x and z.
    let mark = mark.map(|mark| mark.lines());
    if let Some((low, high)) = mark {
        bounds.min.x = bounds.min.x.min(low[0]);
        bounds.min.z = bounds.min.z.min(low[1]);
        bounds.max.x = bounds.max.x.max(high[0]);
        bounds.max.z = bounds.max.z.max(high[1]);
    }
    // The grid lies on the `y = 0` plane; y only sets the vertical axis line.
    let (min, max) = round_bounds_to_grid(bounds, major_line_block_spacing);
    let spacing = major_line_block_spacing.max(1);
    let mut vertices = Vec::new();

    let color = |t: i32| {
        if t.rem_euclid(spacing) == 0 {
            Config::GRID_MAJOR_COLOR
        } else {
            Config::GRID_MINOR_COLOR
        }
    };
    // The side of the mark's square on the line at x = `t` (`axis` 0) or
    // z = `t` (`axis` 1), from where to where along the other axis.
    let side = |axis: usize, t: i32| {
        mark.filter(|(low, high)| t == low[axis] || t == high[axis])
            .map(|(low, high)| (low[1 - axis], high[1 - axis]))
    };
    let x_point = |x: i32| move |z: i32| [x as f32, 0.0, z as f32];
    let z_point = |z: i32| move |x: i32| [x as f32, 0.0, z as f32];
    let x_line = |vertices: &mut Vec<Vertex>, x: i32, color: [f32; 4]| {
        push_line(vertices, x_point(x), (min.z, max.z), side(0, x), color);
    };
    let z_line = |vertices: &mut Vec<Vertex>, z: i32, color: [f32; 4]| {
        push_line(vertices, z_point(z), (min.x, max.x), side(1, z), color);
    };

    // The bounds start around the origin and only grow, so these always lie
    // on the grid. Zero is a multiple of every spacing: they are major lines.
    x_line(&mut vertices, 0, color(0));
    z_line(&mut vertices, 0, color(0));
    let origin_end = vertices.len() as u32;

    for x in (min.x..=max.x).filter(|&x| x != 0) {
        x_line(&mut vertices, x, color(x));
    }
    for z in (min.z..=max.z).filter(|&z| z != 0) {
        z_line(&mut vertices, z, color(z));
    }
    let axes_start = vertices.len() as u32;

    // World axes: X red, Y green, Z blue, each clipped to the rounded
    // display bounds. The X axis lies on the line z = 0, the Z axis on x = 0.
    z_line(&mut vertices, 0, Config::GRID_X_AXIS_COLOR);
    let y_point = |y: i32| [0.0, y as f32, 0.0];
    push_line(
        &mut vertices,
        y_point,
        (min.y, max.y),
        None,
        Config::GRID_Y_AXIS_COLOR,
    );
    x_line(&mut vertices, 0, Config::GRID_Z_AXIS_COLOR);
    let mark_start = vertices.len() as u32;

    if let Some((low, high)) = mark {
        for x in [low[0], high[0]] {
            push_line(
                &mut vertices,
                x_point(x),
                (low[1], high[1]),
                None,
                Config::GRID_MARK_COLOR,
            );
        }
        for z in [low[1], high[1]] {
            push_line(
                &mut vertices,
                z_point(z),
                (low[0], high[0]),
                None,
                Config::GRID_MARK_COLOR,
            );
        }
    }

    let end = vertices.len() as u32;
    GridVertices {
        vertices,
        sections: Sections {
            origin_end,
            axes_start,
            mark_start,
            end,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colors(vertices: &[Vertex], ranges: &[Range<u32>]) -> Vec<[f32; 4]> {
        ranges
            .iter()
            .flat_map(|range| &vertices[range.start as usize..range.end as usize])
            .map(|vertex| vertex.color)
            .collect()
    }

    fn is_axis(color: &[f32; 4]) -> bool {
        [
            Config::GRID_X_AXIS_COLOR,
            Config::GRID_Y_AXIS_COLOR,
            Config::GRID_Z_AXIS_COLOR,
        ]
        .contains(color)
    }

    /// Each line of `vertices` with this colour, as its two ends.
    fn lines_of(vertices: &[Vertex], color: [f32; 4]) -> Vec<([f32; 3], [f32; 3])> {
        let mut lines: Vec<_> = vertices
            .chunks(2)
            .filter(|line| line[0].color == color)
            .map(|line| (line[0].position, line[1].position))
            .collect();
        lines.sort_by(|a, b| a.partial_cmp(b).unwrap());
        lines
    }

    #[test]
    fn draw_ranges_hold_the_lines_shown() {
        let GridVertices { vertices, sections } = build_vertices(GridBounds::default(), 8, None);
        assert_eq!(sections.mark_start, sections.end);

        let axes = colors(&vertices, &draw_ranges(sections, false, true));
        assert_eq!(axes.len(), 6);
        assert!(axes.iter().all(is_axis));

        // The grid alone keeps its lines through the origin.
        let grid = colors(&vertices, &draw_ranges(sections, true, false));
        assert!(grid.iter().all(|color| !is_axis(color)));
        assert_eq!(grid.len(), vertices.len() - 6);

        // With the axes, the lines under them are left out.
        assert_eq!(
            draw_ranges(sections, true, true),
            [sections.origin_end..sections.end]
        );

        assert!(draw_ranges(sections, false, false).is_empty());
    }

    #[test]
    fn origin_lines_lie_under_the_x_and_z_axes() {
        let GridVertices { vertices, sections } = build_vertices(GridBounds::default(), 8, None);
        assert_eq!(sections.origin_end, 4);
        let axes = &vertices[sections.axes_start as usize..];
        let positions = |slice: &[Vertex]| slice.iter().map(|v| v.position).collect::<Vec<_>>();
        let origin = positions(&vertices[..4]);
        // X axis is the first axis line, Z the last.
        assert_eq!(origin[2..], positions(&axes[..2])[..]);
        assert_eq!(origin[..2], positions(&axes[4..])[..]);
    }

    #[test]
    fn mark_is_one_square_around_its_cells() {
        let mark = GridMark {
            start: [1, 2],
            end: [2, 3],
        };
        let GridVertices { vertices, sections } =
            build_vertices(GridBounds::default(), 8, Some(mark));
        let square = &vertices[sections.mark_start as usize..];
        assert!(square.iter().all(|v| v.color == Config::GRID_MARK_COLOR));
        let mut expected = vec![
            ([1.0, 0.0, 2.0], [1.0, 0.0, 4.0]),
            ([3.0, 0.0, 2.0], [3.0, 0.0, 4.0]),
            ([1.0, 0.0, 2.0], [3.0, 0.0, 2.0]),
            ([1.0, 0.0, 4.0], [3.0, 0.0, 4.0]),
        ];
        expected.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(lines_of(square, Config::GRID_MARK_COLOR), expected);
        // The mark is drawn whatever else is shown.
        assert_eq!(
            draw_ranges(sections, false, false),
            [sections.mark_start..sections.end]
        );
    }

    #[test]
    fn grid_lines_and_axes_leave_the_square_to_the_mark() {
        let GridVertices { vertices, sections } =
            build_vertices(GridBounds::default(), 8, Some(GridMark::default()));
        // The X axis runs along z = 0 from x = -8 to 8, so only its part
        // before the square's side from 0 to 8 is left.
        let x_axis = lines_of(&vertices, Config::GRID_X_AXIS_COLOR);
        assert_eq!(x_axis, [([-8.0, 0.0, 0.0], [0.0, 0.0, 0.0])]);
        // The grid line x = 8 is the square's far side from z = 0 to 8.
        let grid = &vertices[..sections.axes_start as usize];
        let far_side: Vec<_> = grid
            .chunks(2)
            .filter(|line| line.iter().all(|v| v.position[0] == 8.0))
            .map(|line| (line[0].position, line[1].position))
            .collect();
        assert_eq!(far_side, [([8.0, 0.0, -8.0], [8.0, 0.0, 0.0])]);
        // Lines inside the square are drawn whole.
        let inside = grid
            .chunks(2)
            .filter(|line| line.iter().all(|v| v.position[0] == 4.0))
            .count();
        assert_eq!(inside, 1);
    }

    #[test]
    fn grid_grows_to_cover_the_mark() {
        let mark = GridMark {
            start: [-20, 0],
            end: [0, 30],
        };
        let GridVertices { vertices, .. } = build_vertices(GridBounds::default(), 8, Some(mark));
        let reach = |axis: usize, pick: fn(f32, f32) -> f32| {
            vertices.iter().map(|v| v.position[axis]).fold(0.0, pick)
        };
        assert_eq!(reach(0, f32::min), -24.0);
        assert_eq!(reach(2, f32::max), 32.0);
    }
}
