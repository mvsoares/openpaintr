//! The drop-down color picker below the color ribbon.

use crate::colors::PaletteAction;
use crate::file_actions::filter_patterns;
use crate::i18n::text as tr;
use crate::theme::CARD_CORNER_RADIUS;
use crate::{App, Tool, colors, i18n};
use eframe::egui;
use eframe::egui::pos2;
use rfd::FileDialog;

impl App {
    pub(crate) fn color_dropdown_popup(
        &mut self,
        ctx: &egui::Context,
        ribbon: colors::RibbonOutput,
    ) {
        if !self.colors_open {
            self.color_popup_rect = None;
            return;
        }
        let card_w = if self.palette.expanded { 242.0 } else { 214.0 };
        let screen = ctx.content_rect();
        let x = (ribbon.chevron_rect.right() - card_w)
            .min(screen.right() - card_w - 4.0)
            .max(4.0);
        let y = (ribbon.chevron_rect.bottom() + 6.0).min((screen.bottom() - 80.0).max(4.0));
        let theme = self.settings.theme;
        let eraser_active = self.tool == Tool::Eraser;
        let checker = self.checker.clone();
        let mut palette_action = PaletteAction::None;
        let area_resp = egui::Area::new(egui::Id::new("color_card_dropdown"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(x, y))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme.card_fill())
                    .stroke(egui::Stroke::new(1.0_f32, theme.border_color()))
                    .corner_radius(CARD_CORNER_RADIUS)
                    .shadow(ctx.style().visuals.popup_shadow)
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(card_w - 20.0);
                        ui.add_enabled_ui(!eraser_active, |ui| {
                            palette_action = colors::picker(
                                ui,
                                &mut self.palette,
                                &self.shortcuts.mouse,
                                theme,
                                &checker,
                            );
                        });
                    });
            });
        let popup_rect = area_resp.response.rect;
        self.color_popup_rect = Some(popup_rect);

        if !ribbon.toggle_clicked
            && !egui::Popup::is_any_open(ctx)
            && ctx.input(|i| i.pointer.any_pressed())
            && let Some(pos) = ctx.input(|i| i.pointer.interact_pos())
        {
            let inside = popup_rect.contains(pos) || ribbon.rect.contains(pos);
            if !inside {
                self.colors_open = false;
                self.color_popup_rect = None;
                ctx.request_repaint();
            }
        }

        match palette_action {
            PaletteAction::SavePalette => {
                if let Some(mut path) = FileDialog::new()
                    .set_title(tr("save-file"))
                    .add_filter(tr("paint-net-palette"), &filter_patterns(&["txt"]))
                    .set_file_name(i18n::logical_text("palette-export-name"))
                    .save_file()
                {
                    if path.extension().is_none() {
                        path.set_extension("txt");
                    }
                    let res = self.palette.save_to(&path);
                    self.report(res, tr("palette-saved"));
                }
            }
            PaletteAction::LoadPalette => {
                if let Some(path) = FileDialog::new()
                    .set_title(tr("load-file"))
                    .add_filter(tr("paint-net-palette"), &filter_patterns(&["txt"]))
                    .pick_file()
                {
                    let res = self.palette.load_from(&path);
                    self.report(res, tr("palette-loaded"));
                }
            }
            PaletteAction::None => {}
        }
    }
}
