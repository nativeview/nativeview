//! Deterministic pure-Rust `.zip` writer (Store + Deflate, CRC-32, Unix external attributes,
//! ZIP64-safe) and bounded streaming verifier/reader.

mod read;

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};

use super::archive::{
    collect_dir_entries_recursive, normalize_archive_rel_path, ArchiveEntryKind,
};

pub(crate) use read::{
    list_zip_entry_names, read_zip_entries, read_zip_entry_bytes, read_zip_matching_entries, read_zip_matching_heads,
    ReadZipEntry,
};
#[cfg(test)]
pub(crate) use read::{read_zip_entries_with_limits, ZipReadLimits};

const DETERMINISTIC_DOS_TIME: u16 = 0x0000;
const DETERMINISTIC_DOS_DATE: u16 = 0x0021;
const ZIP_UTF8_FLAG: u16 = 0x0800;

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

pub(super) fn compute_crc32(data: &[u8]) -> u32 {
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
        let entry_span = (lfh.len() as u64)
            .checked_add(comp_size)
            .ok_or_else(|| "zip entry length overflow".to_owned())?;
        offset = offset
            .checked_add(entry_span)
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
        cd_size = cd_size
            .checked_add(cd.len() as u64)
            .ok_or_else(|| "zip central directory size overflow".to_owned())?;
    }

    let entry_count = cd_records.len() as u64;
    let needs_eocd64 = entry_count >= u64::from(u16::MAX)
        || cd_size >= u64::from(u32::MAX)
        || cd_offset >= u64::from(u32::MAX);

    if needs_eocd64 {
        let eocd64_offset = cd_offset
            .checked_add(cd_size)
            .ok_or_else(|| "ZIP64 EOCD offset overflow".to_owned())?;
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
