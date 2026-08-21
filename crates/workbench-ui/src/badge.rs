use crate::Theme;
use egui::{Color32, RichText, Ui};

#[derive(Clone, Copy, Debug, Default)]
pub enum BadgeKind {
    #[default]
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
    Info,
    Stale,
}

pub struct Badge<'a> {
    text: &'a str,
    kind: BadgeKind,
}

impl<'a> Badge<'a> {
    #[must_use]
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            kind: BadgeKind::Neutral,
        }
    }
    #[must_use]
    pub fn kind(mut self, kind: BadgeKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn show(self, ui: &mut Ui, theme: &Theme) -> egui::Response {
        let color = match self.kind {
            BadgeKind::Neutral => theme.tokens.text_muted,
            BadgeKind::Accent => theme.tokens.accent,
            BadgeKind::Success => theme.tokens.success,
            BadgeKind::Warning => theme.tokens.warning,
            BadgeKind::Danger => theme.tokens.danger,
            BadgeKind::Info => theme.tokens.info,
            BadgeKind::Stale => theme.tokens.stale,
        };
        ui.label(
            RichText::new(self.text)
                .small()
                .color(contrast_text(color))
                .background_color(color),
        )
    }
}

fn contrast_text(color: Color32) -> Color32 {
    let luminance = 0.2126 * f32::from(color.r())
        + 0.7152 * f32::from(color.g())
        + 0.0722 * f32::from(color.b());
    if luminance > 150.0 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}
