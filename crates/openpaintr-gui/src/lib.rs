//! The OpenPaintR editor window.

#![deny(unsafe_code)]

mod app_settings;
mod canvas;
mod clipboard;
mod clipboard_actions;
mod colors;
mod command_bar;
mod commands;
mod credits;
mod dialogs;
mod file_actions;
mod file_dialog;
mod flash;
mod geometry_dialogs;
mod history_budget;
mod i18n;
mod icon_atlas;
mod levels_dialog;
mod menus;
mod mouse_shortcuts;
mod operation_ui;
mod panels;
mod preview;
mod session;
mod session_handles;
mod shortcuts;
mod storage;
mod theme;
mod thumbnails;
mod tool_icons;
mod tool_options;
mod tool_settings;
mod tools;
mod transform;
mod view;
mod widgets;
mod window_chrome;
mod workspace;

// The engine's modules, under the names the interface knows them by.
use app_settings::GlobalSettings;
use clipboard_actions::PasteResizeDialog;
use colors::ColorPalette;
use dialogs::{LayerPropertiesDialog, RecentFiles, SaveOptionsDialog};
use eframe::egui;
use eframe::egui::{
    Align, Color32, ColorImage, Rect, RichText, TextureHandle, TextureOptions, TextureWrapMode,
    vec2,
};
use file_actions::new_document;
use geometry_dialogs::SizeDialog;
use history_budget::HistoryBudget;
use i18n::text as tr;
use openpaintr_codecs::Registry;
use openpaintr_core::{Document, Pixel};
use openpaintr_engine::{
    drag, editor, engine_messages, floating, geometry, gradient_tool, operations, paint,
    render_settings, scripts, selection, text_tool, tolerance, transform_state, vector_tools,
};
use panels::layers::{LayerCard, LayerDrag};
use selection::{Combine, Point, Selection, Shape};
use session::ActiveSession;
use shortcuts::{Command, OperationAction, ShortcutDialog, Shortcuts};
use std::io;
use std::sync::Arc;
use text_tool::FontCatalog;
use theme::CARD_GAP;
use tool_settings::ToolSettings;
use view::{ZOOM_IN_FACTOR, ZOOM_OUT_FACTOR};
use widgets::translated;
use widgets::{enum_combo, max_canvas_side};
use workspace::{Action, DocumentTab, PendingClose};

const APP_NAME: &str = "OpenPaintR";
const CANVAS_ID: &str = "document_canvas";
const LAYERS_ID: &str = "layers_card_focus";
const DEFAULT_SIZE: (u32, u32) = (640, 480);
const DEFAULT_PRIMARY: [u8; 3] = [103, 75, 195];
const DEFAULT_SECONDARY: [u8; 3] = [255, 255, 255];
const MAX_BRUSH_DIAMETER: u32 = 96;
const MAX_OUTLINE_THICKNESS: u32 = 64;

fn linux_backend_choice(
    explicit_backend: Option<&str>,
    is_wsl: bool,
    has_x11_display: bool,
) -> Option<bool> {
    match explicit_backend.map(str::trim) {
        Some(backend) if backend.eq_ignore_ascii_case("x11") => Some(true),
        Some(backend) if backend.eq_ignore_ascii_case("wayland") => Some(false),
        _ if is_wsl && has_x11_display => Some(true),
        _ => None,
    }
}

