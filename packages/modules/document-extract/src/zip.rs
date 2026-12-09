//! Bounded, zero-panic pure-Rust ZIP reader built on `flate2` with strict zip-bomb protection.

use std::io::Read;

use flate2::read::DeflateDecoder;

use crate::error::ExtractError;

const SIG_EOCD: u32 = 0x0605_4b50;
const SIG_CENTRAL_DIR: u32 = 0x0201_4b50;
const SIG_LOCAL_HEADER: u32 = 0x0403_4b50;

const METHOD_STORED: u16 = 0;
const METHOD_DEFLATE: u16 = 8;

/// Maximum number of ZIP central-directory entries accepted in one archive.
const MAX_ZIP_ENTRIES: usize = 4_096;
/// Maximum uncompressed bytes for any single extracted archive entry (16 MiB).
const MAX_SINGLE_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum cumulative uncompressed bytes extracted across one archive (32 MiB).
const MAX_TOTAL_EXTRACTED_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum compression ratio (uncompressed / compressed) enforced once an entry exceeds 64 KiB.
const MAX_COMPRESSION_RATIO: u64 = 100;
/// Threshold below which small legitimate XML entries are exempt from strict ratio checks.
const RATIO_CHECK_MIN_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone)]
pub(crate) struct ZipEntry {
    pub(crate) name: String,
    pub(crate) method: u16,
    pub(crate) compressed_size: u64,
    pub(crate) uncompressed_size: u64,
    pub(crate) local_header_offset: u64,
}

/// Parsed Central Directory index of a ZIP archive.
pub(crate) struct ZipArchive<'a> {
    data: &'a [u8],
    entries: Vec<ZipEntry>,
    total_extracted: u64,
}

impl<'a> ZipArchive<'a> {
    /// Parses the End-of-Central-Directory and Central Directory headers of `data`.
    pub(crate) fn parse(data: &'a [u8]) -> Result<Self, ExtractError> {
        if data.len() < 22 {
            return Err(ExtractError::MalformedArchive(
                "buffer shorter than minimum ZIP EOCD header".into(),
            ));
        }

        let eocd_offset = find_eocd(data)?;
        let total_entries = usize::from(read_u16(data, eocd_offset + 10)?);
        let cd_size = usize::try_from(read_u32(data, eocd_offset + 12)?)
            .map_err(|_| ExtractError::MalformedArchive("central directory size overflow".into()))?;
        let cd_offset = usize::try_from(read_u32(data, eocd_offset + 16)?)
            .map_err(|_| ExtractError::MalformedArchive("central directory offset overflow".into()))?;

        if total_entries > MAX_ZIP_ENTRIES {
            return Err(ExtractError::ZipBomb(format!(
                "archive declares {total_entries} entries (limit {MAX_ZIP_ENTRIES})"
            )));
        }
        let cd_end = cd_offset
            .checked_add(cd_size)
            .ok_or_else(|| ExtractError::MalformedArchive("central directory range overflow".into()))?;
        if cd_end > eocd_offset || cd_end > data.len() {
            return Err(ExtractError::MalformedArchive(
                "central directory extends past EOCD or buffer end".into(),
            ));
        }

        let mut entries = Vec::with_capacity(total_entries.min(256));
        let mut cursor = cd_offset;
        for _ in 0..total_entries {
            if cursor + 46 > cd_end {
                return Err(ExtractError::MalformedArchive(
                    "truncated ZIP central directory header".into(),
                ));
            }
            let sig = read_u32(data, cursor)?;
            if sig != SIG_CENTRAL_DIR {
                return Err(ExtractError::MalformedArchive(
                    "invalid ZIP central directory entry signature".into(),
                ));
            }
            let method = read_u16(data, cursor + 10)?;
            let compressed_size = u64::from(read_u32(data, cursor + 20)?);
            let uncompressed_size = u64::from(read_u32(data, cursor + 24)?);
            let name_len = usize::from(read_u16(data, cursor + 28)?);
            let extra_len = usize::from(read_u16(data, cursor + 30)?);
            let comment_len = usize::from(read_u16(data, cursor + 32)?);
            let local_header_offset = u64::from(read_u32(data, cursor + 42)?);

            let name_start = cursor + 46;
            let name_end = name_start
                .checked_add(name_len)
                .ok_or_else(|| ExtractError::MalformedArchive("entry name overflow".into()))?;
            let next_cursor = name_end
                .checked_add(extra_len)
                .and_then(|v| v.checked_add(comment_len))
                .ok_or_else(|| ExtractError::MalformedArchive("entry metadata overflow".into()))?;
            if next_cursor > cd_end {
                return Err(ExtractError::MalformedArchive(
                    "ZIP central directory entry extends past central directory".into(),
                ));
            }

            let name = String::from_utf8_lossy(&data[name_start..name_end]).into_owned();
            entries.push(ZipEntry {
                name,
                method,
                compressed_size,
                uncompressed_size,
                local_header_offset,
            });
            cursor = next_cursor;
        }

        Ok(Self {
            data,
            entries,
            total_extracted: 0,
        })
    }

