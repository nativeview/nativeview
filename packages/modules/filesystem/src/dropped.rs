//! Bounded reads of OS drops and in-memory test fixtures.
//!
//! For browser DOM `File`/`Blob`/`ReadableStream` handles on `wasm32`, use
//! `nativeview_filesystem_web::WebDroppedFile`.

#[cfg(not(target_arch = "wasm32"))]
use nativeview_abi::DragFileEntry;
use nativeview_resources::AssetError;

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
        Ok(Self {
            len: reader.limit() as usize,
            source: NativeSource::File(reader),
        })
    }

    /// Reads the remaining stream into one owned buffer. A concurrent truncation
    /// returns only the bytes actually read.
    pub fn bytes(self) -> Result<Vec<u8>, AssetError> {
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

    /// Reads the next chunk directly into caller-owned Rust storage.
    /// Returns zero at EOF or for an empty buffer.
    pub async fn read_chunk(&mut self, out: &mut [u8]) -> Result<usize, AssetError> {
        use std::io::Read;
        self.read(out)
            .map_err(|error| AssetError::Io(error.to_string()))
    }

    /// Reads all remaining bytes into one owned `Vec<u8>`.
    pub async fn read_to_vec(&mut self) -> Result<Vec<u8>, AssetError> {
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
        match &mut self.source {
            #[cfg(not(target_arch = "wasm32"))]
            NativeSource::File(reader) => reader.read(buf),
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
        assert_eq!(validate_native_drop_path(r"C:\Users\alice\report.pdf", true), Ok(()));
    }
}
