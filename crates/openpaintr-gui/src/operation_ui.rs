//! Adjustments and effects in the interface: the menus, shortcuts, and Repeat
//! that the operation registry describes, and the session of an entry being
//! adjusted, with its parameter dialog and a preview rendered off the
//! interface thread.

use std::{
    io,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
};

use eframe::egui;
use openpaintr_core::{CancelToken, Pixel};

use super::{
    App,
    dialog_chrome::{Button, Chrome},
    dialogs::{escaped, modal_over_preview},
    i18n::{self, text as tr},
    levels_dialog::LevelsState,
    operations::{
        ControlKind, ControlSpec, DialogKind, LastOperation, NativeDialog, Operation,
        OperationContext, OperationId, OperationKind, ParamBag, ParamValue, UiNode, UiSchema,
        apply, apply_to_editor, levels,
    },
    preview::crop,
    selection::{Bounds, Point, Selection},
    session::ActiveSession,
};

/// A render on a worker thread: its generation, how to cancel it, and where
/// its result arrives.
type Render = (u64, Arc<CancelToken>, Receiver<io::Result<Vec<Pixel>>>);

/// An entry whose parameters are being adjusted, previewed on the canvas.
pub struct OperationSession {
    pub operation: Arc<dyn Operation>,
    pub params: ParamBag,
    ctx: OperationContext,
    /// The active layer when the session started.
    source: Arc<[Pixel]>,
    selection: Option<Arc<Selection>>,
    /// The whole layer rendered, with the generation of its parameters.
    rendered: Option<(u64, Vec<Pixel>)>,
    /// Counts parameter changes, to recognize outdated renders.
    generation: u64,
    /// The one render in progress; a change while it runs cancels it and
    /// waits for it to stop, so that threads never pile up.
    running: Option<Render>,
    pending: bool,
    pub error: Option<String>,
    /// The state of the Levels dialog, where the entry opens it.
    levels: Option<LevelsState>,
    /// Whether the picture shows the result; otherwise it shows the layer as
    /// it was, for comparison.
    pub preview: bool,
}

impl OperationSession {
    fn new(
        operation: Arc<dyn Operation>,
        ctx: OperationContext,
        source: &[Pixel],
        selection: Option<&Selection>,
    ) -> Self {
        let params = operation.schema().defaults();
        let levels = (operation.descriptor().dialog == DialogKind::Native(NativeDialog::Levels))
            .then(|| LevelsState::new(levels::histogram(&ctx, source, selection)));
        Self {
            levels,
            operation,
            params,
            ctx,
            source: Arc::from(source),
            selection: selection.cloned().map(Arc::new),
            rendered: None,
            generation: 0,
            running: None,
            pending: false,
            error: None,
            preview: true,
        }
    }

    pub fn label_key(&self) -> &'static str {
        self.operation.descriptor().label_key
    }

    /// What the preview may change.
    pub fn area(&self) -> Option<Bounds> {
        self.ctx.area()
    }

    /// `region` of the layer as the latest render leaves it, or as it was until
    /// the first render arrives.
    pub fn region(&self, size: Point, region: Bounds) -> io::Result<Vec<Pixel>> {
        let layer = match &self.rendered {
            Some((_, pixels)) if self.preview => pixels.as_slice(),
            _ => &self.source,
        };
        crop(layer, size, region)
    }

    /// Renders the current parameters: at once when nothing is rendering,
    /// otherwise once the render of earlier ones has stopped.
    pub fn start_render(&mut self, repaint: &egui::Context) {
        self.generation += 1;
        match &self.running {
            Some((_, cancel, _)) => {
                cancel.cancel();
                self.pending = true;
            }
            None => self.spawn(repaint),
        }
    }

    fn spawn(&mut self, repaint: &egui::Context) {
        let (sender, receiver) = mpsc::channel();
        let cancel = Arc::new(CancelToken::default());
        let job = (
            self.operation.clone(),
            self.ctx.clone(),
            self.params.clone(),
            self.source.clone(),
            self.selection.clone(),
            cancel.clone(),
            repaint.clone(),
        );
        let spawned = thread::Builder::new()
            .name("operation-preview".into())
            .spawn(move || {
                let (operation, ctx, params, source, selection, cancel, repaint) = job;
                let result = apply(
                    operation.as_ref(),
                    ctx,
                    &params,
                    &source,
                    selection.as_deref(),
                    &cancel,
                );
                // A cancelled render only says that it stopped.
                if !cancel.is_cancelled() {
                    let _ = sender.send(result);
                }
                drop(sender);
                repaint.request_repaint();
            });
        match spawned {
            Ok(_) => self.running = Some((self.generation, cancel, receiver)),
            Err(error) => self.error = Some(i18n::error_message(&error)),
        }
    }

    /// Collects a finished render and starts a waiting one; `true` when the
    /// preview changed.
    pub fn poll(&mut self, repaint: &egui::Context) -> bool {
        let mut changed = false;
        if let Some((generation, _, receiver)) = &self.running {
            let generation = *generation;
            match receiver.try_recv() {
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => self.running = None,
                Ok(result) => {
                    self.running = None;
                    if generation == self.generation {
                        match result {
                            Ok(pixels) => {
                                self.rendered = Some((generation, pixels));
                                self.error = None;
                                changed = true;
                            }
                            Err(error) => self.error = Some(i18n::error_message(&error)),
                        }
                    }
                }
            }
        }
        if self.running.is_none() && self.pending {
            self.pending = false;
            self.spawn(repaint);
        }
        changed
    }

    pub fn rendering(&self) -> bool {
        self.running.is_some() || self.pending
    }

    /// The whole layer rendered with the current parameters, once finished.
    fn take_finished(&mut self) -> Option<Vec<Pixel>> {
        match self.rendered.take() {
            Some((generation, pixels)) if generation == self.generation && !self.rendering() => {
                Some(pixels)
            }
            other => {
                self.rendered = other;
                None
            }
        }
    }
}

