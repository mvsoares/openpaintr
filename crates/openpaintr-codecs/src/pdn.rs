//! Paint.NET documents, through the core's reader and writer.

use std::io::{self, Write};

use openpaintr_core::{BlendMode, Document};

use crate::{
    Alpha, Blocks, Capabilities, Codec, Decoded, Format, Job, Loss, MetadataKinds, OptionKind,
    OptionSpec, Options, Probe, Source, invalid_option, losses_of,
};

const FORMAT: Format = Format {
    id: "openpaintr.pdn",
    name_key: "pdn-document",
    name: "Paint.NET document",
    extensions: &["pdn"],
    // Paint.NET registers no media type.
    media_type: "application/x-paintnet",
    capabilities: Capabilities {
        read: true,
        write: true,
        layers: true,
        blend_modes: true,
        alpha: Alpha::Full,
        animation: false,
        lossy: false,
        metadata: MetadataKinds {
            resolution: true,
            color_profile: true,
            exif: true,
            xmp: true,
            iptc: true,
            blocks: Blocks::All,
        },
        max_side: None,
    },
};

const SIGNATURE: &[u8] = b"PDN3";

const OPTIONS: &[OptionSpec] = &[OptionSpec {
    key: "compression",
    label_key: "compression-level",
    heading_key: Some("layer-compression"),
    kind: OptionKind::Integer {
        min: 1,
        max: 9,
        default: 1,
    },
}];

pub struct PdnCodec;

impl Codec for PdnCodec {
    fn format(&self) -> &Format {
        &FORMAT
    }

    fn probe(&self, head: &[u8]) -> Probe {
        if head.starts_with(SIGNATURE) {
            Probe::Certain
        } else {
            Probe::No
        }
    }

    fn decode(&self, input: &mut dyn Source, job: &Job) -> io::Result<Decoded> {
        let document = Document::read_pdn_within(input, &job.limits, job.cancel)?;
        Ok(Decoded {
            document,
            losses: Vec::new(),
        })
    }

    fn options(&self) -> &[OptionSpec] {
        OPTIONS
    }

    fn losses(&self, document: &Document, options: &Options) -> Vec<Loss> {
        let _ = options;
        let mut losses = losses_of(&FORMAT, document);
        let merges = (0..document.layer_count())
            .any(|layer| document.layer_blend_mode(layer) == Some(BlendMode::Merge));
        if merges {
            losses.push(Loss::MergeMode);
        }
        if document.hides_cut_edges() {
            losses.push(Loss::CutEdge);
        }
        losses
    }

    fn encode(
        &self,
        document: &Document,
        options: &Options,
        output: &mut dyn Write,
        job: &Job,
    ) -> io::Result<()> {
        let effort =
            u32::try_from(options.integer("compression")?).map_err(|_| invalid_option())?;
        document.write_pdn_cancellable(output, effort, job.cancel)
    }
}
