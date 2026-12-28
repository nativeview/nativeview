//! Sandboxed browser `File`/`Blob`/`ReadableStream` reader for trusted external drop events.

use nativeview_abi::{DragFileEntry, DragFileHandle};
use nativeview_resources::AssetError;

/// A retained browser `File` / `Blob` from a trusted external drop event.
///
/// Resolve handles inside the drop callback before the surface evicts them.
/// Browser reads stay inside the original `ArrayBuffer` until the caller copies a slice.
#[derive(Debug)]
pub struct WebDroppedFile {
    blob: web_sys::Blob,
    cursor: usize,
    len: usize,
}

impl WebDroppedFile {
    /// Size at resolve time, independent of untrusted drag metadata.
    pub fn len(&self) -> usize { self.len }

    /// Whether the resolved file is empty.
    pub fn is_empty(&self) -> bool { self.len == 0 }

    /// Remaining unread byte count under the open-time cap.
    pub fn remaining(&self) -> usize { self.len.saturating_sub(self.cursor) }

    /// Wraps an owned in-memory buffer as a browser `Blob` for deterministic `wasm32` tests.
    pub fn from_bytes(bytes: Vec<u8>, max_bytes: usize) -> Result<Self, AssetError> {
        let len = bytes.len();
        if len > max_bytes {
            return Err(AssetError::TooLarge { size: len, limit: max_bytes });
        }
        let view = js_sys::Uint8Array::from(bytes.as_slice());
        let parts = js_sys::Array::of1(&view);
        let blob = web_sys::Blob::new_with_u8_array_sequence(&parts)
            .map_err(|_| AssetError::Io("Failed to create browser Blob".into()))?;
        Ok(Self { blob, cursor: 0, len })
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
            return Err(AssetError::TooLarge { size: size as usize, limit: max_bytes });
        }
        Ok(Self { blob: file.into(), cursor: 0, len: size as usize })
    }

    /// Reads the next chunk into caller-owned Rust memory, returning zero at EOF.
    pub async fn read_chunk(&mut self, out: &mut [u8]) -> Result<usize, AssetError> {
        let count = out.len().min(self.remaining());
        if count == 0 {
            return Ok(0);
        }
        let end = self.cursor + count;
        let slice = self
            .blob
            .slice_with_f64_and_f64(self.cursor as f64, end as f64)
            .map_err(|_| AssetError::Io("File slice failed".into()))?;
        let buffer = slice.array_buffer().await.map_err(|_| AssetError::Io("File read failed".into()))?;
        let view = js_sys::Uint8Array::new(&buffer);
        if view.length() as usize != count {
            return Err(AssetError::Io("Short browser file read".into()));
        }
        view.copy_to(&mut out[..count]);
        self.cursor = end;
        Ok(count)
    }

    /// Reads all remaining bytes into one owned `Vec<u8>`.
    pub async fn read_to_vec(&mut self) -> Result<Vec<u8>, AssetError> {
        let remaining = self.remaining();
        if remaining == 0 {
            return Ok(Vec::new());
        }
        let slice = self
            .blob
            .slice_with_f64_and_f64(self.cursor as f64, self.len as f64)
            .map_err(|_| AssetError::Io("File slice failed".into()))?;
        let buffer = slice.array_buffer().await.map_err(|_| AssetError::Io("File read failed".into()))?;
        let view = js_sys::Uint8Array::new(&buffer);
        let size = view.byte_length() as usize;
        if size > remaining {
            return Err(AssetError::TooLarge { size, limit: remaining });
        }
        let mut out = vec![0u8; size];
        view.copy_to(&mut out);
        self.cursor = self.len;
        Ok(out)
    }

    /// Independent browser-native stream bounded to the open-time byte length.
    pub fn stream(&self) -> Result<web_sys::ReadableStream, AssetError> {
        let slice = self
            .blob
            .slice_with_f64_and_f64(0.0, self.len as f64)
            .map_err(|_| AssetError::Io("File slice failed".into()))?;
        Ok(slice.stream())
    }

    /// Zero-copy `Uint8Array` view of the whole browser file, independent of the chunk cursor.
    pub async fn bytes(&self) -> Result<js_sys::Uint8Array, AssetError> {
        let buffer = self
            .blob
            .slice_with_f64_and_f64(0.0, self.len as f64)
            .map_err(|_| AssetError::Io("File slice failed".into()))?
            .array_buffer()
            .await
            .map_err(|_| AssetError::Io("File read failed".into()))?;
        let view = js_sys::Uint8Array::new(&buffer);
        let size = view.byte_length() as usize;
        if size > self.len {
            return Err(AssetError::TooLarge { size, limit: self.len });
        }
        Ok(view)
    }
}
