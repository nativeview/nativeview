//! On-demand bounded-cache server image resizing and `Accept` AVIF/WebP/PNG/JPEG negotiation.
//!
//! Enforces strict single-pass percent-decoded path canonicalization, symlink-safe contained file
//! loading, allowlisted widths (strict or snap-nearest), no-upscale clamping with post-clamp LRU
//! deduplication, source byte/pixel/dimension ceilings, bounded concurrent transform permits,
//! non-immutable default `Cache-Control`, strong `ETag` + `If-None-Match` (`304 Not Modified`),
//! and `Vary: Accept`.

use core::ops::ControlFlow;
use std::borrow::Cow;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http::header::{CACHE_CONTROL, ETAG, RETRY_AFTER, VARY};
use http::{HeaderMap, HeaderValue, Method, Request, Response, StatusCode};
use nativeview_codec::percent::{PercentDecodeOptions, visit_strict_bytes};
use nativeview_rpc::format_etag_xxh64;

use crate::manifest::header_if_none_match_matches;
use crate::routes::HttpRouter;

use super::cache::{BoundedLruCache, CacheKey, CachedVariant};
use super::codec::{DecodedFrame, decode_png_strict, encode_png, resize_frame};
use super::{
    NegotiatedImageFormat, build_negotiated_image_response_with_cache_control,
    negotiate_image_accept,
};

/// Default safe non-immutable `Cache-Control` header for unhashed on-demand `/_nv/image/...` URLs.
pub const DEFAULT_IMAGE_TRANSFORM_CACHE_CONTROL: &str =
    "public, max-age=3600, stale-while-revalidate=86400";

/// How requested `?w=<width>` values are reconciled against [`ImageTransformConfig::allowed_widths`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ImageWidthPolicy {
    /// Reject any requested width not explicitly listed in `allowed_widths` (`400 Bad Request`).
    #[default]
    StrictAllowlist,
    /// Snap any valid positive requested width (`<= max_output_dim`) to the smallest allowed width
    /// `>= w` (or largest allowed width if `w` exceeds all allowed widths).
    SnapNearest,
}

/// Strict safety, concurrency, and caching configuration for [`ImageTransformService`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageTransformConfig {
    /// Allowlisted output widths (must be non-empty, positive, and `<= max_output_dim`).
    pub allowed_widths: Vec<u32>,
    /// Policy for handling requested `?w=` widths (`StrictAllowlist` default or `SnapNearest`).
    pub width_policy: ImageWidthPolicy,
    /// Maximum source image payload bytes accepted from the backing store (default `16 MiB`).
    pub max_source_bytes: usize,
    /// Maximum decoded source image pixels (default `32_000_000`).
    pub max_source_pixels: u64,
    /// Maximum single-axis source or output dimension (default `4096`).
    pub max_output_dim: u32,
    /// Maximum number of transformed entries held in the bounded LRU cache (default `256`).
    pub cache_max_entries: usize,
    /// Maximum aggregate encoded byte size held in the bounded LRU cache (default `64 MiB`).
    pub cache_max_bytes: usize,
    /// Target lossy encoding quality (`1..=100`, default `82`).
    pub quality: u8,
    /// Optional `Cache-Control` override (defaults to [`DEFAULT_IMAGE_TRANSFORM_CACHE_CONTROL`],
    /// never emitting `immutable` on unhashed URLs unless explicitly opted into).
    pub cache_control: Option<String>,
    /// Maximum simultaneous in-flight decode/resize/encode operations before returning
    /// `503 Service Unavailable` + `Retry-After: 1` (default `8`).
    pub max_concurrent_transforms: usize,
}

impl Default for ImageTransformConfig {
    fn default() -> Self {
        Self {
            allowed_widths: vec![320, 640, 1024, 1600],
            width_policy: ImageWidthPolicy::StrictAllowlist,
            max_source_bytes: 16 * 1024 * 1024,
            max_source_pixels: 32_000_000,
            max_output_dim: 4096,
            cache_max_entries: 256,
            cache_max_bytes: 64 * 1024 * 1024,
            quality: 82,
            cache_control: None,
            max_concurrent_transforms: 8,
        }
    }
}

/// Errors returned by a backing source loader passed to [`ImageTransformService::handle_request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageSourceError {
    /// Source asset exceeded [`ImageTransformConfig::max_source_bytes`].
    TooLarge,
    /// Backing storage I/O or internal error.
    Unavailable(String),
}

