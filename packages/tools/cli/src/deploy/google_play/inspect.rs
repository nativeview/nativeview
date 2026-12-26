//! Pre-upload & post-package Android artifact inspection for Google Play policy compliance.
//!
//! Reads `AndroidManifest.xml` inside `.apk` (`AndroidManifest.xml`) and `.aab`
//! (`base/manifest/AndroidManifest.xml` plus dynamic feature module manifests) via targeted
//! `Seek`-based [`crate::build::package::zip::read_zip_matching_entries`] (never expanding the
//! entire archive!) and parses real Android Binary XML (`AXML`), `aapt2` Protobuf `XmlNode`,
//! or plain text XML to reject `<uses-permission android:name="android.permission.REQUEST_INSTALL_PACKAGES"/>`
//! without false positives on comments or unrelated strings.

use std::path::Path;

use crate::build::package::zip::read_zip_matching_entries;

const REQUEST_INSTALL_PACKAGES: &str = "android.permission.REQUEST_INSTALL_PACKAGES";
/// Maximum uncompressed size of a single `AndroidManifest.xml` entry (16 MiB).
const MAX_ANDROID_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;
const MAX_PROTO_XML_DEPTH: usize = 64;

const RES_STRING_POOL_TYPE: u16 = 0x0001;
const RES_XML_TYPE: u16 = 0x0003;
const RES_XML_START_ELEMENT_TYPE: u16 = 0x0102;
const AXML_UTF8_FLAG: u32 = 1 << 8;
const AXML_TYPE_STRING: u8 = 0x03;

/// Android package container kind uploaded to Google Play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayArtifactKind {
    /// Play App Bundle (`.aab`).
    Bundle,
    /// Android Package (`.apk`).
    Apk,
}

fn is_uses_permission_tag(name: &str) -> bool {
    name.eq_ignore_ascii_case("uses-permission")
        || name.eq_ignore_ascii_case("uses-permission-sdk-23")
}

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let end = off.checked_add(2)?;
    let s = buf.get(off..end)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    let s = buf.get(off..end)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_i32_le(buf: &[u8], off: usize) -> Option<i32> {
    read_u32_le(buf, off).map(|v| v as i32)
}

fn decode_axml_utf8_len(buf: &[u8], pos: &mut usize) -> Option<usize> {
    let b0 = *buf.get(*pos)?;
    *pos = pos.checked_add(1)?;
    if (b0 & 0x80) != 0 {
        let b1 = *buf.get(*pos)?;
        *pos = pos.checked_add(1)?;
        Some((((b0 & 0x7F) as usize) << 8) | (b1 as usize))
    } else {
        Some(b0 as usize)
    }
}

fn decode_axml_utf16_len(buf: &[u8], pos: &mut usize) -> Option<usize> {
    let u0 = read_u16_le(buf, *pos)?;
    *pos = pos.checked_add(2)?;
    if (u0 & 0x8000) != 0 {
        let u1 = read_u16_le(buf, *pos)?;
        *pos = pos.checked_add(2)?;
        Some((((u0 & 0x7FFF) as usize) << 16) | (u1 as usize))
    } else {
        Some(u0 as usize)
    }
}

fn parse_axml_string_pool(chunk: &[u8], header_size: usize) -> Result<Vec<String>, String> {
    if header_size < 28 || chunk.len() < 28 {
        return Err("truncated AXML string pool header".to_owned());
    }
    let string_count = read_u32_le(chunk, 8).ok_or("truncated AXML stringCount")? as usize;
    let flags = read_u32_le(chunk, 16).ok_or("truncated AXML flags")?;
    let strings_start = read_u32_le(chunk, 20).ok_or("truncated AXML stringsStart")? as usize;
    if string_count > 1_000_000 || strings_start > chunk.len() {
        return Err("invalid AXML string pool bounds".to_owned());
    }
    let is_utf8 = (flags & AXML_UTF8_FLAG) != 0;
    let mut out = Vec::with_capacity(string_count.min(4096));
    for i in 0..string_count {
        let off_pos = header_size
            .checked_add(i.checked_mul(4).ok_or("AXML offset table overflow")?)
            .ok_or("AXML offset table overflow")?;
        let rel = read_u32_le(chunk, off_pos).ok_or("truncated AXML string offset")? as usize;
        let mut cur = strings_start
            .checked_add(rel)
            .ok_or("AXML string data offset overflow")?;
        if cur >= chunk.len() {
            return Err("AXML string offset out of bounds".to_owned());
        }
        let s = if is_utf8 {
            // UTF-8 strings have 2 length prefixes: UTF-16 char count, then UTF-8 byte count.
            let _utf16_chars = decode_axml_utf8_len(chunk, &mut cur)
                .ok_or("truncated AXML UTF-8 char length")?;
            let byte_len = decode_axml_utf8_len(chunk, &mut cur)
                .ok_or("truncated AXML UTF-8 byte length")?;
            let end = cur.checked_add(byte_len).ok_or("AXML UTF-8 string overflow")?;
            let slice = chunk.get(cur..end).ok_or("truncated AXML UTF-8 string bytes")?;
            String::from_utf8_lossy(slice).into_owned()
        } else {
            let char_len = decode_axml_utf16_len(chunk, &mut cur)
                .ok_or("truncated AXML UTF-16 length")?;
            let byte_len = char_len.checked_mul(2).ok_or("AXML UTF-16 string overflow")?;
            let end = cur.checked_add(byte_len).ok_or("AXML UTF-16 string overflow")?;
            let slice = chunk.get(cur..end).ok_or("truncated AXML UTF-16 string bytes")?;
            let units: Vec<u16> = slice
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            String::from_utf16_lossy(&units)
        };
        out.push(s);
    }
    Ok(out)
}