/// Opens the editor and runs it until its window closes.
pub fn run() -> io::Result<()> {
    let locale = i18n::Locale::load();
    let document = locale.with(|| new_document(DEFAULT_SIZE.0, DEFAULT_SIZE.1))?;
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("openpaintr")
            .with_decorations(false)
            .with_transparent(true)
            .with_inner_size([1120.0, 760.0])
            .with_min_inner_size([720.0, 480.0]),
        ..Default::default()
    };
    #[cfg(target_os = "linux")]
    {
        use winit::platform::{
            wayland::EventLoopBuilderExtWayland as _, x11::EventLoopBuilderExtX11 as _,
        };
        let explicit = std::env::var("OPENPAINTR_BACKEND")
            .ok()
            .or_else(|| std::env::var("OPENPAINT_BACKEND").ok())
            .or_else(|| std::env::var("RUSTPDN_BACKEND").ok())
            .or_else(|| std::env::var("WINIT_UNIX_BACKEND").ok());
        let is_wsl = std::env::var_os("WSL_INTEROP").is_some()
            || std::env::var_os("WSL_DISTRO_NAME").is_some()
            || std::env::var_os("WSL2_GUI_APPS_ENABLED").is_some();
        let has_x11 = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
        // WSLg's Weston compositor leaves SCTK's fallback CSD subsurfaces at their
        // windowed geometry when fullscreen/maximizing; use WSLg's X11 RAIL bridge.
        if let Some(use_x11) = linux_backend_choice(explicit.as_deref(), is_wsl, has_x11) {
            options.event_loop_builder = Some(Box::new(move |builder| {
                if use_x11 {
                    builder.with_x11();
                } else {
                    builder.with_wayland();
                }
            }));
        }
    }
    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |creation| {
            let mut app = App::with_settings(&creation.egui_ctx, document, GlobalSettings::load());
            app.history_budget = app.settings.history_memory.budget();
            #[cfg(target_os = "linux")]
            app.clipboard.attach_window(creation);
            app.locale = locale;
            creation.egui_ctx.set_fonts(i18n::fonts(locale));
            app.font_catalog = FontCatalog::preferring(locale.prefers_simplified_chinese());
            app.locale.with(|| {
                app.shortcuts =
                    Shortcuts::from_user_files(OperationAction::from_registry(&app.operations));
                if let Some(error) = &app.shortcuts.storage_error {
                    let message = i18n::format("shortcuts-error", &[error]);
                    app.show_error(message);
                }
                app.recent = RecentFiles::from_user_files();
                app.palette = ColorPalette::from_user_files(DEFAULT_PRIMARY, DEFAULT_SECONDARY);
            });
            Ok(Box::new(app))
        }),
    )
    .map_err(|error| io::Error::other(error.to_string()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Brush,
    Pencil,
    Bucket,
    Eraser,
    Eyedropper,
    CloneStamp,
    Recolor,
    Gradient,
    LineCurve,
    DrawShape,
    Text,
    Select(Shape),
    Lasso,
    Wand,
    Pan,
    Zoom,
}

impl Tool {
    fn shortcut(self) -> Command {
        match self {
            Self::Brush => Command::Brush,
            Self::Pencil => Command::Pencil,
            Self::Bucket => Command::Bucket,
            Self::Eraser => Command::Eraser,
            Self::Eyedropper => Command::Eyedropper,
            Self::CloneStamp => Command::CloneStamp,
            Self::Recolor => Command::Recolor,
            Self::Gradient => Command::Gradient,
            Self::LineCurve => Command::LineCurve,
            Self::DrawShape => Command::Shape,
            Self::Text => Command::Text,
            Self::Select(Shape::Rectangle) => Command::Rectangle,
            Self::Select(Shape::Ellipse) => Command::Ellipse,
            Self::Lasso => Command::Lasso,
            Self::Wand => Command::Wand,
            Self::Pan => Command::Pan,
            Self::Zoom => Command::Zoom,
        }
    }

    fn label(self) -> &'static str {
        tr(self.label_key())
    }

    fn label_key(self) -> &'static str {
        match self {
            Self::Brush => "brush",
            Self::Pencil => "pencil",
            Self::Bucket => "bucket",
            Self::Eraser => "eraser",
            Self::Eyedropper => "eyedropper",
            Self::CloneStamp => "clone-stamp",
            Self::Recolor => "recolor",
            Self::Gradient => "gradient",
            Self::LineCurve => "line-curve",
            Self::DrawShape => "shapes",
            Self::Text => "text",
            Self::Select(Shape::Rectangle) => "rectangle-select",
            Self::Select(Shape::Ellipse) => "ellipse-select",
            Self::Lasso => "lasso",
            Self::Wand => "magic-wand",
            Self::Pan => "hand",
            Self::Zoom => "zoom",
        }
    }
}

struct App {
    locale: i18n::Locale,
    tabs: Vec<DocumentTab>,
    active_tab: usize,
    shortcuts: Shortcuts,
    shortcut_dialog: Option<ShortcutDialog>,
    /// Whether the Credits window is open.
    credits_open: bool,
    recent: RecentFiles,
    clipboard: clipboard::Clipboard,
    size_dialog: Option<SizeDialog>,
    save_dialog: Option<SaveOptionsDialog>,
    paste_resize_dialog: Option<PasteResizeDialog>,
    /// The file formats that open and save.
    formats: Arc<Registry>,
    /// Every adjustment and effect.
    operations: Arc<operations::Registry>,
    /// What Repeat applies again.
    last_operation: Option<operations::LastOperation>,
    layer_dialog: Option<LayerPropertiesDialog>,
    /// Shows the system's file dialogs.
    show_file_dialog: file_dialog::Show,
    file_dialog: Option<file_dialog::Pending>,
    /// What a dialog starts from: the window it belongs to.
    dialog_base: rfd::AsyncFileDialog,
    palette: ColorPalette,
    colors_open: bool,
    history_open: bool,
    inspector_open: bool,
    tool_rail_open: bool,
    tool: Tool,
    last_paint_tool: Tool,
    tool_size_popup: bool,
    tool_settings: ToolSettings,
    recolor_target: Option<Pixel>,
    font_catalog: FontCatalog,
    settings: GlobalSettings,
    checker: TextureHandle,
    history_budget: HistoryBudget,
    notice: Option<(String, bool)>,
    error_flash: Option<flash::Flash>,
    pending_close: Option<PendingClose>,
    new_size: Option<(u32, u32)>,
    allow_close: bool,
    fullscreen: bool,
    observed_fullscreen: Option<bool>,
    color_popup_rect: Option<Rect>,
    layers_clicked: bool,
    layer_drag: Option<LayerDrag>,
    layer_card: LayerCard,
}