/// Pluggable image decode/resize/encode codec used by [`ImageTransformService`].
///
/// [`DefaultImageCodec`] decodes hardened PNGs and encodes genuinely compressed PNGs with zero
/// external dependencies. Servers plug in a custom codec to add real compressed WebP/AVIF/JPEG.
pub trait ImageTransformCodec: Send + Sync {
    /// Formats this codec can produce (evaluated in `Accept` negotiation).
    fn supported_output_formats(&self) -> &[NegotiatedImageFormat];

    /// Decodes `bytes` into straight-alpha RGBA8888 while honoring `max_source_bytes`, `max_dim`,
    /// and `max_pixels`.
    fn decode(
        &self,
        bytes: &[u8],
        max_source_bytes: usize,
        max_dim: u32,
        max_pixels: u64,
    ) -> Result<DecodedFrame, String>;

    /// Resizes `frame` to `target_w x target_h`.
    fn resize(&self, frame: &DecodedFrame, target_w: u32, target_h: u32) -> Result<DecodedFrame, String> {
        resize_frame(frame, target_w, target_h)
    }

    /// Encodes `frame` into `format` at `quality` (`1..=100`).
    fn encode(
        &self,
        frame: &DecodedFrame,
        format: NegotiatedImageFormat,
        quality: u8,
    ) -> Result<Vec<u8>, String>;
}

/// Built-in zero-dependency pure-Rust codec supporting hardened PNG decode + compressed PNG encode.
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultImageCodec;

impl ImageTransformCodec for DefaultImageCodec {
    fn supported_output_formats(&self) -> &[NegotiatedImageFormat] {
        &[NegotiatedImageFormat::Png]
    }

    fn decode(
        &self,
        bytes: &[u8],
        max_source_bytes: usize,
        max_dim: u32,
        max_pixels: u64,
    ) -> Result<DecodedFrame, String> {
        decode_png_strict(bytes, max_source_bytes, max_dim, max_pixels)
    }

    fn encode(
        &self,
        frame: &DecodedFrame,
        format: NegotiatedImageFormat,
        _quality: u8,
    ) -> Result<Vec<u8>, String> {
        match format {
            NegotiatedImageFormat::Png => encode_png(frame),
            other => Err(format!("default codec does not support encoding {}", other.mime())),
        }
    }
}

struct TransformPermit<'a>(&'a AtomicUsize);

impl Drop for TransformPermit<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// On-demand bounded-cache server image resizing & format negotiation service.
pub struct ImageTransformService {
    config: ImageTransformConfig,
    allowed_sorted: Vec<u32>,
    cache_control: String,
    codec: Arc<dyn ImageTransformCodec>,
    cache: Mutex<BoundedLruCache>,
    active_transforms: AtomicUsize,
}

impl ImageTransformService {
    /// Creates an [`ImageTransformService`] backed by the pure-Rust [`DefaultImageCodec`].
    #[must_use]
    pub fn new(config: ImageTransformConfig) -> Self {
        Self::with_codec(config, Arc::new(DefaultImageCodec))
    }

