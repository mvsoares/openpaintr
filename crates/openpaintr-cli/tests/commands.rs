//! Each command writes, byte for byte, what the same engine operation of the
//! interface produces: the interface applies the operation, installs the result
//! in the editor, and saves it with a `SaveFormat`.

use std::{
    ffi::OsString,
    fs,
    io::{self, Cursor},
    path::{Path, PathBuf},
    process::ExitCode,
};

use openpaintr_cli::{Cli, execute, run};
use openpaintr_codecs::Registry;
use openpaintr_core::{BlendMode, Document, LayerProps, Pixel};
use openpaintr_engine::{
    editor::Editor,
    files::SaveFormat,
    geometry::{self, Orthogonal, Resampling},
};

/// A directory of its own, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> io::Result<Self> {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("commands-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path)?;
        Ok(Self(path))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Three layers that differ in pixels, visibility, opacity, and blend mode, on a
/// canvas that is not square.
fn sample() -> io::Result<Document> {
    let mut document = Document::new(23, 14)?;
    let top = document.add_layer("Shade")?;
    let hidden = document.add_layer("Hidden")?;
    for y in 0..14 {
        for x in 0..23 {
            let (x8, y8) = ((x * 11) as u8, (y * 17) as u8);
            document.set_pixel(0, x, y, Pixel([x8, y8, 90, 255]))?;
            if x > 4 && y > 2 {
                document.set_pixel(top, x, y, Pixel([y8, 200, x8, (x * 9 + y) as u8]))?;
            }
            document.set_pixel(hidden, x, y, Pixel([9, 8, 7, 100]))?;
        }
    }
    document.set_layer_blend_mode(top, BlendMode::Multiply)?;
    document.set_layer_properties(
        top,
        LayerProps {
            visible: true,
            opacity: 180,
        },
    )?;
    document.set_layer_properties(
        hidden,
        LayerProps {
            visible: false,
            opacity: 60,
        },
    )?;
    Ok(document)
}

fn pdn(document: &Document) -> io::Result<Vec<u8>> {
    SaveFormat::new(&Registry::builtin(), "openpaintr.pdn")?.encode(document)
}

fn png(document: &Document) -> io::Result<Vec<u8>> {
    SaveFormat::new(&Registry::builtin(), "openpaintr.png")?.encode(document)
}

/// The document as the commands read it back from the sample file.
fn opened(bytes: &[u8]) -> io::Result<Document> {
    Document::read_pdn(Cursor::new(bytes))
}

fn invoke(arguments: &[&dyn AsRef<std::ffi::OsStr>]) -> Result<(), Vec<String>> {
    let arguments = std::iter::once(OsString::from("openpaintr"))
        .chain(arguments.iter().map(|value| value.as_ref().to_owned()));
    let cli = <Cli as clap::Parser>::try_parse_from(arguments)
        .map_err(|error| vec![error.to_string()])?;
    execute(cli.command)
}

/// What the interface saves after a command of its Image menu.
fn installed(
    document: Document,
    operation: impl Fn(&Document) -> io::Result<Document>,
) -> io::Result<Document> {
    let mut editor = Editor::new(document);
    let result = operation(&editor.document)?;
    editor.replace_geometry(result, 0, "operation")?;
    Ok(editor.document)
}

