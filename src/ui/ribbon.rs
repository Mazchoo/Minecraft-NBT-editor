use std::path::PathBuf;

use eframe::egui;

use crate::constants::{EXPORT_FILE_NAME, GLB_EXPORT_FILE_NAME, OBJ_EXPORT_FILE_NAME};
use crate::user_settings::UserSettings;

/// What a menu command does once the user has answered its dialog, with the
/// file they picked where it needs one.
pub enum Action {
    /// Return the camera to the view it starts with, as the Q key does.
    ResetView,
    /// Open the modal that changes the gamma the blocks are drawn with.
    AdjustGamma,
    /// Show or hide the reference grid lines.
    ToggleGrid,
    /// Show or hide the world axes.
    ToggleAxes,
    /// Open the modal that sets the marked ground.
    MarkGround,
    /// Show or hide the marked ground.
    ToggleMarkedGround,
    SetJar(PathBuf),
    /// Mod jars to add to the end of the load order, in the order picked.
    ImportMods(Vec<PathBuf>),
    ImportNbt(PathBuf),
    ExportNbt(PathBuf),
    ExportObj(PathBuf),
    ExportGlb(PathBuf),
    /// Confirmed by the user: empty the world.
    ClearDesign,
}

/// A menu entry the user clicked. Most need an answer from a dialog before
/// they become an [`Action`]; see [`Command::dialog`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Command {
    ResetView,
    AdjustGamma,
    ToggleGrid,
    ToggleAxes,
    MarkGround,
    ToggleMarkedGround,
    SetJar,
    ImportMod,
    ImportNbt,
    ExportNbt,
    ExportObj,
    ExportGlb,
    ClearDesign,
}

/// Shows a command's dialog and waits for the answer: `None` when the user
/// cancelled. It blocks until then, so it is run on a worker thread and the
/// editor keeps drawing behind the dialog.
pub type Dialog = Box<dyn FnOnce() -> Option<Action> + Send>;

impl Command {
    /// The dialog that turns this command into an [`Action`], owned by the
    /// window of `parent` so it stays in front of the editor.
    pub fn dialog(self, parent: &eframe::Frame) -> Dialog {
        let file = |title: &str, kind: &str, extension: &str| {
            rfd::FileDialog::new()
                .set_parent(parent)
                .set_title(title)
                .add_filter(kind, &[extension])
        };
        match self {
            Self::ResetView => Box::new(|| Some(Action::ResetView)),
            Self::AdjustGamma => Box::new(|| Some(Action::AdjustGamma)),
            Self::ToggleGrid => Box::new(|| Some(Action::ToggleGrid)),
            Self::ToggleAxes => Box::new(|| Some(Action::ToggleAxes)),
            Self::MarkGround => Box::new(|| Some(Action::MarkGround)),
            Self::ToggleMarkedGround => Box::new(|| Some(Action::ToggleMarkedGround)),
            Self::ImportNbt => {
                let dialog = file("Import NBT", "Structure NBT", "nbt");
                Box::new(move || dialog.pick_file().map(Action::ImportNbt))
            }
            Self::SetJar => {
                let dialog = file("Set Minecraft Jar", "Minecraft Jar", "jar");
                Box::new(move || dialog.pick_file().map(Action::SetJar))
            }
            Self::ImportMod => {
                let dialog = file("Import Mod", "Mod Jar", "jar");
                Box::new(move || dialog.pick_files().map(Action::ImportMods))
            }
            Self::ExportNbt => {
                let dialog =
                    file("Export NBT", "Structure NBT", "nbt").set_file_name(EXPORT_FILE_NAME);
                Box::new(move || dialog.save_file().map(Action::ExportNbt))
            }
            Self::ExportObj => {
                let dialog =
                    file("Export OBJ", "Wavefront OBJ", "obj").set_file_name(OBJ_EXPORT_FILE_NAME);
                Box::new(move || dialog.save_file().map(Action::ExportObj))
            }
            Self::ExportGlb => {
                let dialog =
                    file("Export GLB", "Binary glTF", "glb").set_file_name(GLB_EXPORT_FILE_NAME);
                Box::new(move || dialog.save_file().map(Action::ExportGlb))
            }
            Self::ClearDesign => {
                let dialog = rfd::MessageDialog::new()
                    .set_parent(parent)
                    .set_level(rfd::MessageLevel::Warning)
                    .set_title("Clear Design")
                    .set_description(
                        "Remove every block from the current design? This cannot be undone.",
                    )
                    .set_buttons(rfd::MessageButtons::OkCancel);
                Box::new(move || {
                    (dialog.show() == rfd::MessageDialogResult::Ok).then_some(Action::ClearDesign)
                })
            }
        }
    }
}

