//! The Rotate Selection modal, opened with Ctrl+R while the Select tool is
//! active: it asks for an axis, an angle and a pivot to turn the selected
//! blocks about.

use eframe::egui;
use glam::IVec3;

use crate::transactions::RotateBlocks;

use super::{Outcome, outcome, selected_blocks};

pub struct RotateModal {
    /// The axis the blocks turn about: 0, 1 or 2 for X, Y or Z.
    axis: usize,
    /// The angle in degrees, clockwise as seen looking at the positive end
    /// of the axis.
    degrees: f64,
    /// Whether the axis goes through the selected blocks' centre of gravity
    /// and not through `pivot`.
    about_centre: bool,
    /// The cell the axis goes through otherwise. Counted from 0, but shown
    /// counted from 1 like the numbers beside the marked ground.
    pivot: IVec3,
    /// Whether the modal has yet to be drawn, when its angle field takes
    /// keyboard focus.
    opening: bool,
    /// As for the Offset Selection modal: its field is identified by how
    /// many times a modal with fields had been opened before.
    opened_before: u32,
}

impl RotateModal {
    /// A modal set to a quarter turn about the vertical through the selected
    /// blocks' centre of gravity. `pivot` is the cell nearest it, where the
    /// pivot starts if it is to be a cell of the user's choosing.
    /// `opened_before` is how many times a modal with fields has been opened
    /// before.
    pub fn new(opened_before: u32, pivot: IVec3) -> Self {
        Self {
            axis: 1,
            degrees: 90.0,
            about_centre: true,
            pivot,
            opening: true,
            opened_before,
        }
    }

    /// The rotation of `cells` the modal is set to.
    pub fn rotation(&self, cells: Vec<IVec3>) -> RotateBlocks {
        let rotation = RotateBlocks::new(cells, self.axis, self.degrees);
        if self.about_centre {
            rotation
        } else {
            rotation.with_pivot(self.pivot)
        }
    }

    /// Draws the modal, which states that `count` blocks are selected.
    pub fn show(&mut self, ctx: &egui::Context, count: usize) -> Outcome {
        let response = egui::Modal::new(egui::Id::new("rotate_selection")).show(ctx, |ui| {
            ui.heading("Rotate Selection");
            ui.label(format!("Turn {} about:", selected_blocks(count)));
            egui::Grid::new("rotate_selection_fields").show(ui, |ui| {
                ui.label("Axis");
                ui.horizontal(|ui| {
                    for (axis, label) in ["X", "Y", "Z"].into_iter().enumerate() {
                        ui.radio_value(&mut self.axis, axis, label);
                    }
                });
                ui.end_row();
                ui.label("Angle");
                ui.push_id(self.opened_before, |ui| {
                    // Focused before it is drawn, so the field sees the
                    // focus arrive and selects its text for typing over.
                    if self.opening {
                        let field = ui.next_auto_id();
                        ui.memory_mut(|memory| memory.request_focus(field));
                    }
                    ui.add(
                        egui::DragValue::new(&mut self.degrees)
                            .speed(1.0)
                            .suffix("°"),
                    );
                });
                ui.end_row();
                ui.label("Pivot");
                ui.checkbox(&mut self.about_centre, "Centre of gravity");
                ui.end_row();
                ui.label("");
                ui.push_id((self.opened_before, "pivot"), |ui| {
                    ui.horizontal(|ui| {
                        for (axis, label) in ["X", "Y", "Z"].into_iter().enumerate() {
                            ui.label(label);
                            // The axis goes through the pivot, so where the
                            // pivot is along it makes no difference.
                            let mut number = self.pivot[axis].saturating_add(1);
                            if ui
                                .add_enabled(
                                    !self.about_centre && axis != self.axis,
                                    egui::DragValue::new(&mut number).speed(0.1),
                                )
                                .changed()
                            {
                                self.pivot[axis] = number.saturating_sub(1);
                            }
                        }
                    });
                });
                ui.end_row();
            });
            self.opening = false;
            ui.small("Clockwise, seen from the positive end of the axis.");
            ui.small("About the centre of gravity, a half turn leaves a row or a box in place.");
            ui.small("Turns add up: 45° twice or 30° three times is 90°.");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let ok = ui.button("OK").clicked();
                let cancel = ui.button("Cancel").clicked();
                (ok, cancel)
            })
            .inner
        });
        let (ok, cancel) = response.inner;
        outcome(ctx, ok, cancel, response.should_close())
    }
}
