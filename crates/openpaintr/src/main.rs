//! The `openpaintr` program: the editor, or the command line.
//!
//! On Windows it is a windowed program, so that opening the editor shows no
//! console; `openpaintr-console` is the command line there, shipped as
//! `openpaintr.com`, which the command prompt runs for `openpaintr`.

#![forbid(unsafe_code)]
// The one exception to rule A6, approved by the project owner: only the
// program's root can say this.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::{env, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    #[cfg(feature = "gui")]
    if args.is_empty() || args == ["gui"] {
        return match openpaintr_gui::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::FAILURE
            }
        };
    }
    openpaintr_cli::run(args)
}
