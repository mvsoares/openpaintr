//! Pins what a document keeps of the metadata of its file, before the color and
//! metadata item gives the core a model of its own: a PDN file's resolution,
//! color profile, and other items come back from a save unchanged.

use std::io;

use gfx::FMT_ARGB;
use img_core::Surface;
use img_pdn::{DocRef, LayerRef};
use openpaintr_core::Document;

/// Items as the PDN library holds them: lengths, key, and value.
fn items(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut blob = Vec::new();
    for (key, value) in entries {
        for text in [key, value] {
            blob.extend_from_slice(&(text.len() as u32).to_le_bytes());
            blob.extend_from_slice(text.as_bytes());
        }
    }
    blob
}

/// A 3 x 2 file in centimeters, with a profile, an EXIF item of the Exif
/// directory, an item of another program, and a layer item.
fn file(profile: &[u8]) -> Vec<u8> {
    let surface = Surface {
        w: 3,
        h: 2,
        stride: 12,
        fmt: FMT_ARGB,
        px: (0..24).collect(),
        ..Surface::default()
    };
    let nvc = items(&[
        (
            "$exif.tag0[34665]",
            r#"<exif id="40961" len="2" type="3" value="AQA=" />"#,
        ),
        ("example.note", "kept"),
    ]);
    let meta = items(&[("example.layer", "also kept")]);
    img_pdn::encode(
        &DocRef {
            w: 3,
            h: 2,
            unit: img_pdn::PDU_CM,
            dpux: 118.11,
            dpuy: 59.055,
            nvc: &nvc,
            icc: profile,
            layers: vec![LayerRef {
                sf: &surface,
                name: b"Photo",
                visible: 1,
                opacity: 255,
                blend: 0,
                isbg: 1,
                meta: &meta,
            }],
        },
        None,
    )
    .expect("encodes")
}

/// The unit, resolution, document items, profile, and layer items of a file.
type Kept = (u32, f64, f64, Vec<u8>, Vec<u8>, Vec<u8>);

fn kept(bytes: &[u8]) -> Kept {
    let document = img_pdn::decode(bytes, None).expect("decodes");
    (
        document.unit,
        document.dpux,
        document.dpuy,
        document.nvc,
        document.meta.map_or_else(Vec::new, |meta| meta.icc),
        document.layers.into_iter().next().expect("layer").meta,
    )
}

#[test]
fn a_saved_pdn_file_keeps_its_metadata() -> io::Result<()> {
    let profile = img_core::icc_xform::icc_builtin(img_core::icc_xform::ICC_BI_P3).expect("P3");
    let source = file(profile);
    let before = kept(&source);
    assert_eq!(before.4, profile);

    let document = Document::read_pdn(&source[..])?;
    // The color space follows the profile; the other items are none of the
    // formats'.
    assert!(!document.has_unread_pdn_items());
    assert_eq!(document.resolution_dpi(), (118.11 * 2.54, 59.055 * 2.54));
    for document in [&document, &document.flattened()?] {
        let mut saved = Vec::new();
        document.write_pdn(&mut saved)?;
        let after = kept(&saved);
        assert_eq!((after.0, after.1, after.2), (before.0, before.1, before.2));
        assert_eq!(after.3, before.3, "document items");
        assert_eq!(after.4, before.4, "profile");
    }
    let mut saved = Vec::new();
    document.write_pdn(&mut saved)?;
    assert_eq!(kept(&saved).5, before.5, "layer items");
    Ok(())
}
