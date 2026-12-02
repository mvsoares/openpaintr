//! Enforces the boundaries described in `docs/architecture.md`.
//!
//! A failure here means a change crossed one of them. Move the code to where it
//! belongs. If the architecture itself must change, the project owner approves
//! it, and the document and this test change together.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::Value;

/// What each crate may depend on outside its tests: crates of this workspace,
/// and, where the list is closed, external crates.
struct Rule {
    name: &'static str,
    internal: &'static [&'static str],
    /// `None` leaves the external dependencies open.
    external: Option<&'static [&'static str]>,
    /// Whether the crate must build without windows or widgets.
    headless: bool,
}

const RULES: &[Rule] = &[
    Rule {
        name: "openpaintr-platform",
        internal: &[],
        external: Some(&[]),
        headless: true,
    },
    Rule {
        name: "openpaintr-core",
        internal: &[],
        external: Some(&[
            "bytemuck",
            "jflib-gfx",
            "jflib-img-core",
            "jflib-img-pdn",
            "jflib-plat",
            "jflib-rt",
            "png",
            "rayon",
        ]),
        headless: true,
    },
    Rule {
        name: "openpaintr-codecs",
        internal: &["openpaintr-core"],
        external: Some(&[
            "jflib-gfx",
            "jflib-img-bmp",
            "jflib-img-core",
            "jflib-img-gif",
            "jflib-img-jpeg",
            "jflib-img-tga",
            "jflib-img-tiff",
        ]),
        headless: true,
    },
    Rule {
        name: "openpaintr-engine",
        internal: &[
            "openpaintr-codecs",
            "openpaintr-core",
            "openpaintr-platform",
        ],
        external: Some(&[
            "ab_glyph",
            "arabic_reshaper",
            "emath",
            "epaint",
            "jflib-gfx",
            "serde",
            "tempfile",
            "unicode-bidi",
        ]),
        headless: true,
    },
    Rule {
        name: "openpaintr-cli",
        internal: &["openpaintr-codecs", "openpaintr-core", "openpaintr-engine"],
        external: Some(&["clap", "serde", "serde_json"]),
        headless: true,
    },
    Rule {
        name: "openpaintr-gui",
        internal: &[
            "openpaintr-codecs",
            "openpaintr-core",
            "openpaintr-engine",
            "openpaintr-platform",
        ],
        external: None,
        headless: false,
    },
    Rule {
        name: "openpaintr",
        internal: &["openpaintr-cli", "openpaintr-core", "openpaintr-gui"],
        external: Some(&[]),
        headless: false,
    },
];

/// Windowing, widget, rendering, and desktop crates, which headless crates must
/// not reach even through another dependency.
const INTERFACE_CRATES: &[&str] = &[
    "arboard",
    "eframe",
    "egui",
    "egui-wgpu",
    "egui-winit",
    "egui_glow",
    "glow",
    "rfd",
    "wayland-client",
    "wgpu",
    "winit",
];

/// The only source files that may create or write files, so that every write is
/// atomic or guarded.
const WRITERS: &[&str] = &[
    "openpaintr-engine/src/files.rs",
    "openpaintr-gui/src/storage.rs",
    // They set how files are opened and created on each system, and write
    // nothing themselves.
    "openpaintr-platform/src/lib.rs",
    "openpaintr-platform/src/sys/linux.rs",
    "openpaintr-platform/src/sys/macos.rs",
    "openpaintr-platform/src/sys/other.rs",
    "openpaintr-platform/src/sys/windows.rs",
];