/// Work in progress that disables menu entries. Each import disables its own
/// entry and shows a spinner; an open dialog disables every entry that would
/// open another.
#[derive(Clone, Copy)]
pub struct Busy {
    pub jar: bool,
    pub nbt: bool,
    pub dialog: bool,
}

/// Draws the menu bar and returns the entry clicked this frame, if any.
/// `needs_reimport` shows a notice that the cached jar data is out of date;
/// `settings` tick the View menu's toggles.
pub fn show(
    ui: &mut egui::Ui,
    busy: Busy,
    needs_reimport: bool,
    settings: &UserSettings,
) -> Option<Command> {
    let mut command = None;
    egui::MenuBar::new().ui(ui, |ui| {
        ui.menu_button("File", |ui| {
            let mut entry = |ui: &mut egui::Ui, enabled: bool, label: &str, picked: Command| {
                if ui
                    .add_enabled(enabled && !busy.dialog, egui::Button::new(label))
                    .clicked()
                {
                    ui.close();
                    command = Some(picked);
                }
            };
            entry(ui, !busy.nbt, "Import NBT", Command::ImportNbt);
            entry(ui, !busy.jar, "Set Minecraft Jar", Command::SetJar);
            entry(ui, !busy.jar, "Import Mod", Command::ImportMod);
            ui.separator();
            entry(ui, !busy.nbt, "Export NBT", Command::ExportNbt);
            entry(ui, !busy.nbt, "Export OBJ", Command::ExportObj);
            entry(ui, !busy.nbt, "Export GLB", Command::ExportGlb);
            ui.separator();
            entry(ui, !busy.nbt, "Clear Design", Command::ClearDesign);
        });
        ui.menu_button("View", |ui| {
            if ui
                .add(egui::Button::new("Reset View").shortcut_text("Q"))
                .clicked()
            {
                ui.close();
                command = Some(Command::ResetView);
            }
            if ui.button("Adjust Gamma…").clicked() {
                ui.close();
                command = Some(Command::AdjustGamma);
            }
            if ui
                .add(egui::Button::new("Mark Ground…").shortcut_text("Ctrl+M"))
                .clicked()
            {
                ui.close();
                command = Some(Command::MarkGround);
            }
            ui.separator();
            // The settings change when the app runs the command, not here.
            let mut toggle =
                |ui: &mut egui::Ui, mut checked: bool, label: &str, picked: Command| {
                    if ui.checkbox(&mut checked, label).clicked() {
                        ui.close();
                        command = Some(picked);
                    }
                };
            toggle(ui, settings.show_grid, "Show Grid", Command::ToggleGrid);
            toggle(ui, settings.show_axes, "Show Axes", Command::ToggleAxes);
            toggle(
                ui,
                settings.show_marked_ground,
                "Show Marked Ground",
                Command::ToggleMarkedGround,
            );
        });
        let busy_label = match (busy.jar, busy.nbt) {
            (true, true) => Some("Importing jar and NBT…"),
            (true, false) => Some("Importing jar…"),
            (false, true) => Some("Importing NBT…"),
            (false, false) => None,
        };
        if let Some(label) = busy_label {
            ui.spinner();
            ui.label(label);
            ui.ctx().request_repaint();
        } else if needs_reimport {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Block data is out of date. Use File > Set Minecraft Jar to import it again.",
            );
        }
    });
    command
}
