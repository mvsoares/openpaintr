//! JPEG images, through JFLib.

use std::io::{self, Write};

use img_core::ImgOpt;
use openpaintr_core::{Document, Pixel};

use crate::{
    Alpha, Capabilities, Choice, Codec, Decoded, Format, Job, Loss, MetadataKinds, OptionKind,
    OptionSpec, Options, Probe, Source, invalid_option, jflib,
};

const FORMAT: Format = Format {
    id: "openpaintr.jpeg",
    name_key: "jpeg-image",
    name: "JPEG image",
    extensions: &["jpg", "jpeg", "jpe", "jfif"],
    media_type: "image/jpeg",
    capabilities: Capabilities {
        read: true,
        write: true,
        layers: false,
        blend_modes: false,
        alpha: Alpha::None,
        animation: false,
        lossy: true,
        metadata: MetadataKinds {
            resolution: true,
            color_profile: false,
            exif: false,
            xmp: false,
        },
        max_side: Some(65535),
    },
};

const OPTIONS: &[OptionSpec] = &[
    OptionSpec {
        key: "quality",
        label_key: "jpeg-quality",
        heading_key: None,
        kind: OptionKind::Integer {
            min: 1,
            max: 100,
            default: 90,
        },
    },
    OptionSpec {
        key: "chroma",
        label_key: "chroma",
        heading_key: None,
        kind: OptionKind::Choice {
            choices: &[
                Choice {
                    value: "420",
                    label_key: "chroma-420",
                },
                Choice {
                    value: "444",
                    label_key: "chroma-444",
                },
            ],
            default: "420",
        },
    },
    OptionSpec {
        key: "background",
        label_key: "background-color",
        heading_key: None,
        kind: OptionKind::Color {
            default: [255, 255, 255],
        },
    },
];

pub struct JpegCodec;

impl Codec for JpegCodec {
    fn format(&self) -> &Format {
        &FORMAT
    }

    fn probe(&self, head: &[u8]) -> Probe {
        if head.starts_with(&[0xff, 0xd8, 0xff]) {
            Probe::Certain
        } else {
            Probe::No
        }
    }

    fn decode(&self, input: &mut dyn Source, job: &Job) -> io::Result<Decoded> {
        jflib::decode(input, job, img_jpeg::decode_ex, Loss::Pages)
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
        let settings = ImgOpt {
            quality: u32::try_from(options.integer("quality")?).map_err(|_| invalid_option())?,
            chroma: options
                .choice("chroma")?
                .parse()
                .map_err(|_| invalid_option())?,
            ..ImgOpt::default()
        };
        let background = Some(options.color("background")?);
        jflib::encode(
            document,
            background,
            settings,
            img_jpeg::encode_opt,
            output,
            job,
        )
    }

    fn preview(&self, options: &Options, pixels: &mut [Pixel]) {
        crate::flatten_preview(options, pixels);
    }
}
