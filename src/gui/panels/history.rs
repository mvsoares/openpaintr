//! The history panel and stepping through history.

use crate::gui::i18n::text as tr;
use crate::gui::{App, i18n, tool_icons};
use eframe::egui;
use eframe::egui::{RichText, vec2};

impl App {
    pub(in crate::gui) fn step_history(&mut self, redo: bool) {
        self.finish_opacity();
        self.commit_active_session();
        let result = if redo {
            self.tab_mut().editor.redo()
        } else {
            self.tab_mut().editor.undo()
        };
        self.finish_change(result);
    }

    pub(in crate::gui) fn history(&mut self, ui: &mut egui::Ui) {
        use tool_icons::{ActionIcon, icon_button};
        let open = self.history_open;
        let mut next_open = open;
        let theme = self.settings.theme;
        let undo_len = self.tab().editor.undo_len();
        let mut target_state: Option<usize> = None;

        self.settings.theme.styled_card(
            ui,
            tr("history"),
            |ui| {
                let icon = if open {
                    ActionIcon::ChevronDown
                } else {
                    ActionIcon::ChevronRight
                };
                if icon_button(
                    ui,
                    theme,
                    icon,
                    true,
                    false,
                    vec2(20.0, 20.0),
                    if open {
                        tr("collapse-history")
                    } else {
                        tr("expand-history")
                    },
                )
                .clicked()
                {
                    next_open = !open;
                }
            },
            |ui| {
                if !open {
                    return;
                }
                egui::ScrollArea::vertical()
                    .id_salt("history")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let item = |ui: &mut egui::Ui, label: String, active: bool, redo: bool| {
                            let pill = theme.pill_frame(active, 5, egui::Margin::symmetric(6, 3));
                            pill.show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                let color = if active {
                                    theme.pill_active_fg()
                                } else if redo {
                                    theme.text_muted()
                                } else {
                                    theme.text_primary()
                                };
                                ui.add(
                                    egui::Button::new(RichText::new(label).size(12.0).color(color))
                                        .frame(false),
                                )
                                .clicked()
                            })
                            .inner
                        };
                        if item(
                            ui,
                            i18n::display(&format!("0. {}", i18n::logical_text("new-image")))
                                .into_owned(),
                            undo_len == 0,
                            false,
                        ) {
                            target_state = Some(0);
                        }
                        for (index, label) in self.tab().editor.history().enumerate() {
                            let state = index + 1;
                            if item(
                                ui,
                                i18n::display(&format!("{state}. {}", i18n::logical_text(label)))
                                    .into_owned(),
                                undo_len == state,
                                false,
                            ) {
                                target_state = Some(state);
                            }
                        }
                        for (offset, label) in self.tab().editor.redo_history().rev().enumerate() {
                            let state = undo_len + offset + 1;
                            if item(
                                ui,
                                i18n::display(&format!("{state}. {}", i18n::logical_text(label)))
                                    .into_owned(),
                                false,
                                true,
                            ) {
                                target_state = Some(state);
                            }
                        }
                    });
            },
        );
        self.history_open = next_open;
        if let Some(target) = target_state {
            self.finish_opacity();
            self.commit_active_session();
            let result = self.tab_mut().editor.jump_to_state(target);
            self.finish_change(result);
        }
    }
}
