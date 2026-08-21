use egui::{Align, Layout, RichText, Ui};

pub struct EmptyState<'a> {
    pub title: &'a str,
    pub description: &'a str,
    pub icon: Option<&'a str>,
}

impl<'a> EmptyState<'a> {
    #[must_use]
    pub fn new(title: &'a str, description: &'a str) -> Self {
        Self {
            title,
            description,
            icon: None,
        }
    }
    #[must_use]
    pub fn icon(mut self, icon: &'a str) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn show(self, ui: &mut Ui) {
        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            ui.add_space(24.0);
            if let Some(icon) = self.icon {
                ui.label(RichText::new(icon).size(28.0));
            }
            ui.label(RichText::new(self.title).strong().size(16.0));
            ui.label(RichText::new(self.description).weak());
            ui.add_space(24.0);
        });
    }
}
