mod app_settings;
mod bucket_edges;
mod clipboard;
mod colors;
mod dialogs;
mod editor;
mod feather;
mod flash;
mod geometry;
mod glyph_outlines;
mod gradient_tool;
mod history_budget;
mod i18n;
mod icon_atlas;
mod mouse_shortcuts;
mod phase2;
mod preview;
mod selection;
mod session;
mod shortcuts;
mod storage;
mod stroke_raster;
mod text_tool;
mod theme;
mod thumbnails;
mod tolerance;
mod tool_icons;
mod tool_options;
mod transform;
mod vector_tools;
mod view;
mod widgets;
mod window_chrome;

use std::{
    fs::File,
    io::{self, BufReader},
    path::{Path, PathBuf},
};

use eframe::egui::{
    self, Align, Color32, ColorImage, PointerButton, Rect, RichText, TextureHandle, TextureOptions,
    TextureWrapMode, Vec2, pos2, vec2,
};
use openpaintr::{Document, Pixel, is_valid_layer_name};
use rfd::FileDialog;

use app_settings::{AaMode, GlobalSettings, TextStyle};
use colors::{ColorPalette, PaletteAction, paint_color_swatch};
use dialogs::{
    LayerDialogAction, LayerPropertiesDialog, RecentFiles, SaveDialogAction, SaveFormat,
    SaveOptionsDialog, format_bytes, modal,
};
use editor::{Editor, LayerMeta, StrokeSpec};
use gradient_tool::{
    GradientChannelMode, GradientParams, GradientRepeat, GradientSession, GradientShape, snap_if,
};
use history_budget::{HistoryBudget, HistoryMemory};
use i18n::text as tr;
use mouse_shortcuts::{MouseAction, Scope, Trigger};
use phase2::SizeDialog;
use preview::PreviewState;
use selection::{Combine, Point, Region, Selection, Shape};
use session::{
    ActiveSession, CanvasResizeDrag, CanvasResizeSession, SessionOutcome, rectangle_outline,
};
use shortcuts::{Command, ShortcutDialog, Shortcuts};
use text_tool::{FontCatalog, TextAlign, TextParams, TextSession};
use theme::{CARD_CORNER_RADIUS, CARD_GAP, Theme};
use thumbnails::Thumbnails;
use tolerance::{AlphaMatchMode, FillPattern, StrokeBlend};
use transform::TransformTarget;
use vector_tools::{
    CurveKind, DashPreset, LineCapStyle, LineCurveParams, LineCurveSession, ShapeFamily,
    ShapeFillMode, ShapeKind, ShapeParams, ShapeSession,
};
use view::{CanvasViewport, MAX_ZOOM, MIN_ZOOM, View, ZOOM_IN_FACTOR, ZOOM_OUT_FACTOR};
use widgets::{
    blend_mode_combo, dimension_inputs, enum_combo, max_canvas_side, max_texture_side,
    opacity_slider, paint_checker, paint_thumbnail, pixels_to_color_image,
};

const APP_NAME: &str = "OpenPaintR";
const CANVAS_ID: &str = "document_canvas";
const LAYERS_ID: &str = "layers_card_focus";
const DEFAULT_SIZE: (u32, u32) = (640, 480);
const PDN_EXT: &str = "pdn";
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