impl App {
    #[cfg(test)]
    fn new(ctx: &egui::Context, document: Document) -> Self {
        Self::with_settings(ctx, document, GlobalSettings::default())
    }

    fn with_settings(ctx: &egui::Context, document: Document, settings: GlobalSettings) -> Self {
        settings.theme.apply(ctx);
        let light = Color32::from_gray(215);
        let dark = Color32::from_gray(172);
        let checker = ctx.load_texture(
            tr("transparency"),
            ColorImage::new([2, 2], vec![light, dark, dark, light]),
            TextureOptions {
                wrap_mode: TextureWrapMode::Repeat,
                ..TextureOptions::NEAREST
            },
        );
        let operations = Arc::new(operations::Registry::builtin());
        Self {
            locale: i18n::Locale::default(),
            tabs: vec![DocumentTab::new(document, String::new(), None)],
            active_tab: 0,
            shortcuts: Shortcuts::with_operations(OperationAction::from_registry(&operations)),
            shortcut_dialog: None,
            credits_open: false,
            recent: RecentFiles::default(),
            clipboard: clipboard::Clipboard::new(),
            size_dialog: None,
            save_dialog: None,
            paste_resize_dialog: None,
            formats: Arc::new(Registry::builtin()),
            operations,
            last_operation: None,
            layer_dialog: None,
            show_file_dialog: file_dialog::system(),
            file_dialog: None,
            dialog_base: rfd::AsyncFileDialog::new(),
            palette: ColorPalette::new(DEFAULT_PRIMARY, DEFAULT_SECONDARY),
            colors_open: false,
            history_open: true,
            inspector_open: true,
            tool_rail_open: true,
            tool: Tool::Brush,
            last_paint_tool: Tool::Brush,
            tool_size_popup: false,
            tool_settings: ToolSettings::default(),
            recolor_target: None,
            font_catalog: FontCatalog::new(),
            settings,
            checker,
            history_budget: HistoryBudget::default(),
            notice: None,
            error_flash: None,
            pending_close: None,
            new_size: None,
            allow_close: false,
            fullscreen: false,
            observed_fullscreen: None,
            color_popup_rect: None,
            layers_clicked: false,
            layer_drag: None,
            layer_card: LayerCard::default(),
        }
    }

    fn finish_opacity(&mut self) {
        let tab = self.tab_mut();
        if let Some((layer, before)) = tab.opacity_edit.take() {
            tab.editor.record_layer_meta(layer, before, "opacity");
        }
    }

    fn flush_edits(&mut self) {
        self.finish_opacity();
        self.tab_mut().editor.finish_stroke();
        self.commit_active_session();
    }

    fn finish_change(&mut self, result: io::Result<bool>) {
        if let Err(error) = result {
            self.report(Err(error), "");
        }
    }

    fn report(&mut self, result: io::Result<()>, success: &str) {
        match result {
            Ok(()) if success.is_empty() => self.notice = None,
            Ok(()) => self.notice = Some((success.into(), false)),
            Err(error) => self.show_error(i18n::error_message(&error)),
        }
    }

    /// Alerts the user: shows an error in the status bar and flashes it. Every
    /// error goes through here.
    fn show_error(&mut self, message: String) {
        self.notice = Some((message, true));
        self.error_flash = Some(flash::Flash::default());
    }

    fn inspector(&mut self, ui: &mut egui::Ui) {
        let available = ui.available_height();
        let layers_height = if self.history_open {
            (available * 0.57).round()
        } else {
            (available - 56.0).max(160.0)
        };
        self.layers(ui, layers_height);
        self.history(ui);
    }

    fn combine_selector(&mut self, ui: &mut egui::Ui) {
        enum_combo(
            ui,
            "selection_combine",
            None,
            &mut self.tool_settings.selection_combine,
            &Combine::ALL,
            translated(Combine::label_key),
        );
    }

    fn commit_selection_with(
        &mut self,
        selection: io::Result<Selection>,
        mode: Combine,
        label: &'static str,
    ) {
        match selection.and_then(|selection| self.selection_candidate(selection, mode)) {
            Ok(selection) => self.tab_mut().editor.set_selection(Some(selection), label),
            Err(error) => self.report(Err(error), ""),
        }
    }

