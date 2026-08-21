use egui::{Color32, Context, CornerRadius, Stroke, Vec2, Visuals};
use egui_workbench_core::ThemeId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeKind {
    Dark,
    Light,
    HighContrastDark,
    HighContrastLight,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ThemeTokens {
    pub background: Color32,
    pub surface: Color32,
    pub surface_raised: Color32,
    pub sidebar: Color32,
    pub panel: Color32,
    pub border: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub info: Color32,
    pub stale: Color32,
    pub selection: Color32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ThemeMetrics {
    pub density: f32,
    pub corner_radius: u8,
    pub row_height: f32,
    pub activity_bar_width: f32,
    pub status_bar_height: f32,
    pub title_bar_height: f32,
}

impl Default for ThemeMetrics {
    fn default() -> Self {
        Self {
            density: 1.0,
            corner_radius: 4,
            row_height: 26.0,
            activity_bar_width: 48.0,
            status_bar_height: 24.0,
            title_bar_height: 36.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Theme {
    pub id: ThemeId,
    pub name: String,
    pub kind: ThemeKind,
    pub tokens: ThemeTokens,
    pub metrics: ThemeMetrics,
}

impl Theme {
    #[must_use]
    pub fn workbench_dark() -> Self {
        Self {
            id: ThemeId::from("workbench-dark"),
            name: "Workbench Dark".into(),
            kind: ThemeKind::Dark,
            tokens: ThemeTokens {
                background: Color32::from_rgb(24, 25, 28),
                surface: Color32::from_rgb(30, 31, 35),
                surface_raised: Color32::from_rgb(38, 40, 45),
                sidebar: Color32::from_rgb(27, 28, 32),
                panel: Color32::from_rgb(25, 26, 30),
                border: Color32::from_rgb(55, 57, 64),
                text: Color32::from_rgb(224, 226, 231),
                text_muted: Color32::from_rgb(145, 149, 158),
                accent: Color32::from_rgb(86, 156, 214),
                success: Color32::from_rgb(92, 184, 92),
                warning: Color32::from_rgb(224, 169, 61),
                danger: Color32::from_rgb(224, 92, 92),
                info: Color32::from_rgb(86, 156, 214),
                stale: Color32::from_rgb(230, 126, 34),
                selection: Color32::from_rgb(38, 79, 120),
            },
            metrics: ThemeMetrics::default(),
        }
    }

    #[must_use]
    pub fn workbench_light() -> Self {
        Self {
            id: ThemeId::from("workbench-light"),
            name: "Workbench Light".into(),
            kind: ThemeKind::Light,
            tokens: ThemeTokens {
                background: Color32::from_rgb(245, 246, 248),
                surface: Color32::WHITE,
                surface_raised: Color32::from_rgb(250, 250, 251),
                sidebar: Color32::from_rgb(238, 239, 242),
                panel: Color32::from_rgb(245, 246, 248),
                border: Color32::from_rgb(205, 208, 214),
                text: Color32::from_rgb(35, 37, 42),
                text_muted: Color32::from_rgb(96, 100, 108),
                accent: Color32::from_rgb(0, 102, 184),
                success: Color32::from_rgb(42, 135, 65),
                warning: Color32::from_rgb(174, 111, 0),
                danger: Color32::from_rgb(190, 54, 54),
                info: Color32::from_rgb(0, 102, 184),
                stale: Color32::from_rgb(190, 95, 0),
                selection: Color32::from_rgb(210, 231, 248),
            },
            metrics: ThemeMetrics::default(),
        }
    }

    #[must_use]
    pub fn high_contrast_dark() -> Self {
        let mut theme = Self::workbench_dark();
        theme.id = ThemeId::from("workbench-high-contrast-dark");
        theme.name = "High Contrast Dark".into();
        theme.kind = ThemeKind::HighContrastDark;
        theme.tokens.background = Color32::BLACK;
        theme.tokens.surface = Color32::BLACK;
        theme.tokens.sidebar = Color32::BLACK;
        theme.tokens.panel = Color32::BLACK;
        theme.tokens.border = Color32::WHITE;
        theme
    }

    #[must_use]
    pub fn high_contrast_light() -> Self {
        let mut theme = Self::workbench_light();
        theme.id = ThemeId::from("workbench-high-contrast-light");
        theme.name = "High Contrast Light".into();
        theme.kind = ThemeKind::HighContrastLight;
        theme.tokens.background = Color32::WHITE;
        theme.tokens.surface = Color32::WHITE;
        theme.tokens.sidebar = Color32::WHITE;
        theme.tokens.panel = Color32::WHITE;
        theme.tokens.border = Color32::BLACK;
        theme
    }

    pub fn apply(&self, ctx: &Context) {
        let mut visuals = if matches!(self.kind, ThemeKind::Dark | ThemeKind::HighContrastDark) {
            Visuals::dark()
        } else {
            Visuals::light()
        };

        visuals.panel_fill = self.tokens.surface;
        visuals.window_fill = self.tokens.surface_raised;
        visuals.extreme_bg_color = self.tokens.background;
        visuals.faint_bg_color = self.tokens.surface;
        visuals.selection.bg_fill = self.tokens.selection;
        visuals.selection.stroke = Stroke::new(1.0, self.tokens.accent);
        visuals.hyperlink_color = self.tokens.accent;
        visuals.error_fg_color = self.tokens.danger;
        visuals.warn_fg_color = self.tokens.warning;
        visuals.widgets.noninteractive.fg_stroke.color = self.tokens.text;
        visuals.widgets.inactive.fg_stroke.color = self.tokens.text;
        visuals.widgets.hovered.fg_stroke.color = self.tokens.text;
        visuals.widgets.active.fg_stroke.color = self.tokens.text;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, self.tokens.border);
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, self.tokens.border);
        let radius = CornerRadius::same(self.metrics.corner_radius);
        visuals.widgets.noninteractive.corner_radius = radius;
        visuals.widgets.inactive.corner_radius = radius;
        visuals.widgets.hovered.corner_radius = radius;
        visuals.widgets.active.corner_radius = radius;
        visuals.widgets.open.corner_radius = radius;
        ctx.set_visuals(visuals);

        let mut style = (*ctx.global_style()).clone();
        style.spacing.item_spacing = Vec2::splat(6.0 * self.metrics.density);
        style.spacing.button_padding = Vec2::new(8.0, 4.0) * self.metrics.density;
        style.spacing.interact_size.y = self.metrics.row_height * self.metrics.density;
        ctx.set_global_style(style);
    }
}

#[derive(Clone, Debug)]
pub struct ThemeCatalog {
    themes: Vec<Theme>,
    active: ThemeId,
}

impl Default for ThemeCatalog {
    fn default() -> Self {
        let themes = vec![
            Theme::workbench_dark(),
            Theme::workbench_light(),
            Theme::high_contrast_dark(),
            Theme::high_contrast_light(),
        ];
        Self {
            active: themes[0].id.clone(),
            themes,
        }
    }
}

impl ThemeCatalog {
    pub fn add(&mut self, theme: Theme) {
        if let Some(existing) = self.themes.iter_mut().find(|t| t.id == theme.id) {
            *existing = theme;
        } else {
            self.themes.push(theme);
        }
    }
    pub fn select(&mut self, id: &ThemeId) -> bool {
        if self.themes.iter().any(|theme| &theme.id == id) {
            self.active = id.clone();
            true
        } else {
            false
        }
    }
    #[must_use]
    pub fn active(&self) -> &Theme {
        self.themes
            .iter()
            .find(|t| t.id == self.active)
            .unwrap_or(&self.themes[0])
    }
    #[must_use]
    pub fn active_id(&self) -> &ThemeId {
        &self.active
    }
    pub fn iter(&self) -> impl Iterator<Item = &Theme> {
        self.themes.iter()
    }
}
