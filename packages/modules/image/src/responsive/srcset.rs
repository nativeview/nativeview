//! HTML `srcset` / `sizes` tokenization, formatting, sanitization, and deterministic candidate
//! selection shared across Web, Skia, and native image leaves.

use std::borrow::Cow;
use std::fmt::Write as _;

use crate::policy::MAX_IMAGE_URL_BYTES;
pub use crate::policy::{MAX_IMAGE_SIZES_BYTES, MAX_IMAGE_SRCSET_BYTES};

/// Descriptor for a single responsive `srcset` candidate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ImageDescriptor {
    /// Width descriptor in physical pixels (e.g. `640w`).
    Width(u16),
    /// Pixel density descriptor (e.g. `2x`, `1.5x`).
    Density(f32),
}

impl ImageDescriptor {
    #[inline]
    fn dedup_key(self) -> Option<(u8, u32)> {
        match self {
            Self::Width(w) if w > 0 => Some((0, u32::from(w))),
            Self::Density(d) if d.is_finite() && d > 0.0 => {
                let scaled = (f64::from(d) * 100.0).round() as u32;
                (scaled > 0).then_some((1, scaled))
            }
            _ => None,
        }
    }

    fn write_formatted(self, out: &mut String) -> bool {
        match self {
            Self::Width(w) if w > 0 => {
                let _ = write!(out, "{w}w");
                true
            }
            Self::Density(d) if d.is_finite() && d > 0.0 => {
                let scaled = (f64::from(d) * 100.0).round() as u64;
                if scaled == 0 {
                    return false;
                }
                let (whole, frac) = (scaled / 100, scaled % 100);
                if frac == 0 { let _ = write!(out, "{whole}x"); }
                else if frac % 10 == 0 { let _ = write!(out, "{whole}.{}x", frac / 10); }
                else { let _ = write!(out, "{whole}.{frac:02}x"); }
                true
            }
            _ => false,
        }
    }
}

/// One owned responsive `srcset` candidate pair (`url` + width or pixel-density descriptor).
#[derive(Debug, Clone, PartialEq)]
pub struct ImageCandidate {
    /// Candidate URL or `asset://` URI.
    pub url: String,
    /// Width (`w`) or pixel-density (`x`) descriptor.
    pub descriptor: ImageDescriptor,
}

impl ImageCandidate {
    /// Creates a width-descriptor candidate (`<url> <width>w`).
    #[must_use]
    pub fn width(url: impl Into<String>, width: u16) -> Self {
        Self { url: url.into(), descriptor: ImageDescriptor::Width(width) }
    }

    /// Creates a pixel-density candidate (`<url> <density>x`).
    #[must_use]
    pub fn density(url: impl Into<String>, density: f32) -> Self {
        Self { url: url.into(), descriptor: ImageDescriptor::Density(density) }
    }
}

/// Zero-copy borrowed candidate returned by [`parse_srcset`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParsedSrcsetCandidate<'a> {
    /// Borrowed candidate URL slice.
    pub url: &'a str,
    /// Parsed descriptor (omitted descriptor defaults to `Density(1.0)` per HTML §4.8.4.2.1).
    pub descriptor: ImageDescriptor,
}

/// Validation failure returned by [`parse_srcset`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SrcsetError {
    /// Input exceeded [`MAX_IMAGE_SRCSET_BYTES`].
    TooLarge,
    /// Malformed URL or descriptor token.
    MalformedCandidate,
    /// Width (`w`) and density (`x`) descriptors were mixed in the same `srcset`.
    MixedDescriptorFamilies,
    /// Two candidates declared the same width or pixel density.
    DuplicateDescriptor,
}

struct SrcsetDescriptorGuard {
    family: Option<u8>,
    seen: Vec<u32>,
}

impl SrcsetDescriptorGuard {
    fn new(cap: usize) -> Self {
        Self { family: None, seen: Vec::with_capacity(cap) }
    }

