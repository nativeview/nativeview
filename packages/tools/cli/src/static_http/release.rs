//! Production-faithful HTTP response negotiation for `nv serve --release`:
//! - `Accept-Encoding` + `Available-Dictionary` negotiation (`.dcb` -> `.br` -> `.gz` -> raw)
//! - `Cache-Control: public, max-age=31536000, immutable` for hashed `/assets/*` files
//! - `Cache-Control: public, max-age=0, must-revalidate` + strong `ETag` (`304 Not Modified`)
//! - `Use-As-Dictionary` on `.wasm` and `Link` Early Hints on HTML when `assets.manifest.json`
//!   is present.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};

use nativeview_tables::client_hints::{
    SSR_ACCEPT_CH_HEADER, SSR_CRITICAL_CH_HEADER, SSR_VARY_HEADER,
};
use nativeview_web_pack::compress::content_hash_12;
use nativeview_web_pack::dictionary::parse_available_dictionary_header;
use nativeview_web_pack::hosting::{
    IMMUTABLE_CACHE_CONTROL, REVALIDATE_CACHE_CONTROL, VARY_ENCODING_AND_DICTIONARY,
};
use nativeview_web_pack::manifest::{ASSET_MANIFEST_FILENAME, AssetManifest};

use super::{mime_type_for, write_not_found};

#[derive(Debug, Default)]
pub(super) struct RequestHeaders {
    pub host: Option<String>,
    pub accept_encoding: Option<String>,
    pub available_dictionary: Option<String>,
    pub if_none_match: Option<String>,
}

pub(super) fn write_release_response(
    stream: &mut TcpStream,
    root: &Path,
    path_only: &str,
    status: &str,
    resolved: Option<&Path>,
    req_headers: &RequestHeaders,
    is_head: bool,
) -> io::Result<()> {
    let Some(resolved) = resolved else {
        return write_not_found(stream, is_head);
    };
    let manifest = load_asset_manifest(root);
    let rel_path = relative_slash_path(root, resolved);
    let mime = mime_type_for(resolved);
    let is_html = mime.starts_with("text/html");
    let is_ok = status.starts_with("200");

    let (body, encoding) = if is_ok {
        match negotiate_body(root, resolved, rel_path.as_deref(), manifest.as_ref(), req_headers) {
            Some(pair) => pair,
            None => return write_not_found(stream, is_head),
        }
    } else {
        match fs::read(resolved) {
            Ok(bytes) => (bytes, None),
            Err(_) => return write_not_found(stream, is_head),
        }
    };

    let cache_control = if is_ok && is_immutable_asset(path_only, rel_path.as_deref(), manifest.as_ref()) {
        IMMUTABLE_CACHE_CONTROL
    } else {
        REVALIDATE_CACHE_CONTROL
    };

    let hash = content_hash_12(&body);
    let etag = match encoding {
        Some(enc) => format!("\"{hash}-{enc}\""),
        None => format!("\"{hash}\""),
    };

    let vary = if is_html {
        format!("{VARY_ENCODING_AND_DICTIONARY}, {SSR_VARY_HEADER}")
    } else {
        VARY_ENCODING_AND_DICTIONARY.to_owned()
    };

    let use_as_dict = manifest
        .as_ref()
        .filter(|m| is_manifest_wasm(m, rel_path.as_deref()))
        .and_then(|m| m.use_as_dictionary_header("/"));

    let link_header = if is_html {
        manifest
            .as_ref()
            .map(|m| m.early_hints_link_header("/"))
            .filter(|s| !s.is_empty())
    } else {
        None
    };

    if is_ok
        && let Some(inm) = req_headers.if_none_match.as_deref()
        && etag_matches(inm, &etag)
    {
        let mut hdr = String::with_capacity(256);
        let _ = write!(
            hdr,
            "HTTP/1.1 304 Not Modified\r\nETag: {etag}\r\nCache-Control: {cache_control}\r\nVary: {vary}\r\n"
        );
        if let Some(ref uad) = use_as_dict {
            let _ = write!(hdr, "Use-As-Dictionary: {uad}\r\n");
        }
        if let Some(ref link) = link_header {
            let _ = write!(hdr, "Link: {link}\r\n");
        }
        hdr.push_str("Content-Length: 0\r\nConnection: close\r\n\r\n");
        return stream.write_all(hdr.as_bytes());
    }

    let mut hdr = String::with_capacity(384);
    let _ = write!(
        hdr,
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n",
        body.len()
    );
    if let Some(enc) = encoding {
        let _ = write!(hdr, "Content-Encoding: {enc}\r\n");
    }
    let _ = write!(
        hdr,
        "ETag: {etag}\r\nCache-Control: {cache_control}\r\nVary: {vary}\r\n"
    );
    if is_html {
        let _ = write!(
            hdr,
            "Accept-CH: {SSR_ACCEPT_CH_HEADER}\r\nCritical-CH: {SSR_CRITICAL_CH_HEADER}\r\n"
        );
    }
    if let Some(ref uad) = use_as_dict {
        let _ = write!(hdr, "Use-As-Dictionary: {uad}\r\n");
    }
    if let Some(ref link) = link_header {
        let _ = write!(hdr, "Link: {link}\r\n");
    }
    hdr.push_str("Connection: close\r\n\r\n");

    stream.write_all(hdr.as_bytes())?;
    if !is_head {
        stream.write_all(&body)?;
    }
    Ok(())
}

