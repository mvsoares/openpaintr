use super::dialog_chrome::{Button, Chrome};
use super::file_actions::SaveAim;
use super::file_actions::new_document;
use super::i18n::text as tr;
use super::storage::{
    JSON_LIMIT, JsonWrite, UserFile, atomic_write_bytes, exe_adjacent, migrate, read_json,
    state_file, write_json_atomic,
};
use super::theme::CARD_CORNER_RADIUS;
use super::widgets::{
    blend_mode_combo, dimension_inputs, enum_combo_box, max_canvas_side, opacity_slider,
    paint_thumbnail, pixels_to_color_image,
};
use super::{App, MAX_BRUSH_DIAMETER, i18n, window_chrome};
use eframe::egui;
use eframe::egui::{Color32, TextureHandle, TextureOptions};
use openpaintr_codecs::{OptionKind, Value};
use openpaintr_core::LayerMeta;
use openpaintr_core::{Document, Pixel, ThumbnailGrid, is_valid_layer_name};
use openpaintr_engine::files::SaveFormat;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use std::{io, thread};

const RECENT_FILE: &str = "recent.json";
/// The name used beside the executable by earlier versions.
const LEGACY_RECENT_FILE: &str = "recentes.json";
const MAX_RECENT: usize = 10;

pub(super) fn modal(ctx: &egui::Context, id: &str) -> egui::Modal {
    let modal = movable(ctx, id);
    let fullscreen = ctx.input(|input| input.viewport().fullscreen.unwrap_or(false));
    let radius = window_chrome::corner_radius(ctx, fullscreen);
    // Keep the shaded area inside the rounded window while retaining the modal's input blocker.
    ctx.layer_painter(modal.area.layer()).rect_filled(
        ctx.content_rect(),
        radius,
        modal.backdrop_color,
    );
    unshaded(modal, ctx)
}

/// A modal dialog that leaves what is behind it as it is, for dialogs whose
/// preview the picture shows, as Paint.NET's adjustments and effects do.
pub(super) fn modal_over_preview(ctx: &egui::Context, id: &str) -> egui::Modal {
    unshaded(movable(ctx, id), ctx)
}

/// The modal dialog `id`, where its header was dragged to; see [`drag`].
fn movable(ctx: &egui::Context, id: &str) -> egui::Modal {
    let id = egui::Id::new(id);
    let offset = ctx
        .data(|data| data.get_temp::<egui::Vec2>(offset_id(id)))
        .unwrap_or_default();
    let area = egui::Modal::default_area(id).anchor(egui::Align2::CENTER_CENTER, offset);
    egui::Modal::new(id).area(area)
}

/// Where a dialog sits, as an offset from the window's center.
fn offset_id(id: egui::Id) -> egui::Id {
    id.with("offset")
}

/// Moves the dialog `id` by `delta`, keeping it within the window.
pub(super) fn drag(ctx: &egui::Context, id: &str, delta: egui::Vec2) {
    if delta == egui::Vec2::ZERO {
        return;
    }
    let id = offset_id(egui::Id::new(id));
    let limit = ctx.content_rect().size() / 2.0;
    ctx.data_mut(|data| {
        let offset = data.get_temp_mut_or_default::<egui::Vec2>(id);
        *offset = (*offset + delta).clamp(-limit, limit);
    });
    ctx.request_repaint();
}