    fn check(&self, desc: ImageDescriptor) -> Result<(u8, u32), SrcsetError> {
        let Some((fam, key)) = desc.dedup_key() else {
            return Err(SrcsetError::MalformedCandidate);
        };
        if self.family.is_some_and(|expected| fam != expected) {
            return Err(SrcsetError::MixedDescriptorFamilies);
        }
        if self.seen.contains(&key) {
            return Err(SrcsetError::DuplicateDescriptor);
        }
        Ok((fam, key))
    }

    fn commit(&mut self, fam: u8, key: u32) {
        self.family = Some(fam);
        self.seen.push(key);
    }
}

/// Formats `candidates` into a valid HTML `srcset` attribute string.
#[must_use]
pub fn format_srcset(candidates: &[ImageCandidate]) -> String {
    let mut out = String::new();
    let mut guard = SrcsetDescriptorGuard::new(candidates.len().min(16));
    let mut desc_buf = String::new();

    for c in candidates {
        let url = c.url.trim();
        let Ok((fam, key)) = guard.check(c.descriptor) else { continue };
        if !is_valid_candidate_url(url) { continue; }
        desc_buf.clear();
        if !c.descriptor.write_formatted(&mut desc_buf) { continue; }
        let added = if out.is_empty() { 0 } else { 2 } + url.len() + 1 + desc_buf.len();
        if out.len() + added > MAX_IMAGE_SRCSET_BYTES { break; }
        if !out.is_empty() { out.push_str(", "); }
        out.push_str(url);
        out.push(' ');
        out.push_str(&desc_buf);
        guard.commit(fam, key);
    }
    out
}

/// Parses an HTML `srcset` string into borrowed [`ParsedSrcsetCandidate`]s.
pub fn parse_srcset(raw: &str) -> Result<Vec<ParsedSrcsetCandidate<'_>>, SrcsetError> {
    if raw.len() > MAX_IMAGE_SRCSET_BYTES {
        return Err(SrcsetError::TooLarge);
    }
    let mut out = Vec::new();
    let mut guard = SrcsetDescriptorGuard::new(8);

    for (url, desc_opt) in tokenize_srcset(raw) {
        if !is_valid_candidate_url(url) {
            return Err(SrcsetError::MalformedCandidate);
        }
        let descriptor = match desc_opt {
            Some(d) => parse_descriptor(d).ok_or(SrcsetError::MalformedCandidate)?,
            None => ImageDescriptor::Density(1.0),
        };
        let (fam, key) = guard.check(descriptor)?;
        guard.commit(fam, key);
        out.push(ParsedSrcsetCandidate { url, descriptor });
    }
    Ok(out)
}

