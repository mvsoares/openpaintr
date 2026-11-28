//! The canvas: it places the image, handles what every tool shares, and hands
//! the rest of the pointer to the active tool's controller.

mod navigation;
pub(super) mod overlays;
mod refresh;
mod resize;
mod sessions;
mod surface;
pub(super) mod viewport;

use super::canvas::overlays::paint_selection_overlay;
use super::canvas::viewport::Placement;
use super::mouse_shortcuts::MouseAction;
use super::tools::{CanvasPointerEvent, ToolContext, ToolOutcome};
use super::view::{RULER_GAP, RULER_HEIGHT, RULER_WIDTH};
use super::{App, MAX_BRUSH_DIAMETER, MAX_OUTLINE_THICKNESS, Tool, tools};
use eframe::egui;
use eframe::egui::{Color32, Rect, Vec2, vec2};

impl App {
    pub(in crate::gui) fn stroke_size_target(&mut self) -> Option<(&mut u32, u32)> {
        if self.has_active_session() {
            let size = self.tab_mut().session.as_mut()?.stroke_size_target()?;
            return Some((size, MAX_OUTLINE_THICKNESS));
        }
        Some(match self.tool {
            Tool::Brush | Tool::Eraser | Tool::CloneStamp | Tool::Recolor => {
                (&mut self.tool_settings.diameter, MAX_BRUSH_DIAMETER)
            }
            Tool::Pencil => (&mut self.tool_settings.pencil_diameter, MAX_BRUSH_DIAMETER),
            Tool::LineCurve | Tool::DrawShape => (
                &mut self.tool_settings.shape_thickness,
                MAX_OUTLINE_THICKNESS,
            ),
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
            self.tool_settings.shape_thickness = next;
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
        let (placement, scroll) = self.place_canvas(ui);
        let output = scroll.show(ui, |ui| self.canvas_content(ui, &placement));
        self.tab_mut().view.offset = output.state.offset;
        placement.zoom
    }

    /// The image and the gestures on it. Whatever handles the pointer first
    /// ends the frame.
    fn canvas_content(&mut self, ui: &mut egui::Ui, placement: &Placement) {
        let surface = self.canvas_surface(ui, placement);
        let modal_open = placement.modal_open;
        let mut tool = tools::controller(self.tool);
        let mut corner_hovered = false;
        let mut suppress_corner_click = false;
        if !modal_open {
            if self.transform_session(ui, &surface)
                || self.canvas_resize(ui, &surface)
                || self.drawing_session(ui, &surface)
            {
                return;
            }
            let corner = corner_zone(surface.rect);
            corner_hovered = ui.input(|input| {
                input.modifiers.ctrl
                    && input
                        .pointer
                        .hover_pos()
                        .is_some_and(|p| corner.contains(p))
            });
            if self.start_canvas_resize(ui, &surface) {
                return;
            }
            suppress_corner_click = ui.ctx().input(|input| {
                input.modifiers.ctrl
                    && input
                        .pointer
                        .interact_pos()
                        .is_some_and(|p| corner.contains(p))
            });
            if corner_hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            }
            if self.deselect_outside_click(ui, &surface, tool.deselects_outside())
                || self.pan_canvas(ui, &surface, tool.pans())
                || self.temporary_zoom(ui, &surface, &placement.layout)
            {
                return;
            }
        }

        let (origin, pointer, modifiers) = ui.input(|input| {
            (
                input.pointer.press_origin(),
                input.pointer.interact_pos(),
                input.modifiers,
            )
        });
        let event = CanvasPointerEvent {
            ui,
            response: &surface.response,
            layout: &placement.layout,
            viewport: surface.viewport,
            rect: surface.rect,
            zoom: surface.zoom,
            size: surface.size,
            painter: &surface.painter,
            origin,
            pointer,
            modifiers,
        };
        // A navigating tool answers the pointer on its own, ahead of the others.
        if !modal_open && tool.navigates() {
            if let Some(icon) = tool.cursor(&event) {
                ui.ctx().set_cursor_icon(icon);
            }
            tool.on_pointer(&event, &mut ToolContext { app: self });
            self.paint_canvas_guides(
                ui,
                &surface.painter,
                surface.rect,
                surface.zoom,
                surface.size,
            );
            return;
        }
        let cursor = if corner_hovered {
            Some(egui::CursorIcon::ResizeNwSe)
        } else if modal_open {
            event.crosshair()
        } else {
            tool.cursor(&event)
        };
        if let Some(icon) = cursor {
            ui.ctx().set_cursor_icon(icon);
        }
        let mut preview = self.tab().editor.selection.clone();
        if !modal_open && !suppress_corner_click {
            let cx = &mut ToolContext { app: self };
            tool.paint_overlay(&event, cx);
            if let ToolOutcome::Preview(selection) = tool.on_pointer(&event, cx) {
                preview = selection;
            }
        }
        if let Some(selection) = preview {
            paint_selection_overlay(
                &surface.painter,
                surface.rect,
                surface.zoom,
                surface.size,
                &selection,
            );
        }
        let dpi = self.tab().editor.document.resolution_dpi();
        self.tab().view.guides(ui, surface.rect, surface.zoom, dpi);
        if !modal_open {
            self.paint_stroke_size_cursor(&surface.response, &surface.canvas_overlay, surface.zoom);
        }
    }
}

/// The area around the image's bottom right corner, where resizing starts.
fn corner_zone(rect: Rect) -> Rect {
    Rect::from_center_size(rect.right_bottom(), vec2(28.0, 28.0))
}

fn ruler_insets(rulers: bool) -> Vec2 {
    if rulers {
        vec2(RULER_WIDTH + RULER_GAP, RULER_HEIGHT + RULER_GAP)
    } else {
        Vec2::ZERO
    }
}
