//! Calls into Windows.

use std::fs::{self, OpenOptions};

use crate::System;

pub(crate) const SYSTEM: System = System::Windows;

/// Not read yet: the Windows item settles how, without `unsafe` code.
pub(crate) fn physical_memory() -> Option<u64> {
    None
}

/// New files inherit the folder's permissions.
pub(crate) fn new_file_permissions() -> Option<fs::Permissions> {
    None
}

/// Windows has no FIFOs among files, and opening a file does not block.
pub(crate) fn open_without_blocking(options: &mut OpenOptions) -> &mut OpenOptions {
    options
}
