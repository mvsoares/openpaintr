//! TIFF images, through JFLib.

use std::io::{self, Write};

use img_core::{ImgOpt, TIFC_DEFLATE, TIFC_LZW, TIFC_NONE, TIFC_PACKBITS};
use openpaintr_core::Document;

use crate::{
    Alpha, Capabilities, Choice, Codec, Decoded, Format, Job, Loss, MetadataKinds, OptionKind,
    OptionSpec, Options, Probe, Source, invalid_option, jflib,
};

const FORMAT: Format = Format {
    id: "openpaintr.tiff",
    name_key: "tiff-image",
    name: "TIFF image",
    extensions: &["tif", "tiff"],
    media_type: "image/tiff",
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
        },
        max_side: None,
    },
};

/// Classic and big files, in either byte order.
const SIGNATURES: [&[u8]; 4] = [b"II*\0", b"MM\0*", b"II+\0", b"MM\0+"];

const COMPRESSIONS: [(&str, u32); 4] = [
    ("none", TIFC_NONE),
    ("lzw", TIFC_LZW),
    ("deflate", TIFC_DEFLATE),
    ("packbits", TIFC_PACKBITS),
];

const OPTIONS: &[OptionSpec] = &[OptionSpec {
    key: "compression",
    label_key: "tiff-compression",
    heading_key: None,
    kind: OptionKind::Choice {
        choices: &[
            Choice {
                value: COMPRESSIONS[0].0,
                label_key: "compression-none",
            },
            Choice {
                value: COMPRESSIONS[1].0,
                label_key: "compression-lzw",
            },
            Choice {
                value: COMPRESSIONS[2].0,
                label_key: "compression-deflate",
            },
            Choice {
                value: COMPRESSIONS[3].0,
                label_key: "compression-packbits",
            },
        ],
        default: "lzw",
    },
}];

pub struct TiffCodec;

impl Codec for TiffCodec {
    fn format(&self) -> &Format {
        &FORMAT
    }

    fn probe(&self, head: &[u8]) -> Probe {
        if SIGNATURES
            .iter()
            .any(|signature| head.starts_with(signature))
        {
            Probe::Certain
        } else {
            Probe::No
        }
    }

    fn decode(&self, input: &mut dyn Source, job: &Job) -> io::Result<Decoded> {
        jflib::decode(input, job, img_tiff::dec::decode, Loss::Pages)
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
        let chosen = options.choice("compression")?;
        let (_, compression) = COMPRESSIONS
            .into_iter()
            .find(|(name, _)| *name == chosen)
            .ok_or_else(invalid_option)?;
        let settings = ImgOpt {
            tiffcomp: compression,
            ..ImgOpt::default()
        };
        jflib::encode(document, None, settings, img_tiff::enc::encode, output, job)
    }
}
