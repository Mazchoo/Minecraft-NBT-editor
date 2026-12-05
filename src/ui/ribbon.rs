use std::path::PathBuf;

use eframe::egui;

use crate::constants::{EXPORT_FILE_NAME, GLB_EXPORT_FILE_NAME, OBJ_EXPORT_FILE_NAME};

/// A menu command, with the file the user picked for it where it needs one.
pub enum Action {
    /// Return the camera to the view it starts with, as the Q key does.
    ResetView,
    SetJar(PathBuf),
    ImportNbt(PathBuf),
    ExportNbt(PathBuf),
    ExportObj(PathBuf),
    ExportGlb(PathBuf),
    /// Confirmed by the user: empty the world.
    ClearDesign,
}

/// Imports running in the background. Each disables its own menu entry and
/// shows a spinner.
#[derive(Clone, Copy)]
pub struct Busy {
    pub jar: bool,
    pub nbt: bool,
}

/// `needs_reimport` shows a notice that the cached jar data is out of date.
/// `design_empty` lets Clear Design skip its confirmation: there are no blocks
/// to lose.
pub fn show(
    ui: &mut egui::Ui,
    busy: Busy,
    needs_reimport: bool,
    design_empty: bool,
) -> Option<Action> {
    let mut action = None;
    egui::MenuBar::new().ui(ui, |ui| {
        ui.menu_button("File", |ui| {
            if ui
                .add_enabled(!busy.nbt, egui::Button::new("Import NBT"))
                .clicked()
            {
                ui.close();
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Structure NBT", &["nbt"])
                    .set_title("Import NBT")
                    .pick_file()
                {
                    action = Some(Action::ImportNbt(path));
                }
            }
            if ui
                .add_enabled(!busy.jar, egui::Button::new("Set Minecraft Jar"))
                .clicked()
            {
                ui.close();
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Minecraft Jar", &["jar"])
                    .set_title("Set Minecraft Jar")
                    .pick_file()
                {
                    action = Some(Action::SetJar(path));
                }
            }
            ui.separator();
            if ui
                .add_enabled(!busy.nbt, egui::Button::new("Export NBT"))
                .clicked()
            {
                ui.close();
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Structure NBT", &["nbt"])
                    .set_title("Export NBT")
                    .set_file_name(EXPORT_FILE_NAME)
                    .save_file()
                {
                    action = Some(Action::ExportNbt(path));
                }
            }
            if ui
                .add_enabled(!busy.nbt, egui::Button::new("Export OBJ"))
                .clicked()
            {
                ui.close();
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Wavefront OBJ", &["obj"])
                    .set_title("Export OBJ")
                    .set_file_name(OBJ_EXPORT_FILE_NAME)
                    .save_file()
                {
                    action = Some(Action::ExportObj(path));
                }
            }
            if ui
                .add_enabled(!busy.nbt, egui::Button::new("Export GLB"))
                .clicked()
            {
                ui.close();
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Binary glTF", &["glb"])
                    .set_title("Export GLB")
                    .set_file_name(GLB_EXPORT_FILE_NAME)
                    .save_file()
                {
                    action = Some(Action::ExportGlb(path));
                }
            }
            ui.separator();
            if ui
                .add_enabled(!busy.nbt, egui::Button::new("Clear Design"))
                .clicked()
            {
                ui.close();
                let confirmed = design_empty
                    || rfd::MessageDialog::new()
                        .set_level(rfd::MessageLevel::Warning)
                        .set_title("Clear Design")
                        .set_description(
                            "Remove every block from the current design? This cannot be undone.",
                        )
                        .set_buttons(rfd::MessageButtons::OkCancel)
                        .show()
                        == rfd::MessageDialogResult::Ok;
                if confirmed {
                    action = Some(Action::ClearDesign);
                }
            }
        });
        ui.menu_button("View", |ui| {
            if ui
                .add(egui::Button::new("Reset View").shortcut_text("Q"))
                .clicked()
            {
                ui.close();
                action = Some(Action::ResetView);
            }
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
    action
}