    fn selection_candidate(&self, selection: Selection, mode: Combine) -> io::Result<Selection> {
        let editor = &self.tab().editor;
        let size = editor.document.dimensions();
        selection
            .feather_with_aa(
                size,
                self.tool_settings.selection_feather,
                self.settings.antialiasing,
            )?
            .combine(editor.selection.as_ref(), size, mode)
    }

    fn wand(&self, seed: Point, contiguous: bool) -> io::Result<Selection> {
        let tab = self.tab();
        let size = tab.editor.document.dimensions();
        let source = tab
            .editor
            .sample_buffer(self.tool_settings.wand_composite)?;
        Selection::wand(
            size,
            seed,
            self.tool_settings.color_tolerance,
            self.tool_settings.alpha_match,
            contiguous,
            |(x, y)| source[y as usize * size.0 as usize + x as usize],
        )
    }

    pub fn has_active_session(&self) -> bool {
        self.tab().session.is_some()
    }

    pub fn commit_active_session(&mut self) {
        let Some(mut session) = self.tab_mut().session.take() else {
            self.tab_mut().session_creation = None;
            return;
        };
        self.tab_mut().session_creation = None;
        match session {
            ActiveSession::Transform(transform) => {
                self.commit_transform(transform);
                return;
            }
            ActiveSession::CanvasResize(cr) => {
                if cr.preview_size != cr.original {
                    let selected = self.tab().editor.selected;
                    let result =
                        geometry::canvas_size(&self.tab().editor.document, cr.preview_size, (0, 0));
                    self.install_geometry(result, selected, "canvas-size");
                } else {
                    self.tab_mut().editor.mark_full_refresh();
                }
                return;
            }
            ActiveSession::Text(ref text) if text.text.trim().is_empty() => return,
            // Only OK applies an adjustment or effect; closing or saving the
            // document while its dialog is open discards it.
            ActiveSession::Operation(_) => {
                self.tab_mut().editor.mark_full_refresh();
                return;
            }
            _ => {}
        }
        let size = self.tab().editor.document.dimensions();
        let rendering = self.settings;
        let label = session.commit_label();
        let preview = {
            let tab = &mut self.tabs[self.active_tab];
            let layer = tab.editor.selected;
            let selection = tab.editor.selection.as_ref();
            tab.editor.document.layer_pixels(layer).and_then(|src| {
                let fonts = &mut self.font_catalog;
                session.render_layer_preview(fonts, src, size, selection, rendering)
            })
        };
        if let Some(after) = preview {
            let result = self.tab_mut().editor.commit_layer_preview(after, label);
            self.finish_change(result);
            self.tab_mut().editor.mark_full_refresh();
        }
    }

    fn activate_tool(&mut self, tool: Tool) {
        if self.tool != tool {
            self.finish_opacity();
            self.commit_active_session();
            if matches!(
                self.tool,
                Tool::Brush
                    | Tool::Pencil
                    | Tool::Eraser
                    | Tool::CloneStamp
                    | Tool::Recolor
                    | Tool::Bucket
            ) {
                self.last_paint_tool = self.tool;
            }
            self.tab_mut().clear_gestures();
            self.tool = tool;
        }
        self.shortcuts.remember_tool(tool.shortcut());
    }

    fn clear_canvas_selection(&mut self) {
        let tab = self.tab_mut();
        tab.selection_gesture = None;
        tab.selection_path.clear();
        tab.stroke_gesture = None;
        tab.editor.set_selection(None, "deselect");
    }

    fn bucket_fill(&mut self, seed: Point, color: Pixel, contiguous: bool) {
        self.finish_opacity();
        let (primary, secondary) = if color == self.palette.secondary()
            && self.palette.primary() != self.palette.secondary()
        {
            self.palette.pair(true)
        } else {
            (color, self.palette.secondary())
        };
        let pattern = self.tool_settings.fill_pattern;
        let blend = self.tool_settings.stroke_blend;
        let tolerance = self.tool_settings.color_tolerance;
        let alpha_mode = self.tool_settings.alpha_match;
        let composite = self.tool_settings.bucket_composite;
        let aa_mode = self.settings.antialiasing;
        let result = self.tab_mut().editor.bucket_fill(
            seed, primary, secondary, pattern, blend, tolerance, alpha_mode, contiguous, composite,
            aa_mode,
        );
        self.finish_change(result);
    }

    fn paint_selection(&mut self, erase: bool) {
        self.finish_opacity();
        let (color, label) = if erase {
            (Pixel::default(), "erase-selection")
        } else {
            (self.palette.primary(), "fill-selection")
        };
        let result = self.tab_mut().editor.fill_selection(color, label);
        self.finish_change(result);
    }

