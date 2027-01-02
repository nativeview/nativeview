//! Bounded byte and chunked-stream reads for OS drops and in-memory test fixtures.
//!
//! For browser DOM `File`/`Blob`/`ReadableStream` handles on `wasm32`, use
//! `nativeview_filesystem_web::WebDroppedFile`. Both [`DroppedFile`] and `WebDroppedFile`
//! implement [`AsyncDroppedRead`] and stream through [`DroppedFileStream`] with a single reusable
//! bounded buffer and cooperative cancellation ([`DroppedFileCancelToken`]).

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(target_arch = "wasm32"))]
use nativeview_abi::DragFileEntry;
use nativeview_resources::AssetError;

/// Default chunk size (64 KiB) for [`DroppedFileStream`] bounded streaming.
pub const DEFAULT_DROPPED_CHUNK_SIZE: usize = 64 * 1024;

const CANCELLED_MSG: &str = "dropped file read cancelled";

/// Cooperative cancellation token shared between a UI caller and an in-flight dropped-file read
/// or [`DroppedFileStream`].
#[derive(Clone, Debug, Default)]
pub struct DroppedFileCancelToken(Arc<AtomicBool>);

impl DroppedFileCancelToken {
    /// Creates an active (non-cancelled) cancellation token.
    #[must_use]
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }

    /// Signals cancellation; subsequent chunk or whole-file reads fail immediately without I/O.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Returns `true` once [`Self::cancel`] has been called.
    #[inline]
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Whether the reading of a dropped file was called off: by the file itself or by its attached
/// [`DroppedFileCancelToken`].
#[derive(Debug, Default)]
pub struct DroppedReadCancellation {
    token: Option<DroppedFileCancelToken>,
    cancelled: bool,
}

impl DroppedReadCancellation {
    /// Reading stops as well once `token` is cancelled.
    pub fn attach(&mut self, token: DroppedFileCancelToken) {
        self.token = Some(token);
    }

    /// The attached token, if any.
    #[must_use]
    pub fn token(&self) -> Option<&DroppedFileCancelToken> {
        self.token.as_ref()
    }

    /// Calls the reading off, and with it everything else that holds the attached token.
    pub fn cancel(&mut self) {
        self.cancelled = true;
        if let Some(token) = &self.token {
            token.cancel();
        }
    }

    /// Returns `true` once [`Self::cancel`] was called here or on the attached token.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled || self.token.as_ref().is_some_and(DroppedFileCancelToken::is_cancelled)
    }

    /// An error once the reading was called off.
    pub fn check(&self) -> Result<(), AssetError> {
        if self.is_cancelled() { Err(AssetError::Io(CANCELLED_MSG.into())) } else { Ok(()) }
    }
}

/// Cross-platform async chunk reader implemented by native [`DroppedFile`] and browser
/// `WebDroppedFile` so application streaming code runs identically on desktop, mobile, headless
/// tests, and Web `wasm32`.
pub trait AsyncDroppedRead {
    /// Total file byte length captured at open/resolve time.
    fn total_len(&self) -> usize;

    /// Remaining unread byte count under the open-time cap.
    fn remaining(&self) -> usize;

    /// Returns `true` if this reader or its attached [`DroppedFileCancelToken`] was cancelled.
    fn is_cancelled(&self) -> bool;

    /// Cancels further reads on this reader (and its attached token, if any).
    fn cancel(&mut self);

    /// Reads the next chunk directly into caller-owned `out` storage; returns `Ok(0)` at EOF.
    fn read_chunk_into(
        &mut self,
        out: &mut [u8],
    ) -> impl Future<Output = Result<usize, AssetError>>;
}

/// Bounded-buffer chunked stream over any [`AsyncDroppedRead`] (desktop [`DroppedFile`] or
/// browser `WebDroppedFile`).
///
/// Allocates one reusable buffer sized `min(chunk_size, max(remaining, 1))` up front so steady-
/// state [`Self::next_chunk`] and [`Self::next_chunk_sync`] calls perform zero heap allocations
/// per chunk.
#[derive(Debug)]
pub struct DroppedFileStream<R> {
    reader: R,
    buf: Vec<u8>,
}

impl<R: AsyncDroppedRead> DroppedFileStream<R> {
    /// Creates a bounded stream over `reader`, clamping `chunk_size` to at least `1` byte and
    /// capping the buffer to `reader.remaining().max(1)` so tiny files never over-allocate.
    #[must_use]
    pub fn new(reader: R, chunk_size: usize) -> Self {
        let cap = chunk_size.max(1).min(reader.remaining().max(1));
        Self {
            reader,
            buf: vec![0u8; cap],
        }
    }

