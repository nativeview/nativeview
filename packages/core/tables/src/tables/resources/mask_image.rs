//! Flat `FlatResource` codec for CSS `mask-image` + `mask-mode` (`nv.res.mask_image`,
//! `Visual::mask_image`) with zero-copy borrowed views over `ResourceStore`'s `u32` slab.

use std::sync::Arc;

use nativeview_abi::{
    Key64, NV_MASK_IMAGE_CONIC_HDR_WORDS, NV_MASK_IMAGE_IMAGE_HDR_WORDS,
    NV_MASK_IMAGE_LINEAR_HDR_WORDS, NV_MASK_IMAGE_MAX_STOPS, NV_MASK_IMAGE_MAX_URI_BYTES,
    NV_MASK_IMAGE_MIN_STOPS, NV_MASK_IMAGE_MODE_MASK, NV_MASK_IMAGE_MODE_SHIFT,
    NV_MASK_IMAGE_RADIAL_HDR_WORDS, NV_MASK_IMAGE_RESERVED_MASK, NV_MASK_IMAGE_TAG_CONIC,
    NV_MASK_IMAGE_TAG_IMAGE, NV_MASK_IMAGE_TAG_LINEAR, NV_MASK_IMAGE_TAG_MASK,
    NV_MASK_IMAGE_TAG_RADIAL, NV_MASK_MODE_ALPHA, NV_MASK_MODE_LUMINANCE, NV_MASK_MODE_MAX,
};
use nativeview_store::{FlatResource, ValidatedWords};

use crate::paint::{stops_are_normalized, GradientStop};

use super::GradientStopsView;

/// CSS `mask-mode` (`alpha` vs `luminance`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MaskMode {
    /// Mask opacity comes from the mask image's alpha channel (`mask-mode: alpha`, default).
    #[default]
    Alpha = 0,
    /// Mask opacity comes from Rec. 709 luminance × alpha (`mask-mode: luminance`).
    Luminance = 1,
}

impl MaskMode {
    /// Decodes a raw discriminant byte into a [`MaskMode`].
    #[inline(always)]
    pub const fn try_from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Alpha),
            1 => Some(Self::Luminance),
            _ => None,
        }
    }

    /// Returns the CSS keyword representation (`"alpha"` or `"luminance"`).
    #[inline(always)]
    pub const fn as_css(self) -> &'static str {
        match self {
            Self::Alpha => "alpha",
            Self::Luminance => "luminance",
        }
    }
}

/// Mask image source payload carried inside [`MaskImage`].
#[derive(Debug, Clone, PartialEq)]
pub enum MaskImageKind {
    /// Linear gradient mask (`angle_deg` clockwise from 12 o'clock; `180.0` = top to bottom).
    Linear {
        /// Clockwise gradient direction angle in degrees.
        angle_deg: f32,
        /// Monotonic normalized color stops (`2..=4096`, offsets in `[0.0, 1.0]`).
        stops: Arc<[GradientStop]>,
    },
    /// Elliptical radial gradient mask with normalized center and half-extent radii.
    Radial {
        /// Normalized horizontal center (`0.5` = box center).
        cx: f32,
        /// Normalized vertical center (`0.5` = box center).
        cy: f32,
        /// Normalized horizontal radius relative to box half-width (finite, `>= 0.0`).
        rx: f32,
        /// Normalized vertical radius relative to box half-height (finite, `>= 0.0`).
        ry: f32,
        /// Monotonic normalized color stops (`2..=4096`, offsets in `[0.0, 1.0]`).
        stops: Arc<[GradientStop]>,
    },
    /// Conic (sweep) gradient mask matching CSS `conic-gradient` clockwise from 12 o'clock.
    Conic {
        /// Normalized horizontal center (off-box centers allowed).
        cx: f32,
        /// Normalized vertical center (off-box centers allowed).
        cy: f32,
        /// Starting angle in radians clockwise from 12 o'clock.
        start_angle_rad: f32,
        /// Monotonic normalized color stops (`2..=4096`, offsets in `[0.0, 1.0]`).
        stops: Arc<[GradientStop]>,
    },
    /// Self-contained validated UTF-8 URI or asset path (`mask-image: url("...")`).
    Image {
        /// Validated URI/asset string (`1..=4096` bytes, no control or CSS-breakout chars).
        uri: Arc<str>,
    },
}