impl Drop for OperationSession {
    fn drop(&mut self) {
        if let Some((_, cancel, _)) = &self.running {
            cancel.cancel();
        }
    }
}

/// What the parameter dialog asks for this frame.
enum DialogResponse {
    None,
    Changed,
    /// The picture switched between the result and the layer as it was.
    Redraw,
    Commit,
    Cancel,
}

impl App {
    fn operation_context(&self) -> OperationContext {
        let editor = &self.tab().editor;
        OperationContext::for_editor(editor, self.palette.primary(), self.palette.secondary(), 0)
    }

    fn colors_and_seed(&self) -> (Pixel, Pixel, u64) {
        (self.palette.primary(), self.palette.secondary(), 0)
    }

    /// Runs the entry `id`: at once when it has no dialog, otherwise by
    /// opening its dialog over a previewed canvas.
    pub(super) fn run_operation(&mut self, ctx: &egui::Context, id: &OperationId) {
        let Some(operation) = self.operations.get(id.as_str()).cloned() else {
            return;
        };
        self.commit_active_session();
        match operation.descriptor().dialog {
            DialogKind::None => {
                let params = ParamBag::new();
                self.apply_operation(operation.as_ref(), &params);
            }
            // Levels draws its own dialog, and Curves will; until then every
            // other dialog comes from the schema.
            DialogKind::Schema | DialogKind::Native(_) => {
                let context = self.operation_context();
                let tab = self.tab();
                let source = match tab.editor.active_pixels() {
                    Ok(source) => source,
                    Err(error) => {
                        self.report(Err(error), "");
                        return;
                    }
                };
                let mut session = OperationSession::new(
                    operation,
                    context,
                    source,
                    tab.editor.selection.as_ref(),
                );
                session.start_render(ctx);
                self.tab_mut().session = Some(ActiveSession::Operation(Box::new(session)));
            }
        }
    }

    /// Applies `operation` with `params` as one history entry and remembers it
    /// for Repeat.
    fn apply_operation(&mut self, operation: &dyn Operation, params: &ParamBag) {
        self.finish_opacity();
        let colors = self.colors_and_seed();
        let result = apply_to_editor(
            &mut self.tab_mut().editor,
            operation,
            colors,
            params,
            &CancelToken::default(),
        );
        match result {
            Ok(changed) => {
                self.remember(operation, params);
                if changed.is_some() {
                    self.finish_change(Ok(true));
                }
            }
            Err(error) => self.report(Err(error), ""),
        }
        self.tab_mut().editor.mark_full_refresh();
    }

    /// Makes `operation` the target of Repeat, if it allows it.
    fn remember(&mut self, operation: &dyn Operation, params: &ParamBag) {
        let descriptor = operation.descriptor();
        if descriptor.supports_repeat {
            self.last_operation = Some(LastOperation {
                id: descriptor.id.clone(),
                params: params.clone(),
            });
        }
    }

    /// Applies the last entry again with the same parameters, without a dialog.
    pub(super) fn repeat_operation(&mut self) {
        let Some(last) = self.last_operation.clone() else {
            return;
        };
        let Some(operation) = self.operations.get(last.id.as_str()).cloned() else {
            return;
        };
        self.commit_active_session();
        self.apply_operation(operation.as_ref(), &last.params);
    }

