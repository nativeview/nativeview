//! Responsive image descriptors (`srcset`, `sizes`), deterministic candidate selection,
//! bounded URI/attribute validation, and shared progressive blur-up reveal lifecycle for `nv.image`.
//!
//! HTTP `Accept` format negotiation lives single-sourced in `nativeview_server::image_negotiation`.

mod srcset;

pub use srcset::{
    evaluate_sizes, format_srcset, parse_srcset, resolve_validated_image_source,
    sanitize_srcset_with, select_responsive_candidate, ImageCandidate, ImageDescriptor,
    ParsedSrcsetCandidate, PreparedSrcset, SrcsetError, MAX_IMAGE_SIZES_BYTES,
    MAX_IMAGE_SRCSET_BYTES,
};

use crate::cache::data_uri::{is_valid_base64_syntax, parse_base64_data_uri_syntax};
use crate::policy::MAX_IMAGE_URL_BYTES;

/// Supported raster image formats for responsive delivery and variant selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageFormat {
    /// AV1 Image File Format (`image/avif`).
    Avif,
    /// WebP (`image/webp`).
    Webp,
    /// Portable Network Graphics (`image/png`).
    Png,
    /// JPEG (`image/jpeg`).
    Jpeg,
    /// Graphics Interchange Format (`image/gif`).
    Gif,
}

impl ImageFormat {
    /// Canonical MIME type for this format.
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

    /// Preferred lowercase file extension without leading dot.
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

    /// Parses a file extension (with or without leading dot, ASCII case-insensitive).
    #[must_use]
    pub fn from_extension(ext: &str) -> Option<Self> {
        let e = ext.trim().trim_start_matches('.');
        if e.eq_ignore_ascii_case("avif") { Some(Self::Avif) }
        else if e.eq_ignore_ascii_case("webp") { Some(Self::Webp) }
        else if e.eq_ignore_ascii_case("png") { Some(Self::Png) }
        else if e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg") { Some(Self::Jpeg) }
        else if e.eq_ignore_ascii_case("gif") { Some(Self::Gif) }
        else { None }
    }

    /// Parses a MIME media type (ignoring optional parameters after `;`).
    #[must_use]
    pub fn from_mime(mime: &str) -> Option<Self> {
        let base = mime.split(';').next().unwrap_or("").trim();
        if base.eq_ignore_ascii_case("image/avif") { Some(Self::Avif) }
        else if base.eq_ignore_ascii_case("image/webp") { Some(Self::Webp) }
        else if base.eq_ignore_ascii_case("image/png") { Some(Self::Png) }
        else if base.eq_ignore_ascii_case("image/jpeg") || base.eq_ignore_ascii_case("image/jpg") {
            Some(Self::Jpeg)
        } else if base.eq_ignore_ascii_case("image/gif") { Some(Self::Gif) }
        else { None }
    }
}

nativeview_store::word_newtype! {
    /// Bitflags stored in `Image::presentation_flags` controlling progressive reveal, inset ring,
    /// and loading hints.
    pub struct ImageFlags(pub u8);
}

impl ImageFlags {
    /// No special presentation flags.
    pub const NONE: Self = Self(0);
    /// Smoothly fade/de-blur from placeholder into the loaded image; honors reduced motion.
    pub const BLUR_UP: u8 = 1 << 0;
    /// Paint a subtle semi-transparent 1px inset ring around the image (`natural image border`).
    pub const INSET_RING: u8 = 1 << 1;
    /// Defer off-screen loading (`loading="lazy"` on Web).
    pub const LAZY_LOAD: u8 = 1 << 2;

    /// Raw bitmask value.
    #[must_use]
    #[inline]
    pub const fn bits(self) -> u8 { self.0 }

    /// Returns `true` when every bit in `mask` is set.
    #[must_use]
    #[inline]
    pub const fn contains(self, mask: u8) -> bool { (self.0 & mask) == mask }

    /// Returns `self` with `mask` enabled (`enabled = true`) or cleared (`enabled = false`).
    #[must_use]
    #[inline]
    pub const fn with(self, mask: u8, enabled: bool) -> Self {
        if enabled { Self(self.0 | mask) } else { Self(self.0 & !mask) }
    }
}

/// Shared zero-allocation image URI safety check used across placeholders, responsive `srcset`
/// candidates, and unified source resolution.
///
/// Accepts valid base64 `data:image/<raster>` (PNG, JPEG, WebP, AVIF, GIF, BMP, ICO — rejecting
/// SVG/HTML and malformed base64), `asset://`, `https://`, `http://`, and relative paths (no `//`
/// protocol-relative URLs or unknown schemes like `javascript:` / `vbscript:` / `file:`).
#[must_use]
pub fn is_safe_image_uri(raw: &str) -> bool {
    validate_placeholder_uri(raw).is_some()
}