/// Source files that may read a whole file without a size limit, each for a file
/// of the system rather than of a user's document.
const UNBOUNDED_READERS: &[&str] = &[
    // Installed fonts.
    "openpaintr-engine/src/text_tool.rs",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The packages and resolved dependencies, as Cargo reports them.
fn metadata() -> Value {
    let mut command = Command::new(env!("CARGO"));
    command
        .args(["metadata", "--format-version", "1", "--locked", "--offline"])
        .current_dir(root());
    if cfg!(target_os = "linux") {
        // Only what this build downloaded is needed.
        let platform = format!("{}-unknown-linux-gnu", std::env::consts::ARCH);
        command.args(["--filter-platform", &platform]);
    }
    let output = command.output().expect("run cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("valid metadata")
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

fn members(metadata: &Value) -> Vec<&Value> {
    let ids: BTreeSet<_> = list(metadata, "workspace_members")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    list(metadata, "packages")
        .iter()
        .filter(|package| ids.contains(text(package, "id")))
        .collect()
}

#[test]
fn every_crate_has_a_rule() {
    let metadata = metadata();
    let found: BTreeSet<_> = members(&metadata)
        .iter()
        .map(|package| text(package, "name"))
        .collect();
    let ruled: BTreeSet<_> = RULES.iter().map(|rule| rule.name).collect();
    assert_eq!(found, ruled, "a crate was added or removed");
}

#[test]
fn crates_declare_only_the_allowed_dependencies() {
    let metadata = metadata();
    let mut problems = Vec::new();
    for package in members(&metadata) {
        let name = text(package, "name");
        let Some(rule) = RULES.iter().find(|rule| rule.name == name) else {
            continue;
        };
        // Declared dependencies cover every platform and optional feature.
        for dependency in list(package, "dependencies") {
            if text(dependency, "kind") == "dev" {
                continue;
            }
            let wanted = text(dependency, "name");
            let internal = wanted.starts_with("openpaintr");
            let allowed = if internal {
                rule.internal.contains(&wanted)
            } else {
                rule.external.is_none_or(|names| names.contains(&wanted))
            };
            if !allowed {
                problems.push(format!("{name} must not depend on {wanted}"));
            }
            if list(dependency, "features")
                .iter()
                .any(|feature| feature == "test-support")
            {
                problems.push(format!("{name} enables test helpers of {wanted}"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn headless_crates_reach_no_interface_crate() {
    let metadata = metadata();
    let names: BTreeMap<_, _> = list(&metadata, "packages")
        .iter()
        .map(|package| (text(package, "id"), text(package, "name")))
        .collect();
    let nodes: BTreeMap<_, _> = list(&metadata["resolve"], "nodes")
        .iter()
        .map(|node| (text(node, "id"), node))
        .collect();
    let mut problems = Vec::new();
    for package in members(&metadata) {
        let name = text(package, "name");
        if !RULES.iter().any(|rule| rule.name == name && rule.headless) {
            continue;
        }
        let start = text(package, "id");
        let mut seen = BTreeSet::from([start]);
        let mut pending = vec![start];
        while let Some(id) = pending.pop() {
            for dependency in list(nodes[id], "deps") {
                // A kind of `null` is an ordinary dependency.
                let used = list(dependency, "dep_kinds")
                    .iter()
                    .any(|kind| text(kind, "kind") != "dev");
                let next = text(dependency, "pkg");
                if used && seen.insert(next) {
                    pending.push(next);
                }
            }
        }
        problems.extend(
            seen.iter()
                .filter(|id| INTERFACE_CRATES.contains(&names[*id]))
                .map(|id| format!("{name} reaches {}", names[id])),
        );
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn rust_files(directory: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            // Tests may write and read as they like.
            if path.file_name().is_none_or(|name| name != "tests") {
                rust_files(&path, files)?;
            }
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

/// The shipped code of every crate: each source file, named from `crates/`,
/// without its test module.
fn sources() -> io::Result<Vec<(String, String)>> {
    let crates = root().join("crates");
    let mut files = Vec::new();
    for rule in RULES {
        rust_files(&crates.join(rule.name).join("src"), &mut files)?;
    }
    files
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path)?;
            let shipped = text
                .split("#[cfg(test)]\nmod ")
                .next()
                .unwrap_or_default()
                .to_owned();
            let name = path.strip_prefix(&crates).unwrap_or(&path);
            Ok((name.to_string_lossy().into_owned(), shipped))
        })
        .collect()
}

/// The files outside `allowed` that use any of `calls`.
fn offenders(calls: &[&str], allowed: &[&str]) -> io::Result<Vec<String>> {
    Ok(sources()?
        .into_iter()
        .filter(|(name, text)| {
            !allowed.contains(&name.as_str()) && calls.iter().any(|call| text.contains(call))
        })
        .map(|(name, _)| name)
        .collect())
}

#[test]
fn files_are_written_in_one_place_per_crate() -> io::Result<()> {
    let found = offenders(
        &[
            "File::create",
            "fs::write(",
            "OpenOptions",
            "NamedTempFile",
            "tempfile::",
            "fs::rename(",
        ],
        WRITERS,
    )?;
    assert!(
        found.is_empty(),
        "write through openpaintr_engine::files or the interface's storage: {found:?}"
    );
    Ok(())
}

#[test]
fn files_are_read_with_a_limit() -> io::Result<()> {
    let found = offenders(&["fs::read(", "fs::read_to_string("], UNBOUNDED_READERS)?;
    assert!(
        found.is_empty(),
        "limit the size of what is read, as `storage::read_capped` does: {found:?}"
    );
    Ok(())
}

#[test]
fn unsafe_code_stays_out() -> io::Result<()> {
    let crates = root().join("crates");
    for rule in RULES {
        let directory = crates.join(rule.name);
        let manifest = fs::read_to_string(directory.join("Cargo.toml"))?;
        assert!(
            manifest.contains("[lints]\nworkspace = true"),
            "{} must use the workspace lints",
            rule.name
        );
        let library = directory.join("src/lib.rs");
        let main = directory.join("src/main.rs");
        let crate_root = fs::read_to_string(if library.exists() { library } else { main })?;
        // Only the interface needs an exception, for the Wayland clipboard.
        let level = if rule.name == "openpaintr-gui" {
            "#![deny(unsafe_code)]"
        } else {
            "#![forbid(unsafe_code)]"
        };
        assert!(crate_root.contains(level), "{} needs {level}", rule.name);
    }
    // The attribute that permits a block of unsafe code.
    let found = offenders(
        &["allow(unsafe_code", "expect(unsafe_code", "unsafe_code,"],
        &["openpaintr-gui/src/platform/linux/clipboard.rs"],
    )?;
    assert!(found.is_empty(), "unsafe code is not allowed: {found:?}");
    Ok(())
}