    /// Allocated reusable chunk buffer capacity in bytes.
    #[inline]
    #[must_use]
    pub fn chunk_size(&self) -> usize {
        self.buf.len()
    }

    /// Total file size captured at open/resolve time.
    #[inline]
    #[must_use]
    pub fn total_len(&self) -> usize {
        self.reader.total_len()
    }

    /// Remaining unread bytes under the open-time cap.
    #[inline]
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.reader.remaining()
    }

    /// Total bytes already consumed from this stream.
    #[inline]
    #[must_use]
    pub fn bytes_read(&self) -> usize {
        self.reader.total_len().saturating_sub(self.reader.remaining())
    }

    /// Whether the underlying reader or its cancellation token has been cancelled.
    #[inline]
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.reader.is_cancelled()
    }

    /// Cancels further reads on this stream.
    pub fn cancel(&mut self) {
        self.reader.cancel();
    }

    /// Unwraps and returns the underlying reader.
    #[must_use]
    pub fn into_inner(self) -> R {
        self.reader
    }

    /// Reads the next chunk into the reusable buffer and borrows it (`Ok(None)` at EOF).
    /// Performs zero heap allocations in steady state.
    pub async fn next_chunk(&mut self) -> Result<Option<&[u8]>, AssetError> {
        if self.reader.is_cancelled() {
            return Err(AssetError::Io(CANCELLED_MSG.into()));
        }
        let n = self.reader.read_chunk_into(&mut self.buf).await?;
        if n == 0 {
            Ok(None)
        } else {
            Ok(Some(&self.buf[..n]))
        }
    }

    /// Drains all remaining chunks into one owned `Vec<u8>`.
    pub async fn collect_bytes(mut self) -> Result<Vec<u8>, AssetError> {
        if self.reader.is_cancelled() {
            return Err(AssetError::Io(CANCELLED_MSG.into()));
        }
        let mut out = Vec::with_capacity(self.reader.remaining());
        while let Some(chunk) = self.next_chunk().await? {
            out.extend_from_slice(chunk);
        }
        Ok(out)
    }
}

impl<R: AsyncDroppedRead + std::io::Read> DroppedFileStream<R> {
    /// Synchronous zero-allocation chunked read for native/in-memory readers (`Ok(None)` at EOF).
    /// Retries `EINTR` (`ErrorKind::Interrupted`) while not cancelled.
    pub fn next_chunk_sync(&mut self) -> Result<Option<&[u8]>, AssetError> {
        loop {
            if self.reader.is_cancelled() {
                return Err(AssetError::Io(CANCELLED_MSG.into()));
            }
            match self.reader.read(&mut self.buf) {
                Ok(0) => return Ok(None),
                Ok(n) => return Ok(Some(&self.buf[..n])),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted && !self.reader.is_cancelled() => {
                    continue;
                }
                Err(e) => return Err(AssetError::Io(e.to_string())),
            }
        }
    }
}

#[derive(Debug)]
enum NativeSource {
    #[cfg(not(target_arch = "wasm32"))]
    File(std::io::Take<std::fs::File>),
    Memory(std::io::Cursor<Vec<u8>>),
}

/// A retained file from a trusted external drop event. Never use an internal
/// drag payload or a network-supplied path as authorization to open a file.
///
/// On desktop, open and read on a worker thread. On Web, use
/// `nativeview_filesystem_web::WebDroppedFile::resolve` to retain browser handles
/// before the surface evicts them. Headless tests can construct a bounded
/// in-memory mock with [`Self::from_bytes`].
#[derive(Debug)]
pub struct DroppedFile {
    source: NativeSource,
    len: usize,
    name: Option<String>,
    mime_type: Option<String>,
    cancellation: DroppedReadCancellation,
}

impl DroppedFile {
    /// Size at open time, independent of untrusted drag metadata.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether the opened file is empty.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Remaining unread byte count under the open-time cap.
    pub fn remaining(&self) -> usize {
        match &self.source {
            #[cfg(not(target_arch = "wasm32"))]
            NativeSource::File(reader) => reader.limit() as usize,
            NativeSource::Memory(cursor) => {
                let total = cursor.get_ref().len();
                let pos = usize::try_from(cursor.position()).unwrap_or(total).min(total);
                total - pos
            }
        }
    }

    /// Bytes already consumed from this dropped file.
    #[inline]
    #[must_use]
    pub fn bytes_read(&self) -> usize {
        self.len.saturating_sub(self.remaining())
    }