/// Owned CSS `mask-image` + `mask-mode` specification.
#[derive(Debug, Clone, PartialEq)]
pub struct MaskImage {
    /// Mask channel interpretation (`Alpha` or `Luminance`).
    pub mode: MaskMode,
    /// Mask source geometry or URI.
    pub kind: MaskImageKind,
}

impl MaskImage {
    /// Constructs a linear gradient mask with default [`MaskMode::Alpha`].
    pub fn linear(angle_deg: f32, stops: impl Into<Arc<[GradientStop]>>) -> Self {
        Self {
            mode: MaskMode::Alpha,
            kind: MaskImageKind::Linear {
                angle_deg,
                stops: stops.into(),
            },
        }
    }

    /// Constructs a radial gradient mask with default [`MaskMode::Alpha`].
    pub fn radial(cx: f32, cy: f32, rx: f32, ry: f32, stops: impl Into<Arc<[GradientStop]>>) -> Self {
        Self {
            mode: MaskMode::Alpha,
            kind: MaskImageKind::Radial {
                cx,
                cy,
                rx,
                ry,
                stops: stops.into(),
            },
        }
    }

    /// Constructs a conic gradient mask (start angle in radians clockwise from 12 o'clock).
    pub fn conic(
        cx: f32,
        cy: f32,
        start_angle_rad: f32,
        stops: impl Into<Arc<[GradientStop]>>,
    ) -> Self {
        Self {
            mode: MaskMode::Alpha,
            kind: MaskImageKind::Conic {
                cx,
                cy,
                start_angle_rad,
                stops: stops.into(),
            },
        }
    }

    /// Constructs a conic gradient mask from a start angle in degrees.
    pub fn conic_deg(
        cx: f32,
        cy: f32,
        start_angle_deg: f32,
        stops: impl Into<Arc<[GradientStop]>>,
    ) -> Self {
        Self::conic(cx, cy, start_angle_deg.to_radians(), stops)
    }

    /// Constructs a URI/asset image mask with default [`MaskMode::Alpha`].
    pub fn image(uri: impl Into<Arc<str>>) -> Self {
        Self {
            mode: MaskMode::Alpha,
            kind: MaskImageKind::Image { uri: uri.into() },
        }
    }

    /// Returns a copy of this mask using `mode`.
    #[inline]
    pub fn with_mode(mut self, mode: MaskMode) -> Self {
        self.mode = mode;
        self
    }

    /// Returns `true` when `uri` is a valid self-contained mask URI/asset path:
    /// - `1..=4096` UTF-8 bytes
    /// - zero ASCII control characters (`< 0x20` or `0x7F`, including NUL/CR/LF)
    /// - zero CSS string/url/tag breakout characters (`)`, `"`, `'`, `\`, `</`)
    /// - rejects leading UTF-8 BOM (`U+FEFF`), leading non-ASCII Unicode whitespace, and
    ///   whitespace-only values
    /// - rejects active script/HTML schemes (`javascript:`, `vbscript:`, `data:text/html`,
    ///   `data:application/xhtml`)
    pub fn is_valid_uri(uri: &str) -> bool {
        let bytes = uri.as_bytes();
        if bytes.is_empty() || bytes.len() > NV_MASK_IMAGE_MAX_URI_BYTES as usize {
            return false;
        }
        if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            return false;
        }
        for (i, &b) in bytes.iter().enumerate() {
            if b < 0x20 || b == 0x7F || matches!(b, b')' | b'"' | b'\'' | b'\\') {
                return false;
            }
            if b == b'<' && bytes.get(i + 1) == Some(&b'/') {
                return false;
            }
        }
        let mut trim = 0;
        while trim < bytes.len() && bytes[trim] == b' ' {
            trim += 1;
        }
        let rem = &bytes[trim..];
        if rem.is_empty() || starts_with_utf8_bom_or_ws(rem) {
            return false;
        }
        if starts_with_ascii_ci(rem, b"javascript:") || starts_with_ascii_ci(rem, b"vbscript:") {
            return false;
        }
        if starts_with_ascii_ci(rem, b"data:") {
            let mut mime = &rem[5..];
            while let Some(&b' ') = mime.first() {
                mime = &mime[1..];
            }
            if starts_with_ascii_ci(mime, b"text/html")
                || starts_with_ascii_ci(mime, b"application/xhtml")
            {
                return false;
            }
        }
        true
    }
}