    fn has_modal_open(&self) -> bool {
        self.pending_close.is_some()
            || self.file_dialog.is_some()
            || self.new_size.is_some()
            || self.size_dialog.is_some()
            || self.save_dialog.is_some()
            || self.paste_resize_dialog.is_some()
            || self.layer_dialog.is_some()
            || self.shortcut_dialog.is_some()
            || self.credits_open
            || matches!(self.tab().session, Some(ActiveSession::Operation(_)))
    }
}

fn arrow_key_dir(input: &egui::InputState) -> (i64, i64) {
    let mut dx = 0_i64;
    let mut dy = 0_i64;
    if input.key_pressed(egui::Key::ArrowLeft) {
        dx -= 1;
    }
    if input.key_pressed(egui::Key::ArrowRight) {
        dx += 1;
    }
    if input.key_pressed(egui::Key::ArrowUp) {
        dy -= 1;
    }
    if input.key_pressed(egui::Key::ArrowDown) {
        dy += 1;
    }
    (dx, dy)
}

impl App {
    fn cancel_active_session(&mut self, ctx: &egui::Context) {
        let tab = self.tab_mut();
        tab.session_creation = None;
        if let Some(session) = tab.session.take() {
            if let ActiveSession::Transform(transform) = session
                && transform.floating.is_some()
            {
                let _ = tab.editor.undo();
            }
            tab.editor.mark_full_refresh();
            ctx.request_repaint();
        }
    }

    fn ui_frame(&mut self, ctx: &egui::Context) {
        self.locale.with(|| self.localized_frame(ctx));
    }

