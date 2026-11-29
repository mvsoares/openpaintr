//! What each image format writes, as read back, and what it says is lost. That
//! other programs read these files is checked by
//! `scripts/check_written_images.py`.

use std::{
    io::{self, Cursor},
    sync::Arc,
};

use openpaintr_codecs::{CancelToken, Codec, Decoded, Job, Loss, Options, Registry};
use openpaintr_core::{Document, Pixel};

const SIDE: (u32, u32) = (32, 24);

/// Two layers, 300 x 150 DPI, opaque on the left and half transparent in the
/// right half, with smooth colors that survive lossy compression.
fn sample() -> io::Result<Document> {
    let mut pixels = Vec::new();
    for y in 0..SIDE.1 {
        for x in 0..SIDE.0 {
            let alpha = if x < SIDE.0 / 2 { 255 } else { 128 };
            pixels.push(Pixel([(x * 7) as u8, (y * 9) as u8, 120, alpha]));
        }
    }
    let mut document = Document::from_pixels(SIDE.0, SIDE.1, pixels, Some((300.0, 150.0)))?;
    document.add_layer("Empty")?;
    Ok(document)
}

fn codec(id: &str) -> Arc<dyn Codec> {
    Registry::builtin().shared(id).expect("built in")
}

/// Writes `document` with the options set from text.
fn write(codec: &dyn Codec, document: &Document, set: &[(&str, &str)]) -> io::Result<Vec<u8>> {
    let mut options = Options::defaults(codec.options());
    for (key, text) in set {
        let spec = codec
            .options()
            .iter()
            .find(|spec| spec.key == *key)
            .expect("option");
        options.set(codec.options(), key, spec.parse(text)?)?;
    }
    let cancel = CancelToken::new();
    let mut bytes = Vec::new();
    codec.encode(document, &options, &mut bytes, &Job::new(&cancel))?;
    Ok(bytes)
}

fn read(codec: &dyn Codec, bytes: &[u8]) -> io::Result<Decoded> {
    let cancel = CancelToken::new();
    codec.decode(&mut Cursor::new(bytes), &Job::new(&cancel))
}

fn losses(codec: &dyn Codec, document: &Document, set: &[(&str, &str)]) -> Vec<Loss> {
    let mut options = Options::defaults(codec.options());
    for (key, text) in set {
        let spec = codec.options().iter().find(|spec| spec.key == *key);
        let value = spec.expect("option").parse(text).expect("value");
        options.set(codec.options(), key, value).expect("set");
    }
    codec.losses(document, &options)
}

/// The largest difference of a channel between the pixels and what is expected.
fn worst(document: &Document, expected: impl Fn(Pixel) -> Pixel) -> io::Result<u8> {
    let source = sample()?.composite()?;
    Ok(document
        .composite()?
        .iter()
        .zip(source)
        .flat_map(|(found, source)| {
            let wanted = expected(source);
            (0..4).map(move |channel| found.0[channel].abs_diff(wanted.0[channel]))
        })
        .max()
        .unwrap_or_default())
}

fn over(background: [u8; 3]) -> impl Fn(Pixel) -> Pixel {
    let [red, green, blue] = background;
    move |pixel| {
        if pixel.0[3] < 255 {
            pixel.over(Pixel([red, green, blue, 255]), 255)
        } else {
            pixel
        }
    }
}

fn close_resolution(document: &Document) {
    let (x, y) = document.resolution_dpi();
    assert!(
        (x - 300.0).abs() < 0.5 && (y - 150.0).abs() < 0.5,
        "{x} x {y}"
    );
}

#[test]
fn jpeg_writes_its_quality_color_detail_and_background() -> io::Result<()> {
    let jpeg = codec("openpaintr.jpeg");
    let document = sample()?;
    let best = write(&*jpeg, &document, &[("quality", "100"), ("chroma", "444")])?;
    let decoded = read(&*jpeg, &best)?;
    assert_eq!(decoded.losses, []);
    assert_eq!(decoded.document.layer_count(), 1);
    close_resolution(&decoded.document);
    // Behind transparency, white unless chosen.
    assert!(worst(&decoded.document, over([255, 255, 255]))? <= 4);
    let dark = write(
        &*jpeg,
        &document,
        &[
            ("quality", "100"),
            ("chroma", "444"),
            ("background", "#102030"),
        ],
    )?;
    assert!(worst(&read(&*jpeg, &dark)?.document, over([16, 32, 48]))? <= 4);
    let small = write(&*jpeg, &document, &[("quality", "10")])?;
    assert!(
        small.len() < best.len() / 2,
        "{} {}",
        small.len(),
        best.len()
    );
    let detail = |chroma| write(&*jpeg, &document, &[("chroma", chroma)]);
    assert!(detail("420")?.len() < detail("444")?.len());
    assert_eq!(
        losses(&*jpeg, &document, &[]),
        [Loss::LayersMerged, Loss::TransparencyRemoved, Loss::Lossy]
    );
    Ok(())
}

#[test]
fn bmp_and_tga_write_32_or_24_bits() -> io::Result<()> {
    let document = sample()?;
    for (id, keeps_resolution) in [("openpaintr.bmp", true), ("openpaintr.tga", false)] {
        let format = codec(id);
        let full = write(&*format, &document, &[])?;
        let decoded = read(&*format, &full)?;
        assert_eq!(decoded.losses, [], "{id}");
        assert_eq!(decoded.document.composite()?, document.composite()?, "{id}");
        if keeps_resolution {
            close_resolution(&decoded.document);
        }
        let set = [("depth", "24"), ("background", "#102030")];
        let opaque = write(&*format, &document, &set)?;
        assert!(opaque.len() < full.len(), "{id}");
        assert_eq!(
            worst(&read(&*format, &opaque)?.document, over([16, 32, 48]))?,
            0,
            "{id}"
        );
        let resolution = (!keeps_resolution).then_some(Loss::Resolution);
        let common: Vec<_> = [Loss::LayersMerged].into_iter().chain(resolution).collect();
        assert_eq!(losses(&*format, &document, &[]), common, "{id}");
        let mut with_depth = common;
        with_depth.push(Loss::TransparencyRemoved);
        assert_eq!(losses(&*format, &document, &set), with_depth, "{id}");
    }
    // Runs of one color shrink with run-length encoding.
    let tga = codec("openpaintr.tga");
    let mut flat = Document::new(40, 30)?;
    flat.fill_layer(0, Pixel([9, 8, 7, 255]))?;
    let packed = write(&*tga, &flat, &[])?;
    let plain = write(&*tga, &flat, &[("rle", "false")])?;
    assert!(
        packed.len() * 4 < plain.len(),
        "{} {}",
        packed.len(),
        plain.len()
    );
    assert_eq!(
        read(&*tga, &plain)?.document.composite()?,
        flat.composite()?
    );
    Ok(())
}
