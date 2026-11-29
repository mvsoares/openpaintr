//! What every codec does.

use std::io::{self, BufRead, Seek, Write};

use openpaintr_core::{CancelToken, Document, Pixel, ReadLimits};

use crate::{Format, Loss, OptionSpec, Options, losses_of, unsupported_format};

/// A file being read.
pub trait Source: BufRead + Seek {}

impl<T: BufRead + Seek> Source for T {}

/// What bounds a read or write, and follows it.
pub struct Job<'a> {
    /// Limits on what is read, beneath the application's own.
    pub limits: ReadLimits,
    /// Checked by codecs as they work; work that cannot stop midway finishes,
    /// and its caller discards the result.
    pub cancel: &'a CancelToken,
    /// Receives the fraction done, from codecs that know it.
    pub progress: &'a dyn Fn(f32),
}

impl<'a> Job<'a> {
    /// A job with the application's limits and no one following its progress.
    pub fn new(cancel: &'a CancelToken) -> Self {
        Self {
            limits: ReadLimits::default(),
            cancel,
            progress: &|_| {},
        }
    }
}

/// How sure a codec is that a file's first bytes are of its format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Probe {
    No,
    /// Not excluded, as in formats without a signature: the extension decides.
    Possible,
    Certain,
}

/// A file as a document.
pub struct Decoded {
    pub document: Document,
    /// What the file held that the document does not.
    pub losses: Vec<Loss>,
}

/// One file format. A codec that only reads or only writes leaves the other
/// method, and declares so in its capabilities.
pub trait Codec: Send + Sync {
    fn format(&self) -> &Format;

    /// Judges the first bytes of a file, which may be fewer than a signature.
    fn probe(&self, head: &[u8]) -> Probe;

    fn decode(&self, input: &mut dyn Source, job: &Job) -> io::Result<Decoded> {
        let _ = (input, job);
        Err(unsupported_format())
    }

    /// The options of a save.
    fn options(&self) -> &[OptionSpec] {
        &[]
    }

    /// Writes `document` to `output`, which holds an incomplete file if this
    /// fails or is cancelled. `options` holds a value for each of
    /// [`Self::options`].
    fn encode(
        &self,
        document: &Document,
        options: &Options,
        output: &mut dyn Write,
        job: &Job,
    ) -> io::Result<()> {
        let _ = (document, options, output, job);
        Err(unsupported_format())
    }

    /// Changes pixels of the composite as a save with `options` would, for a
    /// preview.
    fn preview(&self, options: &Options, pixels: &mut [Pixel]) {
        let _ = (options, pixels);
    }

    /// What a save with `options` would not keep of `document`.
    fn losses(&self, document: &Document, options: &Options) -> Vec<Loss> {
        let _ = options;
        losses_of(self.format(), document)
    }
}