    /// Creates an [`ImageTransformService`] with a custom [`ImageTransformCodec`] (e.g. adding
    /// compressed WebP, AVIF, or JPEG encoding).
    #[must_use]
    pub fn with_codec(config: ImageTransformConfig, codec: Arc<dyn ImageTransformCodec>) -> Self {
        let mut allowed_sorted: Vec<u32> = config
            .allowed_widths
            .iter()
            .copied()
            .filter(|&w| w > 0 && w <= config.max_output_dim)
            .collect();
        allowed_sorted.sort_unstable();
        allowed_sorted.dedup();
        let cache_control = config
            .cache_control
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.bytes().any(|b| b < 0x20 || b == 0x7F))
            .unwrap_or(DEFAULT_IMAGE_TRANSFORM_CACHE_CONTROL)
            .to_owned();
        Self {
            config,
            allowed_sorted,
            cache_control,
            codec,
            cache: Mutex::new(BoundedLruCache::default()),
            active_transforms: AtomicUsize::new(0),
        }
    }

    /// Current cached variant count (useful for diagnostics and tests).
    #[must_use]
    pub fn cached_entries(&self) -> usize {
        self.cache.lock().map(|c| c.map.len()).unwrap_or(0)
    }

    /// Current aggregate cached bytes (useful for diagnostics and tests).
    #[must_use]
    pub fn cached_bytes(&self) -> usize {
        self.cache.lock().map(|c| c.total_bytes).unwrap_or(0)
    }

    /// Evicts all cached widths, formats, and intrinsic-width metadata for `raw_path` so updated
    /// source files are re-decoded immediately on the next request.
    pub fn invalidate(&self, raw_path: &str) {
        let Some(clean) = validate_relative_image_path(raw_path) else {
            return;
        };
        if let Ok(mut guard) = self.cache.lock() {
            guard.invalidate_path(&clean);
        }
    }

    /// Clears all cached variants and intrinsic-width metadata from the bounded LRU cache.
    pub fn clear(&self) {
        if let Ok(mut guard) = self.cache.lock() {
            guard.clear();
        }
    }

    fn try_acquire_permit(&self) -> Option<TransformPermit<'_>> {
        let cap = self.config.max_concurrent_transforms.max(1);
        let mut cur = self.active_transforms.load(Ordering::Acquire);
        loop {
            if cur >= cap {
                return None;
            }
            match self.active_transforms.compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Some(TransformPermit(&self.active_transforms)),
                Err(next) => cur = next,
            }
        }
    }

    /// Validates `raw_path`, optional query (`?w=<u32>`), and `Accept` header; serves from the
    /// bounded post-clamp LRU cache or resizes + encodes on demand under a bounded concurrency
    /// permit with `Vary: Accept` and `ETag`/`304`.
    pub fn handle_request(
        &self,
        raw_path: &str,
        query: Option<&str>,
        headers: &HeaderMap,
        load_source: impl FnOnce(&str) -> Result<Option<Bytes>, ImageSourceError>,
    ) -> Response<Bytes> {
        let Some(clean_path) = validate_relative_image_path(raw_path) else {
            return error_response(StatusCode::BAD_REQUEST, false);
        };
        let requested_width = match parse_requested_width(query, self.config.max_output_dim) {
            Ok(w) => w,
            Err(()) => return error_response(StatusCode::BAD_REQUEST, false),
        };
        let resolved_width = match requested_width {
            None => None,
            Some(w) => match self.resolve_allowed_width(w) {
                Some(allowed) => Some(allowed),
                None => return error_response(StatusCode::BAD_REQUEST, false),
            },
        };

        let Some(chosen_format) =
            negotiate_image_accept(headers, self.codec.supported_output_formats())
        else {
            return error_response(StatusCode::NOT_ACCEPTABLE, true);
        };

        // Fast post-clamp cache lookup once intrinsic width for `clean_path` is known.
        if let Ok(mut guard) = self.cache.lock()
            && let Some(&intrinsic_w) = guard.known_widths.get(&clean_path)
        {
            let post_clamp_w = resolved_width.map_or(intrinsic_w, |w| w.min(intrinsic_w).max(1));
            let key = CacheKey {
                path: clean_path.clone(),
                target_w: post_clamp_w,
                format: chosen_format,
            };
            if let Some(hit) = guard.get(&key) {
                return respond_with_cached(headers, &hit, &self.cache_control);
            }
        }

        let Some(_permit) = self.try_acquire_permit() else {
            let mut resp = error_response(StatusCode::SERVICE_UNAVAILABLE, true);
            resp.headers_mut()
                .insert(RETRY_AFTER, HeaderValue::from_static("1"));
            return resp;
        };

        let source_bytes = match load_source(&clean_path) {
            Ok(Some(b)) => b,
            Ok(None) => return error_response(StatusCode::NOT_FOUND, true),
            Err(ImageSourceError::TooLarge) => {
                return error_response(StatusCode::PAYLOAD_TOO_LARGE, true);
            }
            Err(ImageSourceError::Unavailable(_)) => {
                return error_response(StatusCode::BAD_GATEWAY, true);
            }
        };
        if source_bytes.len() > self.config.max_source_bytes {
            return error_response(StatusCode::PAYLOAD_TOO_LARGE, true);
        }

        let decoded = match self.codec.decode(
            &source_bytes,
            self.config.max_source_bytes,
            self.config.max_output_dim,
            self.config.max_source_pixels,
        ) {
            Ok(frame) => frame,
            Err(_) => return error_response(StatusCode::UNPROCESSABLE_ENTITY, true),
        };

        // Never upscale past intrinsic source width; preserve aspect ratio; dedup post-clamp cache key.
        let target_w = match resolved_width {
            Some(w) => w.min(decoded.width).max(1),
            None => decoded.width,
        };
        let cache_key = CacheKey {
            path: clean_path.clone(),
            target_w,
            format: chosen_format,
        };
        if let Ok(mut guard) = self.cache.lock() {
            guard.record_intrinsic_width(&clean_path, decoded.width, self.config.cache_max_entries);
            if let Some(hit) = guard.get(&cache_key) {
                return respond_with_cached(headers, &hit, &self.cache_control);
            }
        }

        let target_h = if target_w == decoded.width {
            decoded.height
        } else {
            let num = u64::from(decoded.height) * u64::from(target_w) + u64::from(decoded.width) / 2;
            (num / u64::from(decoded.width)).max(1) as u32
        };

        let resized = if target_w == decoded.width && target_h == decoded.height {
            decoded
        } else {
            match self.codec.resize(&decoded, target_w, target_h) {
                Ok(f) => f,
                Err(_) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, true),
            }
        };

        let encoded = match self
            .codec
            .encode(&resized, chosen_format, self.config.quality.clamp(1, 100))
        {
            Ok(b) => Bytes::from(b),
            Err(_) => return error_response(StatusCode::INTERNAL_SERVER_ERROR, true),
        };

        let etag = format_etag_xxh64(&encoded);
        let entry = CachedVariant { bytes: encoded, etag, format: chosen_format };
        if let Ok(mut guard) = self.cache.lock() {
            guard.put(cache_key, entry.clone(), self.config.cache_max_entries, self.config.cache_max_bytes);
        }
        respond_with_cached(headers, &entry, &self.cache_control)
    }

    fn resolve_allowed_width(&self, requested: u32) -> Option<u32> {
        if self.allowed_sorted.is_empty() {
            return None;
        }
        match self.config.width_policy {
            ImageWidthPolicy::StrictAllowlist => {
                self.allowed_sorted.binary_search(&requested).ok().map(|_| requested)
            }
            ImageWidthPolicy::SnapNearest => Some(
                self.allowed_sorted
                    .iter()
                    .copied()
                    .find(|&w| w >= requested)
                    .unwrap_or_else(|| self.allowed_sorted[self.allowed_sorted.len() - 1]),
            ),
        }
    }
}

