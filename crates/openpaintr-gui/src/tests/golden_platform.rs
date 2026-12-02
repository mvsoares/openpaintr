//! What the program answers today about where user files and translations
//! live and how much history memory to use, on Linux, for a matrix of
//! environments. The platform layer must give the same answers.

use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

use openpaintr_platform::{self as platform, Environment, System, UserDirectory};

use crate::history_budget;

const FIXTURE: &str = "tests/fixtures/platform/linux-answers.txt";
const UPDATE: &str = "OPENPAINTR_UPDATE_PLATFORM";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Shows `path` with the temporary executable directory replaced by `<exe>`.
fn show(path: &Path, exe: &Path) -> String {
    match path.strip_prefix(exe) {
        Ok(rest) => format!("<exe>/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// A case's name, its environment variables, and whether it is portable.
type Case<'a> = (&'a str, Vec<(&'a str, &'a str)>, bool);

fn answers() -> std::io::Result<String> {
    let temp = tempfile::tempdir()?;
    let exe = temp.path().join("bin");
    fs::create_dir(&exe)?;
    let full = [
        ("HOME", "/home/u"),
        ("XDG_CONFIG_HOME", "/xdg/config"),
        ("XDG_STATE_HOME", "/xdg/state"),
        ("XDG_DATA_HOME", "/xdg/data"),
        ("XDG_DATA_DIRS", "/opt/share:/usr/share"),
    ];
    let cases: Vec<Case> = vec![
        ("home only", vec![("HOME", "/home/u")], false),
        ("every XDG variable", full.to_vec(), false),
        (
            "relative XDG variables",
            vec![
                ("HOME", "/home/u"),
                ("XDG_CONFIG_HOME", "config"),
                ("XDG_STATE_HOME", "state"),
                ("XDG_DATA_HOME", "data"),
                ("XDG_DATA_DIRS", "share"),
            ],
            false,
        ),
        (
            "mixed data directories",
            vec![
                ("HOME", "/home/u"),
                ("XDG_DATA_DIRS", "rel::/a/share:/b/share:"),
            ],
            false,
        ),
        ("nothing set", vec![], false),
        ("relative home", vec![("HOME", "home")], false),
        (
            "Windows variables",
            vec![
                ("HOME", "/home/u"),
                ("APPDATA", "/appdata"),
                ("LOCALAPPDATA", "/localappdata"),
                ("USERPROFILE", "/profile"),
            ],
            false,
        ),
        (
            "data directory variable",
            vec![("HOME", "/home/u"), ("OPENPAINTR_DATA_DIR", "/custom")],
            false,
        ),
        (
            "relative data directory variable",
            vec![("HOME", "/home/u"), ("OPENPAINTR_DATA_DIR", "custom")],
            false,
        ),
        ("portable", full.to_vec(), true),
        (
            "portable with the data directory variable",
            vec![("HOME", "/home/u"), ("OPENPAINTR_DATA_DIR", "/custom")],
            true,
        ),
    ];
    let mut text = String::new();
    for (name, variables, portable) in cases {
        let marker = exe.join("portable");
        if portable {
            fs::write(&marker, "")?;
        } else if marker.exists() {
            fs::remove_file(&marker)?;
        }
        let env = |key: &str| {
            variables
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| OsString::from(value))
        };
        text.push_str(&format!("## {name}\n"));
        let data = platform::data_dir(&Environment::new(&env, Some(&exe)));
        text.push_str(&format!(
            "data: {}\n",
            data.as_deref()
                .map_or("none".into(), |path| show(path, &exe))
        ));
        for (label, directory) in [
            ("config", UserDirectory::Config),
            ("state", UserDirectory::State),
        ] {
            for exe_dir in [Some(exe.as_path()), None] {
                let answer =
                    platform::user_dir(System::Linux, &Environment::new(&env, exe_dir), directory)
                        .map_or_else(
                            |error| format!("error {:?}", error.kind()),
                            |path| show(&path.join("file"), &exe),
                        );
                let with = if exe_dir.is_some() {
                    ""
                } else {
                    " (no executable)"
                };
                text.push_str(&format!("{label}{with}: {answer}\n"));
            }
        }
        text.push_str("translations:\n");
        for directory in
            platform::translation_dirs(System::Linux, &Environment::new(&env, Some(&exe)))
        {
            text.push_str(&format!("  {}\n", show(&directory, &exe)));
        }
    }
    text.push_str("## history memory\n");
    for meminfo in [
        "MemTotal:       16303428 kB\nMemFree:         1000000 kB\n",
        "MemFree: 1 kB\nMemTotal:  8388608 kB\n",
        "MemTotal: 1048576 kB\n",
        "MemTotal: 67108864 kB\n",
        "MemTotal: 2097151 kB\n",
        "MemTotal:\t3000000 kB\n",
        "",
        "MemTotal: many kB\n",
        "SwapTotal: 4 kB\n",
    ] {
        text.push_str(&format!(
            "{:?} -> {}\n",
            meminfo,
            history_budget::automatic(platform::linux::mem_total(meminfo))
        ));
    }
    Ok(text)
}

#[test]
fn linux_answers_stay_the_same() -> std::io::Result<()> {
    let text = answers()?;
    let path = root().join(FIXTURE);
    if std::env::var_os(UPDATE).is_some() {
        fs::create_dir_all(path.parent().expect("a directory"))?;
        fs::write(&path, &text)?;
    }
    let expected = fs::read_to_string(&path)?;
    assert_eq!(
        text, expected,
        "answers changed; run with {UPDATE}=1 to record them"
    );
    Ok(())
}