    /// Commits the operation session as one history entry: its finished
    /// render when it has one for the current parameters, otherwise a render
    /// made now.
    pub(super) fn commit_operation(&mut self, mut session: Box<OperationSession>) {
        let params = session.params.clone();
        let operation = session.operation.clone();
        let finished = session.take_finished();
        drop(session);
        let Some(after) = finished else {
            self.apply_operation(operation.as_ref(), &params);
            return;
        };
        self.finish_opacity();
        let label = operation.descriptor().label_key;
        let result = self.tab_mut().editor.commit_layer_preview(after, label);
        if result.is_ok() {
            self.remember(operation.as_ref(), &params);
        }
        self.finish_change(result);
        self.tab_mut().editor.mark_full_refresh();
    }

    /// Collects finished previews of the active operation session.
    pub(super) fn poll_operation_preview(&mut self, ctx: &egui::Context) {
        let tab = self.tab_mut();
        if let Some(ActiveSession::Operation(session)) = tab.session.as_mut()
            && session.poll(ctx)
        {
            tab.editor.mark_full_refresh();
        }
    }

    /// The Adjustments or Effects menu, built from the registry: native entries
    /// in their order, then those of packages, by category where they have one.
    pub(super) fn operation_menu(&mut self, ui: &mut egui::Ui, kind: OperationKind) {
        if kind == OperationKind::Effect {
            let label = self.last_operation.as_ref().and_then(|last| {
                let operation = self.operations.get(last.id.as_str())?;
                Some(i18n::format(
                    "repeat-operation-named",
                    &[&tr(operation.descriptor().label_key)],
                ))
            });
            let enabled = label.is_some();
            let label = label.unwrap_or_else(|| tr("repeat-operation").to_owned());
            let hint = self
                .shortcuts
                .hint(super::shortcuts::Command::RepeatOperation);
            if ui
                .add_enabled(enabled, egui::Button::new(label).shortcut_text(hint))
                .clicked()
            {
                self.repeat_operation();
                ui.close();
            }
        }
        let entries: Vec<Arc<dyn Operation>> = self.operations.of_kind(kind).cloned().collect();
        let (native, external): (Vec<_>, Vec<_>) = entries.into_iter().partition(|entry| {
            entry
                .descriptor()
                .id
                .as_str()
                .starts_with(super::operations::NATIVE_PREFIX)
        });
        let mut first = kind == OperationKind::Adjustment;
        for group in [native, external] {
            if group.is_empty() {
                continue;
            }
            if !first {
                ui.separator();
            }
            first = false;
            let mut categories: Vec<String> = Vec::new();
            for entry in &group {
                match &entry.descriptor().category_key {
                    Some(category)
                        if !categories.iter().any(|known| known == category.as_ref()) =>
                    {
                        categories.push(category.to_string());
                    }
                    _ => {}
                }
            }
            for entry in group
                .iter()
                .filter(|entry| entry.descriptor().category_key.is_none())
            {
                self.operation_item(ui, entry.as_ref());
            }
            for category in categories {
                ui.menu_button(tr(&category), |ui| {
                    for entry in group.iter().filter(|entry| {
                        entry.descriptor().category_key.as_deref() == Some(category.as_str())
                    }) {
                        self.operation_item(ui, entry.as_ref());
                    }
                });
            }
        }
    }

    fn operation_item(&mut self, ui: &mut egui::Ui, operation: &dyn Operation) {
        let descriptor = operation.descriptor();
        let label = match descriptor.dialog {
            DialogKind::None => tr(descriptor.label_key).to_owned(),
            DialogKind::Schema | DialogKind::Native(_) => format!("{}…", tr(descriptor.label_key)),
        };
        let hint = self.shortcuts.operation_hint(&descriptor.id);
        if ui
            .add(egui::Button::new(label).shortcut_text(hint))
            .clicked()
        {
            ui.close();
            let id = descriptor.id.clone();
            self.run_operation(ui.ctx(), &id);
        }
    }

    /// The parameter dialog of the active operation session.
    pub(super) fn operation_dialog(&mut self, ctx: &egui::Context) {
        let Some(ActiveSession::Operation(session)) = self.tab_mut().session.as_mut() else {
            return;
        };
        let response = operation_dialog(ctx, session);
        match response {
            DialogResponse::None => {}
            DialogResponse::Changed => session.start_render(ctx),
            DialogResponse::Redraw => {
                self.tab_mut().editor.mark_full_refresh();
                ctx.request_repaint();
            }
            DialogResponse::Commit => {
                if let Some(ActiveSession::Operation(session)) = self.tab_mut().session.take() {
                    self.commit_operation(session);
                }
            }
            DialogResponse::Cancel => {
                self.tab_mut().session = None;
                self.tab_mut().editor.mark_full_refresh();
                ctx.request_repaint();
            }
        }
    }
}

