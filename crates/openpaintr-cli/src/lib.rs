//! The command line of OpenPaintR: it inspects, converts, and edits documents
//! and images without a graphical interface. Every operation is the engine's, as
//! in the interface.

#![forbid(unsafe_code)]

mod args;
mod info;

use std::{
    ffi::OsString,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::{CommandFactory as _, Parser as _};
use openpaintr_core::{Document, LayerProps, Pixel};
use openpaintr_engine::{
    files::{self, SaveFormat},
    geometry,
};

pub use args::*;
pub use info::Info;

/// The name flattening gives the layer, as in the English interface.
const MERGED_LAYER: &str = "Merged image";

/// Runs the command in `args`, the program name excluded, and prints what went
/// wrong. Without arguments it explains the commands. The exit code is 0 for
/// success, 1 for a failed command, and 2 for wrong arguments.
pub fn run(args: impl IntoIterator<Item = OsString>) -> ExitCode {
    let args: Vec<_> = args.into_iter().collect();
    if args.is_empty() {
        return report(
            Cli::command()
                .print_help()
                .map_err(|error| vec![error.to_string()]),
        );
    }
    match Cli::try_parse_from(std::iter::once(OsString::from("openpaintr")).chain(args)) {
        Ok(cli) => report(execute(cli.command)),
        // Help goes to the standard output, and mistakes to the standard error.
        Err(error) => {
            let _ = error.print();
            ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(2))
        }
    }
}

fn report(result: Result<(), Vec<String>>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(errors) => {
            let mut stderr = io::stderr().lock();
            for error in errors {
                let _ = writeln!(stderr, "error: {error}");
            }
            ExitCode::FAILURE
        }
    }
}

/// An error message that says which file it is about.
fn about(path: &Path) -> impl Fn(io::Error) -> String {
    move |error| format!("{}: {error}", path.display())
}

/// Runs one command, returning a message for each file that failed.
pub fn execute(command: Command) -> Result<(), Vec<String>> {
    match command {
        Command::Info(args) => info(&args).map_err(|error| vec![error]),
        Command::Convert(args) => transform(&args.files, None, Ok),
        Command::Flatten(args) => transform(&args.files, None, |document| {
            geometry::flatten(&document, MERGED_LAYER)
        }),
        Command::Resize(args) => transform(&args.files, None, |document| {
            let size = proportional_size(document.dimensions(), args.width, args.height);
            geometry::resize(&document, size, args.method.into())
        }),
        Command::CanvasSize(args) => transform(&args.files, None, |document| {
            let original = document.dimensions();
            let size = (
                args.width.unwrap_or(original.0),
                args.height.unwrap_or(original.1),
            );
            let offset = geometry::anchor_offset(original, size, args.anchor.position());
            geometry::canvas_size(&document, size, offset)
        }),
        Command::Rotate(args) => transform(&args.files, None, |document| {
            geometry::orthogonal(&document, args.degrees.into())
        }),
        Command::Flip(args) => transform(&args.files, None, |document| {
            geometry::orthogonal(&document, args.direction.into())
        }),
        // A single layer is mostly wanted as an image.
        Command::ExportLayer(args) => transform(&args.files, Some(Format::Png), |document| {
            geometry::isolate_layer(&document, args.index)
        }),
        // The aliases name the input format, whatever the extensions say.
        Command::Png(args) => alias(&args, Document::read_png),
        Command::Pdn(args) => alias(&args, Document::read_pdn),
        Command::Demo(args) => demo()
            .and_then(|document| {
                let mut bytes = Vec::new();
                document.write_pam(&mut bytes)?;
                files::create_file(&args.output, &bytes)
            })
            .map_err(|error| vec![about(&args.output)(error)]),
        Command::DemoPng(args) => demo()
            .and_then(|document| save(&document, &args.output, SaveFormat::png()))
            .map_err(|error| vec![about(&args.output)(error)]),
    }
}

fn info(args: &InfoArgs) -> Result<(), String> {
    let (document, _) = files::read_document(&args.input).map_err(about(&args.input))?;
    let info = Info::new(&document);
    let text = if args.json {
        serde_json::to_string_pretty(&info).map_err(|error| error.to_string())?
    } else {
        info.text()
    };
    writeln!(io::stdout().lock(), "{text}").map_err(|error| error.to_string())
}

