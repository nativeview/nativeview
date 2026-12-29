//! Bounded pure-Rust `.zip` verifier/reader with checked ZIP64 offset arithmetic and targeted
//! `Seek`-based single-entry extraction (never loading full archives for manifest inspection).

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufReader, ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;

use flate2::Crc;
use flate2::read::DeflateDecoder;

use super::super::archive::normalize_archive_rel_path;
use super::ZipCompression;

/// Default maximum entry count accepted by [`read_zip_entries`].
pub(crate) const DEFAULT_MAX_ZIP_ENTRIES: usize = 65_536;
/// Default maximum uncompressed size of any single ZIP entry (256 MiB).
pub(crate) const DEFAULT_MAX_ZIP_ENTRY_BYTES: u64 = 256 * 1024 * 1024;
/// Default maximum cumulative uncompressed bytes across an entire ZIP archive (512 MiB).
pub(crate) const DEFAULT_MAX_ZIP_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
/// Default maximum on-disk archive byte length loaded into memory by [`read_zip_entries`] (512 MiB).
pub(crate) const DEFAULT_MAX_ZIP_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;
/// Maximum Central Directory bytes read into memory when scanning entry headers (64 MiB).
const MAX_CENTRAL_DIR_BYTES: u64 = 64 * 1024 * 1024;

/// Independent safety budgets enforced by [`read_zip_entries_with_limits`] without trusting
/// archive-declared sizes blindly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ZipReadLimits {
    pub max_entries: usize,
    pub max_entry_bytes: u64,
    pub max_total_bytes: u64,
}

impl Default for ZipReadLimits {
    fn default() -> Self {
        Self {
            max_entries: DEFAULT_MAX_ZIP_ENTRIES,
            max_entry_bytes: DEFAULT_MAX_ZIP_ENTRY_BYTES,
            max_total_bytes: DEFAULT_MAX_ZIP_TOTAL_BYTES,
        }
    }
}

/// Decoded entry returned by [`read_zip_entries`] and [`read_zip_matching_entries`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReadZipEntry {
    /// Normalized entry path.
    pub path: String,
    /// Verified uncompressed bytes, or the first of them where only the head was asked for.
    pub data: Vec<u8>,
    /// Unix mode recovered from external attributes (`external_attr >> 16`).
    pub unix_mode: u32,
    /// Compression method used in the archive.
    pub compression: ZipCompression,
    /// Verified CRC-32 checksum.
    pub crc32: u32,
    /// Byte offset of the entry's payload inside the archive (right after the local header).
    pub data_offset: u64,
}

struct ParsedCdEntry {
    path: String,
    method_id: u16,
    expected_crc: u32,
    comp_size: u64,
    uncomp_size: u64,
    local_offset: u64,
    external_attr: u32,
}

