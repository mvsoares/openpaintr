//! The command line alone, as a console program.
//!
//! On Windows the `openpaintr` program is windowed and writes to no console,
//! so this one, shipped beside it as `openpaintr.com`, runs the commands there.
//! Without a command, or with `gui`, it starts the editor beside it and ends,
//! so that `openpaintr` in the command prompt behaves as elsewhere. Outside
//! Windows `openpaintr` does both and this program is not shipped.

#![forbid(unsafe_code)]

use std::{
    env,
    process::{Command, ExitCode},
};

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.is_empty() || args == ["gui"] {
        let editor = env::current_exe().ok().and_then(|exe| {
            Some(
                exe.parent()?
                    .join(format!("openpaintr{}", env::consts::EXE_SUFFIX)),
            )
        });
        return match editor.map(|editor| Command::new(&editor).args(&args).spawn()) {
            Some(Ok(_)) => ExitCode::SUCCESS,
            Some(Err(error)) => {
                eprintln!("error: cannot start the editor: {error}");
                ExitCode::FAILURE
            }
            None => {
                eprintln!("error: cannot find the editor");
                ExitCode::FAILURE
            }
        };
    }
    openpaintr_cli::run(args)
}
