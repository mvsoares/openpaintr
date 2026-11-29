//! A format registered only by this test works in the command line, which knows
//! formats through the registry alone.

use std::{
    ffi::OsString,
    fs,
    io::{self, Write},
    path::Path,
    process::ExitCode,
    sync::Arc,
};

use openpaintr_cli::{formats, run_with};
use openpaintr_codecs::{
    Alpha, Capabilities, Codec, Decoded, Format, Job, MetadataKinds, OptionKind, OptionSpec,
    Options, Probe, Registry, Source, Value,
};
use openpaintr_core::{Document, Pixel};

/// "SIZE", the width, the height, and one gray level for the whole image.
struct Flat;

const FLAT: Format = Format {
    id: "test.flat",
    name_key: "png-image",
    name: "Flat test image",
    extensions: &["flat"],
    media_type: "image/x-test-flat",
    capabilities: Capabilities {
        read: true,
        write: true,
        layers: false,
        blend_modes: false,
        alpha: Alpha::None,
        animation: false,
        lossy: true,
        metadata: MetadataKinds {
            resolution: false,
            color_profile: false,
            exif: false,
            xmp: false,
            iptc: false,
            blocks: openpaintr_codecs::Blocks::None,
        },
        max_side: Some(255),
    },
};

const OPTIONS: &[OptionSpec] = &[OptionSpec {
    key: "level",
    label_key: "compression-level",
    heading_key: None,
    kind: OptionKind::Integer {
        min: 0,
        max: 255,
        default: 7,
    },
}];

impl Codec for Flat {
    fn format(&self) -> &Format {
        &FLAT
    }

    fn probe(&self, head: &[u8]) -> Probe {
        if head.starts_with(b"SIZE") {
            Probe::Certain
        } else {
            Probe::No
        }
    }

    fn decode(&self, input: &mut dyn Source, _job: &Job) -> io::Result<Decoded> {
        let mut bytes = [0; 7];
        io::Read::read_exact(input, &mut bytes)?;
        let mut document = Document::new(u32::from(bytes[4]), u32::from(bytes[5]))?;
        let gray = bytes[6];
        document.fill_layer(0, Pixel([gray, gray, gray, 255]))?;
        Ok(Decoded {
            document,
            losses: Vec::new(),
        })
    }

    fn options(&self) -> &[OptionSpec] {
        OPTIONS
    }

    fn encode(
        &self,
        document: &Document,
        options: &Options,
        output: &mut dyn Write,
        _job: &Job,
    ) -> io::Result<()> {
        let (width, height) = document.dimensions();
        let level = match options.get("level") {
            Some(Value::Integer(level)) => *level as u8,
            _ => 0,
        };
        output.write_all(b"SIZE")?;
        output.write_all(&[width as u8, height as u8, level])
    }
}

#[test]
fn a_registered_format_works_in_every_command() -> io::Result<()> {
    let mut registry = Registry::builtin();
    registry.register(Arc::new(Flat))?;
    let directory =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("extension-{}", std::process::id()));
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(directory.join("out"))?;
    let path = |name: &str| directory.join(name).into_os_string();
    fs::write(directory.join("in.flat"), b"SIZE\x05\x03\x40")?;
    let run = |arguments: &[&OsString]| {
        let code = run_with(&registry, arguments.iter().map(|word| (*word).clone()));
        format!("{code:?}")
    };
    let word = |text: &str| OsString::from(text);
    let success = format!("{:?}", ExitCode::SUCCESS);

    // Read as input, with an operation, into a built-in format and back.
    assert_eq!(
        run(&[
            &word("rotate"),
            &word("--degrees"),
            &word("90"),
            &path("in.flat"),
            &path("turned.png")
        ]),
        success
    );
    let turned = Document::read_png(io::BufReader::new(fs::File::open(path("turned.png"))?))?;
    assert_eq!(turned.dimensions(), (3, 5));
    // Written as output, with its option.
    assert_eq!(
        run(&[
            &word("convert"),
            &path("turned.png"),
            &path("back.flat"),
            &word("--option"),
            &word("level=200")
        ]),
        success
    );
    assert_eq!(fs::read(path("back.flat"))?, b"SIZE\x03\x05\xc8");
    // Chosen for a batch.
    assert_eq!(
        run(&[
            &word("convert"),
            &word("--format"),
            &word("flat"),
            &word("--out-dir"),
            &path("out"),
            &path("turned.png")
        ]),
        success
    );
    assert_eq!(
        fs::read(directory.join("out/turned.flat"))?,
        b"SIZE\x03\x05\x07"
    );
    // Options the format does not take, and formats nobody registered.
    for option in ["level=256", "depth=rgba32", "level"] {
        assert_ne!(
            run(&[
                &word("convert"),
                &path("in.flat"),
                &path("bad.flat"),
                &word("--option"),
                &word(option)
            ]),
            success,
            "{option}"
        );
    }
    assert_eq!(
        run(&[
            &word("convert"),
            &word("--format"),
            &word("xyz"),
            &word("--out-dir"),
            &path("out"),
            &path("in.flat")
        ]),
        format!("{:?}", ExitCode::from(2))
    );
    assert!(!directory.join("bad.flat").exists());
    assert!(
        formats(&registry).ends_with(
            "Flat test image (.flat): read, write\n  --option level=<0 to 255> [default: 7]"
        ),
        "{}",
        formats(&registry)
    );
    fs::remove_dir_all(directory)
}
