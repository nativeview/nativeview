//! Native filesystem reads shared by every file-backed [`AssetSource`]: bounded regular-file reads,
//! symlink-safe containment under a root directory, and the `file://` source.

use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use nativeview_store::strip_prefix_ascii_ci;

use super::path::{decode_relative_asset_path, percent_decode_path};
use super::{AssetError, AssetPayload, AssetSource, DEFAULT_MAX_ASSET_BYTES};

fn io_error(path: &Path, err: &std::io::Error) -> AssetError {
    match err.kind() {
        ErrorKind::NotFound => AssetError::NotFound,
        _ => AssetError::Io(format!("{}: {err}", path.display())),
    }
}

/// Reads the regular file at `path`, rejecting FIFOs, devices, and directories
/// ([`AssetError::NotRegularFile`], which could block a reader forever) and enforcing `max_bytes`
/// both against the metadata length and while reading (a file growing mid-read cannot exceed it).
/// The buffer is sized once from the metadata, so the payload is never copied.
pub fn read_bounded_file(path: &Path, max_bytes: usize) -> Result<AssetPayload, AssetError> {
    // Checked before `open`: opening a FIFO for reading blocks until a writer appears.
    if !std::fs::metadata(path).map_err(|e| io_error(path, &e))?.is_file() {
        return Err(AssetError::NotRegularFile);
    }
    let file = std::fs::File::open(path).map_err(|e| io_error(path, &e))?;
    let meta = file.metadata().map_err(|e| io_error(path, &e))?;
    if !meta.is_file() {
        return Err(AssetError::NotRegularFile);
    }
    let len = usize::try_from(meta.len()).unwrap_or(usize::MAX);
    if len > max_bytes {
        return Err(AssetError::TooLarge { size: len, limit: max_bytes });
    }
    let mut buf = Vec::with_capacity(len);
    file.take(max_bytes as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| io_error(path, &e))?;
    if buf.len() > max_bytes {
        return Err(AssetError::TooLarge { size: buf.len(), limit: max_bytes });
    }
    Ok(AssetPayload::new(buf))
}

/// Reads `<root>/<rel>` where `rel` is a percent-encoded relative asset path, after resolving
/// symlinks on both sides and requiring the target to stay inside `root`
/// ([`AssetError::PathTraversal`] otherwise), so a symlink planted under a user-writable root
/// cannot expose files elsewhere.
pub fn read_contained_file(root: &Path, rel: &str, max_bytes: usize) -> Result<AssetPayload, AssetError> {
    let rel = decode_relative_asset_path(rel)?;
    let root = root.canonicalize().map_err(|e| io_error(root, &e))?;
    let joined = root.join(&rel);
    let target = joined.canonicalize().map_err(|e| io_error(&joined, &e))?;
    if !target.starts_with(&root) {
        return Err(AssetError::PathTraversal);
    }
    read_bounded_file(&target, max_bytes)
}

/// Local `file://` [`AssetSource`]: `file:///abs/path` or `file://localhost/abs/path` (any other
/// authority is rejected rather than resolved relative to the working directory), strict
/// percent-decoding, and bounded regular-file reads.
#[derive(Debug, Clone, Copy)]
pub struct FileAssetSource {
    max_bytes: usize,
}

impl Default for FileAssetSource {
    fn default() -> Self {
        Self::new()
    }
}

impl FileAssetSource {
    /// Creates a [`FileAssetSource`] capped at [`DEFAULT_MAX_ASSET_BYTES`].
    #[inline]
    pub const fn new() -> Self {
        Self::with_max_bytes(DEFAULT_MAX_ASSET_BYTES)
    }

    #[inline]
    pub const fn with_max_bytes(max_bytes: usize) -> Self {
        Self { max_bytes }
    }

    #[inline]
    pub const fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    /// Parses a `file://` URI into a local path, or `None` when `uri` is not a `file://` URI.
    pub fn resolve_path(uri: &str) -> Option<Result<PathBuf, AssetError>> {
        let rest = strip_prefix_ascii_ci(uri.trim(), "file://")?;
        let path = if rest.starts_with('/') {
            rest
        } else {
            match strip_prefix_ascii_ci(rest, "localhost") {
                Some(after) if after.starts_with('/') => after,
                _ => return Some(Err(AssetError::InvalidUri(format!("unsupported file URI authority in '{uri}'")))),
            }
        };
        Some(percent_decode_path(path).map(|decoded| {
            #[cfg(windows)]
            let decoded = match decoded.as_bytes() {
                [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => decoded[1..].to_owned(),
                _ => decoded,
            };
            PathBuf::from(decoded)
        }))
    }
}

impl AssetSource for FileAssetSource {
    fn name(&self) -> &'static str {
        "file"
    }

    fn can_load(&self, uri: &str) -> bool {
        strip_prefix_ascii_ci(uri.trim(), "file://").is_some()
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        Some(Self::resolve_path(uri)?.and_then(|path| read_bounded_file(&path, self.max_bytes)))
    }
}
