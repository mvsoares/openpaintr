//! The scrolled canvas of one frame: its interactions, the image, and what the
//! gestures need to know about them.

use crate::canvas::ruler_insets;
use crate::canvas::viewport::Placement;
use crate::selection::Point;
use crate::theme::Theme;
use crate::view::CanvasViewport;
use crate::widgets::paint_checker;
use crate::{App, CANVAS_ID};
use eframe::egui;
use eframe::egui::{Color32, Rect, pos2, vec2};

pub(super) struct Surface {
    /// Where the image is drawn.
    pub(super) rect: Rect,
    pub(super) zoom: f32,
    /// The image, as far as the rulers leave it visible.
    pub(super) response: egui::Response,
    /// The whole canvas beside the rulers.
    pub(super) background: egui::Response,
    /// Clipped to the image.
    pub(super) painter: egui::Painter,
    /// Clipped to the canvas beside the rulers.
    pub(super) canvas_overlay: egui::Painter,
    pub(super) viewport: CanvasViewport,
    pub(super) size: Point,
    pub(super) rulers: bool,
}

impl App {
    pub(super) fn canvas_surface(&mut self, ui: &mut egui::Ui, placement: &Placement) -> Surface {
        let Placement {
            zoom,
            space,
            base_space,
            ..
        } = *placement;
        let (width, height) = self.tab().editor.document.dimensions();
        let pixels = placement.layout.pixels;
        let size = pixels * zoom;
        let rulers = self.tab().view.rulers;
        let insets = ruler_insets(rulers);
        let (area, _) = ui.allocate_exact_size(space, egui::Sense::hover());
        let rect = Rect::from_center_size(area.min + base_space * 0.5 + insets * 0.5, size);
        let guide_margin = ui.clip_rect().min + insets;
        let canvas_clip = Rect::from_min_max(guide_margin, ui.clip_rect().max);
        let hit_rect = if rulers {
            rect.intersect(canvas_clip)
        } else {
            rect
        };
        let active_session = self.has_active_session();
        let background = ui.interact(
            canvas_clip,
            ui.id().with("canvas_background"),
            if active_session {
                egui::Sense::hover()
            } else {
                egui::Sense::click_and_drag()
            },
        );
        let response = ui.interact(
            hit_rect,
            egui::Id::new(CANVAS_ID),
            if active_session {
                egui::Sense::hover()
            } else {
                egui::Sense::click_and_drag()
            },
        );
        let outer = ui.painter();
        let canvas_overlay = ui.painter_at(canvas_clip);
        let shadow_alpha = match self.settings.theme {
            Theme::Light => 14,
            Theme::Dark => 56,
        };
        outer.rect_filled(
            rect.translate(vec2(0.0, 2.0)).expand(2.0),
            4.0,
            Color32::from_black_alpha(shadow_alpha),
        );
        outer.rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(1.0_f32, self.settings.theme.border_color()),
            egui::StrokeKind::Outside,
        );
        self.dock.image = rect;
        self.dock.area = canvas_clip;
        let painter = ui.painter_at(rect);
        let viewport = CanvasViewport { rect, zoom };
        paint_checker(&painter, &self.checker, rect, pixels / 16.0);
        if let Some(image) = &self.tab().image {
            painter.image(
                image.id(),
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        let pointer_position = response
            .hover_pos()
            .map(|pointer| viewport.to_world(pointer).to_pos2());
        if self.tab().view.pointer != pointer_position {
            self.tab_mut().view.pointer = pointer_position;
            ui.ctx().request_repaint();
        }

        Surface {
            rect,
            zoom,
            response,
            background,
            painter,
            canvas_overlay,
            viewport,
            size: (width, height),
            rulers,
        }
    }
}
