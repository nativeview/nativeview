//! Single-source HTTP `Accept` responsive image format negotiation (AVIF / WebP / PNG / JPEG /
//! GIF), pre-built `AssetManifest` variant serving, on-demand bounded-cache resizing, and
//! cache-safe response headers (`Vary: Accept`, `Content-Type`, `Cache-Control`, `ETag`, `304`).

mod cache;
pub mod codec;
#[cfg(test)]
mod tests;
pub mod transform;
pub mod variants;

use bytes::Bytes;
use http::header::{ACCEPT, CACHE_CONTROL, CONTENT_TYPE, ETAG, VARY};
use http::{HeaderMap, HeaderValue, Response, StatusCode};

pub use codec::{DecodedFrame, decode_png_strict, encode_png, resize_frame};
pub use transform::{
    DEFAULT_IMAGE_TRANSFORM_CACHE_CONTROL, DefaultImageCodec, ImageSourceError,
    ImageTransformCodec, ImageTransformConfig, ImageTransformService, ImageWidthPolicy,
    read_contained_image_file, validate_relative_image_path,
};
pub use variants::{
    ImageManifestIndex, ImageVariantEntry, ResponsiveImageEntry, select_manifest_variant,
    serve_manifest_image,
};

/// Negotiable raster image formats for HTTP asset delivery.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NegotiatedImageFormat {
    /// AV1 Image File Format (`image/avif`).
    Avif = 0,
    /// WebP (`image/webp`).
    Webp = 1,
    /// JPEG (`image/jpeg`).
    Jpeg = 2,
    /// PNG (`image/png`).
    Png = 3,
    /// GIF (`image/gif`).
    Gif = 4,
}

impl NegotiatedImageFormat {
    /// Parses a MIME type string (case-insensitive) into a [`NegotiatedImageFormat`].
    #[must_use]
    pub fn from_mime(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("image/avif") {
            Some(Self::Avif)
        } else if trimmed.eq_ignore_ascii_case("image/webp") {
            Some(Self::Webp)
        } else if trimmed.eq_ignore_ascii_case("image/jpeg")
            || trimmed.eq_ignore_ascii_case("image/jpg")
        {
            Some(Self::Jpeg)
        } else if trimmed.eq_ignore_ascii_case("image/png") {
            Some(Self::Png)
        } else if trimmed.eq_ignore_ascii_case("image/gif") {
            Some(Self::Gif)
        } else {
            None
        }
    }

    /// Canonical `Content-Type` header value.
    #[must_use]
    #[inline]
    pub const fn mime(self) -> &'static str {
        match self {
            Self::Avif => "image/avif",
            Self::Webp => "image/webp",
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
        }
    }

    /// Lowercase file extension without leading dot.
    #[must_use]
    #[inline]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Avif => "avif",
            Self::Webp => "webp",
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
        }
    }

    #[inline]
    const fn slot(self) -> usize {
        self as usize
    }

    #[inline]
    const fn tie_rank(self) -> u8 {
        4 - (self as u8)
    }

    /// Universal legacy compatibility preference when a client omits `Accept` completely
    /// (`Png > Jpeg > Gif > Webp > Avif`) so legacy clients never unexpectedly receive AVIF.
    #[inline]
    const fn legacy_fallback_rank(self) -> u8 {
        match self {
            Self::Png => 5,
            Self::Jpeg => 4,
            Self::Gif => 3,
            Self::Webp => 2,
            Self::Avif => 1,
        }
    }
}

/// Selects the best available [`NegotiatedImageFormat`] across ALL `Accept` headers in `headers`.
///
/// Zero-allocation single-pass evaluator honoring RFC 9110 `q`-values in exact integer thousandths
/// (`0..=1000`), exact `q=0` exclusions even when wildcards (`image/*`, `*/*`) are present,
/// repeated-`q` rejection, specificity tie-breaking (`exact > image/* > */*`), and
/// compression-efficiency tie-breaking (`Avif > Webp > Jpeg > Png > Gif`).
///
/// When `Accept` is absent or empty, falls back to the safest universally-supported format
/// (`Png > Jpeg > Gif > Webp > Avif`) rather than serving AVIF blindly.
#[must_use]
pub fn negotiate_image_accept(
    headers: &HeaderMap,
    available: &[NegotiatedImageFormat],
) -> Option<NegotiatedImageFormat> {
    let values = headers.get_all(ACCEPT).iter().filter_map(|v| v.to_str().ok());
    negotiate_image_accept_all(values, available)
}

/// String-based counterpart to [`negotiate_image_accept`] for a single raw `Accept` header value.
#[must_use]
pub fn negotiate_image_accept_str(
    accept: &str,
    available: &[NegotiatedImageFormat],
) -> Option<NegotiatedImageFormat> {
    negotiate_image_accept_all(core::iter::once(accept), available)
}