fn operation_dialog(ctx: &egui::Context, session: &mut OperationSession) -> DialogResponse {
    let schema = session.operation.schema().clone();
    let response = modal_over_preview(ctx, "operation_dialog").show(ctx, |ui| {
        let chrome = Chrome::new(ui, "operation_dialog", 340.0);
        let close = chrome.header(ui, tr(session.label_key()));
        let mut changed = match &mut session.levels {
            Some(levels) => levels.ui(ui, &mut session.params),
            None => schema_ui(ui, &schema, &mut session.params),
        };
        if let Some(error) = &session.error {
            ui.colored_label(ui.visuals().error_fg_color, error.as_str());
        }
        let rendering = session.rendering();
        let mut redraw = false;
        let clicked = chrome.footer(
            ui,
            |ui| {
                redraw = ui.checkbox(&mut session.preview, tr("preview")).changed();
                if let Some(levels) = &session.levels
                    && ui.button(tr("levels-auto")).clicked()
                {
                    levels.auto(&mut session.params);
                    changed = true;
                }
                if rendering {
                    ui.spinner();
                }
            },
            &[
                Button::new(tr("reset")),
                Button::new(tr("cancel")),
                Button::primary(tr("ok")),
            ],
        );
        chrome.end(ui);
        let reset = clicked == Some(0);
        if reset {
            session.params = schema.defaults();
        }
        (
            changed || reset,
            clicked == Some(2),
            close || clicked == Some(1),
            redraw,
        )
    });
    let (changed, ok, cancel, redraw) = response.inner;
    if ok {
        DialogResponse::Commit
    } else if cancel || escaped(&response) {
        DialogResponse::Cancel
    } else if changed {
        DialogResponse::Changed
    } else if redraw {
        DialogResponse::Redraw
    } else {
        DialogResponse::None
    }
}

/// Draws the controls of `schema` and returns whether a parameter changed.
pub(super) fn schema_ui(ui: &mut egui::Ui, schema: &UiSchema, params: &mut ParamBag) -> bool {
    let mut changed = false;
    nodes_ui(ui, &schema.nodes, params, &mut changed);
    changed
}

fn nodes_ui(ui: &mut egui::Ui, nodes: &[UiNode], params: &mut ParamBag, changed: &mut bool) {
    for node in nodes {
        match node {
            UiNode::Section {
                title_key,
                children,
            } => {
                ui.collapsing(tr(title_key), |ui| nodes_ui(ui, children, params, changed));
            }
            UiNode::Row(children) => {
                ui.horizontal(|ui| nodes_ui(ui, children, params, changed));
            }
            UiNode::Separator => {
                ui.separator();
            }
            UiNode::Info { text_key } => {
                ui.weak(tr(text_key));
            }
            UiNode::Control(control) => {
                let enabled = control
                    .enabled_if
                    .as_ref()
                    .is_none_or(|(key, value)| params.get(key) == Some(*value));
                ui.add_enabled_ui(enabled, |ui| {
                    *changed |= control_ui(ui, control, params);
                });
            }
            UiNode::Linked { toggle, children } => {
                let before = params.clone();
                nodes_ui(ui, children, params, changed);
                if params.bool(&toggle.key).unwrap_or(true) {
                    link(children, &before, params);
                }
                *changed |= control_ui(ui, toggle, params);
            }
        }
    }
}

/// Gives every number control among `children` the value that one of them
/// just took, as linked controls move together.
pub(super) fn link(children: &[UiNode], before: &ParamBag, params: &mut ParamBag) {
    let linked = UiSchema {
        nodes: children.to_vec(),
    };
    let keys: Vec<_> = linked
        .controls()
        .filter(|control| {
            matches!(
                control.kind,
                ControlKind::Int { .. } | ControlKind::Float { .. }
            )
        })
        .map(|control| control.key.clone())
        .collect();
    let moved = keys.iter().find_map(|key| {
        let now = params.get(key)?;
        (before.get(key) != Some(now)).then_some(now)
    });
    if let Some(value) = moved {
        for key in keys {
            params.set(key, value);
        }
    }
}

/// The width of a number control's row: its label and value, then its slider.
const NUMBER_ROW_WIDTH: f32 = 300.0;

