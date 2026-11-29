//! The chunks of a PNG file that hold information besides the picture.

use std::io;

use openpaintr_core::{Block, BlockFormat, BlockPlace, Document, Metadata};

use crate::Loss;

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The header of an international text chunk holding XMP, uncompressed.
const XMP: &[u8] = b"XML:com.adobe.xmp\0\0\0\0\0";
const PROFILE_NAME: &[u8] = b"ICC profile\0\0";
/// Meters in an inch.
const INCH: f64 = 0.0254;
/// The most bytes of a stored block of a zlib stream.
const STORED: usize = 65535;

struct Chunk<'a> {
    kind: [u8; 4],
    data: &'a [u8],
    /// The whole chunk, with its length and checksum.
    whole: &'a [u8],
}

/// The chunks of a file, up to its end chunk or the first that is cut short.
fn chunks(bytes: &[u8]) -> Vec<Chunk<'_>> {
    let mut chunks = Vec::new();
    let mut rest = bytes.get(SIGNATURE.len()..).unwrap_or_default();
    while let Some((&length, tail)) = rest.split_first_chunk::<4>() {
        let length = u32::from_be_bytes(length) as usize;
        let Some((&kind, tail)) = tail.split_first_chunk::<4>() else {
            break;
        };
        let (Some(data), Some(whole)) = (tail.get(..length), rest.get(..length.saturating_add(12)))
        else {
            break;
        };
        chunks.push(Chunk { kind, data, whole });
        if &kind == b"IEND" {
            break;
        }
        rest = &rest[whole.len()..];
    }
    chunks
}

/// Whether a chunk belongs to how the picture is stored, which a save replaces
/// with its own.
fn describes_encoding(chunk: &Chunk) -> bool {
    match &chunk.kind {
        b"IHDR" | b"PLTE" | b"IDAT" | b"IEND" | b"tRNS" | b"iCCP" => true,
        // Of an animation, whose other frames do not open.
        b"acTL" | b"fcTL" | b"fdAT" => true,
        // In terms of the old color type.
        b"sBIT" | b"bKGD" | b"hIST" => true,
        // A resolution in meters is read into the document.
        b"pHYs" => chunk.data.get(8) == Some(&1),
        _ => false,
    }
}

/// Whether a chunk stays valid after the picture changes: those marked safe to
/// copy, and the known ones that do not describe pixel values.
fn outlives_changes(kind: u32) -> bool {
    let kind = kind.to_be_bytes();
    kind[3].is_ascii_lowercase()
        || matches!(
            &kind,
            b"cHRM" | b"gAMA" | b"sRGB" | b"cICP" | b"mDCV" | b"cLLI" | b"tIME" | b"sPLT"
        )
}

/// What a PNG file holds besides its picture. The resolution and the profile are
/// read with the picture: `profile` is the one found.
pub(crate) fn read(bytes: &[u8], profile: &[u8], losses: &mut Vec<Loss>) -> Metadata {
    let mut metadata = Metadata::default();
    let chunks = chunks(bytes);
    // A profile of gray pixels says nothing about the colors of the opened image.
    let gray = chunks
        .first()
        .and_then(|header| header.data.get(9))
        .is_some_and(|color| matches!(color, 0 | 4));
    if chunks.iter().any(|chunk| &chunk.kind == b"iCCP") {
        if gray || profile.is_empty() {
            losses.push(Loss::ProfileDiscarded);
        } else {
            metadata.color_profile = profile.to_vec();
        }
    }
    let mut place = BlockPlace::Before;
    for chunk in &chunks {
        if &chunk.kind == b"IDAT" {
            place = BlockPlace::After;
        }
        if describes_encoding(chunk) {
            continue;
        }
        if &chunk.kind == b"eXIf" && metadata.exif.is_empty() {
            metadata.exif = chunk.data.to_vec();
        } else if &chunk.kind == b"iTXt" && metadata.xmp.is_empty() && chunk.data.starts_with(XMP) {
            metadata.xmp = chunk.data[XMP.len()..].to_vec();
        } else {
            metadata.blocks.push(Block {
                format: BlockFormat::Png,
                kind: u32::from_be_bytes(chunk.kind),
                place,
                data: chunk.data.to_vec(),
            });
        }
    }
    metadata
}

