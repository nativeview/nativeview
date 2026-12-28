//! Hardened POSIX/USTAR/PAX/GNU-LongName tar + zstd stream extractor with strict path traversal,
//! symlink/hardlink containment, per-file, total-byte, and entry-count bounds.

#![cfg(feature = "native")]

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path};

use crate::error::UpdaterError;
use crate::native::materialize::{
    MAX_EXTRACTED_FILES, MAX_EXTRACTED_TOTAL_BYTES, MAX_SINGLE_FILE_BYTES, validate_archive_rel_path,
};

/// Securely decompresses and extracts a `.tar.zst` archive into `dest_root`.
pub(crate) fn extract_tar_zst_secure(archive_path: &Path, dest_root: &Path) -> Result<(), UpdaterError> {
    let file = File::open(archive_path)?;
    let decoder = zstd::stream::read::Decoder::new(file)
        .map_err(|e| UpdaterError::InvalidArg(format!("invalid zstd stream: {e}")))?;
    extract_tar_reader_secure(decoder, dest_root)
}

fn extract_tar_reader_secure<R: Read>(mut reader: R, dest_root: &Path) -> Result<(), UpdaterError> {
    let mut header = [0u8; 512];
    let mut pending_long_name: Option<String> = None;
    let mut pending_long_link: Option<String> = None;
    let mut pending_pax_path: Option<String> = None;
    let mut pending_pax_link: Option<String> = None;
    let mut pending_pax_size: Option<u64> = None;
    let mut entry_count = 0usize;
    let mut total_written = 0u64;

    loop {
        if !read_exact_or_eof(&mut reader, &mut header)? {
            break;
        }
        if header.iter().all(|&b| b == 0) {
            break;
        }
        verify_tar_checksum(&header)?;

        let typeflag = header[156];
        let raw_size = parse_tar_size(&header[124..136])?;
        let name_field = read_cstr(&header[0..100])?;
        let prefix_field = read_cstr(&header[345..500])?;
        let link_field = read_cstr(&header[157..257])?;
        let size = pending_pax_size.take().unwrap_or(raw_size);

        if typeflag == b'L' || typeflag == b'K' || typeflag == b'x' || typeflag == b'g' {
            if size > 64 * 1024 {
                return Err(UpdaterError::PayloadTooLarge {
                    actual: size,
                    max: 64 * 1024,
                });
            }
            let mut meta_buf = vec![0u8; size as usize];
            reader.read_exact(&mut meta_buf)?;
            skip_tar_padding(&mut reader, size)?;
            match typeflag {
                b'L' => {
                    pending_long_name = Some(
                        core::str::from_utf8(trim_trailing_nul(&meta_buf))
                            .map_err(|_| UpdaterError::InvalidArg("non-UTF-8 GNU long name".into()))?
                            .to_owned(),
                    );
                }
                b'K' => {
                    pending_long_link = Some(
                        core::str::from_utf8(trim_trailing_nul(&meta_buf))
                            .map_err(|_| UpdaterError::InvalidArg("non-UTF-8 GNU long link".into()))?
                            .to_owned(),
                    );
                }
                b'x' => parse_pax_records(
                    &meta_buf,
                    &mut pending_pax_path,
                    &mut pending_pax_link,
                    &mut pending_pax_size,
                )?,
                _ => {}
            }
            continue;
        }

        entry_count += 1;
        if entry_count > MAX_EXTRACTED_FILES {
            return Err(UpdaterError::PayloadTooLarge {
                actual: entry_count as u64,
                max: MAX_EXTRACTED_FILES as u64,
            });
        }

        let entry_name = pending_pax_path
            .take()
            .or_else(|| pending_long_name.take())
            .unwrap_or_else(|| {
                if prefix_field.is_empty() {
                    name_field
                } else {
                    format!("{prefix_field}/{name_field}")
                }
            });
        let link_name = pending_pax_link
            .take()
            .or_else(|| pending_long_link.take())
            .unwrap_or(link_field);

        let rel = validate_archive_rel_path(entry_name.trim_end_matches('/'))?;
        if rel.as_os_str().is_empty() {
            skip_tar_data_and_padding(&mut reader, size)?;
            continue;
        }
        let target_path = dest_root.join(&rel);
        ensure_no_symlink_ancestors(dest_root, &rel)?;

        match typeflag {
            b'5' => {
                fs::create_dir_all(&target_path)?;
                skip_tar_data_and_padding(&mut reader, size)?;
            }
            b'0' | 0 => {
                if size > MAX_SINGLE_FILE_BYTES {
                    return Err(UpdaterError::PayloadTooLarge {
                        actual: size,
                        max: MAX_SINGLE_FILE_BYTES,
                    });
                }
                total_written = total_written
                    .checked_add(size)
                    .ok_or(UpdaterError::PayloadTooLarge {
                        actual: u64::MAX,
                        max: MAX_EXTRACTED_TOTAL_BYTES,
                    })?;
                if total_written > MAX_EXTRACTED_TOTAL_BYTES {
                    return Err(UpdaterError::PayloadTooLarge {
                        actual: total_written,
                        max: MAX_EXTRACTED_TOTAL_BYTES,
                    });
                }
                if let Some(parent) = target_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut out = File::create(&target_path)?;
                copy_exact_bounded(&mut reader, &mut out, size)?;
                out.sync_all()?;
                skip_tar_padding(&mut reader, size)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mode = parse_tar_octal(&header[100..108]).unwrap_or(0o644);
                    let safe_mode = if (mode & 0o111) != 0 { 0o755 } else { 0o644 };
                    let _ = fs::set_permissions(&target_path, fs::Permissions::from_mode(safe_mode));
                }
            }
            b'2' => {
                skip_tar_data_and_padding(&mut reader, size)?;
                validate_contained_symlink(&rel, &link_name)?;
                if let Some(parent) = target_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                #[cfg(unix)]
                {
                    if target_path.exists() || target_path.symlink_metadata().is_ok() {
                        let _ = fs::remove_file(&target_path);
                    }
                    std::os::unix::fs::symlink(&link_name, &target_path)?;
                }
                #[cfg(not(unix))]
                {
                    return Err(UpdaterError::Unsupported(format!(
                        "symlink entry `{entry_name}` unsupported on this OS"
                    )));
                }
            }
            b'1' => {
                skip_tar_data_and_padding(&mut reader, size)?;
                let link_rel = validate_archive_rel_path(&link_name)?;
                let link_target = dest_root.join(&link_rel);
                if !link_target.is_file() {
                    return Err(UpdaterError::InvalidArg(format!(
                        "tar hardlink `{entry_name}` target `{link_name}` missing or not a file"
                    )));
                }
                if let Some(parent) = target_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::hard_link(&link_target, &target_path)?;
            }
            other => {
                return Err(UpdaterError::InvalidArg(format!(
                    "disallowed tar entry type `{}` for `{entry_name}`",
                    other as char
                )));
            }
        }
    }
    Ok(())
}

