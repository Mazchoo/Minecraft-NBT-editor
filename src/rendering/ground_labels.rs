//! Numbers along two sides of the marked ground, as on a ruler: the x of each
//! column of cells beside its side nearest -z, and the z of each row beside
//! its side nearest -x, both counted from 1. Painted with egui over the 3D view.

use eframe::egui;
use glam::{Mat4, Vec3};

use crate::config::Config;
use crate::world::{GridMark, cell_number};

/// One number to paint: where its centre goes on screen, its text and colour.
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub pos: egui::Pos2,
    pub text: String,
    pub color: egui::Color32,
}

/// Steps between the numbers shown, tried smallest first.
const STEPS: [i32; 9] = [1, 2, 5, 10, 20, 50, 100, 200, 500];

fn color32([r, g, b, a]: [f32; 4]) -> egui::Color32 {
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    egui::Color32::from_rgba_unmultiplied(byte(r), byte(g), byte(b), byte(a))
}

/// Where `point` is drawn in `rect` by the camera matrix `view_proj`, or
/// `None` when it is behind the camera.
fn project(view_proj: Mat4, rect: egui::Rect, point: Vec3) -> Option<egui::Pos2> {
    let clip = view_proj * point.extend(1.0);
    if clip.w <= f32::EPSILON {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    Some(egui::pos2(
        rect.left() + (ndc.x + 1.0) * 0.5 * rect.width(),
        rect.top() + (1.0 - ndc.y) * 0.5 * rect.height(),
    ))
}

/// The numbers along one side, for the cells `from` to `to` (both included),
/// each at the point `point` gives. Every number a multiple of the smallest
/// step that keeps neighbouring numbers [`Config::GROUND_LABEL_SPACING`]
/// apart on screen is shown.
fn side(
    view_proj: Mat4,
    rect: egui::Rect,
    (from, to): (i32, i32),
    point: impl Fn(i32) -> Vec3,
    color: egui::Color32,
) -> Vec<Label> {
    let positions: Vec<(i32, Option<egui::Pos2>)> = (from..=to)
        .map(|cell| (cell, project(view_proj, rect, point(cell))))
        .collect();
    let apart = |step: i32| {
        let shown = positions
            .iter()
            .filter(|(cell, pos)| cell_number(*cell).rem_euclid(step) == 0 && pos.is_some());
        shown
            .clone()
            .zip(shown.skip(1))
            .all(|((_, a), (_, b))| a.unwrap().distance(b.unwrap()) >= Config::GROUND_LABEL_SPACING)
    };
    let Some(step) = STEPS.into_iter().find(|&step| apart(step)) else {
        return Vec::new();
    };
    positions
        .into_iter()
        .filter(|(cell, _)| cell_number(*cell).rem_euclid(step) == 0)
        .filter_map(|(cell, pos)| {
            Some(Label {
                pos: pos.filter(|pos| rect.contains(*pos))?,
                text: cell_number(cell).to_string(),
                color,
            })
        })
        .collect()
}

/// The numbers beside the cells of `mark`, as drawn in `rect` by the camera
/// matrix `view_proj`: half a cell outside the square, x numbers in the X
/// axis' colour and z numbers in the Z axis' colour.
pub fn labels(mark: GridMark, view_proj: Mat4, rect: egui::Rect) -> Vec<Label> {
    let (low, high) = mark.lines();
    let (x0, z0) = (low[0] as f32, low[1] as f32);
    let mut labels = side(
        view_proj,
        rect,
        (low[0], high[0] - 1),
        |x| Vec3::new(x as f32 + 0.5, 0.0, z0 - 0.5),
        color32(Config::GRID_X_AXIS_COLOR),
    );
    labels.extend(side(
        view_proj,
        rect,
        (low[1], high[1] - 1),
        |z| Vec3::new(x0 - 0.5, 0.0, z as f32 + 0.5),
        color32(Config::GRID_Z_AXIS_COLOR),
    ));
    labels
}

/// Paints the numbers beside the cells of `mark` into `rect`.
pub fn paint(painter: &egui::Painter, rect: egui::Rect, mark: GridMark, view_proj: Mat4) {
    let painter = painter.with_clip_rect(rect);
    let font = egui::FontId::proportional(Config::GROUND_LABEL_SIZE);
    for label in labels(mark, view_proj, rect) {
        painter.text(
            label.pos,
            egui::Align2::CENTER_CENTER,
            label.text,
            font.clone(),
            label.color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A camera looking straight down at the ground, showing x from -16 to
    /// 16 across and z from -16 to 16 down a 640 by 640 point view: 20
    /// points a cell.
    fn top_down() -> (Mat4, egui::Rect) {
        let view = glam::camera::rh::view::look_at_mat4(
            Vec3::new(0.0, 50.0, 0.0),
            Vec3::ZERO,
            Vec3::NEG_Z,
        );
        let proj =
            glam::camera::rh::proj::directx::orthographic(-16.0, 16.0, -16.0, 16.0, 0.1, 100.0);
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 640.0));
        (proj * view, rect)
    }

    fn texts(labels: &[Label], color: [f32; 4]) -> Vec<&str> {
        labels
            .iter()
            .filter(|label| label.color == color32(color))
            .map(|label| label.text.as_str())
            .collect()
    }

    #[test]
    fn numbers_name_each_cell_beside_the_square() {
        let (view_proj, rect) = top_down();
        // 20 points a cell is too close for every number, so every second.
        let labels = labels(GridMark::default(), view_proj, rect);
        assert_eq!(
            texts(&labels, Config::GRID_X_AXIS_COLOR),
            ["2", "4", "6", "8"]
        );
        assert_eq!(
            texts(&labels, Config::GRID_Z_AXIS_COLOR),
            ["2", "4", "6", "8"]
        );
        // The x numbers sit half a cell before z = 0, under each column:
        // number 2 is the cell from x = 1 to 2.
        let first = &labels[0];
        assert!((first.pos.x - 350.0).abs() < 0.01);
        assert!((first.pos.y - 310.0).abs() < 0.01);
    }

    #[test]
    fn numbers_off_screen_are_left_out() {
        let (view_proj, rect) = top_down();
        let mark = GridMark {
            start: [10, -3],
            end: [30, 3],
        };
        let labels = labels(mark, view_proj, rect);
        assert_eq!(
            texts(&labels, Config::GRID_X_AXIS_COLOR),
            ["12", "14", "16"]
        );
    }
}
