use egui::{Button, Response, RichText, Ui};
use egui_workbench_core::ActionDescriptor;

pub struct ActionButton<'a> {
    action: &'a ActionDescriptor,
    enabled: bool,
    show_icon: bool,
    show_title: bool,
}

impl<'a> ActionButton<'a> {
    #[must_use]
    pub fn new(action: &'a ActionDescriptor) -> Self {
        Self {
            action,
            enabled: true,
            show_icon: true,
            show_title: true,
        }
    }
    #[must_use]
    pub fn enabled(mut self, value: bool) -> Self {
        self.enabled = value;
        self
    }
    #[must_use]
    pub fn icon_only(mut self) -> Self {
        self.show_title = false;
        self
    }
    #[must_use]
    pub fn text_only(mut self) -> Self {
        self.show_icon = false;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let mut label = String::new();
        if self.show_icon {
            if let Some(icon) = &self.action.metadata.icon {
                label.push_str(icon);
                if self.show_title {
                    label.push(' ');
                }
            }
        }
        if self.show_title {
            label.push_str(&self.action.metadata.title);
        }
        let response = ui.add_enabled(self.enabled, Button::new(RichText::new(label)));
        if self.action.metadata.description.is_empty() {
            response
        } else {
            response.on_hover_text(&self.action.metadata.description)
        }
    }
}
