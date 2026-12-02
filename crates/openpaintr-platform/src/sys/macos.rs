//! Calls into macOS.

use std::{
    fs::{self, OpenOptions},
    os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _},
};

use crate::System;

pub(crate) const SYSTEM: System = System::MacOs;

/// Not read yet: the macOS item settles how, without `unsafe` code.
pub(crate) fn physical_memory() -> Option<u64> {
    None
}

pub(crate) fn new_file_permissions() -> Option<fs::Permissions> {
    Some(fs::Permissions::from_mode(0o666))
}

pub(crate) fn open_without_blocking(options: &mut OpenOptions) -> &mut OpenOptions {
    // `O_NONBLOCK` in macOS's `<fcntl.h>`.
    options.custom_flags(0x0004)
}