    pub(crate) fn entry_names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }

    /// Reads and decompresses entry `name` with strict size and compression-ratio caps.
    pub(crate) fn read_entry(&mut self, name: &str) -> Result<Option<Vec<u8>>, ExtractError> {
        let Some(entry) = self.entries.iter().find(|e| e.name == name).cloned() else {
            return Ok(None);
        };

        // Reject absurd declared uncompressed sizes up front before touching the stream.
        if entry.uncompressed_size > MAX_SINGLE_ENTRY_BYTES {
            return Err(ExtractError::ZipBomb(format!(
                "entry `{name}` declares {} uncompressed bytes (limit {MAX_SINGLE_ENTRY_BYTES})",
                entry.uncompressed_size
            )));
        }
        if entry.uncompressed_size > RATIO_CHECK_MIN_BYTES {
            let denom = entry.compressed_size.max(1);
            if entry.uncompressed_size / denom > MAX_COMPRESSION_RATIO {
                return Err(ExtractError::ZipBomb(format!(
                    "entry `{name}` compression ratio exceeds {MAX_COMPRESSION_RATIO}x"
                )));
            }
        }

        let local_offset = usize::try_from(entry.local_header_offset)
            .map_err(|_| ExtractError::MalformedArchive("local header offset overflow".into()))?;
        if local_offset.checked_add(30).is_none_or(|end| end > self.data.len()) {
            return Err(ExtractError::MalformedArchive(
                "ZIP local file header out of bounds".into(),
            ));
        }
        if read_u32(self.data, local_offset)? != SIG_LOCAL_HEADER {
            return Err(ExtractError::MalformedArchive(
                "invalid ZIP local file header signature".into(),
            ));
        }
        let local_name_len = usize::from(read_u16(self.data, local_offset + 26)?);
        let local_extra_len = usize::from(read_u16(self.data, local_offset + 28)?);
        let data_start = local_offset
            .checked_add(30)
            .and_then(|v| v.checked_add(local_name_len))
            .and_then(|v| v.checked_add(local_extra_len))
            .ok_or_else(|| ExtractError::MalformedArchive("local data offset overflow".into()))?;
        let comp_len = usize::try_from(entry.compressed_size)
            .map_err(|_| ExtractError::MalformedArchive("compressed size overflow".into()))?;
        let data_end = data_start
            .checked_add(comp_len)
            .ok_or_else(|| ExtractError::MalformedArchive("compressed range overflow".into()))?;
        if data_end > self.data.len() {
            return Err(ExtractError::MalformedArchive(format!(
                "entry `{name}` payload extends past end of archive"
            )));
        }

        let payload = &self.data[data_start..data_end];
        let remaining_total = MAX_TOTAL_EXTRACTED_BYTES.saturating_sub(self.total_extracted);
        let max_bytes = MAX_SINGLE_ENTRY_BYTES.min(remaining_total);

        let decompressed = match entry.method {
            METHOD_STORED => {
                if (payload.len() as u64) > max_bytes {
                    return Err(ExtractError::ZipBomb(format!(
                        "entry `{name}` exceeds extraction budget ({max_bytes} bytes)"
                    )));
                }
                payload.to_vec()
            }
            METHOD_DEFLATE => {
                let mut decoder = DeflateDecoder::new(payload).take(max_bytes + 1);
                let mut out = Vec::new();
                decoder.read_to_end(&mut out).map_err(|e| {
                    ExtractError::MalformedArchive(format!(
                        "deflate decompression failed for `{name}`: {e}"
                    ))
                })?;
                if (out.len() as u64) > max_bytes {
                    return Err(ExtractError::ZipBomb(format!(
                        "entry `{name}` decompressed output exceeded {max_bytes} bytes"
                    )));
                }
                if (out.len() as u64) > RATIO_CHECK_MIN_BYTES {
                    let denom = (payload.len() as u64).max(1);
                    if (out.len() as u64) / denom > MAX_COMPRESSION_RATIO {
                        return Err(ExtractError::ZipBomb(format!(
                            "entry `{name}` actual compression ratio exceeded {MAX_COMPRESSION_RATIO}x"
                        )));
                    }
                }
                out
            }
            other => {
                return Err(ExtractError::MalformedArchive(format!(
                    "unsupported ZIP compression method {other} for `{name}`"
                )));
            }
        };

        self.total_extracted = self.total_extracted.saturating_add(decompressed.len() as u64);
        Ok(Some(decompressed))
    }
}

fn find_eocd(data: &[u8]) -> Result<usize, ExtractError> {
    let min_start = data.len().saturating_sub(22 + 65_535);
    let mut pos = data.len() - 22;
    loop {
        if read_u32(data, pos)? == SIG_EOCD {
            let comment_len = usize::from(read_u16(data, pos + 20)?);
            if pos + 22 + comment_len == data.len() {
                return Ok(pos);
            }
        }
        if pos == min_start {
            break;
        }
        pos -= 1;
    }
    Err(ExtractError::MalformedArchive(
        "missing ZIP End-of-Central-Directory record".into(),
    ))
}

fn read_u16(data: &[u8], offset: usize) -> Result<u16, ExtractError> {
    let slice = data
        .get(offset..offset + 2)
        .ok_or_else(|| ExtractError::MalformedArchive("unexpected EOF reading u16".into()))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, ExtractError> {
    let slice = data
        .get(offset..offset + 4)
        .ok_or_else(|| ExtractError::MalformedArchive("unexpected EOF reading u32".into()))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}
