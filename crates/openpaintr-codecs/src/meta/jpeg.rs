//! The segments of a JPEG file that hold information besides the picture, and
//! the data that may follow it.

use openpaintr_core::{Block, BlockFormat, BlockPlace, Document, MAX_METADATA_BLOCK, Metadata};

use crate::Loss;

use super::exif::{Tiff, Tree};

const SOI: [u8; 2] = [0xff, 0xd8];
const EOI: u8 = 0xd9;
const SOS: u8 = 0xda;
const APP0: u8 = 0xe0;
const APP1: u8 = 0xe1;
const APP2: u8 = 0xe2;
const APP13: u8 = 0xed;
const APP14: u8 = 0xee;
const COMMENT: u8 = 0xfe;

pub(crate) const EXIF: &[u8] = b"Exif\0\0";
const XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const ICC: &[u8] = b"ICC_PROFILE\0";
const PHOTOSHOP: &[u8] = b"Photoshop 3.0\0";
const MPF: &[u8] = b"MPF\0";
const ADOBE: &[u8] = b"Adobe";
/// The tag of the table of pictures in an MPF segment.
const MPF_ENTRIES: u16 = 45058;
/// The most bytes of a segment after its length.
const MAX_PAYLOAD: usize = 65533;

/// Segments of one image: markers with their payloads, up to the first scan.
struct Layout<'a> {
    segments: Vec<(u8, &'a [u8])>,
    /// Where the first scan starts.
    scan: usize,
}

fn layout(bytes: &[u8]) -> Option<Layout<'_>> {
    if !bytes.starts_with(&SOI) {
        return None;
    }
    let mut segments = Vec::new();
    let mut at = 2;
    loop {
        if *bytes.get(at)? != 0xff {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        match marker {
            // Fill bytes and markers without a payload.
            0xff => at += 1,
            0x01 | 0xd0..=0xd8 => at += 2,
            EOI => return None,
            SOS => return Some(Layout { segments, scan: at }),
            _ => {
                let length = usize::from(u16::from_be_bytes([
                    *bytes.get(at + 2)?,
                    *bytes.get(at + 3)?,
                ]));
                if length < 2 {
                    return None;
                }
                segments.push((marker, bytes.get(at + 4..at + 2 + length)?));
                at += 2 + length;
            }
        }
    }
}

/// Where the image that scans start at `scan` ends, past its end marker.
fn end_of_image(bytes: &[u8], scan: usize) -> Option<usize> {
    let mut at = scan;
    loop {
        at += bytes.get(at..)?.iter().position(|&byte| byte == 0xff)?;
        match *bytes.get(at + 1)? {
            EOI => return Some(at + 2),
            // A stuffed byte, a restart marker, or a fill byte.
            0x00 | 0x01 | 0xd0..=0xd7 => at += 2,
            0xff => at += 1,
            _ => {
                let length = u16::from_be_bytes([*bytes.get(at + 2)?, *bytes.get(at + 3)?]);
                at += 2 + usize::from(length.max(2));
            }
        }
    }
}

/// The width and height a JPEG image states.
pub(crate) fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let frame = frame(&layout(bytes)?)?;
    let number = |at| {
        Some(u32::from(u16::from_be_bytes([
            *frame.get(at)?,
            *frame.get(at + 1)?,
        ])))
    };
    Some((number(3)?, number(1)?))
}

/// The payload of the frame header.
fn frame<'a>(layout: &Layout<'a>) -> Option<&'a [u8]> {
    layout
        .segments
        .iter()
        .find(|(marker, _)| matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc))
        .map(|&(_, payload)| payload)
}

/// The places of the offsets and sizes in the table of an MPF segment.
struct Pictures {
    big_endian: bool,
    /// Where the entries start in the payload.
    table: usize,
    count: usize,
}

impl Pictures {
    fn find(payload: &[u8]) -> Option<Self> {
        let tiff = Tiff::new(payload.get(MPF.len()..)?)?;
        let (entries, _) = tiff.directory(tiff.first()?)?;
        let entry = entries.iter().find(|entry| entry.tag == MPF_ENTRIES)?;
        Some(Self {
            big_endian: tiff.big_endian,
            table: MPF.len() + entry.value,
            count: entry.length / 16,
        })
    }

