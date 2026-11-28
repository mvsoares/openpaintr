//! Pins the command line before architecture plan item 5.6 moves it into its own
//! crate: usage text, output files, errors, and exit codes.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const USAGE: &str = "Usage: openpaintr [gui]\n       openpaintr demo <file.pam>\n       openpaintr demo-png <file.png>\n       openpaintr png <input.png> <output.png>\n       openpaintr pdn <input.pdn> <output.png>\n       openpaintr --help";

/// A directory of its own, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("scratch directory");
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(directory: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_openpaintr"))
        .args(arguments)
        .current_dir(directory)
        .output()
        .expect("run openpaintr")
}

/// 64-bit FNV-1a.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

/// What a run printed and how it ended.
fn describe(output: &Output) -> String {
    format!(
        "{}|{}|{}",
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    )
}

#[test]
fn help_and_wrong_arguments_print_the_usage() {
    let scratch = Scratch::new("usage");
    for help in ["--help", "-h"] {
        assert_eq!(describe(&run(&scratch.0, &[help])), format!("0|{USAGE}\n|"));
    }
    let error = format!("1||Error: Custom {{ kind: InvalidInput, error: {USAGE:?} }}\n");
    for arguments in [
        &["unknown"][..],
        &["demo"],
        &["demo", "a", "b"],
        &["png", "only-input.png"],
        &["pdn", "a", "b", "c"],
        &["--help", "extra"],
        &["gui", "extra"],
    ] {
        assert_eq!(
            describe(&run(&scratch.0, arguments)),
            error,
            "{arguments:?}"
        );
    }
}

/// Without the interface, running without arguments explains the commands.
#[cfg(not(feature = "gui"))]
#[test]
fn no_arguments_print_the_usage_without_the_interface() {
    let scratch = Scratch::new("bare");
    assert_eq!(describe(&run(&scratch.0, &[])), format!("0|{USAGE}\n|"));
    assert_eq!(
        describe(&run(&scratch.0, &["gui"])),
        format!("1||Error: Custom {{ kind: InvalidInput, error: {USAGE:?} }}\n")
    );
}

#[test]
fn commands_write_the_same_files() {
    let scratch = Scratch::new("files");
    let directory = &scratch.0;
    let fixtures =
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures/pdn");
    let mut names: Vec<PathBuf> = fs::read_dir(&fixtures)
        .expect("fixtures")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "pdn"))
        .collect();
    names.sort();
    assert!(!names.is_empty());

    let mut results = String::new();
    let mut record = |name: &str, arguments: &[&str], file: &str| {
        let output = run(directory, arguments);
        assert_eq!(describe(&output), "0||", "{name}");
        let bytes = fs::read(directory.join(file)).expect("output file");
        results.push_str(&format!("{name} {} {:016x}\n", bytes.len(), hash(&bytes)));
    };
    record("demo", &["demo", "demo.pam"], "demo.pam");
    record("demo-png", &["demo-png", "demo.png"], "demo.png");
    record("png", &["png", "demo.png", "again.png"], "again.png");
    for (index, path) in names.iter().enumerate() {
        let output = format!("pdn-{index}.png");
        let name = path.file_name().expect("name").to_string_lossy();
        record(
            &name,
            &["pdn", path.to_str().expect("path"), &output],
            &output,
        );
    }
    assert_eq!(results, FILES, "behavior changed; actual:\n{results}");
}

#[test]
fn failures_report_errors_and_never_overwrite() {
    let scratch = Scratch::new("errors");
    let directory = &scratch.0;
    assert_eq!(describe(&run(directory, &["demo-png", "kept.png"])), "0||");
    let original = fs::read(directory.join("kept.png")).expect("output");
    fs::write(directory.join("broken"), b"not an image").expect("input");
    fs::write(directory.join("taken"), b"keep me").expect("existing");

    let mut results = String::new();
    for arguments in [
        &["demo", "taken"][..],
        &["demo-png", "kept.png"],
        &["png", "kept.png", "taken"],
        &["png", "missing.png", "out.png"],
        &["png", "broken", "out.png"],
        &["pdn", "missing.pdn", "out.png"],
        &["pdn", "broken", "out.png"],
        &["pdn", "kept.png", "out.png"],
        &["demo", "no/such/directory.pam"],
    ] {
        results.push_str(&format!(
            "{}: {}",
            arguments.join(" "),
            describe(&run(directory, arguments))
        ));
    }
    assert_eq!(fs::read(directory.join("taken")).expect("file"), b"keep me");
    assert_eq!(
        fs::read(directory.join("kept.png")).expect("file"),
        original
    );
    assert!(!directory.join("out.png").exists());
    assert_eq!(results, ERRORS, "behavior changed; actual:\n{results}");
}

const FILES: &str = "\
demo 307269 6b117ffb7f99c484\n\
demo-png 946 6ea9f87854083493\n\
png 946 6ea9f87854083493\n\
FlattenBlendTest.pdn 3277 d819a4a127793cc4\n\
Untitled.pdn 12290 44608bc679d2415b\n\
Untitled3.pdn 3179 0f16ca30be1eeace\n\
oldPDN3510.pdn 42482 70ad6b30ac1706ba\n\
pdn52_blend_mosaic.pdn 119894 a2dc9ca77ee3a47e\n\
pdn52_roundtrip_layers.pdn 454 36de40174e605464\n\
pdn52_roundtrip_resaved.pdn 454 36de40174e605464\n\
";

const ERRORS: &str = "\
demo taken: 1||Error: Os { code: 17, kind: AlreadyExists, message: \"File exists\" }\n\
demo-png kept.png: 1||Error: Os { code: 17, kind: AlreadyExists, message: \"File exists\" }\n\
png kept.png taken: 1||Error: Os { code: 17, kind: AlreadyExists, message: \"File exists\" }\n\
png missing.png out.png: 1||Error: Os { code: 2, kind: NotFound, message: \"No such file or directory\" }\n\
png broken out.png: 1||Error: Custom { kind: Other, error: \"Invalid PNG signature.\" }\n\
pdn missing.pdn out.png: 1||Error: Os { code: 2, kind: NotFound, message: \"No such file or directory\" }\n\
pdn broken out.png: 1||Error: Custom { kind: InvalidData, error: \"The PDN file is invalid, incomplete, or incompatible.\" }\n\
pdn kept.png out.png: 1||Error: Custom { kind: InvalidData, error: \"The PDN file is invalid, incomplete, or incompatible.\" }\n\
demo no/such/directory.pam: 1||Error: Os { code: 2, kind: NotFound, message: \"No such file or directory\" }\n\
";
