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

use nativeview_web_delivery::client_hints::{
    SSR_ACCEPT_CH_HEADER, SSR_CRITICAL_CH_HEADER, SSR_VARY_HEADER,
};
use nativeview_web_delivery::boot_plan::WebBootPlan;
use nativeview_web_delivery::manifest::{
    ASSET_MANIFEST_FILENAME, AssetManifest, contains_header_control_chars,
};
use nativeview_web_pack::compress::content_hash_12;
use nativeview_web_pack::dictionary::parse_available_dictionary_header;
use nativeview_web_pack::hosting::{
    IMMUTABLE_CACHE_CONTROL, REVALIDATE_CACHE_CONTROL, VARY_ENCODING_AND_DICTIONARY,
};
use nativeview_web_pack::manifest_json::decode_asset_manifest;

use super::{mime_type_for, resolve_static_file, write_not_found};

#[derive(Debug, Default)]
pub(super) struct RequestHeaders {
    pub host: Option<String>,
    pub accept_encoding: Option<String>,
    pub available_dictionary: Option<String>,
    pub available_dictionary_duplicate: bool,
    pub if_none_match: Option<String>,
}

impl RequestHeaders {
    fn effective_available_dictionary(&self) -> Option<&str> {
        if self.available_dictionary_duplicate {
            None
        } else {
            self.available_dictionary.as_deref()
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn write_release_response(
    stream: &mut TcpStream,
    root: &Path,
    path_only: &str,
    status: &str,
    resolved: Option<&Path>,
    req_headers: &RequestHeaders,
    is_head: bool,
    is_http_1_1: bool,
) -> io::Result<()> {
    let Some(resolved) = resolved else {
        return write_not_found(stream, is_head);
    };
    let manifest_ctx = find_nearest_asset_manifest(root, resolved);
    let manifest_dir = manifest_ctx.as_ref().map_or(root, |(d, _)| d.as_path());
    let manifest = manifest_ctx.as_ref().map(|(_, m)| m);
    let rel_path = relative_slash_path(manifest_dir, resolved);
    let base_path = match relative_slash_path(root, manifest_dir) {
        Some(rel) if !rel.is_empty() => format!("/{rel}"),
        _ => "/".to_owned(),
    };
    let mime = mime_type_for(resolved);
    let is_html = mime.starts_with("text/html");
    let is_ok = status.starts_with("200");

    let (body, encoding) = if is_ok {
        match negotiate_body(
            root,
            manifest_dir,
            resolved,
            rel_path.as_deref(),
            manifest,
            req_headers,
        ) {
            Some(pair) => pair,
            None => return write_not_found(stream, is_head),
        }
    } else {
        match fs::read(resolved) {
            Ok(bytes) => (bytes, None),
            Err(_) => return write_not_found(stream, is_head),
        }
    };

    let cache_control = if is_ok && is_immutable_asset(path_only, rel_path.as_deref(), manifest) {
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
        .filter(|m| is_manifest_wasm(m, rel_path.as_deref()))
        .and_then(|m| m.use_as_dictionary_header(&base_path))
        .filter(|s| !contains_header_control_chars(s));

    let link_header = if is_ok && is_html {
        manifest
            .map(|m| WebBootPlan::from_manifest(m, &base_path).early_hints_link_header())
            .filter(|s| !s.is_empty() && !contains_header_control_chars(s))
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
        hdr.push_str("Connection: close\r\n\r\n");
        return stream.write_all(hdr.as_bytes());
    }

    if is_ok
        && is_html
        && is_http_1_1
        && !is_head
        && let Some(ref link) = link_header
    {
        let interim = format!("HTTP/1.1 103 Early Hints\r\nLink: {link}\r\n\r\n");
        stream.write_all(interim.as_bytes())?;
        stream.flush()?;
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
    manifest_dir: &Path,
    resolved: &Path,
    rel_path: Option<&str>,
    manifest: Option<&AssetManifest>,
    req_headers: &RequestHeaders,
) -> Option<(Vec<u8>, Option<&'static str>)> {
    let accept = req_headers.accept_encoding.as_deref().unwrap_or("");

    for enc in ranked_encodings(accept) {
        match enc {
            CandidateEncoding::Dcb => {
                if let Some(raw_dict) = req_headers.effective_available_dictionary()
                    && let Some(dict_sha256) = parse_available_dictionary_header(raw_dict)
                    && let Some(m) = manifest
                    && is_manifest_wasm(m, rel_path)
                    && let Some(dict_rec) = m.find_dictionary(&dict_sha256)
                    && let Some(dcb_file) =
                        resolve_confined_dcb_path(manifest_dir, root, &dict_rec.dcb_path)
                    && let Ok(dcb_bytes) = fs::read(dcb_file)
                {
                    return Some((dcb_bytes, Some("dcb")));
                }
            }
            CandidateEncoding::Br => {
                if let Ok(br_bytes) = fs::read(append_ext(resolved, ".br")) {
                    return Some((br_bytes, Some("br")));
                }
            }
            CandidateEncoding::Gzip => {
                if let Ok(gz_bytes) = fs::read(append_ext(resolved, ".gz")) {
                    return Some((gz_bytes, Some("gzip")));
                }
            }
        }
    }

    // Uncompressed raw file fallback.
    fs::read(resolved).ok().map(|raw| (raw, None))
}

fn resolve_confined_dcb_path(manifest_dir: &Path, root: &Path, dcb_path: &str) -> Option<PathBuf> {
    if dcb_path.is_empty()
        || dcb_path.starts_with('/')
        || dcb_path.starts_with('\\')
        || dcb_path.contains(['\\', '\0'])
        || Path::new(dcb_path).is_absolute()
        || dcb_path.split('/').any(|s| s.is_empty() || s == "." || s == "..")
    {
        return None;
    }
    let ("200 OK", Some(resolved)) = resolve_static_file(manifest_dir, dcb_path) else {
        return None;
    };
    let expected = manifest_dir.join(dcb_path);
    if resolved != expected || !resolved.is_file() {
        return None;
    }
    let canon_root = fs::canonicalize(root).ok()?;
    let canon_manifest_dir = fs::canonicalize(manifest_dir).ok()?;
    let canon_resolved = fs::canonicalize(&resolved).ok()?;
    (canon_resolved.starts_with(&canon_manifest_dir) && canon_resolved.starts_with(&canon_root))
        .then_some(canon_resolved)
}

/// Finds the nearest `assets.manifest.json` from `resolved`'s parent directory up to `root`
/// (inclusive), supporting both root single-app outputs and nested multi-bundle directories such
/// as `hosts/web-shell/pkg/<bundle>/assets.manifest.json`.
fn find_nearest_asset_manifest(root: &Path, resolved: &Path) -> Option<(PathBuf, AssetManifest)> {
    if let Some(mut dir) = resolved.parent()
        && dir.starts_with(root)
    {
        loop {
            if let Some(manifest) = load_asset_manifest(dir) {
                return Some((dir.to_path_buf(), manifest));
            }
            if dir == root {
                return None;
            }
            dir = dir.parent()?;
        }
    }
    load_asset_manifest(root).map(|m| (root.to_path_buf(), m))
}

fn load_asset_manifest(dir: &Path) -> Option<AssetManifest> {
    let raw = fs::read_to_string(dir.join(ASSET_MANIFEST_FILENAME)).ok()?;
    decode_asset_manifest(&raw).ok()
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
        || m.external_font_assets()
            .any(|r| r.path.trim_start_matches('/') == rel)
        || m.dictionaries
            .iter()
            .any(|d| d.dcb_path.trim_start_matches('/') == rel)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CandidateEncoding {
    Dcb,
    Br,
    Gzip,
}

/// Parses RFC 9110 §12.4.2 `qvalue` (`0`..`1`, up to 3 decimal places) into milli-units `0..=1000`.
pub(super) fn parse_rfc9110_qvalue(raw: &str) -> Option<u16> {
    let s = raw.trim();
    if s == "0" {
        return Some(0);
    }
    if s == "1" {
        return Some(1000);
    }
    if let Some(frac) = s.strip_prefix("0.") {
        if frac.len() > 3 || !frac.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mut scale = 100u16;
        let mut val = 0u16;
        for b in frac.bytes() {
            val += u16::from(b - b'0') * scale;
            scale /= 10;
        }
        return Some(val);
    }
    if let Some(frac) = s.strip_prefix("1.") {
        if frac.len() > 3 || !frac.bytes().all(|b| b == b'0') {
            return None;
        }
        return Some(1000);
    }
    None
}

/// Evaluates the effective non-zero q-value (`1..=1000`) for `target` in `Accept-Encoding`.
///
/// Rejects malformed `q` parameters (`NaN`, `abc`, negative, `> 1`) and honors explicit `q=0`
/// even if `target` is listed multiple times.
pub(super) fn encoding_qvalue(header: &str, target: &str) -> Option<u16> {
    let mut best: Option<u16> = None;
    let mut explicit_zero = false;
    for part in header.split(',') {
        let mut segments = part.split(';');
        let Some(token) = segments.next().map(str::trim) else {
            continue;
        };
        if !token.eq_ignore_ascii_case(target) {
            continue;
        }
        let mut q = 1000u16;
        let mut seen_q = false;
        let mut valid = true;
        for param in segments {
            let p = param.trim();
            if p.is_empty() {
                continue;
            }
            if let Some((k, v)) = p.split_once('=')
                && k.trim().eq_ignore_ascii_case("q")
            {
                if seen_q {
                    valid = false;
                    break;
                }
                seen_q = true;
                match parse_rfc9110_qvalue(v) {
                    Some(parsed) => q = parsed,
                    None => {
                        valid = false;
                        break;
                    }
                }
            }
        }
        if !valid {
            continue;
        }
        if q == 0 {
            explicit_zero = true;
        } else {
            best = Some(best.map_or(q, |prev| prev.max(q)));
        }
    }
    if explicit_zero { None } else { best }
}

/// Ranks supported encodings (`dcb`, `br`, `gzip`) by highest non-zero q-value, breaking ties as
/// `dcb > br > gzip`.
pub(super) fn ranked_encodings(header: &str) -> Vec<CandidateEncoding> {
    let mut scored: Vec<(u16, u8, CandidateEncoding)> = Vec::with_capacity(3);
    for (priority, token, enc) in [
        (0u8, "dcb", CandidateEncoding::Dcb),
        (1u8, "br", CandidateEncoding::Br),
        (2u8, "gzip", CandidateEncoding::Gzip),
    ] {
        if let Some(q) = encoding_qvalue(header, token) {
            scored.push((q, priority, enc));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, enc)| enc).collect()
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