    fn get(&self, payload: &[u8], at: usize) -> u32 {
        let bytes = [
            payload[at],
            payload[at + 1],
            payload[at + 2],
            payload[at + 3],
        ];
        if self.big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        }
    }

    fn set(&self, payload: &mut [u8], at: usize, value: u32) {
        let bytes = if self.big_endian {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        };
        payload[at..at + 4].copy_from_slice(&bytes);
    }

    /// Changes the offset of each further picture with `change`; `None` if it
    /// refuses one.
    fn offsets(&self, payload: &mut [u8], change: impl Fn(u32) -> Option<u32>) -> Option<()> {
        for index in 1..self.count {
            let at = self.table + 16 * index + 8;
            let offset = change(self.get(payload, at))?;
            self.set(payload, at, offset);
        }
        Some(())
    }
}

/// What a JPEG file holds besides its picture. The resolution is not read here.
///
/// The offsets in an MPF segment are kept relative to the data past the image,
/// where its pictures lie, and are made absolute again when saving.
pub(crate) fn read(bytes: &[u8], losses: &mut Vec<Loss>) -> Metadata {
    let mut metadata = Metadata::default();
    let Some(layout) = layout(bytes) else {
        return metadata;
    };
    let end = end_of_image(bytes, layout.scan);
    let trailer = end.map_or(&[][..], |end| &bytes[end..]);
    for &(marker, payload) in &layout.segments {
        if !(APP0..=0xef).contains(&marker) && marker != COMMENT {
            continue;
        }
        // These describe how the old file was encoded.
        if marker == APP0 && (payload.starts_with(b"JFIF\0") || payload.starts_with(b"JFXX\0"))
            || marker == APP14 && payload.starts_with(ADOBE)
            || marker == APP2 && payload.starts_with(ICC)
        {
            continue;
        }
        if marker == APP1 && metadata.exif.is_empty() && payload.starts_with(EXIF) {
            metadata.exif = payload[EXIF.len()..].to_vec();
        } else if marker == APP1 && metadata.xmp.is_empty() && payload.starts_with(XMP) {
            metadata.xmp = payload[XMP.len()..].to_vec();
        } else if marker == APP13 && payload.starts_with(PHOTOSHOP) {
            metadata
                .photoshop
                .extend_from_slice(&payload[PHOTOSHOP.len()..]);
        } else {
            let mut data = payload.to_vec();
            if marker == APP2 && payload.starts_with(MPF) {
                let place = |end: usize| {
                    let base = payload.as_ptr() as usize - bytes.as_ptr() as usize + MPF.len();
                    let pictures = Pictures::find(payload)?;
                    pictures.offsets(&mut data, |offset| {
                        let relative = (base + offset as usize).checked_sub(end)?;
                        (relative < trailer.len()).then_some(relative as u32)
                    })
                };
                if end.and_then(place).is_none() {
                    losses.push(Loss::MetadataDiscarded);
                    continue;
                }
            }
            metadata.blocks.push(Block {
                format: BlockFormat::Jpeg,
                kind: marker.into(),
                place: BlockPlace::Before,
                data,
            });
        }
    }
    if !trailer.is_empty() {
        if trailer.len() <= MAX_METADATA_BLOCK {
            metadata.blocks.push(Block {
                format: BlockFormat::Jpeg,
                kind: 0,
                place: BlockPlace::Trailer,
                data: trailer.to_vec(),
            });
        } else {
            losses.push(Loss::MetadataDiscarded);
        }
    }

    let (code, profile) = img_core::icc::icc_jpeg_collect(bytes);
    if code == 1 {
        // A profile of gray or CMYK pixels says nothing about the colors of the
        // opened image.
        if frame(&layout).and_then(|frame| frame.get(5)) == Some(&3) {
            metadata.color_profile = profile;
        } else {
            losses.push(Loss::ProfileDiscarded);
        }
    } else if code != 0 {
        losses.push(Loss::ProfileDiscarded);
    }
    metadata
}

fn segment(output: &mut Vec<u8>, marker: u8, prefix: &[u8], payload: &[u8]) {
    let length = prefix.len() + payload.len() + 2;
    output.extend_from_slice(&[0xff, marker]);
    output.extend_from_slice(&(length as u16).to_be_bytes());
    output.extend_from_slice(prefix);
    output.extend_from_slice(payload);
}

