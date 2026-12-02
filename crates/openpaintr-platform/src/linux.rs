//! Linux, following the XDG base directory specification.

use std::path::PathBuf;

use crate::{Environment, System, UserDirectory};

/// The name of the program's directories.
const NAME: &str = "openpaintr";

pub(crate) fn user_dir(env: &Environment<'_>, kind: UserDirectory) -> Option<PathBuf> {
    let (variable, below_home) = match kind {
        UserDirectory::Config => ("XDG_CONFIG_HOME", ".config"),
        UserDirectory::State => ("XDG_STATE_HOME", ".local/state"),
    };
    env.absolute(System::Linux, variable)
        .or_else(|| {
            env.absolute(System::Linux, "HOME")
                .map(|home| home.join(below_home))
        })
        .map(|root| root.join(NAME))
}

/// The system data directories, the executable's `translations/`, then the
/// user's data directory, which `data` replaces when set.
pub(crate) fn translation_dirs(env: &Environment<'_>, data: Option<PathBuf>) -> Vec<PathBuf> {
    let translations = |base: PathBuf| base.join(NAME).join("translations");
    let mut system: Vec<PathBuf> = env.variable("XDG_DATA_DIRS").map_or_else(Vec::new, |list| {
        System::Linux
            .split_paths(&list)
            .into_iter()
            .filter(|path| System::Linux.is_absolute(path.as_os_str()))
            .collect()
    });
    if system.is_empty() {
        system = ["/usr/local/share", "/usr/share"].map(PathBuf::from).into();
    }
    // XDG lists the most important directory first.
    let mut directories: Vec<_> = system.into_iter().rev().map(translations).collect();
    directories.extend(env.exe_dir().map(|dir| dir.join("translations")));
    if let Some(data) = data {
        directories.push(data.join("translations"));
        return directories;
    }
    let user = env.absolute(System::Linux, "XDG_DATA_HOME").or_else(|| {
        env.absolute(System::Linux, "HOME")
            .map(|home| home.join(".local").join("share"))
    });
    directories.extend(user.map(translations));
    directories
}

pub(crate) const FONT_FILES: &[(&str, &str, &str)] = &[
    (
        "DejaVu Sans",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    ),
    (
        "DejaVu Serif",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf",
    ),
    (
        "Liberation Sans",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
    ),
    (
        "Ubuntu",
        "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
        "/usr/share/fonts/truetype/ubuntu/Ubuntu-B.ttf",
    ),
];

/// The physical memory in bytes, from the `MemTotal` line of `/proc/meminfo`.
pub fn mem_total(meminfo: &str) -> Option<u64> {
    meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))
        .and_then(|value| value.split_whitespace().next())
        .and_then(|kib| kib.parse::<u64>().ok())
        .map(|kib| kib.saturating_mul(1024))
}