/// Parses an Android Binary XML (`AXML`, `RES_XML_TYPE = 0x0003`) buffer and returns `Ok(true)`
/// iff a `<uses-permission>` or `<uses-permission-sdk-23>` start element declares
/// `android:name="android.permission.REQUEST_INSTALL_PACKAGES"`.
fn parse_axml_declares_request_install(bytes: &[u8]) -> Result<bool, String> {
    if bytes.len() < 8 {
        return Err("AXML buffer too short".to_owned());
    }
    let root_type = read_u16_le(bytes, 0).ok_or("truncated AXML root type")?;
    let root_hdr = read_u16_le(bytes, 2).ok_or("truncated AXML root header size")? as usize;
    let root_size = read_u32_le(bytes, 4).ok_or("truncated AXML root size")? as usize;
    if root_type != RES_XML_TYPE || root_hdr < 8 || root_size > bytes.len() || root_size < root_hdr {
        return Err("invalid AXML root chunk header".to_owned());
    }

    let mut strings: Vec<String> = Vec::new();
    let mut pos = root_hdr;
    while pos < root_size {
        if pos.checked_add(8).is_none_or(|e| e > root_size) {
            return Err("truncated AXML child chunk header".to_owned());
        }
        let chunk_type = read_u16_le(bytes, pos).ok_or("truncated AXML chunk type")?;
        let header_size = read_u16_le(bytes, pos + 2).ok_or("truncated AXML chunk header size")? as usize;
        let chunk_size = read_u32_le(bytes, pos + 4).ok_or("truncated AXML chunk size")? as usize;
        let chunk_end = pos.checked_add(chunk_size).ok_or("AXML chunk size overflow")?;
        if chunk_size < 8 || header_size < 8 || header_size > chunk_size || chunk_end > root_size {
            return Err("invalid AXML chunk bounds".to_owned());
        }
        let chunk = &bytes[pos..chunk_end];

        match chunk_type {
            RES_STRING_POOL_TYPE => {
                strings = parse_axml_string_pool(chunk, header_size)?;
            }
            RES_XML_START_ELEMENT_TYPE => {
                let ext = header_size;
                if ext.checked_add(20).is_none_or(|e| e > chunk.len()) {
                    return Err("truncated AXML start element".to_owned());
                }
                let name_idx = read_i32_le(chunk, ext + 4).ok_or("truncated AXML elem name")?;
                let attr_start = read_u16_le(chunk, ext + 8).ok_or("truncated AXML attrStart")? as usize;
                let attr_size = read_u16_le(chunk, ext + 10).ok_or("truncated AXML attrSize")? as usize;
                let attr_count = read_u16_le(chunk, ext + 12).ok_or("truncated AXML attrCount")? as usize;

                let elem_name = usize::try_from(name_idx)
                    .ok()
                    .and_then(|idx| strings.get(idx))
                    .map(String::as_str);

                if elem_name.is_some_and(is_uses_permission_tag) && attr_size >= 20 {
                    let attrs_base = ext.checked_add(attr_start).ok_or("AXML attrStart overflow")?;
                    for i in 0..attr_count {
                        let a_off = attrs_base
                            .checked_add(i.checked_mul(attr_size).ok_or("AXML attr offset overflow")?)
                            .ok_or("AXML attr offset overflow")?;
                        if a_off.checked_add(20).is_none_or(|e| e > chunk.len()) {
                            return Err("truncated AXML attribute".to_owned());
                        }
                        let a_name_idx = read_i32_le(chunk, a_off + 4).ok_or("truncated attr name")?;
                        let a_raw_val = read_i32_le(chunk, a_off + 8).ok_or("truncated attr raw")?;
                        let data_type = chunk[a_off + 15];
                        let data_u32 = read_u32_le(chunk, a_off + 16).ok_or("truncated attr data")?;

                        let attr_name = usize::try_from(a_name_idx)
                            .ok()
                            .and_then(|idx| strings.get(idx))
                            .map(String::as_str);
                        if !attr_name.is_some_and(|n| n.eq_ignore_ascii_case("name")) {
                            continue;
                        }
                        let val_str = usize::try_from(a_raw_val)
                            .ok()
                            .and_then(|idx| strings.get(idx))
                            .or_else(|| {
                                (data_type == AXML_TYPE_STRING)
                                    .then(|| strings.get(data_u32 as usize))
                                    .flatten()
                            })
                            .map(String::as_str);
                        if val_str.is_some_and(|v| v.eq_ignore_ascii_case(REQUEST_INSTALL_PACKAGES)) {
                            return Ok(true);
                        }
                    }
                }
            }
            _ => {}
        }
        pos = chunk_end;
    }
    Ok(false)
}