/// Validates a bounded, scheme-safe `placeholder_uri` for progressive blur-up reveal with **zero
/// heap allocations** (checks base64 syntax without allocating/discarding a decoded buffer).
#[must_use]
pub fn validate_placeholder_uri(raw: &str) -> Option<&str> {
    let t = validate_bounded_str(raw, MAX_IMAGE_URL_BYTES)?;
    if t.bytes().any(|b| b.is_ascii_whitespace()) {
        return None;
    }
    if let Some(rest) = strip_prefix_ci(t, "data:") {
        let (meta, payload) = parse_base64_data_uri_syntax(rest)?;
        let mime = meta.mime;
        let safe_raster = mime.eq_ignore_ascii_case("image/png")
            || mime.eq_ignore_ascii_case("image/jpeg")
            || mime.eq_ignore_ascii_case("image/jpg")
            || mime.eq_ignore_ascii_case("image/webp")
            || mime.eq_ignore_ascii_case("image/avif")
            || mime.eq_ignore_ascii_case("image/gif")
            || mime.eq_ignore_ascii_case("image/bmp")
            || mime.eq_ignore_ascii_case("image/x-icon");
        if !safe_raster || !is_valid_base64_syntax(payload) {
            return None;
        }
        return Some(t);
    }
    if strip_prefix_ci(t, "https://").is_some()
        || strip_prefix_ci(t, "http://").is_some()
        || strip_prefix_ci(t, "asset://").is_some()
    {
        return Some(t);
    }
    if t.starts_with("//") {
        return None;
    }
    // Relative path: reject any unknown scheme (`javascript:`, `vbscript:`, `file:`, etc.).
    let prefix_before_slash = t.split(['/', '?', '#']).next().unwrap_or("");
    if prefix_before_slash.contains(':') {
        return None;
    }
    Some(t)
}

/// Validates a bounded `sizes` attribute string (`<= MAX_IMAGE_SIZES_BYTES`, no ASCII controls).
#[must_use]
pub fn validate_sizes(raw: &str) -> Option<&str> {
    validate_bounded_str(raw, MAX_IMAGE_SIZES_BYTES)
}

#[inline]
fn validate_bounded_str(raw: &str, max_len: usize) -> Option<&str> {
    let t = raw.trim();
    if t.is_empty() || t.len() > max_len || t.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return None;
    }
    Some(t)
}

#[inline]
fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    s.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        .then(|| &s[prefix.len()..])
}

/// Shared progressive blur-up reveal phase across Web, Skia, and native image leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImageRevealPhase {
    /// No image source active.
    #[default]
    Idle,
    /// Waiting for decode/network; show placeholder (blurred if `blur_up && !reduced_motion`).
    Placeholder,
    /// Decoded image arrived and is transitioning cleanly from blurred placeholder to sharp pixels.
    Revealing,
    /// Final sharp image is visible (immediate on cache hit or `reduced_motion`).
    Loaded,
    /// Primary image failed to load; blur is cleared so fallback/alt renders cleanly.
    Error,
}

/// Generation-fenced reveal controller preventing stale load completions, duplicate transitions,
/// post-success error regressions, and flash-on-cache-hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImageRevealState {
    generation: u64,
    phase: ImageRevealPhase,
    blur_up: bool,
    reduced_motion: bool,
}

impl ImageRevealState {
    /// Creates a new reveal state for an image node.
    #[must_use]
    pub const fn new(blur_up: bool, reduced_motion: bool) -> Self {
        Self { generation: 0, phase: ImageRevealPhase::Idle, blur_up, reduced_motion }
    }

    /// Current reveal phase.
    #[must_use]
    #[inline]
    pub const fn phase(self) -> ImageRevealPhase { self.phase }

    /// Active source generation (pass to async completions to reject stale responses).
    #[must_use]
    #[inline]
    pub const fn generation(self) -> u64 { self.generation }

    /// Whether the blur filter should currently be applied (`Placeholder` only, never under reduced motion).
    #[must_use]
    #[inline]
    pub const fn is_blurred(self) -> bool {
        self.blur_up && !self.reduced_motion && matches!(self.phase, ImageRevealPhase::Placeholder)
    }

