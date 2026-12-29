//! Sandboxed browser `File`/`Blob`/`ReadableStream` reader for trusted external drop events.

use std::future::Future;

use nativeview_abi::{DragFileEntry, DragFileHandle};
use nativeview_filesystem::{AsyncDroppedRead, DroppedFileCancelToken, DroppedFileStream};
use nativeview_resources::AssetError;

const CANCELLED_MSG: &str = "dropped file read cancelled";

/// A retained browser `File` / `Blob` from a trusted external drop event.
///
/// Resolve handles inside the drop callback before the surface evicts them.
/// Browser reads stay inside the original `ArrayBuffer` until the caller copies a slice.
#[derive(Debug)]
pub struct WebDroppedFile {
    blob: web_sys::Blob,
    cursor: usize,
    len: usize,
    name: Option<String>,
    mime_type: Option<String>,
    cancel_token: Option<DroppedFileCancelToken>,
    cancelled: bool,
}

impl WebDroppedFile {
    /// Size at resolve time, independent of untrusted drag metadata.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether the resolved file is empty.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Remaining unread byte count under the open-time cap.
    pub fn remaining(&self) -> usize {
        self.len.saturating_sub(self.cursor)
    }

    /// Bytes already consumed from this dropped file.
    #[inline]
    #[must_use]
    pub fn bytes_read(&self) -> usize {
        self.cursor.min(self.len)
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
        self.cancel_token = Some(token);
        self
    }

    /// Borrows the attached [`DroppedFileCancelToken`], if any.
    #[inline]
    #[must_use]
    pub fn cancel_token(&self) -> Option<&DroppedFileCancelToken> {
        self.cancel_token.as_ref()
    }

    /// Cancels further reads on this file (and signals any attached [`DroppedFileCancelToken`]).
    pub fn cancel(&mut self) {
        self.cancelled = true;
        if let Some(tok) = &self.cancel_token {
            tok.cancel();
        }
    }