fn negotiate_body(
    root: &Path,
    resolved: &Path,
    rel_path: Option<&str>,
    manifest: Option<&AssetManifest>,
    req_headers: &RequestHeaders,
) -> Option<(Vec<u8>, Option<&'static str>)> {
    let accept = req_headers.accept_encoding.as_deref().unwrap_or("");

    // 1. RFC 9842 Dictionary-Compressed Brotli (`dcb`) when client advertises both `dcb` and a
    //    matching `Available-Dictionary` SHA-256 present in `assets.manifest.json`.
    if accepts_encoding(accept, "dcb")
        && let Some(raw_dict) = req_headers.available_dictionary.as_deref()
        && let Some(dict_sha256) = parse_available_dictionary_header(raw_dict)
        && let Some(m) = manifest
        && is_manifest_wasm(m, rel_path)
        && let Some(dict_rec) = m.find_dictionary(&dict_sha256)
        && let Ok(dcb_bytes) = fs::read(root.join(&dict_rec.dcb_path))
    {
        return Some((dcb_bytes, Some("dcb")));
    }

    // 2. Precompressed Brotli (`.br`).
    if accepts_encoding(accept, "br")
        && let Ok(br_bytes) = fs::read(append_ext(resolved, ".br"))
    {
        return Some((br_bytes, Some("br")));
    }

    // 3. Precompressed Gzip (`.gz`).
    if accepts_encoding(accept, "gzip")
        && let Ok(gz_bytes) = fs::read(append_ext(resolved, ".gz"))
    {
        return Some((gz_bytes, Some("gzip")));
    }

    // 4. Uncompressed raw file.
    fs::read(resolved).ok().map(|raw| (raw, None))
}

fn load_asset_manifest(root: &Path) -> Option<AssetManifest> {
    let raw = fs::read_to_string(root.join(ASSET_MANIFEST_FILENAME)).ok()?;
    AssetManifest::from_json(&raw).ok()
}

fn relative_slash_path(root: &Path, file: &Path) -> Option<String> {
    let rel = file.strip_prefix(root).ok()?;
    let mut parts = Vec::new();
    for comp in rel.components() {
        parts.push(comp.as_os_str().to_str()?);
    }
    Some(parts.join("/"))
}

fn is_manifest_wasm(manifest: &AssetManifest, rel_path: Option<&str>) -> bool {
    let Some(rel) = rel_path else {
        return false;
    };
    manifest
        .wasm
        .as_ref()
        .is_some_and(|w| w.path.trim_start_matches('/') == rel)
}

fn is_immutable_asset(
    path_only: &str,
    rel_path: Option<&str>,
    manifest: Option<&AssetManifest>,
) -> bool {
    if path_only.starts_with("/assets/") {
        return true;
    }
    let Some(rel) = rel_path else {
        return false;
    };
    let Some(m) = manifest else {
        return false;
    };
    m.code_records()
        .any(|(_, r)| r.path.trim_start_matches('/') == rel)
        || m.assets
            .values()
            .any(|r| r.path.trim_start_matches('/') == rel)
        || m.dictionaries
            .iter()
            .any(|d| d.dcb_path.trim_start_matches('/') == rel)
}

fn accepts_encoding(header: &str, target: &str) -> bool {
    for part in header.split(',') {
        let mut segments = part.split(';');
        let Some(token) = segments.next().map(str::trim) else {
            continue;
        };
        if !token.eq_ignore_ascii_case(target) {
            continue;
        }
        let mut rejected = false;
        for param in segments {
            if let Some((k, v)) = param.split_once('=')
                && k.trim().eq_ignore_ascii_case("q")
                && let Ok(q) = v.trim().parse::<f32>()
                && q <= 0.0
            {
                rejected = true;
            }
        }
        if !rejected {
            return true;
        }
    }
    false
}

fn etag_matches(if_none_match: &str, current_etag: &str) -> bool {
    let trimmed = if_none_match.trim();
    if trimmed == "*" {
        return true;
    }
    let norm_current = strip_weak_prefix(current_etag);
    trimmed
        .split(',')
        .map(str::trim)
        .any(|candidate| strip_weak_prefix(candidate) == norm_current)
}

fn strip_weak_prefix(tag: &str) -> &str {
    tag.strip_prefix("W/").unwrap_or(tag).trim()
}

fn append_ext(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}
