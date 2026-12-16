//! Apple `0xD1561A71` `FileArchive` container writer and reader.
//!
//! Verified on-disk layout of iOS 27 `.chrono-timeline` files:
//! - Bytes `0x00..0x10`: 16-byte zeroed header
//! - Chunks `0..N-1`: each aligned to a 16-byte boundary
//! - Table of contents: `N` × `(offset: u64 LE, length: u64 LE)` at 16-byte alignment
//! - Trailer (8 bytes): `count: u32 LE` + `magic: u32 LE` (`0xD1561A71`)

use std::collections::HashMap;

use nativeview_hash::xxh64;

use crate::error::ChronoError;

/// Little-endian container trailer magic of Apple `.chrono-timeline` `FileArchive` files.
pub const CHRONO_ARCHIVE_MAGIC: u32 = 0xD156_1A71;

const HEADER_BYTES: usize = 16;
const CHUNK_ALIGN: usize = 16;
const TOC_ENTRY_BYTES: usize = 16;
const TRAILER_BYTES: usize = 8;

/// Table-of-contents entry inside a `0xD1561A71` `FileArchive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveEntry {
    pub offset: u64,
    pub length: u64,
}

/// Content-deduplicating writer for Apple `0xD1561A71` `FileArchive` files.
#[derive(Debug, Default, Clone)]
pub struct FileArchiveWriter {
    chunks: Vec<Vec<u8>>,
    dedup: HashMap<(u64, usize), Vec<u32>>,
}

impl FileArchiveWriter {
    /// Creates an empty archive writer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a raw attachment chunk without deduplication and returns its attachment index.
    pub fn push_raw(&mut self, bytes: Vec<u8>) -> u32 {
        let idx = self.chunks.len() as u32;
        self.chunks.push(bytes);
        idx
    }

    /// Appends an attachment chunk, returning an existing index if an identical payload is already stored.
    pub fn push_dedup(&mut self, bytes: Vec<u8>) -> u32 {
        let key = (xxh64(&bytes, 0), bytes.len());
        if let Some(candidates) = self.dedup.get(&key) {
            for &idx in candidates {
                if self.chunks[idx as usize] == bytes {
                    return idx;
                }
            }
        }
        let idx = self.push_raw(bytes);
        self.dedup.entry(key).or_default().push(idx);
        idx
    }

    /// Number of attachments added so far.
    #[inline]
    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    /// Returns `true` if no attachments have been added.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// Finalizes and serializes the complete `0xD1561A71` container.
    pub fn finish(&self) -> Vec<u8> {
        let payload_estimate: usize = self.chunks.iter().map(|c| align_up(c.len(), CHUNK_ALIGN)).sum();
        let total_estimate =
            HEADER_BYTES + payload_estimate + self.chunks.len() * TOC_ENTRY_BYTES + TRAILER_BYTES;
        let mut out = Vec::with_capacity(total_estimate);
        out.extend_from_slice(&[0u8; HEADER_BYTES]);

        let mut toc = Vec::with_capacity(self.chunks.len());
        for chunk in &self.chunks {
            pad_to_align(&mut out, CHUNK_ALIGN);
            let offset = out.len() as u64;
            let length = chunk.len() as u64;
            out.extend_from_slice(chunk);
            toc.push(ArchiveEntry { offset, length });
        }

        pad_to_align(&mut out, CHUNK_ALIGN);
        for entry in &toc {
            out.extend_from_slice(&entry.offset.to_le_bytes());
            out.extend_from_slice(&entry.length.to_le_bytes());
        }
        out.extend_from_slice(&(toc.len() as u32).to_le_bytes());
        out.extend_from_slice(&CHRONO_ARCHIVE_MAGIC.to_le_bytes());
        out
    }
}

/// Zero-copy reader over a parsed `0xD1561A71` `FileArchive` byte slice.
#[derive(Debug, Clone)]
pub struct FileArchiveReader<'a> {
    data: &'a [u8],
    entries: Vec<ArchiveEntry>,
}