/// Sanitizes an author-provided `srcset` string using `sanitize_url`.
#[must_use]
pub fn sanitize_srcset_with<'a, F>(raw: &'a str, mut sanitize_url: F) -> String
where
    F: FnMut(&'a str) -> Option<Cow<'a, str>>,
{
    if raw.len() > MAX_IMAGE_SRCSET_BYTES {
        return String::new();
    }
    let mut out = String::new();
    let mut guard = SrcsetDescriptorGuard::new(8);
    let mut desc_buf = String::new();

    for (url_raw, desc_opt) in tokenize_srcset(raw) {
        if !is_valid_candidate_url(url_raw) { continue; }
        let descriptor = match desc_opt {
            Some(d) => match parse_descriptor(d) { Some(p) => p, None => continue },
            None => ImageDescriptor::Density(1.0),
        };
        let Ok((fam, key)) = guard.check(descriptor) else { continue };
        let Some(safe_url) = sanitize_url(url_raw) else { continue };
        if !is_valid_candidate_url(&safe_url) { continue; }
        desc_buf.clear();
        if desc_opt.is_some() && !descriptor.write_formatted(&mut desc_buf) { continue; }
        let added = if out.is_empty() { 0 } else { 2 }
            + safe_url.len()
            + if desc_opt.is_some() { 1 + desc_buf.len() } else { 0 };
        if out.len() + added > MAX_IMAGE_SRCSET_BYTES { break; }
        if !out.is_empty() { out.push_str(", "); }
        out.push_str(&safe_url);
        if desc_opt.is_some() {
            out.push(' ');
            out.push_str(&desc_buf);
        }
        guard.commit(fam, key);
    }
    out
}

fn tokenize_srcset(raw: &str) -> Vec<(&str, Option<&str>)> {
    let bytes = raw.as_bytes();
    let (n, mut i, mut out) = (bytes.len(), 0usize, Vec::new());

    while i < n {
        while i < n && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') { i += 1; }
        if i >= n { break; }
        let url_start = i;
        let is_data = raw[i..].get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:"));
        let mut saw_data_comma = false;
        while i < n && !bytes[i].is_ascii_whitespace() {
            if bytes[i] == b',' {
                if is_data && !saw_data_comma {
                    saw_data_comma = true;
                    i += 1;
                    continue;
                }
                break;
            }
            i += 1;
        }
        let url = &raw[url_start..i];
        if i < n && bytes[i] == b',' {
            i += 1;
            out.push((url, None));
            continue;
        }
        while i < n && bytes[i].is_ascii_whitespace() { i += 1; }
        if i >= n || bytes[i] == b',' {
            if i < n && bytes[i] == b',' { i += 1; }
            out.push((url, None));
            continue;
        }
        let desc_start = i;
        while i < n && bytes[i] != b',' { i += 1; }
        let desc_seg = raw[desc_start..i].trim();
        if i < n && bytes[i] == b',' { i += 1; }
        out.push((url, (!desc_seg.is_empty()).then_some(desc_seg)));
    }
    out
}

#[inline]
fn is_valid_candidate_url(url: &str) -> bool {
    if url.is_empty() || url.len() > MAX_IMAGE_URL_BYTES {
        return false;
    }
    let is_data = url.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:"));
    let mut commas = 0u8;
    for b in url.bytes() {
        if b <= 0x20 || b == 0x7F { return false; }
        if b == b',' {
            if !is_data || commas >= 1 { return false; }
            commas += 1;
        }
    }
    true
}

fn parse_descriptor(desc: &str) -> Option<ImageDescriptor> {
    if desc.bytes().any(|b| b.is_ascii_whitespace()) { return None; }
    if let Some(w) = desc.strip_suffix('w') {
        if !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit()) {
            let px = w.parse::<u16>().ok()?;
            return (px > 0).then_some(ImageDescriptor::Width(px));
        }
    } else if let Some(x) = desc.strip_suffix('x')
        && !x.is_empty()
        && x.bytes().all(|b| b.is_ascii_digit() || b == b'.')
    {
        let d = x.parse::<f32>().ok()?;
        if d.is_finite() && d > 0.0 && (f64::from(d) * 100.0).round() as u64 > 0 {
            return Some(ImageDescriptor::Density(d));
        }
    }
    None
}

/// Evaluates an HTML `sizes` attribute string into a CSS pixel slot width.
#[must_use]
pub fn evaluate_sizes(sizes: &str, viewport_width_px: f32, root_font_px: f32) -> f32 {
    let vp = if viewport_width_px.is_finite() && viewport_width_px > 0.0 { viewport_width_px } else { 1024.0 };
    let rem = if root_font_px.is_finite() && root_font_px > 0.0 { root_font_px } else { 16.0 };
    let trimmed = sizes.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_IMAGE_SIZES_BYTES { return vp; }
    for entry in trimmed.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if entry.starts_with('(') {
            let Some(close) = entry.find(')') else { continue };
            if eval_media_width_cond(&entry[1..close], vp, rem)
                && let Some(px) = eval_css_length(entry[close + 1..].trim(), vp, rem)
            {
                return px;
            }
        } else if let Some(px) = eval_css_length(entry, vp, rem) {
            return px;
        }
    }
    vp
}

