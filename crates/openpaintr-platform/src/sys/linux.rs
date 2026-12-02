//! Calls into Linux.

use std::{
    fs::{self, OpenOptions},
    io::Read as _,
    os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _},
};

use crate::System;

pub(crate) const SYSTEM: System = System::Linux;

/// More than `/proc/meminfo` ever holds.
const MEMINFO_LIMIT: u64 = 64 * 1024;

pub(crate) fn physical_memory() -> Option<u64> {
    let mut text = String::new();
    fs::File::open("/proc/meminfo")
        .ok()?
        .take(MEMINFO_LIMIT)
        .read_to_string(&mut text)
        .ok()?;
    crate::linux::mem_total(&text)
}

pub(crate) fn new_file_permissions() -> Option<fs::Permissions> {
    Some(fs::Permissions::from_mode(0o666))
}

pub(crate) fn open_without_blocking(options: &mut OpenOptions) -> &mut OpenOptions {
    // `O_NONBLOCK` on x86-64 and AArch64.
    options.custom_flags(0o4000)
}