/// Strictly decodes percent-encoding once and validates a relative image asset path:
/// rejects control bytes, NUL, invalid `%XX` escapes, encoded path separators (`%2f`/`%5c`),
/// backslashes, colons (`:`), leading/trailing/empty segments, `.`, and `..` traversal.
#[must_use]
pub fn validate_relative_image_path(raw: &str) -> Option<String> {
    if raw.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return None;
    }
    let trimmed = raw.trim().trim_start_matches('/');
    if trimmed.is_empty() || trimmed.len() > 1024 {
        return None;
    }

    let clean: Cow<'_, str> = if !trimmed.contains('%') {
        if trimmed
            .bytes()
            .any(|b| b < 0x20 || b == 0x7F || matches!(b, b'\\' | b':'))
        {
            return None;
        }
        Cow::Borrowed(trimmed)
    } else {
        let mut decoded = Vec::with_capacity(trimmed.len());
        let flow = visit_strict_bytes(trimmed, PercentDecodeOptions::NO_NUL, |_, ch, escaped| {
            // Reject encoded separators, control chars, NUL, colon, and percent-encoded `%`.
            if ch < 0x20
                || ch == 0x7F
                || matches!(ch, b'\\' | b':')
                || (escaped && matches!(ch, b'/' | b'%'))
            {
                return ControlFlow::Break(());
            }
            decoded.push(ch);
            ControlFlow::Continue(())
        })
        .ok()?;
        if flow.is_break() {
            return None;
        }
        Cow::Owned(String::from_utf8(decoded).ok()?)
    };
    if clean.is_empty() || clean.len() > 1024 || clean.starts_with('/') {
        return None;
    }
    for seg in clean.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return None;
        }
    }
    Some(clean.into_owned())
}

/// Symlink-safe contained filesystem loader for [`ImageTransformService::handle_request`].
///
/// Canonicalizes `root` and `root.join(clean_rel)`, rejecting any symlink or path escaping `root`,
/// checks file byte length against `max_bytes` before reading into memory, and returns `Ok(None)`
/// when the file does not exist.
pub fn read_contained_image_file(
    root: &Path,
    clean_rel: &str,
    max_bytes: usize,
) -> Result<Option<Bytes>, ImageSourceError> {
    let Some(validated) = validate_relative_image_path(clean_rel) else {
        return Ok(None);
    };
    let canon_root = fs::canonicalize(root)
        .map_err(|e| ImageSourceError::Unavailable(format!("invalid image root: {e}")))?;
    let candidate = canon_root.join(&validated);
    let canon_file = match fs::canonicalize(&candidate) {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(ImageSourceError::Unavailable(format!("canonicalize failed: {e}"))),
    };
    if !canon_file.starts_with(&canon_root) {
        return Ok(None);
    }
    let meta = fs::metadata(&canon_file)
        .map_err(|e| ImageSourceError::Unavailable(format!("stat failed: {e}")))?;
    if !meta.is_file() {
        return Ok(None);
    }
    if meta.len() > max_bytes as u64 {
        return Err(ImageSourceError::TooLarge);
    }
    let bytes = fs::read(&canon_file)
        .map_err(|e| ImageSourceError::Unavailable(format!("read failed: {e}")))?;
    if bytes.len() > max_bytes {
        return Err(ImageSourceError::TooLarge);
    }
    Ok(Some(Bytes::from(bytes)))
}