fn read_u16_le(buf: &[u8], off: usize) -> Result<u16, String> {
    let end = off.checked_add(2).ok_or_else(|| "zip u16 offset overflow".to_owned())?;
    let slice = buf
        .get(off..end)
        .ok_or_else(|| format!("truncated zip u16 at offset {off}"))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Result<u32, String> {
    let end = off.checked_add(4).ok_or_else(|| "zip u32 offset overflow".to_owned())?;
    let slice = buf
        .get(off..end)
        .ok_or_else(|| format!("truncated zip u32 at offset {off}"))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64_le(buf: &[u8], off: usize) -> Result<u64, String> {
    let end = off.checked_add(8).ok_or_else(|| "zip u64 offset overflow".to_owned())?;
    let slice = buf
        .get(off..end)
        .ok_or_else(|| format!("truncated zip u64 at offset {off}"))?;
    Ok(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

fn read_exact_at(file: &mut File, offset: u64, len: usize) -> Result<Vec<u8>, String> {
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| format!("failed seeking zip to offset {offset}: {e}"))?;
    let mut buf = vec![0u8; len];
    file.read_exact(&mut buf)
        .map_err(|e| format!("failed reading {len} zip bytes at offset {offset}: {e}"))?;
    Ok(buf)
}

struct Zip64ExtraFields {
    uncomp_size: Option<u64>,
    comp_size: Option<u64>,
    local_offset: Option<u64>,
}

/// Parses a PKWARE APPNOTE §4.5.3 ZIP64 Extended Information Extra Field (`0x0001`), returning
/// the 64-bit values for any fields marked `0xFFFF_FFFF` in the Central Directory header.
fn parse_zip64_extra(
    extra: &[u8],
    need_uncomp: bool,
    need_comp: bool,
    need_local_off: bool,
) -> Result<Zip64ExtraFields, String> {
    let mut off = 0usize;
    while let Some(data_start) = off.checked_add(4)
        && data_start <= extra.len()
    {
        let header_id = read_u16_le(extra, off)?;
        let data_len = usize::from(read_u16_le(extra, off.checked_add(2).ok_or("zip extra overflow")?)?);
        let data_end = data_start
            .checked_add(data_len)
            .ok_or_else(|| "zip extra field length overflow".to_owned())?;
        if data_end > extra.len() {
            return Err("truncated zip extra field block".to_owned());
        }
        if header_id == 0x0001 {
            let block = &extra[data_start..data_end];
            let mut cur = 0usize;
            let uncomp_size = if need_uncomp {
                let v = read_u64_le(block, cur)
                    .map_err(|_| "ZIP64 extra field missing uncompressed size".to_owned())?;
                cur = cur.checked_add(8).ok_or_else(|| "ZIP64 extra cursor overflow".to_owned())?;
                Some(v)
            } else {
                None
            };
            let comp_size = if need_comp {
                let v = read_u64_le(block, cur)
                    .map_err(|_| "ZIP64 extra field missing compressed size".to_owned())?;
                cur = cur.checked_add(8).ok_or_else(|| "ZIP64 extra cursor overflow".to_owned())?;
                Some(v)
            } else {
                None
            };
            let local_offset = if need_local_off {
                let v = read_u64_le(block, cur)
                    .map_err(|_| "ZIP64 extra field missing local header offset".to_owned())?;
                Some(v)
            } else {
                None
            };
            return Ok(Zip64ExtraFields { uncomp_size, comp_size, local_offset });
        }
        off = data_end;
    }
    Err("zip entry uses ZIP64 0xFFFFFFFF sentinel without a 0x0001 extra field".to_owned())
}

/// Reads EOCD (and ZIP64 EOCD if present) plus Central Directory headers from `file` via `Seek`
/// without loading entry payloads into memory.
fn parse_central_directory_from_file(
    file: &mut File,
    file_len: u64,
    max_entries: usize,
) -> Result<Vec<ParsedCdEntry>, String> {
    if file_len < 22 {
        return Err("zip archive too short for EOCD".to_owned());
    }
    let tail_len = file_len.min(65_557) as usize;
    let tail_start = file_len - tail_len as u64;
    let tail = read_exact_at(file, tail_start, tail_len)?;

    let eocd_rel = (0..=tail.len() - 22)
        .rev()
        .find(|&p| &tail[p..p + 4] == b"PK\x05\x06")
        .ok_or_else(|| "missing zip EOCD signature".to_owned())?;
    let eocd_abs = tail_start
        .checked_add(eocd_rel as u64)
        .ok_or_else(|| "zip EOCD offset overflow".to_owned())?;

    let mut total_entries = u64::from(read_u16_le(&tail, eocd_rel + 10)?);
    let mut cd_size = u64::from(read_u32_le(&tail, eocd_rel + 12)?);
    let mut cd_offset = u64::from(read_u32_le(&tail, eocd_rel + 16)?);

    if eocd_abs >= 20 {
        let loc_off = eocd_abs - 20;
        let loc = if let Some(rel) = loc_off.checked_sub(tail_start).map(|d| d as usize)
            && rel.checked_add(20).is_some_and(|e| e <= tail.len())
        {
            tail[rel..rel + 20].to_vec()
        } else {
            read_exact_at(file, loc_off, 20)?
        };
        if &loc[0..4] == b"PK\x06\x07" {
            let eocd64_off = read_u64_le(&loc, 8)?;
            let eocd64_end = eocd64_off
                .checked_add(56)
                .ok_or_else(|| "ZIP64 EOCD offset overflow".to_owned())?;
            if eocd64_end > file_len {
                return Err("ZIP64 EOCD exceeds archive length".to_owned());
            }
            let eocd64 = read_exact_at(file, eocd64_off, 56)?;
            if &eocd64[0..4] != b"PK\x06\x06" {
                return Err("invalid ZIP64 EOCD signature".to_owned());
            }
            total_entries = read_u64_le(&eocd64, 32)?;
            cd_size = read_u64_le(&eocd64, 40)?;
            cd_offset = read_u64_le(&eocd64, 48)?;
        }
    }

    if total_entries > max_entries as u64 {
        return Err(format!(
            "zip entry count {total_entries} exceeds max_entries budget ({max_entries})"
        ));
    }
    if cd_size > MAX_CENTRAL_DIR_BYTES {
        return Err(format!(
            "zip central directory ({cd_size} bytes) exceeds safety limit ({MAX_CENTRAL_DIR_BYTES} bytes)"
        ));
    }
    let cd_end = cd_offset
        .checked_add(cd_size)
        .ok_or_else(|| "zip central directory overflow".to_owned())?;
    if cd_end > file_len {
        return Err("zip central directory exceeds archive length".to_owned());
    }
    let cd_len = usize::try_from(cd_size)
        .map_err(|_| "zip central directory exceeds addressable memory".to_owned())?;
    let cd_bytes = read_exact_at(file, cd_offset, cd_len)?;

    let mut pos = 0usize;
    let mut entries = Vec::with_capacity(total_entries.min(4096) as usize);
    let mut seen_ci = HashSet::with_capacity(total_entries.min(4096) as usize);
    for _ in 0..total_entries {
        if entries.len() >= max_entries {
            return Err(format!("zip entry count exceeds max_entries budget ({max_entries})"));
        }
        let hdr_end = pos
            .checked_add(46)
            .ok_or_else(|| "zip central directory header offset overflow".to_owned())?;
        if cd_bytes.get(pos..pos + 4) != Some(b"PK\x01\x02") || hdr_end > cd_bytes.len() {
            return Err(format!("invalid central directory signature at offset {pos}"));
        }
        let method_id = read_u16_le(&cd_bytes, pos + 10)?;
        let expected_crc = read_u32_le(&cd_bytes, pos + 16)?;
        let comp32 = read_u32_le(&cd_bytes, pos + 20)?;
        let uncomp32 = read_u32_le(&cd_bytes, pos + 24)?;
        let name_len = usize::from(read_u16_le(&cd_bytes, pos + 28)?);
        let extra_len = usize::from(read_u16_le(&cd_bytes, pos + 30)?);
        let comment_len = usize::from(read_u16_le(&cd_bytes, pos + 32)?);
        let external_attr = read_u32_le(&cd_bytes, pos + 38)?;
        let local_off32 = read_u32_le(&cd_bytes, pos + 42)?;

        let name_start = hdr_end;
        let name_end = name_start
            .checked_add(name_len)
            .ok_or_else(|| "zip entry name length overflow".to_owned())?;
        let name_slice = cd_bytes
            .get(name_start..name_end)
            .ok_or_else(|| "truncated zip central directory entry name".to_owned())?;
        let raw_name =
            std::str::from_utf8(name_slice).map_err(|_| "non-UTF-8 zip entry name".to_owned())?;
        let is_dir = raw_name.ends_with('/');
        let norm = normalize_archive_rel_path(raw_name)?;
        let path = if is_dir { format!("{norm}/") } else { norm };
        let ci_key: String = path.chars().map(|c| c.to_ascii_lowercase()).collect();
        if !seen_ci.insert(ci_key) {
            return Err(format!("duplicate zip entry path '{path}' (case-insensitive collision)"));
        }

        let extra_end = name_end
            .checked_add(extra_len)
            .ok_or_else(|| format!("zip extra length overflow for '{path}'"))?;
        let extra_slice = cd_bytes
            .get(name_end..extra_end)
            .ok_or_else(|| format!("truncated zip central directory extra field for '{path}'"))?;
        pos = extra_end
            .checked_add(comment_len)
            .ok_or_else(|| format!("zip comment length overflow for '{path}'"))?;

        let need_uncomp64 = uncomp32 == u32::MAX;
        let need_comp64 = comp32 == u32::MAX;
        let need_off64 = local_off32 == u32::MAX;
        let (uncomp_size, comp_size, local_offset) =
            if need_uncomp64 || need_comp64 || need_off64 {
                let z64 = parse_zip64_extra(extra_slice, need_uncomp64, need_comp64, need_off64)?;
                (
                    z64.uncomp_size.unwrap_or_else(|| u64::from(uncomp32)),
                    z64.comp_size.unwrap_or_else(|| u64::from(comp32)),
                    z64.local_offset.unwrap_or_else(|| u64::from(local_off32)),
                )
            } else {
                (u64::from(uncomp32), u64::from(comp32), u64::from(local_off32))
            };

        entries.push(ParsedCdEntry {
            path,
            method_id,
            expected_crc,
            comp_size,
            uncomp_size,
            local_offset,
            external_attr,
        });
    }
    if pos != cd_bytes.len() {
        return Err(format!(
            "zip central directory size mismatch (parsed {pos} bytes, declared {} bytes)",
            cd_bytes.len()
        ));
    }
    Ok(entries)
}

/// How much of an entry a reader keeps in memory.
#[derive(Clone, Copy)]
enum Keep {
    /// All of it, which has to fit into both budgets: the one of the entry and what is left of the total.
    All { max_entry_bytes: u64, rem_total: u64 },
    /// So many bytes from its start. The rest is read and checked, but not kept.
    Head(usize),
}

fn decode_single_entry(
    file: &mut File,
    file_len: u64,
    rec: &ParsedCdEntry,
    keep: Keep,
) -> Result<ReadZipEntry, String> {
    if let Keep::All { max_entry_bytes, rem_total } = keep {
        if rec.uncomp_size > max_entry_bytes {
            return Err(format!(
                "zip entry '{}' declared size {} exceeds max_entry_bytes budget ({max_entry_bytes})",
                rec.path, rec.uncomp_size
            ));
        }
        if rec.uncomp_size > rem_total {
            return Err(format!(
                "zip entry '{}' would exceed max_total_bytes budget",
                rec.path
            ));
        }
    }

    let lfh_end = rec
        .local_offset
        .checked_add(30)
        .ok_or_else(|| format!("zip local header offset overflow for '{}'", rec.path))?;
    if lfh_end > file_len {
        return Err(format!("truncated local file header for '{}'", rec.path));
    }
    let lfh = read_exact_at(file, rec.local_offset, 30)?;
    if &lfh[0..4] != b"PK\x03\x04" {
        return Err(format!("invalid local file header signature for '{}'", rec.path));
    }
    let lfh_method = read_u16_le(&lfh, 8)?;
    if lfh_method != rec.method_id {
        return Err(format!(
            "zip local header compression method ({lfh_method}) disagrees with central directory ({}) for '{}'",
            rec.method_id, rec.path
        ));
    }
    let lfh_name_len = u64::from(read_u16_le(&lfh, 26)?);
    let lfh_extra_len = u64::from(read_u16_le(&lfh, 28)?);
    let data_start = lfh_end
        .checked_add(lfh_name_len)
        .and_then(|v| v.checked_add(lfh_extra_len))
        .ok_or_else(|| format!("zip local header length overflow for '{}'", rec.path))?;
    let data_end = data_start
        .checked_add(rec.comp_size)
        .ok_or_else(|| format!("zip entry length overflow for '{}'", rec.path))?;
    if data_end > file_len {
        return Err(format!("truncated zip payload for '{}'", rec.path));
    }

    // Deflate never needs much more room than its content. An entry that claims to is not read.
    let max_compressed_bytes = match rec.method_id {
        0 => rec.uncomp_size,
        8 => rec
            .uncomp_size
            .saturating_add(rec.uncomp_size / 1024)
            .saturating_add(4096),
        other => return Err(format!("unsupported zip compression method {other} for '{}'", rec.path)),
    };
    if rec.comp_size > max_compressed_bytes {
        return Err(format!(
            "zip entry '{}' compressed size {} exceeds max_compressed_bytes budget ({max_compressed_bytes})",
            rec.path, rec.comp_size
        ));
    }

    file.seek(SeekFrom::Start(data_start))
        .map_err(|e| format!("failed seeking zip to offset {data_start}: {e}"))?;
    let payload = BufReader::new((&mut *file).take(rec.comp_size));
    let kept = match keep {
        Keep::All { .. } => usize::MAX,
        Keep::Head(bytes) => bytes,
    };
    let (compression, (data, crc32)) = match rec.method_id {
        0 => (ZipCompression::Store, read_payload(payload, rec, kept)?),
        _ => (ZipCompression::Deflate, read_payload(DeflateDecoder::new(payload), rec, kept)?),
    };
    Ok(ReadZipEntry {
        path: rec.path.clone(),
        data,
        unix_mode: rec.external_attr >> 16,
        compression,
        crc32,
        data_offset: data_start,
    })
}

/// Reads an entry to its end, checks its size and checksum, and returns the first `kept` bytes with the checksum.
fn read_payload(mut source: impl Read, rec: &ParsedCdEntry, kept: usize) -> Result<(Vec<u8>, u32), String> {
    let mut data = Vec::with_capacity(rec.uncomp_size.min(kept as u64).min(16 * 1024 * 1024) as usize);
    let mut crc = Crc::new();
    let mut actual = 0u64;
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let read = match source.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => &chunk[..read],
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("failed to read zip entry '{}': {e}", rec.path)),
        };
        actual += read.len() as u64;
        if actual > rec.uncomp_size {
            return Err(format!(
                "zip entry '{}' decompressed beyond declared size ({} bytes; possible zip bomb)",
                rec.path, rec.uncomp_size
            ));
        }
        crc.update(read);
        data.extend_from_slice(&read[..read.len().min(kept - data.len())]);
    }
    if actual != rec.uncomp_size {
        return Err(format!(
            "zip entry '{}' size mismatch (expected {}, got {actual})",
            rec.path, rec.uncomp_size
        ));
    }
    if crc.sum() != rec.expected_crc {
        return Err(format!(
            "zip entry '{}' CRC-32 mismatch (expected 0x{:08x}, got 0x{:08x})",
            rec.path,
            rec.expected_crc,
            crc.sum()
        ));
    }
    Ok((data, crc.sum()))
}