pub fn run() -> io::Result<()> {
    let locale = i18n::Locale::load();
    let document = locale.with(|| new_document(DEFAULT_SIZE.0, DEFAULT_SIZE.1))?;
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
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
            app.font_catalog = FontCatalog::for_locale(locale);
            app.locale.with(|| {
                app.shortcuts = Shortcuts::from_user_files();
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

#[derive(Clone, Copy)]
enum Action {
    New,
    Open,
    Close,
    CloseAll,
    CloseDocument,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CloseScope {
    Single,
    All,
    Exit,
}

struct PendingClose {
    scope: CloseScope,
    tab_index: usize,
    waiting_save_dialog: bool,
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

struct SelectionGesture {
    anchor: Point,
    anchor_f: Vec2,
    last_world: Vec2,
    button: PointerButton,
    combine: Combine,
    constrain: bool,
}

struct StrokeGesture {
    button: PointerButton,
    waiting_for_drag: bool,
}

struct PanGesture {
    button: PointerButton,
    last_position: Option<egui::Pos2>,
}

/// A layer card being dragged to another place in the list.
#[derive(Clone, Copy)]
struct LayerDrag {
    tab: usize,
    /// How many layers the document had.
    count: usize,
    layer: usize,
    /// How far below the card's top the pointer holds it.
    grab: f32,
    height: f32,
}

/// Where a dragged card is, and the place it would take, counted from the top.
#[derive(Clone, Copy)]
struct LayerPlace {
    top: f32,
    index: usize,
}

impl LayerDrag {
    /// Follows the pointer down a list starting at `list_top`. Beside the list,
    /// or without a pointer, the card goes back to where it came from.
    fn place(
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

struct DocumentTab {
    editor: Editor,
    name: String,
    project_path: Option<PathBuf>,
    zoom: Option<f32>,
    display_zoom: f32,
    view: View,
    session: Option<ActiveSession>,
    session_creation: Option<(PointerButton, Vec2)>,
    clone_anchor: Option<Point>,
    clone_offset: Option<(i64, i64)>,
    zoom_drag: Option<(PointerButton, egui::Pos2, f32, bool)>,
    image: Option<TextureHandle>,
    thumbnails: Thumbnails,
    /// What the texture shows while a session previews the active layer.
    preview: PreviewState,
    /// Orders tabs by when each was last active; the largest is the latest.
    activated: u64,
    selection_gesture: Option<SelectionGesture>,
    selection_path: Vec<Point>,
    stroke_gesture: Option<StrokeGesture>,
    pan_gesture: Option<PanGesture>,
    opacity_edit: Option<(usize, LayerMeta)>,
}

impl DocumentTab {
    fn new(document: Document, name: String, project_path: Option<PathBuf>) -> Self {
        Self {
            editor: Editor::new(document),
            name,
            project_path,
            zoom: None,
            display_zoom: 1.0,
            view: View::default(),
            session: None,
            session_creation: None,
            clone_anchor: None,
            clone_offset: None,
            zoom_drag: None,
            image: None,
            thumbnails: Thumbnails::default(),
            preview: PreviewState::default(),
            activated: 0,
            selection_gesture: None,
            selection_path: Vec::new(),
            stroke_gesture: None,
            pan_gesture: None,
            opacity_edit: None,
        }
    }

    fn title(&self) -> &str {
        if self.name.is_empty() {
            i18n::logical_text("untitled")
        } else {
            &self.name
        }
    }

    fn is_untouched_default(&self) -> bool {
        !self.editor.has_edits() && self.project_path.is_none() && self.name.is_empty()
    }

    fn clear_gestures(&mut self) {
        self.editor.finish_stroke();
        self.selection_gesture = None;
        self.selection_path.clear();
        self.stroke_gesture = None;
        self.zoom_drag = None;
        self.pan_gesture = None;
    }
}

struct App {
    locale: i18n::Locale,
    tabs: Vec<DocumentTab>,
    active_tab: usize,
    shortcuts: Shortcuts,
    shortcut_dialog: Option<ShortcutDialog>,
    recent: RecentFiles,
    clipboard: clipboard::Clipboard,
    size_dialog: Option<SizeDialog>,
    save_dialog: Option<SaveOptionsDialog>,
    layer_dialog: Option<LayerPropertiesDialog>,
    palette: ColorPalette,
    colors_open: bool,
    history_open: bool,
    diameter: u32,
    pencil_diameter: u32,
    hardness: u8,
    spacing: u8,
    fill_pattern: FillPattern,
    stroke_blend: StrokeBlend,
    tool: Tool,
    last_paint_tool: Tool,
    tool_size_popup: bool,
    selection_combine: Combine,
    selection_feather: u8,
    color_tolerance: u8,
    alpha_match: AlphaMatchMode,
    wand_contiguous: bool,
    wand_composite: bool,
    bucket_contiguous: bool,
    bucket_composite: bool,
    recolor_target: Option<Pixel>,
    eyedropper_composite: bool,
    eyedropper_stay: bool,
    // Per-tool options. `stroke_blend`, `fill_pattern` and `shape_thickness`
    // are shared between tools and stay the source of truth for those fields:
    // read these through `*_params()` so the shared values are applied.
    gradient: GradientParams,
    line_curve: LineCurveParams,
    shape: ShapeParams,
    text: TextParams,
    shape_thickness: u32,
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
        Self {
            locale: i18n::Locale::default(),
            tabs: vec![DocumentTab::new(document, String::new(), None)],
            active_tab: 0,
            shortcuts: Shortcuts::default(),
            shortcut_dialog: None,
            recent: RecentFiles::default(),
            clipboard: clipboard::Clipboard::new(),
            size_dialog: None,
            save_dialog: None,
            layer_dialog: None,
            palette: ColorPalette::new(DEFAULT_PRIMARY, DEFAULT_SECONDARY),
            colors_open: false,
            history_open: true,
            diameter: 12,
            pencil_diameter: 1,
            hardness: 100,
            spacing: 15,
            fill_pattern: FillPattern::Solid,
            stroke_blend: StrokeBlend::Normal,
            tool: Tool::Brush,
            last_paint_tool: Tool::Brush,
            tool_size_popup: false,
            selection_combine: Combine::Replace,
            selection_feather: 0,
            color_tolerance: 25,
            alpha_match: AlphaMatchMode::Premultiplied,
            wand_contiguous: true,
            wand_composite: false,
            bucket_contiguous: true,
            bucket_composite: false,
            recolor_target: None,
            eyedropper_composite: false,
            eyedropper_stay: true,
            gradient: GradientParams::default(),
            line_curve: LineCurveParams::default(),
            shape: ShapeParams::default(),
            text: TextParams::default(),
            shape_thickness: LineCurveParams::default().thickness,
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
        }
    }

    fn tab(&self) -> &DocumentTab {
        &self.tabs[self.active_tab]
    }

    fn tab_mut(&mut self) -> &mut DocumentTab {
        &mut self.tabs[self.active_tab]
    }

    fn finish_opacity(&mut self) {
        let tab = self.tab_mut();
        if let Some((layer, before)) = tab.opacity_edit.take() {
            tab.editor.record_layer_meta(layer, before, "opacity");
        }
    }

    fn switch_tab(&mut self, index: usize) {
        if index >= self.tabs.len() || index == self.active_tab {
            return;
        }
        self.finish_opacity();
        let tab = self.tab_mut();
        tab.editor.finish_stroke();
        tab.pan_gesture = None;
        self.active_tab = index;
        self.notice = None;
    }

    fn cycle_tab(&mut self, delta: isize) {
        if self.tabs.len() <= 1 {
            return;
        }
        let len = self.tabs.len() as isize;
        let next = (self.active_tab as isize + delta).rem_euclid(len) as usize;
        self.switch_tab(next);
    }

    fn reorder_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return;
        }
        let active = self.active_tab;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active_tab = if active == from {
            to
        } else if from < active && active <= to {
            active - 1
        } else if to <= active && active < from {
            active + 1
        } else {
            active
        };
    }

    fn open_in_new_tab(&mut self, document: Document, name: String, path: Option<PathBuf>) {
        self.finish_opacity();
        self.tab_mut().editor.finish_stroke();
        let tab = DocumentTab::new(document, name, path);
        if self.tabs.len() == 1 && self.tabs[0].is_untouched_default() {
            self.tabs[0] = tab;
            self.active_tab = 0;
        } else {
            self.tabs.push(tab);
            self.active_tab = self.tabs.len() - 1;
        }
        self.notice = None;
    }

    fn close_tab_at(&mut self, index: usize) {
        if self.tabs.len() <= 1 {
            match new_document(DEFAULT_SIZE.0, DEFAULT_SIZE.1) {
                Ok(document) => {
                    self.tabs[0] = DocumentTab::new(document, String::new(), None);
                    self.active_tab = 0;
                    self.notice = None;
                }
                Err(error) => self.report(Err(error), ""),
            }
            return;
        }
        self.tabs.remove(index);
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        } else if index < self.active_tab {
            self.active_tab -= 1;
        }
        self.notice = None;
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

    pub(super) fn toggle_layer_visibility(&mut self, layer: usize) {
        self.finish_opacity();
        let Some(before) = self.tab().editor.document.layer_properties(layer) else {
            return;
        };
        let result = self
            .tab_mut()
            .editor
            .set_properties(layer, (!before.0, before.1));
        if result.is_ok() {
            self.tab_mut().editor.record_properties(layer, before);
        }
        self.finish_geometry(result);
    }

    fn mark_project_saved(&mut self, path: PathBuf, update_project_path: bool) {
        let tab = self.tab_mut();
        tab.name = display_name(&path);
        if update_project_path {
            tab.project_path = Some(path.clone());
        }
        tab.editor.mark_saved();
        self.recent.push(path);
    }

    fn prompt_save_options(
        &mut self,
        ctx: &egui::Context,
        title: &str,
        filter_label: &str,
        ext: &str,
        bad_ext_key: &str,
        format: SaveFormat,
    ) -> bool {
        let base = Path::new(self.tab().title())
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_else(|| self.tab().title())
            .to_owned();
        if let Some(mut path) = FileDialog::new()
            .set_title(title)
            .add_filter(filter_label, &[ext])
            .set_file_name(format!("{base}.{ext}"))
            .save_file()
        {
            let extension_added = path.extension().is_none();
            if extension_added {
                path.set_extension(ext);
            }
            if !has_extension(&path, ext) {
                self.report(
                    Err(io::Error::new(io::ErrorKind::InvalidInput, tr(bad_ext_key))),
                    "",
                );
                return false;
            }
            let needs_confirm = extension_added && path.exists();
            self.save_dialog = Some(SaveOptionsDialog::new(
                path,
                format,
                needs_confirm,
                &self.tab().editor.document,
                ctx,
            ));
        }
        false
    }

    fn finish_empty_close(&mut self, ctx: &egui::Context, scope: CloseScope) {
        if scope == CloseScope::All {
            self.tabs.truncate(1);
            self.active_tab = 0;
            self.close_tab_at(0);
        } else {
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn request(&mut self, ctx: &egui::Context, action: Action) {
        self.flush_edits();
        match action {
            Action::New | Action::Open => self.perform(ctx, action),
            Action::CloseDocument => self.begin_close_flow(ctx, CloseScope::Single),
            Action::CloseAll => self.begin_close_flow(ctx, CloseScope::All),
            Action::Close => self.begin_close_flow(ctx, CloseScope::Exit),
        }
    }

    fn begin_close_flow(&mut self, ctx: &egui::Context, scope: CloseScope) {
        match scope {
            CloseScope::Single => {
                if self.tab().editor.has_unsaved_edits() {
                    self.pending_close = Some(PendingClose {
                        scope,
                        tab_index: self.active_tab,
                        waiting_save_dialog: false,
                    });
                } else {
                    self.close_tab_at(self.active_tab);
                }
            }
            CloseScope::All | CloseScope::Exit => {
                if let Some(dirty_idx) = self
                    .tabs
                    .iter()
                    .position(|tab| tab.editor.has_unsaved_edits())
                {
                    self.switch_tab(dirty_idx);
                    self.pending_close = Some(PendingClose {
                        scope,
                        tab_index: dirty_idx,
                        waiting_save_dialog: false,
                    });
                } else {
                    self.finish_empty_close(ctx, scope);
                }
            }
        }
    }

    fn advance_close_flow(&mut self, ctx: &egui::Context, scope: CloseScope, closed_idx: usize) {
        match scope {
            CloseScope::Single => {
                self.close_tab_at(closed_idx);
            }
            CloseScope::All | CloseScope::Exit => {
                if scope == CloseScope::All || self.tabs.len() > 1 {
                    self.close_tab_at(closed_idx);
                    if self.tabs.len() == 1
                        && self.tabs[0].is_untouched_default()
                        && scope == CloseScope::All
                    {
                        return;
                    }
                    if scope == CloseScope::All
                        && !self.tabs.iter().any(|t| t.editor.has_unsaved_edits())
                    {
                        self.finish_empty_close(ctx, CloseScope::All);
                        return;
                    }
                } else {
                    self.finish_empty_close(ctx, CloseScope::Exit);
                    return;
                }
                self.begin_close_flow(ctx, scope);
            }
        }
    }

    fn perform(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::New => self.new_size = Some(DEFAULT_SIZE),
            Action::Open => {
                if let Some(path) = pick_image_file(tr("open")) {
                    self.open_path(ctx, path);
                }
            }
            Action::CloseDocument | Action::CloseAll | Action::Close => {
                self.request(ctx, action);
            }
        }
    }

    fn open_path(&mut self, ctx: &egui::Context, path: PathBuf) {
        let result = (|| {
            let (document, pdn) = open_document(&path)?;
            let (width, height) = document.dimensions();
            let limit = max_texture_side(ctx);
            if (width.max(height) as usize) > limit {
                return Err(io::Error::other(i18n::format("canvas-limit", &[&limit])));
            }
            let name = display_name(&path);
            let stored_path = pdn.then(|| path.clone());
            self.recent.push(path);
            self.open_in_new_tab(document, name, stored_path);
            Ok(())
        })();
        self.report(result, tr("file-opened"));
    }

    fn import_layer_from_file(&mut self, ctx: &egui::Context) {
        if let Some(path) = pick_image_file(tr("import-layer-file")) {
            let result = (|| {
                let (imported, _) = open_document(&path)?;
                let cur = self.tab().editor.document.dimensions();
                let imp = imported.dimensions();
                let limit = max_texture_side(ctx);
                if (cur.0.max(imp.0).max(cur.1.max(imp.1)) as usize) > limit {
                    return Err(io::Error::other(i18n::format("canvas-limit", &[&limit])));
                }
                self.tab_mut().editor.import_document_layers(imported)
            })();
            self.finish_geometry(result);
        }
    }

    fn open_layer_properties(&mut self, layer: usize) {
        self.finish_opacity();
        self.tab_mut().editor.finish_stroke();
        if let Some(meta) = self.tab().editor.layer_meta(layer) {
            self.layer_dialog = Some(LayerPropertiesDialog::new(layer, meta));
        }
    }

    fn save_project(&mut self, ctx: &egui::Context, save_as: bool) -> bool {
        self.flush_edits();
        if !save_as && let Some(path) = self.tab().project_path.clone() {
            let result = write_pdn_atomically(&self.tab().editor.document, &path, true);
            let saved = result.is_ok();
            if saved {
                self.mark_project_saved(path, false);
            }
            self.report(result, tr("project-saved"));
            return saved;
        }
        self.prompt_save_options(
            ctx,
            tr("save-as"),
            tr("pdn-document"),
            PDN_EXT,
            "use-pdn",
            SaveFormat::pdn(),
        )
    }

    fn export(&mut self, ctx: &egui::Context) {
        self.flush_edits();
        self.prompt_save_options(
            ctx,
            tr("export-png"),
            tr("png-image"),
            "png",
            "use-png",
            SaveFormat::png(),
        );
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

    fn step_history(&mut self, redo: bool) {
        self.finish_opacity();
        self.commit_active_session();
        let result = if redo {
            self.tab_mut().editor.redo()
        } else {
            self.tab_mut().editor.undo()
        };
        self.finish_change(result);
    }

    fn file_menu(&mut self, ui: &mut egui::Ui) {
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

    fn set_history_memory(&mut self, choice: HistoryMemory) {
        self.settings.history_memory = choice;
        self.history_budget = choice.budget();
    }

    fn save_settings(&mut self) {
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

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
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

    fn main_menus(&mut self, ui: &mut egui::Ui) {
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

    fn command_icon_button(
        &self,
        ui: &mut egui::Ui,
        icon: tool_icons::ActionIcon,
        enabled: bool,
        label_key: &str,
        command: Command,
    ) -> bool {
        tool_icons::icon_button(
            ui,
            self.settings.theme,
            icon,
            enabled,
            false,
            vec2(26.0, 26.0),
            &self.shortcuts.tooltip(label_key, command),
        )
        .clicked()
    }

    fn command_bar(&mut self, ui: &mut egui::Ui) {
        use tool_icons::{ActionIcon, icon_button};
        let compact = ui.available_width() < 850.0;
        let wrap_wand = matches!(self.tool, Tool::Wand | Tool::Bucket | Tool::Recolor)
            && !self.has_active_session()
            && ui.available_width() < 1120.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let btn_sz = vec2(26.0, 26.0);
            if self.command_icon_button(ui, ActionIcon::NewDoc, true, "new", Command::New) {
                self.perform(ui.ctx(), Action::New);
            }
            if self.command_icon_button(ui, ActionIcon::OpenFolder, true, "open", Command::Open) {
                self.perform(ui.ctx(), Action::Open);
            }
            if self.command_icon_button(ui, ActionIcon::SaveDisk, true, "save", Command::Save) {
                self.save_project(ui.ctx(), false);
            }
            if icon_button(
                ui,
                self.settings.theme,
                ActionIcon::ExportPng,
                true,
                false,
                btn_sz,
                tr("export-options"),
            )
            .clicked()
            {
                self.export(ui.ctx());
            }

            ui.separator();
            if self.command_icon_button(
                ui,
                ActionIcon::Undo,
                self.tab().editor.has_edits(),
                "undo",
                Command::Undo,
            ) {
                self.step_history(false);
            }
            if self.command_icon_button(
                ui,
                ActionIcon::Redo,
                self.tab().editor.can_redo(),
                "redo",
                Command::Redo,
            ) {
                self.step_history(true);
            }

            ui.separator();
            let theme = self.settings.theme;
            match self.tab().session.as_ref() {
                Some(ActiveSession::Transform(t)) => {
                    let (target, mut method, shift, scale, degrees) = (
                        t.target,
                        t.method,
                        t.affine.shift,
                        t.affine.scale,
                        t.affine.degrees,
                    );
                    ui.label(theme.muted_label(tr("transform-field")));
                    ui.label(theme.section_label(target.short_label()));
                    if target != TransformTarget::Mask {
                        let prev = method;
                        phase2::resampling_selector(ui, &mut method);
                        if method != prev {
                            let tab = self.tab_mut();
                            if let Some(transform) = tab
                                .session
                                .as_mut()
                                .and_then(ActiveSession::as_transform_mut)
                            {
                                transform.method = method;
                            }
                            tab.editor.mark_full_refresh();
                        }
                    }
                    ui.label(theme.muted_label(format!(
                        "Δ({:.0}, {:.0}) px · {:.0}%×{:.0}% · {:.1}°",
                        shift.0,
                        shift.1,
                        scale.0 * 100.0,
                        scale.1 * 100.0,
                        degrees
                    )));
                    self.session_commit_buttons(ui);
                }
                Some(ActiveSession::Gradient(g)) => {
                    let mut params = g.params;
                    ui.label(theme.section_label(tr("gradient-field")));
                    if Self::gradient_controls(ui, &mut params) {
                        self.set_gradient_params(params);
                        self.update_session(|session| {
                            if let ActiveSession::Gradient(g) = session {
                                g.params = params;
                            }
                        });
                    }
                    self.session_commit_buttons(ui);
                }
                Some(ActiveSession::LineCurve(lc)) => {
                    let mut params = lc.params;
                    ui.label(theme.section_label(tr("line-curve-field")));
                    if Self::line_curve_controls(ui, &mut params) {
                        self.set_line_curve_params(params);
                        self.update_session(|session| {
                            if let ActiveSession::LineCurve(lc) = session {
                                lc.params = params;
                            }
                        });
                    }
                    self.session_commit_buttons(ui);
                }
                Some(ActiveSession::Shape(s)) => {
                    let mut params = s.params;
                    ui.label(theme.section_label(tr("shape-field")));
                    if Self::shape_controls(ui, &mut params) {
                        self.set_shape_params(params);
                        self.update_session(|session| {
                            if let ActiveSession::Shape(s) = session {
                                s.params = params;
                            }
                        });
                    }
                    self.session_commit_buttons(ui);
                }
                Some(ActiveSession::Text(t)) => {
                    let mut text = t.text.clone();
                    let mut params = t.params.clone();
                    ui.label(theme.section_label(tr("text-field")));
                    let text_resp = ui.add(
                        egui::TextEdit::singleline(&mut text)
                            .desired_width(120.0)
                            .hint_text(tr("placeholder-text")),
                    );
                    let changed = text_resp.changed()
                        | Self::text_controls(ui, &self.font_catalog.families, &mut params);
                    if changed {
                        self.set_text_params(params.clone());
                        self.update_session(|session| {
                            if let Some(t) = session.as_text_mut() {
                                t.text = text;
                                t.params = params;
                            }
                        });
                    }
                    self.session_commit_buttons(ui);
                }
                Some(ActiveSession::CanvasResize(cr)) => {
                    let (original, mut preview_size) = (cr.original, cr.preview_size);
                    let limit = max_canvas_side(ui.ctx());
                    ui.label(theme.section_label(tr("canvas-size-field")));
                    let (wc, hc) = dimension_inputs(
                        ui,
                        &mut preview_size.0,
                        &mut preview_size.1,
                        limit,
                        false,
                    );
                    if (wc || hc)
                        && let Some(cr) = self
                            .tab_mut()
                            .session
                            .as_mut()
                            .and_then(ActiveSession::as_canvas_resize_mut)
                    {
                        cr.preview_size = preview_size;
                    }
                    ui.label(
                        RichText::new(i18n::format(
                            "canvas-resize-hint",
                            &[&original.0, &original.1],
                        ))
                        .size(11.5)
                        .color(theme.text_muted()),
                    );
                    self.session_commit_buttons(ui);
                }
                None => self.tool_options(ui, compact, wrap_wand),
            }
        });
        if wrap_wand {
            ui.horizontal(|ui| self.wrapped_tool_options(ui));
        }
    }

    fn workspace_tabs(&mut self, ui: &mut egui::Ui) {
        let mut chosen = None;
        let mut close_idx = None;
        let mut reorder: Option<(usize, usize)> = None;
        let mut add_new = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let many = self.tabs.len() > 1;
            if many {
                if ui
                    .add(egui::Button::new("◀").frame(false))
                    .on_hover_text(tr("previous-document"))
                    .clicked()
                {
                    self.cycle_tab(-1);
                }
                if ui
                    .add(egui::Button::new("▶").frame(false))
                    .on_hover_text(tr("next-document"))
                    .clicked()
                {
                    self.cycle_tab(1);
                }
            }
            egui::ScrollArea::horizontal()
                .id_salt("open_documents")
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for index in 0..self.tabs.len() {
                            let active = index == self.active_tab;
                            let (title, dirty, thumb_id, thumb_size) = {
                                let tab = &self.tabs[index];
                                let title = if tab.editor.has_unsaved_edits() {
                                    format!("{} *", tab.title())
                                } else {
                                    tab.title().to_owned()
                                };
                                let (tid, tsz) =
                                    tab.thumbnails.tab.as_ref().map_or((None, Vec2::ZERO), |t| {
                                        (Some(t.id()), t.size_vec2())
                                    });
                                (
                                    i18n::display(&title).into_owned(),
                                    tab.editor.has_unsaved_edits(),
                                    tid,
                                    tsz,
                                )
                            };
                            let frame = if active {
                                egui::Frame::new()
                                    .fill(self.settings.theme.card_fill())
                                    .stroke(egui::Stroke::new(
                                        1.0_f32,
                                        self.settings.theme.border_color(),
                                    ))
                                    .corner_radius(egui::CornerRadius {
                                        nw: 6,
                                        ne: 6,
                                        sw: 2,
                                        se: 2,
                                    })
                                    .inner_margin(egui::Margin::symmetric(8, 3))
                            } else {
                                egui::Frame::new()
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(egui::Stroke::NONE)
                                    .corner_radius(6)
                                    .inner_margin(egui::Margin::symmetric(8, 3))
                            };
                            let dropped = reorderable_item(ui, ("tab_dnd", index), index, |ui| {
                                frame.show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        if let Some(tid) = thumb_id {
                                            let aspect = (thumb_size.x / thumb_size.y.max(1.0))
                                                .clamp(0.5, 1.5);
                                            let sz = vec2(15.0 * aspect, 15.0);
                                            let (r, _) =
                                                ui.allocate_exact_size(sz, egui::Sense::hover());
                                            ui.painter().image(
                                                tid,
                                                r,
                                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                                Color32::WHITE,
                                            );
                                            ui.painter().rect_stroke(
                                                r,
                                                2.0,
                                                egui::Stroke::new(
                                                    0.8_f32,
                                                    self.settings.theme.border_color(),
                                                ),
                                                egui::StrokeKind::Outside,
                                            );
                                        }
                                        let label =
                                            RichText::new(title).size(12.5).color(if active {
                                                self.settings.theme.text_primary()
                                            } else {
                                                self.settings.theme.text_muted()
                                            });
                                        let label_resp = ui
                                            .add(egui::Button::new(label).frame(false))
                                            .on_hover_text(if dirty {
                                                tr("unsaved-drag-reorder")
                                            } else {
                                                tr("drag-reorder")
                                            });
                                        if label_resp.clicked() {
                                            chosen = Some(index);
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("×")
                                                        .size(13.0)
                                                        .color(self.settings.theme.text_muted()),
                                                )
                                                .frame(false),
                                            )
                                            .on_hover_text(tr("close-document"))
                                            .clicked()
                                        {
                                            close_idx = Some(index);
                                        }
                                    });
                                });
                            });
                            if let Some(pair) = dropped {
                                reorder = Some(pair);
                            }
                        }
                        if tool_icons::icon_button(
                            ui,
                            self.settings.theme,
                            tool_icons::ActionIcon::Plus,
                            true,
                            false,
                            vec2(22.0, 22.0),
                            tr("new-document"),
                        )
                        .clicked()
                        {
                            add_new = true;
                        }
                    });
                });
        });
        if add_new {
            self.perform(ui.ctx(), Action::New);
        } else if let Some((from, to)) = reorder {
            self.reorder_tab(from, to);
        } else if let Some(idx) = close_idx {
            self.switch_tab(idx);
            self.request(ui.ctx(), Action::CloseDocument);
        } else if let Some(index) = chosen {
            self.switch_tab(index);
        }
    }

    fn tool_rail(&mut self, ui: &mut egui::Ui) {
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

    fn color_dropdown_popup(&mut self, ctx: &egui::Context, ribbon: colors::RibbonOutput) {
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
                    .add_filter(tr("paint-net-palette"), &["txt"])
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
                    .add_filter(tr("paint-net-palette"), &["txt"])
                    .pick_file()
                {
                    let res = self.palette.load_from(&path);
                    self.report(res, tr("palette-loaded"));
                }
            }
            PaletteAction::None => {}
        }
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

    /// One layer of the list: a small card with its visibility button,
    /// thumbnail, and name. It senses clicks and drags wherever its buttons
    /// don't.
    fn layer_card(
        &mut self,
        ui: &mut egui::Ui,
        layer: usize,
        salt: &'static str,
    ) -> egui::Response {
        use tool_icons::{ActionIcon, icon_button};
        let theme = self.settings.theme;
        let selected = self.tab().editor.selected;
        let (visible, opacity) = self.tab().editor.document.layer_properties(layer).unwrap();
        let name = self
            .tab()
            .editor
            .document
            .layer_name(layer)
            .unwrap()
            .to_owned();
        let blend_id = self
            .tab()
            .editor
            .document
            .layer_blend_id(layer)
            .unwrap_or(0);
        let mode = i18n::blend_name_logical(blend_id);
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
                    let display = if blend_id != 0 || opacity < 255 {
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

    fn layers(&mut self, ui: &mut egui::Ui, height: f32) {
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
                let meta = self.tab().editor.layer_meta(selected).unwrap();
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
                        let result = tab.editor.set_properties(selected, (meta.visible, opacity));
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

    fn history(&mut self, ui: &mut egui::Ui) {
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

    fn combine_selector(&mut self, ui: &mut egui::Ui) {
        enum_combo(
            ui,
            "selection_combine",
            None,
            &mut self.selection_combine,
            &Combine::ALL,
            Combine::label,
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
            .feather_with_aa(size, self.selection_feather, self.settings.antialiasing)?
            .combine(editor.selection.as_ref(), size, mode)
    }

    fn wand(&self, seed: Point, contiguous: bool) -> io::Result<Selection> {
        let tab = self.tab();
        let size = tab.editor.document.dimensions();
        let source = tab.editor.sample_buffer(self.wand_composite)?;
        Selection::wand(
            size,
            seed,
            self.color_tolerance,
            self.alpha_match,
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
            _ => {}
        }
        let size = self.tab().editor.document.dimensions();
        let rendering = self.settings;
        let label = session.commit_label();
        let preview = {
            let tab = &mut self.tabs[self.active_tab];
            let layer = tab.editor.selected;
            let selection = tab.editor.selection.as_ref();
            let src = tab
                .editor
                .document
                .layer_pixels(layer)
                .expect("active layer");
            session.render_layer_preview(&mut self.font_catalog, src, size, selection, rendering)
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
        let pattern = self.fill_pattern;
        let blend = self.stroke_blend;
        let tolerance = self.color_tolerance;
        let alpha_mode = self.alpha_match;
        let composite = self.bucket_composite;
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

    /// Keeps the histories of all documents within the shared budget, forgetting
    /// the oldest entries of the least recently active documents first. Every
    /// document keeps its latest entry.
    fn trim_histories(&mut self) {
        let latest = self.tabs.iter().map(|tab| tab.activated).max().unwrap_or(0);
        let active = &mut self.tabs[self.active_tab];
        if active.activated == 0 || active.activated < latest {
            active.activated = latest + 1;
        }
        let mut used: usize = self.tabs.iter().map(|tab| tab.editor.history_bytes()).sum();
        if used <= self.history_budget.limit {
            return;
        }
        let mut order: Vec<usize> = (0..self.tabs.len()).collect();
        order.sort_by_key(|&index| self.tabs[index].activated);
        for index in order {
            while used > self.history_budget.limit {
                let Some(freed) = self.tabs[index].editor.drop_oldest_entry() else {
                    break;
                };
                used -= freed;
            }
        }
    }

    /// Redraws the thumbnails of what changed in the active document.
    fn refresh_thumbnails(&mut self, ctx: &egui::Context) {
        let busy = self.has_active_session() || ctx.input(|input| input.pointer.any_down());
        let tab = &mut self.tabs[self.active_tab];
        let changes = tab.editor.take_layer_changes();
        tab.thumbnails.layers_changed(changes);
        tab.thumbnails.refresh(ctx, &tab.editor.document, busy);
    }

    fn refresh_image(&mut self, ctx: &egui::Context) {
        let font_catalog = &mut self.font_catalog;
        let rendering = self.settings;
        let tab = &mut self.tabs[self.active_tab];
        let dirty = tab.editor.take_dirty();
        if !dirty.full && dirty.rect.is_none() {
            return;
        }
        let (width, height) = tab.editor.document.dimensions();
        let preview_active = tab
            .session
            .as_ref()
            .is_some_and(ActiveSession::needs_layer_preview);

        if !dirty.full
            && !preview_active
            && let Some((min, max)) = dirty.rect
            && let Some(texture) = &mut tab.image
            && texture.size() == [width as usize, height as usize]
        {
            tab.preview.clear();
            match tab.editor.document.composite_rect(min, max) {
                Ok(pixels) => {
                    tab.thumbnails
                        .composited((width, height), min, max, &pixels);
                    let rw = (max.0 - min.0 + 1) as usize;
                    let rh = (max.1 - min.1 + 1) as usize;
                    let sub = pixels_to_color_image(rw, rh, &pixels);
                    texture.set_partial(
                        [min.0 as usize, min.1 as usize],
                        sub,
                        TextureOptions::NEAREST,
                    );
                }
                Err(error) => {
                    self.report(Err(error), "");
                }
            }
            return;
        }

        if preview_active {
            let session = tab.session.as_mut().expect("active session");
            let size = [width as usize, height as usize];
            if tab
                .image
                .as_ref()
                .is_none_or(|texture| texture.size() != size)
            {
                tab.preview.clear();
            }
            match tab
                .preview
                .render(&tab.editor, session, font_catalog, rendering)
            {
                Ok(None) => {}
                Ok(Some(frame)) => {
                    let (min, max) = frame.region;
                    tab.thumbnails
                        .composited((width, height), min, max, &frame.pixels);
                    let image = pixels_to_color_image(
                        (max.0 - min.0 + 1) as usize,
                        (max.1 - min.1 + 1) as usize,
                        &frame.pixels,
                    );
                    match &mut tab.image {
                        Some(texture) if texture.size() == size => texture.set_partial(
                            [min.0 as usize, min.1 as usize],
                            image,
                            TextureOptions::NEAREST,
                        ),
                        // The first frame covers the whole canvas.
                        _ => {
                            tab.image = Some(ctx.load_texture(
                                tr("document"),
                                image,
                                TextureOptions::NEAREST,
                            ));
                        }
                    }
                }
                Err(error) => {
                    tab.image = None;
                    self.report(Err(error), "");
                }
            }
            return;
        }
        // The cache holds a copy of the canvas.
        tab.preview.clear();
        let composite = tab.editor.document.composite();
        match composite {
            Ok(pixels) => {
                let last = (width - 1, height - 1);
                tab.thumbnails
                    .composited((width, height), (0, 0), last, &pixels);
                let image = pixels_to_color_image(width as usize, height as usize, &pixels);
                if let Some(texture) = &mut tab.image {
                    texture.set(image, TextureOptions::NEAREST);
                } else {
                    tab.image =
                        Some(ctx.load_texture(tr("document"), image, TextureOptions::NEAREST));
                }
            }
            Err(error) => {
                tab.image = None;
                self.report(Err(error), "");
            }
        }
    }

    fn has_modal_open(&self) -> bool {
        self.pending_close.is_some()
            || self.new_size.is_some()
            || self.size_dialog.is_some()
            || self.save_dialog.is_some()
            || self.layer_dialog.is_some()
            || self.shortcut_dialog.is_some()
    }

    fn stroke_size_target(&mut self) -> Option<(&mut u32, u32)> {
        if self.has_active_session() {
            let size = self.tab_mut().session.as_mut()?.stroke_size_target()?;
            return Some((size, MAX_OUTLINE_THICKNESS));
        }
        Some(match self.tool {
            Tool::Brush | Tool::Eraser | Tool::CloneStamp | Tool::Recolor => {
                (&mut self.diameter, MAX_BRUSH_DIAMETER)
            }
            Tool::Pencil => (&mut self.pencil_diameter, MAX_BRUSH_DIAMETER),
            Tool::LineCurve | Tool::DrawShape => (&mut self.shape_thickness, MAX_OUTLINE_THICKNESS),
            _ => return None,
        })
    }

    fn adjust_stroke_size(&mut self, delta: i32) -> bool {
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
            self.shape_thickness = next;
        }
        true
    }

    fn paint_stroke_size_cursor(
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

    fn canvas(&mut self, ui: &mut egui::Ui) -> f32 {
        let (width, height) = self.tab().editor.document.dimensions();
        let pixels = vec2(width as f32, height as f32);
        let available = ui.available_size();
        let padding = 24.0;
        let rulers = self.tab().view.rulers;
        let insets = if rulers { vec2(34.0, 22.0) } else { Vec2::ZERO };
        let usable = available - insets;
        let fit = ((usable.x - padding) / pixels.x)
            .min((usable.y - padding) / pixels.y)
            .clamp(0.001, 1.0);
        let overscroll = (usable * 0.35).max(Vec2::splat(padding));
        let canvas_space = |scaled: Vec2| scaled.max(usable) + overscroll * 2.0 + insets;
        let zoom_centered_on = |tab: &mut DocumentTab, next_zoom: f32, doc_point: Vec2| {
            let next = next_zoom.clamp(MIN_ZOOM, MAX_ZOOM);
            let scaled = pixels * next;
            let space = canvas_space(scaled);
            tab.zoom = Some(next);
            tab.view.scroll_to = Some((space - scaled) * 0.5 + doc_point * next - available * 0.5);
        };
        let fit_selection = std::mem::take(&mut self.tab_mut().view.fit_selection);
        if fit_selection
            && let Some((min, max)) = self
                .tab()
                .editor
                .selection
                .as_ref()
                .and_then(|s| s.bounds((width, height)))
        {
            let region = vec2((max.0 - min.0 + 1) as f32, (max.1 - min.1 + 1) as f32);
            let next = ((usable.x - padding) / region.x).min((usable.y - padding) / region.y);
            let center = vec2(min.0 as f32, min.1 as f32) + region * 0.5;
            zoom_centered_on(self.tab_mut(), next, center);
        }

        let modal_open = self.has_modal_open() || self.colors_open;
        let panel_rect = ui.available_rect_before_wrap();
        if !modal_open {
            let hover_pos = ui.input(|input| input.pointer.hover_pos());
            if let Some(pos) = hover_pos.filter(|p| panel_rect.contains(*p)) {
                let line_scroll_speed = ui
                    .ctx()
                    .options(|options| options.input_options.line_scroll_speed);
                let (scroll, magnify, size_delta) = ui.input(|input| {
                    let mut scroll = Vec2::ZERO;
                    let mut magnify = 0.0;
                    let mut size_delta = 0i32;
                    // Use the event axes before egui folds Shift+vertical wheel into horizontal scroll.
                    for event in &input.events {
                        let egui::Event::MouseWheel {
                            unit,
                            delta,
                            modifiers,
                        } = *event
                        else {
                            continue;
                        };
                        let scale = match unit {
                            egui::MouseWheelUnit::Point => 1.0,
                            egui::MouseWheelUnit::Line => line_scroll_speed,
                            egui::MouseWheelUnit::Page => input.viewport_rect().height(),
                        };
                        for (trigger, amount) in
                            [(Trigger::Wheel, delta.y), (Trigger::WheelX, delta.x)]
                        {
                            if amount == 0.0 || !amount.is_finite() {
                                continue;
                            }
                            match self.shortcuts.mouse.resolve(
                                Scope::Canvas,
                                trigger,
                                modifiers,
                                |key| input.key_down(key),
                            ) {
                                Some(MouseAction::WheelVertical) => scroll.y += amount * scale,
                                Some(MouseAction::WheelHorizontal) => scroll.x += amount * scale,
                                Some(MouseAction::WheelZoom) => magnify += amount * scale,
                                Some(MouseAction::WheelStrokeSize) => {
                                    let steps = match unit {
                                        egui::MouseWheelUnit::Line => amount.abs().round().max(1.0),
                                        _ => 1.0,
                                    };
                                    size_delta =
                                        size_delta.saturating_add((steps * amount.signum()) as i32);
                                }
                                _ => {}
                            }
                        }
                    }
                    (scroll, magnify, size_delta)
                });
                if size_delta != 0 && self.adjust_stroke_size(size_delta) {
                    ui.ctx().request_repaint();
                }
                if scroll != Vec2::ZERO || magnify != 0.0 {
                    let current = self.tab().zoom.unwrap_or(fit);
                    let next = (current * 1.0025_f32.powf(magnify).clamp(0.5, 2.0))
                        .clamp(MIN_ZOOM, MAX_ZOOM);
                    let origin = |gain: f32| {
                        let scaled = pixels * gain;
                        let space = canvas_space(scaled);
                        panel_rect.min + (space - scaled) * 0.5 + insets * 0.5
                    };
                    let tab = self.tab_mut();
                    let mut offset = tab.view.scroll_to.unwrap_or(tab.view.offset);
                    if magnify != 0.0 {
                        let document_point = (pos - origin(current) + offset) / current;
                        offset = document_point * next - (pos - origin(next));
                        tab.zoom = Some(next);
                    }
                    let target_zoom = tab.zoom.unwrap_or(fit);
                    let target_max =
                        (canvas_space(pixels * target_zoom) - available).max(Vec2::ZERO);
                    let next_offset = (offset - scroll).clamp(Vec2::ZERO, target_max);
                    if magnify != 0.0 || (next_offset - tab.view.offset).length_sq() > 1e-4 {
                        tab.view.scroll_to = Some(next_offset);
                        ui.ctx().request_repaint();
                    }
                }
            }
        }

        let zoom = self.tab().zoom.unwrap_or(fit);
        let size = pixels * zoom;
        let base_space = canvas_space(size);
        let mut space = base_space;
        if let Some(cr) = self
            .tab()
            .session
            .as_ref()
            .and_then(ActiveSession::as_canvas_resize)
        {
            let preview_px = vec2(cr.preview_size.0 as f32, cr.preview_size.1 as f32) * zoom;
            space = space.max(canvas_space(preview_px));
        }
        let max_offset = (space - available).max(Vec2::ZERO);
        if !self.tab().view.centered {
            let tab = self.tab_mut();
            tab.view.centered = true;
            tab.view.scroll_to.get_or_insert(max_offset * 0.5);
        }
        // Apply active pan movement before laying out and painting the scroll area.
        let can_pan = !modal_open && !self.has_active_session();
        let tab = self.tab_mut();
        if let Some(gesture) = tab.pan_gesture.as_mut() {
            let (position, down, released) = ui.input(|input| {
                (
                    input.pointer.latest_pos(),
                    input.pointer.button_down(gesture.button),
                    input.pointer.button_released(gesture.button),
                )
            });
            if can_pan
                && (down || released)
                && let Some((previous, current)) = gesture.last_position.zip(position)
                && current != previous
            {
                let offset = tab.view.scroll_to.unwrap_or(tab.view.offset);
                tab.view.scroll_to =
                    Some((offset - (current - previous)).clamp(Vec2::ZERO, max_offset));
            }
            gesture.last_position = position;
            if !can_pan || !down {
                tab.pan_gesture = None;
            }
        }
        let mut scroll = egui::ScrollArea::both()
            .auto_shrink([false; 2])
            .scroll_source(egui::scroll_area::ScrollSource {
                drag: false,
                mouse_wheel: false,
                ..Default::default()
            });
        if let Some(offset) = self.tab_mut().view.scroll_to.take() {
            scroll = scroll.scroll_offset(offset.clamp(Vec2::ZERO, max_offset));
        }

        let output = scroll.show(ui, |ui| {
            let (area, _) = ui.allocate_exact_size(space, egui::Sense::hover());
            let rect = Rect::from_center_size(area.min + base_space * 0.5 + insets * 0.5, size);
            let guide_margin = ui.clip_rect().min + insets;
            let canvas_clip = Rect::from_min_max(guide_margin, ui.clip_rect().max);
            let hit_rect = if rulers {
                rect.intersect(canvas_clip)
            } else {
                rect
            };
            let active_session = self.has_active_session();
            let background = ui.interact(
                canvas_clip,
                ui.id().with("canvas_background"),
                if active_session {
                    egui::Sense::hover()
                } else {
                    egui::Sense::click()
                },
            );
            let response = ui.interact(
                hit_rect,
                egui::Id::new(CANVAS_ID),
                if active_session {
                    egui::Sense::hover()
                } else {
                    egui::Sense::click_and_drag()
                },
            );
            let outer = ui.painter();
            let canvas_overlay = ui.painter_at(canvas_clip);
            let shadow_alpha = match self.settings.theme {
                Theme::Light => 14,
                Theme::Dark => 56,
            };
            outer.rect_filled(
                rect.translate(vec2(0.0, 2.0)).expand(2.0),
                4.0,
                Color32::from_black_alpha(shadow_alpha),
            );
            outer.rect_stroke(
                rect,
                0.0,
                egui::Stroke::new(1.0_f32, self.settings.theme.border_color()),
                egui::StrokeKind::Outside,
            );
            let painter = ui.painter_at(rect);
            let viewport = CanvasViewport { rect, zoom };
            paint_checker(&painter, &self.checker, rect, pixels / 16.0);
            if let Some(image) = &self.tab().image {
                painter.image(
                    image.id(),
                    rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            let pointer_position = response
                .hover_pos()
                .map(|pointer| viewport.to_world(pointer).to_pos2());
            if self.tab().view.pointer != pointer_position {
                self.tab_mut().view.pointer = pointer_position;
                ui.ctx().request_repaint();
            }

            let mut corner_hovered = false;
            let mut suppress_corner_click = false;
            if !modal_open {
                let transform_outcome = match self.tab_mut().session.take() {
                    Some(ActiveSession::Transform(mut transform)) => {
                        let outcome = transform.handles(viewport, &self.shortcuts.mouse, ui);
                        if outcome == SessionOutcome::Commit {
                            self.commit_transform(transform);
                        } else {
                            self.tab_mut().session = Some(ActiveSession::Transform(transform));
                        }
                        Some(outcome)
                    }
                    other => {
                        self.tab_mut().session = other;
                        None
                    }
                };
                if let Some(outcome) = transform_outcome {
                    match outcome {
                        SessionOutcome::Changed => {
                            self.tab_mut().editor.mark_full_refresh();
                            ui.ctx().request_repaint();
                        }
                        SessionOutcome::Commit => {
                            ui.ctx().request_repaint();
                        }
                        SessionOutcome::None => {}
                    }
                    let dpi = self.tab().editor.document.resolution_dpi();
                    self.tab().view.guides(ui, rect, zoom, dpi);
                    return;
                }

                if let Some((orig, mut preview_size, active_drag)) = self
                    .tab()
                    .session
                    .as_ref()
                    .and_then(ActiveSession::as_canvas_resize)
                    .map(|cr| (cr.original, cr.preview_size, cr.dragging))
                {
                    let limit = max_canvas_side(ui.ctx());
                    let mut preview_rect = Rect::from_min_size(
                        rect.min,
                        vec2(preview_size.0 as f32, preview_size.1 as f32) * zoom,
                    );
                    let r_handle = pos2(preview_rect.right(), preview_rect.center().y);
                    let b_handle = pos2(preview_rect.center().x, preview_rect.bottom());

                    let drag_resp = ui.interact(
                        ui.clip_rect(),
                        ui.id().with("canvas_resize_drag"),
                        egui::Sense::click_and_drag(),
                    );
                    let handle_hit = |pos: egui::Pos2| {
                        let box_for = |c: egui::Pos2| Rect::from_center_size(c, Vec2::splat(18.0));
                        if box_for(r_handle).contains(pos) {
                            CanvasResizeDrag::RightEdge
                        } else if box_for(b_handle).contains(pos) {
                            CanvasResizeDrag::BottomEdge
                        } else {
                            CanvasResizeDrag::BottomRight
                        }
                    };
                    if active_drag.is_none()
                        && (drag_resp.drag_started()
                            || ui.input(|i| i.pointer.button_pressed(PointerButton::Primary)))
                        && let Some(ptr) = ui
                            .input(|i| i.pointer.interact_pos())
                            .filter(|p| ui.clip_rect().contains(*p))
                        && let Some(cr) = self
                            .tab_mut()
                            .session
                            .as_mut()
                            .and_then(ActiveSession::as_canvas_resize_mut)
                    {
                        cr.dragging = Some(handle_hit(ptr));
                    }
                    let active_drag = self
                        .tab()
                        .session
                        .as_ref()
                        .and_then(ActiveSession::as_canvas_resize)
                        .and_then(|cr| cr.dragging);
                    if let Some(kind) = active_drag {
                        ui.ctx().set_cursor_icon(kind.cursor());
                        let (down, released, ptr, shift) = ui.input(|i| {
                            (
                                i.pointer.button_down(PointerButton::Primary),
                                i.pointer.button_released(PointerButton::Primary)
                                    || drag_resp.drag_stopped(),
                                i.pointer.interact_pos(),
                                i.modifiers.shift,
                            )
                        });
                        if let Some(pos) = ptr {
                            let doc_px = viewport.to_world(pos);
                            let next_w =
                                (doc_px.x.round() as i64).clamp(1, i64::from(limit)) as u32;
                            let next_h =
                                (doc_px.y.round() as i64).clamp(1, i64::from(limit)) as u32;
                            match kind {
                                CanvasResizeDrag::RightEdge => preview_size.0 = next_w,
                                CanvasResizeDrag::BottomEdge => preview_size.1 = next_h,
                                CanvasResizeDrag::BottomRight => {
                                    if shift && orig.0 > 0 && orig.1 > 0 {
                                        let sx = f64::from(next_w) / f64::from(orig.0);
                                        let sy = f64::from(next_h) / f64::from(orig.1);
                                        let scale = if sx > sy { sx } else { sy };
                                        preview_size = (
                                            ((f64::from(orig.0) * scale).round() as u32)
                                                .clamp(1, limit),
                                            ((f64::from(orig.1) * scale).round() as u32)
                                                .clamp(1, limit),
                                        );
                                    } else {
                                        preview_size = (next_w, next_h);
                                    }
                                }
                            }
                            if let Some(cr) = self
                                .tab_mut()
                                .session
                                .as_mut()
                                .and_then(ActiveSession::as_canvas_resize_mut)
                            {
                                cr.preview_size = preview_size;
                            }
                            preview_rect = Rect::from_min_size(
                                rect.min,
                                vec2(preview_size.0 as f32, preview_size.1 as f32) * zoom,
                            );
                            ui.ctx().request_repaint();
                        }
                        if (!down || released)
                            && let Some(cr) = self
                                .tab_mut()
                                .session
                                .as_mut()
                                .and_then(ActiveSession::as_canvas_resize_mut)
                        {
                            cr.dragging = None;
                        }
                    } else if let Some(ptr) = ui.input(|i| i.pointer.hover_pos()) {
                        let cursor = handle_hit(ptr).cursor();
                        if ui.clip_rect().contains(ptr) {
                            ui.ctx().set_cursor_icon(cursor);
                        }
                    }

                    let overlay = ui.painter();
                    let paint_checker_strip = |strip: Rect| {
                        if strip.is_positive() {
                            paint_checker(
                                overlay,
                                &self.checker,
                                strip,
                                vec2(
                                    (strip.width() / (16.0 * zoom)).max(0.25),
                                    (strip.height() / (16.0 * zoom)).max(0.25),
                                ),
                            );
                        }
                    };
                    if preview_size.0 > width {
                        let right_strip = Rect::from_min_max(
                            pos2(rect.right(), rect.top()),
                            pos2(
                                preview_rect.right(),
                                preview_rect.bottom().min(rect.bottom()),
                            ),
                        );
                        paint_checker_strip(right_strip);
                    } else if preview_size.0 < width {
                        let trim_right = Rect::from_min_max(
                            pos2(preview_rect.right(), rect.top()),
                            rect.right_bottom(),
                        );
                        if trim_right.is_positive() {
                            overlay.rect_filled(trim_right, 0.0, Color32::from_black_alpha(120));
                        }
                    }
                    if preview_size.1 > height {
                        let bottom_strip = Rect::from_min_max(
                            pos2(rect.left(), rect.bottom()),
                            preview_rect.right_bottom(),
                        );
                        paint_checker_strip(bottom_strip);
                    } else if preview_size.1 < height {
                        let trim_bottom = Rect::from_min_max(
                            pos2(rect.left(), preview_rect.bottom()),
                            pos2(preview_rect.right().min(rect.right()), rect.bottom()),
                        );
                        if trim_bottom.is_positive() {
                            overlay.rect_filled(trim_bottom, 0.0, Color32::from_black_alpha(120));
                        }
                    }

                    paint_dashed_line(overlay, &rectangle_outline(preview_rect));
                    overlay.rect_stroke(
                        preview_rect,
                        0.0,
                        egui::Stroke::new(1.2_f32, self.settings.theme.accent()),
                        egui::StrokeKind::Outside,
                    );
                    for handle_pos in [
                        pos2(preview_rect.right(), preview_rect.center().y),
                        pos2(preview_rect.center().x, preview_rect.bottom()),
                        preview_rect.right_bottom(),
                    ] {
                        overlay.rect(
                            Rect::from_center_size(handle_pos, Vec2::splat(9.0)),
                            1.0,
                            Color32::WHITE,
                            egui::Stroke::new(1.2_f32, Color32::BLACK),
                            egui::StrokeKind::Outside,
                        );
                    }
                    let badge_pos = preview_rect.right_bottom() + vec2(8.0, 8.0);
                    let badge_galley = overlay.layout_no_wrap(
                        format!("{} × {} px", preview_size.0, preview_size.1),
                        egui::FontId::proportional(11.5),
                        Color32::WHITE,
                    );
                    let badge_rect =
                        Rect::from_min_size(badge_pos, badge_galley.size() + vec2(10.0, 6.0));
                    overlay.rect_filled(badge_rect, 4.0, Color32::from_black_alpha(190));
                    overlay.galley(badge_pos + vec2(5.0, 3.0), badge_galley, Color32::WHITE);

                    self.paint_canvas_guides(ui, &painter, rect, zoom, (width, height));
                    return;
                }

                if self.tab().session.is_some() {
                    if let Some((btn, anchor)) = self.tab().session_creation {
                        let (down, released, ptr, modifiers) = ui.input(|i| {
                            (
                                i.pointer.button_down(btn),
                                i.pointer.button_released(btn),
                                i.pointer.interact_pos(),
                                i.modifiers,
                            )
                        });
                        if let Some(pos) = ptr {
                            let cur = viewport.to_world(pos);
                            let tab = self.tab_mut();
                            match tab.session.as_mut() {
                                Some(ActiveSession::Gradient(g)) => {
                                    g.end = snap_if(anchor, cur, modifiers.shift);
                                }
                                Some(ActiveSession::LineCurve(lc)) => {
                                    lc.set_end(anchor, cur, modifiers.shift);
                                }
                                Some(ActiveSession::Shape(s)) => {
                                    s.set_creation_bounds(anchor, cur, modifiers.shift);
                                }
                                _ => {}
                            }
                            tab.editor.mark_full_refresh();
                            ui.ctx().request_repaint();
                        }
                        if !down || released {
                            self.tab_mut().session_creation = None;
                            ui.ctx().request_repaint();
                        }
                    } else {
                        let outcome = if let Some(mut session) = self.tab_mut().session.take() {
                            let outcome = match &mut session {
                                ActiveSession::Gradient(g) => g.handles(viewport, ui),
                                ActiveSession::LineCurve(lc) => lc.handles(viewport, ui),
                                ActiveSession::Shape(s) => s.handles(viewport, ui),
                                ActiveSession::Text(t) => t.handles(viewport, ui),
                                ActiveSession::Transform(_) | ActiveSession::CanvasResize(_) => {
                                    SessionOutcome::None
                                }
                            };
                            self.tab_mut().session = Some(session);
                            outcome
                        } else {
                            SessionOutcome::None
                        };
                        match outcome {
                            SessionOutcome::Commit => {
                                self.commit_active_session();
                                ui.ctx().request_repaint();
                            }
                            SessionOutcome::Changed => {
                                self.tab_mut().editor.mark_full_refresh();
                                ui.ctx().request_repaint();
                            }
                            SessionOutcome::None => {}
                        }
                    }
                    self.paint_canvas_guides(ui, &painter, rect, zoom, (width, height));
                    self.paint_stroke_size_cursor(&response, &canvas_overlay, zoom);
                    return;
                }

                let corner_zone = Rect::from_center_size(rect.right_bottom(), vec2(28.0, 28.0));
                corner_hovered = ui.input(|input| {
                    input.modifiers.ctrl
                        && input
                            .pointer
                            .hover_pos()
                            .is_some_and(|p| corner_zone.contains(p))
                });
                let trigger_corner_resize = if !self.has_active_session()
                    && ui
                        .ctx()
                        .input(|input| input.pointer.interact_pos())
                        .is_some_and(|pos| corner_zone.contains(pos))
                {
                    self.shortcuts
                        .mouse
                        .double_clicked_in(ui.ctx(), Scope::CanvasCorner)
                        .and_then(|(_, act)| {
                            (act == MouseAction::CanvasCornerResize)
                                .then(|| ui.input(|input| input.modifiers.ctrl))
                        })
                } else {
                    None
                };
                if let Some(ctrl_down) = trigger_corner_resize {
                    self.finish_opacity();
                    let tab = self.tab_mut();
                    tab.clear_gestures();
                    tab.session = Some(ActiveSession::CanvasResize(CanvasResizeSession {
                        original: (width, height),
                        preview_size: (width, height),
                        dragging: None,
                        prev_ctrl: ctrl_down,
                    }));
                    ui.ctx().request_repaint();
                    self.paint_canvas_guides(ui, &painter, rect, zoom, (width, height));
                    return;
                }
                suppress_corner_click = ui.ctx().input(|input| {
                    input.modifiers.ctrl
                        && input
                            .pointer
                            .interact_pos()
                            .is_some_and(|p| corner_zone.contains(p))
                });
                if corner_hovered {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
                }

                // Give a simple click outside the selection priority over drawing
                // or creating a one-pixel selection. A drag keeps its tool behavior.
                let modifiers = ui.input(|input| input.modifiers);
                if self.tool != Tool::Eyedropper
                    && !modifiers.any()
                    && (response.clicked() || background.clicked())
                    && let Some(selection) = self.tab().editor.selection.as_ref()
                    && let Some(pos) = response
                        .interact_pointer_pos()
                        .or_else(|| background.interact_pointer_pos())
                {
                    let outside = !rect.contains(pos)
                        || viewport
                            .to_pixel(pos, (width, height))
                            .is_none_or(|pt| selection.coverage_u8(pt) == 0);
                    if outside {
                        self.clear_canvas_selection();
                        self.paint_canvas_guides(ui, &painter, rect, zoom, (width, height));
                        ui.ctx().request_repaint();
                        return;
                    }
                }

                // Resolve active canvas pan (Space+drag, Middle-drag, or Hand tool)
                let pan_trigger = if self.tab().selection_gesture.is_some() {
                    None
                } else if let Some(gesture) = &self.tab().pan_gesture {
                    Some(gesture.button)
                } else if response.hovered() || response.is_pointer_button_down_on() {
                    let allow_hand = self.tool == Tool::Pan;
                    self.shortcuts
                        .mouse
                        .active_match(ui.ctx(), true, |mouse, input, btn| {
                            let is_canvas_pan = mouse.resolve(
                                Scope::Canvas,
                                Trigger::Button(btn),
                                input.modifiers,
                                |k| input.key_down(k),
                            ) == Some(MouseAction::Pan);
                            let is_hand_pan = allow_hand
                                && mouse.resolve(
                                    Scope::Hand,
                                    Trigger::Button(btn),
                                    input.modifiers,
                                    |k| input.key_down(k),
                                ) == Some(MouseAction::Hand);
                            (is_canvas_pan || is_hand_pan).then_some(btn)
                        })
                } else {
                    None
                };
                let temp_pan_held = self.tab().selection_gesture.is_none()
                    && self.shortcuts.held(ui.ctx(), Command::TemporaryPan);

                if pan_trigger.is_some() || self.tool == Tool::Pan || temp_pan_held {
                    let tab = self.tab_mut();
                    tab.editor.finish_stroke();
                    tab.selection_gesture = None;
                    tab.selection_path.clear();
                    if tab.pan_gesture.is_none()
                        && let Some(button) = pan_trigger
                    {
                        tab.pan_gesture = Some(PanGesture {
                            button,
                            last_position: ui.input(|input| input.pointer.latest_pos()),
                        });
                    }
                    self.paint_canvas_guides(ui, &painter, rect, zoom, (width, height));
                    if response.hovered() || pan_trigger.is_some() {
                        ui.ctx().set_cursor_icon(if pan_trigger.is_some() {
                            egui::CursorIcon::Grabbing
                        } else {
                            egui::CursorIcon::Grab
                        });
                    }
                    return;
                }

                // Temporary Zoom click (Ctrl+Space+Left / Alt+Space+Left) or Zoom tool (click / marquee / scrubby)
                let temp_zoom_click = (response.hovered() || response.is_pointer_button_down_on())
                    .then(|| {
                        self.shortcuts
                            .mouse
                            .pressed_in(ui.ctx(), Scope::Canvas)
                            .and_then(|(_, act)| match act {
                                MouseAction::TempZoomIn => Some(ZOOM_IN_FACTOR),
                                MouseAction::TempZoomOut => Some(ZOOM_OUT_FACTOR),
                                _ => None,
                            })
                    })
                    .flatten();
                if let Some(factor) = temp_zoom_click {
                    if let Some(pos) = response.interact_pointer_pos() {
                        zoom_centered_on(self.tab_mut(), zoom * factor, viewport.to_world(pos));
                    } else {
                        self.tab_mut().zoom = Some((zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM));
                    }
                    ui.ctx().request_repaint();
                    self.paint_canvas_guides(ui, &painter, rect, zoom, (width, height));
                    return;
                }
                if self.tool == Tool::Zoom {
                    if response.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::ZoomIn);
                    }
                    if let Some((btn, press_pos, start_zoom, is_scrubby)) = self.tab().zoom_drag {
                        let (down, released, ptr) = ui.input(|i| {
                            (
                                i.pointer.button_down(btn),
                                i.pointer.button_released(btn),
                                i.pointer.interact_pos(),
                            )
                        });
                        let dragged = ptr.is_some_and(|p| p.distance(press_pos) >= 4.0);
                        if let Some(pos) = ptr
                            && dragged
                        {
                            if is_scrubby {
                                let factor = 2.0_f32.powf((pos.x - press_pos.x) / 80.0);
                                zoom_centered_on(
                                    self.tab_mut(),
                                    start_zoom * factor,
                                    (press_pos - rect.min) / start_zoom,
                                );
                                ui.ctx().request_repaint();
                            } else {
                                let marquee = Rect::from_two_pos(press_pos, pos);
                                paint_dashed_line(&painter, &rectangle_outline(marquee));
                            }
                        }
                        if !down || released {
                            if dragged && !is_scrubby {
                                if let Some(pos) = ptr {
                                    let p0 = ((press_pos - rect.min) / start_zoom)
                                        .clamp(Vec2::ZERO, pixels);
                                    let p1 =
                                        ((pos - rect.min) / start_zoom).clamp(Vec2::ZERO, pixels);
                                    let box_w = (p1.x - p0.x).abs().max(2.0);
                                    let box_h = (p1.y - p0.y).abs().max(2.0);
                                    let next = ((usable.x - padding) / box_w)
                                        .min((usable.y - padding) / box_h);
                                    let center_doc = (p0 + p1) * 0.5;
                                    zoom_centered_on(self.tab_mut(), next, center_doc);
                                    ui.ctx().request_repaint();
                                }
                            } else if !dragged {
                                let action = self.shortcuts.mouse.at(
                                    ui.ctx(),
                                    Scope::Zoom,
                                    Trigger::Button(btn),
                                    modifiers,
                                );
                                let factor = match action {
                                    Some(MouseAction::ZoomOut) => Some(ZOOM_OUT_FACTOR),
                                    Some(MouseAction::ZoomIn) => Some(ZOOM_IN_FACTOR),
                                    _ => None,
                                };
                                if let Some(factor) = factor {
                                    zoom_centered_on(
                                        self.tab_mut(),
                                        start_zoom * factor,
                                        (press_pos - rect.min) / start_zoom,
                                    );
                                    ui.ctx().request_repaint();
                                }
                            }
                            self.tab_mut().zoom_drag = None;
                        }
                    } else if response.hovered() || response.is_pointer_button_down_on() {
                        let started = ui
                            .ctx()
                            .input(|input| input.pointer.interact_pos())
                            .and_then(|pos| {
                                let (btn, act) = self
                                    .shortcuts
                                    .mouse
                                    .pressed_in_any(ui.ctx(), &[Scope::ZoomDrag, Scope::Zoom])?;
                                matches!(
                                    act,
                                    MouseAction::ZoomScrubby
                                        | MouseAction::ZoomMarquee
                                        | MouseAction::ZoomIn
                                        | MouseAction::ZoomOut
                                )
                                .then_some((
                                    btn,
                                    pos,
                                    act == MouseAction::ZoomScrubby,
                                ))
                            });
                        if let Some((btn, pos, is_scrubby)) = started {
                            self.tab_mut().zoom_drag = Some((btn, pos, zoom, is_scrubby));
                        }
                    }
                    self.paint_canvas_guides(ui, &painter, rect, zoom, (width, height));
                    return;
                }
            }

            if corner_hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            } else if response.hovered() || response.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            let mut preview = self.tab().editor.selection.clone();
            if !modal_open && !suppress_corner_click {
                let (origin, pointer, modifiers) = ui.input(|input| {
                    (
                        input.pointer.press_origin(),
                        input.pointer.interact_pos(),
                        input.modifiers,
                    )
                });
                let document_point =
                    |position: egui::Pos2| viewport.to_pixel(position, (width, height));
                let can_begin = response.hovered()
                    || response.is_pointer_button_down_on()
                    || response.clicked();
                let start = origin.or(pointer).and_then(document_point);

                if self.tool == Tool::Eyedropper {
                    if let Some(point) = response.interact_pointer_pos().and_then(document_point)
                        && let Some(action) =
                            self.shortcuts
                                .mouse
                                .click(&response, Scope::Eyedropper, false)
                    {
                        let sample_comp =
                            self.eyedropper_composite || action == MouseAction::EyedropperComposite;
                        let px = self.tab().editor.sample_pixel(point, sample_comp);
                        if action == MouseAction::EyedropperSecondary {
                            self.palette.set_secondary(px);
                        } else {
                            self.palette.set_primary(px);
                        }
                        if !self.eyedropper_stay {
                            let back = self.last_paint_tool;
                            self.activate_tool(back);
                        }
                        ui.ctx().request_repaint();
                    }
                } else if self.tool == Tool::Bucket {
                    if let Some(point) = response.interact_pointer_pos().and_then(document_point)
                        && let Some(action) =
                            self.shortcuts.mouse.click(&response, Scope::Bucket, false)
                    {
                        if self
                            .tab()
                            .editor
                            .selection
                            .as_ref()
                            .is_some_and(|selection| selection.coverage_u8(point) == 0)
                        {
                            self.clear_canvas_selection();
                            preview = None;
                        } else {
                            let (color, contiguous) = match action {
                                MouseAction::BucketPrimary => {
                                    (self.palette.primary(), self.bucket_contiguous)
                                }
                                MouseAction::BucketSecondary => {
                                    (self.palette.secondary(), self.bucket_contiguous)
                                }
                                MouseAction::BucketGlobalPrimary => (self.palette.primary(), false),
                                MouseAction::BucketGlobalSecondary => {
                                    (self.palette.secondary(), false)
                                }
                                _ => (self.palette.primary(), self.bucket_contiguous),
                            };
                            self.bucket_fill(point, color, contiguous);
                        }
                        ui.ctx().request_repaint();
                    }
                } else if self.tool == Tool::Wand {
                    if let Some(start) = response.interact_pointer_pos().and_then(document_point)
                        && let Some(action) =
                            self.shortcuts.mouse.click(&response, Scope::Wand, false)
                    {
                        let (mode, contiguous) = match action {
                            MouseAction::Wand => (self.selection_combine, self.wand_contiguous),
                            MouseAction::WandAdd => (Combine::Add, self.wand_contiguous),
                            MouseAction::WandSubtract => (Combine::Subtract, self.wand_contiguous),
                            MouseAction::WandXor => (Combine::Xor, self.wand_contiguous),
                            MouseAction::WandIntersect => {
                                (Combine::Intersect, self.wand_contiguous)
                            }
                            MouseAction::WandGlobal => (self.selection_combine, false),
                            MouseAction::WandGlobalAdd => (Combine::Add, false),
                            MouseAction::WandGlobalSubtract => (Combine::Subtract, false),
                            MouseAction::WandGlobalXor => (Combine::Xor, false),
                            MouseAction::WandGlobalIntersect => (Combine::Intersect, false),
                            _ => (self.selection_combine, self.wand_contiguous),
                        };
                        self.finish_opacity();
                        self.commit_selection_with(
                            self.wand(start, contiguous),
                            mode,
                            self.tool.label_key(),
                        );
                        preview = self.tab().editor.selection.clone();
                        ui.ctx().request_repaint();
                    }
                } else if matches!(self.tool, Tool::Select(_) | Tool::Lasso) {
                    if can_begin
                        && self.tab().selection_gesture.is_none()
                        && let Some(start_pt) = start
                    {
                        let pressed = self.shortcuts.mouse.pressed_in(ui.ctx(), Scope::Selection);
                        if let Some((button, action)) = pressed {
                            let (combine, constrain) = match action {
                                MouseAction::Select => (self.selection_combine, false),
                                MouseAction::SelectSquare => (self.selection_combine, true),
                                MouseAction::SelectAdd => (Combine::Add, false),
                                MouseAction::SelectSubtract => (Combine::Subtract, false),
                                MouseAction::SelectXor => (Combine::Xor, false),
                                MouseAction::SelectIntersect => (Combine::Intersect, false),
                                _ => (self.selection_combine, false),
                            };
                            let world = origin
                                .or(pointer)
                                .map_or(vec2(start_pt.0 as f32, start_pt.1 as f32), |p| {
                                    viewport.to_world(p)
                                });
                            self.finish_opacity();
                            let tab = self.tab_mut();
                            tab.editor.finish_stroke();
                            tab.selection_gesture = Some(SelectionGesture {
                                anchor: start_pt,
                                anchor_f: vec2(start_pt.0 as f32, start_pt.1 as f32),
                                last_world: world,
                                button,
                                combine,
                                constrain,
                            });
                            tab.selection_path.clear();
                            tab.selection_path.push(start_pt);
                        }
                    }

                    if let Some((btn, mode, initial_constrain)) = self
                        .tab()
                        .selection_gesture
                        .as_ref()
                        .map(|g| (g.button, g.combine, g.constrain))
                    {
                        let (down, released) = ui.input(|input| {
                            (
                                input.pointer.button_down(btn),
                                input.pointer.button_released(btn),
                            )
                        });
                        if let Some(position) = pointer {
                            let pixel = viewport.to_world(position);
                            let relocating = matches!(self.tool, Tool::Select(_))
                                && ui.ctx().input(|i| {
                                    self.shortcuts
                                        .mouse
                                        .is_gesture_down(MouseAction::SelectionRelocate, i)
                                });
                            if let Some(g) = self.tab_mut().selection_gesture.as_mut() {
                                if relocating {
                                    let delta = pixel - g.last_world;
                                    g.anchor_f.x =
                                        (g.anchor_f.x + delta.x).clamp(0.0, (width - 1) as f32);
                                    g.anchor_f.y =
                                        (g.anchor_f.y + delta.y).clamp(0.0, (height - 1) as f32);
                                    g.anchor =
                                        (g.anchor_f.x.round() as u32, g.anchor_f.y.round() as u32);
                                }
                                g.last_world = pixel;
                            }
                            let anchor = self.tab().selection_gesture.as_ref().unwrap().anchor;
                            let mut end = (
                                (pixel.x.max(0.0) as u32).min(width - 1),
                                (pixel.y.max(0.0) as u32).min(height - 1),
                            );
                            let constrain = initial_constrain
                                || modifiers.shift
                                || self.shortcuts.mouse.at(
                                    ui.ctx(),
                                    Scope::Selection,
                                    Trigger::Button(btn),
                                    modifiers,
                                ) == Some(MouseAction::SelectSquare);
                            if constrain && matches!(self.tool, Tool::Select(_)) {
                                end = constrain_square_point(anchor, end, (width, height));
                            }
                            match self.tool {
                                Tool::Select(shape) => {
                                    let candidate = Selection::new_with_aa(
                                        shape,
                                        anchor,
                                        end,
                                        self.settings.antialiasing,
                                    );
                                    if released {
                                        self.commit_selection_with(
                                            Ok(candidate),
                                            mode,
                                            self.tool.label_key(),
                                        );
                                        preview = self.tab().editor.selection.clone();
                                    } else {
                                        preview = self.selection_candidate(candidate, mode).ok();
                                    }
                                }
                                Tool::Lasso => {
                                    if self.tab().selection_path.last() != Some(&end) {
                                        self.tab_mut().selection_path.push(end);
                                    }
                                    if released
                                        || (self.selection_feather > 0
                                            && self.tab().selection_path.len() >= 3)
                                    {
                                        let selection = Selection::lasso_with_aa(
                                            (width, height),
                                            &self.tab().selection_path,
                                            self.settings.antialiasing,
                                        );
                                        if released {
                                            self.commit_selection_with(
                                                selection,
                                                mode,
                                                self.tool.label_key(),
                                            );
                                            preview = self.tab().editor.selection.clone();
                                        } else {
                                            preview = selection
                                                .and_then(|candidate| {
                                                    self.selection_candidate(candidate, mode)
                                                })
                                                .ok();
                                        }
                                    } else if self.tab().selection_path.len() >= 2 {
                                        let points = self
                                            .tab()
                                            .selection_path
                                            .iter()
                                            .map(|&(x, y)| {
                                                viewport
                                                    .to_screen(vec2(x as f32 + 0.5, y as f32 + 0.5))
                                            })
                                            .collect::<Vec<_>>();
                                        paint_dashed_line(&painter, &points);
                                    }
                                }
                                _ => unreachable!(),
                            }
                        }
                        if released {
                            ui.ctx().request_repaint();
                        }
                        if !down || released {
                            let tab = self.tab_mut();
                            tab.selection_gesture = None;
                            tab.selection_path.clear();
                        }
                    }
                } else if matches!(
                    self.tool,
                    Tool::Gradient | Tool::LineCurve | Tool::DrawShape | Tool::Text
                ) {
                    if can_begin
                        && let Some(pos) = origin.or(pointer)
                        && document_point(pos).is_some()
                    {
                        let scope = match self.tool {
                            Tool::Gradient => Scope::Gradient,
                            Tool::LineCurve => Scope::LineCurve,
                            Tool::DrawShape => Scope::ShapeTool,
                            Tool::Text => Scope::Text,
                            _ => unreachable!(),
                        };
                        let pressed = self.shortcuts.mouse.pressed_in(ui.ctx(), scope);
                        if let Some((btn, action)) = pressed {
                            self.finish_opacity();
                            let world_pt = viewport.to_world(pos);
                            let created = match (self.tool, action) {
                                (
                                    Tool::Gradient,
                                    MouseAction::GradientPrimary | MouseAction::GradientSecondary,
                                ) => Some((
                                    ActiveSession::Gradient(GradientSession::new(
                                        world_pt,
                                        world_pt,
                                        self.palette.primary(),
                                        self.palette.secondary(),
                                        action == MouseAction::GradientSecondary,
                                        self.gradient_params(),
                                    )),
                                    true,
                                )),
                                (
                                    Tool::LineCurve,
                                    MouseAction::LinePrimary | MouseAction::LineSecondary,
                                ) => {
                                    let color =
                                        self.palette.color(action == MouseAction::LineSecondary);
                                    Some((
                                        ActiveSession::LineCurve(LineCurveSession::new(
                                            world_pt,
                                            world_pt,
                                            color,
                                            self.line_curve_params(),
                                        )),
                                        true,
                                    ))
                                }
                                (
                                    Tool::DrawShape,
                                    MouseAction::ShapePrimary | MouseAction::ShapeSecondary,
                                ) => {
                                    let (outline, fill) =
                                        self.palette.pair(action == MouseAction::ShapeSecondary);
                                    Some((
                                        ActiveSession::Shape(ShapeSession::new(
                                            world_pt,
                                            world_pt,
                                            outline,
                                            fill,
                                            self.shape_params(),
                                        )),
                                        true,
                                    ))
                                }
                                (Tool::Text, MouseAction::TextPlace) => Some((
                                    ActiveSession::Text(TextSession::new(
                                        world_pt,
                                        self.palette.primary(),
                                        self.text_params(),
                                    )),
                                    false,
                                )),
                                _ => None,
                            };
                            if let Some((session, drag)) = created {
                                let tab = self.tab_mut();
                                tab.session = Some(session);
                                tab.session_creation = drag.then_some((btn, world_pt));
                                tab.editor.mark_full_refresh();
                            }
                            ui.ctx().request_repaint();
                        }
                    }
                } else {
                    self.tab_mut().selection_gesture = None;
                    if self.tool == Tool::CloneStamp
                        && let Some(anchor) = self.tab().clone_anchor
                    {
                        let src_pt = if let (Some(off), Some(pos)) =
                            (self.tab().clone_offset, pointer.and_then(document_point))
                        {
                            vec2(
                                (i64::from(pos.0) + off.0) as f32 + 0.5,
                                (i64::from(pos.1) + off.1) as f32 + 0.5,
                            )
                        } else {
                            vec2(anchor.0 as f32 + 0.5, anchor.1 as f32 + 0.5)
                        };
                        let sc = viewport.to_screen(src_pt);
                        let r = (self.diameter as f32 * 0.5 * zoom).max(4.0);
                        painter.circle_stroke(sc, r, egui::Stroke::new(1.0_f32, Color32::WHITE));
                        painter.line_segment(
                            [sc - vec2(5.0, 0.0), sc + vec2(5.0, 0.0)],
                            egui::Stroke::new(1.0_f32, Color32::BLACK),
                        );
                        painter.line_segment(
                            [sc - vec2(0.0, 5.0), sc + vec2(0.0, 5.0)],
                            egui::Stroke::new(1.0_f32, Color32::BLACK),
                        );
                    }
                    if can_begin
                        && self.tab().stroke_gesture.is_none()
                        && let Some(start_pt) = start
                    {
                        let scope = match self.tool {
                            Tool::Eraser => Scope::Eraser,
                            Tool::Pencil => Scope::Pencil,
                            Tool::Recolor => Scope::Recolor,
                            Tool::CloneStamp => Scope::CloneStamp,
                            _ => Scope::Brush,
                        };
                        let pressed = self.shortcuts.mouse.pressed_in(ui.ctx(), scope);
                        if let Some((btn, action)) = pressed {
                            match action {
                                MouseAction::BrushOptions | MouseAction::EraserOptions => {
                                    self.tool_size_popup = true;
                                }
                                MouseAction::BrushSampleColor => {
                                    let px = self.tab().editor.sample_pixel(start_pt, false);
                                    if btn == PointerButton::Secondary {
                                        self.palette.set_secondary(px);
                                    } else {
                                        self.palette.set_primary(px);
                                    }
                                }
                                MouseAction::RecolorSample => {
                                    let px = self.tab().editor.sample_pixel(start_pt, false);
                                    self.recolor_target = Some(px);
                                }
                                MouseAction::CloneSetAnchor => {
                                    let tab = self.tab_mut();
                                    tab.clone_anchor = Some(start_pt);
                                    tab.clone_offset = None;
                                    ui.ctx().request_repaint();
                                }
                                MouseAction::DrawPrimary
                                | MouseAction::DrawSecondary
                                | MouseAction::PencilPrimary
                                | MouseAction::PencilSecondary
                                | MouseAction::Erase
                                | MouseAction::RecolorPrimary
                                | MouseAction::RecolorSecondary
                                | MouseAction::ClonePaint => {
                                    let spec_and_size = match action {
                                        MouseAction::Erase => Some((
                                            StrokeSpec::Paint {
                                                primary: Pixel::default(),
                                                secondary: Pixel::default(),
                                                pattern: FillPattern::Solid,
                                                blend: StrokeBlend::Normal,
                                                hardness: self.hardness,
                                                spacing: self.spacing,
                                                is_eraser: true,
                                            },
                                            self.diameter,
                                        )),
                                        MouseAction::PencilPrimary
                                        | MouseAction::PencilSecondary => {
                                            let primary = self
                                                .palette
                                                .color(action == MouseAction::PencilSecondary);
                                            Some((
                                                StrokeSpec::Paint {
                                                    primary,
                                                    secondary: self.palette.secondary(),
                                                    pattern: FillPattern::Solid,
                                                    blend: self.stroke_blend,
                                                    hardness: 100,
                                                    spacing: 15,
                                                    is_eraser: false,
                                                },
                                                self.pencil_diameter,
                                            ))
                                        }
                                        MouseAction::DrawPrimary | MouseAction::DrawSecondary => {
                                            let (primary, secondary) = self
                                                .palette
                                                .pair(action == MouseAction::DrawSecondary);
                                            Some((
                                                StrokeSpec::Paint {
                                                    primary,
                                                    secondary,
                                                    pattern: self.fill_pattern,
                                                    blend: self.stroke_blend,
                                                    hardness: self.hardness,
                                                    spacing: self.spacing,
                                                    is_eraser: false,
                                                },
                                                self.diameter,
                                            ))
                                        }
                                        MouseAction::RecolorPrimary
                                        | MouseAction::RecolorSecondary => {
                                            let replacement = self
                                                .palette
                                                .color(action == MouseAction::RecolorSecondary);
                                            let target = self
                                                .recolor_target
                                                .unwrap_or(self.palette.secondary());
                                            Some((
                                                StrokeSpec::Recolor {
                                                    target,
                                                    replacement,
                                                    tolerance_pct: self.color_tolerance,
                                                    alpha_mode: self.alpha_match,
                                                    hardness: self.hardness,
                                                    spacing: self.spacing,
                                                },
                                                self.diameter,
                                            ))
                                        }
                                        MouseAction::ClonePaint => {
                                            if let Some(anchor) = self.tab().clone_anchor {
                                                let offset = self.tab().clone_offset.unwrap_or((
                                                    i64::from(anchor.0) - i64::from(start_pt.0),
                                                    i64::from(anchor.1) - i64::from(start_pt.1),
                                                ));
                                                self.tab_mut().clone_offset = Some(offset);
                                                Some((
                                                    StrokeSpec::Clone {
                                                        offset,
                                                        blend: self.stroke_blend,
                                                        hardness: self.hardness,
                                                        spacing: self.spacing,
                                                    },
                                                    self.diameter,
                                                ))
                                            } else {
                                                self.notice = Some((
                                                    i18n::format(
                                                        "clone-source-hint",
                                                        &[&self.shortcuts.mouse_hint(
                                                            MouseAction::CloneSetAnchor,
                                                        )],
                                                    ),
                                                    false,
                                                ));
                                                None
                                            }
                                        }
                                        _ => None,
                                    };
                                    if let Some((spec, diameter)) = spec_and_size {
                                        self.finish_opacity();
                                        let aa_mode = self.settings.antialiasing;
                                        let tab = self.tab_mut();
                                        let waiting_for_drag =
                                            tab.editor.selection.as_ref().is_some_and(
                                                |selection| selection.coverage_u8(start_pt) == 0,
                                            );
                                        tab.stroke_gesture = Some(StrokeGesture {
                                            button: btn,
                                            waiting_for_drag,
                                        });
                                        tab.editor.begin_stroke_with(spec, diameter, aa_mode);
                                        if !waiting_for_drag {
                                            tab.editor.draw_to(Some(start_pt));
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    if let Some(StrokeGesture {
                        button,
                        waiting_for_drag,
                    }) = self.tab().stroke_gesture
                    {
                        let (down, released) = ui.input(|input| {
                            (
                                input.pointer.button_down(button),
                                input.pointer.button_released(button),
                            )
                        });
                        if (down || released)
                            && (!waiting_for_drag
                                || response.dragged_by(button)
                                || response.drag_stopped_by(button))
                        {
                            let tab = self.tab_mut();
                            tab.stroke_gesture.as_mut().unwrap().waiting_for_drag = false;
                            tab.editor.draw_to(pointer.and_then(document_point));
                        }
                        if !down || released {
                            self.tab_mut().editor.finish_stroke();
                            self.tab_mut().stroke_gesture = None;
                            if released {
                                ui.ctx().request_repaint();
                            }
                        }
                    }
                }
            }
            if let Some(selection) = preview {
                paint_selection_overlay(&painter, rect, zoom, (width, height), &selection);
            }
            let dpi = self.tab().editor.document.resolution_dpi();
            self.tab().view.guides(ui, rect, zoom, dpi);
            if !modal_open {
                self.paint_stroke_size_cursor(&response, &canvas_overlay, zoom);
            }
        });
        self.tab_mut().view.offset = output.state.offset;
        zoom
    }

    fn paint_canvas_guides(
        &self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        rect: Rect,
        zoom: f32,
        size: Point,
    ) {
        let tab = self.tab();
        if let Some(selection) = tab.editor.selection.as_ref() {
            paint_selection_overlay(painter, rect, zoom, size, selection);
        }
        tab.view
            .guides(ui, rect, zoom, tab.editor.document.resolution_dpi());
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.tool_size_popup {
            let mut open = true;
            egui::Window::new(tr("stroke-size"))
                .id(egui::Id::new("stroke_size"))
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.add(
                        egui::Slider::new(&mut self.diameter, 1..=MAX_BRUSH_DIAMETER)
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
            let response = modal(ctx, "discard").show(ctx, |ui| {
                ui.heading(i18n::format("save-changes", &[&doc_name]));
                ui.horizontal(|ui| {
                    (
                        ui.button(tr("save-continue")).clicked(),
                        ui.button(tr("discard-continue")).clicked(),
                        ui.button(tr("cancel")).clicked(),
                    )
                })
                .inner
            });
            let (save, discard, cancel) = response.inner;
            if discard {
                self.pending_close = None;
                self.advance_close_flow(ctx, scope, tab_index);
            } else if save {
                self.switch_tab(tab_index);
                if self.save_project(ctx, false) {
                    self.pending_close = None;
                    self.advance_close_flow(ctx, scope, tab_index);
                } else if self.save_dialog.is_some()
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
                    let result = dialog.write_to_disk();
                    let ok = result.is_ok();
                    let is_project = dialog.is_project();
                    let path = dialog.path;
                    if ok && is_project {
                        self.mark_project_saved(path, true);
                    }
                    self.report(
                        result,
                        if is_project {
                            tr("project-saved")
                        } else {
                            tr("png-exported")
                        },
                    );
                    if let Some(pending) = self.pending_close.take()
                        && ok
                        && pending.waiting_save_dialog
                    {
                        self.advance_close_flow(ctx, pending.scope, pending.tab_index);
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
                ui.heading(tr("new-image"));
                ui.horizontal(|ui| {
                    dimension_inputs(ui, &mut width, &mut height, limit, true);
                });
                ui.horizontal(|ui| {
                    (
                        ui.button(tr("create")).clicked(),
                        ui.button(tr("cancel")).clicked(),
                    )
                })
                .inner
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

fn constrain_square_point(anchor: Point, end: Point, size: Point) -> Point {
    let dx = end.0 as i64 - anchor.0 as i64;
    let dy = end.1 as i64 - anchor.1 as i64;
    let side = dx.abs().max(dy.abs());
    let sx = if dx >= 0 { 1 } else { -1 };
    let sy = if dy >= 0 { 1 } else { -1 };
    (
        (anchor.0 as i64 + sx * side).clamp(0, i64::from(size.0) - 1) as u32,
        (anchor.1 as i64 + sy * side).clamp(0, i64::from(size.1) - 1) as u32,
    )
}

fn paint_dashed_line(painter: &egui::Painter, points: &[egui::Pos2]) {
    painter.add(egui::Shape::line(
        points.to_vec(),
        egui::Stroke::new(2.0_f32, Color32::BLACK),
    ));
    painter.extend(egui::Shape::dashed_line(
        points,
        egui::Stroke::new(1.0_f32, Color32::WHITE),
        4.0,
        4.0,
    ));
}

fn paint_selection_overlay(
    painter: &egui::Painter,
    canvas: Rect,
    zoom: f32,
    size: Point,
    selection: &Selection,
) {
    let clip = painter.clip_rect();
    let from = (clip.min - canvas.min) / zoom;
    let to = (clip.max - canvas.min) / zoom;
    let start = (from.x.floor() as u32, from.y.floor() as u32);
    let end = (
        (to.x.ceil() as u32).min(size.0),
        (to.y.ceil() as u32).min(size.1),
    );
    let stride = (2.0 / zoom).ceil().max(1.0) as u32;

    match &selection.region {
        Region::Shape(shape, (min, max)) => {
            let bounds = Rect::from_min_max(
                canvas.min + zoom * vec2(min.0 as f32, min.1 as f32),
                canvas.min + zoom * vec2(max.0 as f32 + 1.0, max.1 as f32 + 1.0),
            );
            let stride = (1.0 / zoom).ceil().max(1.0) as u32;
            if selection.inverted {
                paint_selection_coverage(painter, canvas, zoom, (start, end), stride, selection);
            } else if *shape == Shape::Rectangle {
                painter.rect_filled(bounds, 0, selection_tint(255 / 3));
            } else {
                // Restrict ellipse coverage sampling to its visible bounds.
                let start = (start.0.max(min.0), start.1.max(min.1));
                let end = (end.0.min(max.0 + 1), end.1.min(max.1 + 1));
                paint_selection_coverage(painter, canvas, zoom, (start, end), stride, selection);
            }
            match shape {
                Shape::Rectangle => paint_dashed_line(painter, &rectangle_outline(bounds)),
                Shape::Ellipse => {
                    let points = (0..=96)
                        .map(|step| {
                            let angle = std::f32::consts::TAU * step as f32 / 96.0;
                            bounds.center() + Vec2::angled(angle) * (bounds.size() * 0.5)
                        })
                        .collect::<Vec<_>>();
                    paint_dashed_line(painter, &points);
                }
            }
        }
        Region::Mask(_) => {
            paint_selection_coverage(painter, canvas, zoom, (start, end), stride, selection);
            for y in (start.1..end.1).step_by(stride as usize) {
                for x in (start.0..end.0).step_by(stride as usize) {
                    let here = selection.contains((x, y));
                    let top_left = canvas.min + zoom * vec2(x as f32, y as f32);
                    let cell = vec2(
                        (size.0 - x).min(stride) as f32,
                        (size.1 - y).min(stride) as f32,
                    ) * zoom;
                    let color = if (x / stride + y / stride).is_multiple_of(2) {
                        Color32::BLACK
                    } else {
                        Color32::WHITE
                    };
                    let stroke = egui::Stroke::new(1.0_f32, color);
                    if (x >= stride && selection.contains((x - stride, y))) != here {
                        painter.line_segment([top_left, top_left + vec2(0.0, cell.y)], stroke);
                    }
                    if (y >= stride && selection.contains((x, y - stride))) != here {
                        painter.line_segment([top_left, top_left + vec2(cell.x, 0.0)], stroke);
                    }
                    if here && x.saturating_add(stride) >= size.0 {
                        let right = top_left + vec2(cell.x, 0.0);
                        painter.line_segment([right, right + vec2(0.0, cell.y)], stroke);
                    }
                    if here && y.saturating_add(stride) >= size.1 {
                        let bottom = top_left + vec2(0.0, cell.y);
                        painter.line_segment([bottom, bottom + vec2(cell.x, 0.0)], stroke);
                    }
                }
            }
        }
    }
    if selection.inverted {
        let rect = canvas.shrink(1.0);
        if rect.is_positive() {
            paint_dashed_line(painter, &rectangle_outline(rect));
        }
    }
}

fn selection_tint(opacity: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(105, 80, 230, opacity)
}

fn paint_selection_coverage(
    painter: &egui::Painter,
    canvas: Rect,
    zoom: f32,
    (start, end): (Point, Point),
    stride: u32,
    selection: &Selection,
) {
    let mut mesh = egui::Mesh::default();
    for y in (start.1..end.1).step_by(stride as usize) {
        let mut x = start.0;
        while x < end.0 {
            let opacity = selection.coverage_u8((x, y)).div_ceil(3);
            let mut next = x.saturating_add(stride);
            while next < end.0 && selection.coverage_u8((next, y)).div_ceil(3) == opacity {
                next = next.saturating_add(stride);
            }
            if opacity > 0 {
                let top_left = canvas.min + zoom * vec2(x as f32, y as f32);
                let bottom_right = canvas.min
                    + zoom
                        * vec2(
                            next.min(end.0) as f32,
                            y.saturating_add(stride).min(end.1) as f32,
                        );
                mesh.add_colored_rect(
                    Rect::from_min_max(top_left, bottom_right),
                    selection_tint(opacity),
                );
            }
            x = next;
        }
    }
    if !mesh.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
}

fn pick_image_file(title: &str) -> Option<PathBuf> {
    FileDialog::new()
        .set_title(title)
        .add_filter(tr("supported-files"), &[PDN_EXT, "png"])
        .add_filter(tr("png-image"), &["png"])
        .add_filter(tr("pdn-document"), &["pdn"])
        .pick_file()
}

/// Shows an item that can be dragged onto another one to reorder them, and
/// returns the move when one is dropped here. The item senses drags beneath its
/// contents, so the buttons inside it keep their clicks.
fn reorderable_item(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    index: usize,
    contents: impl FnOnce(&mut egui::Ui),
) -> Option<(usize, usize)> {
    let item = egui::UiBuilder::new()
        .id_salt(id)
        .sense(egui::Sense::drag());
    let response = ui.scope_builder(item, contents).response;
    response.dnd_set_drag_payload(index);
    response
        .dnd_release_payload::<usize>()
        .map(|from| (*from, index))
        .filter(|(from, to)| from != to)
}

/// A soft dashed border, rounded like a layer row, around an item being
/// dragged.
fn paint_drag_outline(painter: &egui::Painter, rect: Rect, color: Color32) {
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

fn new_document(width: u32, height: u32) -> io::Result<Document> {
    let mut document = Document::new(width, height)?;
    document.set_layer_name(0, i18n::logical_text("background"))?;
    document.fill_layer(0, Pixel([255, 255, 255, 255]))?;
    Ok(document)
}

fn open_document(path: &Path) -> io::Result<(Document, bool)> {
    let file = BufReader::new(File::open(path)?);
    let pdn = has_extension(path, PDN_EXT);
    let document = if pdn {
        Document::read_pdn(file)?
    } else {
        let mut document = Document::read_png(file)?;
        document.set_layer_name(0, i18n::logical_text("background"))?;
        document
    };
    Ok((document, pdn))
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn write_pdn_atomically(document: &Document, path: &Path, replace: bool) -> io::Result<()> {
    let mut bytes = Vec::new();
    document.write_pdn(&mut bytes)?;
    storage::atomic_write_bytes(path, &bytes, replace)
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
            self.request(ctx, Action::Close);
        }
        let mut handled_session_key = false;
        let escape = !self.has_modal_open()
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
                                    self.tab_mut().zoom = None;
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

        egui::SidePanel::left("tool_rail")
            .exact_width(78.0)
            .show_separator_line(false)
            .frame(workspace_frame.inner_margin(egui::Margin {
                left: CARD_GAP,
                right: 0,
                top: CARD_GAP,
                bottom: CARD_GAP,
            }))
            .show(ctx, |ui| self.tool_rail(ui));

        egui::SidePanel::right("inspector")
            .exact_width(246.0)
            .show_separator_line(false)
            .frame(workspace_frame.inner_margin(egui::Margin {
                left: 0,
                right: CARD_GAP,
                top: CARD_GAP,
                bottom: CARD_GAP,
            }))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = f32::from(CARD_GAP);
                self.inspector(ui);
            });

        egui::CentralPanel::default()
            .frame(workspace_frame.inner_margin(egui::Margin::symmetric(CARD_GAP, 4)))
            .show(ctx, |ui| {
                self.workspace_tabs(ui);
                ui.add_space(2.0);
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
        self.geometry_dialogs(ctx);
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

    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.ui_frame(ctx);
    }
}

#[cfg(test)]
mod tests;
