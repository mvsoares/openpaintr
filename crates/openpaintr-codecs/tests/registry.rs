//! The built-in formats through the codec interface, and a format of the test's
//! own beside them.

use std::{
    cell::Cell,
    io::{self, Cursor},
    sync::Arc,
};

use openpaintr_codecs::{
    Alpha, CancelToken, Capabilities, Codec, Decoded, Format, Job, Loss, MetadataKinds, OptionKind,
    OptionSpec, Options, PdnCodec, Probe, ReadLimits, Registry, Source, Value,
};
use openpaintr_core::{Diagnostic, Document, Pixel, PngCompression, PngDepth};

fn sample() -> io::Result<Document> {
    let mut document = Document::new(31, 19)?;
    let top = document.add_layer("Top")?;
    for y in 0..19 {
        for x in 0..31 {
            document.set_pixel(0, x, y, Pixel([(x * 8) as u8, (y * 13) as u8, 5, 255]))?;
            document.set_pixel(top, x, y, Pixel([9, 200, (x + y) as u8, (x * 7) as u8]))?;
        }
    }
    Ok(document)
}

fn key(error: &io::Error) -> &'static str {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<Diagnostic>())
        .map_or("", Diagnostic::key)
}

fn encode(codec: &dyn Codec, document: &Document, options: &Options) -> io::Result<Vec<u8>> {
    let cancel = CancelToken::new();
    let mut bytes = Vec::new();
    codec.encode(document, options, &mut bytes, &Job::new(&cancel))?;
    Ok(bytes)
}

fn read(
    registry: &Registry,
    bytes: &[u8],
    extension: Option<&str>,
) -> io::Result<(String, Document)> {
    let cancel = CancelToken::new();
    registry
        .decode(&mut Cursor::new(bytes), extension, &Job::new(&cancel))
        .map(|(codec, decoded)| (codec.format().id.to_owned(), decoded.document))
}

#[test]
fn the_built_in_codecs_write_what_the_core_writes() -> io::Result<()> {
    let registry = Registry::builtin();
    let document = sample()?;
    let pdn = registry.by_id("openpaintr.pdn").expect("pdn");
    let mut options = Options::defaults(pdn.options());
    for effort in 1..=9 {
        options.set(pdn.options(), "compression", Value::Integer(effort))?;
        let mut expected = Vec::new();
        document.write_pdn_with_effort(&mut expected, effort as u32)?;
        assert_eq!(encode(pdn, &document, &options)?, expected, "{effort}");
    }
    let png = registry.by_id("openpaintr.png").expect("png");
    let specs = png.options();
    let mut options = Options::defaults(specs);
    let mut expected = Vec::new();
    document.write_png(&mut expected)?;
    assert_eq!(encode(png, &document, &options)?, expected);
    for (depth, value) in PngDepth::ALL
        .into_iter()
        .zip(["rgba32", "rgb24-white", "rgb24-black"])
    {
        for (compression, name) in PngCompression::ALL
            .into_iter()
            .zip(["none", "fast", "balanced", "high"])
        {
            options.set(specs, "depth", specs[0].parse(value)?)?;
            options.set(specs, "compression", specs[1].parse(name)?)?;
            let mut expected = Vec::new();
            document.write_png_with_options(&mut expected, depth, compression)?;
            assert_eq!(
                encode(png, &document, &options)?,
                expected,
                "{value} {name}"
            );
        }
    }
    Ok(())
}

#[test]
fn files_are_recognized_by_their_contents() -> io::Result<()> {
    let registry = Registry::builtin();
    let document = sample()?;
    for id in ["openpaintr.pdn", "openpaintr.png"] {
        let codec = registry.by_id(id).expect("built in");
        let bytes = encode(codec, &document, &Options::defaults(codec.options()))?;
        for extension in [None, Some("pdn"), Some("PNG"), Some("jpg")] {
            let (found, read) = read(&registry, &bytes, extension)?;
            assert_eq!(found, id, "{extension:?}");
            assert_eq!(read.composite()?, document.composite()?);
        }
    }
    for bytes in [&b""[..], b"not an image", b"PDN", b"\x89PNG"] {
        for extension in [None, Some("pdn"), Some("png")] {
            let error = read(&registry, bytes, extension)
                .map(|_| ())
                .expect_err("unknown");
            assert_eq!(key(&error), "error.unsupported-format");
            assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        }
    }
    Ok(())
}

