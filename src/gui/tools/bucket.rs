//! The Paint Bucket.

use crate::gui::Tool;
use crate::gui::mouse_shortcuts::{MouseAction, Scope};
use crate::gui::tools::{CanvasPointerEvent, ToolContext, ToolController, ToolOutcome};
use eframe::egui;

pub(super) struct Bucket;

impl ToolController for Bucket {
    fn tool(&self) -> Tool {
        Tool::Bucket
    }

    fn options_ui(&mut self, ui: &mut egui::Ui, cx: &mut ToolContext, second_row: bool) {
        let app = &mut *cx.app;
        if !second_row {
            ui.add_space(4.0);
            app.bucket_options(ui);
        }
    }

    fn wraps_options(&self) -> bool {
        true
    }

    fn wrapped_options_ui(&mut self, ui: &mut egui::Ui, cx: &mut ToolContext) {
        cx.app.bucket_options(ui);
    }

    fn on_pointer(&mut self, event: &CanvasPointerEvent, cx: &mut ToolContext) -> ToolOutcome {
        let app = &mut *cx.app;
        let ui = event.ui;
        let response = event.response;
        let document_point = |position| event.document_point(position);
        let mut preview = app.tab().editor.selection.clone();
        if let Some(point) = response.interact_pointer_pos().and_then(document_point)
            && let Some(action) = app.shortcuts.mouse.click(response, Scope::Bucket, false)
        {
            if app
                .tab()
                .editor
                .selection
                .as_ref()
                .is_some_and(|selection| selection.coverage_u8(point) == 0)
            {
                app.clear_canvas_selection();
                preview = None;
            } else {
                let (color, contiguous) = match action {
                    MouseAction::BucketPrimary => {
                        (app.palette.primary(), app.tool_settings.bucket_contiguous)
                    }
                    MouseAction::BucketSecondary => {
                        (app.palette.secondary(), app.tool_settings.bucket_contiguous)
                    }
                    MouseAction::BucketGlobalPrimary => (app.palette.primary(), false),
                    MouseAction::BucketGlobalSecondary => (app.palette.secondary(), false),
                    _ => (app.palette.primary(), app.tool_settings.bucket_contiguous),
                };
                app.bucket_fill(point, color, contiguous);
            }
            ui.ctx().request_repaint();
        }
        ToolOutcome::Preview(preview)
    }
}