fn eval_media_width_cond(cond: &str, vp: f32, rem: f32) -> bool {
    let c = cond.trim();
    if let Some((prop, val)) = c.split_once(':') {
        let Some(bound) = eval_css_length(val.trim(), vp, rem) else { return false };
        let p = prop.trim();
        (p.eq_ignore_ascii_case("max-width") && vp <= bound)
            || (p.eq_ignore_ascii_case("min-width") && vp >= bound)
    } else if let Some((lhs, rhs)) = c.split_once("<=") {
        lhs.trim().eq_ignore_ascii_case("width") && eval_css_length(rhs.trim(), vp, rem).is_some_and(|b| vp <= b)
    } else if let Some((lhs, rhs)) = c.split_once(">=") {
        lhs.trim().eq_ignore_ascii_case("width") && eval_css_length(rhs.trim(), vp, rem).is_some_and(|b| vp >= b)
    } else {
        false
    }
}

fn eval_css_length(raw: &str, vp: f32, rem: f32) -> Option<f32> {
    let s = raw.trim();
    if let Some(inner) = s.strip_prefix("calc(").and_then(|r| r.strip_suffix(')')) {
        if let Some((a, b)) = inner.split_once(" - ") {
            return Some((eval_css_length(a, vp, rem)? - eval_css_length(b, vp, rem)?).max(0.0));
        }
        if let Some((a, b)) = inner.split_once(" + ") {
            return Some((eval_css_length(a, vp, rem)? + eval_css_length(b, vp, rem)?).max(0.0));
        }
        return eval_css_length(inner, vp, rem);
    }
    let val = if let Some(n) = s.strip_suffix("px") { n.trim().parse::<f32>().ok()? }
    else if let Some(n) = s.strip_suffix("vw") { n.trim().parse::<f32>().ok()? * vp / 100.0 }
    else if let Some(n) = s.strip_suffix("rem") { n.trim().parse::<f32>().ok()? * rem }
    else if let Some(n) = s.strip_suffix("em") { n.trim().parse::<f32>().ok()? * rem }
    else if s == "0" { 0.0 }
    else { return None };
    (val.is_finite() && val >= 0.0).then_some(val)
}