#[test]
fn limits_and_cancellation_hold_for_both_formats() -> io::Result<()> {
    let registry = Registry::builtin();
    let document = sample()?;
    for codec in registry.codecs() {
        let id = codec.format().id;
        let options = Options::defaults(codec.options());
        let bytes = encode(codec, &document, &options)?;
        let open = |limits: ReadLimits| {
            let cancel = CancelToken::new();
            let job = Job {
                limits,
                ..Job::new(&cancel)
            };
            codec.decode(&mut Cursor::new(&bytes), &job).map(|_| ())
        };
        let layers = u64::from(codec.format().capabilities.layers) + 1;
        let pixels = 31 * 19 * layers;
        let exact = ReadLimits {
            max_pixels: pixels,
            max_side: 31,
            max_bytes: bytes.len() as u64,
        };
        open(exact)?;
        for tighter in [
            ReadLimits {
                max_pixels: pixels - 1,
                ..exact
            },
            ReadLimits {
                max_side: 30,
                ..exact
            },
            ReadLimits {
                max_bytes: exact.max_bytes - 1,
                ..exact
            },
        ] {
            let error = open(tighter).expect_err("over the limit");
            assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{id} {tighter:?}");
        }

        let cancel = CancelToken::new();
        cancel.cancel();
        let job = Job::new(&cancel);
        let mut output = Vec::new();
        let error = codec
            .encode(&document, &options, &mut output, &job)
            .expect_err("cancelled");
        assert_eq!(key(&error), "error.cancelled", "{id}");
        assert!(output.is_empty(), "{id} wrote after being cancelled");
        let error = codec
            .decode(&mut Cursor::new(&bytes), &job)
            .map(|_| ())
            .expect_err("cancelled");
        assert_eq!(key(&error), "error.cancelled", "{id}");
    }
    Ok(())
}

#[test]
fn a_png_save_stops_midway_and_reports_its_progress() -> io::Result<()> {
    let registry = Registry::builtin();
    let png = registry.by_id("openpaintr.png").expect("png");
    let document = sample()?;
    let cancel = CancelToken::new();
    let rows = Cell::new(0);
    let furthest = Cell::new(0.0_f32);
    let progress = |fraction: f32| {
        rows.set(rows.get() + 1);
        furthest.set(fraction);
        if rows.get() == 5 {
            cancel.cancel();
        }
    };
    let job = Job {
        progress: &progress,
        ..Job::new(&cancel)
    };
    let options = Options::defaults(png.options());
    let error = png
        .encode(&document, &options, &mut Vec::new(), &job)
        .expect_err("cancelled");
    assert_eq!(key(&error), "error.cancelled");
    assert_eq!(rows.get(), 5);
    assert_eq!(furthest.get(), 5.0 / 19.0);
    Ok(())
}

#[test]
fn losses_follow_the_format_and_its_options() -> io::Result<()> {
    let registry = Registry::builtin();
    let document = sample()?;
    let pdn = registry.by_id("openpaintr.pdn").expect("pdn");
    assert!(pdn.format().keeps_document());
    assert_eq!(pdn.losses(&document, &Options::defaults(pdn.options())), []);
    let png = registry.by_id("openpaintr.png").expect("png");
    assert!(!png.format().keeps_document());
    let mut options = Options::defaults(png.options());
    assert_eq!(png.losses(&document, &options), [Loss::LayersMerged]);
    options.set(png.options(), "depth", Value::Choice("rgb24-white"))?;
    assert_eq!(
        png.losses(&document, &options),
        [Loss::LayersMerged, Loss::TransparencyRemoved]
    );
    assert_eq!(
        png.losses(&Document::new(2, 2)?, &Options::defaults(png.options())),
        []
    );
    Ok(())
}

