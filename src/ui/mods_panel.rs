//! The Mods view of the right panel: the jars the caches are built from, in
//! load order. The Minecraft jar comes first; each mod's assets replace those
//! of the same id in the jars above it. Dragging a mod changes the order,
//! which takes effect when Reload rebuilds the caches.

use std::path::{Path, PathBuf};

use eframe::egui;

/// What the user did in the Mods view this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModsAction {
    /// A mod was dragged to another place in `mods`.
    Reordered,
    /// Rebuild the caches from the Minecraft jar and every mod, in order.
    Reload,
}

/// Draws the Mods view. `busy` is set while an import is running: Reload
/// and dragging are off until it ends. `order_changed` notes that the order
/// shown is not the one the caches were built in.
pub fn show(
    ui: &mut egui::Ui,
    minecraft_jar: Option<&Path>,
    mods: &mut Vec<PathBuf>,
    busy: bool,
    order_changed: bool,
) -> Option<ModsAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        let reload = ui
            .add_enabled(
                !busy && minecraft_jar.is_some(),
                egui::Button::new("Reload"),
            )
            .on_hover_text("Rebuild the blocks from the Minecraft jar and every mod, in load order")
            .on_disabled_hover_text(if busy {
                "Wait for the import to finish"
            } else {
                "Use File > Set Minecraft Jar first"
            });
        if reload.clicked() {
            action = Some(ModsAction::Reload);
        }
        if busy {
            ui.spinner();
        }
    });
    if order_changed {
        ui.colored_label(ui.visuals().warn_fg_color, "Reload to apply the new order.");
    }
    ui.add_space(4.0);
    ui.separator();

    match minecraft_jar {
        Some(jar) => {
            ui.label(format!("Minecraft: {}", jar_name(jar)))
                .on_hover_ui(|ui| jar_tooltip(ui, jar));
        }
        None => {
            ui.weak("Minecraft jar not set");
        }
    }
    if mods.is_empty() {
        ui.add_space(8.0);
        ui.label("No mods.");
        ui.label("Use File > Import Mod to add one.");
        return action;
    }

    let mut moved = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        // Rows touch, so a drop always lands on one.
        ui.spacing_mut().item_spacing.y = 0.0;
        for (index, path) in mods.iter().enumerate() {
            let label = || {
                egui::Label::new(format!("{}. {}", index + 1, jar_name(path)))
                    .truncate()
                    .selectable(false)
            };
            if busy {
                ui.add(label()).on_hover_ui(|ui| jar_tooltip(ui, path));
                continue;
            }
            let row = ui
                .dnd_drag_source(egui::Id::new(("mod_load_order", index)), index, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.add(label());
                })
                .response
                .on_hover_ui(|ui| jar_tooltip(ui, path));
            let Some(pointer) = ui.input(|input| input.pointer.interact_pos()) else {
                continue;
            };
            if row.dnd_hover_payload::<usize>().is_some() {
                // The mod goes above this row, or below it when the pointer
                // is in the row's lower half.
                let below = pointer.y > row.rect.center().y;
                let y = if below {
                    row.rect.bottom()
                } else {
                    row.rect.top()
                };
                ui.painter()
                    .hline(row.rect.x_range(), y, ui.visuals().selection.stroke);
                if let Some(from) = row.dnd_release_payload::<usize>() {
                    moved = Some((*from, index + usize::from(below)));
                }
            }
        }
    });
    if let Some((from, slot)) = moved
        && move_entry(mods, from, slot)
    {
        action = Some(ModsAction::Reordered);
    }
    action
}

/// The tooltip of a jar's row: the namespaces it holds assets for, then its
/// path on the line below. The namespaces are read from the jar the first
/// time it is hovered, and kept for the session.
fn jar_tooltip(ui: &mut egui::Ui, path: &Path) {
    let id = egui::Id::new(("jar_namespaces", path));
    let namespaces = ui.data(|data| data.get_temp::<String>(id)).unwrap_or_else(|| {
        let namespaces = match crate::import::jar::namespaces(path) {
            Ok(found) if found.is_empty() => "No namespaces".to_owned(),
            Ok(found) => found.join(", "),
            Err(err) => {
                log::warn!("could not read namespaces of {}: {err}", path.display());
                "Namespace unknown".to_owned()
            }
        };
        ui.data_mut(|data| data.insert_temp(id, namespaces.clone()));
        namespaces
    });
    ui.label(format!("{namespaces}\n{}", path.display()));
}

/// The name a jar is listed by: its file name without `.jar`.
fn jar_name(path: &Path) -> String {
    path.file_stem().map_or_else(
        || path.display().to_string(),
        |stem| stem.to_string_lossy().into_owned(),
    )
}

/// Moves the entry at `from` to `slot`, an index in `0..=list.len()` naming
/// the gap before that entry (or the end) as the list is before the move.
/// Returns whether the order changed.
fn move_entry<T>(list: &mut Vec<T>, from: usize, slot: usize) -> bool {
    if from >= list.len() || slot > list.len() {
        return false;
    }
    // Taking the entry out closes its gap, shifting the later gaps up.
    let to = if slot > from { slot - 1 } else { slot };
    if to == from {
        return false;
    }
    let entry = list.remove(from);
    list.insert(to, entry);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(from: usize, slot: usize) -> (Vec<char>, bool) {
        let mut list = vec!['a', 'b', 'c', 'd'];
        let changed = move_entry(&mut list, from, slot);
        (list, changed)
    }

    #[test]
    fn an_entry_moves_up_to_the_gap_it_is_dropped_in() {
        assert_eq!(moved(2, 0), (vec!['c', 'a', 'b', 'd'], true));
        assert_eq!(moved(3, 1), (vec!['a', 'd', 'b', 'c'], true));
    }

    #[test]
    fn an_entry_moves_down_to_the_gap_it_is_dropped_in() {
        assert_eq!(moved(0, 2), (vec!['b', 'a', 'c', 'd'], true));
        assert_eq!(moved(1, 4), (vec!['a', 'c', 'd', 'b'], true));
    }

    #[test]
    fn dropping_an_entry_beside_itself_changes_nothing() {
        let unchanged = (vec!['a', 'b', 'c', 'd'], false);
        assert_eq!(moved(1, 1), unchanged);
        assert_eq!(moved(1, 2), unchanged);
        assert_eq!(moved(4, 0), unchanged);
        assert_eq!(moved(0, 5), unchanged);
    }
}
