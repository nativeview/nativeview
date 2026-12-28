//! Single-source HTTP `Accept` responsive image format negotiation (AVIF / WebP / PNG / JPEG /
//! GIF) and cache-safe response headers (`Vary: Accept`, `Content-Type`, `Cache-Control`, `ETag`).

use bytes::Bytes;
use http::header::{ACCEPT, CACHE_CONTROL, CONTENT_TYPE, ETAG, VARY};
use http::{HeaderMap, HeaderValue, Response, StatusCode};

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
}

/// Selects the best available [`NegotiatedImageFormat`] across ALL `Accept` headers in `headers`.
///
/// Zero-allocation single-pass evaluator honoring RFC 9110 `q`-values in exact integer thousandths
/// (`0..=1000`), exact `q=0` exclusions even when wildcards (`image/*`, `*/*`) are present,
/// repeated-`q` rejection, specificity tie-breaking (`exact > image/* > */*`), and
/// compression-efficiency tie-breaking (`Avif > Webp > Jpeg > Png > Gif`).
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
    // Fixed per-format `(best_q, best_spec)` slots indexed by `NegotiatedImageFormat::slot()`.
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
        return available.first().copied();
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

/// Parses optional `;q=...` weight parameters on a media-range, rejecting malformed values and
/// repeated `q` parameters deterministically.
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
    let mut resp = Response::new(body);
    *resp.status_mut() = StatusCode::OK;
    let hdrs = resp.headers_mut();
    hdrs.insert(CONTENT_TYPE, HeaderValue::from_static(format.mime()));
    hdrs.insert(VARY, HeaderValue::from_static("Accept"));
    hdrs.insert(
        CACHE_CONTROL,
        HeaderValue::from_static(if immutable {
            "public, max-age=31536000, immutable"
        } else {
            "public, max-age=0, must-revalidate"
        }),
    );
    if let Some(tag) = etag
        && let Ok(val) = HeaderValue::from_str(tag)
    {
        hdrs.insert(ETAG, val);
    }
    resp
}

/// Strictly parses RFC 9110 `qvalue` (`0`..=`1` with at most 3 decimal digits) into exact integer
/// thousandths (`0..=1000`).
fn parse_rfc9110_qvalue(raw: &str) -> Option<u16> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiates_across_multiple_accept_headers_and_emits_documented_cache_headers() {
        let variants = [
            NegotiatedImageFormat::Png,
            NegotiatedImageFormat::Webp,
            NegotiatedImageFormat::Avif,
        ];
        let mut headers = HeaderMap::new();
        headers.append(ACCEPT, HeaderValue::from_static("image/png;q=0.7"));
        headers.append(ACCEPT, HeaderValue::from_static("image/avif,image/webp,*/*;q=0.8"));
        let chosen = negotiate_image_accept(&headers, &variants).expect("chosen");
        assert_eq!(chosen, NegotiatedImageFormat::Avif);

        let imm = build_negotiated_image_response(chosen, Bytes::from_static(b"avif"), Some("\"abc\""), true);
        assert_eq!(imm.status(), StatusCode::OK);
        assert_eq!(imm.headers().get(CONTENT_TYPE).unwrap(), "image/avif");
        assert_eq!(imm.headers().get(VARY).unwrap(), "Accept");
        assert_eq!(imm.headers().get(CACHE_CONTROL).unwrap(), "public, max-age=31536000, immutable");
        assert_eq!(imm.headers().get(ETAG).unwrap(), "\"abc\"");

        let reval = build_negotiated_image_response(NegotiatedImageFormat::Webp, Bytes::new(), None, false);
        assert_eq!(reval.headers().get(CACHE_CONTROL).unwrap(), "public, max-age=0, must-revalidate");
        assert!(reval.headers().get(ETAG).is_none());
    }

    #[test]
    fn enforces_specificity_q_zero_repeated_q_rejection_and_strict_qvalue() {
        let variants = [
            NegotiatedImageFormat::Jpeg,
            NegotiatedImageFormat::Webp,
            NegotiatedImageFormat::Avif,
        ];
        assert_eq!(
            negotiate_image_accept_str("image/avif;q=0, */*;q=0.8", &variants),
            Some(NegotiatedImageFormat::Webp)
        );
        assert_eq!(
            negotiate_image_accept_str("image/webp, */*", &variants),
            Some(NegotiatedImageFormat::Webp)
        );
        // Repeated `q` parameter invalidates the range deterministically.
        assert_eq!(
            negotiate_image_accept_str("image/avif;q=0.9;q=0.1, image/webp;q=0.5", &variants),
            Some(NegotiatedImageFormat::Webp)
        );
        for bad in ["1.001", "1.0000", ".9", "+0.9", "-0.5", "0.1234", "NaN"] {
            assert_eq!(parse_rfc9110_qvalue(bad), None, "must reject {bad}");
        }
        assert_eq!(parse_rfc9110_qvalue("0"), Some(0));
        assert_eq!(parse_rfc9110_qvalue("0.5"), Some(500));
        assert_eq!(parse_rfc9110_qvalue("0.075"), Some(75));
        assert_eq!(parse_rfc9110_qvalue("1.000"), Some(1000));
    }
}