#[test]
fn options_reject_what_a_format_does_not_take() {
    let registry = Registry::builtin();
    let pdn = registry.by_id("openpaintr.pdn").expect("pdn");
    let specs = pdn.options();
    let mut options = Options::defaults(specs);
    for (name, value) in [
        ("compression", Value::Integer(0)),
        ("compression", Value::Integer(10)),
        ("compression", Value::Toggle(true)),
        ("depth", Value::Integer(1)),
    ] {
        let error = options.set(specs, name, value).expect_err(name);
        assert_eq!(key(&error), "error.invalid-option");
    }
    assert!(specs[0].parse("nine").is_err());
    assert_eq!(options, Options::defaults(specs));
    let color = OptionSpec {
        key: "background",
        label_key: "color-depth",
        heading_key: None,
        kind: OptionKind::Color { default: [0; 3] },
    };
    assert_eq!(
        color.parse("#0a14FF").ok(),
        Some(Value::Color([10, 20, 255]))
    );
    assert!(color.parse("#12345").is_err() && color.parse("+12345a").is_err());
}

/// A format of the test's own: the size, then one gray level for every pixel.
struct Gray;

const GRAY: Format = Format {
    id: "test.gray",
    name_key: "png-image",
    name: "Gray test image",
    extensions: &["gray"],
    media_type: "image/x-test-gray",
    capabilities: Capabilities {
        read: true,
        write: false,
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
        max_side: Some(16),
    },
};

impl Codec for Gray {
    fn format(&self) -> &Format {
        &GRAY
    }

    // No signature.
    fn probe(&self, _head: &[u8]) -> Probe {
        Probe::Possible
    }

    fn decode(&self, input: &mut dyn Source, _job: &Job) -> io::Result<Decoded> {
        let mut size = [0; 2];
        io::Read::read_exact(input, &mut size)?;
        Ok(Decoded {
            document: Document::new(u32::from(size[0]), u32::from(size[1]))?,
            losses: Vec::new(),
        })
    }
}

#[test]
fn a_registered_format_joins_the_others() -> io::Result<()> {
    let mut registry = Registry::builtin();
    registry.register(Arc::new(Gray))?;
    assert!(registry.register(Arc::new(PdnCodec)).is_err());
    let ids = |codecs: Vec<&dyn Codec>| -> Vec<&str> {
        codecs.iter().map(|codec| codec.format().id).collect()
    };
    // After the built-in ones, in the order registered.
    let readable = ids(registry.readable().collect());
    let writable = ids(registry.writable().collect());
    assert_eq!(readable.last(), Some(&"test.gray"));
    assert_eq!(writable, readable[..readable.len() - 1]);
    // Without a signature, its extension identifies it.
    let (id, document) = read(&registry, &[4, 3], Some("GRAY"))?;
    assert_eq!((id.as_str(), document.dimensions()), ("test.gray", (4, 3)));
    assert!(read(&registry, &[4, 3], None).map(|_| ()).is_err());
    // A signature outweighs an extension.
    let png = registry.by_id("openpaintr.png").expect("png");
    let bytes = encode(png, &sample()?, &Options::defaults(png.options()))?;
    assert_eq!(read(&registry, &bytes, Some("gray"))?.0, "openpaintr.png");
    let gray = registry.by_extension("gray").expect("registered");
    // A format that only reads.
    let error = encode(gray, &sample()?, &Options::default()).expect_err("read only");
    assert_eq!(key(&error), "error.unsupported-format");
    assert_eq!(
        gray.losses(&sample()?, &Options::default()),
        [
            Loss::LayersMerged,
            Loss::TransparencyRemoved,
            Loss::Lossy,
            Loss::TooLarge
        ]
    );
    Ok(())
}
