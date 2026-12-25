//! Pure-Rust deterministic archive writers/readers (`.tar.zst`, `.zip`, Unix `ar`) and
//! `.nvdelta` zstd binary delta encoder/decoder (`NVDELTA1`).

use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Component, Path};

use tar::{Builder as TarBuilder, EntryType, Header as TarHeader};

#[allow(unused_imports)]
pub(crate) use super::delta::{
    compute_delta_window_log, decode_nvdelta, decode_nvdelta_file, encode_nvdelta,
    encode_nvdelta_file, parse_nvdelta_header, read_unix_ar, write_unix_ar, write_unix_ar_to_vec,
    ArEntry, NvDeltaHeader, NVDELTA_HEADER_LEN, NVDELTA_MAGIC, NVDELTA_VERSION,
};
#[allow(unused_imports)]
pub(crate) use super::zip::{
    read_zip_entries, write_zip_entries, write_zip_from_dir, ReadZipEntry, ZipCompression,
    ZipEntryInput,
};

/// Default zstd compression level for `.tar.zst` archives and `.nvdelta` patches.
pub(crate) const DEFAULT_ZSTD_LEVEL: i32 = 9;

/// Payload kind inside an [`ArchiveEntry`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ArchiveEntryKind {
    /// Regular file bytes.
    File(Vec<u8>),
    /// Directory node.
    Directory,
    /// Symbolic link with target path.
    Symlink(String),
}

/// Deterministic archive entry used by `.tar.zst` writers and readers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ArchiveEntry {
    /// Normalized forward-slash relative path inside the archive.
    pub path: String,
    /// POSIX permission bits (e.g. `0o755`, `0o644`).
    pub mode: u32,
    /// Entry payload or link target.
    pub kind: ArchiveEntryKind,
}

pub(super) fn normalize_archive_rel_path(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("archive entry path must not be empty".to_owned());
    }
    if trimmed.contains('\\') || trimmed.starts_with('/') {
        return Err(format!("archive entry path must be relative with '/': '{raw}'"));
    }
    let mut parts = Vec::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| format!("non-UTF-8 archive entry path: '{raw}'"))?;
                parts.push(s);
            }
            _ => return Err(format!("unsafe archive entry path (traversal/root): '{raw}'")),
        }
    }
    if parts.is_empty() {
        return Err(format!("archive entry path has no segments: '{raw}'"));
    }
    Ok(parts.join("/"))
}

fn normalized_disk_mode(meta: &fs::Metadata) -> u32 {
    if meta.is_dir() {
        return 0o755;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 != 0 {
            return 0o755;
        }
    }
    0o644
}

pub(super) fn collect_dir_entries_recursive(
    root: &Path,
    current: &Path,
    out: &mut Vec<ArchiveEntry>,
) -> Result<(), String> {
    let mut children: Vec<std::path::PathBuf> = fs::read_dir(current)
        .map_err(|e| format!("failed to read directory '{}': {e}", current.display()))?
        .map(|res| {
            res.map(|e| e.path())
                .map_err(|e| format!("failed to iterate '{}': {e}", current.display()))
        })
        .collect::<Result<_, _>>()?;
    children.sort();

    for path in children {
        let rel = path
            .strip_prefix(root)
            .map_err(|e| format!("failed to compute relative path for '{}': {e}", path.display()))?;
        let rel_str = rel
            .components()
            .map(|c| {
                c.as_os_str()
                    .to_str()
                    .ok_or_else(|| format!("non-UTF-8 path '{}'", rel.display()))
            })
            .collect::<Result<Vec<_>, _>>()?
            .join("/");
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("failed to stat '{}': {e}", path.display()))?;

        if meta.file_type().is_symlink() {
            let target = fs::read_link(&path)
                .map_err(|e| format!("failed to read symlink '{}': {e}", path.display()))?;
            let target_str = target
                .to_str()
                .ok_or_else(|| format!("non-UTF-8 symlink target in '{}'", path.display()))?
                .to_owned();
            out.push(ArchiveEntry {
                path: rel_str,
                mode: 0o777,
                kind: ArchiveEntryKind::Symlink(target_str),
            });
        } else if meta.is_dir() {
            out.push(ArchiveEntry {
                path: rel_str,
                mode: 0o755,
                kind: ArchiveEntryKind::Directory,
            });
            collect_dir_entries_recursive(root, &path, out)?;
        } else if meta.is_file() {
            let bytes = fs::read(&path)
                .map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
            out.push(ArchiveEntry {
                path: rel_str,
                mode: normalized_disk_mode(&meta),
                kind: ArchiveEntryKind::File(bytes),
            });
        }
    }
    Ok(())
}

/// Writes a deterministic `.tar.zst` archive from all files/directories/symlinks inside `src_dir`.
pub(crate) fn write_tar_zst(src_dir: &Path, dest: &Path, level: i32) -> Result<(), String> {
    if !src_dir.is_dir() {
        return Err(format!("tar.zst source directory does not exist: '{}'", src_dir.display()));
    }
    let mut entries = Vec::new();
    collect_dir_entries_recursive(src_dir, src_dir, &mut entries)?;
    write_tar_zst_entries(&entries, dest, level)
}

