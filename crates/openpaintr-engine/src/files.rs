//! How documents are read from files, encoded, and written.

use std::{
    fs::File,
    io::{self, BufReader, BufWriter, Write},
    path::Path,
};

use openpaintr_core::{Document, PngCompression, PngDepth};

/// The extension of Paint.NET documents.
pub const PDN_EXT: &str = "pdn";

pub fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
}

/// Reads a Paint.NET document, chosen by the extension, or else a PNG image.
/// The second value tells whether it was a document.
pub fn read_document(path: &Path) -> io::Result<(Document, bool)> {
    let file = BufReader::new(File::open(path)?);
    let pdn = has_extension(path, PDN_EXT);
    let document = if pdn {
        Document::read_pdn(file)?
    } else {
        Document::read_png(file)?
    };
    Ok((document, pdn))
}

/// A format to save in, with its options.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SaveFormat {
    Pdn {
        effort: u32,
    },
    Png {
        depth: PngDepth,
        compression: PngCompression,
    },
}

impl SaveFormat {
    pub fn pdn() -> Self {
        Self::Pdn { effort: 1 }
    }

    pub fn png() -> Self {
        Self::Png {
            depth: PngDepth::Rgba32,
            compression: PngCompression::Balanced,
        }
    }
}

impl SaveFormat {
    /// The bytes of `document` in this format.
    pub fn encode(self, document: &Document) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        match self {
            Self::Pdn { effort } => document.write_pdn_with_effort(&mut bytes, effort)?,
            Self::Png { depth, compression } => {
                document.write_png_with_options(&mut bytes, depth, compression)?;
            }
        }
        Ok(bytes)
    }
}

/// Writes a file of the user's data in one step: it appears complete or not at
/// all. Only its owner may read it.
pub fn atomic_write_bytes(path: &Path, bytes: &[u8], replace: bool) -> io::Result<()> {
    write_through(tempfile::Builder::new(), path, bytes, replace)
}

fn write_through(
    builder: tempfile::Builder,
    path: &Path,
    bytes: &[u8],
    replace: bool,
) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    let parent = parent.unwrap_or(Path::new("."));
    // A missing directory is reported as such, without a temporary file's name.
    std::fs::metadata(parent)?;
    let mut file = builder.tempfile_in(parent)?;
    {
        let mut output = BufWriter::new(file.as_file_mut());
        output.write_all(bytes)?;
        output.flush()?;
    }
    file.as_file().sync_all()?;
    if replace {
        file.persist(path)?;
    } else {
        file.persist_noclobber(path)?;
    }
    Ok(())
}

/// Like [`atomic_write_bytes`] for a new file with the usual permissions, which
/// the user's mask restricts. An existing file is an error and stays as it is.
pub fn create_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        builder.permissions(std::fs::Permissions::from_mode(0o666));
    }
    write_through(builder, path, bytes, false)
}
