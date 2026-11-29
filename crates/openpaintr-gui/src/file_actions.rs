//! Opening, importing, saving, and exporting files.

use super::dialogs::SaveOptionsDialog;
use super::i18n::text as tr;
use super::widgets::max_texture_side;
use super::{App, i18n, storage};
use eframe::egui;
use openpaintr_codecs::{Codec, Loss, Registry, unsupported_format};
use openpaintr_core::{Document, Pixel};
pub(super) use openpaintr_engine::files::has_extension;
use openpaintr_engine::files::{self, Opened, SaveFormat};
use rfd::FileDialog;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The choices of files to open: each label and its extensions.
pub(super) fn open_filters(formats: &Registry) -> Vec<(&str, Vec<&str>)> {
    let all = formats
        .readable()
        .flat_map(|codec| codec.format().extensions.iter().copied())
        .collect();
    // Then each format, the last registered first.
    let mut each: Vec<_> = formats
        .readable()
        .map(|codec| {
            let format = codec.format();
            (tr(format.name_key), format.extensions.to_vec())
        })
        .collect();
    each.reverse();
    std::iter::once((tr("supported-files"), all))
        .chain(each)
        .collect()
}

pub(super) fn pick_image_file(formats: &Registry, title: &str) -> Option<PathBuf> {
    open_filters(formats)
        .into_iter()
        .fold(
            FileDialog::new().set_title(title),
            |dialog, (label, extensions)| dialog.add_filter(label, &extensions),
        )
        .pick_file()
}

/// The path to save to, from the one chosen in a dialog for files ending in one
/// of `extensions`, and whether replacing an existing file still needs
/// confirmation. The first extension is added if there is none; `None` for
/// another one.
pub(super) fn chosen_save_path(mut path: PathBuf, extensions: &[&str]) -> Option<(PathBuf, bool)> {
    let extension_added = path.extension().is_none();
    if extension_added {
        path.set_extension(extensions.first()?);
    }
    // The dialog confirmed only the name as chosen.
    extensions
        .iter()
        .any(|extension| has_extension(&path, extension))
        .then(|| {
            let needs_confirm = extension_added && path.exists();
            (path, needs_confirm)
        })
}

/// The formats that **Save** offers, or else those that export.
pub(super) fn save_formats(formats: &Registry, project: bool) -> impl Iterator<Item = &dyn Codec> {
    formats
        .writable()
        .filter(move |codec| codec.format().keeps_document() == project)
}

/// The format of the project file at `path`: that of its name if it keeps
/// documents, and otherwise the first that does.
fn project_format(formats: &Registry, path: &Path) -> io::Result<SaveFormat> {
    let named = save_formats(formats, true).find(|codec| {
        let extensions = codec.format().extensions;
        extensions
            .iter()
            .any(|extension| has_extension(path, extension))
    });
    let codec = named
        .or_else(|| save_formats(formats, true).next())
        .and_then(|codec| formats.shared(codec.format().id));
    codec.map(SaveFormat::of).ok_or_else(unsupported_format)
}

pub(super) fn new_document(width: u32, height: u32) -> io::Result<Document> {
    let mut document = Document::new(width, height)?;
    document.set_layer_name(0, i18n::logical_text("background"))?;
    document.fill_layer(0, Pixel([255, 255, 255, 255]))?;
    Ok(document)
}

pub(super) fn open_document(formats: &Registry, path: &Path) -> io::Result<Opened> {
    let mut opened = files::read_document(formats, path)?;
    if !opened.project {
        opened
            .document
            .set_layer_name(0, i18n::logical_text("background"))?;
    }
    Ok(opened)
}

/// What the interface says a file lost on opening; empty when nothing.
fn losses_text(losses: &[Loss]) -> String {
    let texts: Vec<_> = losses.iter().map(|loss| tr(loss.message().key)).collect();
    texts.join(" ")
}

