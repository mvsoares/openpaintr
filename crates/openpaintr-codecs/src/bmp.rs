//! Windows bitmaps, through JFLib.

use std::io::{self, Write};

use gfx::Surface;
use img_core::{ImgDec, ImgMeta, ImgOpt};
use openpaintr_core::{Document, Pixel, try_vec_with_capacity};

use crate::{
    Alpha, Blocks, Capabilities, Codec, Decoded, Format, Job, Loss, MetadataKinds, OptionSpec,
    Options, Probe, Source, jflib, losses_of,
};

const FORMAT: Format = Format {
    id: "openpaintr.bmp",
    name_key: "bmp-image",
    name: "BMP image",
    extensions: &["bmp", "dib", "rle"],
    media_type: "image/bmp",
    capabilities: Capabilities {
        read: true,
        write: true,
        layers: false,
        blend_modes: false,
        alpha: Alpha::Full,
        animation: false,
        lossy: false,
        metadata: MetadataKinds {
            resolution: true,
            color_profile: false,
            exif: false,
            xmp: false,
            iptc: false,
            blocks: Blocks::None,
        },
        max_side: None,
    },
};

/// The sizes of the headers that a bitmap without its file header begins with.
const HEADER_SIZES: [u32; 6] = [12, 40, 52, 56, 108, 124];

/// Reads a bitmap, adding the file header that one stored without it lacks.
fn decode_bitmap(data: &[u8], surface: &mut Surface, dec: &ImgDec, meta: &mut ImgMeta) -> i32 {
    if data.starts_with(b"BM") {
        return img_bmp::decode_ex(data, surface, dec, meta);
    }
    match with_file_header(data) {
        Some(file) => img_bmp::decode_ex(&file, surface, dec, meta),
        None => img_core::ERR_HDR,
    }
}

/// `data`, which begins with a bitmap's information header, as a whole file.
/// `None` if the header is not one, or there is no memory for the copy.
fn with_file_header(data: &[u8]) -> Option<Vec<u8>> {
    let word = |at: usize| {
        data.get(at..at + 4)?
            .try_into()
            .ok()
            .map(u32::from_le_bytes)
    };
    let short = |at: usize| {
        data.get(at..at + 2)?
            .try_into()
            .ok()
            .map(u16::from_le_bytes)
    };
    let size = word(0)?;
    if !HEADER_SIZES.contains(&size) {
        return None;
    }
    // The pixels follow the header, any color masks, and the palette.
    let (bits, masks, entry) = if size == 12 {
        (short(10)?, 0, 3)
    } else {
        let bit_fields = word(16)? == 3 && size == 40;
        (short(14)?, if bit_fields { 12 } else { 0 }, 4)
    };
    let used = if size == 12 { 0 } else { word(32)? };
    let colors = match bits {
        1..=8 if used == 0 => 1 << bits,
        _ => used,
    };
    let palette = colors.min(1 << 16) * entry;
    let offset = 14 + size + masks + palette;
    let length = u32::try_from(data.len()).ok()?.checked_add(14)?;
    let mut file = try_vec_with_capacity(data.len().checked_add(14)?).ok()?;
    file.extend_from_slice(b"BM");
    for value in [length, 0, offset] {
        file.extend_from_slice(&value.to_le_bytes());
    }
    file.extend_from_slice(data);
    Some(file)
}

pub struct BmpCodec;

impl Codec for BmpCodec {
    fn format(&self) -> &Format {
        &FORMAT
    }

    fn probe(&self, head: &[u8]) -> Probe {
        if head.starts_with(b"BM") {
            return Probe::Certain;
        }
        match head.first_chunk() {
            Some(bytes) if HEADER_SIZES.contains(&u32::from_le_bytes(*bytes)) => Probe::Possible,
            _ => Probe::No,
        }
    }

    fn decode(&self, input: &mut dyn Source, job: &Job) -> io::Result<Decoded> {
        jflib::decode(input, job, decode_bitmap, Loss::Pages)
    }

    fn options(&self) -> &[OptionSpec] {
        jflib::DEPTH_OPTIONS
    }

    fn encode(
        &self,
        document: &Document,
        options: &Options,
        output: &mut dyn Write,
        job: &Job,
    ) -> io::Result<()> {
        let (bitdepth, background) = jflib::depth(options)?;
        let settings = ImgOpt {
            bitdepth,
            ..ImgOpt::default()
        };
        jflib::encode(
            document,
            background,
            settings,
            img_bmp::encode_opt,
            output,
            job,
        )
    }

    fn preview(&self, options: &Options, pixels: &mut [Pixel]) {
        jflib::preview_depth(options, pixels);
    }

    fn losses(&self, document: &Document, options: &Options) -> Vec<Loss> {
        let mut losses = losses_of(&FORMAT, document);
        jflib::depth_losses(options, &mut losses);
        losses
    }
}