fn validate_contained_symlink(entry_rel: &Path, link_target: &str) -> Result<(), UpdaterError> {
    if link_target.is_empty()
        || link_target.starts_with('/')
        || link_target.starts_with('\\')
        || link_target.contains('\\')
        || link_target.bytes().any(|b| b == 0 || b < 0x20 || b == 0x7f)
    {
        return Err(UpdaterError::InvalidArg(format!(
            "tar symlink target `{link_target}` must be a safe relative path"
        )));
    }
    let mut stack: Vec<std::ffi::OsString> = entry_rel
        .parent()
        .map(|p| {
            p.components()
                .filter_map(|c| match c {
                    Component::Normal(s) => Some(s.to_os_string()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    for comp in Path::new(link_target).components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => stack.push(seg.to_os_string()),
            Component::ParentDir => {
                if stack.pop().is_none() {
                    return Err(UpdaterError::InvalidArg(format!(
                        "tar symlink `{}` -> `{link_target}` escapes extraction root",
                        entry_rel.display()
                    )));
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(UpdaterError::InvalidArg(format!(
                    "tar symlink target `{link_target}` escapes extraction root"
                )));
            }
        }
    }
    Ok(())
}

fn ensure_no_symlink_ancestors(root: &Path, rel: &Path) -> Result<(), UpdaterError> {
    let mut cur = root.to_path_buf();
    if let Some(parent) = rel.parent() {
        for comp in parent.components() {
            if let Component::Normal(seg) = comp {
                cur.push(seg);
                if let Ok(meta) = fs::symlink_metadata(&cur)
                    && meta.file_type().is_symlink()
                {
                    return Err(UpdaterError::InvalidArg(format!(
                        "archive extraction refused traversing symlink directory `{}`",
                        cur.display()
                    )));
                }
            }
        }
    }
    Ok(())
}

fn read_exact_or_eof<R: Read>(r: &mut R, buf: &mut [u8]) -> Result<bool, UpdaterError> {
    let mut off = 0;
    while off < buf.len() {
        match r.read(&mut buf[off..]) {
            Ok(0) if off == 0 => return Ok(false),
            Ok(0) => {
                return Err(UpdaterError::InvalidArg(
                    "unexpected EOF in tar header".into(),
                ));
            }
            Ok(n) => off += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(true)
}

fn verify_tar_checksum(hdr: &[u8; 512]) -> Result<(), UpdaterError> {
    let stored = parse_tar_octal(&hdr[148..156])?;
    let mut unsigned_sum = 0u64;
    let mut signed_sum = 0i64;
    for (i, &b) in hdr.iter().enumerate() {
        let v = if (148..156).contains(&i) { b' ' } else { b };
        unsigned_sum += u64::from(v);
        signed_sum += i64::from(v as i8);
    }
    if stored != unsigned_sum && stored != signed_sum as u64 {
        return Err(UpdaterError::InvalidArg("tar header checksum mismatch".into()));
    }
    Ok(())
}

fn parse_tar_octal(field: &[u8]) -> Result<u64, UpdaterError> {
    let s = core::str::from_utf8(field)
        .map_err(|_| UpdaterError::InvalidArg("non-UTF-8 tar octal field".into()))?
        .trim_matches(|c: char| c == '\0' || c == ' ');
    if s.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(s, 8)
        .map_err(|_| UpdaterError::InvalidArg(format!("invalid tar octal value `{s}`")))
}

fn parse_tar_size(field: &[u8]) -> Result<u64, UpdaterError> {
    if field.first().copied() == Some(0x80) {
        let mut val = 0u64;
        for &b in &field[field.len().saturating_sub(8)..] {
            val = (val << 8) | u64::from(b);
        }
        return Ok(val);
    }
    parse_tar_octal(field)
}

fn read_cstr(field: &[u8]) -> Result<String, UpdaterError> {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    core::str::from_utf8(&field[..end])
        .map(str::to_owned)
        .map_err(|_| UpdaterError::InvalidArg("non-UTF-8 tar header string".into()))
}

fn trim_trailing_nul(mut bytes: &[u8]) -> &[u8] {
    while let Some(&0) = bytes.last() {
        bytes = &bytes[..bytes.len() - 1];
    }
    bytes
}

fn parse_pax_records(
    raw: &[u8],
    path_out: &mut Option<String>,
    link_out: &mut Option<String>,
    size_out: &mut Option<u64>,
) -> Result<(), UpdaterError> {
    let mut rest = raw;
    while !rest.is_empty() {
        let Some(sp) = rest.iter().position(|&b| b == b' ') else {
            break;
        };
        let len_str = core::str::from_utf8(&rest[..sp])
            .map_err(|_| UpdaterError::InvalidArg("invalid PAX record length".into()))?;
        let rec_len: usize = len_str
            .parse()
            .map_err(|_| UpdaterError::InvalidArg("invalid PAX record length".into()))?;
        if rec_len == 0 || rec_len > rest.len() || rec_len <= sp + 1 {
            return Err(UpdaterError::InvalidArg("malformed PAX record length".into()));
        }
        let body = &rest[sp + 1..rec_len];
        let body = body.strip_suffix(b"\n").unwrap_or(body);
        if let Ok(kv) = core::str::from_utf8(body)
            && let Some((k, v)) = kv.split_once('=')
        {
            match k {
                "path" => *path_out = Some(v.to_owned()),
                "linkpath" => *link_out = Some(v.to_owned()),
                "size" => *size_out = v.parse::<u64>().ok(),
                _ => {}
            }
        }
        rest = &rest[rec_len..];
    }
    Ok(())
}

fn copy_exact_bounded<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    mut remaining: u64,
) -> Result<(), UpdaterError> {
    let mut buf = [0u8; 16 * 1024];
    while remaining > 0 {
        let want = (remaining as usize).min(buf.len());
        let n = reader.read(&mut buf[..want])?;
        if n == 0 {
            return Err(UpdaterError::InvalidArg("unexpected EOF in tar entry data".into()));
        }
        writer.write_all(&buf[..n])?;
        remaining -= n as u64;
    }
    Ok(())
}

fn skip_tar_padding<R: Read>(reader: &mut R, size: u64) -> Result<(), UpdaterError> {
    let rem = (size % 512) as usize;
    if rem != 0 {
        let mut pad = [0u8; 512];
        reader.read_exact(&mut pad[..512 - rem])?;
    }
    Ok(())
}

fn skip_tar_data_and_padding<R: Read>(reader: &mut R, size: u64) -> Result<(), UpdaterError> {
    if size > 0 {
        let mut sink = io::sink();
        copy_exact_bounded(reader, &mut sink, size)?;
    }
    skip_tar_padding(reader, size)
}
