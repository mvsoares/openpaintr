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

/// The peak resident memory of this process in KiB, where the system reports
/// it.
pub fn peak_resident_kib() -> Option<u64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let status = read_small("/proc/self/status")?;
    let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

/// The processor's model name, for benchmark records.
pub fn cpu_name() -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    read_small("/proc/cpuinfo")?
        .lines()
        .find_map(|line| line.strip_prefix("model name"))
        .map(|value| value.trim_start_matches([' ', '\t', ':']).to_owned())
}

/// The first processor's frequency governor, for benchmark records.
pub fn cpu_governor() -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    read_small("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")
        .map(|text| text.trim().to_owned())
}

/// The platform that `cargo metadata` may be limited to, so that only what the
/// build downloaded is needed; `None` to list every platform.
pub fn metadata_platform() -> Option<String> {
    cfg!(target_os = "linux").then(|| format!("{}-unknown-linux-gnu", std::env::consts::ARCH))
}

/// A system file of at most 1 MiB, as text.
fn read_small(path: &str) -> Option<String> {
    use std::io::Read as _;
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(1024 * 1024)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}