pub(super) fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub(super) fn write_project_atomically(
    formats: &Registry,
    document: &Document,
    path: &Path,
    replace: bool,
) -> io::Result<()> {
    let bytes = project_format(formats, path)?.encode(document)?;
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

    /// Asks where to save, as a project or an export, and opens the options of
    /// the chosen format. `bad_ext_key` is the complaint about another
    /// extension when one format is offered.
    pub(super) fn prompt_save_options(
        &mut self,
        ctx: &egui::Context,
        title: &str,
        project: bool,
        bad_ext_key: &str,
    ) {
        let base = Path::new(self.tab().title())
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_else(|| self.tab().title())
            .to_owned();
        let formats = Arc::clone(&self.formats);
        let offered: Vec<_> = save_formats(&formats, project).collect();
        let extensions: Vec<_> = offered
            .iter()
            .flat_map(|codec| codec.format().extensions.iter().copied())
            .collect();
        let Some(first) = extensions.first() else {
            self.report(Err(unsupported_format()), "");
            return;
        };
        let dialog = offered
            .iter()
            .fold(FileDialog::new().set_title(title), |dialog, codec| {
                let format = codec.format();
                dialog.add_filter(tr(format.name_key), format.extensions)
            });
        let Some(path) = dialog.set_file_name(format!("{base}.{first}")).save_file() else {
            return;
        };
        let chosen = chosen_save_path(path, &extensions).and_then(|(path, needs_confirm)| {
            let codec = offered.iter().find(|codec| {
                let own = codec.format().extensions;
                own.iter().any(|extension| has_extension(&path, extension))
            })?;
            Some((formats.shared(codec.format().id)?, path, needs_confirm))
        });
        let Some((codec, path, needs_confirm)) = chosen else {
            let message = if offered.len() == 1 {
                tr(bad_ext_key).to_owned()
            } else {
                let endings: Vec<_> = extensions.iter().map(|ext| format!(".{ext}")).collect();
                i18n::format("use-extension", &[&endings.join(", ")])
            };
            let error = io::Error::new(io::ErrorKind::InvalidInput, message);
            self.report(Err(error), "");
            return;
        };
        self.save_dialog = Some(SaveOptionsDialog::new(
            path,
            SaveFormat::of(codec),
            needs_confirm,
            &self.tab().editor.document,
            ctx,
        ));
    }

    pub(super) fn open_path(&mut self, ctx: &egui::Context, path: PathBuf) {
        let result = (|| {
            let Opened {
                document,
                project,
                losses,
            } = open_document(&self.formats, &path)?;
            let (width, height) = document.dimensions();
            let limit = max_texture_side(ctx);
            if (width.max(height) as usize) > limit {
                return Err(io::Error::other(i18n::format("canvas-limit", &[&limit])));
            }
            let name = display_name(&path);
            let stored_path = project.then(|| path.clone());
            self.recent.push(path);
            self.open_in_new_tab(document, name, stored_path);
            Ok(losses)
        })();
        match result {
            Ok(losses) => {
                let message = format!("{} {}", tr("file-opened"), losses_text(&losses));
                self.report(Ok(()), message.trim_end());
            }
            Err(error) => self.report(Err(error), ""),
        }
    }

    pub(super) fn import_layer_from_file(&mut self, ctx: &egui::Context) {
        if let Some(path) = pick_image_file(&self.formats, tr("import-layer-file")) {
            self.import_layer(ctx, &path);
        }
    }

    pub(super) fn import_layer(&mut self, ctx: &egui::Context, path: &Path) {
        let mut lost = String::new();
        let result = (|| {
            let Opened {
                document: imported,
                losses,
                ..
            } = open_document(&self.formats, path)?;
            lost = losses_text(&losses);
            let cur = self.tab().editor.document.dimensions();
            let imp = imported.dimensions();
            let limit = max_texture_side(ctx);
            if (cur.0.max(imp.0).max(cur.1.max(imp.1)) as usize) > limit {
                return Err(io::Error::other(i18n::format("canvas-limit", &[&limit])));
            }
            self.tab_mut().editor.import_document_layers(imported)
        })();
        let imported = result.is_ok();
        self.finish_geometry(result);
        if imported && !lost.is_empty() {
            self.notice = Some((lost, false));
        }
    }

    pub(super) fn save_project(&mut self, ctx: &egui::Context, save_as: bool) -> bool {
        self.flush_edits();
        if !save_as && let Some(path) = self.tab().project_path.clone() {
            let document = &self.tab().editor.document;
            let result = write_project_atomically(&self.formats, document, &path, true);
            let saved = result.is_ok();
            if saved {
                self.mark_project_saved(path, false);
            }
            self.report(result, tr("project-saved"));
            return saved;
        }
        self.prompt_save_options(ctx, tr("save-as"), true, "use-pdn");
        false
    }

    pub(super) fn export(&mut self, ctx: &egui::Context) {
        self.flush_edits();
        self.prompt_save_options(ctx, tr("export-image"), false, "use-png");
    }
}
