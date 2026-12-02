//! Systems where `winit`, `arboard`, and the file dialogs need no help.

use std::io;

use openpaintr_core::Pixel;

use crate::selection::Point;

/// Nothing beyond `arboard`.
pub(crate) struct SystemClipboard;

impl SystemClipboard {
    pub(crate) fn new() -> Self {
        Self
    }

    pub(crate) fn attach_window(&mut self, _window: &eframe::CreationContext<'_>) {}

    pub(crate) fn poll(&mut self) {}

    pub(crate) fn supersede_selection(&mut self) {}

    pub(crate) fn get_image(&mut self) -> io::Result<Option<(Point, Vec<Pixel>)>> {
        Ok(None)
    }

    pub(crate) fn image_from_files(
        &mut self,
        _system: &mut arboard::Clipboard,
    ) -> io::Result<Option<(Point, Vec<Pixel>)>> {
        Ok(None)
    }
}

/// The toolkit chooses on its own.
pub(crate) fn configure_event_loop(_options: &mut eframe::NativeOptions) {}

/// File dialogs match extensions in either case.
pub(crate) fn dialog_pattern(extension: &str) -> String {
    extension.to_owned()
}
