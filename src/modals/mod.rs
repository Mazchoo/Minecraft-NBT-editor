//! The modals the viewport opens, one module each. A modal holds what is
//! typed into it and draws itself; the viewport opens it, acts on its
//! [`Outcome`] and drops it once it is closed.

mod adjust_gamma;
mod flip_selection;
mod mark_grid;
mod offset_selection;
mod rotate_selection;

use eframe::egui;

pub use adjust_gamma::GammaModal;
pub use flip_selection::FlipModal;
pub use mark_grid::MarkGridModal;
pub use offset_selection::OffsetModal;
pub use rotate_selection::RotateModal;

/// What became of a modal in the frame it was drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Still open.
    Open,
    /// Closed with Escape, Cancel or a click outside.
    Cancelled,
    /// Closed with Enter or OK.
    Confirmed,
}

/// The outcome of a modal whose OK and Cancel buttons were clicked as given,
/// and which `should_close` when Escape or a click outside closed it. Enter
/// confirms as OK does.
fn outcome(ctx: &egui::Context, ok: bool, cancel: bool, should_close: bool) -> Outcome {
    if cancel || should_close {
        Outcome::Cancelled
    } else if ok || ctx.input(|input| input.key_pressed(egui::Key::Enter)) {
        Outcome::Confirmed
    } else {
        Outcome::Open
    }
}

/// `count` selected blocks as a modal words it: `1 selected block`.
fn selected_blocks(count: usize) -> String {
    format!(
        "{count} selected block{}",
        if count == 1 { "" } else { "s" }
    )
}