#[inline]
fn starts_with_ascii_ci(bytes: &[u8], prefix: &[u8]) -> bool {
    bytes.len() >= prefix.len() && bytes[..prefix.len()].eq_ignore_ascii_case(prefix)
}

#[inline]
fn starts_with_utf8_bom_or_ws(bytes: &[u8]) -> bool {
    matches!(
        bytes,
        [0xEF, 0xBB, 0xBF, ..]
            | [0xC2, 0x85 | 0xA0, ..]
            | [0xE1, 0x9A, 0x80, ..]
            | [0xE2, 0x80, 0x80..=0x8A | 0xA8 | 0xA9 | 0xAF, ..]
            | [0xE2, 0x81, 0x9F, ..]
            | [0xE3, 0x80, 0x80, ..]
    )
}

/// Owned [`MaskImage`] wrapper stored as a flat `FlatResource` (`nv.res.mask_image`).
#[derive(Debug, Clone, PartialEq)]
pub struct MaskImageRes(pub MaskImage);

/// Zero-copy borrowed view over flat [`MaskImageRes`] words.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MaskImageView<'a> {
    /// Linear gradient mask.
    Linear {
        /// Mask channel interpretation.
        mode: MaskMode,
        /// Clockwise gradient direction angle in degrees.
        angle_deg: f32,
        /// Borrowed gradient color stops.
        stops: GradientStopsView<'a>,
    },
    /// Radial gradient mask.
    Radial {
        /// Mask channel interpretation.
        mode: MaskMode,
        /// Normalized horizontal center.
        cx: f32,
        /// Normalized vertical center.
        cy: f32,
        /// Normalized horizontal radius relative to box half-width.
        rx: f32,
        /// Normalized vertical radius relative to box half-height.
        ry: f32,
        /// Borrowed gradient color stops.
        stops: GradientStopsView<'a>,
    },
    /// Conic (sweep) gradient mask.
    Conic {
        /// Mask channel interpretation.
        mode: MaskMode,
        /// Normalized horizontal center.
        cx: f32,
        /// Normalized vertical center.
        cy: f32,
        /// Starting angle in radians clockwise from 12 o'clock.
        start_angle_rad: f32,
        /// Borrowed gradient color stops.
        stops: GradientStopsView<'a>,
    },
    /// URI/asset image mask referencing raw validated UTF-8 bytes inside the word slab.
    Image {
        /// Mask channel interpretation.
        mode: MaskMode,
        /// Borrowed validated UTF-8 URI string.
        uri: &'a str,
    },
}

