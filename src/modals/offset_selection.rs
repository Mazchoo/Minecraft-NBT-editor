//! The Offset Selection modal, opened with Ctrl+T while the Select tool is
//! active: it asks for an X, Y and Z offset to move the selected blocks by.

use eframe::egui;
use glam::IVec3;

use super::{Outcome, outcome, selected_blocks};

pub struct OffsetModal {
    /// Cells to move the selected blocks by on each axis.
    offset: IVec3,
    /// Whether the modal has yet to be drawn, when its first field takes
    /// keyboard focus.
    opening: bool,
    /// How many times a modal with fields had been opened before this time.
    /// Its fields are identified by it, so text left half-typed in a field
    /// when the modal closed is not shown again the next time.
    opened_before: u32,
}

impl OffsetModal {
    /// A modal with no offset typed yet. `opened_before` is how many times a
    /// modal with fields has been opened before.
    pub fn new(opened_before: u32) -> Self {
        Self {
            offset: IVec3::ZERO,
            opening: true,
            opened_before,
        }
    }

    /// The offset typed into the modal.
    pub fn offset(&self) -> IVec3 {
        self.offset
    }

    /// Draws the modal, which states that `count` blocks are selected.
    pub fn show(&mut self, ctx: &egui::Context, count: usize) -> Outcome {
        let response = egui::Modal::new(egui::Id::new("offset_selection")).show(ctx, |ui| {
            ui.heading("Offset Selection");
            ui.label(format!("Move {} by:", selected_blocks(count)));
            ui.push_id(self.opened_before, |ui| {
                ui.horizontal(|ui| {
                    for (axis, label) in ["X", "Y", "Z"].into_iter().enumerate() {
                        ui.label(label);
                        // Focused before it is drawn, so the field sees the
                        // focus arrive and selects its text for typing over.
                        if axis == 0 && self.opening {
                            let field = ui.next_auto_id();
                            ui.memory_mut(|memory| memory.request_focus(field));
                        }
                        ui.add(egui::DragValue::new(&mut self.offset[axis]).speed(0.1));
                    }
                });
            });
            self.opening = false;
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
