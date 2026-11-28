//! The `openpaintr` program: the editor, or the command line.

#![forbid(unsafe_code)]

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
