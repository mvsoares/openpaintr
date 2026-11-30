//! Copying and pasting pixels, documents, and selection masks.

use super::App;
use super::geometry::Affine;
use super::i18n::text as tr;
use super::selection::{Selection, Shape};
use super::session::ActiveSession;
use super::transform::Transform;
use super::widgets::max_canvas_side;
use eframe::egui;
use eframe::egui::vec2;
use std::io;

impl App {
    pub(super) fn copy_to_clipboard(&mut self, flattened: bool, cut: bool) {
        self.finish_opacity();
        self.tab_mut().editor.finish_stroke();
        match self.tab().editor.copy_image(flattened) {
            Ok(image) => {
                let system = self.clipboard.put(image);
                if cut {
                    let soft = self.tab().editor.has_soft_selection();
                    match self.tab_mut().editor.cut_image() {
                        Ok(changed) => {
                            if changed {
                                self.tab_mut().editor.mark_full_refresh();
                            }
                            let editor = &self.tab().editor;
                            if let Some(stamp) = editor
                                .document
                                .layer_revision(editor.selected)
                                .filter(|_| changed && soft)
                            {
                                self.clipboard.mark_cut(stamp);
                            }
                        }
                        Err(error) => {
                            self.report(Err(error), "");
                            return;
                        }
                    }
                }
                self.report(
                    Ok(()),
                    if system {
                        tr("image-copied")
                    } else {
                        tr("image-copied-internally")
                    },
                );
            }
            Err(error) => self.report(Err(error), ""),
        }
    }

    /// Says that a paste took the Merge mode.
    pub(super) fn report_merge(&mut self) {
        let key = if self.tab_mut().editor.take_edge_missed() {
            "merge-edge-missed"
        } else {
            "merge-mode-applied"
        };
        self.report(Ok(()), tr(key));
    }

    pub(super) fn paste_from_clipboard(&mut self, new_layer: bool) {
        self.finish_opacity();
        self.commit_active_session();
        if new_layer {
            let result = self.clipboard.get().and_then(|image| {
                let cut = self.clipboard.cut_of(&image);
                self.tab_mut().editor.paste_cut_into_new_layer(image, cut)
            });
            let merged = matches!(result, Ok(true));
            self.finish_geometry(result.map(drop));
            if merged {
                self.report_merge();
            }
            return;
        }
        match self.clipboard.get() {
            Ok(mut image) => {
                let cut = self.clipboard.cut_of(&image);
                let size = self.tab().editor.document.dimensions();
                image.origin = image.clamped_origin(size);
                let end = (
                    (image.origin.0 + image.size.0.saturating_sub(1)).min(size.0 - 1),
                    (image.origin.1 + image.size.1.saturating_sub(1)).min(size.1 - 1),
                );
                let min = vec2(image.origin.0 as f32, image.origin.1 as f32);
                let max = vec2(end.0 as f32 + 1.0, end.1 as f32 + 1.0);
                let mut affine = Affine::centered(size);
                let center = (min + max) * 0.5;
                affine.center = (f64::from(center.x), f64::from(center.y));
                let tab = self.tab_mut();
                tab.editor.set_selection(
                    Some(Selection::new(Shape::Rectangle, image.origin, end)),
                    "paste",
                );
                tab.editor.restore_cut(&image, cut);
                tab.session = Some(ActiveSession::Transform(Transform::with_floating(
                    affine,
                    (min, max),
                    image,
                )));
                tab.editor.mark_full_refresh();
            }
            Err(error) => self.report(Err(error), ""),
        }
    }

    pub fn paste_new_document(&mut self, ctx: &egui::Context) {
        let result = (|| {
            let image = self.clipboard.get()?;
            let (width, height) = image.size;
            let limit = max_canvas_side(ctx) as usize;
            if width.max(height) as usize > limit {
                return Err(io::Error::other(tr("clipboard-image-too-large")));
            }
            let mut doc = super::new_document(width, height)?;
            doc.swap_layer_pixels(0, &mut image.pixels.into())?;
            self.open_in_new_tab(doc, super::i18n::logical_text("image-pasted").into(), None);
            self.tab_mut().editor.mark_new_content();
            Ok(())
        })();
        self.report(result, "");
    }

    pub(super) fn copy_mask(&mut self) {
        let dims = self.tab().editor.document.dimensions();
        if let Some(mask) = &self.tab().editor.selection {
            self.clipboard.mask = Some((mask.clone(), dims));
        }
    }

    pub(super) fn paste_mask(&mut self, mode: super::selection::Combine) {
        let Some((mask, old_size)) = &self.clipboard.mask else {
            return;
        };
        let size = self.tab().editor.document.dimensions();
        let result = mask
            .fit_to(*old_size, size)
            .and_then(|mask| mask.combine(self.tab().editor.selection.as_ref(), size, mode));
        match result {
            Ok(mask) => self
                .tab_mut()
                .editor
                .set_selection(Some(mask), "paste-mask"),
            Err(error) => self.report(Err(error), ""),
        }
    }
}