impl MaskImageView<'_> {
    /// Returns the [`MaskMode`] of this mask view.
    #[inline(always)]
    pub const fn mode(self) -> MaskMode {
        match self {
            Self::Linear { mode, .. }
            | Self::Radial { mode, .. }
            | Self::Conic { mode, .. }
            | Self::Image { mode, .. } => mode,
        }
    }

    /// Materializes an owned [`MaskImage`] from this borrowed view.
    pub fn to_owned(self) -> MaskImage {
        match self {
            Self::Linear {
                mode,
                angle_deg,
                stops,
            } => MaskImage {
                mode,
                kind: MaskImageKind::Linear {
                    angle_deg,
                    stops: stops.to_vec().into(),
                },
            },
            Self::Radial {
                mode,
                cx,
                cy,
                rx,
                ry,
                stops,
            } => MaskImage {
                mode,
                kind: MaskImageKind::Radial {
                    cx,
                    cy,
                    rx,
                    ry,
                    stops: stops.to_vec().into(),
                },
            },
            Self::Conic {
                mode,
                cx,
                cy,
                start_angle_rad,
                stops,
            } => MaskImage {
                mode,
                kind: MaskImageKind::Conic {
                    cx,
                    cy,
                    start_angle_rad,
                    stops: stops.to_vec().into(),
                },
            },
            Self::Image { mode, uri } => MaskImage {
                mode,
                kind: MaskImageKind::Image { uri: Arc::from(uri) },
            },
        }
    }
}

#[inline]
fn validate_stops_words(stop_words: &[u32], expected_stops: usize) -> bool {
    if expected_stops < NV_MASK_IMAGE_MIN_STOPS as usize
        || expected_stops > NV_MASK_IMAGE_MAX_STOPS as usize
    {
        return false;
    }
    if stop_words.len() != expected_stops.saturating_mul(2) {
        return false;
    }
    let mut prev = 0.0f32;
    for stop in stop_words.as_chunks::<2>().0 {
        let off = f32::from_bits(stop[0]);
        if !off.is_finite() || !(prev..=1.0).contains(&off) {
            return false;
        }
        prev = off;
    }
    true
}

#[inline]
fn encode_header(tag: u32, mode: MaskMode) -> u32 {
    (tag & NV_MASK_IMAGE_TAG_MASK) | ((u32::from(mode as u8)) << NV_MASK_IMAGE_MODE_SHIFT)
}

#[inline]
fn decode_mode(hdr: u32) -> MaskMode {
    let raw = (hdr & NV_MASK_IMAGE_MODE_MASK) >> NV_MASK_IMAGE_MODE_SHIFT;
    if raw == NV_MASK_MODE_LUMINANCE {
        MaskMode::Luminance
    } else {
        MaskMode::Alpha
    }
}

