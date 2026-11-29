//! Opening, importing, saving, and exporting files.

use super::dialogs::{SaveFormat, SaveOptionsDialog};
use super::i18n::text as tr;
use super::widgets::max_texture_side;
use super::{App, PDN_EXT, i18n, storage};
use eframe::egui;
use openpaintr_core::{Document, Pixel};
use openpaintr_engine::files;
pub(super) use openpaintr_engine::files::has_extension;
use rfd::FileDialog;
use std::io;
use std::path::{Path, PathBuf};

/// The choices of files to open: each label and its extensions.
pub(super) fn open_filters() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        (tr("supported-files"), vec![PDN_EXT, "png"]),
        (tr("png-image"), vec!["png"]),
        (tr("pdn-document"), vec!["pdn"]),
    ]
}

pub(super) fn pick_image_file(title: &str) -> Option<PathBuf> {
    open_filters()
        .into_iter()
        .fold(
            FileDialog::new().set_title(title),
            |dialog, (label, extensions)| dialog.add_filter(label, &extensions),
        )
        .pick_file()
}

/// The path to save to, from the one chosen in a dialog for files ending in
/// `ext`, and whether replacing an existing file still needs confirmation. The
/// extension is added if missing; `None` for another one.
pub(super) fn chosen_save_path(mut path: PathBuf, ext: &str) -> Option<(PathBuf, bool)> {
    let extension_added = path.extension().is_none();
    if extension_added {
        path.set_extension(ext);
    }
    // The dialog confirmed only the name as chosen.
    has_extension(&path, ext).then(|| {
        let needs_confirm = extension_added && path.exists();
        (path, needs_confirm)
    })
}

pub(super) fn new_document(width: u32, height: u32) -> io::Result<Document> {
    let mut document = Document::new(width, height)?;
    document.set_layer_name(0, i18n::logical_text("background"))?;
    document.fill_layer(0, Pixel([255, 255, 255, 255]))?;
    Ok(document)
}

pub(super) fn open_document(path: &Path) -> io::Result<(Document, bool)> {
    let (mut document, pdn) = files::read_document(path)?;
    if !pdn {
        document.set_layer_name(0, i18n::logical_text("background"))?;
    }
    Ok((document, pdn))
}

pub(super) fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub(super) fn write_pdn_atomically(
    document: &Document,
    path: &Path,
    replace: bool,
) -> io::Result<()> {
    let mut bytes = Vec::new();
    document.write_pdn(&mut bytes)?;
    storage::atomic_write_bytes(path, &bytes, replace)
}

impl App {
    pub(super) fn mark_project_saved(&mut self, path: PathBuf, update_project_path: bool) {
        let tab = self.tab_mut();
        tab.name = display_name(&path);
        if update_project_path {
            tab.project_path = Some(path.clone());
        }
        tab.editor.mark_saved();
        self.recent.push(path);
    }

    pub(super) fn prompt_save_options(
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
        if let Some(path) = FileDialog::new()
            .set_title(title)
            .add_filter(filter_label, &[ext])
            .set_file_name(format!("{base}.{ext}"))
            .save_file()
        {
            let Some((path, needs_confirm)) = chosen_save_path(path, ext) else {
                self.report(
                    Err(io::Error::new(io::ErrorKind::InvalidInput, tr(bad_ext_key))),
                    "",
                );
                return false;
            };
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

    pub(super) fn open_path(&mut self, ctx: &egui::Context, path: PathBuf) {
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

    pub(super) fn import_layer_from_file(&mut self, ctx: &egui::Context) {
        if let Some(path) = pick_image_file(tr("import-layer-file")) {
            self.import_layer(ctx, &path);
        }
    }

    pub(super) fn import_layer(&mut self, ctx: &egui::Context, path: &Path) {
        let result = (|| {
            let (imported, _) = open_document(path)?;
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

    pub(super) fn save_project(&mut self, ctx: &egui::Context, save_as: bool) -> bool {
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

    pub(super) fn export(&mut self, ctx: &egui::Context) {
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
}
