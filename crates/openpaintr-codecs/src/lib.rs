//! Every file format behind one interface. A format declares what it is, what
//! survives a save, and its options; its codec reads and writes streams, never
//! files, within limits and until cancelled. The registry chooses the codec, so
//! that adding a format changes nothing in the programs that use it. See
//! `docs/codec-design.md`.

#![forbid(unsafe_code)]

mod bmp;
mod codec;
mod format;
mod gif;
mod jflib;
mod jpeg;
mod kept;
mod loss;
mod messages;
mod meta;
mod options;
mod pdn;
mod png;
mod registry;
mod tga;
mod tiff;

pub use bmp::BmpCodec;
pub use codec::{Codec, Decoded, Job, Probe, Source};
pub use format::{Alpha, Blocks, Capabilities, Format, MetadataKinds};
pub use gif::GifCodec;
pub use jpeg::JpegCodec;
pub use kept::keeps;
pub use loss::{Loss, losses_of};
pub use messages::{invalid_option, unsupported_format};
pub use openpaintr_core::{CancelToken, ReadLimits};
pub use options::{Choice, OptionKind, OptionSpec, Options, Value};
pub use pdn::PdnCodec;
pub use png::PngCodec;
pub use registry::Registry;
pub use tga::TgaCodec;
pub use tiff::TiffCodec;

/// Shows over the option `background` what a save without transparency would.
fn flatten_preview(options: &Options, pixels: &mut [openpaintr_core::Pixel]) {
    let Ok([red, green, blue]) = options.color("background") else {
        return;
    };
    let background = openpaintr_core::Pixel([red, green, blue, 255]);
    for pixel in pixels {
        if pixel.0[3] < 255 {
            *pixel = pixel.over(background, 255);
        }
    }
}