fn read_proto_varint(buf: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut val = 0u64;
    let mut shift = 0u32;
    for _ in 0..10 {
        let byte = *buf.get(*pos).ok_or("truncated protobuf varint")?;
        *pos = pos.checked_add(1).ok_or("protobuf offset overflow")?;
        val |= u64::from(byte & 0x7F) << shift;
        if (byte & 0x80) == 0 {
            return Ok(val);
        }
        shift += 7;
        if shift >= 64 {
            return Err("protobuf varint overflow".to_owned());
        }
    }
    Err("unterminated protobuf varint".to_owned())
}

fn skip_proto_field(buf: &[u8], pos: &mut usize, wire_type: u64) -> Result<(), String> {
    match wire_type {
        0 => {
            let _ = read_proto_varint(buf, pos)?;
            Ok(())
        }
        1 => {
            *pos = pos
                .checked_add(8)
                .filter(|&e| e <= buf.len())
                .ok_or("truncated protobuf 64-bit field")?;
            Ok(())
        }
        2 => {
            let len = usize::try_from(read_proto_varint(buf, pos)?)
                .map_err(|_| "protobuf length overflow")?;
            *pos = pos
                .checked_add(len)
                .filter(|&e| e <= buf.len())
                .ok_or("truncated protobuf length-delimited field")?;
            Ok(())
        }
        5 => {
            *pos = pos
                .checked_add(4)
                .filter(|&e| e <= buf.len())
                .ok_or("truncated protobuf 32-bit field")?;
            Ok(())
        }
        other => Err(format!("invalid protobuf wire type {other}")),
    }
}

fn read_proto_bytes<'a>(buf: &'a [u8], pos: &mut usize) -> Result<&'a [u8], String> {
    let len = usize::try_from(read_proto_varint(buf, pos)?)
        .map_err(|_| "protobuf length overflow")?;
    let end = pos.checked_add(len).ok_or("protobuf slice overflow")?;
    let slice = buf.get(*pos..end).ok_or("truncated protobuf bytes")?;
    *pos = end;
    Ok(slice)
}

/// Parses `aapt.pb.XmlAttribute` matching official Android AAPT2 `Resources.proto`:
/// `namespace_uri = 1`, `name = 2`, `value = 3`, `source = 4`, `resource_id = 5`, `compiled_item = 6`.
fn parse_proto_xml_attribute(buf: &[u8]) -> Result<(Option<&str>, Option<&str>), String> {
    let mut pos = 0usize;
    let mut name = None;
    let mut value = None;
    while pos < buf.len() {
        let tag = read_proto_varint(buf, &mut pos)?;
        let field_num = tag >> 3;
        let wire_type = tag & 0x07;
        match (field_num, wire_type) {
            (2, 2) => {
                let raw = read_proto_bytes(buf, &mut pos)?;
                name = std::str::from_utf8(raw).ok();
            }
            (3, 2) => {
                let raw = read_proto_bytes(buf, &mut pos)?;
                value = std::str::from_utf8(raw).ok();
            }
            _ => skip_proto_field(buf, &mut pos, wire_type)?,
        }
    }
    Ok((name, value))
}

