//! Runs commands in process. The binary's output, errors, and exit codes are
//! pinned by the workspace's `golden_cli` test.

use std::{ffi::OsString, fs, io, path::Path};

use openpaintr_cli::{USAGE, run};
use openpaintr_core::Document;

#[test]
fn commands_convert_files_without_overwriting() -> io::Result<()> {
    let directory =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("commands-{}", std::process::id()));
    fs::create_dir_all(&directory)?;
    let arguments = |values: &[&Path]| -> Vec<OsString> {
        values
            .iter()
            .map(|value| value.as_os_str().to_owned())
            .collect()
    };
    let (first, second) = (directory.join("demo.png"), directory.join("again.png"));
    run(arguments(&[Path::new("demo-png"), &first]))?;
    run(arguments(&[Path::new("png"), &first, &second]))?;
    let document = Document::read_png(io::BufReader::new(fs::File::open(&second)?))?;
    assert_eq!(document.dimensions(), (320, 240));
    let error = run(arguments(&[Path::new("png"), &first, &second])).expect_err("existing");
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    let error = run(arguments(&[Path::new("unknown")])).expect_err("unknown command");
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(error.to_string(), USAGE);
    fs::remove_dir_all(directory)
}
