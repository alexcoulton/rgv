//! One way of opening a text track, shared by every text format.
//!
//! A text track may be a file or an HTTP(S) URL, and may be gzip- or bgzip-compressed. Whether
//! it is compressed is decided from its first bytes, not its name, so a compressed file with an
//! unusual suffix and a plain file named `.gz` both open.

use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use flate2::read::MultiGzDecoder;

use super::TrackError;

/// Largest remote text track which is downloaded whole.
pub(super) const MAX_REMOTE_TEXT_TRACK_BYTES: usize = 256 * 1024 * 1024;

/// Where downloaded remote text tracks are kept. `RGV_REMOTE_TRACK_CACHE_DIR` overrides the
/// default under the system temporary directory.
pub(super) fn remote_text_track_directory() -> PathBuf {
    std::env::var_os("RGV_REMOTE_TRACK_CACHE_DIR").map_or_else(
        || std::env::temp_dir().join("rgv-remote-tracks"),
        PathBuf::from,
    )
}

pub(super) fn is_remote_location(location: &str) -> bool {
    location.starts_with("http://") || location.starts_with("https://")
}

/// The file name of a path or URL, without a URL's query and fragment.
pub(super) fn location_file_name(location: &str) -> &str {
    let path = location.split(['?', '#']).next().unwrap_or(location);
    path.rsplit('/').next().unwrap_or(path)
}

/// A local file holding the text of `path`. A file is returned as it is; a URL is downloaded
/// (up to 256 MiB) into the remote track cache. The server is asked first so that an updated
/// file is seen, and the previous copy is used when the server cannot be reached.
pub(super) fn local_text_file(
    path: &Path,
    remote: &crate::HttpRangeConfig,
) -> Result<PathBuf, TrackError> {
    local_file_bounded(path, remote, MAX_REMOTE_TEXT_TRACK_BYTES)
}

/// As [`local_text_file`], refusing a URL whose content is larger than `maximum_bytes`.
pub(super) fn local_file_bounded(
    path: &Path,
    remote: &crate::HttpRangeConfig,
    maximum_bytes: usize,
) -> Result<PathBuf, TrackError> {
    let location = path.to_string_lossy();
    if !is_remote_location(&location) {
        return Ok(path.to_path_buf());
    }
    let name = location_file_name(&location);
    crate::igv_genome::local_copy(
        &location,
        name,
        &remote_text_track_directory(),
        remote,
        maximum_bytes,
        crate::igv_genome::Freshness::PreferNetwork,
    )
    .map_err(|error| {
        TrackError::Io(std::io::Error::other(format!(
            "could not download {name}: {error}"
        )))
    })
}

/// Opens the text of a file or URL for sequential reading, decompressing gzip or bgzip.
pub(crate) fn open_text(
    path: impl AsRef<Path>,
    remote: &crate::HttpRangeConfig,
) -> Result<Box<dyn BufRead + Send>, TrackError> {
    let local = local_text_file(path.as_ref(), remote)?;
    Ok(decompressed(BufReader::new(File::open(local)?))?)
}

/// `reader`, decompressed if it starts with the gzip signature.
pub(crate) fn decompressed<R: BufRead + Send + 'static>(
    mut reader: R,
) -> std::io::Result<Box<dyn BufRead + Send>> {
    let gzip = reader.fill_buf()?.starts_with(&[0x1f, 0x8b]);
    Ok(if gzip {
        Box::new(BufReader::new(MultiGzDecoder::new(reader)))
    } else {
        Box::new(reader)
    })
}

/// The first `limit` bytes of the text of a local file, decompressed, for recognising a format
/// from its content.
pub fn read_text_head(path: impl AsRef<Path>, limit: usize) -> std::io::Result<Vec<u8>> {
    let mut head = Vec::new();
    decompressed(BufReader::new(File::open(path)?))?
        .take(limit as u64)
        .read_to_end(&mut head)?;
    Ok(head)
}
