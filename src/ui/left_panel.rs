use eframe::egui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Place,
    /// Places like [`Tool::Place`], with `facing` set to the hit face.
    Extend,
    /// Turns the clicked block about the axis through the hit face.
    Rotate,
}

impl Tool {
    pub const ALL: [Tool; 3] = [Tool::Place, Tool::Extend, Tool::Rotate];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Place => "Place",
            Tool::Extend => "Extend",
            Tool::Rotate => "Rotate",
        }
    }

    /// Short glyph shown on the square tool button.
    fn glyph(self) -> &'static str {
        match self {
            Tool::Place => "P",
            Tool::Extend => "E",
            Tool::Rotate => "R",
        }
    }
}

pub fn show(ui: &mut egui::Ui, active_tool: &mut Tool) {
    ui.add_space(4.0);
    ui.vertical_centered(|ui| {
        for tool in Tool::ALL {
            let selected = *active_tool == tool;
            let button = egui::Button::new(tool.glyph())
                .min_size(egui::vec2(40.0, 40.0))
                .selected(selected);
            if ui.add(button).on_hover_text(tool.name()).clicked() {
                *active_tool = tool;
            }
            ui.add_space(2.0);
        }
    });
}
