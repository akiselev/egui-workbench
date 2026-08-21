use egui::{Grid, Ui};

pub struct PropertyGrid<'a> {
    id: &'a str,
    min_label_width: f32,
}

impl<'a> PropertyGrid<'a> {
    #[must_use]
    pub fn new(id: &'a str) -> Self {
        Self {
            id,
            min_label_width: 100.0,
        }
    }
    #[must_use]
    pub fn min_label_width(mut self, value: f32) -> Self {
        self.min_label_width = value;
        self
    }

    pub fn show(self, ui: &mut Ui, add_rows: impl FnOnce(&mut PropertyGridUi<'_>)) {
        Grid::new(self.id)
            .num_columns(2)
            .striped(false)
            .show(ui, |ui| {
                let mut grid = PropertyGridUi {
                    ui,
                    min_label_width: self.min_label_width,
                };
                add_rows(&mut grid);
            });
    }
}

pub struct PropertyGridUi<'a> {
    ui: &'a mut Ui,
    min_label_width: f32,
}

impl PropertyGridUi<'_> {
    pub fn row(&mut self, label: impl Into<String>, value: impl Into<String>) {
        self.ui
            .add_sized([self.min_label_width, 18.0], egui::Label::new(label.into()));
        self.ui.label(value.into());
        self.ui.end_row();
    }

    pub fn custom(&mut self, label: impl Into<String>, add: impl FnOnce(&mut Ui)) {
        self.ui
            .add_sized([self.min_label_width, 18.0], egui::Label::new(label.into()));
        add(self.ui);
        self.ui.end_row();
    }
}