    /// Display filename from the originating drop metadata, if present.
    #[inline]
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// MIME type from the originating drop metadata, if present.
    #[inline]
    #[must_use]
    pub fn mime_type(&self) -> Option<&str> {
        self.mime_type.as_deref()
    }

    /// Attaches a cooperative [`DroppedFileCancelToken`] that aborts subsequent reads cleanly.
    #[must_use]
    pub fn with_cancel_token(mut self, token: DroppedFileCancelToken) -> Self {
        self.cancellation.attach(token);
        self
    }

    /// Borrows the attached [`DroppedFileCancelToken`], if any.
    #[inline]
    #[must_use]
    pub fn cancel_token(&self) -> Option<&DroppedFileCancelToken> {
        self.cancellation.token()
    }

    /// Cancels further reads on this file (and signals any attached [`DroppedFileCancelToken`]).
    pub fn cancel(&mut self) {
        self.cancellation.cancel();
    }

    /// Returns `true` when cancelled directly or via its attached [`DroppedFileCancelToken`].
    #[inline]
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    /// Wraps this dropped file in a bounded zero-allocation [`DroppedFileStream`].
    #[must_use]
    pub fn into_stream(self, chunk_size: usize) -> DroppedFileStream<Self> {
        DroppedFileStream::new(self, chunk_size)
    }

    /// Convenience alias for [`Self::into_stream`].
    #[must_use]
    pub fn chunks(self, chunk_size: usize) -> DroppedFileStream<Self> {
        self.into_stream(chunk_size)
    }

    /// Wraps an owned in-memory buffer for deterministic headless tests without disk I/O,
    /// enforcing the same `max_bytes` cap as native and browser opens.
    pub fn from_bytes(bytes: Vec<u8>, max_bytes: usize) -> Result<Self, AssetError> {
        let len = bytes.len();
        if len > max_bytes {
            return Err(AssetError::TooLarge {
                size: len,
                limit: max_bytes,
            });
        }
        Ok(Self {
            source: NativeSource::Memory(std::io::Cursor::new(bytes)),
            len,
            name: None,
            mime_type: None,
            cancellation: DroppedReadCancellation::default(),
        })
    }

    /// Opens an absolute native drop path, rejecting handles, remote/device paths, and special files.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(entry: &DragFileEntry, max_bytes: usize) -> Result<Self, AssetError> {
        if entry.handle_id.is_valid() {
            return Err(AssetError::Unsupported);
        }
        let raw = entry.path.as_deref().ok_or(AssetError::NotFound)?;
        validate_native_drop_path(raw, cfg!(windows))?;
        let reader = nativeview_resources::open_bounded_file(std::path::Path::new(raw), max_bytes)?;
        let name = (!entry.name.trim().is_empty()).then(|| entry.name.clone());
        let mime_type = (!entry.mime.trim().is_empty()).then(|| entry.mime.clone());
        Ok(Self {
            len: reader.limit() as usize,
            source: NativeSource::File(reader),
            name,
            mime_type,
            cancellation: DroppedReadCancellation::default(),
        })
    }

    /// Reads the remaining stream into one owned buffer. A concurrent truncation
    /// returns only the bytes actually read.
    pub fn bytes(self) -> Result<Vec<u8>, AssetError> {
        self.cancellation.check()?;
        #[cfg(not(target_arch = "wasm32"))]
        use std::io::Read;
        match self.source {
            #[cfg(not(target_arch = "wasm32"))]
            NativeSource::File(mut reader) => {
                let mut bytes = Vec::with_capacity(reader.limit() as usize);
                reader
                    .read_to_end(&mut bytes)
                    .map_err(|e| AssetError::Io(e.to_string()))?;
                Ok(bytes)
            }
            NativeSource::Memory(cursor) => {
                let pos = cursor.position();
                let mut buf = cursor.into_inner();
                let offset = usize::try_from(pos).unwrap_or(buf.len()).min(buf.len());
                if offset == 0 {
                    Ok(buf)
                } else {
                    Ok(buf.split_off(offset))
                }
            }
        }
    }

    /// Reads the next chunk directly into caller-owned Rust storage, retrying `EINTR` while not
    /// cancelled. Returns zero at EOF or for an empty buffer.
    pub async fn read_chunk(&mut self, out: &mut [u8]) -> Result<usize, AssetError> {
        use std::io::Read;
        loop {
            self.cancellation.check()?;
            match self.read(out) {
                Ok(n) => return Ok(n),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted && !self.is_cancelled() => {
                    continue;
                }
                Err(error) => return Err(AssetError::Io(error.to_string())),
            }
        }
    }

    /// Reads all remaining bytes into one owned `Vec<u8>`.
    pub async fn read_to_vec(&mut self) -> Result<Vec<u8>, AssetError> {
        self.cancellation.check()?;
        #[cfg(not(target_arch = "wasm32"))]
        use std::io::Read;
        match &mut self.source {
            #[cfg(not(target_arch = "wasm32"))]
            NativeSource::File(reader) => {
                let mut bytes = Vec::with_capacity(reader.limit() as usize);
                reader
                    .read_to_end(&mut bytes)
                    .map_err(|e| AssetError::Io(e.to_string()))?;
                Ok(bytes)
            }
            NativeSource::Memory(cursor) => {
                let total = cursor.get_ref().len();
                let offset = usize::try_from(cursor.position())
                    .unwrap_or(total)
                    .min(total);
                let out = if offset == 0 {
                    std::mem::take(cursor.get_mut())
                } else {
                    cursor.get_ref()[offset..].to_vec()
                };
                cursor.set_position(cursor.get_ref().len() as u64);
                Ok(out)
            }
        }
    }
}

