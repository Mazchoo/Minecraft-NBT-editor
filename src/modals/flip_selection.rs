//! The Flip Selection modal, opened with Ctrl+F while the Select tool is
//! active: it asks for an axis, a direction along it and an offset, to place
//! a mirror image of the selected blocks beside them.

use eframe::egui;
use glam::IVec3;

use crate::transactions::FlipBlocks;

use super::{Outcome, outcome, selected_blocks};

pub struct FlipModal {
    /// The axis the copy is placed along: 0, 1 or 2 for X, Y or Z.
    axis: usize,
    /// Whether the copy goes toward the positive end of the axis.
    positive: bool,
    /// Cells between the selection and its copy. Never negative.
    offset: i32,
    /// Whether the modal has yet to be drawn, when its offset field takes
    /// keyboard focus.
    opening: bool,
    /// As for the Offset Selection modal: its field is identified by how
    /// many times a modal with fields had been opened before.
    opened_before: u32,
}

impl FlipModal {
    /// A modal set to place the copy against the selection, toward positive
    /// X. `opened_before` is how many times a modal with fields has been
    /// opened before.
    pub fn new(opened_before: u32) -> Self {
        Self {
            axis: 0,
            positive: true,
            offset: 0,
            opening: true,
            opened_before,
        }
    }

    /// The flip of `cells` the modal is set to.
    pub fn flip(&self, cells: Vec<IVec3>) -> FlipBlocks {
        FlipBlocks::new(cells, self.axis, self.positive, self.offset)
    }

    /// Draws the modal, which states that `count` blocks are selected.
    pub fn show(&mut self, ctx: &egui::Context, count: usize) -> Outcome {
        let response = egui::Modal::new(egui::Id::new("flip_selection")).show(ctx, |ui| {
            ui.heading("Flip Selection");
            ui.label(format!(
                "Place a mirror image of {}:",
                selected_blocks(count)
            ));
            egui::Grid::new("flip_selection_fields").show(ui, |ui| {
                ui.label("Axis");
                ui.horizontal(|ui| {
                    for (axis, label) in ["X", "Y", "Z"].into_iter().enumerate() {
                        ui.radio_value(&mut self.axis, axis, label);
                    }
                });
                ui.end_row();
                ui.label("Direction");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.positive, true, "Positive");
                    ui.radio_value(&mut self.positive, false, "Negative");
                });
                ui.end_row();
                ui.label("Offset");
                ui.push_id(self.opened_before, |ui| {
                    // Focused before it is drawn, so the field sees the
                    // focus arrive and selects its text for typing over.
                    if self.opening {
                        let field = ui.next_auto_id();
                        ui.memory_mut(|memory| memory.request_focus(field));
                    }
                    // The offset is never negative, so a minus sign typed
                    // or pasted never reaches the field.
                    ui.input_mut(|input| {
                        input.events.retain_mut(|event| match event {
                            egui::Event::Text(text) | egui::Event::Paste(text) => {
                                text.retain(|character| character != '-');
                                !text.is_empty()
                            }
                            _ => true,
                        });
                    });
                    ui.add(
                        egui::DragValue::new(&mut self.offset)
                            .speed(0.1)
                            .range(0..=i32::MAX),
                    );
                });
                ui.end_row();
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