impl FlatResource for MaskImageRes {
    const KIND: Key64 = Key64::of("nv.res.mask_image");
    type View<'a> = MaskImageView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let start = out.len();
        let mode = self.0.mode;
        match &self.0.kind {
            MaskImageKind::Linear { angle_deg, stops } => {
                if !angle_deg.is_finite()
                    || stops.len() < NV_MASK_IMAGE_MIN_STOPS as usize
                    || stops.len() > NV_MASK_IMAGE_MAX_STOPS as usize
                    || !stops_are_normalized(stops)
                {
                    return false;
                }
                let hdr = encode_header(NV_MASK_IMAGE_TAG_LINEAR, mode);
                out.reserve(NV_MASK_IMAGE_LINEAR_HDR_WORDS as usize + stops.len() * 2);
                out.push(hdr);
                out.push(angle_deg.to_bits());
                out.push(stops.len() as u32);
                for s in stops.iter() {
                    out.push(s.offset.to_bits());
                    out.push(s.color.to_u32());
                }
            }
            MaskImageKind::Radial {
                cx,
                cy,
                rx,
                ry,
                stops,
            } => {
                if !cx.is_finite()
                    || !cy.is_finite()
                    || !rx.is_finite()
                    || !ry.is_finite()
                    || *rx < 0.0
                    || *ry < 0.0
                    || stops.len() < NV_MASK_IMAGE_MIN_STOPS as usize
                    || stops.len() > NV_MASK_IMAGE_MAX_STOPS as usize
                    || !stops_are_normalized(stops)
                {
                    return false;
                }
                let hdr = encode_header(NV_MASK_IMAGE_TAG_RADIAL, mode);
                out.reserve(NV_MASK_IMAGE_RADIAL_HDR_WORDS as usize + stops.len() * 2);
                out.push(hdr);
                out.push(cx.to_bits());
                out.push(cy.to_bits());
                out.push(rx.to_bits());
                out.push(ry.to_bits());
                out.push(stops.len() as u32);
                for s in stops.iter() {
                    out.push(s.offset.to_bits());
                    out.push(s.color.to_u32());
                }
            }
            MaskImageKind::Conic {
                cx,
                cy,
                start_angle_rad,
                stops,
            } => {
                if !cx.is_finite()
                    || !cy.is_finite()
                    || !start_angle_rad.is_finite()
                    || stops.len() < NV_MASK_IMAGE_MIN_STOPS as usize
                    || stops.len() > NV_MASK_IMAGE_MAX_STOPS as usize
                    || !stops_are_normalized(stops)
                {
                    return false;
                }
                let hdr = encode_header(NV_MASK_IMAGE_TAG_CONIC, mode);
                out.reserve(NV_MASK_IMAGE_CONIC_HDR_WORDS as usize + stops.len() * 2);
                out.push(hdr);
                out.push(cx.to_bits());
                out.push(cy.to_bits());
                out.push(start_angle_rad.to_bits());
                out.push(stops.len() as u32);
                for s in stops.iter() {
                    out.push(s.offset.to_bits());
                    out.push(s.color.to_u32());
                }
            }
            MaskImageKind::Image { uri } => {
                if !MaskImage::is_valid_uri(uri) {
                    return false;
                }
                let bytes = uri.as_bytes();
                let word_len = bytes.len().div_ceil(4);
                let hdr = encode_header(NV_MASK_IMAGE_TAG_IMAGE, mode);
                out.reserve(NV_MASK_IMAGE_IMAGE_HDR_WORDS as usize + word_len);
                out.push(hdr);
                out.push(bytes.len() as u32);
                for chunk in bytes.chunks(4) {
                    let mut arr = [0u8; 4];
                    arr[..chunk.len()].copy_from_slice(chunk);
                    out.push(u32::from_le_bytes(arr));
                }
            }
        }
        debug_assert!(Self::validate(&out[start..]));
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&hdr) = words.first() else {
            return false;
        };
        if (hdr & NV_MASK_IMAGE_RESERVED_MASK) != 0 {
            return false;
        }
        let mode_raw = (hdr & NV_MASK_IMAGE_MODE_MASK) >> NV_MASK_IMAGE_MODE_SHIFT;
        if mode_raw > NV_MASK_MODE_MAX {
            return false;
        }
        debug_assert!(mode_raw == NV_MASK_MODE_ALPHA || mode_raw == NV_MASK_MODE_LUMINANCE);
        let tag = hdr & NV_MASK_IMAGE_TAG_MASK;
        match tag {
            NV_MASK_IMAGE_TAG_LINEAR => {
                let hdr_w = NV_MASK_IMAGE_LINEAR_HDR_WORDS as usize;
                let Some(&count_u32) = words.get(2) else {
                    return false;
                };
                let count = count_u32 as usize;
                if !f32::from_bits(words[1]).is_finite() {
                    return false;
                }
                words.len() >= hdr_w && validate_stops_words(&words[hdr_w..], count)
            }
            NV_MASK_IMAGE_TAG_RADIAL => {
                let hdr_w = NV_MASK_IMAGE_RADIAL_HDR_WORDS as usize;
                let Some(&count_u32) = words.get(5) else {
                    return false;
                };
                let count = count_u32 as usize;
                let cx = f32::from_bits(words[1]);
                let cy = f32::from_bits(words[2]);
                let rx = f32::from_bits(words[3]);
                let ry = f32::from_bits(words[4]);
                if !cx.is_finite()
                    || !cy.is_finite()
                    || !rx.is_finite()
                    || !ry.is_finite()
                    || rx < 0.0
                    || ry < 0.0
                {
                    return false;
                }
                words.len() >= hdr_w && validate_stops_words(&words[hdr_w..], count)
            }
            NV_MASK_IMAGE_TAG_CONIC => {
                let hdr_w = NV_MASK_IMAGE_CONIC_HDR_WORDS as usize;
                let Some(&count_u32) = words.get(4) else {
                    return false;
                };
                let count = count_u32 as usize;
                let cx = f32::from_bits(words[1]);
                let cy = f32::from_bits(words[2]);
                let start_angle_rad = f32::from_bits(words[3]);
                if !cx.is_finite() || !cy.is_finite() || !start_angle_rad.is_finite() {
                    return false;
                }
                words.len() >= hdr_w && validate_stops_words(&words[hdr_w..], count)
            }
            NV_MASK_IMAGE_TAG_IMAGE => {
                let hdr_w = NV_MASK_IMAGE_IMAGE_HDR_WORDS as usize;
                let Some(&byte_len_u32) = words.get(1) else {
                    return false;
                };
                let byte_len = byte_len_u32 as usize;
                if byte_len == 0 || byte_len > NV_MASK_IMAGE_MAX_URI_BYTES as usize {
                    return false;
                }
                let word_len = byte_len.div_ceil(4);
                if words.len() != hdr_w + word_len {
                    return false;
                }
                let data_words = &words[hdr_w..];
                let raw_bytes = nativeview_store::words_as_le_bytes(data_words);
                // Trailing padding bytes in the final word must be strictly zero.
                if raw_bytes[byte_len..].iter().any(|&b| b != 0) {
                    return false;
                }
                let Ok(uri) = core::str::from_utf8(&raw_bytes[..byte_len]) else {
                    return false;
                };
                MaskImage::is_valid_uri(uri)
            }
            _ => false,
        }
    }

    #[inline]
    fn view(words: ValidatedWords<'_, Self>) -> MaskImageView<'_> {
        let slice = words.as_slice();
        let hdr = slice.first().copied().unwrap_or(0);
        let mode = decode_mode(hdr);
        match hdr & NV_MASK_IMAGE_TAG_MASK {
            NV_MASK_IMAGE_TAG_LINEAR => MaskImageView::Linear {
                mode,
                angle_deg: f32::from_bits(slice[1]),
                stops: GradientStopsView(&slice[NV_MASK_IMAGE_LINEAR_HDR_WORDS as usize..]),
            },
            NV_MASK_IMAGE_TAG_RADIAL => MaskImageView::Radial {
                mode,
                cx: f32::from_bits(slice[1]),
                cy: f32::from_bits(slice[2]),
                rx: f32::from_bits(slice[3]),
                ry: f32::from_bits(slice[4]),
                stops: GradientStopsView(&slice[NV_MASK_IMAGE_RADIAL_HDR_WORDS as usize..]),
            },
            NV_MASK_IMAGE_TAG_CONIC => MaskImageView::Conic {
                mode,
                cx: f32::from_bits(slice[1]),
                cy: f32::from_bits(slice[2]),
                start_angle_rad: f32::from_bits(slice[3]),
                stops: GradientStopsView(&slice[NV_MASK_IMAGE_CONIC_HDR_WORDS as usize..]),
            },
            NV_MASK_IMAGE_TAG_IMAGE => {
                let byte_len = slice[1] as usize;
                let raw_bytes = nativeview_store::words_as_le_bytes(
                    &slice[NV_MASK_IMAGE_IMAGE_HDR_WORDS as usize..],
                );
                // SAFETY: `MaskImageView` is only constructed from `ValidatedWords<MaskImageRes>`,
                // whose `validate` verified UTF-8 over `raw_bytes[..byte_len]`.
                let uri = unsafe { core::str::from_utf8_unchecked(&raw_bytes[..byte_len]) };
                MaskImageView::Image { mode, uri }
            }
            _ => MaskImageView::Image { mode, uri: "" },
        }
    }
}