/// Whether the person left the dialog with Escape. Unlike egui's
/// `should_close`, a click outside it does nothing: as in Paint.NET, the dialog
/// waits for an answer.
pub(super) fn escaped<T>(response: &egui::ModalResponse<T>) -> bool {
    let ctx = &response.response.ctx;
    response.response.should_close()
        || (response.is_top_modal
            && !response.any_popup_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
}

fn unshaded(modal: egui::Modal, ctx: &egui::Context) -> egui::Modal {
    modal
        .backdrop_color(Color32::TRANSPARENT)
        .frame(egui::Frame::popup(&ctx.style()).corner_radius(CARD_CORNER_RADIUS))
}

#[derive(Default)]
pub struct RecentFiles {
    path: Option<PathBuf>,
    pub entries: Vec<PathBuf>,
    save_error: Option<io::Error>,
}

impl RecentFiles {
    pub fn from_user_files() -> Self {
        state_file(RECENT_FILE).map_or_else(
            |_| Self::default(),
            |path| Self::load(migrate(path, exe_adjacent(LEGACY_RECENT_FILE), JSON_LIMIT)),
        )
    }

    fn load(file: UserFile) -> Self {
        Self {
            entries: read_json::<Vec<PathBuf>>(&file.read_from).unwrap_or_default(),
            path: Some(file.path),
            save_error: file.migration_error,
        }
    }

    /// The latest failure to save or migrate the list, once.
    pub fn take_save_error(&mut self) -> Option<io::Error> {
        self.save_error.take()
    }

    pub fn push(&mut self, path: PathBuf) {
        self.entries.retain(|existing| existing != &path);
        self.entries.insert(0, path);
        self.entries.truncate(MAX_RECENT);
        self.save();
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.save();
    }

    fn save(&mut self) {
        if let Some(path) = &self.path
            && let Err(error) = write_json_atomic(path, &self.entries, JsonWrite::PRETTY)
        {
            self.save_error = Some(error);
        }
    }
}

/// Quiet time after the last change before the size is estimated again.
const ESTIMATE_DELAY: f64 = 0.2;
const PREVIEW_SIDE: u32 = 160;

/// A document encoded in one format, and the preview of that encoding.
struct Estimate {
    bytes: io::Result<Vec<u8>>,
    preview: Option<(u32, u32, Vec<Pixel>)>,
}

fn estimate(format: &SaveFormat, document: &Document) -> Estimate {
    let preview =
        document
            .composite_thumbnail(PREVIEW_SIDE)
            .ok()
            .map(|(width, height, mut pixels)| {
                format.codec.preview(&format.options, &mut pixels);
                (width, height, pixels)
            });
    Estimate {
        bytes: format.encode(document),
        preview,
    }
}

/// The controls of a format's save options; returns whether one changed.
fn save_options(ui: &mut egui::Ui, format: &mut SaveFormat) -> bool {
    let codec = Arc::clone(&format.codec);
    let specs = codec.options();
    let mut changed = false;
    for spec in specs {
        if let Some(heading) = spec.heading_key {
            ui.label(tr(heading));
        }
        let mut value = format
            .options
            .get(spec.key)
            .cloned()
            .unwrap_or_else(|| spec.default_value());
        let label = tr(spec.label_key);
        let edited = match (&spec.kind, &mut value) {
            (OptionKind::Integer { min, max, .. }, Value::Integer(number)) => ui
                .add(egui::Slider::new(number, *min..=*max).text(label))
                .changed(),
            (OptionKind::Choice { choices, .. }, Value::Choice(chosen)) => {
                let values: Vec<_> = choices.iter().map(|choice| choice.value).collect();
                enum_combo_box(
                    ui,
                    egui::ComboBox::new(spec.label_key, label),
                    chosen,
                    &values,
                    |value| {
                        let choice = choices.iter().find(|choice| choice.value == value);
                        choice.map_or("", |choice| tr(choice.label_key))
                    },
                )
            }
            (OptionKind::Toggle { .. }, Value::Toggle(on)) => ui.checkbox(on, label).changed(),
            (OptionKind::Color { .. }, Value::Color(color)) => {
                ui.horizontal(|ui| {
                    let edited = ui.color_edit_button_srgb(color).changed();
                    ui.label(label);
                    edited
                })
                .inner
            }
            // The value is not of the option's kind: nothing to edit.
            _ => false,
        };
        if edited && format.options.set(specs, spec.key, value).is_ok() {
            changed = true;
        }
    }
    changed
}

pub struct SaveOptionsDialog {
    pub path: PathBuf,
    pub format: SaveFormat,
    pub needs_overwrite_confirm: bool,
    pub overwrite_confirmed: bool,
    /// Whether the file becomes the document's, rather than a copy of it.
    pub for_document: bool,
    /// The document as it was when the dialog opened; nothing edits it while
    /// the dialog is up.
    snapshot: Option<Arc<Document>>,
    /// Counts format changes, to recognize outdated estimates.
    generation: u64,
    /// When the format last changed; `None` once its estimate has started.
    changed_at: Option<f64>,
    /// The generation being estimated on a worker thread.
    running: Option<(u64, Receiver<Estimate>)>,
    /// The encoding of the current format.
    encoded: Option<Vec<u8>>,
    preview: Option<TextureHandle>,
    error: Option<String>,
}

impl SaveOptionsDialog {
    pub fn new(
        path: PathBuf,
        format: SaveFormat,
        needs_overwrite_confirm: bool,
        document: &Document,
        ctx: &egui::Context,
    ) -> Self {
        let (snapshot, error) = match document.snapshot() {
            Ok(snapshot) => (Some(Arc::new(snapshot)), None),
            Err(error) => (None, Some(super::i18n::error_message(&error))),
        };
        let mut dialog = Self {
            path,
            format,
            needs_overwrite_confirm,
            overwrite_confirmed: !needs_overwrite_confirm,
            for_document: false,
            snapshot,
            generation: 0,
            changed_at: None,
            running: None,
            encoded: None,
            preview: None,
            error,
        };
        dialog.for_document = dialog.is_project();
        dialog.start_estimate(ctx);
        dialog
    }

    /// Size of the current format's encoding, once estimated.
    #[cfg(test)]
    pub fn encoded_len(&self) -> Option<usize> {
        self.encoded.as_ref().map(Vec::len)
    }

    pub fn is_project(&self) -> bool {
        self.format.codec.format().keeps_document()
    }

    /// Notes a change of format at time `now`.
    pub fn format_changed(&mut self, now: f64) {
        self.generation += 1;
        self.changed_at = Some(now);
        self.encoded = None;
        self.error = None;
    }

    fn start_estimate(&mut self, ctx: &egui::Context) {
        let Some(document) = self.snapshot.clone() else {
            return;
        };
        let (sender, receiver) = mpsc::channel();
        let (format, repaint) = (self.format.clone(), ctx.clone());
        let spawned = thread::Builder::new()
            .name("save-estimate".into())
            .spawn(move || {
                // The dialog may have closed meanwhile.
                let _ = sender.send(estimate(&format, &document));
                repaint.request_repaint();
            });
        match spawned {
            Ok(_) => self.running = Some((self.generation, receiver)),
            Err(error) => self.error = Some(super::i18n::error_message(&error)),
        }
        self.changed_at = None;
    }

    /// Collects a finished estimate and starts the next one when due.
    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Some((generation, receiver)) = &self.running {
            match receiver.try_recv() {
                Ok(estimate) => {
                    if *generation == self.generation {
                        self.apply(ctx, estimate);
                    }
                    self.running = None;
                }
                Err(TryRecvError::Disconnected) => self.running = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        // One estimate at a time, so that a long drag doesn't pile them up.
        if self.running.is_none()
            && let Some(changed_at) = self.changed_at
        {
            let wait = changed_at + ESTIMATE_DELAY - ctx.input(|input| input.time);
            if wait <= 0.0 {
                self.start_estimate(ctx);
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64(wait));
            }
        }
    }

    fn apply(&mut self, ctx: &egui::Context, estimate: Estimate) {
        match estimate.bytes {
            Ok(bytes) => self.encoded = Some(bytes),
            Err(error) => self.error = Some(super::i18n::error_message(&error)),
        }
        if let Some((width, height, pixels)) = estimate.preview {
            let image = pixels_to_color_image(width as usize, height as usize, &pixels);
            self.preview = Some(ctx.load_texture("save_preview", image, TextureOptions::LINEAR));
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, checker: &TextureHandle) -> SaveDialogAction {
        self.poll(ctx);
        let document = self.snapshot.clone();
        let mut changed = false;
        let response = modal(ctx, "save_options").show(ctx, |ui| {
            let width = (ctx.content_rect().width() - 40.0).clamp(320.0, 480.0);
            ui.set_width(width);
            let chrome = Chrome::new(ui, "save_options", width);
            let format = self.format.codec.format();
            let key = if self.for_document {
                "save-format-title"
            } else {
                "export-format-title"
            };
            let extension = format.extensions.first().copied().unwrap_or_default();
            let close = chrome.header(ui, &super::i18n::format(key, &[&extension]));
            ui.weak(self.path.display().to_string());

            let (w, h) = document
                .as_ref()
                .map_or((1, 1), |document| document.dimensions());
            ui.horizontal(|ui| {
                // Reserved while the first preview is computed, so nothing moves.
                let grid = ThumbnailGrid::new(w, h, PREVIEW_SIDE);
                let size = egui::vec2(grid.width as f32, grid.height as f32);
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                if let Some(tex) = &self.preview {
                    let painter = ui.painter_at(rect);
                    paint_thumbnail(&painter, checker, tex.id(), rect, 0, None, 16.0);
                }
                ui.vertical(|ui| {
                    ui.label(super::i18n::format("dimensions", &[&w, &h]));
                    if self.format.codec.format().capabilities.layers
                        && let Some(document) = &document
                    {
                        ui.label(super::i18n::format(
                            "layer-count",
                            &[&document.layer_count()],
                        ));
                    }
                    if let Some(encoded) = &self.encoded {
                        ui.label(super::i18n::format(
                            "estimated-size",
                            &[&format_bytes(encoded.len())],
                        ));
                    } else if self.error.is_none() {
                        ui.weak(tr("estimating-size"));
                    }
                });
            });

            ui.separator();
            changed |= save_options(ui, &mut self.format);
            if let Some(document) = &document {
                for loss in self.format.codec.losses(document, &self.format.options) {
                    ui.colored_label(ui.visuals().warn_fg_color, tr(loss.message().key));
                }
            }

            if self.needs_overwrite_confirm {
                ui.checkbox(&mut self.overwrite_confirmed, tr("confirm-overwrite"));
            }
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            let clicked = chrome.footer(
                ui,
                |_| {},
                &[
                    Button::new(tr("cancel")),
                    Button::primary(tr("save"))
                        .enabled(self.error.is_none() && self.overwrite_confirmed),
                ],
            );
            chrome.end(ui);
            (clicked == Some(1), close || clicked == Some(0))
        });

        if changed {
            let now = ctx.input(|input| input.time);
            self.format_changed(now);
            ctx.request_repaint_after(Duration::from_secs_f64(ESTIMATE_DELAY));
        }
        let (save, cancel) = response.inner;
        if save {
            SaveDialogAction::Save
        } else if cancel || response.should_close() {
            SaveDialogAction::Cancel
        } else {
            SaveDialogAction::Open
        }
    }

    pub fn write_to_disk(&self) -> io::Result<()> {
        if let Some(encoded) = &self.encoded {
            return atomic_write_bytes(&self.path, encoded, true);
        }
        // Saved before the estimate finished: encode now.
        let document = self
            .snapshot
            .as_ref()
            .ok_or_else(|| io::Error::from(io::ErrorKind::OutOfMemory))?;
        atomic_write_bytes(&self.path, &self.format.encode(document)?, true)
    }
}

pub enum SaveDialogAction {
    Open,
    Save,
    Cancel,
}

pub struct LayerPropertiesDialog {
    pub layer: usize,
    pub original: LayerMeta,
    pub draft: LayerMeta,
    pub error: Option<String>,
}

impl LayerPropertiesDialog {
    pub fn new(layer: usize, meta: LayerMeta) -> Self {
        Self {
            layer,
            original: meta.clone(),
            draft: meta,
            error: None,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> LayerDialogAction {
        let mut live_changed = false;
        let response = modal(ctx, "layer_properties").show(ctx, |ui| {
            let width = (ctx.content_rect().width() - 40.0).clamp(280.0, 380.0);
            ui.set_width(width);
            let chrome = Chrome::new(ui, "layer_properties", width);
            let close = chrome.header(ui, tr("layer-properties"));
            ui.horizontal(|ui| {
                ui.label(tr("name"));
                if ui.text_edit_singleline(&mut self.draft.name).changed() {
                    self.error = None;
                }
            });
            if ui
                .checkbox(&mut self.draft.visible, tr("visible"))
                .changed()
            {
                live_changed = true;
            }
            live_changed |= ui
                .add(opacity_slider(&mut self.draft.opacity).text(tr("opacity")))
                .changed();
            live_changed |= blend_mode_combo(
                ui,
                egui::ComboBox::new("blend-mode", tr("blend-mode")),
                &mut self.draft.blend,
            );
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            let clicked = chrome.footer(
                ui,
                |_| {},
                &[Button::new(tr("cancel")), Button::primary(tr("ok"))],
            );
            chrome.end(ui);
            (clicked == Some(1), close || clicked == Some(0))
        });
        let (ok, cancel) = response.inner;
        if ok {
            if !is_valid_layer_name(&self.draft.name) {
                self.error = Some(tr("invalid-layer-name").into());
                LayerDialogAction::Open(live_changed)
            } else {
                LayerDialogAction::Confirm
            }
        } else if cancel || response.should_close() {
            LayerDialogAction::Cancel
        } else {
            LayerDialogAction::Open(live_changed)
        }
    }
}

pub enum LayerDialogAction {
    Open(bool),
    Confirm,
    Cancel,
}

pub(super) fn format_bytes(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

impl App {
    pub(super) fn dialogs(&mut self, ctx: &egui::Context) {
        if self.tool_size_popup {
            let mut open = true;
            egui::Window::new(tr("stroke-size"))
                .id(egui::Id::new("stroke_size"))
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.add(
                        egui::Slider::new(&mut self.tool_settings.diameter, 1..=MAX_BRUSH_DIAMETER)
                            .suffix(" px")
                            .text(tr("size")),
                    );
                });
            if !open {
                self.tool_size_popup = false;
            }
        }

        if let Some(pending) = &self.pending_close
            && !pending.waiting_save_dialog
        {
            let scope = pending.scope;
            let tab_index = pending.tab_index;
            let doc_name = self.tabs[tab_index].title();
            let needs_document = pending.needs_document;
            let response = modal(ctx, "discard").show(ctx, |ui| {
                let chrome = Chrome::new(ui, "discard", 360.0);
                let close = chrome.header(ui, &i18n::format("save-changes", &[&doc_name]));
                let save = if needs_document {
                    ui.label(tr("close-not-kept"));
                    tr("save-as-document")
                } else {
                    tr("save-continue")
                };
                let clicked = chrome.footer(
                    ui,
                    |_| {},
                    &[
                        Button::primary(save),
                        Button::new(tr("discard-continue")),
                        Button::new(tr("cancel")),
                    ],
                );
                chrome.end(ui);
                (
                    clicked == Some(0),
                    clicked == Some(1),
                    close || clicked == Some(2),
                )
            });
            let (save, discard, cancel) = response.inner;
            if discard {
                self.pending_close = None;
                self.advance_close_flow(ctx, scope, tab_index);
            } else if save {
                self.switch_tab(tab_index);
                let saved = if needs_document {
                    self.flush_edits();
                    self.prompt_save_options(ctx, SaveAim::Document);
                    false
                } else {
                    self.save_project(ctx, false)
                };
                if saved {
                    self.pending_close = None;
                    self.advance_close_flow(ctx, scope, tab_index);
                } else if (self.save_dialog.is_some() || self.file_dialog.is_some())
                    && let Some(p) = &mut self.pending_close
                {
                    p.waiting_save_dialog = true;
                }
            } else if cancel || response.should_close() {
                self.pending_close = None;
            }
        }

        if let Some(mut dialog) = self.save_dialog.take() {
            let action = dialog.show(ctx, &self.checker);
            match action {
                SaveDialogAction::Open => {
                    self.save_dialog = Some(dialog);
                }
                SaveDialogAction::Cancel => {
                    if let Some(pending) = &self.pending_close
                        && pending.waiting_save_dialog
                    {
                        self.pending_close = None;
                    }
                }
                SaveDialogAction::Save => {
                    let ok = self.confirm_save(dialog);
                    if let Some(pending) = self.pending_close.take()
                        && ok
                        && pending.waiting_save_dialog
                    {
                        // A save that left something out is asked about again.
                        if self.tabs[pending.tab_index].editor.has_unsaved_edits() {
                            self.begin_close_flow(ctx, pending.scope);
                        } else {
                            self.advance_close_flow(ctx, pending.scope, pending.tab_index);
                        }
                    }
                }
            }
        }

        if let Some(mut dialog) = self.layer_dialog.take() {
            match dialog.show(ctx) {
                LayerDialogAction::Open(live_changed) => {
                    if live_changed {
                        let layer = dialog.layer;
                        let mut preview_meta = dialog.draft.clone();
                        if !is_valid_layer_name(&preview_meta.name) {
                            preview_meta.name = dialog.original.name.clone();
                        }
                        let _ = self.tab_mut().editor.set_layer_meta(layer, preview_meta);
                    }
                    self.layer_dialog = Some(dialog);
                }
                LayerDialogAction::Confirm => {
                    let layer = dialog.layer;
                    let result = self.tab_mut().editor.set_layer_meta(layer, dialog.draft);
                    if result.is_ok() {
                        self.tab_mut().editor.record_layer_meta(
                            layer,
                            dialog.original,
                            "layer-properties",
                        );
                    }
                    self.report(result, "");
                }
                LayerDialogAction::Cancel => {
                    let _ = self
                        .tab_mut()
                        .editor
                        .set_layer_meta(dialog.layer, dialog.original);
                }
            }
        }

        if let Some((mut width, mut height)) = self.new_size {
            let limit = max_canvas_side(ctx);
            let response = modal(ctx, "new").show(ctx, |ui| {
                let chrome = Chrome::new(ui, "new", 320.0);
                let close = chrome.header(ui, tr("new-image"));
                ui.horizontal(|ui| {
                    dimension_inputs(ui, &mut width, &mut height, limit, true);
                });
                let clicked = chrome.footer(
                    ui,
                    |_| {},
                    &[Button::new(tr("cancel")), Button::primary(tr("create"))],
                );
                chrome.end(ui);
                (clicked == Some(1), close || clicked == Some(0))
            });
            if response.inner.0 {
                match new_document(width, height) {
                    Ok(document) => self.open_in_new_tab(document, String::new(), None),
                    Err(error) => self.report(Err(error), ""),
                }
                self.new_size = None;
            } else if response.inner.1 || response.should_close() {
                self.new_size = None;
            } else {
                self.new_size = Some((width, height));
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_files_migrate_and_report_failed_saves() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let legacy = temp.path().join(LEGACY_RECENT_FILE);
        std::fs::write(&legacy, r#"["/tmp/old.pdn"]"#)?;
        let new = temp.path().join("state").join(RECENT_FILE);
        let mut recent = RecentFiles::load(migrate(new.clone(), Some(legacy), JSON_LIMIT));
        assert_eq!(recent.entries, [PathBuf::from("/tmp/old.pdn")]);
        assert!(new.is_file() && recent.take_save_error().is_none());

        // A file where the directory should be makes every save fail.
        let blocker = temp.path().join("blocker");
        std::fs::write(&blocker, "")?;
        let mut recent = RecentFiles::load(migrate(blocker.join(RECENT_FILE), None, JSON_LIMIT));
        recent.push("/tmp/new.pdn".into());
        assert!(recent.take_save_error().is_some());
        assert!(recent.take_save_error().is_none());
        Ok(())
    }
}