impl<'a> FileArchiveReader<'a> {
    /// Parses and validates a `0xD1561A71` `FileArchive` buffer.
    pub fn open(data: &'a [u8]) -> Result<Self, ChronoError> {
        if data.len() < HEADER_BYTES + TRAILER_BYTES {
            return Err(ChronoError::Truncated("file shorter than header + trailer"));
        }
        let trailer_start = data.len() - TRAILER_BYTES;
        let count = u32::from_le_bytes([
            data[trailer_start],
            data[trailer_start + 1],
            data[trailer_start + 2],
            data[trailer_start + 3],
        ]) as usize;
        let magic = u32::from_le_bytes([
            data[trailer_start + 4],
            data[trailer_start + 5],
            data[trailer_start + 6],
            data[trailer_start + 7],
        ]);
        if magic != CHRONO_ARCHIVE_MAGIC {
            return Err(ChronoError::InvalidMagic(magic));
        }
        let toc_bytes = count
            .checked_mul(TOC_ENTRY_BYTES)
            .ok_or(ChronoError::Truncated("TOC size overflow"))?;
        if toc_bytes + HEADER_BYTES + TRAILER_BYTES > data.len() {
            return Err(ChronoError::Truncated("TOC exceeds file bounds"));
        }
        let toc_start = trailer_start - toc_bytes;
        let mut entries = Vec::with_capacity(count);
        for index in 0..count {
            let p = toc_start + index * TOC_ENTRY_BYTES;
            let mut off_bytes = [0u8; 8];
            let mut len_bytes = [0u8; 8];
            off_bytes.copy_from_slice(&data[p..p + 8]);
            len_bytes.copy_from_slice(&data[p + 8..p + 16]);
            let offset = u64::from_le_bytes(off_bytes);
            let length = u64::from_le_bytes(len_bytes);
            let end = offset
                .checked_add(length)
                .ok_or(ChronoError::InvalidTocEntry { index, offset, length })?;
            let end_usize = usize::try_from(end)
                .map_err(|_| ChronoError::InvalidTocEntry { index, offset, length })?;
            if offset < (HEADER_BYTES as u64) || end_usize > toc_start {
                return Err(ChronoError::InvalidTocEntry { index, offset, length });
            }
            entries.push(ArchiveEntry { offset, length });
        }
        Ok(Self { data, entries })
    }

    /// Number of attachment chunks in this archive.
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the archive has zero chunks.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the TOC entries.
    #[inline]
    pub fn entries(&self) -> &[ArchiveEntry] {
        &self.entries
    }

    /// Returns the raw bytes for attachment `index`.
    #[inline]
    pub fn chunk(&self, index: usize) -> Option<&'a [u8]> {
        let entry = self.entries.get(index)?;
        let start = entry.offset as usize;
        let end = start + (entry.length as usize);
        self.data.get(start..end)
    }
}

#[inline]
const fn align_up(value: usize, align: usize) -> usize {
    (value + align - 1) & !(align - 1)
}

#[inline]
fn pad_to_align(buf: &mut Vec<u8>, align: usize) {
    let target = align_up(buf.len(), align);
    if target > buf.len() {
        buf.resize(target, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_dedup_chunks() -> Result<(), ChronoError> {
        let mut w = FileArchiveWriter::new();
        let a = w.push_dedup(b"hello".to_vec());
        let b = w.push_dedup(b"world".to_vec());
        let a2 = w.push_dedup(b"hello".to_vec());
        assert_eq!(a, 0);
        assert_eq!(b, 1);
        assert_eq!(a2, 0);

        let bytes = w.finish();
        let reader = FileArchiveReader::open(&bytes)?;
        assert_eq!(reader.len(), 2);
        assert_eq!(reader.chunk(0), Some(b"hello".as_slice()));
        assert_eq!(reader.chunk(1), Some(b"world".as_slice()));
        assert_eq!(reader.entries()[0].offset % 16, 0);
        assert_eq!(reader.entries()[1].offset % 16, 0);
        Ok(())
    }
}
