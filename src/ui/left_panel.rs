use eframe::egui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// Places the current block, as it is, against the hit face.
    Place,
    /// Places like [`Tool::Place`], with `facing` set to the hit face.
    Extend,
    /// Turns the clicked block about the axis through the hit face.
    Rotate,
    /// Changes the clicked block to its next variant.
    Variant,
    /// Moves the clicked block, and the row of blocks behind it, one cell
    /// away from the hit face.
    Push,
    /// Places a mirror image of the clicked block, across the hit face, in
    /// the cell outside it.
    Flip,
    /// Copies the clicked block into the cell outside the hit face.
    Duplicate,
    /// Fills a flat rectangle with the current block: one click sets a
    /// corner, a second sets the opposite corner and places it.
    Square,
    /// Fills a flat oval with the current block: set out like
    /// [`Tool::Square`], it is the oval inscribed in that rectangle.
    Oval,
    /// Fills a cuboid with the current block: two clicks set out its base
    /// like [`Tool::Square`], a third sets its height and places it.
    Cube,
    /// Fills an ellipsoid with the current block: set out like
    /// [`Tool::Cube`], it is the ellipsoid inscribed in that cuboid.
    Ellipsoid,
    /// Selects the clicked block; with Ctrl held, adds it to the selection.
    /// Ctrl+T moves the selected blocks by an offset typed into a modal.
    /// Ctrl+F places a mirror image of them beside them, along the axis and
    /// at the offset chosen in a modal.
    /// After Ctrl+H, J, K or L it sets out one shape as the Square, Oval,
    /// Cube or Ellipsoid tool does and adds the blocks in it.
    Select,
}

impl Tool {
    pub const ALL: [Tool; 12] = [
        Tool::Place,
        Tool::Extend,
        Tool::Rotate,
        Tool::Variant,
        Tool::Push,
        Tool::Flip,
        Tool::Duplicate,
        Tool::Square,
        Tool::Oval,
        Tool::Cube,
        Tool::Ellipsoid,
        Tool::Select,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Place => "Place",
            Tool::Extend => "Extend",
            Tool::Rotate => "Rotate",
            Tool::Variant => "Variant",
            Tool::Push => "Push",
            Tool::Flip => "Flip",
            Tool::Duplicate => "Duplicate",
            Tool::Square => "Square",
            Tool::Oval => "Oval",
            Tool::Cube => "Cube",
            Tool::Ellipsoid => "Ellipsoid",
            Tool::Select => "Select",
        }
    }

    /// Short glyph shown on the square tool button.
    fn glyph(self) -> &'static str {
        match self {
            Tool::Place => "P",
            Tool::Extend => "E",
            Tool::Rotate => "R",
            Tool::Variant => "V",
            Tool::Push => "T",
            Tool::Flip => "F",
            Tool::Duplicate => "G",
            Tool::Square => "H",
            Tool::Oval => "J",
            Tool::Cube => "K",
            Tool::Ellipsoid => "L",
            Tool::Select => "Y",
        }
    }

    /// Whether the tool fills an area set out with several clicks.
    pub fn fills_area(self) -> bool {
        matches!(
            self,
            Tool::Square | Tool::Oval | Tool::Cube | Tool::Ellipsoid
        )
    }

    /// Whether the area the tool fills has a height, set with a third click.
    pub fn fills_volume(self) -> bool {
        matches!(self, Tool::Cube | Tool::Ellipsoid)
    }

    /// Whether the tool fills the round shape inscribed in the box it sets
    /// out, not the whole box.
    pub fn fills_round(self) -> bool {
        matches!(self, Tool::Oval | Tool::Ellipsoid)
    }

    /// Whether the tool acts on existing blocks only, so ignores the ground.
    pub fn targets_blocks_only(self) -> bool {
        matches!(
            self,
            Tool::Rotate
                | Tool::Variant
                | Tool::Push
                | Tool::Flip
                | Tool::Duplicate
                | Tool::Select
        )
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