impl AsyncDroppedRead for DroppedFile {
    #[inline]
    fn total_len(&self) -> usize {
        self.len()
    }

    #[inline]
    fn remaining(&self) -> usize {
        DroppedFile::remaining(self)
    }

    #[inline]
    fn is_cancelled(&self) -> bool {
        DroppedFile::is_cancelled(self)
    }

    #[inline]
    fn cancel(&mut self) {
        DroppedFile::cancel(self);
    }

    fn read_chunk_into(
        &mut self,
        out: &mut [u8],
    ) -> impl Future<Output = Result<usize, AssetError>> {
        self.read_chunk(out)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn validate_native_drop_path(raw: &str, windows: bool) -> Result<(), AssetError> {
    if raw.is_empty()
        || raw.contains('\0')
        || raw.starts_with("//")
        || raw.starts_with("\\\\")
        || raw.split(['/', '\\']).any(|seg| seg == "..")
    {
        return Err(AssetError::PathTraversal);
    }
    if windows {
        let bytes = raw.as_bytes();
        let has_drive = matches!(bytes, [d, b':', b'/' | b'\\', ..] if d.is_ascii_alphabetic());
        if !has_drive {
            return Err(AssetError::PathTraversal);
        }
        if raw[3..]
            .split(['/', '\\'])
            .any(|seg| !seg.is_empty() && nativeview_resources::is_windows_device_name(seg))
        {
            return Err(AssetError::PathTraversal);
        }
    } else if !std::path::Path::new(raw).is_absolute() {
        return Err(AssetError::PathTraversal);
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Path, Prefix};
        let path = Path::new(raw);
        if !matches!(
            path.components().next(),
            Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_))
        ) || path.components().any(|c| match c {
            Component::ParentDir => true,
            Component::Normal(s) => s
                .to_str()
                .is_none_or(nativeview_resources::is_windows_device_name),
            _ => false,
        }) {
            return Err(AssetError::PathTraversal);
        }
    }
    Ok(())
}

impl std::io::Read for DroppedFile {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.is_cancelled() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                CANCELLED_MSG,
            ));
        }
        match &mut self.source {
            #[cfg(not(target_arch = "wasm32"))]
            NativeSource::File(reader) => {
                let n = reader.read(buf)?;
                if n == 0 && !buf.is_empty() {
                    // Concurrent truncation reached EOF early: clamp `remaining()` to 0 to match Web.
                    reader.set_limit(0);
                }
                Ok(n)
            }
            NativeSource::Memory(cursor) => cursor.read(buf),
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn windows_drop_path_validator_rejects_devices_unc_and_traversal() {
        for bad in [
            "",
            "/../etc/passwd",
            "C:\\dir\\CON",
            "C:\\dir\\COM0.txt",
            "C:\\dir\\LPT¹.log",
            "C:\\dir\\a\0b.txt",
            r"\\server\share\file",
            r"\\.\COM1",
            r"\\?\C:\file",
            "C:\\dir\\..\\secret",
        ] {
            assert_eq!(
                validate_native_drop_path(bad, true),
                Err(AssetError::PathTraversal),
                "{bad}"
            );
        }
        assert_eq!(validate_native_drop_path(r"C:\Files\alice\report.pdf", true), Ok(()));
    }
}