/// Reads and verifies a `.zip` archive with default safety budgets ([`ZipReadLimits::default`]).
pub(crate) fn read_zip_entries(archive: &Path) -> Result<Vec<ReadZipEntry>, String> {
    read_zip_entries_with_limits(archive, ZipReadLimits::default())
}

/// Reads and verifies a `.zip` archive enforcing independent `max_entries`, `max_entry_bytes`,
/// `max_total_bytes`, and pre-read archive byte length budgets without trusting archive headers.
pub(crate) fn read_zip_entries_with_limits(
    archive: &Path,
    limits: ZipReadLimits,
) -> Result<Vec<ReadZipEntry>, String> {
    let meta = fs::metadata(archive)
        .map_err(|e| format!("failed to stat '{}': {e}", archive.display()))?;
    let file_len = meta.len();
    let max_file_bytes = limits.max_total_bytes.max(DEFAULT_MAX_ZIP_ARCHIVE_BYTES);
    if file_len > max_file_bytes {
        return Err(format!(
            "zip archive '{}' ({file_len} bytes) exceeds maximum archive size ({max_file_bytes} bytes)",
            archive.display()
        ));
    }
    let mut file = File::open(archive)
        .map_err(|e| format!("failed to open '{}': {e}", archive.display()))?;
    let records = parse_central_directory_from_file(&mut file, file_len, limits.max_entries)?;

    let mut out = Vec::with_capacity(records.len().min(4096));
    let mut total_decoded_bytes: u64 = 0;
    for rec in &records {
        let rem_total = limits.max_total_bytes.saturating_sub(total_decoded_bytes);
        let entry = decode_single_entry(
            &mut file,
            file_len,
            rec,
            Keep::All { max_entry_bytes: limits.max_entry_bytes, rem_total },
        )?;
        total_decoded_bytes = total_decoded_bytes
            .checked_add(entry.data.len() as u64)
            .filter(|&sum| sum <= limits.max_total_bytes)
            .ok_or_else(|| {
                format!("zip archive exceeds max_total_bytes budget ({})", limits.max_total_bytes)
            })?;
        out.push(entry);
    }
    Ok(out)
}

