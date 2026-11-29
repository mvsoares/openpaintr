//! A document's metadata follows it through copies and geometry changes, and
//! what is set is held to limits.

use std::{io, ptr};

use openpaintr_core::{
    Document, MAX_METADATA_BLOCK, MAX_METADATA_BYTES, MAX_TEXT_ENTRIES, Metadata, Pixel,
    Resolution, ResolutionUnit, TextEntry,
};

fn sample() -> Metadata {
    Metadata {
        resolution: Resolution {
            unit: ResolutionUnit::Centimeter,
            x: 118.0,
            y: 59.0,
        },
        color_profile: vec![1; 600],
        exif: vec![2; 300],
        xmp: vec![3; 200],
        text: vec![TextEntry {
            keyword: "Author".into(),
            text: "someone".into(),
        }],
    }
}

#[test]
fn copies_and_geometry_changes_share_the_metadata() -> io::Result<()> {
    let mut document = Document::new(4, 3)?;
    assert_eq!(*document.metadata(), Metadata::default());
    document.set_metadata(sample())?;
    assert_eq!(document.metadata().bytes(), 600 + 300 + 200 + 13);
    assert_eq!(document.resolution_dpi(), (118.0 * 2.54, 59.0 * 2.54));

    let layer = document.clone_layer_data(0)?;
    for copy in [
        document.snapshot()?,
        document.flattened()?,
        document.remap(2, 2, |_, _, _| Pixel::default())?,
        document.with_only_layer(layer)?,
    ] {
        assert!(ptr::eq(copy.metadata(), document.metadata()));
    }
    Ok(())
}

#[test]
fn oversized_metadata_is_refused_and_changes_nothing() -> io::Result<()> {
    let mut document = Document::new(1, 1)?;
    document.set_metadata(sample())?;
    let entry = TextEntry {
        keyword: "k".into(),
        text: String::new(),
    };
    let third = vec![0; MAX_METADATA_BYTES / 3 + 1];
    for metadata in [
        Metadata {
            exif: vec![0; MAX_METADATA_BLOCK + 1],
            ..Metadata::default()
        },
        Metadata {
            color_profile: third.clone(),
            exif: third.clone(),
            xmp: third,
            ..Metadata::default()
        },
        Metadata {
            text: vec![entry; MAX_TEXT_ENTRIES + 1],
            ..Metadata::default()
        },
    ] {
        let error = document.set_metadata(metadata).expect_err("too large");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            error.to_string(),
            "The file's metadata exceeds the size limit."
        );
        assert_eq!(*document.metadata(), sample());
    }
    Ok(())
}