    /// Updates `reduced_motion` live; if enabled mid-reveal, settles immediately to `Loaded`.
    pub fn set_reduced_motion(&mut self, reduced_motion: bool) {
        self.reduced_motion = reduced_motion;
        if reduced_motion && self.phase == ImageRevealPhase::Revealing {
            self.phase = ImageRevealPhase::Loaded;
        }
    }

    /// Begins loading a new source, incrementing `generation`. Jumps to `Loaded` on `already_cached`.
    pub fn on_source_changed(&mut self, blur_up: bool, reduced_motion: bool, already_cached: bool) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.blur_up = blur_up;
        self.reduced_motion = reduced_motion;
        self.phase = if already_cached { ImageRevealPhase::Loaded } else { ImageRevealPhase::Placeholder };
        self.generation
    }

    /// Records a load completion for `generation`; only transitions from `Placeholder` (ignoring
    /// stale generations and duplicate/post-error completions).
    pub fn on_load_complete(&mut self, generation: u64) -> bool {
        if generation != self.generation || self.phase != ImageRevealPhase::Placeholder {
            return false;
        }
        self.phase = if self.blur_up && !self.reduced_motion {
            ImageRevealPhase::Revealing
        } else {
            ImageRevealPhase::Loaded
        };
        true
    }

    /// Completes the reveal transition into [`ImageRevealPhase::Loaded`].
    pub fn on_reveal_settled(&mut self, generation: u64) {
        if generation == self.generation && self.phase == ImageRevealPhase::Revealing {
            self.phase = ImageRevealPhase::Loaded;
        }
    }

    /// Records a load error for `generation`; only transitions from `Placeholder` (cannot regress
    /// an already-loaded/revealing image on a duplicate same-generation error callback).
    pub fn on_load_error(&mut self, generation: u64) -> bool {
        if generation != self.generation || self.phase != ImageRevealPhase::Placeholder {
            return false;
        }
        self.phase = ImageRevealPhase::Error;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_uri_validation_allows_safe_raster_and_rejects_unsafe_schemes() {
        assert!(validate_placeholder_uri("data:image/webp;base64,UklGRg==").is_some());
        assert!(validate_placeholder_uri("asset://lqip/hero.webp").is_some());
        assert!(validate_placeholder_uri("https://cdn.nv.dev/hero-tiny.jpg").is_some());
        assert!(validate_placeholder_uri("/assets/hero-tiny.png").is_some());
        assert_eq!(validate_placeholder_uri("data:image/svg+xml;base64,PHN2Zz4="), None);
        assert_eq!(validate_placeholder_uri("data:text/html;base64,PHNjcmlwdD4="), None);
        assert_eq!(validate_placeholder_uri("data:image/png,not-base64"), None);
        assert_eq!(validate_placeholder_uri("data:image/png;base64,!!!invalid!!!"), None);
        assert_eq!(validate_placeholder_uri("javascript:alert(1)"), None);
        assert_eq!(validate_placeholder_uri("//evil.example/a.png"), None);
        assert_eq!(validate_placeholder_uri("file:///etc/passwd"), None);
    }

    #[test]
    fn reveal_state_enforces_valid_predecessors_and_mid_reveal_reduced_motion() {
        let mut st = ImageRevealState::new(true, false);
        let g1 = st.on_source_changed(true, false, false);
        assert!(st.is_blurred());

        let g2 = st.on_source_changed(true, false, false);
        assert!(!st.on_load_complete(g1), "stale generation ignored");
        assert!(st.on_load_complete(g2));
        assert_eq!(st.phase(), ImageRevealPhase::Revealing);
        assert!(!st.on_load_complete(g2), "duplicate completion ignored");
        assert!(!st.on_load_error(g2), "post-success same-gen error cannot regress Revealing");

        // Mid-reveal reduced motion immediately settles to Loaded.
        st.set_reduced_motion(true);
        assert_eq!(st.phase(), ImageRevealPhase::Loaded);
        assert!(!st.on_load_error(g2), "post-load same-gen error ignored");

        // Cache hit skips Placeholder/Revealing.
        let _g3 = st.on_source_changed(true, false, true);
        assert_eq!(st.phase(), ImageRevealPhase::Loaded);

        // Error transitions only from Placeholder and clears blur.
        let g4 = st.on_source_changed(true, false, false);
        assert!(st.is_blurred());
        assert!(st.on_load_error(g4));
        assert_eq!(st.phase(), ImageRevealPhase::Error);
        assert!(!st.is_blurred());
        assert!(!st.on_load_complete(g4), "completion after Error ignored");
    }
}