    fn localized_frame(&mut self, ctx: &egui::Context) {
        self.poll_file_dialog(ctx);
        if let Some(error) = self.palette.take_save_error() {
            self.show_error(i18n::format("palette-save-error", &[&error]));
        }
        if let Some(error) = self.recent.take_save_error() {
            self.show_error(i18n::format("recent-save-error", &[&error]));
        }
        let os_fullscreen = ctx.input(|input| input.viewport().fullscreen);
        if os_fullscreen != self.observed_fullscreen {
            self.observed_fullscreen = os_fullscreen;
            if let Some(full) = os_fullscreen {
                self.fullscreen = full;
            }
        }
        if !ctx.input(|input| input.pointer.primary_down()) {
            self.finish_opacity();
        }
        if ctx.input(|input| input.viewport().close_requested()) && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            // The document of an open file dialog stays.
            if self.file_dialog.is_none() {
                self.request(ctx, Action::Close);
            }
        }
        let mut handled_session_key = false;
        // In the layers card, Escape is the card's own key.
        // A session started from the card takes the keyboard back.
        if self.layers_clicked && self.has_active_session() {
            self.release_layers_card(ctx);
        }
        let card_keys = self.layer_card.rename.is_some()
            || (self.layers_clicked
                && !self.colors_open
                && ctx.memory(|memory| memory.has_focus(egui::Id::new(LAYERS_ID))));
        let escape = !self.has_modal_open()
            && !card_keys
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escape {
            if self.colors_open {
                self.colors_open = false;
                self.color_popup_rect = None;
                ctx.request_repaint();
            } else if self.has_active_session() {
                self.cancel_active_session(ctx);
            } else {
                self.clear_canvas_selection();
                ctx.request_repaint();
            }
            handled_session_key = true;
        }
        if !escape
            && !self.has_modal_open()
            && !ctx.wants_keyboard_input()
            && self
                .tab()
                .session
                .as_ref()
                .is_some_and(|s| s.as_text().is_some())
        {
            let mut text_changed = false;
            let mut commit_text = false;
            let mut inserted = String::new();
            let mut backspace = false;
            let (shift_enter, plain_enter) = ctx.input(|input| {
                (
                    input.key_pressed(egui::Key::Enter) && input.modifiers.shift,
                    input.key_pressed(egui::Key::Enter)
                        && !input.modifiers.shift
                        && !input.modifiers.ctrl
                        && !input.modifiers.alt,
                )
            });
            if shift_enter {
                inserted.push('\n');
            } else if plain_enter {
                commit_text = true;
            } else {
                ctx.input(|input| {
                    if !input.modifiers.ctrl && !input.modifiers.alt && !input.modifiers.command {
                        for event in &input.events {
                            if let egui::Event::Text(s) = event {
                                inserted.push_str(s);
                            }
                        }
                        if input.key_pressed(egui::Key::Backspace) {
                            backspace = true;
                        }
                    }
                });
            }
            if commit_text {
                self.commit_active_session();
                ctx.request_repaint();
            } else if let Some(text) = self
                .tab_mut()
                .session
                .as_mut()
                .and_then(ActiveSession::as_text_mut)
            {
                if backspace && text.text.pop().is_some() {
                    text_changed = true;
                }
                if !inserted.is_empty() {
                    text.text.push_str(&inserted);
                    text_changed = true;
                }
                let (dx, dy) = ctx.input(|input| {
                    if !input.modifiers.ctrl && !input.modifiers.command {
                        return (0.0_f32, 0.0_f32);
                    }
                    let (ax, ay) = arrow_key_dir(input);
                    (ax as f32 * 5.0, ay as f32 * 5.0)
                });
                if dx != 0.0 || dy != 0.0 {
                    text.nudge(dx, dy);
                    text_changed = true;
                }
                if text_changed {
                    self.tab_mut().editor.mark_full_refresh();
                    ctx.request_repaint();
                }
            }
            let has_shortcut_mod =
                ctx.input(|i| i.modifiers.ctrl || i.modifiers.alt || i.modifiers.command);
            handled_session_key = !has_shortcut_mod;
        } else if !escape
            && !self.has_modal_open()
            && !ctx.wants_keyboard_input()
            && let Some(prev_ctrl) = self
                .tab()
                .session
                .as_ref()
                .and_then(ActiveSession::as_canvas_resize)
                .map(|cr| cr.prev_ctrl)
        {
            let cur_ctrl = ctx.input(|input| input.modifiers.ctrl);
            let ctrl_just_pressed = !prev_ctrl && cur_ctrl;
            if let Some(cr) = self
                .tab_mut()
                .session
                .as_mut()
                .and_then(ActiveSession::as_canvas_resize_mut)
            {
                cr.prev_ctrl = cur_ctrl;
            }
            if ctrl_just_pressed || ctx.input(|input| input.key_pressed(egui::Key::Enter)) {
                self.commit_active_session();
                ctx.request_repaint();
            } else {
                let limit = i64::from(max_canvas_side(ctx));
                let (dx, dy) = ctx.input(|input| {
                    let step = if input.modifiers.shift { 10 } else { 1 };
                    let (ax, ay) = arrow_key_dir(input);
                    (ax * step, ay * step)
                });
                if (dx != 0 || dy != 0)
                    && let Some(cr) = self
                        .tab_mut()
                        .session
                        .as_mut()
                        .and_then(ActiveSession::as_canvas_resize_mut)
                {
                    cr.preview_size.0 = (i64::from(cr.preview_size.0) + dx).clamp(1, limit) as u32;
                    cr.preview_size.1 = (i64::from(cr.preview_size.1) + dy).clamp(1, limit) as u32;
                    ctx.request_repaint();
                }
            }
            handled_session_key = true;
        } else if !escape
            && self.has_active_session()
            && !self.has_modal_open()
            && !ctx.wants_keyboard_input()
        {
            if ctx.input(|input| input.key_pressed(egui::Key::Enter)) {
                self.commit_active_session();
                ctx.request_repaint();
                handled_session_key = true;
            } else {
                let (dx, dy) = ctx.input(|input| {
                    let step = if input.modifiers.ctrl || input.modifiers.command {
                        10.0_f32
                    } else {
                        1.0_f32
                    };
                    let (ax, ay) = arrow_key_dir(input);
                    (ax as f32 * step, ay as f32 * step)
                });
                if dx != 0.0 || dy != 0.0 {
                    let tab = self.tab_mut();
                    if let Some(session) = tab.session.as_mut() {
                        session.nudge(dx, dy);
                    }
                    tab.editor.mark_full_refresh();
                    ctx.request_repaint();
                    handled_session_key = true;
                }
            }
        }
        let focus = ctx.memory(|memory| memory.focused());
        let layers_focused = self.layers_clicked && focus == Some(egui::Id::new(LAYERS_ID));
        let editor_shortcuts = focus.is_none_or(|id| id == egui::Id::new(CANVAS_ID));
        if !handled_session_key
            && !self.has_modal_open()
            && (editor_shortcuts || (layers_focused && !egui::Popup::is_any_open(ctx)))
            && !ctx.input(|input| input.pointer.any_down())
        {
            for command in self.shortcuts.commands(ctx, layers_focused) {
                if let Some(transform) = self
                    .tab()
                    .session
                    .as_ref()
                    .and_then(ActiveSession::as_transform)
                    && command != Command::Deselect
                    && (!transform.affine.is_identity()
                        || !matches!(command, Command::MovePixels | Command::MoveMask))
                {
                    continue;
                }
                self.execute_command(ctx, command);
                if self.has_modal_open() {
                    break;
                }
            }
            // A transform in progress ignores them, as it ignores commands.
            let transforming = self
                .tab()
                .session
                .as_ref()
                .and_then(ActiveSession::as_transform)
                .is_some_and(|transform| !transform.affine.is_identity());
            if !self.has_modal_open() && !transforming {
                for id in self.shortcuts.operations(ctx, layers_focused) {
                    self.run_operation(ctx, &id);
                    if self.has_modal_open() {
                        break;
                    }
                }
            }
        }

