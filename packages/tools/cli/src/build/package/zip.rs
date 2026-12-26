//! Deterministic pure-Rust `.zip` writer (Store + Deflate, CRC-32, Unix external attributes,
//! ZIP64-safe) and verifier/reader.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{BufWriter, Cursor, Read, Write};
use std::path::Path;

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};

use super::archive::{
    collect_dir_entries_recursive, normalize_archive_rel_path, ArchiveEntryKind,
};

const DETERMINISTIC_DOS_TIME: u16 = 0x0000;
const DETERMINISTIC_DOS_DATE: u16 = 0x0021;
const ZIP_UTF8_FLAG: u16 = 0x0800;

/// Default maximum entry count accepted by [`read_zip_entries`].
pub(crate) const DEFAULT_MAX_ZIP_ENTRIES: usize = 65_536;
/// Default maximum uncompressed size of any single ZIP entry (256 MiB).
pub(crate) const DEFAULT_MAX_ZIP_ENTRY_BYTES: u64 = 256 * 1024 * 1024;
/// Default maximum cumulative uncompressed bytes across an entire ZIP archive (512 MiB).
pub(crate) const DEFAULT_MAX_ZIP_TOTAL_BYTES: u64 = 512 * 1024 * 1024;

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

/// Compression method for pure-Rust `.zip` entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ZipCompression {
    /// Stored uncompressed (method `0`).
    Store,
    /// Raw Deflate compressed (method `8`).
    Deflate,
}

impl ZipCompression {
    const fn method_id(self) -> u16 {
        match self {
            Self::Store => 0,
            Self::Deflate => 8,
        }
    }
}

/// Input entry for deterministic pure-Rust `.zip` creation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ZipEntryInput {
    /// Normalized forward-slash relative path inside the archive.
    pub path: String,
    /// Raw uncompressed file bytes (empty for directories).
    pub data: Vec<u8>,
    /// Full Unix mode bits (e.g. `0o100755`, `0o100644`, `0o040755`).
    pub unix_mode: u32,
    /// Compression algorithm (`Store` or `Deflate`).
    pub compression: ZipCompression,
}

/// Decoded entry returned by [`read_zip_entries`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReadZipEntry {
    /// Normalized entry path.
    pub path: String,
    /// Verified uncompressed bytes.
    pub data: Vec<u8>,
    /// Unix mode recovered from external attributes (`external_attr >> 16`).
    pub unix_mode: u32,
    /// Compression method used in the archive.
    pub compression: ZipCompression,
    /// Verified CRC-32 checksum.
    pub crc32: u32,
}

fn compute_crc32(data: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(data);
    crc.sum()
}

/// Writes a deterministic pure-Rust `.zip` archive from all files inside `src_dir`.
pub(crate) fn write_zip_from_dir(src_dir: &Path, dest: &Path) -> Result<(), String> {
    if !src_dir.is_dir() {
        return Err(format!("zip source directory does not exist: '{}'", src_dir.display()));
    }
    let mut raw_entries = Vec::new();
    collect_dir_entries_recursive(src_dir, src_dir, &mut raw_entries)?;
    let mut zip_inputs = Vec::new();
    for e in raw_entries {
        match e.kind {
            ArchiveEntryKind::File(data) => {
                zip_inputs.push(ZipEntryInput {
                    path: e.path,
                    data,
                    unix_mode: 0o100_000 | (e.mode & 0o777),
                    compression: ZipCompression::Deflate,
                });
            }
            ArchiveEntryKind::Directory => {
                zip_inputs.push(ZipEntryInput {
                    path: format!("{}/", e.path),
                    data: Vec::new(),
                    unix_mode: 0o040_000 | (e.mode & 0o777),
                    compression: ZipCompression::Store,
                });
            }
            ArchiveEntryKind::Symlink(target) => {
                zip_inputs.push(ZipEntryInput {
                    path: e.path,
                    data: target.into_bytes(),
                    unix_mode: 0o120_777,
                    compression: ZipCompression::Store,
                });
            }
        }
    }
    write_zip_entries(&zip_inputs, dest)
}