/// Whether a block of `length` bytes after `prefix` fits in one segment.
fn fits(prefix: &[u8], length: usize) -> bool {
    prefix.len() + length <= MAX_PAYLOAD
}

/// Photoshop resources holding the IPTC records `iptc`.
fn resources(iptc: &[u8]) -> Vec<u8> {
    let mut resources = b"8BIM\x04\x04\0\0".to_vec();
    resources.extend_from_slice(&(iptc.len() as u32).to_be_bytes());
    resources.extend_from_slice(iptc);
    if !iptc.len().is_multiple_of(2) {
        resources.push(0);
    }
    resources
}

/// Whether the metadata holds something a JPEG file cannot.
pub(crate) fn cannot_hold(metadata: &Metadata) -> bool {
    !fits(EXIF, metadata.exif.len())
        || !fits(XMP, metadata.xmp.len())
        || img_core::icc::icc_jpeg_segments(&metadata.color_profile).is_err()
}

/// Puts the metadata of `document` into `encoded`, a JPEG file without any.
pub(crate) fn write(encoded: Vec<u8>, document: &Document) -> std::io::Result<Vec<u8>> {
    let metadata = document.metadata();
    let ours = |block: &&Block| block.format == BlockFormat::Jpeg;
    if metadata.exif.is_empty()
        && metadata.xmp.is_empty()
        && metadata.color_profile.is_empty()
        && metadata.iptc.is_empty()
        && metadata.photoshop.is_empty()
        && !metadata.blocks.iter().any(|block| ours(&block))
    {
        return Ok(encoded);
    }
    // The encoder's own application segment stays first.
    let start = match encoded.get(2..6) {
        Some(&[0xff, APP0, high, low]) => 4 + usize::from(u16::from_be_bytes([high, low])),
        _ => 2,
    };
    let (head, picture) = encoded.split_at(start.min(encoded.len()));
    let mut output = head.to_vec();

    let exif = super::saved_exif(document, MAX_PAYLOAD - EXIF.len())?;
    if !exif.is_empty() && fits(EXIF, exif.len()) {
        segment(&mut output, APP1, EXIF, &exif);
    }
    if !metadata.xmp.is_empty() && fits(XMP, metadata.xmp.len()) {
        segment(&mut output, APP1, XMP, &super::saved_xmp(&metadata.xmp));
    }
    if let Ok(segments) = img_core::icc::icc_jpeg_segments(&metadata.color_profile) {
        output.extend_from_slice(&segments);
    }
    let wrapped;
    let photoshop = if metadata.photoshop.is_empty() && !metadata.iptc.is_empty() {
        wrapped = resources(&metadata.iptc);
        &wrapped
    } else {
        &metadata.photoshop
    };
    for part in photoshop.chunks(MAX_PAYLOAD - PHOTOSHOP.len()) {
        segment(&mut output, APP13, PHOTOSHOP, part);
    }
    // Where the table of further pictures is, to be completed below.
    let mut table = None;
    for block in metadata.blocks.iter().filter(ours) {
        if block.place == BlockPlace::Before
            && block.data.len() <= MAX_PAYLOAD
            && let Ok(marker) = u8::try_from(block.kind)
        {
            if marker == APP2 && block.data.starts_with(MPF) {
                table = Some((output.len() + 4, block.data.len()));
            }
            segment(&mut output, marker, &[], &block.data);
        }
    }
    output.extend_from_slice(picture);
    let end = output.len();
    for block in metadata.blocks.iter().filter(ours) {
        if block.place == BlockPlace::Trailer {
            output.extend_from_slice(&block.data);
        }
    }
    if let Some((at, length)) = table {
        let payload = &mut output[at..at + length];
        if let Some(pictures) = Pictures::find(payload) {
            let base = at + MPF.len();
            // The first picture is the one just encoded.
            pictures.set(payload, pictures.table + 4, end as u32);
            pictures.offsets(payload, |relative| {
                u32::try_from(end + relative as usize - base).ok()
            });
        }
    }
    Ok(output)
}

/// Whether the EXIF block of another format can be read as a tree, for the
/// formats that rebuild it.
pub(crate) fn exif_tree(block: &[u8]) -> Option<Tree> {
    let tiff = Tiff::new(block)?;
    Tree::read(tiff, tiff.first()?, &|_| false)
}