        let workspace_frame = egui::Frame::new().fill(self.settings.theme.workspace());
        let window_radius = window_chrome::corner_radius(ctx, self.fullscreen);

        window_chrome::resize_edges(ctx, self.fullscreen);

        egui::TopBottomPanel::top("menubar")
            .frame(
                egui::Frame::new()
                    .fill(self.settings.theme.menubar_fill())
                    .corner_radius(egui::CornerRadius {
                        nw: window_radius,
                        ne: window_radius,
                        sw: 0,
                        se: 0,
                    })
                    .inner_margin(egui::Margin::symmetric(8, 3)),
            )
            .show_separator_line(false)
            .show(ctx, |ui| self.menu_bar(ui));

        egui::TopBottomPanel::top("command_bar")
            .frame(
                egui::Frame::new()
                    .fill(self.settings.theme.toolbar_fill())
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        self.settings.theme.border_color(),
                    ))
                    .inner_margin(egui::Margin::symmetric(10, 5)),
            )
            .show_separator_line(false)
            .show(ctx, |ui| self.command_bar(ui));

        let ribbon_frame = egui::Frame::new()
            .fill(self.settings.theme.toolbar_fill())
            .stroke(egui::Stroke::new(
                1.0_f32,
                self.settings.theme.border_color(),
            ))
            .inner_margin(egui::Margin::symmetric(6, 4));
        let ribbon = egui::TopBottomPanel::top("color_ribbon")
            // Include the stroke in the initial clip height and let the content size the panel.
            .default_height(colors::RIBBON_CONTENT_HEIGHT + ribbon_frame.total_margin().sum().y)
            .frame(ribbon_frame)
            .show_separator_line(false)
            .show(ctx, |ui| {
                colors::ribbon(
                    ui,
                    &mut self.palette,
                    self.colors_open,
                    &self.shortcuts.mouse,
                    self.settings.theme,
                    &self.checker,
                )
            })
            .inner;
        if ribbon.toggle_clicked {
            self.colors_open = !self.colors_open;
            if !self.colors_open {
                self.color_popup_rect = None;
            }
            ctx.request_repaint();
        }

        egui::TopBottomPanel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(self.settings.theme.status_fill())
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        self.settings.theme.border_color(),
                    ))
                    .corner_radius(egui::CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: window_radius,
                        se: window_radius,
                    })
                    .inner_margin(egui::Margin::symmetric(10, 4)),
            )
            .show_separator_line(false)
            .show(ctx, |ui| {
                use tool_icons::{ActionIcon, icon_button};
                ui.horizontal(|ui| {
                    if let Some((notice, error)) = &self.notice {
                        let theme = self.settings.theme;
                        let mut color = if *error {
                            theme.error()
                        } else {
                            theme.accent()
                        };
                        let mut fill = Color32::TRANSPARENT;
                        if *error && let Some(flash) = &mut self.error_flash {
                            match flash.inverted(ui.ctx()) {
                                Some(true) => (color, fill) = (theme.status_fill(), color),
                                Some(false) => {}
                                None => self.error_flash = None,
                            }
                        }
                        // The frame is always present so that the text never moves.
                        egui::Frame::new()
                            .fill(fill)
                            .corner_radius(3)
                            .inner_margin(egui::Margin::symmetric(4, 0))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(notice).size(12.0).color(color))
                                        .truncate(),
                                )
                                .on_hover_text(notice);
                            });
                    } else {
                        ui.label(self.settings.theme.muted_label(tr("ready")));
                    }

                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if icon_button(
                            ui,
                            self.settings.theme,
                            ActionIcon::ZoomIn,
                            true,
                            false,
                            vec2(20.0, 20.0),
                            tr("zoom-enlarge"),
                        )
                        .clicked()
                        {
                            self.step_zoom(ZOOM_IN_FACTOR);
                        }
                        let mut scale = self.tab().display_zoom * 100.0;
                        ui.spacing_mut().slider_width = 76.0;
                        if ui
                            .add(
                                egui::Slider::new(&mut scale, 1.0..=3200.0)
                                    .logarithmic(true)
                                    .show_value(false)
                                    .clamping(egui::SliderClamping::Edits),
                            )
                            .on_hover_text(tr("continuous-zoom"))
                            .changed()
                        {
                            self.tab_mut().zoom = Some(scale / 100.0);
                        }
                        if icon_button(
                            ui,
                            self.settings.theme,
                            ActionIcon::ZoomOut,
                            true,
                            false,
                            vec2(20.0, 20.0),
                            tr("zoom-out"),
                        )
                        .clicked()
                        {
                            self.step_zoom(ZOOM_OUT_FACTOR);
                        }
                        ui.menu_button(
                            RichText::new(format!("{:.0}%", self.tab().display_zoom * 100.0))
                                .size(12.0)
                                .color(self.settings.theme.text_primary()),
                            |ui| {
                                if ui.button(tr("fit-window")).clicked() {
                                    let tab = self.tab_mut();
                                    tab.zoom = None;
                                    tab.view.centered = false;
                                    ui.close();
                                }
                                if ui.button(tr("zoom-actual")).clicked() {
                                    self.tab_mut().zoom = Some(1.0);
                                    ui.close();
                                }
                                if ui.button("200%").clicked() {
                                    self.tab_mut().zoom = Some(2.0);
                                    ui.close();
                                }
                            },
                        );

                        ui.separator();
                        let tab = self.tab();
                        if let Some(coords) = tab.view.coords(&tab.editor.document) {
                            ui.label(self.settings.theme.muted_label(coords));
                            ui.separator();
                        }
                        ui.label(
                            self.settings
                                .theme
                                .muted_label(tab.view.dimensions(&tab.editor.document)),
                        );
                    });
                });
            });

        let tool_rail_width = if self.tool_rail_open { 78.0 } else { 30.0 };
        egui::SidePanel::left("tool_rail")
            .exact_width(tool_rail_width)
            .show_separator_line(false)
            .frame(workspace_frame.inner_margin(egui::Margin {
                left: CARD_GAP,
                right: 0,
                top: CARD_GAP,
                bottom: CARD_GAP,
            }))
            .show(ctx, |ui| {
                if self.tool_rail_open {
                    self.tool_rail(ui);
                } else {
                    ui.vertical_centered(|ui| {
                        ui.add_space(4.0);
                        if tool_icons::icon_button(
                            ui,
                            self.settings.theme,
                            tool_icons::ActionIcon::ChevronRight,
                            true,
                            false,
                            vec2(22.0, 22.0),
                            tr("expand-tools-panel"),
                        )
                        .clicked()
                        {
                            self.tool_rail_open = true;
                            ui.ctx().request_repaint();
                        }
                    });
                }
            });

        let inspector_width = if self.inspector_open { 246.0 } else { 30.0 };
        egui::SidePanel::right("inspector")
            .exact_width(inspector_width)
            .show_separator_line(false)
            .frame(workspace_frame.inner_margin(egui::Margin {
                left: 0,
                right: CARD_GAP,
                top: CARD_GAP,
                bottom: CARD_GAP,
            }))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = f32::from(CARD_GAP);
                if self.inspector_open {
                    self.inspector(ui);
                } else {
                    ui.vertical_centered(|ui| {
                        ui.add_space(4.0);
                        if tool_icons::icon_button(
                            ui,
                            self.settings.theme,
                            tool_icons::ActionIcon::ChevronLeft,
                            true,
                            false,
                            vec2(22.0, 22.0),
                            tr("expand-layers-panel"),
                        )
                        .clicked()
                        {
                            self.inspector_open = true;
                            ui.ctx().request_repaint();
                        }
                    });
                }
            });

        egui::CentralPanel::default()
            .frame(workspace_frame.inner_margin(egui::Margin::symmetric(CARD_GAP, 4)))
            .show(ctx, |ui| {
                self.workspace_tabs(ui);
                ui.add_space(2.0);
                self.poll_operation_preview(ctx);
                self.refresh_image(ctx);
                let zoom = self.canvas(ui);
                if zoom != self.tab().display_zoom {
                    self.tab_mut().display_zoom = zoom;
                    ctx.request_repaint();
                }
            });
        self.trim_histories();
        // After the canvas, whose composite the tab thumbnail samples.
        self.refresh_thumbnails(ctx);
        self.color_dropdown_popup(ctx, ribbon);
        self.dialogs(ctx);
        self.paste_resize_dialog(ctx);
        self.geometry_dialogs(ctx);
        self.file_dialog_blocker(ctx);
        self.operation_dialog(ctx);
        if self.credits_open {
            self.credits_open = credits::show(ctx);
        }
        if let Some(mut dialog) = self.shortcut_dialog.take()
            && !self.shortcuts.settings(ctx, &mut dialog)
        {
            self.shortcut_dialog = Some(dialog);
        }
        window_chrome::window_border(ctx, self.settings.theme, self.fullscreen);
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::TRANSPARENT.to_array()
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.remember_window(frame);
        #[cfg(target_os = "linux")]
        self.clipboard.poll();
        self.ui_frame(ctx);
    }
}

#[cfg(test)]
mod tests;
