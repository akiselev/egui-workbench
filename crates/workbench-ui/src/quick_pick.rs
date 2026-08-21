use egui::{Key, RichText, ScrollArea, TextEdit, Ui};
use nucleo_matcher::{
    Config, Matcher,
    pattern::{CaseMatching, Normalization, Pattern},
};

#[derive(Clone, Debug)]
pub struct QuickPickItem<T> {
    pub value: T,
    pub label: String,
    pub detail: String,
    pub category: String,
    pub icon: Option<String>,
    pub disabled: bool,
}

impl<T> QuickPickItem<T> {
    #[must_use]
    pub fn new(value: T, label: impl Into<String>) -> Self {
        Self {
            value,
            label: label.into(),
            detail: String::new(),
            category: String::new(),
            icon: None,
            disabled: false,
        }
    }
    #[must_use]
    pub fn detail(mut self, value: impl Into<String>) -> Self {
        self.detail = value.into();
        self
    }
    #[must_use]
    pub fn category(mut self, value: impl Into<String>) -> Self {
        self.category = value.into();
        self
    }
    #[must_use]
    pub fn icon(mut self, value: impl Into<String>) -> Self {
        self.icon = Some(value.into());
        self
    }
    #[must_use]
    pub fn disabled(mut self, value: bool) -> Self {
        self.disabled = value;
        self
    }
}

#[derive(Clone, Debug, Default)]
pub struct QuickPickState {
    pub query: String,
    pub selected: usize,
    pub request_focus: bool,
}

pub struct QuickPick<T> {
    pub placeholder: String,
    pub items: Vec<QuickPickItem<T>>,
    pub max_height: f32,
}

impl<T: Clone> QuickPick<T> {
    #[must_use]
    pub fn new(items: Vec<QuickPickItem<T>>) -> Self {
        Self {
            placeholder: "Type to filter…".into(),
            items,
            max_height: 360.0,
        }
    }
    #[must_use]
    pub fn placeholder(mut self, value: impl Into<String>) -> Self {
        self.placeholder = value.into();
        self
    }

    pub fn show(&self, ui: &mut Ui, state: &mut QuickPickState) -> Option<T> {
        let response = ui.add(
            TextEdit::singleline(&mut state.query)
                .hint_text(&self.placeholder)
                .desired_width(f32::INFINITY),
        );
        if state.request_focus {
            response.request_focus();
            state.request_focus = false;
        }

        let visible = self.filtered_indices(&state.query);
        if visible.is_empty() {
            state.selected = 0;
            ui.label(RichText::new("No matching items").weak());
            return None;
        }
        state.selected = state.selected.min(visible.len() - 1);

        if ui.input(|i| i.key_pressed(Key::ArrowDown)) {
            state.selected = (state.selected + 1).min(visible.len() - 1);
        }
        if ui.input(|i| i.key_pressed(Key::ArrowUp)) {
            state.selected = state.selected.saturating_sub(1);
        }
        let accept = ui.input(|i| i.key_pressed(Key::Enter));

        let mut picked = None;
        ScrollArea::vertical()
            .max_height(self.max_height)
            .show(ui, |ui| {
                for (visible_index, item_index) in visible.iter().copied().enumerate() {
                    let item = &self.items[item_index];
                    let selected = visible_index == state.selected;
                    let mut label = String::new();
                    if let Some(icon) = &item.icon {
                        label.push_str(icon);
                        label.push(' ');
                    }
                    label.push_str(&item.label);
                    let response = ui
                        .add_enabled_ui(!item.disabled, |ui| ui.selectable_label(selected, label))
                        .inner;
                    if !item.detail.is_empty() {
                        response.clone().on_hover_text(&item.detail);
                    }
                    if response.hovered() {
                        state.selected = visible_index;
                    }
                    if response.clicked() {
                        picked = Some(item.value.clone());
                    }
                }
            });

        if accept {
            let item = &self.items[visible[state.selected]];
            if !item.disabled {
                picked = Some(item.value.clone());
            }
        }
        picked
    }

    fn filtered_indices(&self, query: &str) -> Vec<usize> {
        if query.trim().is_empty() {
            return (0..self.items.len()).collect();
        }
        let labels: Vec<&str> = self.items.iter().map(|item| item.label.as_str()).collect();
        let mut matcher = Matcher::new(Config::DEFAULT);
        let pattern = Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart);
        let matched_labels = pattern.match_list(labels.iter().copied(), &mut matcher);
        let mut used = vec![false; self.items.len()];
        let mut out = Vec::with_capacity(matched_labels.len());
        for (label, _) in matched_labels {
            if let Some((index, _)) = self
                .items
                .iter()
                .enumerate()
                .find(|(i, item)| !used[*i] && item.label == label)
            {
                used[index] = true;
                out.push(index);
            }
        }
        out
    }
}
