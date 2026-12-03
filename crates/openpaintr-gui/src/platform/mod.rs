//! What the interface does differently on each operating system, in one place:
//! how the window connects to the desktop, which graphics interface draws it,
//! the system clipboard beyond what `arboard` does, and how file dialogs match
//! extensions. Everything else asks
//! these functions; what is not about the window toolkit is in the
//! `openpaintr-platform` crate.

#[cfg_attr(target_os = "linux", path = "linux/mod.rs")]
#[cfg_attr(not(target_os = "linux"), path = "other.rs")]
mod system;

pub(crate) use system::{
    SystemClipboard, configure_event_loop, dialog_pattern, graphics_instance, prefers_opengl,
};