/// The new size of a resize: a missing side follows the proportions.
fn proportional_size(original: (u32, u32), width: Option<u32>, height: Option<u32>) -> (u32, u32) {
    // Nothing is clamped here: a size over the limits is an error.
    let limit = u32::MAX;
    match (width, height) {
        (Some(width), Some(height)) => (width, height),
        (Some(width), None) => geometry::constrained_size(width, original, limit),
        (None, Some(height)) => {
            let (height, width) =
                geometry::constrained_size(height, (original.1, original.0), limit);
            (width, height)
        }
        (None, None) => original,
    }
}

/// The format that the extension of `path` names.
fn format_of(path: &Path) -> io::Result<Format> {
    if files::has_extension(path, files::PDN_EXT) {
        Ok(Format::Pdn)
    } else if files::has_extension(path, "png") {
        Ok(Format::Png)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the file name must end in .png or .pdn",
        ))
    }
}

/// Each input with its output.
fn pairs(files: &Files, default: Option<Format>) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let Some(directory) = &files.out_dir else {
        return match files.files.as_slice() {
            [input, output] => Ok(vec![(input.clone(), output.clone())]),
            _ => Err("expected <INPUT> <OUTPUT>, or --out-dir <DIR> with the inputs".to_owned()),
        };
    };
    if !directory.is_dir() {
        return Err(format!("{}: not a directory", directory.display()));
    }
    files
        .files
        .iter()
        .map(|input| {
            let format = match files.format.or(default) {
                Some(format) => format,
                None => format_of(input).map_err(about(input))?,
            };
            let mut name = input
                .file_stem()
                .ok_or_else(|| format!("{}: not a file name", input.display()))?
                .to_owned();
            name.push(match format {
                Format::Png => ".png",
                Format::Pdn => ".pdn",
            });
            Ok((input.clone(), directory.join(name)))
        })
        .collect()
}

/// Reads each input, applies `change`, and writes the result. A failed file does
/// not stop the others.
fn transform(
    files: &Files,
    default: Option<Format>,
    change: impl Fn(Document) -> io::Result<Document>,
) -> Result<(), Vec<String>> {
    let errors: Vec<_> = pairs(files, default)
        .map_err(|error| vec![error])?
        .into_iter()
        .filter_map(|(input, output)| {
            let apply = || {
                // The output is checked first, so that nothing is read in vain.
                let format = match format_of(&output).map_err(about(&output))? {
                    Format::Png => SaveFormat::png(),
                    Format::Pdn => SaveFormat::pdn(),
                };
                let (document, _) = files::read_document(&input).map_err(about(&input))?;
                let document = change(document).map_err(about(&input))?;
                save(&document, &output, format).map_err(about(&output))
            };
            let result: Result<(), String> = apply();
            result.err()
        })
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn alias(
    args: &AliasArgs,
    read: impl Fn(io::BufReader<std::fs::File>) -> io::Result<Document>,
) -> Result<(), Vec<String>> {
    std::fs::File::open(&args.input)
        .map(io::BufReader::new)
        .and_then(read)
        .map_err(about(&args.input))
        .and_then(|document| {
            save(&document, &args.output, SaveFormat::png()).map_err(about(&args.output))
        })
        .map_err(|error| vec![error])
}

/// Writes a new file; an existing one is an error.
fn save(document: &Document, path: &Path, format: SaveFormat) -> io::Result<()> {
    files::create_file(path, &format.encode(document)?)
}

fn demo() -> io::Result<Document> {
    let mut document = Document::new(320, 240)?;
    let blue = document.add_layer("Azul")?;
    for y in 30..175 {
        for x in 40..200 {
            document.set_pixel(blue, x, y, Pixel([32, 104, 216, 255]))?;
        }
    }
    let orange = document.add_layer("Laranja")?;
    document.set_layer_properties(
        orange,
        LayerProps {
            visible: true,
            opacity: 165,
        },
    )?;
    for y in 75..210 {
        for x in 120..280 {
            document.set_pixel(orange, x, y, Pixel([240, 124, 48, 255]))?;
        }
    }
    Ok(document)
}