/// Parses `aapt.pb.XmlElement` matching official Android AAPT2 `Resources.proto`:
/// `namespace_declaration = 1`, `namespace_uri = 2`, `name = 3`, `attribute = 4`, `child = 5`.
fn parse_proto_xml_element(buf: &[u8], depth: usize) -> Result<bool, String> {
    if depth > MAX_PROTO_XML_DEPTH {
        return Err("protobuf AndroidManifest.xml nesting exceeds safety limit".to_owned());
    }
    let mut pos = 0usize;
    let mut elem_name: Option<&str> = None;
    let mut attrs: Vec<&[u8]> = Vec::new();
    let mut children: Vec<&[u8]> = Vec::new();

    while pos < buf.len() {
        let tag = read_proto_varint(buf, &mut pos)?;
        let field_num = tag >> 3;
        let wire_type = tag & 0x07;
        match (field_num, wire_type) {
            (3, 2) => {
                let raw = read_proto_bytes(buf, &mut pos)?;
                elem_name = std::str::from_utf8(raw).ok();
            }
            (4, 2) => attrs.push(read_proto_bytes(buf, &mut pos)?),
            (5, 2) => children.push(read_proto_bytes(buf, &mut pos)?),
            _ => skip_proto_field(buf, &mut pos, wire_type)?,
        }
    }

    if elem_name.is_some_and(is_uses_permission_tag) {
        for raw_attr in attrs {
            let (a_name, a_val) = parse_proto_xml_attribute(raw_attr)?;
            if a_name.is_some_and(|n| n.eq_ignore_ascii_case("name"))
                && a_val.is_some_and(|v| v.eq_ignore_ascii_case(REQUEST_INSTALL_PACKAGES))
            {
                return Ok(true);
            }
        }
    }

    for child in children {
        if parse_proto_xml_node(child, depth + 1)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Parses `aapt.pb.XmlNode` (`field 1 = element`).
fn parse_proto_xml_node(buf: &[u8], depth: usize) -> Result<bool, String> {
    if depth > MAX_PROTO_XML_DEPTH {
        return Err("protobuf AndroidManifest.xml nesting exceeds safety limit".to_owned());
    }
    let mut pos = 0usize;
    let mut saw_element = false;
    while pos < buf.len() {
        let tag = read_proto_varint(buf, &mut pos)?;
        let field_num = tag >> 3;
        let wire_type = tag & 0x07;
        if field_num == 1 && wire_type == 2 {
            saw_element = true;
            let elem_bytes = read_proto_bytes(buf, &mut pos)?;
            if parse_proto_xml_element(elem_bytes, depth + 1)? {
                return Ok(true);
            }
        } else {
            skip_proto_field(buf, &mut pos, wire_type)?;
        }
    }
    if depth == 0 && !saw_element {
        return Err("protobuf AndroidManifest.xml missing root XmlElement".to_owned());
    }
    Ok(false)
}

fn parse_text_xml_declares_request_install(xml: &str) -> bool {
    let mut rest = xml;
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt + 1..];
        if let Some(after_comment) = rest.strip_prefix("!--") {
            let Some(end) = after_comment.find("-->") else { break };
            rest = &after_comment[end + 3..];
            continue;
        }
        let Some(gt) = rest.find('>') else { break };
        let tag = &rest[..gt];
        rest = &rest[gt + 1..];
        let tag_name = tag
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_end_matches('/');
        if !is_uses_permission_tag(tag_name) {
            continue;
        }
        if let Some(val) = extract_xml_name_attr(tag)
            && val.eq_ignore_ascii_case(REQUEST_INSTALL_PACKAGES)
        {
            return true;
        }
    }
    false
}

fn extract_xml_name_attr(tag: &str) -> Option<&str> {
    let bytes = tag.as_bytes();
    for i in 0..bytes.len() {
        if bytes.len().saturating_sub(i) < 4 {
            break;
        }
        if !bytes[i..i + 4].eq_ignore_ascii_case(b"name") {
            continue;
        }
        let left_ok = i == 0 || bytes[i - 1].is_ascii_whitespace() || bytes[i - 1] == b':';
        if !left_ok {
            continue;
        }
        let mut j = i + 4;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() || bytes[j] != b'=' {
            continue;
        }
        j += 1;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() {
            return None;
        }
        let quote = bytes[j];
        if quote != b'"' && quote != b'\'' {
            continue;
        }
        let rest = &tag[j + 1..];
        let end = rest.find(quote as char)?;
        return Some(&rest[..end]);
    }
    None
}

