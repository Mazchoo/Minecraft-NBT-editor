use std::ops::Range;

use glam::IVec3;

use crate::config::Config;
use crate::world::GridBounds;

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

/// Vertices of the two grid lines through the origin, at the start of the
/// buffer. They lie under the X and Z axes, so they are drawn only while the
/// axes are hidden.
const ORIGIN_LINE_VERTICES: u32 = 4;

/// Vertices of the three world axes, at the end of the buffer.
const AXIS_VERTICES: u32 = 6;

/// The vertices of [`build_vertices`]' buffer, of `vertex_count`, to draw
/// for the grid lines and world axes that are shown; `None` for neither.
pub fn draw_range(vertex_count: u32, show_grid: bool, show_axes: bool) -> Option<Range<u32>> {
    let axes_start = vertex_count - AXIS_VERTICES;
    match (show_grid, show_axes) {
        (true, true) => Some(ORIGIN_LINE_VERTICES..vertex_count),
        (true, false) => Some(0..axes_start),
        (false, true) => Some(axes_start..vertex_count),
        (false, false) => None,
    }
}

/// CPU-side geometry for the reference ground grid and world axes: the grid
/// lines through the origin, then the other grid lines, then the axes. See
/// [`draw_range`].
pub fn build_vertices(bounds: GridBounds, major_line_block_spacing: i32) -> Vec<Vertex> {
    // The grid lies on the `y = 0` plane; y only sets the vertical axis line.
    let (min, max) = round_bounds_to_grid(bounds, major_line_block_spacing);
    let spacing = major_line_block_spacing.max(1);
    let mut vertices = Vec::new();

    let mut line = |a: [f32; 3], b: [f32; 3], color: [f32; 4]| {
        vertices.push(Vertex { position: a, color });
        vertices.push(Vertex { position: b, color });
    };

    let min_x = min.x as f32;
    let max_x = max.x as f32;
    let min_y = min.y as f32;
    let max_y = max.y as f32;
    let min_z = min.z as f32;
    let max_z = max.z as f32;

    // The bounds start around the origin and only grow, so these always lie
    // on the grid. Zero is a multiple of every spacing: they are major lines.
    line([0.0, 0.0, min_z], [0.0, 0.0, max_z], Config::GRID_MAJOR_COLOR);
    line([min_x, 0.0, 0.0], [max_x, 0.0, 0.0], Config::GRID_MAJOR_COLOR);

    for x in min.x..=max.x {
        if x == 0 {
            continue;
        }
        let color = if x.rem_euclid(spacing) == 0 {
            Config::GRID_MAJOR_COLOR
        } else {
            Config::GRID_MINOR_COLOR
        };
        let t = x as f32;
        line([t, 0.0, min_z], [t, 0.0, max_z], color);
    }

    for z in min.z..=max.z {
        if z == 0 {
            continue;
        }
        let color = if z.rem_euclid(spacing) == 0 {
            Config::GRID_MAJOR_COLOR
        } else {
            Config::GRID_MINOR_COLOR
        };
        let t = z as f32;
        line([min_x, 0.0, t], [max_x, 0.0, t], color);
    }

    // World axes: X red, Y green, Z blue, each clipped to the rounded
    // display bounds.
    line(
        [min_x, 0.0, 0.0],
        [max_x, 0.0, 0.0],
        Config::GRID_X_AXIS_COLOR,
    );
    line(
        [0.0, min_y, 0.0],
        [0.0, max_y, 0.0],
        Config::GRID_Y_AXIS_COLOR,
    );
    line(
        [0.0, 0.0, min_z],
        [0.0, 0.0, max_z],
        Config::GRID_Z_AXIS_COLOR,
    );

    vertices
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colors(vertices: &[Vertex], range: Range<u32>) -> Vec<[f32; 4]> {
        vertices[range.start as usize..range.end as usize]
            .iter()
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

    #[test]
    fn draw_ranges_hold_the_lines_shown() {
        let vertices = build_vertices(GridBounds::default(), 8);
        let count = vertices.len() as u32;

        let axes = colors(&vertices, draw_range(count, false, true).unwrap());
        assert_eq!(axes.len(), AXIS_VERTICES as usize);
        assert!(axes.iter().all(is_axis));

        // The grid alone keeps its lines through the origin.
        let grid = colors(&vertices, draw_range(count, true, false).unwrap());
        assert!(grid.iter().all(|color| !is_axis(color)));
        assert_eq!(grid.len(), vertices.len() - AXIS_VERTICES as usize);

        // With the axes, the lines under them are left out.
        let both = draw_range(count, true, true).unwrap();
        assert_eq!(both, ORIGIN_LINE_VERTICES..count);

        assert_eq!(draw_range(count, false, false), None);
    }

    #[test]
    fn origin_lines_lie_under_the_x_and_z_axes() {
        let vertices = build_vertices(GridBounds::default(), 8);
        let axes = &vertices[vertices.len() - AXIS_VERTICES as usize..];
        let positions = |slice: &[Vertex]| slice.iter().map(|v| v.position).collect::<Vec<_>>();
        let origin = positions(&vertices[..ORIGIN_LINE_VERTICES as usize]);
        // X axis is the first axis line, Z the last.
        assert_eq!(origin[2..], positions(&axes[..2])[..]);
        assert_eq!(origin[..2], positions(&axes[4..])[..]);
    }
}