fn parse_requested_width(query: Option<&str>, max_output_dim: u32) -> Result<Option<u32>, ()> {
    let Some(q) = query else {
        return Ok(None);
    };
    let mut found: Option<u32> = None;
    for pair in q.split('&') {
        if pair.is_empty() {
            continue;
        }
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        if k == "w" {
            if found.is_some() || v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
                return Err(());
            }
            let parsed = v.parse::<u32>().map_err(|_| ())?;
            if parsed == 0 || parsed > max_output_dim {
                return Err(());
            }
            found = Some(parsed);
        }
    }
    Ok(found)
}

fn respond_with_cached(headers: &HeaderMap, item: &CachedVariant, cache_control: &str) -> Response<Bytes> {
    if header_if_none_match_matches(headers, &item.etag) {
        let mut resp = Response::new(Bytes::new());
        *resp.status_mut() = StatusCode::NOT_MODIFIED;
        let hdrs = resp.headers_mut();
        hdrs.insert(VARY, HeaderValue::from_static("Accept"));
        let cc_val = HeaderValue::from_str(cache_control)
            .unwrap_or_else(|_| HeaderValue::from_static(DEFAULT_IMAGE_TRANSFORM_CACHE_CONTROL));
        hdrs.insert(CACHE_CONTROL, cc_val);
        if let Ok(val) = HeaderValue::from_str(&item.etag) {
            hdrs.insert(ETAG, val);
        }
        return resp;
    }
    build_negotiated_image_response_with_cache_control(item.format, item.bytes.clone(), Some(&item.etag), cache_control)
}

fn error_response(status: StatusCode, vary_accept: bool) -> Response<Bytes> {
    let mut resp = Response::new(Bytes::new());
    *resp.status_mut() = status;
    if vary_accept {
        resp.headers_mut()
            .insert(VARY, HeaderValue::from_static("Accept"));
    }
    resp
}

impl HttpRouter {
    /// Mounts an on-demand bounded-cache image transform route under `prefix` (e.g. `"/_nv/image"`
    /// registers `GET /_nv/image/*`).
    pub fn image_transform_route(
        self,
        prefix: &str,
        service: Arc<ImageTransformService>,
        load_source: impl Fn(&str) -> Result<Option<Bytes>, ImageSourceError> + Send + Sync + 'static,
    ) -> Self {
        let clean_prefix = prefix.trim_end_matches('/');
        let route_pattern = format!("{clean_prefix}/*");
        let strip_prefix = format!("{clean_prefix}/");
        let loader = Arc::new(load_source);
        self.route(Method::GET, route_pattern, move |req: Request<Bytes>| {
            let service = Arc::clone(&service);
            let loader = Arc::clone(&loader);
            let strip = strip_prefix.clone();
            async move {
                let rel = req.uri().path().strip_prefix(&strip).unwrap_or("");
                service.handle_request(rel, req.uri().query(), req.headers(), |p| loader(p))
            }
        })
    }
}

#[cfg(test)]
mod path_tests {
    use super::validate_relative_image_path;

    #[test]
    fn validate_relative_image_path_decodes_utf8_and_rejects_encoded_separators() {
        assert_eq!(validate_relative_image_path("images/hero.png").as_deref(), Some("images/hero.png"));
        assert_eq!(validate_relative_image_path("images/caf%C3%A9%201.png").as_deref(), Some("images/caf\u{e9} 1.png"));
        assert_eq!(validate_relative_image_path("images/a+b.png").as_deref(), Some("images/a+b.png"));
        for bad in [
            "images/a%2Fb.png",
            "images/a%5Cb.png",
            "images/a%3Ab.png",
            "images/a%25b.png",
            "images/a%00b.png",
            "images/a%0Ab.png",
            "images/a%2",
            "images/a%ZZ.png",
            "images/a%FF.png",
            "images/%2e%2e/secret.png",
        ] {
            assert_eq!(validate_relative_image_path(bad), None, "{bad:?}");
        }
    }
}
