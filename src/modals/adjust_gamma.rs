//! The Adjust Gamma modal, opened from the View menu: a slider for the gamma
//! the blocks are drawn with. The view follows the slider as it moves.

use eframe::egui;

use crate::config::Config;
use crate::user_settings::UserSettings;

use super::{Outcome, outcome};

pub struct GammaModal {
    /// The gamma from before the modal opened, which Cancel goes back to.
    previous: f32,
}

impl GammaModal {
    /// A modal that goes back to the gamma `settings` now has when it is
    /// cancelled.
    pub fn new(settings: &UserSettings) -> Self {
        Self {
            previous: settings.gamma,
        }
    }

    /// Draws the modal, whose slider changes the gamma in `settings`.
    /// Confirming it saves a changed gamma for later sessions; cancelling
    /// it puts the old gamma back.
    pub fn show(&mut self, ctx: &egui::Context, settings: &mut UserSettings) -> Outcome {
        let gamma = &mut settings.gamma;
        let response = egui::Modal::new(egui::Id::new("adjust_gamma")).show(ctx, |ui| {
            ui.heading("Adjust Gamma");
            ui.label("Brightness of the blocks in the view. Exports are not affected.");
            ui.add(
                egui::Slider::new(gamma, Config::MIN_GAMMA..=Config::MAX_GAMMA)
                    .fixed_decimals(2)
                    .clamping(egui::SliderClamping::Always),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let ok = ui.button("OK").clicked();
                let cancel = ui.button("Cancel").clicked();
                if ui.button("Reset").clicked() {
                    *gamma = Config::DEFAULT_GAMMA;
                }
                (ok, cancel)
            })
            .inner
        });
        let (ok, cancel) = response.inner;
        let outcome = outcome(ctx, ok, cancel, response.should_close());
        match outcome {
            Outcome::Open => {}
            Outcome::Cancelled => settings.gamma = self.previous,
            Outcome::Confirmed => {
                if settings.gamma != self.previous {
                    settings.save();
                }
            }
        }
        outcome
    }
}