/// Whether a save of `document` leaves out chunks that its changes made invalid.
pub(crate) fn drops_chunks(document: &Document) -> bool {
    !document.has_source_picture()
        && document
            .metadata()
            .blocks
            .iter()
            .any(|block| block.format == BlockFormat::Png && !outlives_changes(block.kind))
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

fn push(output: &mut Vec<u8>, kind: [u8; 4], data: &[&[u8]]) -> io::Result<()> {
    let length: usize = data.iter().map(|part| part.len()).sum();
    let length = u32::try_from(length).map_err(|_| crate::invalid_option())?;
    output.extend_from_slice(&length.to_be_bytes());
    let start = output.len();
    output.extend_from_slice(&kind);
    for part in data {
        output.extend_from_slice(part);
    }
    let crc = crc32(&output[start..]);
    output.extend_from_slice(&crc.to_be_bytes());
    Ok(())
}

/// `bytes` as a zlib stream that stores them as they are.
fn stored(bytes: &[u8]) -> Vec<u8> {
    let mut stream = vec![0x78, 0x01];
    let count = bytes.len().div_ceil(STORED).max(1);
    for index in 0..count {
        let part = &bytes[index * STORED..bytes.len().min((index + 1) * STORED)];
        stream.push(u8::from(index + 1 == count));
        let length = part.len() as u16;
        stream.extend_from_slice(&length.to_le_bytes());
        stream.extend_from_slice(&(!length).to_le_bytes());
        stream.extend_from_slice(part);
    }
    let (a, b) = bytes.iter().fold((1u32, 0u32), |(a, b), &byte| {
        let a = (a + u32::from(byte)) % 65521;
        (a, (b + a) % 65521)
    });
    stream.extend_from_slice(&(b << 16 | a).to_be_bytes());
    stream
}

/// Puts the metadata of `document` into `encoded`, a PNG file without any.
pub(crate) fn write(encoded: Vec<u8>, document: &Document) -> io::Result<Vec<u8>> {
    let metadata = document.metadata();
    // Documents at the default resolution state none, as before.
    let resolution = metadata.resolution != Default::default();
    let unchanged = document.has_source_picture();
    let blocks = || {
        metadata.blocks.iter().filter(move |block| {
            block.format == BlockFormat::Png && (unchanged || outlives_changes(block.kind))
        })
    };
    if !resolution
        && metadata.color_profile.is_empty()
        && metadata.exif.is_empty()
        && metadata.xmp.is_empty()
        && blocks().next().is_none()
    {
        return Ok(encoded);
    }
    let found = chunks(&encoded);
    let Some((header, rest)) = found.split_first() else {
        return Err(crate::messages::invalid_image());
    };
    let mut output = SIGNATURE.to_vec();
    output.extend_from_slice(header.whole);
    // Everything goes before the palette, where color chunks must be.
    if resolution && !blocks().any(|block| &block.kind.to_be_bytes() == b"pHYs") {
        let (x, y) = document.resolution_dpi();
        let per_meter = |dpi: f64| ((dpi / INCH).round() as u32).to_be_bytes();
        push(&mut output, *b"pHYs", &[&per_meter(x), &per_meter(y), &[1]])?;
    }
    if !metadata.color_profile.is_empty() {
        let profile = stored(&metadata.color_profile);
        push(&mut output, *b"iCCP", &[PROFILE_NAME, &profile])?;
    }
    let exif = super::saved_exif(document, openpaintr_core::MAX_METADATA_BLOCK)?;
    if !exif.is_empty() {
        push(&mut output, *b"eXIf", &[&exif])?;
    }
    if !metadata.xmp.is_empty() {
        push(
            &mut output,
            *b"iTXt",
            &[XMP, &super::saved_xmp(&metadata.xmp)],
        )?;
    }
    for block in blocks().filter(|block| block.place == BlockPlace::Before) {
        push(&mut output, block.kind.to_be_bytes(), &[&block.data])?;
    }
    for chunk in rest.iter().filter(|chunk| &chunk.kind != b"IEND") {
        output.extend_from_slice(chunk.whole);
    }
    for block in blocks().filter(|block| block.place != BlockPlace::Before) {
        push(&mut output, block.kind.to_be_bytes(), &[&block.data])?;
    }
    push(&mut output, *b"IEND", &[])?;
    Ok(output)
}