struct ZipCdRecord {
    name_bytes: Vec<u8>,
    method: u16,
    crc32: u32,
    comp_size: u64,
    uncomp_size: u64,
    local_offset: u64,
    external_attr: u32,
    version_needed: u16,
}

/// Writes a deterministic, ZIP64-safe pure-Rust `.zip` archive with Unix permissions in external
/// attributes and fixed DOS timestamps to `dest`.
pub(crate) fn write_zip_entries(entries: &[ZipEntryInput], dest: &Path) -> Result<(), String> {
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    let file =
        File::create(dest).map_err(|e| format!("failed to create '{}': {e}", dest.display()))?;
    write_zip_entries_to_writer(entries, file)
}

/// Writes a deterministic, ZIP64-safe pure-Rust `.zip` archive into any [`Write`] sink,
/// rejecting duplicate normalized entry paths.
pub(crate) fn write_zip_entries_to_writer<W: Write>(
    entries: &[ZipEntryInput],
    writer: W,
) -> Result<(), String> {
    let mut prepared: Vec<(String, bool, &ZipEntryInput)> = Vec::with_capacity(entries.len());
    let mut seen_paths = BTreeSet::new();
    for entry in entries {
        let is_dir = entry.path.ends_with('/') || (entry.unix_mode & 0o170_000) == 0o040_000;
        let norm = normalize_archive_rel_path(&entry.path)?;
        let final_name = if is_dir { format!("{norm}/") } else { norm.clone() };
        if !seen_paths.insert(norm) {
            return Err(format!("duplicate normalized zip entry path: '{final_name}'"));
        }
        if final_name.len() > usize::from(u16::MAX) {
            return Err(format!("zip entry name exceeds 65535 bytes: '{final_name}'"));
        }
        prepared.push((final_name, is_dir, entry));
    }
    prepared.sort_by(|a, b| a.0.cmp(&b.0));

    let mut out = BufWriter::new(writer);
    let mut offset: u64 = 0;
    let mut cd_records = Vec::with_capacity(prepared.len());

    for (name, is_dir, entry) in prepared {
        let crc32 = compute_crc32(&entry.data);
        let uncomp_size = entry.data.len() as u64;
        let (method, payload): (u16, Cow<'_, [u8]>) =
            if is_dir || entry.compression == ZipCompression::Store {
                (ZipCompression::Store.method_id(), Cow::Borrowed(entry.data.as_slice()))
            } else {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(&entry.data)
                    .map_err(|e| format!("deflate failed for '{name}': {e}"))?;
                let deflated = enc
                    .finish()
                    .map_err(|e| format!("deflate finish failed for '{name}': {e}"))?;
                (ZipCompression::Deflate.method_id(), Cow::Owned(deflated))
            };
        let comp_size = payload.len() as u64;
        let name_bytes = name.into_bytes();

        let needs_zip64_sizes = comp_size >= u64::from(u32::MAX) || uncomp_size >= u64::from(u32::MAX);
        let version_needed: u16 = if needs_zip64_sizes || offset >= u64::from(u32::MAX) { 45 } else { 20 };

        let mut local_extra = Vec::new();
        let (lfh_comp32, lfh_uncomp32) = if needs_zip64_sizes {
            local_extra.extend_from_slice(&0x0001u16.to_le_bytes());
            local_extra.extend_from_slice(&16u16.to_le_bytes());
            local_extra.extend_from_slice(&uncomp_size.to_le_bytes());
            local_extra.extend_from_slice(&comp_size.to_le_bytes());
            (u32::MAX, u32::MAX)
        } else {
            (comp_size as u32, uncomp_size as u32)
        };

        let local_offset = offset;
        let mut lfh = Vec::with_capacity(30 + name_bytes.len() + local_extra.len());
        lfh.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        lfh.extend_from_slice(&version_needed.to_le_bytes());
        lfh.extend_from_slice(&ZIP_UTF8_FLAG.to_le_bytes());
        lfh.extend_from_slice(&method.to_le_bytes());
        lfh.extend_from_slice(&DETERMINISTIC_DOS_TIME.to_le_bytes());
        lfh.extend_from_slice(&DETERMINISTIC_DOS_DATE.to_le_bytes());
        lfh.extend_from_slice(&crc32.to_le_bytes());
        lfh.extend_from_slice(&lfh_comp32.to_le_bytes());
        lfh.extend_from_slice(&lfh_uncomp32.to_le_bytes());
        lfh.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        lfh.extend_from_slice(&(local_extra.len() as u16).to_le_bytes());
        lfh.extend_from_slice(&name_bytes);
        lfh.extend_from_slice(&local_extra);

        out.write_all(&lfh).map_err(|e| format!("failed writing zip local header: {e}"))?;
        out.write_all(payload.as_ref()).map_err(|e| format!("failed writing zip payload: {e}"))?;
        offset = offset
            .checked_add(lfh.len() as u64 + comp_size)
            .ok_or_else(|| "zip offset overflow".to_owned())?;

        let unix_mode = if entry.unix_mode & 0o170_000 != 0 {
            entry.unix_mode
        } else if is_dir {
            0o040_000 | (entry.unix_mode & 0o777)
        } else {
            0o100_000 | (entry.unix_mode & 0o777)
        };
        let dos_attr = if is_dir { 0x10u32 } else { 0u32 };
        let external_attr = (unix_mode << 16) | dos_attr;

        cd_records.push(ZipCdRecord {
            name_bytes,
            method,
            crc32,
            comp_size,
            uncomp_size,
            local_offset,
            external_attr,
            version_needed,
        });
    }

    let cd_offset = offset;
    let mut cd_size: u64 = 0;
    for rec in &cd_records {
        let mut cd_extra = Vec::new();
        let mut zip64_fields = Vec::new();
        let cd_uncomp32 = if rec.uncomp_size >= u64::from(u32::MAX) {
            zip64_fields.extend_from_slice(&rec.uncomp_size.to_le_bytes());
            u32::MAX
        } else {
            rec.uncomp_size as u32
        };
        let cd_comp32 = if rec.comp_size >= u64::from(u32::MAX) {
            zip64_fields.extend_from_slice(&rec.comp_size.to_le_bytes());
            u32::MAX
        } else {
            rec.comp_size as u32
        };
        let cd_off32 = if rec.local_offset >= u64::from(u32::MAX) {
            zip64_fields.extend_from_slice(&rec.local_offset.to_le_bytes());
            u32::MAX
        } else {
            rec.local_offset as u32
        };
        if !zip64_fields.is_empty() {
            cd_extra.extend_from_slice(&0x0001u16.to_le_bytes());
            cd_extra.extend_from_slice(&(zip64_fields.len() as u16).to_le_bytes());
            cd_extra.extend_from_slice(&zip64_fields);
        }

        let version_made_by: u16 = (3u16 << 8) | rec.version_needed;
        let mut cd = Vec::with_capacity(46 + rec.name_bytes.len() + cd_extra.len());
        cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        cd.extend_from_slice(&version_made_by.to_le_bytes());
        cd.extend_from_slice(&rec.version_needed.to_le_bytes());
        cd.extend_from_slice(&ZIP_UTF8_FLAG.to_le_bytes());
        cd.extend_from_slice(&rec.method.to_le_bytes());
        cd.extend_from_slice(&DETERMINISTIC_DOS_TIME.to_le_bytes());
        cd.extend_from_slice(&DETERMINISTIC_DOS_DATE.to_le_bytes());
        cd.extend_from_slice(&rec.crc32.to_le_bytes());
        cd.extend_from_slice(&cd_comp32.to_le_bytes());
        cd.extend_from_slice(&cd_uncomp32.to_le_bytes());
        cd.extend_from_slice(&(rec.name_bytes.len() as u16).to_le_bytes());
        cd.extend_from_slice(&(cd_extra.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&rec.external_attr.to_le_bytes());
        cd.extend_from_slice(&cd_off32.to_le_bytes());
        cd.extend_from_slice(&rec.name_bytes);
        cd.extend_from_slice(&cd_extra);

        out.write_all(&cd).map_err(|e| format!("failed writing zip central dir: {e}"))?;
        cd_size += cd.len() as u64;
    }

    let entry_count = cd_records.len() as u64;
    let needs_eocd64 = entry_count >= u64::from(u16::MAX)
        || cd_size >= u64::from(u32::MAX)
        || cd_offset >= u64::from(u32::MAX);

    if needs_eocd64 {
        let eocd64_offset = cd_offset + cd_size;
        let mut eocd64 = Vec::with_capacity(56);
        eocd64.extend_from_slice(&0x0606_4b50u32.to_le_bytes());
        eocd64.extend_from_slice(&44u64.to_le_bytes());
        eocd64.extend_from_slice(&((3u16 << 8) | 45u16).to_le_bytes());
        eocd64.extend_from_slice(&45u16.to_le_bytes());
        eocd64.extend_from_slice(&0u32.to_le_bytes());
        eocd64.extend_from_slice(&0u32.to_le_bytes());
        eocd64.extend_from_slice(&entry_count.to_le_bytes());
        eocd64.extend_from_slice(&entry_count.to_le_bytes());
        eocd64.extend_from_slice(&cd_size.to_le_bytes());
        eocd64.extend_from_slice(&cd_offset.to_le_bytes());
        out.write_all(&eocd64).map_err(|e| format!("failed writing ZIP64 EOCD: {e}"))?;

        let mut loc64 = Vec::with_capacity(20);
        loc64.extend_from_slice(&0x0706_4b50u32.to_le_bytes());
        loc64.extend_from_slice(&0u32.to_le_bytes());
        loc64.extend_from_slice(&eocd64_offset.to_le_bytes());
        loc64.extend_from_slice(&1u32.to_le_bytes());
        out.write_all(&loc64).map_err(|e| format!("failed writing ZIP64 locator: {e}"))?;
    }

    let eocd_count = if entry_count >= u64::from(u16::MAX) { u16::MAX } else { entry_count as u16 };
    let eocd_cd_size = if cd_size >= u64::from(u32::MAX) { u32::MAX } else { cd_size as u32 };
    let eocd_cd_off = if cd_offset >= u64::from(u32::MAX) { u32::MAX } else { cd_offset as u32 };

    let mut eocd = Vec::with_capacity(22);
    eocd.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&eocd_count.to_le_bytes());
    eocd.extend_from_slice(&eocd_count.to_le_bytes());
    eocd.extend_from_slice(&eocd_cd_size.to_le_bytes());
    eocd.extend_from_slice(&eocd_cd_off.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    out.write_all(&eocd).map_err(|e| format!("failed writing zip EOCD: {e}"))?;
    out.flush().map_err(|e| format!("failed flushing zip output: {e}"))
}

fn read_u16_le(buf: &[u8], off: usize) -> Result<u16, String> {
    let slice = buf
        .get(off..off + 2)
        .ok_or_else(|| format!("truncated zip u16 at offset {off}"))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Result<u32, String> {
    let slice = buf
        .get(off..off + 4)
        .ok_or_else(|| format!("truncated zip u32 at offset {off}"))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64_le(buf: &[u8], off: usize) -> Result<u64, String> {
    let slice = buf
        .get(off..off + 8)
        .ok_or_else(|| format!("truncated zip u64 at offset {off}"))?;
    Ok(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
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
    while off + 4 <= extra.len() {
        let header_id = read_u16_le(extra, off)?;
        let data_len = usize::from(read_u16_le(extra, off + 2)?);
        let data_start = off + 4;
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
                cur += 8;
                Some(v)
            } else {
                None
            };
            let comp_size = if need_comp {
                let v = read_u64_le(block, cur)
                    .map_err(|_| "ZIP64 extra field missing compressed size".to_owned())?;
                cur += 8;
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

/// Reads and verifies a `.zip` archive with default safety budgets ([`ZipReadLimits::default`]).
pub(crate) fn read_zip_entries(archive: &Path) -> Result<Vec<ReadZipEntry>, String> {
    read_zip_entries_with_limits(archive, ZipReadLimits::default())
}

/// Reads and verifies a `.zip` archive enforcing independent `max_entries`, `max_entry_bytes`,
/// and `max_total_bytes` budgets (never trusting archive-declared sizes blindly).
pub(crate) fn read_zip_entries_with_limits(
    archive: &Path,
    limits: ZipReadLimits,
) -> Result<Vec<ReadZipEntry>, String> {
    let bytes =
        fs::read(archive).map_err(|e| format!("failed to read '{}': {e}", archive.display()))?;
    if bytes.len() < 22 {
        return Err("zip archive too short for EOCD".to_owned());
    }
    let search_start = bytes.len().saturating_sub(65_557);
    let eocd_pos = (search_start..=bytes.len() - 22)
        .rev()
        .find(|&p| &bytes[p..p + 4] == b"PK\x05\x06")
        .ok_or_else(|| "missing zip EOCD signature".to_owned())?;

    let mut total_entries = u64::from(read_u16_le(&bytes, eocd_pos + 10)?);
    let mut cd_size = u64::from(read_u32_le(&bytes, eocd_pos + 12)?);
    let mut cd_offset = u64::from(read_u32_le(&bytes, eocd_pos + 16)?);

    if eocd_pos >= 20 && &bytes[eocd_pos - 20..eocd_pos - 16] == b"PK\x06\x07" {
        let eocd64_off = usize::try_from(read_u64_le(&bytes, eocd_pos - 12)?)
            .map_err(|_| "ZIP64 EOCD offset overflow".to_owned())?;
        if bytes.get(eocd64_off..eocd64_off + 4) != Some(b"PK\x06\x06") {
            return Err("invalid ZIP64 EOCD signature".to_owned());
        }
        total_entries = read_u64_le(&bytes, eocd64_off + 32)?;
        cd_size = read_u64_le(&bytes, eocd64_off + 40)?;
        cd_offset = read_u64_le(&bytes, eocd64_off + 48)?;
    }

    if total_entries > limits.max_entries as u64 {
        return Err(format!(
            "zip entry count {total_entries} exceeds max_entries budget ({})",
            limits.max_entries
        ));
    }

    let cd_end = usize::try_from(
        cd_offset
            .checked_add(cd_size)
            .ok_or_else(|| "zip central directory overflow".to_owned())?,
    )
    .map_err(|_| "zip central directory exceeds addressable memory".to_owned())?;
    if cd_end > bytes.len() {
        return Err("zip central directory exceeds archive length".to_owned());
    }

    let mut pos = usize::try_from(cd_offset)
        .map_err(|_| "zip central directory offset overflow".to_owned())?;
    let mut out = Vec::with_capacity(total_entries.min(4096) as usize);
    let mut total_decoded_bytes: u64 = 0;

    for _ in 0..total_entries {
        if out.len() >= limits.max_entries {
            return Err(format!("zip entry count exceeds max_entries budget ({})", limits.max_entries));
        }
        if bytes.get(pos..pos + 4) != Some(b"PK\x01\x02") {
            return Err(format!("invalid central directory signature at offset {pos}"));
        }
        let method_id = read_u16_le(&bytes, pos + 10)?;
        let expected_crc = read_u32_le(&bytes, pos + 16)?;
        let comp32 = read_u32_le(&bytes, pos + 20)?;
        let uncomp32 = read_u32_le(&bytes, pos + 24)?;
        let name_len = usize::from(read_u16_le(&bytes, pos + 28)?);
        let extra_len = usize::from(read_u16_le(&bytes, pos + 30)?);
        let comment_len = usize::from(read_u16_le(&bytes, pos + 32)?);
        let external_attr = read_u32_le(&bytes, pos + 38)?;
        let local_off32 = read_u32_le(&bytes, pos + 42)?;

        let name_start = pos + 46;
        let name_end = name_start + name_len;
        let name_slice = bytes
            .get(name_start..name_end)
            .ok_or_else(|| "truncated zip central directory entry name".to_owned())?;
        let raw_name =
            std::str::from_utf8(name_slice).map_err(|_| "non-UTF-8 zip entry name".to_owned())?;
        let is_dir = raw_name.ends_with('/');
        let norm = normalize_archive_rel_path(raw_name)?;
        let path = if is_dir { format!("{norm}/") } else { norm };

        let extra_end = name_end + extra_len;
        let extra_slice = bytes
            .get(name_end..extra_end)
            .ok_or_else(|| format!("truncated zip central directory extra field for '{path}'"))?;
        pos = extra_end + comment_len;

        let need_uncomp64 = uncomp32 == u32::MAX;
        let need_comp64 = comp32 == u32::MAX;
        let need_off64 = local_off32 == u32::MAX;
        let (uncomp_size, comp_size, local_off_u64) =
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

        if uncomp_size > limits.max_entry_bytes {
            return Err(format!(
                "zip entry '{path}' declared size {uncomp_size} exceeds max_entry_bytes budget ({})",
                limits.max_entry_bytes
            ));
        }
        let rem_total = limits.max_total_bytes.saturating_sub(total_decoded_bytes);
        if uncomp_size > rem_total {
            return Err(format!(
                "zip entry '{path}' would exceed max_total_bytes budget ({})",
                limits.max_total_bytes
            ));
        }

        let local_off = usize::try_from(local_off_u64)
            .map_err(|_| format!("zip local header offset overflow for '{path}'"))?;
        let comp_len = usize::try_from(comp_size)
            .map_err(|_| format!("zip compressed size overflow for '{path}'"))?;

        if bytes.get(local_off..local_off + 4) != Some(b"PK\x03\x04") {
            return Err(format!("invalid local file header signature for '{path}'"));
        }
        let lfh_name_len = usize::from(read_u16_le(&bytes, local_off + 26)?);
        let lfh_extra_len = usize::from(read_u16_le(&bytes, local_off + 28)?);
        let data_start = local_off + 30 + lfh_name_len + lfh_extra_len;
        let data_end = data_start
            .checked_add(comp_len)
            .ok_or_else(|| "zip entry length overflow".to_owned())?;
        let comp_slice = bytes
            .get(data_start..data_end)
            .ok_or_else(|| format!("truncated zip payload for '{path}'"))?;

        let effective_cap = uncomp_size.min(limits.max_entry_bytes).min(rem_total);
        let (compression, data) = match method_id {
            0 => {
                let sz = comp_slice.len() as u64;
                if sz > limits.max_entry_bytes || sz > rem_total {
                    return Err(format!(
                        "zip stored entry '{path}' size {sz} exceeds budget (max_entry_bytes={}, max_total_bytes={})",
                        limits.max_entry_bytes, limits.max_total_bytes
                    ));
                }
                (ZipCompression::Store, comp_slice.to_vec())
            }
            8 => {
                let mut dec = DeflateDecoder::new(Cursor::new(comp_slice))
                    .take(effective_cap.saturating_add(1));
                let mut inflated = Vec::with_capacity(effective_cap.min(16 * 1024 * 1024) as usize);
                dec.read_to_end(&mut inflated)
                    .map_err(|e| format!("failed to inflate zip entry '{path}': {e}"))?;
                let actual = inflated.len() as u64;
                if actual > limits.max_entry_bytes || actual > rem_total {
                    return Err(format!(
                        "zip entry '{path}' decompressed beyond budget (max_entry_bytes={}, max_total_bytes={})",
                        limits.max_entry_bytes, limits.max_total_bytes
                    ));
                }
                if actual > uncomp_size {
                    return Err(format!(
                        "zip entry '{path}' decompressed beyond declared size ({uncomp_size} bytes; possible zip bomb)"
                    ));
                }
                (ZipCompression::Deflate, inflated)
            }
            other => return Err(format!("unsupported zip compression method {other} for '{path}'")),
        };

        if data.len() as u64 != uncomp_size {
            return Err(format!(
                "zip entry '{path}' size mismatch (expected {uncomp_size}, got {})",
                data.len()
            ));
        }
        total_decoded_bytes = total_decoded_bytes
            .checked_add(data.len() as u64)
            .filter(|&sum| sum <= limits.max_total_bytes)
            .ok_or_else(|| {
                format!("zip archive exceeds max_total_bytes budget ({})", limits.max_total_bytes)
            })?;
        let actual_crc = compute_crc32(&data);
        if actual_crc != expected_crc {
            return Err(format!(
                "zip entry '{path}' CRC-32 mismatch (expected 0x{expected_crc:08x}, got 0x{actual_crc:08x})"
            ));
        }
        out.push(ReadZipEntry {
            path,
            data,
            unix_mode: external_attr >> 16,
            compression,
            crc32: actual_crc,
        });
    }
    Ok(out)
}
