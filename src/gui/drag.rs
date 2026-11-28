//! A drag of one of a session's handles.

use eframe::egui::Vec2;

/// State captured when a handle drag begins: the grabbed handle, a snapshot of
/// the session state at that moment, and the world-space drag origin.
#[derive(Clone, Copy, Debug)]
pub struct HandleDrag<H, S> {
    pub handle: H,
    pub start: S,
    pub origin: Vec2,
}
