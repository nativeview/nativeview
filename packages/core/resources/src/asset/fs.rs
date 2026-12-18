//! Native filesystem reads shared by every file-backed [`AssetSource`]: bounded regular-file reads,
//! symlink-safe containment under a root directory, and the `file://` source.

use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use nativeview_abi::strip_prefix_ignore_ascii_case;

use super::path::{decode_relative_asset_path, percent_decode_path, strip_uri_scheme};
use super::{AssetError, AssetPayload, AssetSource, DEFAULT_MAX_ASSET_BYTES};

fn io_error(path: &Path, err: &std::io::Error) -> AssetError {
    match err.kind() {
        ErrorKind::NotFound => AssetError::NotFound,
        _ => AssetError::Io(format!("{}: {err}", path.display())),
    }
}

/// Opens `path` for reading without ever blocking on a FIFO: on Unix with `O_NONBLOCK` (and
/// `O_NOFOLLOW` when `no_follow`: the final component must not be a symlink), elsewhere after a
/// regular-file check (no FIFOs to block on).
fn open_nonblocking(path: &Path, no_follow: bool) -> Result<std::fs::File, AssetError> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | if no_follow { libc::O_NOFOLLOW } else { 0 });
    }
    #[cfg(not(unix))]
    {
        let meta = if no_follow { std::fs::symlink_metadata(path) } else { std::fs::metadata(path) };
        if !meta.map_err(|e| io_error(path, &e))?.is_file() {
            return Err(AssetError::NotRegularFile);
        }
    }
    options.open(path).map_err(|e| match e.raw_os_error() {
        #[cfg(unix)]
        Some(libc::ELOOP) if no_follow => AssetError::PathTraversal,
        _ => io_error(path, &e),
    })
}

/// Reads the regular file at `path`, rejecting FIFOs, devices, and directories
/// ([`AssetError::NotRegularFile`]; the open never blocks on a FIFO, even one swapped in
/// concurrently) and enforcing `max_bytes` both against the opened file's length and while
/// reading (a file growing mid-read cannot exceed it). The buffer is sized once, so the payload
/// is never copied.
pub fn read_bounded_file(path: &Path, max_bytes: usize) -> Result<AssetPayload, AssetError> {
    read_regular_file(path, max_bytes, false)
}

fn read_regular_file(path: &Path, max_bytes: usize, no_follow: bool) -> Result<AssetPayload, AssetError> {
    let file = open_nonblocking(path, no_follow)?;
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
    // `target` is canonical: a symlink appearing there after the check is refused.
    read_regular_file(&target, max_bytes, true)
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

    /// Creates a [`FileAssetSource`] capped at `max_bytes` per file read.
    #[inline]
    pub const fn with_max_bytes(max_bytes: usize) -> Self {
        Self { max_bytes }
    }

    /// Returns the configured maximum bytes read per file.
    #[inline]
    pub const fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    /// Parses a `file://` URI into a local path for this platform, or `None` when `uri` is not a
    /// `file://` URI.
    pub fn resolve_path(uri: &str) -> Option<Result<PathBuf, AssetError>> {
        Self::resolve_path_for(uri, cfg!(windows)).map(|path| path.map(PathBuf::from))
    }

    /// [`Self::resolve_path`] for Windows (`windows`) or POSIX path rules, as a string (testable on
    /// every host). Windows accepts only a drive-absolute `/X:/...` path after decoding, so neither
    /// `file:////server/share` nor an encoded `\\server` can reach a UNC path (an SMB connection
    /// that leaks credentials); POSIX rejects a leading `//` (implementation-defined).
    pub fn resolve_path_for(uri: &str, windows: bool) -> Option<Result<String, AssetError>> {
        let rest = strip_uri_scheme(uri, "file://")?;
        let path = if rest.starts_with('/') {
            rest
        } else {
            match strip_prefix_ignore_ascii_case(rest, "localhost") {
                Some(after) if after.starts_with('/') => after,
                _ => return Some(Err(AssetError::InvalidUri(format!("unsupported file URI authority in '{uri}'")))),
            }
        };
        Some(percent_decode_path(path).and_then(|decoded| local_path(decoded, windows)))
    }
}

/// The decoded `file://` path (always starting with `/`) as a local path.
fn local_path(decoded: String, windows: bool) -> Result<String, AssetError> {
    let bytes = decoded.as_bytes();
    if windows {
        return match bytes {
            [b'/', drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic() => Ok(decoded[1..].to_owned()),
            _ => Err(AssetError::PathTraversal),
        };
    }
    match bytes {
        [b'/', b'/' | b'\\', ..] => Err(AssetError::PathTraversal),
        _ => Ok(decoded),
    }
}

impl AssetSource for FileAssetSource {
    fn name(&self) -> &'static str {
        "file"
    }

    fn can_load(&self, uri: &str) -> bool {
        strip_uri_scheme(uri, "file://").is_some()
    }

    fn load(&self, uri: &str) -> Option<Result<AssetPayload, AssetError>> {
        Some(Self::resolve_path(uri)?.and_then(|path| read_bounded_file(&path, self.max_bytes)))
    }
}
