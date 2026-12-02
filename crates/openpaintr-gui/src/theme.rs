use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, Painter, Rect, Stroke, Vec2};
use serde::{Deserialize, Serialize};

use super::glass::{self, Material};

pub const CARD_CORNER_RADIUS: u8 = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

impl Theme {
    pub fn apply(self, ctx: &egui::Context) {
        ctx.set_theme(match self {
            Self::Light => egui::Theme::Light,
            Self::Dark => egui::Theme::Dark,
        });
        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = Vec2::splat(6.0);
        style.spacing.button_padding = Vec2::new(8.0, 4.0);
        style.spacing.interact_size = Vec2::new(26.0, 24.0);

        let mut visuals = match self {
            Self::Light => egui::Visuals::light(),
            Self::Dark => egui::Visuals::dark(),
        };
        let (panel, field, active, hover, border) = (
            self.workspace(),
            match self {
                Self::Light => rgb(233, 235, 247),
                Self::Dark => rgb(40, 43, 60),
            },
            self.pill_active_fill(),
            match self {
                Self::Light => rgb(226, 228, 244),
                Self::Dark => rgb(52, 55, 76),
            },
            self.border_color(),
        );
        let fg = self.text_primary();
        let active_fg = self.pill_active_fg();
        let accent = self.accent();

        let material = Material::of(self);
        visuals.panel_fill = panel;
        visuals.window_fill = material.fill(glass::CHROME_OPACITY);
        visuals.extreme_bg_color = match self {
            Self::Light => rgb(255, 255, 255),
            Self::Dark => rgb(18, 20, 29),
        };
        visuals.faint_bg_color = match self {
            Self::Light => rgb(238, 239, 249),
            Self::Dark => rgb(36, 39, 54),
        };
        visuals.window_stroke = Stroke::new(1.0_f32, material.border);
        visuals.window_corner_radius = CornerRadius::same(glass::DIALOG_RADIUS);
        visuals.window_shadow = material.shadow;
        visuals.menu_corner_radius = CornerRadius::same(glass::MENU_RADIUS);
        visuals.override_text_color = Some(fg);
        visuals.selection.bg_fill = active;
        visuals.selection.stroke = Stroke::new(1.0_f32, accent);

        set_widget_state(
            &mut visuals.widgets.noninteractive,
            panel,
            Stroke::new(1.0_f32, border),
            Some(fg),
            None,
        );
        for (state, bg, stroke, text_fg) in [
            (&mut visuals.widgets.inactive, field, Stroke::NONE, fg),
            (&mut visuals.widgets.hovered, hover, Stroke::NONE, fg),
            (
                &mut visuals.widgets.active,
                active,
                Stroke::new(1.0_f32, accent),
                active_fg,
            ),
            (&mut visuals.widgets.open, active, Stroke::NONE, active_fg),
        ] {
            set_widget_state(state, bg, stroke, Some(text_fg), Some(5));
        }

        visuals.popup_shadow = material.shadow;

        style.visuals = visuals;
        ctx.set_style(style);
    }

    pub fn menu_bar_style(style: &mut egui::Style) {
        let dark = style.visuals.dark_mode;
        let hover = if dark {
            rgb(48, 51, 72)
        } else {
            rgb(220, 221, 240)
        };
        let open = if dark {
            rgb(64, 59, 108)
        } else {
            rgb(213, 210, 242)
        };
        style.spacing.item_spacing = Vec2::new(2.0, 0.0);
        style.spacing.button_padding = Vec2::new(8.0, 3.0);
        style_menu_widgets(&mut style.visuals.widgets, hover, open, 4);
    }

    pub fn menu_popup_style(style: &mut egui::Style) {
        let dark = style.visuals.dark_mode;
        let theme = if dark { Self::Dark } else { Self::Light };
        let material = Material::of(theme);
        let hover = if dark {
            rgb(62, 58, 102)
        } else {
            rgb(232, 229, 250)
        };
        style.spacing.button_padding = Vec2::new(10.0, 4.0);
        style.spacing.item_spacing = Vec2::new(6.0, 2.0);
        style.visuals.menu_corner_radius = CornerRadius::same(glass::MENU_RADIUS);
        style.visuals.window_corner_radius = CornerRadius::same(glass::MENU_RADIUS);
        style.visuals.window_fill = material.fill(glass::CHROME_OPACITY);
        style.visuals.window_stroke = Stroke::new(1.0_f32, material.border);
        style.visuals.popup_shadow = material.shadow;
        style_menu_widgets(&mut style.visuals.widgets, hover, hover, 6);
    }

    pub fn workspace(self) -> Color32 {
        match self {
            Self::Light => rgb(232, 232, 243),
            Self::Dark => rgb(17, 16, 30),
        }
    }

