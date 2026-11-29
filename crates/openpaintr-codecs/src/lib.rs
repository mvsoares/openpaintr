//! Every file format behind one interface. A format declares what it is, what
//! survives a save, and its options; its codec reads and writes streams, never
//! files, within limits and until cancelled. The registry chooses the codec, so
//! that adding a format changes nothing in the programs that use it. See
//! `docs/codec-design.md`.

#![forbid(unsafe_code)]

mod codec;
mod format;
mod loss;
mod messages;
mod options;
mod pdn;
mod png;
mod registry;

pub use codec::{Codec, Decoded, Job, Probe, Source};
pub use format::{Alpha, Capabilities, Format, MetadataKinds};
pub use loss::{Loss, losses_of};
pub use messages::{invalid_option, unsupported_format};
pub use openpaintr_core::{CancelToken, ReadLimits};
pub use options::{Choice, OptionKind, OptionSpec, Options, Value};
pub use pdn::PdnCodec;
pub use png::PngCodec;
pub use registry::Registry;
