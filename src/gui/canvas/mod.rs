//! The canvas: viewport, pointer handling for every tool, and stroke sizes.

pub(super) mod overlays;
mod refresh;

use super::canvas::overlays::{paint_dashed_line, paint_selection_overlay};
use super::editor::StrokeSpec;
use super::gradient_tool::{GradientSession, snap_if};
use super::mouse_shortcuts::{MouseAction, Scope, Trigger};
use super::selection::{Combine, Point, Selection};
use super::session::{
    ActiveSession, CanvasResizeDrag, CanvasResizeSession, SessionOutcome, rectangle_outline,
};
use super::shortcuts::Command;
use super::text_tool::TextSession;
use super::theme::Theme;
use super::tolerance::{FillPattern, StrokeBlend};
use super::vector_tools::{LineCurveSession, ShapeSession};
use super::view::{
    CanvasViewport, MAX_ZOOM, MIN_ZOOM, RULER_GAP, RULER_HEIGHT, RULER_WIDTH, ZOOM_IN_FACTOR,
    ZOOM_OUT_FACTOR, ruler_rects,
};
use super::widgets::{max_canvas_side, paint_checker};
use super::workspace::{DocumentTab, PanGesture, SelectionGesture, StrokeGesture};
use super::{App, CANVAS_ID, MAX_BRUSH_DIAMETER, MAX_OUTLINE_THICKNESS, Tool, i18n};
use eframe::egui;
use eframe::egui::{Color32, PointerButton, Rect, Vec2, pos2, vec2};
use openpaintr::Pixel;

pub(in crate::gui) fn constrain_square_point(anchor: Point, end: Point, size: Point) -> Point {
    let dx = end.0 as i64 - anchor.0 as i64;
    let dy = end.1 as i64 - anchor.1 as i64;
    let side = dx.abs().max(dy.abs());
    let sx = if dx >= 0 { 1 } else { -1 };
    let sy = if dy >= 0 { 1 } else { -1 };
    (
        (anchor.0 as i64 + sx * side).clamp(0, i64::from(size.0) - 1) as u32,
        (anchor.1 as i64 + sy * side).clamp(0, i64::from(size.1) - 1) as u32,
    )
}

impl App {
    pub(in crate::gui) fn stroke_size_target(&mut self) -> Option<(&mut u32, u32)> {
        if self.has_active_session() {
            let size = self.tab_mut().session.as_mut()?.stroke_size_target()?;
            return Some((size, MAX_OUTLINE_THICKNESS));
        }
        Some(match self.tool {
            Tool::Brush | Tool::Eraser | Tool::CloneStamp | Tool::Recolor => {
                (&mut self.diameter, MAX_BRUSH_DIAMETER)
            }
            Tool::Pencil => (&mut self.pencil_diameter, MAX_BRUSH_DIAMETER),
            Tool::LineCurve | Tool::DrawShape => (&mut self.shape_thickness, MAX_OUTLINE_THICKNESS),
            _ => return None,
        })
    }

    pub(in crate::gui) fn adjust_stroke_size(&mut self, delta: i32) -> bool {
        let active_session = self.has_active_session();
        let Some((size, max)) = self.stroke_size_target() else {
            return false;
        };
        let next = size.saturating_add_signed(delta).clamp(1, max);
        if *size == next {
            return false;
        }
        *size = next;
        if active_session {
            self.tab_mut().editor.mark_full_refresh();
            self.shape_thickness = next;
        }
        true
    }

    pub(in crate::gui) fn paint_stroke_size_cursor(
        &mut self,
        response: &egui::Response,
        painter: &egui::Painter,
        zoom: f32,
    ) {
        let ctx = &response.ctx;
        // Vector handles can cover the canvas widget while remaining on its layer.
        if ctx.input(|input| {
            self.shortcuts
                .mouse
                .wheel_chord_down(MouseAction::WheelStrokeSize, input)
        }) && ctx.rect_contains_pointer(response.layer_id, response.interact_rect)
            && let Some(center) = ctx.input(|input| input.pointer.hover_pos())
            && let Some((size, _)) = self.stroke_size_target()
        {
            let radius = *size as f32 * zoom * 0.5;
            ctx.set_cursor_icon(egui::CursorIcon::None);
            let white = egui::Stroke::new(1.0_f32, Color32::WHITE);
            let dot_radius = if radius > 1.5 {
                painter.circle_stroke(center, radius, egui::Stroke::new(2.5_f32, Color32::BLACK));
                painter.circle_stroke(center, radius, white);
                1.0
            } else {
                radius.max(0.5)
            };
            painter.circle(center, dot_radius, Color32::BLACK, white);
        }
    }

