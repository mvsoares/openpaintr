//! Helpers for tests of behavior that only some systems have. Each says whether
//! it could do its work, so that a test can skip what the system lacks.

use std::{io, path::Path};

/// Creates a FIFO at `path`; `false` where the system has none.
pub fn make_fifo(path: &Path) -> io::Result<bool> {
    #[cfg(unix)]
    {
        let status = std::process::Command::new("mkfifo").arg(path).status()?;
        Ok(status.success())
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(false)
    }
}

/// Sets the Unix permission bits of `path`; `false` where there are none.
pub fn set_mode(path: &Path, mode: u32) -> io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
        Ok(true)
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(false)
    }
}

/// A file that never ends, such as `/dev/zero`, if the system has one.
pub fn endless_file() -> Option<&'static Path> {
    cfg!(unix).then(|| Path::new("/dev/zero"))
}