/// Parses an `AndroidManifest.xml` payload (AXML binary XML, `aapt2` Protobuf `XmlNode`, or
/// plain text XML) and returns `Ok(true)` iff `<uses-permission android:name="android.permission.REQUEST_INSTALL_PACKAGES"/>`
/// is declared.
pub(crate) fn manifest_declares_request_install_packages(bytes: &[u8]) -> Result<bool, String> {
    if bytes.is_empty() {
        return Err("AndroidManifest.xml is empty".to_owned());
    }
    // 1. Android Binary XML (AXML) starts with RES_XML_TYPE (0x0003) + headerSize >= 8.
    if bytes.len() >= 8 && read_u16_le(bytes, 0) == Some(RES_XML_TYPE) {
        return parse_axml_declares_request_install(bytes);
    }
    // 2. Plain text XML (after optional UTF-8 BOM / whitespace).
    let trimmed = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if let Some(first_non_ws) = trimmed.iter().copied().find(|b| !b.is_ascii_whitespace())
        && first_non_ws == b'<'
        && let Ok(xml) = std::str::from_utf8(trimmed)
    {
        return Ok(parse_text_xml_declares_request_install(xml));
    }
    // 3. Protobuf `aapt.pb.XmlNode` (used in `.aab` `base/manifest/AndroidManifest.xml`).
    parse_proto_xml_node(bytes, 0)
}

/// Convenience predicate returning `true` when `AndroidManifest.xml` declares
/// `android.permission.REQUEST_INSTALL_PACKAGES` (or fails parsing).
#[cfg(test)]
#[must_use]
pub(crate) fn manifest_bytes_contain_request_install_packages(bytes: &[u8]) -> bool {
    manifest_declares_request_install_packages(bytes).unwrap_or(true)
}

fn is_target_manifest_entry(entry_path: &str, kind: PlayArtifactKind) -> bool {
    match kind {
        PlayArtifactKind::Apk => entry_path.eq_ignore_ascii_case("AndroidManifest.xml"),
        PlayArtifactKind::Bundle => {
            if entry_path.eq_ignore_ascii_case("base/manifest/AndroidManifest.xml") {
                return true;
            }
            let mut parts = entry_path.split('/');
            matches!(
                (parts.next(), parts.next(), parts.next(), parts.next()),
                (Some(module), Some(mid), Some(file), None)
                    if !module.is_empty()
                        && module != "."
                        && module != ".."
                        && mid.eq_ignore_ascii_case("manifest")
                        && file.eq_ignore_ascii_case("AndroidManifest.xml")
            )
        }
    }
}

/// Inspects a packaged `.aab` or `.apk` ZIP archive on disk (reading ONLY `AndroidManifest.xml`
/// entries via targeted `Seek` without expanding the archive) and rejects it if any merged
/// `AndroidManifest.xml` declares `android.permission.REQUEST_INSTALL_PACKAGES`.
pub(crate) fn inspect_play_artifact_manifest(
    path: &Path,
    kind: PlayArtifactKind,
) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!(
            "Google Play deploy artifact not found on disk: '{}'",
            path.display()
        ));
    }
    let entries = read_zip_matching_entries(path, MAX_ANDROID_MANIFEST_BYTES, |entry_path| {
        is_target_manifest_entry(entry_path, kind)
    })
    .map_err(|e| {
        format!(
            "failed to inspect Google Play artifact '{}' as ZIP archive: {e}",
            path.display()
        )
    })?;

    if entries.is_empty() {
        let expected = match kind {
            PlayArtifactKind::Bundle => "base/manifest/AndroidManifest.xml",
            PlayArtifactKind::Apk => "AndroidManifest.xml",
        };
        return Err(format!(
            "Google Play artifact '{}' is missing required '{expected}' entry inside archive",
            path.display()
        ));
    }
    if kind == PlayArtifactKind::Bundle
        && !entries
            .iter()
            .any(|e| e.path.eq_ignore_ascii_case("base/manifest/AndroidManifest.xml"))
    {
        return Err(format!(
            "Google Play app bundle '{}' is missing required 'base/manifest/AndroidManifest.xml' entry",
            path.display()
        ));
    }

    for entry in &entries {
        let has_forbidden =
            manifest_declares_request_install_packages(&entry.data).map_err(|e| {
                format!(
                    "failed to parse '{}' inside '{}': {e}",
                    entry.path,
                    path.display()
                )
            })?;
        if has_forbidden {
            return Err(format!(
                "refusing Google Play upload/package for '{}': merged '{}' declares forbidden permission \
                 `android.permission.REQUEST_INSTALL_PACKAGES` (use `[android.updater].distribution = \"play\"` \
                 for Google Play builds and remove direct APK install permissions)",
                path.display(),
                entry.path
            ));
        }
    }

    Ok(())
}