    pub(in crate::gui) fn canvas(&mut self, ui: &mut egui::Ui) -> f32 {
        let (width, height) = self.tab().editor.document.dimensions();
        let pixels = vec2(width as f32, height as f32);
        let available = ui.available_size();
        let padding = 24.0;
        let rulers = self.tab().view.rulers;
        let insets = if rulers {
            vec2(RULER_WIDTH + RULER_GAP, RULER_HEIGHT + RULER_GAP)
        } else {
            Vec2::ZERO
        };
        let usable = available - insets;
        let fit = ((usable.x - padding) / pixels.x)
            .min((usable.y - padding) / pixels.y)
            .clamp(0.001, 1.0);
        let overscroll = (usable * 0.35).max(Vec2::splat(padding));
        let canvas_space = |scaled: Vec2| scaled.max(usable) + overscroll * 2.0 + insets;
        let zoom_centered_on = |tab: &mut DocumentTab, next_zoom: f32, doc_point: Vec2| {
            let next = next_zoom.clamp(MIN_ZOOM, MAX_ZOOM);
            let scaled = pixels * next;
            let space = canvas_space(scaled);
            tab.zoom = Some(next);
            tab.view.scroll_to = Some((space - scaled) * 0.5 + doc_point * next - available * 0.5);
        };
        // The scroll offset at which zooming from `from` to `to` keeps what is in
        // the middle of the view there, so a centered image grows and shrinks
        // evenly on all sides.
        let anchored = |from: f32, to: f32, offset: Vec2| {
            // The middle of the view, and where the image starts, both from the
            // corner of the panel when it is not scrolled.
            let middle = (available + insets) * 0.5;
            let start = |zoom: f32| (canvas_space(pixels * zoom) - pixels * zoom + insets) * 0.5;
            let point = (middle - start(from) + offset) / from;
            let mut zoomed = point * to - middle + start(to);
            // A centered axis stays exactly centered: scroll offsets are rounded
            // to screen pixels, and the error would add up from zoom to zoom.
            let center = |zoom: f32| (canvas_space(pixels * zoom) - available) * 0.5;
            for axis in 0..2 {
                if (offset[axis] - center(from)[axis]).abs() < 1.5 {
                    zoomed[axis] = center(to)[axis];
                }
            }
            zoomed
        };
        let fit_selection = std::mem::take(&mut self.tab_mut().view.fit_selection);
        if fit_selection
            && let Some((min, max)) = self
                .tab()
                .editor
                .selection
                .as_ref()
                .and_then(|s| s.bounds((width, height)))
        {
            let region = vec2((max.0 - min.0 + 1) as f32, (max.1 - min.1 + 1) as f32);
            let next = ((usable.x - padding) / region.x).min((usable.y - padding) / region.y);
            let center = vec2(min.0 as f32, min.1 as f32) + region * 0.5;
            zoom_centered_on(self.tab_mut(), next, center);
        }

        let modal_open = self.has_modal_open() || self.colors_open;
        let panel_rect = ui.available_rect_before_wrap();
        if !modal_open {
            let hover_pos = ui.input(|input| input.pointer.hover_pos());
            if hover_pos.is_some_and(|pos| panel_rect.contains(pos)) {
                let line_scroll_speed = ui
                    .ctx()
                    .options(|options| options.input_options.line_scroll_speed);
                let (scroll, magnify, size_delta) = ui.input(|input| {
                    let mut scroll = Vec2::ZERO;
                    let mut magnify = 0.0;
                    let mut size_delta = 0i32;
                    // Use the event axes before egui folds Shift+vertical wheel into horizontal scroll.
                    for event in &input.events {
                        let egui::Event::MouseWheel {
                            unit,
                            delta,
                            modifiers,
                        } = *event
                        else {
                            continue;
                        };
                        let scale = match unit {
                            egui::MouseWheelUnit::Point => 1.0,
                            egui::MouseWheelUnit::Line => line_scroll_speed,
                            egui::MouseWheelUnit::Page => input.viewport_rect().height(),
                        };
                        for (trigger, amount) in
                            [(Trigger::Wheel, delta.y), (Trigger::WheelX, delta.x)]
                        {
                            if amount == 0.0 || !amount.is_finite() {
                                continue;
                            }
                            match self.shortcuts.mouse.resolve(
                                Scope::Canvas,
                                trigger,
                                modifiers,
                                |key| input.key_down(key),
                            ) {
                                Some(MouseAction::WheelVertical) => scroll.y += amount * scale,
                                Some(MouseAction::WheelHorizontal) => scroll.x += amount * scale,
                                Some(MouseAction::WheelZoom) => magnify += amount * scale,
                                Some(MouseAction::WheelStrokeSize) => {
                                    let steps = match unit {
                                        egui::MouseWheelUnit::Line => amount.abs().round().max(1.0),
                                        _ => 1.0,
                                    };
                                    size_delta =
                                        size_delta.saturating_add((steps * amount.signum()) as i32);
                                }
                                _ => {}
                            }
                        }
                    }
                    (scroll, magnify, size_delta)
                });
                if size_delta != 0 && self.adjust_stroke_size(size_delta) {
                    ui.ctx().request_repaint();
                }
                if scroll != Vec2::ZERO || magnify != 0.0 {
                    let current = self.tab().zoom.unwrap_or(fit);
                    let next = (current * 1.0025_f32.powf(magnify).clamp(0.5, 2.0))
                        .clamp(MIN_ZOOM, MAX_ZOOM);
                    let tab = self.tab_mut();
                    let mut offset = tab.view.scroll_to.unwrap_or(tab.view.offset);
                    if magnify != 0.0 {
                        offset = anchored(current, next, offset);
                        tab.zoom = Some(next);
                    }
                    let target_zoom = tab.zoom.unwrap_or(fit);
                    let target_max =
                        (canvas_space(pixels * target_zoom) - available).max(Vec2::ZERO);
                    let next_offset = (offset - scroll).clamp(Vec2::ZERO, target_max);
                    if magnify != 0.0 || (next_offset - tab.view.offset).length_sq() > 1e-4 {
                        tab.view.scroll_to = Some(next_offset);
                        ui.ctx().request_repaint();
                    }
                }
            }
        }

        // A resized window shows the image centered again, at the zoom it had.
        let window = ui.ctx().content_rect().size();
        let tab = self.tab_mut();
        if tab.view.window.is_some_and(|previous| previous != window) {
            tab.zoom.get_or_insert(tab.display_zoom);
            tab.view.centered = false;
            tab.view.scroll_to = None;
        }
        tab.view.window = Some(window);
        let zoom = self.tab().zoom.unwrap_or(fit);
        let size = pixels * zoom;
        let base_space = canvas_space(size);
        let mut space = base_space;
        if let Some(cr) = self
            .tab()
            .session
            .as_ref()
            .and_then(ActiveSession::as_canvas_resize)
        {
            let preview_px = vec2(cr.preview_size.0 as f32, cr.preview_size.1 as f32) * zoom;
            space = space.max(canvas_space(preview_px));
        }
        let max_offset = (space - available).max(Vec2::ZERO);
        // Zooming from a menu, a shortcut, or the status bar. Zooming that aims
        // at a point has set where to scroll already.
        let tab = self.tab_mut();
        if tab.view.centered && tab.view.scroll_to.is_none() && zoom != tab.display_zoom {
            let offset = anchored(tab.display_zoom, zoom, tab.view.offset);
            tab.view.scroll_to = Some(offset.clamp(Vec2::ZERO, max_offset));
        }
        if !self.tab().view.centered {
            let tab = self.tab_mut();
            tab.view.centered = true;
            tab.view.scroll_to.get_or_insert(max_offset * 0.5);
        }
        // Apply active pan movement before laying out and painting the scroll area.
        let can_pan = !modal_open && !self.has_active_session();
        let tab = self.tab_mut();
        if let Some(gesture) = tab.pan_gesture.as_mut() {
            let (position, down, released) = ui.input(|input| {
                (
                    input.pointer.latest_pos(),
                    input.pointer.button_down(gesture.button),
                    input.pointer.button_released(gesture.button),
                )
            });
            if can_pan
                && (down || released)
                && let Some((previous, current)) = gesture.last_position.zip(position)
                && current != previous
            {
                let offset = tab.view.scroll_to.unwrap_or(tab.view.offset);
                tab.view.scroll_to =
                    Some((offset - (current - previous)).clamp(Vec2::ZERO, max_offset));
            }
            gesture.last_position = position;
            if !can_pan || !down {
                tab.pan_gesture = None;
            }
        }
        let mut scroll = egui::ScrollArea::both()
            .auto_shrink([false; 2])
            .scroll_source(egui::scroll_area::ScrollSource {
                drag: false,
                mouse_wheel: false,
                ..Default::default()
            });
        if let Some(offset) = self.tab_mut().view.scroll_to.take() {
            scroll = scroll.scroll_offset(offset.clamp(Vec2::ZERO, max_offset));
        }

        let output = scroll.show(ui, |ui| {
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
                    egui::Sense::click()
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

            let mut corner_hovered = false;
            let mut suppress_corner_click = false;
            if !modal_open {
                let transform_outcome = match self.tab_mut().session.take() {
                    Some(ActiveSession::Transform(mut transform)) => {
                        let outcome = transform.handles(viewport, &self.shortcuts.mouse, ui);
                        if outcome == SessionOutcome::Commit {
                            self.commit_transform(transform);
                        } else {
                            self.tab_mut().session = Some(ActiveSession::Transform(transform));
                        }
                        Some(outcome)
                    }
                    other => {
                        self.tab_mut().session = other;
                        None
                    }
                };
                if let Some(outcome) = transform_outcome {
                    match outcome {
                        SessionOutcome::Changed => {
                            self.tab_mut().editor.mark_full_refresh();
                            ui.ctx().request_repaint();
                        }
                        SessionOutcome::Commit => {
                            ui.ctx().request_repaint();
                        }
                        SessionOutcome::None => {}
                    }
                    let dpi = self.tab().editor.document.resolution_dpi();
                    self.tab().view.guides(ui, rect, zoom, dpi);
                    return;
                }

                if let Some((orig, mut preview_size, active_drag)) = self
                    .tab()
                    .session
                    .as_ref()
                    .and_then(ActiveSession::as_canvas_resize)
                    .map(|cr| (cr.original, cr.preview_size, cr.dragging))
                {
                    let limit = max_canvas_side(ui.ctx());
                    let mut preview_rect = Rect::from_min_size(
                        rect.min,
                        vec2(preview_size.0 as f32, preview_size.1 as f32) * zoom,
                    );
                    let r_handle = pos2(preview_rect.right(), preview_rect.center().y);
                    let b_handle = pos2(preview_rect.center().x, preview_rect.bottom());

                    let drag_resp = ui.interact(
                        ui.clip_rect(),
                        ui.id().with("canvas_resize_drag"),
                        egui::Sense::click_and_drag(),
                    );
                    let handle_hit = |pos: egui::Pos2| {
                        let box_for = |c: egui::Pos2| Rect::from_center_size(c, Vec2::splat(18.0));
                        if box_for(r_handle).contains(pos) {
                            CanvasResizeDrag::RightEdge
                        } else if box_for(b_handle).contains(pos) {
                            CanvasResizeDrag::BottomEdge
                        } else {
                            CanvasResizeDrag::BottomRight
                        }
                    };
                    if active_drag.is_none()
                        && (drag_resp.drag_started()
                            || ui.input(|i| i.pointer.button_pressed(PointerButton::Primary)))
                        && let Some(ptr) = ui
                            .input(|i| i.pointer.interact_pos())
                            .filter(|p| ui.clip_rect().contains(*p))
                        && let Some(cr) = self
                            .tab_mut()
                            .session
                            .as_mut()
                            .and_then(ActiveSession::as_canvas_resize_mut)
                    {
                        cr.dragging = Some(handle_hit(ptr));
                    }
                    let active_drag = self
                        .tab()
                        .session
                        .as_ref()
                        .and_then(ActiveSession::as_canvas_resize)
                        .and_then(|cr| cr.dragging);
                    if let Some(kind) = active_drag {
                        ui.ctx().set_cursor_icon(kind.cursor());
                        let (down, released, ptr, shift) = ui.input(|i| {
                            (
                                i.pointer.button_down(PointerButton::Primary),
                                i.pointer.button_released(PointerButton::Primary)
                                    || drag_resp.drag_stopped(),
                                i.pointer.interact_pos(),
                                i.modifiers.shift,
                            )
                        });
                        if let Some(pos) = ptr {
                            let doc_px = viewport.to_world(pos);
                            let next_w =
                                (doc_px.x.round() as i64).clamp(1, i64::from(limit)) as u32;
                            let next_h =
                                (doc_px.y.round() as i64).clamp(1, i64::from(limit)) as u32;
                            match kind {
                                CanvasResizeDrag::RightEdge => preview_size.0 = next_w,
                                CanvasResizeDrag::BottomEdge => preview_size.1 = next_h,
                                CanvasResizeDrag::BottomRight => {
                                    if shift && orig.0 > 0 && orig.1 > 0 {
                                        let sx = f64::from(next_w) / f64::from(orig.0);
                                        let sy = f64::from(next_h) / f64::from(orig.1);
                                        let scale = if sx > sy { sx } else { sy };
                                        preview_size = (
                                            ((f64::from(orig.0) * scale).round() as u32)
                                                .clamp(1, limit),
                                            ((f64::from(orig.1) * scale).round() as u32)
                                                .clamp(1, limit),
                                        );
                                    } else {
                                        preview_size = (next_w, next_h);
                                    }
                                }
                            }
                            if let Some(cr) = self
                                .tab_mut()
                                .session
                                .as_mut()
                                .and_then(ActiveSession::as_canvas_resize_mut)
                            {
                                cr.preview_size = preview_size;
                            }
                            preview_rect = Rect::from_min_size(
                                rect.min,
                                vec2(preview_size.0 as f32, preview_size.1 as f32) * zoom,
                            );
                            ui.ctx().request_repaint();
                        }
                        if (!down || released)
                            && let Some(cr) = self
                                .tab_mut()
                                .session
                                .as_mut()
                                .and_then(ActiveSession::as_canvas_resize_mut)
                        {
                            cr.dragging = None;
                        }
                    } else if let Some(ptr) = ui.input(|i| i.pointer.hover_pos()) {
                        let cursor = handle_hit(ptr).cursor();
                        if ui.clip_rect().contains(ptr) {
                            ui.ctx().set_cursor_icon(cursor);
                        }
                    }

                    let overlay = ui.painter();
                    let paint_checker_strip = |strip: Rect| {
                        if strip.is_positive() {
                            paint_checker(
                                overlay,
                                &self.checker,
                                strip,
                                vec2(
                                    (strip.width() / (16.0 * zoom)).max(0.25),
                                    (strip.height() / (16.0 * zoom)).max(0.25),
                                ),
                            );
                        }
                    };
                    if preview_size.0 > width {
                        let right_strip = Rect::from_min_max(
                            pos2(rect.right(), rect.top()),
                            pos2(
                                preview_rect.right(),
                                preview_rect.bottom().min(rect.bottom()),
                            ),
                        );
                        paint_checker_strip(right_strip);
                    } else if preview_size.0 < width {
                        let trim_right = Rect::from_min_max(
                            pos2(preview_rect.right(), rect.top()),
                            rect.right_bottom(),
                        );
                        if trim_right.is_positive() {
                            overlay.rect_filled(trim_right, 0.0, Color32::from_black_alpha(120));
                        }
                    }
                    if preview_size.1 > height {
                        let bottom_strip = Rect::from_min_max(
                            pos2(rect.left(), rect.bottom()),
                            preview_rect.right_bottom(),
                        );
                        paint_checker_strip(bottom_strip);
                    } else if preview_size.1 < height {
                        let trim_bottom = Rect::from_min_max(
                            pos2(rect.left(), preview_rect.bottom()),
                            pos2(preview_rect.right().min(rect.right()), rect.bottom()),
                        );
                        if trim_bottom.is_positive() {
                            overlay.rect_filled(trim_bottom, 0.0, Color32::from_black_alpha(120));
                        }
                    }

                    paint_dashed_line(overlay, &rectangle_outline(preview_rect));
                    overlay.rect_stroke(
                        preview_rect,
                        0.0,
                        egui::Stroke::new(1.2_f32, self.settings.theme.accent()),
                        egui::StrokeKind::Outside,
                    );
                    for handle_pos in [
                        pos2(preview_rect.right(), preview_rect.center().y),
                        pos2(preview_rect.center().x, preview_rect.bottom()),
                        preview_rect.right_bottom(),
                    ] {
                        overlay.rect(
                            Rect::from_center_size(handle_pos, Vec2::splat(9.0)),
                            1.0,
                            Color32::WHITE,
                            egui::Stroke::new(1.2_f32, Color32::BLACK),
                            egui::StrokeKind::Outside,
                        );
                    }
                    let badge_pos = preview_rect.right_bottom() + vec2(8.0, 8.0);
                    let badge_galley = overlay.layout_no_wrap(
                        format!("{} × {} px", preview_size.0, preview_size.1),
                        egui::FontId::proportional(11.5),
                        Color32::WHITE,
                    );
                    let badge_rect =
                        Rect::from_min_size(badge_pos, badge_galley.size() + vec2(10.0, 6.0));
                    overlay.rect_filled(badge_rect, 4.0, Color32::from_black_alpha(190));
                    overlay.galley(badge_pos + vec2(5.0, 3.0), badge_galley, Color32::WHITE);

                    self.paint_canvas_guides(ui, &painter, rect, zoom, (width, height));
                    return;
                }

                if self.tab().session.is_some() {
                    if let Some((btn, anchor)) = self.tab().session_creation {
                        let (down, released, ptr, modifiers) = ui.input(|i| {
                            (
                                i.pointer.button_down(btn),
                                i.pointer.button_released(btn),
                                i.pointer.interact_pos(),
                                i.modifiers,
                            )
                        });
                        if let Some(pos) = ptr {
                            let cur = viewport.to_world(pos);
                            let tab = self.tab_mut();
                            match tab.session.as_mut() {
                                Some(ActiveSession::Gradient(g)) => {
                                    g.end = snap_if(anchor, cur, modifiers.shift);
                                }
                                Some(ActiveSession::LineCurve(lc)) => {
                                    lc.set_end(anchor, cur, modifiers.shift);
                                }
                                Some(ActiveSession::Shape(s)) => {
                                    s.set_creation_bounds(anchor, cur, modifiers.shift);
                                }
                                _ => {}
                            }
                            tab.editor.mark_full_refresh();
                            ui.ctx().request_repaint();
                        }
                        if !down || released {
                            self.tab_mut().session_creation = None;
                            ui.ctx().request_repaint();
                        }
                    } else {
                        let outcome = if let Some(mut session) = self.tab_mut().session.take() {
                            let outcome = match &mut session {
                                ActiveSession::Gradient(g) => g.handles(viewport, ui),
                                ActiveSession::LineCurve(lc) => lc.handles(viewport, ui),
                                ActiveSession::Shape(s) => s.handles(viewport, ui),
                                ActiveSession::Text(t) => t.handles(viewport, ui),
                                ActiveSession::Transform(_) | ActiveSession::CanvasResize(_) => {
                                    SessionOutcome::None
                                }
                            };
                            self.tab_mut().session = Some(session);
                            outcome
                        } else {
                            SessionOutcome::None
                        };
                        match outcome {
                            SessionOutcome::Commit => {
                                self.commit_active_session();
                                ui.ctx().request_repaint();
                            }
                            SessionOutcome::Changed => {
                                self.tab_mut().editor.mark_full_refresh();
                                ui.ctx().request_repaint();
                            }
                            SessionOutcome::None => {}
                        }
                    }
                    self.paint_canvas_guides(ui, &painter, rect, zoom, (width, height));
                    self.paint_stroke_size_cursor(&response, &canvas_overlay, zoom);
                    return;
                }

                let corner_zone = Rect::from_center_size(rect.right_bottom(), vec2(28.0, 28.0));
                corner_hovered = ui.input(|input| {
                    input.modifiers.ctrl
                        && input
                            .pointer
                            .hover_pos()
                            .is_some_and(|p| corner_zone.contains(p))
                });
                let trigger_corner_resize = if !self.has_active_session()
                    && ui
                        .ctx()
                        .input(|input| input.pointer.interact_pos())
                        .is_some_and(|pos| corner_zone.contains(pos))
                {
                    self.shortcuts
                        .mouse
                        .double_clicked_in(ui.ctx(), Scope::CanvasCorner)
                        .and_then(|(_, act)| {
                            (act == MouseAction::CanvasCornerResize)
                                .then(|| ui.input(|input| input.modifiers.ctrl))
                        })
                } else {
                    None
                };
                if let Some(ctrl_down) = trigger_corner_resize {
                    self.finish_opacity();
                    let tab = self.tab_mut();
                    tab.clear_gestures();
                    tab.session = Some(ActiveSession::CanvasResize(CanvasResizeSession {
                        original: (width, height),
                        preview_size: (width, height),
                        dragging: None,
                        prev_ctrl: ctrl_down,
                    }));
                    ui.ctx().request_repaint();
                    self.paint_canvas_guides(ui, &painter, rect, zoom, (width, height));
                    return;
                }
                suppress_corner_click = ui.ctx().input(|input| {
                    input.modifiers.ctrl
                        && input
                            .pointer
                            .interact_pos()
                            .is_some_and(|p| corner_zone.contains(p))
                });
                if corner_hovered {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
                }

                // Give a simple click outside the selection priority over drawing
                // or creating a one-pixel selection. A drag keeps its tool behavior.
                let modifiers = ui.input(|input| input.modifiers);
                // A click on a ruler is not a click beside the selection.
                let on_ruler = rulers
                    && background.interact_pointer_pos().is_some_and(|pos| {
                        let (horizontal, vertical) = ruler_rects(rect, ui.clip_rect());
                        horizontal.contains(pos) || vertical.contains(pos)
                    });
                if self.tool != Tool::Eyedropper
                    && !modifiers.any()
                    && (response.clicked() || background.clicked() && !on_ruler)
                    && let Some(selection) = self.tab().editor.selection.as_ref()
                    && let Some(pos) = response
                        .interact_pointer_pos()
                        .or_else(|| background.interact_pointer_pos())
                {
                    let outside = !rect.contains(pos)
                        || viewport
                            .to_pixel(pos, (width, height))
                            .is_none_or(|pt| selection.coverage_u8(pt) == 0);
                    if outside {
                        self.clear_canvas_selection();
                        self.paint_canvas_guides(ui, &painter, rect, zoom, (width, height));
                        ui.ctx().request_repaint();
                        return;
                    }
                }

                // Resolve active canvas pan (Space+drag, Middle-drag, or Hand tool)
                let pan_trigger = if self.tab().selection_gesture.is_some() {
                    None
                } else if let Some(gesture) = &self.tab().pan_gesture {
                    Some(gesture.button)
                } else if response.hovered() || response.is_pointer_button_down_on() {
                    let allow_hand = self.tool == Tool::Pan;
                    self.shortcuts
                        .mouse
                        .active_match(ui.ctx(), true, |mouse, input, btn| {
                            let is_canvas_pan = mouse.resolve(
                                Scope::Canvas,
                                Trigger::Button(btn),
                                input.modifiers,
                                |k| input.key_down(k),
                            ) == Some(MouseAction::Pan);
                            let is_hand_pan = allow_hand
                                && mouse.resolve(
                                    Scope::Hand,
                                    Trigger::Button(btn),
                                    input.modifiers,
                                    |k| input.key_down(k),
                                ) == Some(MouseAction::Hand);
                            (is_canvas_pan || is_hand_pan).then_some(btn)
                        })
                } else {
                    None
                };
                let temp_pan_held = self.tab().selection_gesture.is_none()
                    && self.shortcuts.held(ui.ctx(), Command::TemporaryPan);

                if pan_trigger.is_some() || self.tool == Tool::Pan || temp_pan_held {
                    let tab = self.tab_mut();
                    tab.editor.finish_stroke();
                    tab.selection_gesture = None;
                    tab.selection_path.clear();
                    if tab.pan_gesture.is_none()
                        && let Some(button) = pan_trigger
                    {
                        tab.pan_gesture = Some(PanGesture {
                            button,
                            last_position: ui.input(|input| input.pointer.latest_pos()),
                        });
                    }
                    self.paint_canvas_guides(ui, &painter, rect, zoom, (width, height));
                    if response.hovered() || pan_trigger.is_some() {
                        ui.ctx().set_cursor_icon(if pan_trigger.is_some() {
                            egui::CursorIcon::Grabbing
                        } else {
                            egui::CursorIcon::Grab
                        });
                    }
                    return;
                }

                // Temporary Zoom click (Ctrl+Space+Left / Alt+Space+Left) or Zoom tool (click / marquee / scrubby)
                let temp_zoom_click = (response.hovered() || response.is_pointer_button_down_on())
                    .then(|| {
                        self.shortcuts
                            .mouse
                            .pressed_in(ui.ctx(), Scope::Canvas)
                            .and_then(|(_, act)| match act {
                                MouseAction::TempZoomIn => Some(ZOOM_IN_FACTOR),
                                MouseAction::TempZoomOut => Some(ZOOM_OUT_FACTOR),
                                _ => None,
                            })
                    })
                    .flatten();
                if let Some(factor) = temp_zoom_click {
                    if let Some(pos) = response.interact_pointer_pos() {
                        zoom_centered_on(self.tab_mut(), zoom * factor, viewport.to_world(pos));
                    } else {
                        self.tab_mut().zoom = Some((zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM));
                    }
                    ui.ctx().request_repaint();
                    self.paint_canvas_guides(ui, &painter, rect, zoom, (width, height));
                    return;
                }
                if self.tool == Tool::Zoom {
                    if response.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::ZoomIn);
                    }
                    if let Some((btn, press_pos, start_zoom, is_scrubby)) = self.tab().zoom_drag {
                        let (down, released, ptr) = ui.input(|i| {
                            (
                                i.pointer.button_down(btn),
                                i.pointer.button_released(btn),
                                i.pointer.interact_pos(),
                            )
                        });
                        let dragged = ptr.is_some_and(|p| p.distance(press_pos) >= 4.0);
                        if let Some(pos) = ptr
                            && dragged
                        {
                            if is_scrubby {
                                let factor = 2.0_f32.powf((pos.x - press_pos.x) / 80.0);
                                zoom_centered_on(
                                    self.tab_mut(),
                                    start_zoom * factor,
                                    (press_pos - rect.min) / start_zoom,
                                );
                                ui.ctx().request_repaint();
                            } else {
                                let marquee = Rect::from_two_pos(press_pos, pos);
                                paint_dashed_line(&painter, &rectangle_outline(marquee));
                            }
                        }
                        if !down || released {
                            if dragged && !is_scrubby {
                                if let Some(pos) = ptr {
                                    let p0 = ((press_pos - rect.min) / start_zoom)
                                        .clamp(Vec2::ZERO, pixels);
                                    let p1 =
                                        ((pos - rect.min) / start_zoom).clamp(Vec2::ZERO, pixels);
                                    let box_w = (p1.x - p0.x).abs().max(2.0);
                                    let box_h = (p1.y - p0.y).abs().max(2.0);
                                    let next = ((usable.x - padding) / box_w)
                                        .min((usable.y - padding) / box_h);
                                    let center_doc = (p0 + p1) * 0.5;
                                    zoom_centered_on(self.tab_mut(), next, center_doc);
                                    ui.ctx().request_repaint();
                                }
                            } else if !dragged {
                                let action = self.shortcuts.mouse.at(
                                    ui.ctx(),
                                    Scope::Zoom,
                                    Trigger::Button(btn),
                                    modifiers,
                                );
                                let factor = match action {
                                    Some(MouseAction::ZoomOut) => Some(ZOOM_OUT_FACTOR),
                                    Some(MouseAction::ZoomIn) => Some(ZOOM_IN_FACTOR),
                                    _ => None,
                                };
                                if let Some(factor) = factor {
                                    zoom_centered_on(
                                        self.tab_mut(),
                                        start_zoom * factor,
                                        (press_pos - rect.min) / start_zoom,
                                    );
                                    ui.ctx().request_repaint();
                                }
                            }
                            self.tab_mut().zoom_drag = None;
                        }
                    } else if response.hovered() || response.is_pointer_button_down_on() {
                        let started = ui
                            .ctx()
                            .input(|input| input.pointer.interact_pos())
                            .and_then(|pos| {
                                let (btn, act) = self
                                    .shortcuts
                                    .mouse
                                    .pressed_in_any(ui.ctx(), &[Scope::ZoomDrag, Scope::Zoom])?;
                                matches!(
                                    act,
                                    MouseAction::ZoomScrubby
                                        | MouseAction::ZoomMarquee
                                        | MouseAction::ZoomIn
                                        | MouseAction::ZoomOut
                                )
                                .then_some((
                                    btn,
                                    pos,
                                    act == MouseAction::ZoomScrubby,
                                ))
                            });
                        if let Some((btn, pos, is_scrubby)) = started {
                            self.tab_mut().zoom_drag = Some((btn, pos, zoom, is_scrubby));
                        }
                    }
                    self.paint_canvas_guides(ui, &painter, rect, zoom, (width, height));
                    return;
                }
            }

            if corner_hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            } else if response.hovered() || response.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            let mut preview = self.tab().editor.selection.clone();
            if !modal_open && !suppress_corner_click {
                let (origin, pointer, modifiers) = ui.input(|input| {
                    (
                        input.pointer.press_origin(),
                        input.pointer.interact_pos(),
                        input.modifiers,
                    )
                });
                let document_point =
                    |position: egui::Pos2| viewport.to_pixel(position, (width, height));
                let can_begin = response.hovered()
                    || response.is_pointer_button_down_on()
                    || response.clicked();
                let start = origin.or(pointer).and_then(document_point);

                if self.tool == Tool::Eyedropper {
                    if let Some(point) = response.interact_pointer_pos().and_then(document_point)
                        && let Some(action) =
                            self.shortcuts
                                .mouse
                                .click(&response, Scope::Eyedropper, false)
                    {
                        let sample_comp =
                            self.eyedropper_composite || action == MouseAction::EyedropperComposite;
                        let px = self.tab().editor.sample_pixel(point, sample_comp);
                        if action == MouseAction::EyedropperSecondary {
                            self.palette.set_secondary(px);
                        } else {
                            self.palette.set_primary(px);
                        }
                        if !self.eyedropper_stay {
                            let back = self.last_paint_tool;
                            self.activate_tool(back);
                        }
                        ui.ctx().request_repaint();
                    }
                } else if self.tool == Tool::Bucket {
                    if let Some(point) = response.interact_pointer_pos().and_then(document_point)
                        && let Some(action) =
                            self.shortcuts.mouse.click(&response, Scope::Bucket, false)
                    {
                        if self
                            .tab()
                            .editor
                            .selection
                            .as_ref()
                            .is_some_and(|selection| selection.coverage_u8(point) == 0)
                        {
                            self.clear_canvas_selection();
                            preview = None;
                        } else {
                            let (color, contiguous) = match action {
                                MouseAction::BucketPrimary => {
                                    (self.palette.primary(), self.bucket_contiguous)
                                }
                                MouseAction::BucketSecondary => {
                                    (self.palette.secondary(), self.bucket_contiguous)
                                }
                                MouseAction::BucketGlobalPrimary => (self.palette.primary(), false),
                                MouseAction::BucketGlobalSecondary => {
                                    (self.palette.secondary(), false)
                                }
                                _ => (self.palette.primary(), self.bucket_contiguous),
                            };
                            self.bucket_fill(point, color, contiguous);
                        }
                        ui.ctx().request_repaint();
                    }
                } else if self.tool == Tool::Wand {
                    if let Some(start) = response.interact_pointer_pos().and_then(document_point)
                        && let Some(action) =
                            self.shortcuts.mouse.click(&response, Scope::Wand, false)
                    {
                        let (mode, contiguous) = match action {
                            MouseAction::Wand => (self.selection_combine, self.wand_contiguous),
                            MouseAction::WandAdd => (Combine::Add, self.wand_contiguous),
                            MouseAction::WandSubtract => (Combine::Subtract, self.wand_contiguous),
                            MouseAction::WandXor => (Combine::Xor, self.wand_contiguous),
                            MouseAction::WandIntersect => {
                                (Combine::Intersect, self.wand_contiguous)
                            }
                            MouseAction::WandGlobal => (self.selection_combine, false),
                            MouseAction::WandGlobalAdd => (Combine::Add, false),
                            MouseAction::WandGlobalSubtract => (Combine::Subtract, false),
                            MouseAction::WandGlobalXor => (Combine::Xor, false),
                            MouseAction::WandGlobalIntersect => (Combine::Intersect, false),
                            _ => (self.selection_combine, self.wand_contiguous),
                        };
                        self.finish_opacity();
                        self.commit_selection_with(
                            self.wand(start, contiguous),
                            mode,
                            self.tool.label_key(),
                        );
                        preview = self.tab().editor.selection.clone();
                        ui.ctx().request_repaint();
                    }
                } else if matches!(self.tool, Tool::Select(_) | Tool::Lasso) {
                    if can_begin
                        && self.tab().selection_gesture.is_none()
                        && let Some(start_pt) = start
                    {
                        let pressed = self.shortcuts.mouse.pressed_in(ui.ctx(), Scope::Selection);
                        if let Some((button, action)) = pressed {
                            let (combine, constrain) = match action {
                                MouseAction::Select => (self.selection_combine, false),
                                MouseAction::SelectSquare => (self.selection_combine, true),
                                MouseAction::SelectAdd => (Combine::Add, false),
                                MouseAction::SelectSubtract => (Combine::Subtract, false),
                                MouseAction::SelectXor => (Combine::Xor, false),
                                MouseAction::SelectIntersect => (Combine::Intersect, false),
                                _ => (self.selection_combine, false),
                            };
                            let world = origin
                                .or(pointer)
                                .map_or(vec2(start_pt.0 as f32, start_pt.1 as f32), |p| {
                                    viewport.to_world(p)
                                });
                            self.finish_opacity();
                            let tab = self.tab_mut();
                            tab.editor.finish_stroke();
                            tab.selection_gesture = Some(SelectionGesture {
                                anchor: start_pt,
                                anchor_f: vec2(start_pt.0 as f32, start_pt.1 as f32),
                                last_world: world,
                                button,
                                combine,
                                constrain,
                            });
                            tab.selection_path.clear();
                            tab.selection_path.push(start_pt);
                        }
                    }

                    if let Some((btn, mode, initial_constrain)) = self
                        .tab()
                        .selection_gesture
                        .as_ref()
                        .map(|g| (g.button, g.combine, g.constrain))
                    {
                        let (down, released) = ui.input(|input| {
                            (
                                input.pointer.button_down(btn),
                                input.pointer.button_released(btn),
                            )
                        });
                        if let Some(position) = pointer {
                            let pixel = viewport.to_world(position);
                            let relocating = matches!(self.tool, Tool::Select(_))
                                && ui.ctx().input(|i| {
                                    self.shortcuts
                                        .mouse
                                        .is_gesture_down(MouseAction::SelectionRelocate, i)
                                });
                            if let Some(g) = self.tab_mut().selection_gesture.as_mut() {
                                if relocating {
                                    let delta = pixel - g.last_world;
                                    g.anchor_f.x =
                                        (g.anchor_f.x + delta.x).clamp(0.0, (width - 1) as f32);
                                    g.anchor_f.y =
                                        (g.anchor_f.y + delta.y).clamp(0.0, (height - 1) as f32);
                                    g.anchor =
                                        (g.anchor_f.x.round() as u32, g.anchor_f.y.round() as u32);
                                }
                                g.last_world = pixel;
                            }
                            let anchor = self.tab().selection_gesture.as_ref().unwrap().anchor;
                            let mut end = (
                                (pixel.x.max(0.0) as u32).min(width - 1),
                                (pixel.y.max(0.0) as u32).min(height - 1),
                            );
                            let constrain = initial_constrain
                                || modifiers.shift
                                || self.shortcuts.mouse.at(
                                    ui.ctx(),
                                    Scope::Selection,
                                    Trigger::Button(btn),
                                    modifiers,
                                ) == Some(MouseAction::SelectSquare);
                            if constrain && matches!(self.tool, Tool::Select(_)) {
                                end = constrain_square_point(anchor, end, (width, height));
                            }
                            match self.tool {
                                Tool::Select(shape) => {
                                    let candidate = Selection::new_with_aa(
                                        shape,
                                        anchor,
                                        end,
                                        self.settings.antialiasing,
                                    );
                                    if released {
                                        self.commit_selection_with(
                                            Ok(candidate),
                                            mode,
                                            self.tool.label_key(),
                                        );
                                        preview = self.tab().editor.selection.clone();
                                    } else {
                                        preview = self.selection_candidate(candidate, mode).ok();
                                    }
                                }
                                Tool::Lasso => {
                                    if self.tab().selection_path.last() != Some(&end) {
                                        self.tab_mut().selection_path.push(end);
                                    }
                                    if released
                                        || (self.selection_feather > 0
                                            && self.tab().selection_path.len() >= 3)
                                    {
                                        let selection = Selection::lasso_with_aa(
                                            (width, height),
                                            &self.tab().selection_path,
                                            self.settings.antialiasing,
                                        );
                                        if released {
                                            self.commit_selection_with(
                                                selection,
                                                mode,
                                                self.tool.label_key(),
                                            );
                                            preview = self.tab().editor.selection.clone();
                                        } else {
                                            preview = selection
                                                .and_then(|candidate| {
                                                    self.selection_candidate(candidate, mode)
                                                })
                                                .ok();
                                        }
                                    } else if self.tab().selection_path.len() >= 2 {
                                        let points = self
                                            .tab()
                                            .selection_path
                                            .iter()
                                            .map(|&(x, y)| {
                                                viewport
                                                    .to_screen(vec2(x as f32 + 0.5, y as f32 + 0.5))
                                            })
                                            .collect::<Vec<_>>();
                                        paint_dashed_line(&painter, &points);
                                    }
                                }
                                _ => unreachable!(),
                            }
                        }
                        if released {
                            ui.ctx().request_repaint();
                        }
                        if !down || released {
                            let tab = self.tab_mut();
                            tab.selection_gesture = None;
                            tab.selection_path.clear();
                        }
                    }
                } else if matches!(
                    self.tool,
                    Tool::Gradient | Tool::LineCurve | Tool::DrawShape | Tool::Text
                ) {
                    if can_begin
                        && let Some(pos) = origin.or(pointer)
                        && document_point(pos).is_some()
                    {
                        let scope = match self.tool {
                            Tool::Gradient => Scope::Gradient,
                            Tool::LineCurve => Scope::LineCurve,
                            Tool::DrawShape => Scope::ShapeTool,
                            Tool::Text => Scope::Text,
                            _ => unreachable!(),
                        };
                        let pressed = self.shortcuts.mouse.pressed_in(ui.ctx(), scope);
                        if let Some((btn, action)) = pressed {
                            self.finish_opacity();
                            let world_pt = viewport.to_world(pos);
                            let created = match (self.tool, action) {
                                (
                                    Tool::Gradient,
                                    MouseAction::GradientPrimary | MouseAction::GradientSecondary,
                                ) => Some((
                                    ActiveSession::Gradient(GradientSession::new(
                                        world_pt,
                                        world_pt,
                                        self.palette.primary(),
                                        self.palette.secondary(),
                                        action == MouseAction::GradientSecondary,
                                        self.gradient_params(),
                                    )),
                                    true,
                                )),
                                (
                                    Tool::LineCurve,
                                    MouseAction::LinePrimary | MouseAction::LineSecondary,
                                ) => {
                                    let color =
                                        self.palette.color(action == MouseAction::LineSecondary);
                                    Some((
                                        ActiveSession::LineCurve(LineCurveSession::new(
                                            world_pt,
                                            world_pt,
                                            color,
                                            self.line_curve_params(),
                                        )),
                                        true,
                                    ))
                                }
                                (
                                    Tool::DrawShape,
                                    MouseAction::ShapePrimary | MouseAction::ShapeSecondary,
                                ) => {
                                    let (outline, fill) =
                                        self.palette.pair(action == MouseAction::ShapeSecondary);
                                    Some((
                                        ActiveSession::Shape(ShapeSession::new(
                                            world_pt,
                                            world_pt,
                                            outline,
                                            fill,
                                            self.shape_params(),
                                        )),
                                        true,
                                    ))
                                }
                                (Tool::Text, MouseAction::TextPlace) => Some((
                                    ActiveSession::Text(TextSession::new(
                                        world_pt,
                                        self.palette.primary(),
                                        self.text_params(),
                                    )),
                                    false,
                                )),
                                _ => None,
                            };
                            if let Some((session, drag)) = created {
                                let tab = self.tab_mut();
                                tab.session = Some(session);
                                tab.session_creation = drag.then_some((btn, world_pt));
                                tab.editor.mark_full_refresh();
                            }
                            ui.ctx().request_repaint();
                        }
                    }
                } else {
                    self.tab_mut().selection_gesture = None;
                    if self.tool == Tool::CloneStamp
                        && let Some(anchor) = self.tab().clone_anchor
                    {
                        let src_pt = if let (Some(off), Some(pos)) =
                            (self.tab().clone_offset, pointer.and_then(document_point))
                        {
                            vec2(
                                (i64::from(pos.0) + off.0) as f32 + 0.5,
                                (i64::from(pos.1) + off.1) as f32 + 0.5,
                            )
                        } else {
                            vec2(anchor.0 as f32 + 0.5, anchor.1 as f32 + 0.5)
                        };
                        let sc = viewport.to_screen(src_pt);
                        let r = (self.diameter as f32 * 0.5 * zoom).max(4.0);
                        painter.circle_stroke(sc, r, egui::Stroke::new(1.0_f32, Color32::WHITE));
                        painter.line_segment(
                            [sc - vec2(5.0, 0.0), sc + vec2(5.0, 0.0)],
                            egui::Stroke::new(1.0_f32, Color32::BLACK),
                        );
                        painter.line_segment(
                            [sc - vec2(0.0, 5.0), sc + vec2(0.0, 5.0)],
                            egui::Stroke::new(1.0_f32, Color32::BLACK),
                        );
                    }
                    if can_begin
                        && self.tab().stroke_gesture.is_none()
                        && let Some(start_pt) = start
                    {
                        let scope = match self.tool {
                            Tool::Eraser => Scope::Eraser,
                            Tool::Pencil => Scope::Pencil,
                            Tool::Recolor => Scope::Recolor,
                            Tool::CloneStamp => Scope::CloneStamp,
                            _ => Scope::Brush,
                        };
                        let pressed = self.shortcuts.mouse.pressed_in(ui.ctx(), scope);
                        if let Some((btn, action)) = pressed {
                            match action {
                                MouseAction::BrushOptions | MouseAction::EraserOptions => {
                                    self.tool_size_popup = true;
                                }
                                MouseAction::BrushSampleColor => {
                                    let px = self.tab().editor.sample_pixel(start_pt, false);
                                    if btn == PointerButton::Secondary {
                                        self.palette.set_secondary(px);
                                    } else {
                                        self.palette.set_primary(px);
                                    }
                                }
                                MouseAction::RecolorSample => {
                                    let px = self.tab().editor.sample_pixel(start_pt, false);
                                    self.recolor_target = Some(px);
                                }
                                MouseAction::CloneSetAnchor => {
                                    let tab = self.tab_mut();
                                    tab.clone_anchor = Some(start_pt);
                                    tab.clone_offset = None;
                                    ui.ctx().request_repaint();
                                }
                                MouseAction::DrawPrimary
                                | MouseAction::DrawSecondary
                                | MouseAction::PencilPrimary
                                | MouseAction::PencilSecondary
                                | MouseAction::Erase
                                | MouseAction::RecolorPrimary
                                | MouseAction::RecolorSecondary
                                | MouseAction::ClonePaint => {
                                    let spec_and_size = match action {
                                        MouseAction::Erase => Some((
                                            StrokeSpec::Paint {
                                                primary: Pixel::default(),
                                                secondary: Pixel::default(),
                                                pattern: FillPattern::Solid,
                                                blend: StrokeBlend::Normal,
                                                hardness: self.hardness,
                                                spacing: self.spacing,
                                                is_eraser: true,
                                            },
                                            self.diameter,
                                        )),
                                        MouseAction::PencilPrimary
                                        | MouseAction::PencilSecondary => {
                                            let primary = self
                                                .palette
                                                .color(action == MouseAction::PencilSecondary);
                                            Some((
                                                StrokeSpec::Paint {
                                                    primary,
                                                    secondary: self.palette.secondary(),
                                                    pattern: FillPattern::Solid,
                                                    blend: self.stroke_blend,
                                                    hardness: 100,
                                                    spacing: 15,
                                                    is_eraser: false,
                                                },
                                                self.pencil_diameter,
                                            ))
                                        }
                                        MouseAction::DrawPrimary | MouseAction::DrawSecondary => {
                                            let (primary, secondary) = self
                                                .palette
                                                .pair(action == MouseAction::DrawSecondary);
                                            Some((
                                                StrokeSpec::Paint {
                                                    primary,
                                                    secondary,
                                                    pattern: self.fill_pattern,
                                                    blend: self.stroke_blend,
                                                    hardness: self.hardness,
                                                    spacing: self.spacing,
                                                    is_eraser: false,
                                                },
                                                self.diameter,
                                            ))
                                        }
                                        MouseAction::RecolorPrimary
                                        | MouseAction::RecolorSecondary => {
                                            let replacement = self
                                                .palette
                                                .color(action == MouseAction::RecolorSecondary);
                                            let target = self
                                                .recolor_target
                                                .unwrap_or(self.palette.secondary());
                                            Some((
                                                StrokeSpec::Recolor {
                                                    target,
                                                    replacement,
                                                    tolerance_pct: self.color_tolerance,
                                                    alpha_mode: self.alpha_match,
                                                    hardness: self.hardness,
                                                    spacing: self.spacing,
                                                },
                                                self.diameter,
                                            ))
                                        }
                                        MouseAction::ClonePaint => {
                                            if let Some(anchor) = self.tab().clone_anchor {
                                                let offset = self.tab().clone_offset.unwrap_or((
                                                    i64::from(anchor.0) - i64::from(start_pt.0),
                                                    i64::from(anchor.1) - i64::from(start_pt.1),
                                                ));
                                                self.tab_mut().clone_offset = Some(offset);
                                                Some((
                                                    StrokeSpec::Clone {
                                                        offset,
                                                        blend: self.stroke_blend,
                                                        hardness: self.hardness,
                                                        spacing: self.spacing,
                                                    },
                                                    self.diameter,
                                                ))
                                            } else {
                                                self.notice = Some((
                                                    i18n::format(
                                                        "clone-source-hint",
                                                        &[&self.shortcuts.mouse_hint(
                                                            MouseAction::CloneSetAnchor,
                                                        )],
                                                    ),
                                                    false,
                                                ));
                                                None
                                            }
                                        }
                                        _ => None,
                                    };
                                    if let Some((spec, diameter)) = spec_and_size {
                                        self.finish_opacity();
                                        let aa_mode = self.settings.antialiasing;
                                        let tab = self.tab_mut();
                                        let waiting_for_drag =
                                            tab.editor.selection.as_ref().is_some_and(
                                                |selection| selection.coverage_u8(start_pt) == 0,
                                            );
                                        tab.stroke_gesture = Some(StrokeGesture {
                                            button: btn,
                                            waiting_for_drag,
                                        });
                                        tab.editor.begin_stroke_with(spec, diameter, aa_mode);
                                        if !waiting_for_drag {
                                            tab.editor.draw_to(Some(start_pt));
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    if let Some(StrokeGesture {
                        button,
                        waiting_for_drag,
                    }) = self.tab().stroke_gesture
                    {
                        let (down, released) = ui.input(|input| {
                            (
                                input.pointer.button_down(button),
                                input.pointer.button_released(button),
                            )
                        });
                        if (down || released)
                            && (!waiting_for_drag
                                || response.dragged_by(button)
                                || response.drag_stopped_by(button))
                        {
                            let tab = self.tab_mut();
                            tab.stroke_gesture.as_mut().unwrap().waiting_for_drag = false;
                            tab.editor.draw_to(pointer.and_then(document_point));
                        }
                        if !down || released {
                            self.tab_mut().editor.finish_stroke();
                            self.tab_mut().stroke_gesture = None;
                            if released {
                                ui.ctx().request_repaint();
                            }
                        }
                    }
                }
            }
            if let Some(selection) = preview {
                paint_selection_overlay(&painter, rect, zoom, (width, height), &selection);
            }
            let dpi = self.tab().editor.document.resolution_dpi();
            self.tab().view.guides(ui, rect, zoom, dpi);
            if !modal_open {
                self.paint_stroke_size_cursor(&response, &canvas_overlay, zoom);
            }
        });
        self.tab_mut().view.offset = output.state.offset;
        zoom
    }
}