#[test]
fn image_commands_match_the_interface_operations() -> io::Result<()> {
    type Operation = Box<dyn Fn(&Document) -> io::Result<Document>>;
    let resize = |size, method| -> Operation {
        Box::new(move |document| geometry::resize(document, size, method))
    };
    let canvas = |size, anchor| -> Operation {
        Box::new(move |document: &Document| {
            let offset = geometry::anchor_offset(document.dimensions(), size, anchor);
            geometry::canvas_size(document, size, offset)
        })
    };
    let orthogonal = |operation| -> Operation {
        Box::new(move |document| geometry::orthogonal(document, operation))
    };
    let cases: Vec<(&[&str], Operation)> = vec![
        (
            &["flatten"],
            Box::new(|document| geometry::flatten(document, "Merged image")),
        ),
        (
            &["resize", "--width", "40", "--height", "9"],
            resize((40, 9), Resampling::Antialiased),
        ),
        // One side keeps the proportions of 23 x 14.
        (
            &["resize", "--width", "46", "--method", "nearest"],
            resize((46, 28), Resampling::Nearest),
        ),
        (
            &["resize", "--height", "7", "--method", "bilinear"],
            resize((12, 7), Resampling::Bilinear),
        ),
        (
            &["canvas-size", "--width", "30", "--height", "9"],
            canvas((30, 9), (1, 1)),
        ),
        (
            &["canvas-size", "--width", "30", "--anchor", "top-left"],
            canvas((30, 14), (0, 0)),
        ),
        (
            &["canvas-size", "--height", "20", "--anchor", "bottom-right"],
            canvas((23, 20), (2, 2)),
        ),
        (
            &["canvas-size", "--width", "11", "--anchor", "right"],
            canvas((11, 14), (2, 1)),
        ),
        (
            &["rotate", "--degrees", "90"],
            orthogonal(Orthogonal::Clockwise),
        ),
        (
            &["rotate", "--degrees", "180"],
            orthogonal(Orthogonal::HalfTurn),
        ),
        (
            &["rotate", "--degrees", "270"],
            orthogonal(Orthogonal::Counterclockwise),
        ),
        (
            &["flip", "--direction", "horizontal"],
            orthogonal(Orthogonal::FlipX),
        ),
        (
            &["flip", "--direction", "vertical"],
            orthogonal(Orthogonal::FlipY),
        ),
        (&["convert"], Box::new(|document| opened(&pdn(document)?))),
    ];
    let scratch = Scratch::new("image")?;
    let input = scratch.path("sample.pdn");
    let bytes = pdn(&sample()?)?;
    fs::write(&input, &bytes)?;
    for (index, (command, operation)) in cases.iter().enumerate() {
        let expected = installed(opened(&bytes)?, operation)?;
        for (extension, encode) in [
            ("pdn", pdn as fn(&Document) -> io::Result<Vec<u8>>),
            ("png", png),
        ] {
            let output = scratch.path(&format!("{index}.{extension}"));
            let mut arguments: Vec<&dyn AsRef<std::ffi::OsStr>> =
                command.iter().map(|word| word as _).collect();
            arguments.push(&input);
            arguments.push(&output);
            invoke(&arguments).map_err(|errors| io::Error::other(errors.join("\n")))?;
            let mut expected = encode(&expected)?;
            // The "convert" case builds its expectation by saving and reading.
            if command == &["convert"] {
                expected = encode(&opened(&bytes)?)?;
            }
            assert_eq!(fs::read(&output)?, expected, "{command:?} {extension}");
        }
    }
    Ok(())
}

#[test]
fn png_input_is_opened_as_in_the_interface() -> io::Result<()> {
    let scratch = Scratch::new("png")?;
    let (input, output) = (scratch.path("image.png"), scratch.path("image.pdn"));
    fs::write(&input, png(&sample()?)?)?;
    invoke(&[&"convert", &input, &output]).expect("convert");
    // The interface names the layer of an image with its "background" text.
    let mut expected = Document::read_png(Cursor::new(fs::read(&input)?))?;
    expected.set_layer_name(0, english("background"))?;
    assert_eq!(fs::read(&output)?, pdn(&expected)?);
    assert_eq!(english("merged-image"), "Merged image");
    Ok(())
}

fn english(key: &str) -> String {
    let catalog: std::collections::BTreeMap<String, String> =
        serde_json::from_str(include_str!("../../../translations/en-us.json"))
            .expect("valid catalog");
    catalog[key].clone()
}

#[test]
fn export_layer_writes_the_pixels_of_one_layer() -> io::Result<()> {
    let scratch = Scratch::new("layer")?;
    let input = scratch.path("sample.pdn");
    fs::write(&input, pdn(&sample()?)?)?;
    let source = opened(&fs::read(&input)?)?;
    for layer in 0..3 {
        for (extension, encode) in [
            ("pdn", pdn as fn(&Document) -> io::Result<Vec<u8>>),
            ("png", png),
        ] {
            let output = scratch.path(&format!("{layer}.{extension}"));
            invoke(&[&"export-layer", &layer.to_string(), &input, &output]).expect("export");
            let isolated = geometry::isolate_layer(&source, layer)?;
            assert_eq!(fs::read(&output)?, encode(&isolated)?);
        }
        // Opacity, visibility, and blend mode leave the pixels as they are.
        let image = Document::read_png(Cursor::new(fs::read(
            scratch.path(&format!("{layer}.png")),
        )?))?;
        assert_eq!(image.layer_pixels(0), source.layer_pixels(layer));
    }
    let errors = invoke(&[&"export-layer", &"3", &input, &scratch.path("none.png")])
        .expect_err("no such layer");
    assert!(errors[0].ends_with("Invalid layer index.") || errors[0].ends_with("Layer not found."));
    assert!(!scratch.path("none.png").exists());
    Ok(())
}