/// Writes a deterministic `.tar.zst` archive from explicit [`ArchiveEntry`] items (sorted by path,
/// with normalized `mtime = 0`, `uid = 0`, `gid = 0`, and empty owner/group names).
pub(crate) fn write_tar_zst_entries(
    entries: &[ArchiveEntry],
    dest: &Path,
    level: i32,
) -> Result<(), String> {
    let mut sorted: Vec<(String, &ArchiveEntry)> = entries
        .iter()
        .map(|e| Ok((normalize_archive_rel_path(&e.path)?, e)))
        .collect::<Result<_, String>>()?;
    sorted.sort_by(|a, b| a.0.cmp(&b.0));

    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    let file =
        File::create(dest).map_err(|e| format!("failed to create '{}': {e}", dest.display()))?;
    let encoder = zstd::stream::write::Encoder::new(BufWriter::new(file), level)
        .map_err(|e| format!("failed to initialize zstd encoder: {e}"))?;
    let mut tar_builder = TarBuilder::new(encoder);

    for (norm_path, entry) in sorted {
        let mut hdr = TarHeader::new_gnu();
        hdr.set_mtime(0);
        hdr.set_uid(0);
        hdr.set_gid(0);
        let _ = hdr.set_username("");
        let _ = hdr.set_groupname("");
        let _ = hdr.set_device_major(0);
        let _ = hdr.set_device_minor(0);
        hdr.set_mode(entry.mode & 0o777);

        match &entry.kind {
            ArchiveEntryKind::Directory => {
                hdr.set_entry_type(EntryType::Directory);
                hdr.set_size(0);
                tar_builder
                    .append_data(&mut hdr, format!("{norm_path}/"), std::io::empty())
                    .map_err(|e| format!("failed appending tar directory '{norm_path}': {e}"))?;
            }
            ArchiveEntryKind::File(bytes) => {
                hdr.set_entry_type(EntryType::Regular);
                hdr.set_size(bytes.len() as u64);
                tar_builder
                    .append_data(&mut hdr, &norm_path, bytes.as_slice())
                    .map_err(|e| format!("failed appending tar file '{norm_path}': {e}"))?;
            }
            ArchiveEntryKind::Symlink(target) => {
                hdr.set_entry_type(EntryType::Symlink);
                hdr.set_size(0);
                tar_builder
                    .append_link(&mut hdr, &norm_path, target)
                    .map_err(|e| format!("failed appending tar symlink '{norm_path}': {e}"))?;
            }
        }
    }

    let encoder = tar_builder
        .into_inner()
        .map_err(|e| format!("failed finalizing tar stream: {e}"))?;
    let mut writer = encoder
        .finish()
        .map_err(|e| format!("failed finalizing zstd stream: {e}"))?;
    writer
        .flush()
        .map_err(|e| format!("failed flushing '{}': {e}", dest.display()))
}

/// Reads and validates all entries from a `.tar.zst` archive (rejecting path traversal).
pub(crate) fn read_tar_zst_entries(archive: &Path) -> Result<Vec<ArchiveEntry>, String> {
    let file = File::open(archive)
        .map_err(|e| format!("failed to open '{}': {e}", archive.display()))?;
    let decoder = zstd::stream::read::Decoder::new(BufReader::new(file))
        .map_err(|e| format!("failed to open zstd decoder for '{}': {e}", archive.display()))?;
    let mut tar_archive = tar::Archive::new(decoder);

    let mut out = Vec::new();
    let entries = tar_archive
        .entries()
        .map_err(|e| format!("failed reading tar entries from '{}': {e}", archive.display()))?;
    for entry_res in entries {
        let mut entry =
            entry_res.map_err(|e| format!("corrupt tar entry in '{}': {e}", archive.display()))?;
        let raw_path = entry
            .path()
            .map_err(|e| format!("invalid tar entry path: {e}"))?
            .to_string_lossy()
            .into_owned();
        let norm_path = normalize_archive_rel_path(&raw_path)?;
        let mode = entry.header().mode().unwrap_or(0o644) & 0o777;
        let kind = match entry.header().entry_type() {
            EntryType::Directory => ArchiveEntryKind::Directory,
            EntryType::Symlink => {
                let target = entry
                    .link_name()
                    .map_err(|e| format!("invalid symlink target: {e}"))?
                    .ok_or_else(|| format!("missing symlink target for '{norm_path}'"))?
                    .to_string_lossy()
                    .into_owned();
                ArchiveEntryKind::Symlink(target)
            }
            _ => {
                let mut data = Vec::new();
                entry
                    .read_to_end(&mut data)
                    .map_err(|e| format!("failed reading tar entry '{norm_path}': {e}"))?;
                ArchiveEntryKind::File(data)
            }
        };
        out.push(ArchiveEntry { path: norm_path, mode, kind });
    }
    Ok(out)
}

#[cfg(test)]
#[path = "archive_tests.rs"]
mod tests;
