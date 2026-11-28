//! The layer list, whose cards can be dragged to reorder the layers.

use crate::gui::dialogs::LayerPropertiesDialog;
use crate::gui::i18n::text as tr;
use crate::gui::mouse_shortcuts::{MouseAction, Scope};
use crate::gui::shortcuts::Command;
use crate::gui::widgets::{blend_mode_combo, opacity_slider, paint_thumbnail};
use crate::gui::{App, LAYERS_ID, i18n, tool_icons};
use eframe::egui;
use eframe::egui::{Align, Color32, PointerButton, Rect, RichText, Vec2, pos2, vec2};
use openpaintr_core::{BlendMode, LayerMeta, LayerProps};

/// A layer card being dragged to another place in the list.
#[derive(Clone, Copy)]
pub(in crate::gui) struct LayerDrag {
    pub(in crate::gui) tab: usize,
    /// How many layers the document had.
    pub(in crate::gui) count: usize,
    pub(in crate::gui) layer: usize,
    /// How far below the card's top the pointer holds it.
    pub(in crate::gui) grab: f32,
    pub(in crate::gui) height: f32,
}

/// Where a dragged card is, and the place it would take, counted from the top.
#[derive(Clone, Copy)]
pub(in crate::gui) struct LayerPlace {
    pub(in crate::gui) top: f32,
    pub(in crate::gui) index: usize,
}

/// A soft dashed border, rounded like a layer row, around an item being
/// dragged.
pub(in crate::gui) fn paint_drag_outline(painter: &egui::Painter, rect: Rect, color: Color32) {
    const RADIUS: f32 = 6.0;
    const CORNER_STEPS: u8 = 6;
    let rect = rect.shrink(0.5);
    let inner = rect.shrink(RADIUS);
    // Each corner's center and the quarter turn where its arc starts, going
    // clockwise from the top right.
    let corners = [
        (inner.right_top(), 3.0),
        (inner.right_bottom(), 0.0),
        (inner.left_bottom(), 1.0),
        (inner.left_top(), 2.0),
    ];
    let mut points: Vec<egui::Pos2> = corners
        .into_iter()
        .flat_map(|(center, start)| {
            (0..=CORNER_STEPS).map(move |step| {
                let turns = start + f32::from(step) / f32::from(CORNER_STEPS);
                center + RADIUS * Vec2::angled(turns * std::f32::consts::FRAC_PI_2)
            })
        })
        .collect();
    points.extend(points.first().copied());
    painter.extend(egui::Shape::dashed_line(
        &points,
        egui::Stroke::new(1.0_f32, color),
        4.0,
        3.0,
    ));
}

impl App {
    pub(in crate::gui) fn toggle_layer_visibility(&mut self, layer: usize) {
        self.finish_opacity();
        let Some(before) = self.tab().editor.document.layer_properties(layer) else {
            return;
        };
        let result = self.tab_mut().editor.set_properties(
            layer,
            LayerProps {
                visible: !before.visible,
                ..before
            },
        );
        if result.is_ok() {
            self.tab_mut().editor.record_properties(layer, before);
        }
        self.finish_geometry(result);
    }

    pub(in crate::gui) fn open_layer_properties(&mut self, layer: usize) {
        self.finish_opacity();
        self.tab_mut().editor.finish_stroke();
        if let Some(meta) = self.tab().editor.document.layer_meta(layer) {
            self.layer_dialog = Some(LayerPropertiesDialog::new(layer, meta));
        }
    }