    /// The window's background: a deep, slightly tinted gradient that the
    /// glass bars and panels float over, never a flat gray.
    pub fn paint_workspace(self, painter: &Painter, rect: Rect, radius: f32) {
        let (top_left, top_right, bottom_right, bottom_left) = match self {
            Self::Light => (
                rgb(238, 236, 250),
                rgb(228, 232, 246),
                rgb(222, 224, 240),
                rgb(232, 226, 246),
            ),
            Self::Dark => (
                rgb(27, 22, 52),
                rgb(17, 18, 36),
                rgb(12, 12, 24),
                rgb(22, 16, 42),
            ),
        };
        let outline = glass::Silhouette::rect(rect, radius).outline();
        let mix = |a: Color32, b: Color32, t: f32| {
            let channel = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t) as u8;
            rgb(
                channel(a.r(), b.r()),
                channel(a.g(), b.g()),
                channel(a.b(), b.b()),
            )
        };
        let mut mesh = egui::Mesh::default();
        for &pos in &outline {
            let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
            let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
            let color = mix(
                mix(top_left, top_right, u),
                mix(bottom_left, bottom_right, u),
                v,
            );
            mesh.colored_vertex(pos, color);
        }
        for [a, b, c] in glass::triangulate(&outline) {
            mesh.add_triangle(a, b, c);
        }
        painter.add(mesh);
    }

    pub fn status_fill(self) -> Color32 {
        match self {
            Self::Light => rgb(236, 237, 248),
            Self::Dark => rgb(27, 29, 42),
        }
    }

    pub fn accent(self) -> Color32 {
        match self {
            Self::Light => rgb(103, 75, 195),
            Self::Dark => rgb(154, 134, 242),
        }
    }

    /// The fill of a dialog's main button, under white text.
    pub fn primary_fill(self) -> Color32 {
        match self {
            Self::Light => rgb(103, 75, 195),
            Self::Dark => rgb(112, 84, 230),
        }
    }

    pub fn error(self) -> Color32 {
        match self {
            Self::Light => rgb(180, 35, 45),
            Self::Dark => rgb(255, 135, 135),
        }
    }

    pub fn border_color(self) -> Color32 {
        match self {
            Self::Light => rgb(218, 220, 238),
            Self::Dark => rgb(56, 60, 84),
        }
    }

    pub fn card_fill(self) -> Color32 {
        match self {
            Self::Light => rgb(255, 255, 255),
            Self::Dark => rgb(34, 37, 52),
        }
    }

    pub fn pill_active_fill(self) -> Color32 {
        match self {
            Self::Light => rgb(221, 217, 248),
            Self::Dark => rgb(68, 62, 114),
        }
    }

    pub fn pill_active_fg(self) -> Color32 {
        match self {
            Self::Light => rgb(75, 66, 152),
            Self::Dark => rgb(230, 227, 255),
        }
    }

    pub fn hover_fill(self) -> Color32 {
        match self {
            Self::Light => rgb(228, 229, 244),
            Self::Dark => rgb(48, 51, 72),
        }
    }

    pub fn text_primary(self) -> Color32 {
        match self {
            Self::Light => rgb(30, 34, 51),
            Self::Dark => rgb(230, 232, 246),
        }
    }

    pub fn text_muted(self) -> Color32 {
        match self {
            Self::Light => rgb(104, 108, 128),
            Self::Dark => rgb(150, 156, 182),
        }
    }

    pub fn muted_label(self, text: impl Into<String>) -> egui::RichText {
        egui::RichText::new(text)
            .size(12.0)
            .color(self.text_muted())
    }

    pub fn section_label(self, text: impl Into<String>) -> egui::RichText {
        egui::RichText::new(text)
            .strong()
            .size(12.5)
            .color(self.text_primary())
    }

    pub fn pill_frame(self, active: bool, corner_radius: u8, margin: Margin) -> Frame {
        Frame::new()
            .fill(if active {
                self.pill_active_fill()
            } else {
                Color32::TRANSPARENT
            })
            .corner_radius(corner_radius)
            .inner_margin(margin)
    }

    /// A card drawn on a glass panel: a header with `title` and, at its
    /// right, `header_right`, a faint divider, and `body`.
    pub fn glass_card(
        self,
        ui: &mut egui::Ui,
        title: &str,
        header_right: impl FnOnce(&mut egui::Ui),
        body: impl FnOnce(&mut egui::Ui),
    ) -> egui::Response {
        let card_width = ui.available_width();
        Frame::new()
            .show(ui, |ui| {
                ui.set_min_width(card_width);
                ui.set_max_width(card_width);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                Frame::new()
                    .inner_margin(Margin {
                        left: 8,
                        right: 2,
                        top: 4,
                        bottom: 6,
                    })
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(title)
                                    .strong()
                                    .size(13.5)
                                    .color(self.text_primary()),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                header_right,
                            );
                        });
                    });
                let line = ui
                    .allocate_exact_size(Vec2::new(ui.available_width(), 1.0), egui::Sense::hover())
                    .0;
                ui.painter().line_segment(
                    [line.left_center(), line.right_center()],
                    Stroke::new(1.0_f32, Material::of(self).border),
                );
                Frame::new()
                    .inner_margin(Margin::symmetric(4, 8))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(6.0);
                        body(ui);
                    });
            })
            .response
    }
}

fn set_widget_state(
    visuals: &mut egui::style::WidgetVisuals,
    bg: Color32,
    bg_stroke: Stroke,
    fg: Option<Color32>,
    corner_radius: Option<u8>,
) {
    visuals.bg_fill = bg;
    visuals.weak_bg_fill = bg;
    visuals.bg_stroke = bg_stroke;
    if let Some(fg) = fg {
        visuals.fg_stroke = Stroke::new(1.0_f32, fg);
    }
    if let Some(radius) = corner_radius {
        visuals.corner_radius = CornerRadius::same(radius);
    }
}

fn style_menu_widgets(
    widgets: &mut egui::style::Widgets,
    hover: Color32,
    active_open: Color32,
    radius: u8,
) {
    set_widget_state(
        &mut widgets.inactive,
        Color32::TRANSPARENT,
        Stroke::NONE,
        None,
        None,
    );
    set_widget_state(
        &mut widgets.hovered,
        hover,
        Stroke::NONE,
        None,
        Some(radius),
    );
    set_widget_state(
        &mut widgets.active,
        active_open,
        Stroke::NONE,
        None,
        Some(radius),
    );
    set_widget_state(
        &mut widgets.open,
        active_open,
        Stroke::NONE,
        None,
        Some(radius),
    );
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}