/// Evaluates an arbitrary sequence of `Accept` header lines against `available` formats in one
/// allocation-free pass.
#[must_use]
pub fn negotiate_image_accept_all<'a>(
    accept_headers: impl IntoIterator<Item = &'a str>,
    available: &[NegotiatedImageFormat],
) -> Option<NegotiatedImageFormat> {
    if available.is_empty() {
        return None;
    }
    let mut scores: [Option<(u16, u8)>; 5] = [None; 5];
    let mut saw_non_empty = false;

    for raw in accept_headers {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        saw_non_empty = true;
        for range in line.split(',') {
            let mut parts = range.split(';');
            let media = parts.next().unwrap_or("").trim();
            let (exact_slot, spec): (Option<usize>, u8) =
                if media.eq_ignore_ascii_case("image/avif") {
                    (Some(NegotiatedImageFormat::Avif.slot()), 3)
                } else if media.eq_ignore_ascii_case("image/webp") {
                    (Some(NegotiatedImageFormat::Webp.slot()), 3)
                } else if media.eq_ignore_ascii_case("image/jpeg")
                    || media.eq_ignore_ascii_case("image/jpg")
                {
                    (Some(NegotiatedImageFormat::Jpeg.slot()), 3)
                } else if media.eq_ignore_ascii_case("image/png") {
                    (Some(NegotiatedImageFormat::Png.slot()), 3)
                } else if media.eq_ignore_ascii_case("image/gif") {
                    (Some(NegotiatedImageFormat::Gif.slot()), 3)
                } else if media.eq_ignore_ascii_case("image/*") {
                    (None, 2)
                } else if media == "*/*" {
                    (None, 1)
                } else {
                    continue;
                };

            let Some(q) = parse_range_quality(parts) else {
                continue;
            };
            match exact_slot {
                Some(idx) => record_score(&mut scores[idx], q, spec),
                None => {
                    for slot in &mut scores {
                        record_score(slot, q, spec);
                    }
                }
            }
        }
    }

    if !saw_non_empty {
        return available
            .iter()
            .copied()
            .max_by_key(|f| f.legacy_fallback_rank());
    }

    let mut best: Option<(NegotiatedImageFormat, u16, u8, u8)> = None;
    for &fmt in available {
        let Some((q, spec)) = scores[fmt.slot()] else {
            continue;
        };
        if q == 0 {
            continue;
        }
        let rank = fmt.tie_rank();
        let better = match best {
            None => true,
            Some((_, bq, bspec, brank)) => {
                q > bq || (q == bq && (spec > bspec || (spec == bspec && rank > brank)))
            }
        };
        if better {
            best = Some((fmt, q, spec, rank));
        }
    }
    best.map(|(f, _, _, _)| f)
}

#[inline]
fn record_score(slot: &mut Option<(u16, u8)>, q: u16, spec: u8) {
    match *slot {
        None => *slot = Some((q, spec)),
        Some((prev_q, prev_spec)) => {
            if spec > prev_spec || (spec == prev_spec && q > prev_q) {
                *slot = Some((q, spec));
            }
        }
    }
}

fn parse_range_quality<'a>(params: impl Iterator<Item = &'a str>) -> Option<u16> {
    let mut q = 1000u16;
    let mut saw_q = false;
    for param in params {
        let Some((k, v)) = param.split_once('=') else {
            continue;
        };
        if k.trim().eq_ignore_ascii_case("q") {
            if saw_q {
                return None;
            }
            saw_q = true;
            q = parse_rfc9110_qvalue(v.trim())?;
        }
    }
    Some(q)
}

/// Builds an HTTP 200 image response with `Content-Type`, `Vary: Accept`, optional `ETag`, and
/// `Cache-Control` (`public, max-age=31536000, immutable` for hashed variants or
/// `public, max-age=0, must-revalidate` otherwise).
#[must_use]
pub fn build_negotiated_image_response(
    format: NegotiatedImageFormat,
    body: Bytes,
    etag: Option<&str>,
    immutable: bool,
) -> Response<Bytes> {
    let cc = if immutable {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=0, must-revalidate"
    };
    build_negotiated_image_response_with_cache_control(format, body, etag, cc)
}

/// Builds an HTTP 200 image response with an explicit `Cache-Control` header value.
#[must_use]
pub fn build_negotiated_image_response_with_cache_control(
    format: NegotiatedImageFormat,
    body: Bytes,
    etag: Option<&str>,
    cache_control: &str,
) -> Response<Bytes> {
    let mut resp = Response::new(body);
    *resp.status_mut() = StatusCode::OK;
    let hdrs = resp.headers_mut();
    hdrs.insert(CONTENT_TYPE, HeaderValue::from_static(format.mime()));
    hdrs.insert(VARY, HeaderValue::from_static("Accept"));
    let cc_val = HeaderValue::from_str(cache_control)
        .unwrap_or_else(|_| HeaderValue::from_static("public, max-age=0, must-revalidate"));
    hdrs.insert(CACHE_CONTROL, cc_val);
    if let Some(tag) = etag
        && let Ok(val) = HeaderValue::from_str(tag)
    {
        hdrs.insert(ETAG, val);
    }
    resp
}

pub(crate) fn parse_rfc9110_qvalue(raw: &str) -> Option<u16> {
    let b = raw.as_bytes();
    match b {
        [b'0'] => Some(0),
        [b'1'] => Some(1000),
        [b'0', b'.', frac @ ..] if frac.len() <= 3 && frac.iter().all(u8::is_ascii_digit) => {
            let mut val = 0u16;
            let mut scale = 100u16;
            for &d in frac {
                val += u16::from(d - b'0') * scale;
                scale /= 10;
            }
            Some(val)
        }
        [b'1', b'.', frac @ ..] if frac.len() <= 3 && frac.iter().all(|&d| d == b'0') => {
            Some(1000)
        }
        _ => None,
    }
}