    /// One layer of the list: a small card with its visibility button,
    /// thumbnail, and name. It senses clicks and drags wherever its buttons
    /// don't.
    pub(in crate::gui) fn layer_card(
        &mut self,
        ui: &mut egui::Ui,
        layer: usize,
        salt: &'static str,
    ) -> egui::Response {
        use tool_icons::{ActionIcon, icon_button};
        let theme = self.settings.theme;
        let selected = self.tab().editor.selected;
        let meta = self.tab().editor.document.layer_meta(layer);
        // A layer that no longer exists leaves an empty card.
        let LayerMeta {
            name,
            visible,
            opacity,
            blend,
        } = meta.unwrap_or_else(|| LayerMeta {
            name: String::new(),
            visible: false,
            opacity: 0,
            blend: BlendMode::default(),
        });
        let mode = i18n::blend_name_logical(blend);
        let thumb = self
            .tab()
            .thumbnails
            .layers
            .get(layer)
            .and_then(|t| t.as_ref())
            .map(|t| (t.id(), t.size_vec2()));
        let active = layer == selected;
        let pill = theme.pill_frame(active, 6, egui::Margin::symmetric(5, 3));
        let card = egui::UiBuilder::new()
            .id_salt((salt, layer))
            .sense(egui::Sense::click_and_drag());
        ui.scope_builder(card, |ui| {
            pill.show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let eye_icon = if visible {
                        ActionIcon::EyeOpen
                    } else {
                        ActionIcon::EyeClosed
                    };
                    if icon_button(
                        ui,
                        theme,
                        eye_icon,
                        true,
                        false,
                        vec2(20.0, 20.0),
                        tr("layer-visibility"),
                    )
                    .clicked()
                    {
                        self.toggle_layer_visibility(layer);
                    }
                    if let Some((tid, tsz)) = thumb {
                        let aspect = (tsz.x / tsz.y.max(1.0)).clamp(0.5, 1.5);
                        let sz = vec2(22.0 * aspect, 22.0);
                        let (rect, _) = ui.allocate_exact_size(sz, egui::Sense::hover());
                        let p = ui.painter_at(rect);
                        paint_thumbnail(
                            &p,
                            &self.checker,
                            tid,
                            rect,
                            2.0,
                            Some(egui::Stroke::new(0.8_f32, theme.border_color())),
                            10.0,
                        );
                    }
                    let display = if blend != BlendMode::Normal || opacity < 255 {
                        format!(
                            "{name} ({mode}, {:.0}%)",
                            f32::from(opacity) * 100.0 / 255.0
                        )
                    } else {
                        name
                    };
                    let label_text = RichText::new(i18n::display(&display).into_owned())
                        .size(12.5)
                        .color(if active {
                            theme.pill_active_fg()
                        } else {
                            theme.text_primary()
                        });
                    ui.add(
                        egui::Button::new(label_text)
                            .frame(false)
                            .truncate()
                            // Clicks go to the row.
                            .sense(egui::Sense::hover()),
                    )
                    .on_hover_text(i18n::format("layer-drag-hint", &[&mode]));
                });
            });
        })
        .response
    }

    pub(in crate::gui) fn layers(&mut self, ui: &mut egui::Ui, height: f32) {
        use tool_icons::{ActionIcon, icon_button};
        let theme = self.settings.theme;
        let mut add_layer = false;
        let list_max = (height - 135.0).max(48.0);
        let mut move_pair: Option<(usize, usize)> = None;
        let mut double_clicked_layer = None;
        let mut action_cmd: Option<Command> = None;
        let mut open_props: Option<usize> = None;

        let card = self.settings.theme.styled_card(
            ui,
            tr("layers"),
            |ui| {
                if icon_button(
                    ui,
                    theme,
                    ActionIcon::NewLayer,
                    true,
                    false,
                    vec2(20.0, 20.0),
                    tr("add-layer"),
                )
                .clicked()
                {
                    add_layer = true;
                }
            },
            |ui| {
                let selected = self.tab().editor.selected;
                let Some(meta) = self.tab().editor.document.layer_meta(selected) else {
                    return;
                };
                let mut blend = meta.blend;
                ui.horizontal(|ui| {
                    let blend_width = 96.0;
                    if blend_mode_combo(
                        ui,
                        egui::ComboBox::from_id_salt("layer_blend_mode").width(blend_width),
                        &mut blend,
                    ) {
                        self.finish_opacity();
                        let mut next = meta.clone();
                        next.blend = blend;
                        let result = self.tab_mut().editor.set_layer_meta(selected, next);
                        if result.is_ok() {
                            self.tab_mut().editor.record_layer_meta(
                                selected,
                                meta.clone(),
                                "blend-mode",
                            );
                        }
                        self.finish_geometry(result);
                    }

                    let mut opacity = meta.opacity;
                    ui.spacing_mut().slider_width = (ui.available_width()
                        - blend_width
                        - 46.0
                        - ui.spacing().item_spacing.x * 2.0)
                        .clamp(36.0, 78.0);
                    let response = ui
                        .add(opacity_slider(&mut opacity))
                        .on_hover_text(tr("layer-opacity"));
                    if response.changed() {
                        let meta_before = meta.clone();
                        let tab = self.tab_mut();
                        tab.opacity_edit.get_or_insert((selected, meta_before));
                        let result = tab.editor.set_properties(
                            selected,
                            LayerProps {
                                visible: meta.visible,
                                opacity,
                            },
                        );
                        if !ui.input(|input| input.pointer.primary_down()) {
                            self.finish_opacity();
                        }
                        self.report(result, "");
                    }
                });

                let count = self.tab().editor.document.layer_count();
                // A drag ends if the list it started in changes under it.
                self.layer_drag = self
                    .layer_drag
                    .filter(|drag| drag.tab == self.active_tab && drag.count == count);
                let drag = self.layer_drag;
                egui::ScrollArea::vertical()
                    .id_salt("layers")
                    .max_height(list_max)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        let spacing = ui.spacing().item_spacing.y;
                        let list_top = ui.cursor().top();
                        // Top first. A dragged layer leaves a gap where it
                        // would land.
                        let mut places: Vec<Option<usize>> = (0..count).rev().map(Some).collect();
                        let floating = drag.map(|drag| {
                            let pointer = ui.input(|input| input.pointer.latest_pos());
                            let place = drag.place(pointer, list_top, spacing, ui.clip_rect());
                            places.remove(count - 1 - drag.layer);
                            places.insert(place.index, None);
                            (drag, place)
                        });
                        for place in places {
                            let Some(layer) = place else {
                                let height = drag.map_or(0.0, |drag| drag.height);
                                ui.allocate_space(vec2(ui.available_width(), height));
                                continue;
                            };
                            let row = self.layer_card(ui, layer, "layer_row");
                            if self.shortcuts.mouse.click(&row, Scope::LayerRow, true)
                                == Some(MouseAction::LayerProperties)
                            {
                                double_clicked_layer = Some(layer);
                            } else if row.clicked() {
                                self.finish_opacity();
                                self.tab_mut().editor.selected = layer;
                            }
                            if row.drag_started_by(PointerButton::Primary)
                                && let Some(pressed) =
                                    ui.input(|input| input.pointer.press_origin())
                            {
                                self.layer_drag = Some(LayerDrag {
                                    tab: self.active_tab,
                                    count,
                                    layer,
                                    grab: pressed.y - row.rect.top(),
                                    height: row.rect.height(),
                                });
                                ui.ctx().request_repaint();
                            }
                        }
                        // The dragged card follows the pointer, above the others.
                        if let Some((drag, place)) = floating {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                            let rect = Rect::from_min_size(
                                pos2(ui.min_rect().left(), place.top),
                                vec2(ui.available_width(), drag.height),
                            );
                            let theme = self.settings.theme;
                            let shadow = egui::Shadow {
                                offset: [0, 3],
                                blur: 10,
                                spread: 0,
                                color: Color32::from_black_alpha(70),
                            };
                            ui.painter().add(shadow.as_shape(rect, 6));
                            ui.painter().rect_filled(rect, 6, theme.card_fill());
                            let mut above = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                            self.layer_card(&mut above, drag.layer, "dragged_layer");
                            paint_drag_outline(ui.painter(), rect, theme.text_muted());
                            // A long list scrolls along.
                            ui.scroll_to_rect(rect, None);
                            let (released, down) = ui.input(|input| {
                                (
                                    input.pointer.primary_released(),
                                    input.pointer.primary_down(),
                                )
                            });
                            if released || !down {
                                // A release this frame drops the card; one
                                // that went unseen cancels the drag.
                                let (from, to) = (drag.layer, count - 1 - place.index);
                                move_pair = (released && from != to).then_some((from, to));
                                self.layer_drag = None;
                                ui.ctx().request_repaint();
                            }
                        }
                    });

                ui.separator();
                let count = self.tab().editor.document.layer_count();
                let selected = self.tab().editor.selected;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let sz = vec2(24.0, 24.0);
                    if icon_button(
                        ui,
                        theme,
                        ActionIcon::NewLayer,
                        true,
                        false,
                        sz,
                        tr("add-layer"),
                    )
                    .clicked()
                    {
                        action_cmd = Some(Command::AddLayer);
                    }
                    if icon_button(
                        ui,
                        theme,
                        ActionIcon::Duplicate,
                        true,
                        false,
                        sz,
                        tr("duplicate-layer"),
                    )
                    .clicked()
                    {
                        action_cmd = Some(Command::DuplicateLayer);
                    }
                    if icon_button(
                        ui,
                        theme,
                        ActionIcon::Trash,
                        count > 1,
                        false,
                        sz,
                        tr("delete-layer"),
                    )
                    .clicked()
                    {
                        action_cmd = Some(Command::DeleteLayer);
                    }
                    if icon_button(
                        ui,
                        theme,
                        ActionIcon::MergeDown,
                        selected > 0,
                        false,
                        sz,
                        tr("merge-layer-down"),
                    )
                    .clicked()
                    {
                        action_cmd = Some(Command::MergeLayerDown);
                    }
                    for (icon, scope, enabled, label) in [
                        (
                            ActionIcon::ArrowUp,
                            Scope::LayerUpButton,
                            selected + 1 < count,
                            tr("layer-up"),
                        ),
                        (
                            ActionIcon::ArrowDown,
                            Scope::LayerDownButton,
                            selected > 0,
                            tr("layer-down"),
                        ),
                    ] {
                        let response = icon_button(ui, theme, icon, enabled, false, sz, label);
                        if let Some(command) =
                            match self.shortcuts.mouse.click(&response, scope, false) {
                                Some(MouseAction::LayerUp) => Some(Command::MoveLayerUp),
                                Some(MouseAction::LayerTop) => Some(Command::MoveLayerTop),
                                Some(MouseAction::LayerDown) => Some(Command::MoveLayerDown),
                                Some(MouseAction::LayerBottom) => Some(Command::MoveLayerBottom),
                                _ => None,
                            }
                        {
                            action_cmd = Some(command);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(
                            ui,
                            theme,
                            ActionIcon::Gear,
                            true,
                            false,
                            sz,
                            tr("layer-properties"),
                        )
                        .clicked()
                        {
                            open_props = Some(selected);
                        }
                    });
                });
            },
        );

        let focus = ui.interact(
            card.rect,
            egui::Id::new(LAYERS_ID),
            egui::Sense::focusable_noninteractive(),
        );
        let click = ui.input(|input| {
            input
                .pointer
                .interact_pos()
                .filter(|_| input.pointer.button_clicked(PointerButton::Primary))
        });
        if !self.has_modal_open()
            && !egui::Popup::is_any_open(ui.ctx())
            && click.is_some_and(|pos| {
                card.rect.contains(pos) && ui.ctx().layer_id_at(pos) == Some(ui.layer_id())
            })
            && ui
                .memory(|memory| memory.focused())
                .is_none_or(|id| egui::TextEdit::load_state(ui.ctx(), id).is_none())
        {
            focus.request_focus();
            self.layers_clicked = true;
        } else if !focus.has_focus() {
            self.layers_clicked = false;
        }

        if add_layer {
            self.execute_command(ui.ctx(), Command::AddLayer);
        } else if let Some(cmd) = action_cmd {
            self.execute_command(ui.ctx(), cmd);
        } else if let Some(layer) = open_props {
            self.open_layer_properties(layer);
        } else if let Some((from, to)) = move_pair {
            let result = self.tab_mut().editor.move_layer(from, to, "reorder-layer");
            self.finish_geometry(result);
        } else if let Some(layer) = double_clicked_layer {
            self.open_layer_properties(layer);
        }
    }
}

impl LayerDrag {
    /// Follows the pointer down a list starting at `list_top`. Beside the list,
    /// or without a pointer, the card goes back to where it came from.
    pub(in crate::gui) fn place(
        self,
        pointer: Option<egui::Pos2>,
        list_top: f32,
        spacing: f32,
        list: Rect,
    ) -> LayerPlace {
        let step = self.height + spacing;
        let last = (self.count - 1) as f32 * step;
        let origin = self.count - 1 - self.layer;
        match pointer.filter(|pointer| list.x_range().contains(pointer.x)) {
            Some(pointer) => {
                let top = (pointer.y - self.grab - list_top).clamp(0.0, last);
                LayerPlace {
                    top: list_top + top,
                    index: ((top / step).round() as usize).min(self.count - 1),
                }
            }
            None => LayerPlace {
                top: list_top + origin as f32 * step,
                index: origin,
            },
        }
    }
}
