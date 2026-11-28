#![deny(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]

use std::{env, io};

#[cfg(feature = "gui")]
mod gui;

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    #[cfg(feature = "gui")]
    if args.is_empty() || args == ["gui"] {
        return gui::run();
    }
    openpaintr_cli::run(args)
}
