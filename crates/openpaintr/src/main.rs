//! The `openpaintr` program: the editor, or the command line.

#![forbid(unsafe_code)]

use std::{env, io};

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    #[cfg(feature = "gui")]
    if args.is_empty() || args == ["gui"] {
        return openpaintr_gui::run();
    }
    openpaintr_cli::run(args)
}
