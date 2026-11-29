//! Truevision TGA images, through JFLib.

use std::io::{self, Write};

use img_core::{IOF_RLE, ImgOpt};
use openpaintr_core::{Document, Pixel};

use crate::{
    Alpha, Blocks, Capabilities, Codec, Decoded, Format, Job, Loss, MetadataKinds, OptionKind,
    OptionSpec, Options, Probe, Source, jflib, losses_of,
};

const FORMAT: Format = Format {
    id: "openpaintr.tga",
    name_key: "tga-image",
    name: "TGA image",
    extensions: &["tga"],
    media_type: "image/x-tga",
    capabilities: Capabilities {
        read: true,
        write: true,
        layers: false,
        blend_modes: false,
        alpha: Alpha::Full,
        animation: false,
        lossy: false,
        metadata: MetadataKinds {
            resolution: false,
            color_profile: false,
            exif: false,
            xmp: false,
            iptc: false,
            blocks: Blocks::None,
        },
        max_side: Some(65535),
    },
};

const OPTIONS: &[OptionSpec] = &[
    jflib::DEPTH,
    OptionSpec {
        key: "rle",
        label_key: "rle-compression",
        heading_key: None,
        kind: OptionKind::Toggle { default: true },
    },
    jflib::BACKGROUND,
];

pub struct TgaCodec;

impl Codec for TgaCodec {
    fn format(&self) -> &Format {
        &FORMAT
    }

    // The format has no signature: a plausible header leaves it to the
    // extension.
    fn probe(&self, head: &[u8]) -> Probe {
        let Some(header) = head.first_chunk::<18>() else {
            return Probe::No;
        };
        let (map, kind, depth) = (header[1], header[2], header[16]);
        let plausible =
            map <= 1 && matches!(kind, 1..=3 | 9..=11) && matches!(depth, 8 | 15 | 16 | 24 | 32);
        if plausible {
            Probe::Possible
        } else {
            Probe::No
        }
    }

    fn decode(&self, input: &mut dyn Source, job: &Job) -> io::Result<Decoded> {
        jflib::decode(input, job, img_tga::decode, Loss::Pages)
    }

    fn options(&self) -> &[OptionSpec] {
        OPTIONS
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
            flags: if options.toggle("rle")? { IOF_RLE } else { 0 },
            ..ImgOpt::default()
        };
        jflib::encode(document, background, settings, img_tga::encode, output, job)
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