    /// Returns `true` when cancelled directly or via its attached [`DroppedFileCancelToken`].
    #[inline]
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled
            || self
                .cancel_token
                .as_ref()
                .is_some_and(DroppedFileCancelToken::is_cancelled)
    }

    fn check_cancelled(&self) -> Result<(), AssetError> {
        if self.is_cancelled() {
            Err(AssetError::Io(CANCELLED_MSG.into()))
        } else {
            Ok(())
        }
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

    /// Wraps an owned in-memory buffer as a browser `Blob` for deterministic `wasm32` tests.
    pub fn from_bytes(bytes: Vec<u8>, max_bytes: usize) -> Result<Self, AssetError> {
        let len = bytes.len();
        if len > max_bytes {
            return Err(AssetError::TooLarge {
                size: len,
                limit: max_bytes,
            });
        }
        let view = js_sys::Uint8Array::from(bytes.as_slice());
        let parts = js_sys::Array::of1(&view);
        let blob = web_sys::Blob::new_with_u8_array_sequence(&parts)
            .map_err(|_| AssetError::Io("Failed to create browser Blob".into()))?;
        Ok(Self {
            blob,
            cursor: 0,
            len,
            name: None,
            mime_type: None,
            cancel_token: None,
            cancelled: false,
        })
    }

    /// Retains a sandboxed `File` without reading or copying its contents.
    pub fn resolve(
        entry: &DragFileEntry,
        max_bytes: usize,
        lookup: impl FnOnce(DragFileHandle) -> Option<web_sys::File>,
    ) -> Result<Self, AssetError> {
        if !entry.handle_id.is_valid() || entry.path.is_some() {
            return Err(AssetError::Unsupported);
        }
        let file = lookup(entry.handle_id).ok_or(AssetError::NotFound)?;
        let size = file.size();
        if !size.is_finite() || size < 0.0 || size.fract() != 0.0 {
            return Err(AssetError::Io("Invalid browser file size".into()));
        }
        if size > max_bytes as f64 {
            return Err(AssetError::TooLarge {
                size: size as usize,
                limit: max_bytes,
            });
        }
        let name = (!entry.name.trim().is_empty())
            .then(|| entry.name.clone())
            .or_else(|| {
                let n = file.name();
                (!n.trim().is_empty()).then_some(n)
            });
        let mime_type = (!entry.mime.trim().is_empty())
            .then(|| entry.mime.clone())
            .or_else(|| {
                let t = file.type_();
                (!t.trim().is_empty()).then_some(t)
            });
        Ok(Self {
            blob: file.into(),
            cursor: 0,
            len: size as usize,
            name,
            mime_type,
            cancel_token: None,
            cancelled: false,
        })
    }

    /// Reads the next chunk into caller-owned Rust memory, returning zero at EOF.
    pub async fn read_chunk(&mut self, out: &mut [u8]) -> Result<usize, AssetError> {
        self.check_cancelled()?;
        let count = out.len().min(self.remaining());
        if count == 0 {
            return Ok(0);
        }
        let end = self.cursor + count;
        let slice = self
            .blob
            .slice_with_f64_and_f64(self.cursor as f64, end as f64)
            .map_err(|_| AssetError::Io("File slice failed".into()))?;
        let buffer = slice
            .array_buffer()
            .await
            .map_err(|_| AssetError::Io("File read failed".into()))?;
        self.check_cancelled()?;
        let view = js_sys::Uint8Array::new(&buffer);
        let actual = view.length() as usize;
        if actual > count {
            return Err(AssetError::TooLarge {
                size: actual,
                limit: count,
            });
        }
        if actual == 0 {
            self.cursor = self.len;
            return Ok(0);
        }
        view.copy_to(&mut out[..actual]);
        self.cursor += actual;
        if actual < count {
            // Concurrent truncation: clamp remaining length to actual EOF.
            self.len = self.cursor;
        }
        Ok(actual)
    }

    /// Reads all remaining bytes into one owned `Vec<u8>`.
    pub async fn read_to_vec(&mut self) -> Result<Vec<u8>, AssetError> {
        self.check_cancelled()?;
        let remaining = self.remaining();
        if remaining == 0 {
            return Ok(Vec::new());
        }
        let slice = self
            .blob
            .slice_with_f64_and_f64(self.cursor as f64, self.len as f64)
            .map_err(|_| AssetError::Io("File slice failed".into()))?;
        let buffer = slice
            .array_buffer()
            .await
            .map_err(|_| AssetError::Io("File read failed".into()))?;
        self.check_cancelled()?;
        let view = js_sys::Uint8Array::new(&buffer);
        let size = view.byte_length() as usize;
        if size > remaining {
            return Err(AssetError::TooLarge {
                size,
                limit: remaining,
            });
        }
        let mut out = vec![0u8; size];
        view.copy_to(&mut out);
        self.cursor += size;
        if size < remaining {
            self.len = self.cursor;
        }
        Ok(out)
    }

    /// Independent browser-native stream bounded to the open-time byte length.
    pub fn stream(&self) -> Result<web_sys::ReadableStream, AssetError> {
        self.check_cancelled()?;
        let slice = self
            .blob
            .slice_with_f64_and_f64(0.0, self.len as f64)
            .map_err(|_| AssetError::Io("File slice failed".into()))?;
        Ok(slice.stream())
    }

    /// Zero-copy `Uint8Array` view of the whole browser file, independent of the chunk cursor.
    pub async fn bytes(&self) -> Result<js_sys::Uint8Array, AssetError> {
        self.check_cancelled()?;
        let buffer = self
            .blob
            .slice_with_f64_and_f64(0.0, self.len as f64)
            .map_err(|_| AssetError::Io("File slice failed".into()))?
            .array_buffer()
            .await
            .map_err(|_| AssetError::Io("File read failed".into()))?;
        self.check_cancelled()?;
        let view = js_sys::Uint8Array::new(&buffer);
        let size = view.byte_length() as usize;
        if size > self.len {
            return Err(AssetError::TooLarge {
                size,
                limit: self.len,
            });
        }
        Ok(view)
    }
}

impl AsyncDroppedRead for WebDroppedFile {
    #[inline]
    fn total_len(&self) -> usize {
        self.len()
    }

    #[inline]
    fn remaining(&self) -> usize {
        WebDroppedFile::remaining(self)
    }

    #[inline]
    fn is_cancelled(&self) -> bool {
        WebDroppedFile::is_cancelled(self)
    }

    #[inline]
    fn cancel(&mut self) {
        WebDroppedFile::cancel(self);
    }

    fn read_chunk_into(
        &mut self,
        out: &mut [u8],
    ) -> impl Future<Output = Result<usize, AssetError>> {
        self.read_chunk(out)
    }
}
