//! Systems the program does not follow yet: Linux's conventions, and nothing
//! read from the system.

use std::fs::{self, OpenOptions};

use crate::System;

pub(crate) const SYSTEM: System = System::Linux;

pub(crate) fn physical_memory() -> Option<u64> {
    None
}

pub(crate) fn new_file_permissions() -> Option<fs::Permissions> {
    None
}

pub(crate) fn open_without_blocking(options: &mut OpenOptions) -> &mut OpenOptions {
    options
}
