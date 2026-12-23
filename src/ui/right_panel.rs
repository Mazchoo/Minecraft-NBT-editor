use eframe::egui;

use crate::resource_id::{display_name, split};

/// What the right panel lists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RightView {
    /// The block picker.
    #[default]
    Blocks,
    /// The jars the blocks are imported from, in load order.
    Mods,
}

/// The headings at the top of the right panel, which switch between its
/// views.
pub fn view_switch(ui: &mut egui::Ui, view: &mut RightView) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        for (value, title) in [(RightView::Blocks, "Blocks"), (RightView::Mods, "Mods")] {
            ui.selectable_value(view, value, egui::RichText::new(title).heading());
        }
    });
    ui.add_space(4.0);
}

/// The block picker. `blocks` and `selected_block` are block ids. A block is
/// listed by its id without the namespace, and hovering it shows the whole
/// id. It is searched for by its id without the namespace when that is
/// `minecraft`, and by its whole id otherwise, so a search for a mod's
/// namespace finds that mod's blocks.
pub fn show(
    ui: &mut egui::Ui,
    search_text: &mut String,
    selected_block: &mut Option<String>,
    blocks: &[String],
) {
    ui.add(
        egui::TextEdit::singleline(search_text)
            .hint_text("Search blocks...")
            .desired_width(f32::INFINITY),
    );
    ui.add_space(4.0);
    ui.separator();

    if blocks.is_empty() {
        ui.add_space(8.0);
        ui.label("No cached models.");
        ui.label("Use File > Set Minecraft Jar to import.");
        return;
    }

    let query = search_text.to_lowercase();
    let filtered: Vec<&str> = blocks
        .iter()
        .map(String::as_str)
        .filter(|block| query.is_empty() || display_name(block).to_lowercase().contains(&query))
        .collect();

    if filtered.is_empty() {
        ui.add_space(8.0);
        ui.label("No matching blocks.");
        return;
    }

    let row_height = ui
        .spacing()
        .interact_size
        .y
        .max(ui.text_style_height(&egui::TextStyle::Body));
    egui::ScrollArea::vertical().show_rows(ui, row_height, filtered.len(), |ui, row_range| {
        ui.set_min_width(ui.available_width());
        for row in row_range {
            let block = filtered[row];
            let selected = selected_block.as_deref() == Some(block);
            let (_, name) = split(block);
            let row = ui.selectable_label(selected, name).on_hover_text(block);
            if row.clicked() {
                *selected_block = Some(block.to_owned());
            }
        }
    });
}
