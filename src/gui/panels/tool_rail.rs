//! The column of tool buttons.

use crate::gui::mouse_shortcuts::{MouseAction, Scope};
use crate::gui::selection::Shape;
use crate::gui::session::ActiveSession;
use crate::gui::shortcuts::Command;
use crate::gui::{App, Tool, tool_icons};
use eframe::egui;
use eframe::egui::vec2;

impl App {
    pub(in crate::gui) fn tool_rail(&mut self, ui: &mut egui::Ui) {
        let mut clicked_tool: Option<Tool> = None;
        let mut run_cmd: Option<Command> = None;
        let tools = [
            Tool::Select(Shape::Rectangle),
            Tool::Lasso,
            Tool::Select(Shape::Ellipse),
            Tool::Wand,
            Tool::Pan,
            Tool::Zoom,
            Tool::Bucket,
            Tool::Gradient,
            Tool::Brush,
            Tool::Eraser,
            Tool::Pencil,
            Tool::Eyedropper,
            Tool::CloneStamp,
            Tool::Recolor,
            Tool::Text,
            Tool::LineCurve,
            Tool::DrawShape,
        ];
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            if tool_icons::move_button(
                ui,
                self.settings.theme,
                self.tab()
                    .session
                    .as_ref()
                    .is_some_and(ActiveSession::is_transform),
            )
            .clicked()
            {
                run_cmd = Some(Command::MovePixels);
            }
            ui.separator();
            egui::Grid::new("tool_grid")
                .num_columns(2)
                .spacing(vec2(4.0, 4.0))
                .show(ui, |ui| {
                    for (idx, tool) in tools.into_iter().enumerate() {
                        let resp =
                            tool_icons::button(ui, self.settings.theme, tool, self.tool == tool);
                        let double_action = match tool {
                            Tool::Pan => {
                                self.shortcuts.mouse.click(&resp, Scope::ToolbarHand, true)
                            }
                            Tool::Zoom => {
                                self.shortcuts.mouse.click(&resp, Scope::ToolbarZoom, true)
                            }
                            _ => None,
                        };
                        match double_action {
                            Some(MouseAction::ZoomFit) => run_cmd = Some(Command::Fit),
                            Some(MouseAction::ZoomActual) => run_cmd = Some(Command::ActualSize),
                            _ if resp.clicked() => clicked_tool = Some(tool),
                            _ => {}
                        }
                        if idx % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
        });
        if let Some(cmd) = run_cmd {
            self.execute_command(ui.ctx(), cmd);
        } else if let Some(tool) = clicked_tool {
            self.activate_tool(tool);
        }
    }
}