/// Shared allocation-free single-pass candidate selector used by both [`select_responsive_candidate`]
/// and [`PreparedSrcset::select`].
fn select_candidate_from_iter<'a>(
    first_descriptor: ImageDescriptor,
    candidates: impl Iterator<Item = (&'a str, ImageDescriptor)>,
    fallback_url: &'a str,
    sizes: Option<&str>,
    viewport_width_px: f32,
    dpr: f32,
) -> &'a str {
    let safe_dpr = if dpr.is_finite() && dpr > 0.0 { dpr.clamp(0.5, 4.0) } else { 1.0 };
    match first_descriptor {
        ImageDescriptor::Width(_) => {
            let slot_w = sizes
                .map(|s| evaluate_sizes(s, viewport_width_px, 16.0))
                .unwrap_or_else(|| {
                    if viewport_width_px.is_finite() && viewport_width_px > 0.0 {
                        viewport_width_px
                    } else {
                        1024.0
                    }
                });
            let target_w = (slot_w * safe_dpr).ceil().max(1.0);
            let mut best_ge: Option<(u16, &'a str)> = None;
            let mut largest: Option<(u16, &'a str)> = None;
            for (url, desc) in candidates {
                let ImageDescriptor::Width(w) = desc else { continue };
                if f32::from(w) >= target_w && best_ge.is_none_or(|(bw, _)| w < bw) {
                    best_ge = Some((w, url));
                }
                if largest.is_none_or(|(lw, _)| w > lw) {
                    largest = Some((w, url));
                }
            }
            best_ge.or(largest).map_or(fallback_url, |(_, url)| url)
        }
        ImageDescriptor::Density(_) => {
            let mut best_ge: Option<(f32, &'a str)> = None;
            let mut largest: Option<(f32, &'a str)> = None;
            let mut has_1x = false;
            for (url, desc) in candidates {
                let ImageDescriptor::Density(d) = desc else { continue };
                if (d - 1.0).abs() < 0.005 {
                    has_1x = true;
                }
                if d >= safe_dpr && best_ge.is_none_or(|(bd, _)| d < bd) {
                    best_ge = Some((d, url));
                }
                if largest.is_none_or(|(ld, _)| d > ld) {
                    largest = Some((d, url));
                }
            }
            // HTML §4.8.4.2.1: non-empty `src` acts as implicit `1x` when density srcset omits `1x`.
            if !has_1x && !fallback_url.trim().is_empty() {
                if 1.0 >= safe_dpr && best_ge.is_none_or(|(bd, _)| 1.0 < bd) {
                    best_ge = Some((1.0, fallback_url));
                }
                if largest.is_none_or(|(ld, _)| 1.0 > ld) {
                    largest = Some((1.0, fallback_url));
                }
            }
            best_ge.or(largest).map_or(fallback_url, |(_, url)| url)
        }
    }
}

/// Deterministically selects the best candidate URL for `(viewport_width_px, dpr)` per HTML
/// image-source selection:
/// - For `Width` candidates: evaluates `sizes` (or `viewport_width_px`), multiplies by `dpr`, and
///   picks the smallest candidate `>= target_phys_w` (else largest).
/// - For `Density` candidates: treats non-empty `fallback_url` (`src`) as an implicit `1x`
///   candidate whenever `candidates` has no explicit `1x` entry, then picks the smallest density
///   `>= dpr` (else largest).
#[must_use]
pub fn select_responsive_candidate<'a>(
    candidates: &[ParsedSrcsetCandidate<'a>],
    fallback_url: &'a str,
    sizes: Option<&str>,
    viewport_width_px: f32,
    dpr: f32,
) -> &'a str {
    let Some(first) = candidates.first() else {
        return fallback_url;
    };
    select_candidate_from_iter(
        first.descriptor,
        candidates.iter().map(|c| (c.url, c.descriptor)),
        fallback_url,
        sizes,
        viewport_width_px,
        dpr,
    )
}

/// Pre-parsed, pre-validated responsive image source set with pre-computed URL hashes.
///
/// Build once via [`Self::parse`] when an image's `src` / `srcset` / `sizes` changes, then call
/// [`Self::select`] or [`Self::select_with_hash`] on every layout, resize, or DPR change with
/// **zero heap allocations** and **zero per-draw hashing**.
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedSrcset {
    candidates: Vec<(ImageCandidate, u64)>,
    fallback_url: Option<(String, u64)>,
    sizes: Option<String>,
}

impl PreparedSrcset {
    /// Parses and validates `fallback_url`, `srcset`, and `sizes` once through
    /// [`super::is_safe_image_uri`] and [`parse_srcset`], pre-computing each candidate's
    /// [`crate::cache::image_src_hash`].
    #[must_use]
    pub fn parse(fallback_url: &str, srcset: &str, sizes: Option<&str>) -> Self {
        let fallback_url = super::validate_placeholder_uri(fallback_url)
            .map(|u| (u.to_owned(), crate::cache::image_src_hash(u)));
        let sizes = sizes.and_then(super::validate_sizes).map(str::to_owned);
        let raw_srcset = srcset.trim();
        let candidates = if !raw_srcset.is_empty() && let Ok(parsed) = parse_srcset(raw_srcset) {
            parsed.into_iter().filter(|c| super::is_safe_image_uri(c.url))
                .map(|c| (ImageCandidate { url: c.url.to_owned(), descriptor: c.descriptor }, crate::cache::image_src_hash(c.url)))
                .collect()
        } else { Vec::new() };
        Self { candidates, fallback_url, sizes }
    }

    /// Deterministically selects the best validated `(url, url_hash)` for `(viewport_width_px, dpr)`
    /// with **zero heap allocations** and **zero per-draw hashing**.
    #[must_use]
    pub fn select_with_hash(&self, viewport_width_px: f32, dpr: f32) -> Option<(&str, u64)> {
        let (fallback, fallback_hash) = self.fallback_url.as_ref().map_or(("", 0), |(u, h)| (u.as_str(), *h));
        let Some((first, _)) = self.candidates.first() else {
            return (!fallback.is_empty()).then_some((fallback, fallback_hash));
        };
        let chosen = select_candidate_from_iter(
            first.descriptor,
            self.candidates.iter().map(|(c, _)| (c.url.as_str(), c.descriptor)),
            fallback, self.sizes.as_deref(), viewport_width_px, dpr,
        );
        if chosen.is_empty() { return None; }
        let hash = self.candidates.iter().find(|(c, _)| core::ptr::eq(c.url.as_str(), chosen))
            .map_or(fallback_hash, |(_, h)| *h);
        Some((chosen, hash))
    }

    /// Deterministically selects the best validated URL for `(viewport_width_px, dpr)` with **zero
    /// heap allocations**.
    #[must_use]
    pub fn select(&self, viewport_width_px: f32, dpr: f32) -> Option<&str> {
        self.select_with_hash(viewport_width_px, dpr).map(|(u, _)| u)
    }
}

/// Unified validated source-resolution path consumed by Web, Skia, and native image leaves:
/// validates `fallback_url` and every candidate in `srcset` through [`super::is_safe_image_uri`],
/// applies `sizes` when valid, and deterministically picks the best safe URL for
/// `(viewport_width_px, dpr)`.
#[must_use]
pub fn resolve_validated_image_source<'a>(
    fallback_url: &'a str, srcset: &'a str, sizes: Option<&'a str>, viewport_width_px: f32, dpr: f32,
) -> Option<&'a str> {
    let safe_fallback = super::validate_placeholder_uri(fallback_url).unwrap_or("");
    let safe_sizes = sizes.and_then(super::validate_sizes);
    let raw_srcset = srcset.trim();
    if !raw_srcset.is_empty() && let Ok(parsed) = parse_srcset(raw_srcset) {
        let valid: Vec<ParsedSrcsetCandidate<'a>> =
            parsed.into_iter().filter(|c| super::is_safe_image_uri(c.url)).collect();
        if !valid.is_empty() {
            let chosen = select_responsive_candidate(&valid, safe_fallback, safe_sizes, viewport_width_px, dpr);
            if !chosen.is_empty() { return Some(chosen); }
        }
    }
    (!safe_fallback.is_empty()).then_some(safe_fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_srcset_dedupes_forbids_mixing_and_never_leaves_trailing_comma() {
        let out = format_srcset(&[
            ImageCandidate::width("/img-400.webp", 400),
            ImageCandidate::width("/img-400-dup.webp", 400),
            ImageCandidate::density("/mixed.webp", 2.0),
            ImageCandidate::width("/img-800.webp", 800),
            ImageCandidate::width("/bad,comma.webp", 1200),
            ImageCandidate::width("/zero.webp", 0),
        ]);
        assert_eq!(out, "/img-400.webp 400w, /img-800.webp 800w");
        let tiny = format_srcset(&[
            ImageCandidate::density("/a.webp", 1.0),
            ImageCandidate::density("/tiny.webp", 0.0001),
        ]);
        assert_eq!(tiny, "/a.webp 1x");
    }

    #[test]
    fn parse_and_sanitize_srcset_preserve_data_uris_and_reject_mixed_or_duplicate() {
        let parsed = parse_srcset("data:image/png;base64,iVBORw0KGgo= 1x, https://cdn.nv.dev/2x.webp 2x").unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].url, "data:image/png;base64,iVBORw0KGgo=");
        assert_eq!(parsed[0].descriptor, ImageDescriptor::Density(1.0));
        assert_eq!(parsed[1].url, "https://cdn.nv.dev/2x.webp");
        assert_eq!(parsed[1].descriptor, ImageDescriptor::Density(2.0));
        assert_eq!(parse_srcset("/a.webp 400w, /b.webp 2x"), Err(SrcsetError::MixedDescriptorFamilies));
        assert_eq!(parse_srcset("/a.webp 400w, /b.webp 400w"), Err(SrcsetError::DuplicateDescriptor));

        let sanitized = sanitize_srcset_with(
            "https://cdn.nv.dev/a.avif 480w, javascript:alert(1) 800w, asset://hero-960.webp 960w, /dup.webp 480w, /mixed.webp 2x",
            |u| {
                if u.starts_with("javascript:") { None }
                else if let Some(rel) = u.strip_prefix("asset://") { Some(Cow::Owned(format!("assets/{rel}"))) }
                else { Some(Cow::Borrowed(u)) }
            },
        );
        assert_eq!(sanitized, "https://cdn.nv.dev/a.avif 480w, assets/hero-960.webp 960w");
    }

    #[test]
    fn select_responsive_candidate_covers_width_implicit_1x_explicit_1x_and_fractional_dpr() {
        let sizes = "(max-width: 600px) 100vw, (max-width: 1200px) 50vw, 400px";
        assert!((evaluate_sizes(sizes, 400.0, 16.0) - 400.0).abs() < 0.01);
        assert!((evaluate_sizes(sizes, 1000.0, 16.0) - 500.0).abs() < 0.01);
        assert!((evaluate_sizes(sizes, 1440.0, 16.0) - 400.0).abs() < 0.01);

        let w_cands = parse_srcset("/s.avif 400w, /m.avif 800w, /l.avif 1600w").unwrap();
        assert_eq!(select_responsive_candidate(&w_cands, "/fallback.png", Some(sizes), 1440.0, 2.0), "/m.avif");
        assert_eq!(select_responsive_candidate(&w_cands, "/fallback.png", Some(sizes), 1000.0, 2.0), "/l.avif");
        assert_eq!(select_responsive_candidate(&w_cands, "/fallback.png", None, 2000.0, 2.0), "/l.avif");
        assert_eq!(select_responsive_candidate(&[], "/fallback.png", Some(sizes), 1000.0, 2.0), "/fallback.png");

        // Implicit 1x from fallback_url (`src="/base.png" srcset="/retina.png 2x"`):
        let retina_only = parse_srcset("/retina.png 2x").unwrap();
        assert_eq!(select_responsive_candidate(&retina_only, "/base.png", None, 800.0, 1.0), "/base.png");
        assert_eq!(select_responsive_candidate(&retina_only, "/base.png", None, 800.0, 1.5), "/retina.png");
        assert_eq!(select_responsive_candidate(&retina_only, "/base.png", None, 800.0, 2.0), "/retina.png");

        // Explicit 1x overrides fallback_url at DPR 1.0; fractional 1.5x picks 1.5x.
        let explicit = parse_srcset("/one.png 1x, /mid.png 1.5x, /two.png 2x").unwrap();
        assert_eq!(select_responsive_candidate(&explicit, "/base.png", None, 800.0, 1.0), "/one.png");
        assert_eq!(select_responsive_candidate(&explicit, "/base.png", None, 800.0, 1.5), "/mid.png");
        assert_eq!(select_responsive_candidate(&explicit, "/base.png", None, 800.0, 3.0), "/two.png");
    }

    #[test]
    fn resolve_validated_and_prepared_srcset_reject_unsafe_fallbacks_and_malformed_lists() {
        // Unsafe fallback with empty/malformed srcset yields None.
        assert_eq!(resolve_validated_image_source("javascript:alert(1)", "", None, 800.0, 1.0), None);
        assert_eq!(resolve_validated_image_source("//evil.example/a.png", "/a.png 400w, /b.png 2x", None, 800.0, 1.0), None);
        // Safe fallback survives malformed srcset.
        assert_eq!(
            resolve_validated_image_source("/safe.webp", "/a.png 400w, /b.png 2x", None, 800.0, 1.0),
            Some("/safe.webp")
        );
        // Mixed safe + unsafe candidates filter out unsafe schemes deterministically.
        let prepared = PreparedSrcset::parse(
            "javascript:alert(1)",
            "javascript:alert(2) 400w, /valid-800.avif 800w, file:///etc/passwd 1600w",
            Some("100vw"),
        );
        assert_eq!(prepared.select(400.0, 1.0), Some("/valid-800.avif"));
        assert_eq!(prepared.select(1200.0, 2.0), Some("/valid-800.avif"));
        assert_eq!(
            resolve_validated_image_source(
                "javascript:alert(1)",
                "javascript:alert(2) 400w, /valid-800.avif 800w",
                Some("100vw"),
                400.0,
                1.0,
            ),
            Some("/valid-800.avif")
        );
    }
}
