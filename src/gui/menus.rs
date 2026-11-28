//! The menu bar and its menus.

use super::app_settings::{AaMode, TextStyle};
use super::dialogs::format_bytes;
use super::file_actions::display_name;
use super::history_budget::HistoryMemory;
use super::i18n::text as tr;
use super::shortcuts::Command;
use super::text_tool::FontCatalog;
use super::theme::Theme;
use super::workspace::Action;
use super::{APP_NAME, App, i18n, tool_icons, window_chrome};
use eframe::egui;
use eframe::egui::{Align, RichText};

impl App {
    pub(super) fn file_menu(&mut self, ui: &mut egui::Ui) {
        use Command::*;
        self.shortcut_item(ui, New, true);
        self.shortcut_item(ui, Open, true);
        ui.menu_button(tr("open-recent"), |ui| {
            let entries = self.recent.entries.clone();
            if entries.is_empty() {
                ui.weak(tr("no-recent"));
            } else {
                for path in entries {
                    let label = display_name(&path);
                    if ui
                        .button(&label)
                        .on_hover_text(path.display().to_string())
                        .clicked()
                    {
                        self.open_path(ui.ctx(), path);
                        ui.close();
                    }
                }
            }
            ui.separator();
            if ui
                .add_enabled(
                    !self.recent.entries.is_empty(),
                    egui::Button::new(tr("clear-recent")),
                )
                .clicked()
            {
                self.recent.clear();
                ui.close();
            }
        });
        ui.separator();
        self.shortcut_item(ui, Save, true);
        self.shortcut_item(ui, SaveAs, true);
        self.shortcut_item(ui, Export, true);
        ui.separator();
        self.shortcut_item(ui, Close, true);
        self.shortcut_item(ui, CloseAll, true);
        ui.separator();
        self.shortcut_item(ui, Exit, true);
    }

    pub(super) fn set_history_memory(&mut self, choice: HistoryMemory) {
        self.settings.history_memory = choice;
        self.history_budget = choice.budget();
    }

    pub(super) fn save_settings(&mut self) {
        self.notice = None;
        let error = self.locale.with(|| {
            self.settings
                .save()
                .err()
                .map(|error| i18n::format("settings-save-error", &[&error]))
        });
        if let Some(message) = error {
            self.show_error(message);
        }
    }

    pub(super) fn menu_bar(&mut self, ui: &mut egui::Ui) {
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let previous = self.settings.theme;
            let close = window_chrome::controls(ui, &mut self.settings.theme, self.fullscreen);
            if self.settings.theme != previous {
                self.save_settings();
            }
            if close {
                self.request(ui.ctx(), Action::Close);
            }
            ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                let menus_width = ui.available_width() - 24.0;
                egui::ScrollArea::horizontal()
                    .id_salt("main_menu_scroll")
                    .max_width(menus_width)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| self.main_menus(ui));
                window_chrome::drag_space(ui, self.fullscreen);
            });
        });
    }

    pub(super) fn main_menus(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new()
            .style(Theme::menu_bar_style as fn(&mut egui::Style))
            .config(
                egui::containers::menu::MenuConfig::new()
                    .style(Theme::menu_popup_style as fn(&mut egui::Style)),
            )
            .ui(ui, |ui| {
                tool_icons::paint_logo(ui);
                ui.add_space(4.0);
                ui.label(
                    RichText::new(APP_NAME)
                        .strong()
                        .color(self.settings.theme.text_primary())
                        .size(13.5),
                );
                ui.add_space(8.0);
                ui.menu_button(tr("file"), |ui| self.file_menu(ui));
                self.phase2_menus(ui);
                ui.menu_button(tr("selection"), |ui| {
                    self.shortcut_item(ui, Command::SelectAll, true);
                    let selected = self.tab().editor.selection.is_some();
                    self.shortcut_item(ui, Command::Deselect, selected);
                    self.shortcut_item(ui, Command::Invert, true);
                    ui.separator();
                    self.shortcut_item(ui, Command::Fill, selected);
                    self.shortcut_item(ui, Command::Erase, selected);
                });
                ui.menu_button(tr("settings"), |ui| {
                    self.shortcut_item(ui, Command::Settings, true);
                    ui.menu_button(i18n::text("language"), |ui| {
                        for locale in i18n::Locale::all() {
                            if ui
                                .selectable_label(self.locale == locale, locale.name())
                                .clicked()
                            {
                                if self.locale.prefers_simplified_chinese()
                                    != locale.prefers_simplified_chinese()
                                {
                                    ui.ctx().set_fonts(i18n::fonts(locale));
                                    self.font_catalog = FontCatalog::for_locale(locale);
                                }
                                self.locale = locale;
                                self.notice = None;
                                let error = locale.with(|| {
                                    locale
                                        .save()
                                        .err()
                                        .map(|error| i18n::format("language-save-error", &[&error]))
                                });
                                if let Some(message) = error {
                                    self.show_error(message);
                                }
                                ui.close();
                                ui.ctx().request_repaint();
                            }
                        }
                    });
                    ui.menu_button(tr("antialiasing"), |ui| {
                        for mode in AaMode::ALL {
                            if ui
                                .selectable_label(self.settings.antialiasing == mode, mode.label())
                                .clicked()
                            {
                                if self.settings.antialiasing != mode {
                                    self.settings.antialiasing = mode;
                                    self.save_settings();
                                    self.tab_mut().editor.mark_full_refresh();
                                }
                                ui.close();
                                ui.ctx().request_repaint();
                            }
                        }
                    });
                    ui.menu_button(tr("history-memory"), |ui| {
                        for choice in HistoryMemory::ALL {
                            let label = choice.fixed_size().map_or_else(
                                || {
                                    let size = format_bytes(choice.budget().limit);
                                    i18n::format("history-memory-auto", &[&size])
                                },
                                str::to_owned,
                            );
                            let chosen = self.settings.history_memory == choice;
                            if ui.selectable_label(chosen, label).clicked() {
                                if !chosen {
                                    self.set_history_memory(choice);
                                    self.save_settings();
                                }
                                ui.close();
                                ui.ctx().request_repaint();
                            }
                        }
                    });
                    ui.menu_button(tr("text-style"), |ui| {
                        for style in TextStyle::ALL {
                            if ui
                                .selectable_label(self.settings.text_style == style, style.label())
                                .clicked()
                            {
                                if self.settings.text_style != style {
                                    self.settings.text_style = style;
                                    self.save_settings();
                                    self.tab_mut().editor.mark_full_refresh();
                                }
                                ui.close();
                                ui.ctx().request_repaint();
                            }
                        }
                    });
                });
                window_chrome::drag_space(ui, self.fullscreen);
            });
    }
}
