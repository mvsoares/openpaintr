//! Keeping the textures of the active document up to date.

use crate::gui::App;
use crate::gui::i18n::text as tr;
use crate::gui::session::ActiveSession;
use crate::gui::widgets::pixels_to_color_image;
use eframe::egui;
use eframe::egui::TextureOptions;

impl App {
    /// Redraws the thumbnails of what changed in the active document.
    pub(in crate::gui) fn refresh_thumbnails(&mut self, ctx: &egui::Context) {
        let busy = self.has_active_session() || ctx.input(|input| input.pointer.any_down());
        let tab = &mut self.tabs[self.active_tab];
        let changes = tab.editor.take_layer_changes();
        tab.thumbnails.layers_changed(changes);
        tab.thumbnails.refresh(ctx, &tab.editor.document, busy);
    }

    pub(in crate::gui) fn refresh_image(&mut self, ctx: &egui::Context) {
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
}
