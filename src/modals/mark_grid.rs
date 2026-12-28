//! The Mark Ground modal, opened with View > Mark Ground or Ctrl+M: it asks
//! for the corner cells of the rectangle of ground to draw a square around,
//! by the numbers shown beside the square, which count from 1.
//! The view follows the fields as they change.

use eframe::egui;

use crate::user_settings::UserSettings;
use crate::world::{GridMark, cell_number, cell_position};

use super::{Outcome, outcome};

pub struct MarkGridModal {
    /// Whether the marked ground was shown before the modal opened, which
    /// Cancel goes back to.
    was_shown: bool,
    /// The rectangle from before the modal opened, which Cancel goes back to.
    previous: GridMark,
    /// Whether the modal has yet to be drawn, when its first field takes
    /// keyboard focus.
    opening: bool,
    /// How many times a modal with fields had been opened before this time.
    /// Its fields are identified by it, so text left half-typed in a field
    /// when the modal closed is not shown again the next time.
    opened_before: u32,
}

impl MarkGridModal {
    /// A modal that starts from the rectangle `settings` now has, and goes
    /// back to it when cancelled. `opened_before` is how many times a modal
    /// with fields has been opened before.
    pub fn new(settings: &UserSettings, opened_before: u32) -> Self {
        Self {
            was_shown: settings.show_marked_ground,
            previous: settings.grid_mark,
            opening: true,
            opened_before,
        }
    }

    /// Draws the modal, whose fields change the marked ground in
    /// `settings`; it is shown while the modal is open. Confirming the modal
    /// keeps it shown and saves it for later sessions; cancelling it puts
    /// the marked ground back as it was.
    pub fn show(&mut self, ctx: &egui::Context, settings: &mut UserSettings) -> Outcome {
        settings.show_marked_ground = true;
        let mark = &mut settings.grid_mark;
        let response = egui::Modal::new(egui::Id::new("mark_ground")).show(ctx, |ui| {
            ui.heading("Mark Ground");
            ui.label("Draw a purple square around these cells:");
            ui.push_id(self.opened_before, |ui| {
                egui::Grid::new("mark_ground_fields").show(ui, |ui| {
                    for (row, corner) in [("Start", &mut mark.start), ("End", &mut mark.end)] {
                        ui.label(row);
                        for (axis, label) in ["X", "Z"].into_iter().enumerate() {
                            ui.label(label);
                            // Focused before it is drawn, so the field sees
                            // the focus arrive and selects its text for
                            // typing over.
                            if row == "Start" && axis == 0 && self.opening {
                                let field = ui.next_auto_id();
                                ui.memory_mut(|memory| memory.request_focus(field));
                            }
                            let mut number = cell_number(corner[axis]);
                            if ui
                                .add(egui::DragValue::new(&mut number).speed(0.1))
                                .changed()
                            {
                                corner[axis] = cell_position(number);
                            }
                        }
                        ui.end_row();
                    }
                });
            });
            self.opening = false;
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let ok = ui.button("OK").clicked();
                let cancel = ui.button("Cancel").clicked();
                if ui.button("Reset").clicked() {
                    *mark = GridMark::default();
                }
                (ok, cancel)
            })
            .inner
        });
        let (ok, cancel) = response.inner;
        let outcome = outcome(ctx, ok, cancel, response.should_close());
        match outcome {
            Outcome::Open => {}
            Outcome::Cancelled => {
                settings.show_marked_ground = self.was_shown;
                settings.grid_mark = self.previous;
            }
            Outcome::Confirmed => settings.save(),
        }
        outcome
    }
}