#[test]
fn a_batch_writes_each_input_and_continues_after_a_failure() -> io::Result<()> {
    let scratch = Scratch::new("batch")?;
    let (first, second) = (scratch.path("first.pdn"), scratch.path("second.png"));
    let (broken, output) = (scratch.path("broken.pdn"), scratch.path("out"));
    fs::write(&first, pdn(&sample()?)?)?;
    fs::write(&second, png(&sample()?)?)?;
    fs::write(&broken, b"not a document")?;
    fs::create_dir(&output)?;
    let errors = invoke(&[
        &"flip",
        &"--direction",
        &"vertical",
        &"--out-dir",
        &output,
        &first,
        &broken,
        &second,
    ])
    .expect_err("one input is broken");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("broken.pdn"), "{errors:?}");
    // Each output keeps the format of its input.
    let source = opened(&fs::read(&first)?)?;
    let flipped = geometry::orthogonal(&source, Orthogonal::FlipY)?;
    assert_eq!(fs::read(output.join("first.pdn"))?, pdn(&flipped)?);
    assert!(output.join("second.png").exists());
    assert!(!output.join("broken.pdn").exists());

    // Existing files stay as they are.
    let before = fs::read(output.join("first.pdn"))?;
    let errors = invoke(&[&"convert", &"--out-dir", &output, &first]).expect_err("existing");
    assert!(errors[0].contains("first.pdn"), "{errors:?}");
    assert_eq!(fs::read(output.join("first.pdn"))?, before);

    invoke(&[
        &"convert",
        &"--format",
        &"png",
        &"--out-dir",
        &output,
        &first,
    ])
    .expect("format");
    assert_eq!(fs::read(output.join("first.png"))?, png(&source)?);
    invoke(&[&"export-layer", &"1", &"--out-dir", &output, &second]).expect_err("one layer");
    invoke(&[
        &"export-layer",
        &"2",
        &"--out-dir",
        &scratch.0.join("missing"),
        &first,
    ])
    .expect_err("no directory");
    Ok(())
}

#[test]
fn wrong_arguments_fail_before_writing() -> io::Result<()> {
    let scratch = Scratch::new("arguments")?;
    let input = scratch.path("sample.pdn");
    fs::write(&input, pdn(&sample()?)?)?;
    let output = scratch.path("out.png");
    let parses = |arguments: &[&str]| {
        <Cli as clap::Parser>::try_parse_from(["openpaintr"].iter().chain(arguments)).is_ok()
    };
    for arguments in [
        &["resize", "a.png", "b.png"][..],
        &["resize", "--width", "0", "a.png", "b.png"],
        &["canvas-size", "a.png", "b.png"],
        &["rotate", "--degrees", "45", "a.png", "b.png"],
        &["flip", "a.png", "b.png"],
        &["convert", "--format", "png", "a.png", "b.png"],
        &["info"],
    ] {
        assert!(!parses(arguments), "{arguments:?}");
    }
    for arguments in [
        &[&"convert" as &dyn AsRef<std::ffi::OsStr>, &input][..],
        &[&"convert", &input, &scratch.path("out.xyz")],
        &[&"resize", &"--width", &"100000", &input, &output],
    ] {
        invoke(arguments).expect_err("rejected");
    }
    assert_eq!(fs::read_dir(&scratch.0)?.count(), 1);
    // `run` reports the same through its exit code.
    let code = |arguments: &[&str]| format!("{:?}", run(arguments.iter().map(OsString::from)));
    assert_eq!(code(&["--help"]), format!("{:?}", ExitCode::SUCCESS));
    assert_eq!(code(&["unknown"]), format!("{:?}", ExitCode::from(2)));
    assert_eq!(
        code(&["info", "missing.png"]),
        format!("{:?}", ExitCode::FAILURE)
    );
    Ok(())
}

#[test]
fn every_command_is_covered() {
    // A new command needs a comparison with the engine here or in `golden_cli`.
    let names: Vec<_> = <Cli as clap::CommandFactory>::command()
        .get_subcommands()
        .map(|command| command.get_name().to_owned())
        .collect();
    assert_eq!(
        names,
        [
            "info",
            "convert",
            "flatten",
            "resize",
            "canvas-size",
            "rotate",
            "flip",
            "export-layer",
            "png",
            "pdn",
            "demo",
            "demo-png",
            "formats"
        ]
    );
}