/// A number control as a row with its label at the left and its value and a
/// button that restores the default at the right, above a slider as wide as
/// the row; `None` for other controls, or whether the value changed.
fn number_row(
    ui: &mut egui::Ui,
    control: &ControlSpec,
    value: &mut ParamValue,
    default: ParamValue,
) -> Option<bool> {
    let before = *value;
    let label = tr(&control.label_key);
    let row = |ui: &mut egui::Ui, add_value: &mut dyn FnMut(&mut egui::Ui)| {
        ui.allocate_ui_with_layout(
            egui::vec2(NUMBER_ROW_WIDTH, ui.spacing().interact_size.y),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(egui::RichText::new(label).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add_value);
            },
        );
    };
    let slider_width = |ui: &mut egui::Ui| ui.spacing_mut().slider_width = NUMBER_ROW_WIDTH;
    match (&control.kind, &mut *value) {
        (
            ControlKind::Float {
                min, max, decimals, ..
            },
            ParamValue::Float(number),
        ) => {
            let decimals = usize::from(*decimals);
            let default = match default {
                ParamValue::Float(default) => default,
                _ => *number,
            };
            row(ui, &mut |ui| {
                reset_button(ui, number, default);
                ui.add(
                    egui::DragValue::new(number)
                        .range(*min..=*max)
                        .fixed_decimals(decimals)
                        .speed(f64::from(*max - *min) / 300.0),
                );
            });
            slider_width(ui);
            ui.add(
                egui::Slider::new(number, *min..=*max)
                    .show_value(false)
                    .clamping(egui::SliderClamping::Always),
            );
        }
        (ControlKind::Int { min, max, .. }, ParamValue::Int(number)) => {
            let default = match default {
                ParamValue::Int(default) => default,
                _ => *number,
            };
            row(ui, &mut |ui| {
                reset_button(ui, number, default);
                ui.add(egui::DragValue::new(number).range(*min..=*max));
            });
            slider_width(ui);
            ui.add(
                egui::Slider::new(number, *min..=*max)
                    .show_value(false)
                    .clamping(egui::SliderClamping::Always),
            );
        }
        _ => return None,
    }
    Some(before != *value)
}

/// A button that restores `number` to `default`.
fn reset_button<T: Copy + PartialEq>(ui: &mut egui::Ui, number: &mut T, default: T) {
    if ui
        .add_enabled(*number != default, egui::Button::new(tr("reset-glyph")))
        .on_hover_text(tr("reset-to-default"))
        .clicked()
    {
        *number = default;
    }
}

/// One control with its label above it and a button that restores its default.
fn control_ui(ui: &mut egui::Ui, control: &ControlSpec, params: &mut ParamBag) -> bool {
    let default = control.kind.default_value();
    let mut value = params.get(&control.key).unwrap_or(default);
    let before = value;
    if let Some(changed) = number_row(ui, control, &mut value, default) {
        if !changed {
            return false;
        }
        params.set(control.key.clone(), value);
        return true;
    }
    if !control.label_key.is_empty() && !matches!(control.kind, ControlKind::Checkbox { .. }) {
        ui.label(tr(&control.label_key));
    }
    ui.horizontal(|ui| {
        match (&control.kind, &mut value) {
            (ControlKind::Checkbox { .. }, ParamValue::Bool(checked)) => {
                ui.checkbox(checked, tr(&control.label_key));
            }
            (ControlKind::Choice { option_keys, .. }, ParamValue::Choice(index)) => {
                let selected = option_keys.get(*index as usize).map_or("", |key| tr(key));
                egui::ComboBox::from_id_salt(control.key.as_ref())
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        for (option, key) in option_keys.iter().enumerate() {
                            ui.selectable_value(index, option as u32, tr(key));
                        }
                    });
            }
            (ControlKind::Color { alpha, .. }, ParamValue::Rgba(rgba)) => {
                let mut color =
                    egui::Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]);
                let alpha = if *alpha {
                    egui::color_picker::Alpha::OnlyBlend
                } else {
                    egui::color_picker::Alpha::Opaque
                };
                if egui::color_picker::color_edit_button_srgba(ui, &mut color, alpha).changed() {
                    *rgba = color.to_srgba_unmultiplied();
                }
            }
            (ControlKind::Seed { .. }, ParamValue::Seed(seed)) => {
                ui.add(egui::DragValue::new(seed));
                if ui.button(tr("reseed")).clicked() {
                    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                }
            }
            _ => {}
        }
        if ui
            .add_enabled(value != default, egui::Button::new(tr("reset-glyph")))
            .on_hover_text(tr("reset-to-default"))
            .clicked()
        {
            value = default;
        }
    });
    if value == before {
        return false;
    }
    params.set(control.key.clone(), value);
    true
}