/// Lists normalized entry paths in `archive` by reading only the Central Directory (zero
/// decompression of any entry payload).
pub(crate) fn list_zip_entry_names(archive: &Path) -> Result<Vec<String>, String> {
    let meta = fs::metadata(archive)
        .map_err(|e| format!("failed to stat '{}': {e}", archive.display()))?;
    let mut file = File::open(archive)
        .map_err(|e| format!("failed to open '{}': {e}", archive.display()))?;
    let records = parse_central_directory_from_file(&mut file, meta.len(), DEFAULT_MAX_ZIP_ENTRIES)?;
    Ok(records.into_iter().map(|r| r.path).collect())
}

/// Extracts and verifies a single entry (`entry_name`, ASCII case-insensitive match on normalized
/// path) from `archive` using `Seek` without expanding or reading unrelated entries.
pub(crate) fn read_zip_entry_bytes(
    archive: &Path,
    entry_name: &str,
    max_entry_bytes: u64,
) -> Result<Option<Vec<u8>>, String> {
    let wanted = normalize_archive_rel_path(entry_name)?;
    let meta = fs::metadata(archive)
        .map_err(|e| format!("failed to stat '{}': {e}", archive.display()))?;
    let file_len = meta.len();
    let mut file = File::open(archive)
        .map_err(|e| format!("failed to open '{}': {e}", archive.display()))?;
    let records = parse_central_directory_from_file(&mut file, file_len, DEFAULT_MAX_ZIP_ENTRIES)?;
    let Some(rec) = records.iter().find(|r| r.path.eq_ignore_ascii_case(&wanted)) else {
        return Ok(None);
    };
    let entry = decode_single_entry(
        &mut file,
        file_len,
        rec,
        Keep::All { max_entry_bytes, rem_total: max_entry_bytes },
    )?;
    Ok(Some(entry.data))
}

/// Extracts and verifies only entries whose normalized path satisfies `predicate`, seeking
/// directly to matching entries without expanding unrelated files in `archive`.
pub(crate) fn read_zip_matching_entries(
    archive: &Path,
    max_entry_bytes: u64,
    predicate: impl FnMut(&str) -> bool,
) -> Result<Vec<ReadZipEntry>, String> {
    let mut rem_total = DEFAULT_MAX_ZIP_TOTAL_BYTES;
    decode_matching_entries(archive, predicate, |file, file_len, rec| {
        let entry = decode_single_entry(file, file_len, rec, Keep::All { max_entry_bytes, rem_total })?;
        rem_total -= entry.data.len() as u64;
        Ok(entry)
    })
}

/// Verifies the entries whose normalized path satisfies `predicate`, however large they are, and
/// keeps the first `head_bytes` of each.
pub(crate) fn read_zip_matching_heads(
    archive: &Path,
    head_bytes: usize,
    predicate: impl FnMut(&str) -> bool,
) -> Result<Vec<ReadZipEntry>, String> {
    decode_matching_entries(archive, predicate, |file, file_len, rec| {
        decode_single_entry(file, file_len, rec, Keep::Head(head_bytes))
    })
}

fn decode_matching_entries(
    archive: &Path,
    mut predicate: impl FnMut(&str) -> bool,
    mut decode: impl FnMut(&mut File, u64, &ParsedCdEntry) -> Result<ReadZipEntry, String>,
) -> Result<Vec<ReadZipEntry>, String> {
    let meta = fs::metadata(archive)
        .map_err(|e| format!("failed to stat '{}': {e}", archive.display()))?;
    let mut file = File::open(archive)
        .map_err(|e| format!("failed to open '{}': {e}", archive.display()))?;
    let records = parse_central_directory_from_file(&mut file, meta.len(), DEFAULT_MAX_ZIP_ENTRIES)?;
    records
        .iter()
        .filter(|rec| predicate(&rec.path))
        .map(|rec| decode(&mut file, meta.len(), rec))
        .collect()
}
