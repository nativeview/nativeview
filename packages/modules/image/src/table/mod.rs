//! `nv.image` word table and `nv.res.image_src` flat resource (`ImageSrc` / `ImageSrcView`).

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_media_fit::{Framing, ImageFit, ImageSampling, ObjectPosition, ViewBox};
use nativeview_store::{
    read_bytes_words, read_str_words_unchecked, validate_bytes_words, validate_str_words,
    write_bytes_words, write_str_words, FlatResource, NodeStore, NvTable, Res, ResourceId, Rgba,
    Str, ValidatedWords,
};

use nativeview_tables::tables::AriaRole;

use crate::cache::InlineImageBytes;
use crate::policy::MAX_IMAGE_URL_BYTES;
use crate::responsive::{
    is_safe_image_uri, parse_srcset, sanitize_srcset_with, validate_placeholder_uri,
    validate_sizes, ImageFlags, ParsedSrcsetCandidate, SrcsetError,
};

#[cfg(test)]
mod tests;

/// Maximum encoded `ImageSrc::EncodedBytes` payload size (32 MiB).
pub const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;

/// Image source payload: either a URL/URI string or inline encoded image bytes (PNG/WebP/JPEG).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageSrc {
    /// URI or URL string (e.g. `https://...`, `file://...`, `data:image/...`, or `asset://...`).
    Url(String),
    /// Inline encoded image bytes (PNG, WebP, JPEG, etc.), capped at [`MAX_IMAGE_BYTES`].
    EncodedBytes(Arc<[u8]>),
}

impl ImageSrc {
    /// Returns a zero-copy shared reference to inline encoded bytes when this source is
    /// [`Self::EncodedBytes`], or `None` for URL sources.
    #[inline]
    pub fn as_shared_bytes(&self) -> Option<Arc<[u8]>> {
        match self {
            Self::EncodedBytes(b) => Some(Arc::clone(b)),
            Self::Url(_) => None,
        }
    }
}

impl From<String> for ImageSrc {
    #[inline]
    fn from(url: String) -> Self {
        Self::Url(url)
    }
}

impl From<&str> for ImageSrc {
    #[inline]
    fn from(url: &str) -> Self {
        Self::Url(url.to_owned())
    }
}

/// Zero-copy borrowed view over flat [`ImageSrc`] words (`[tag, byte_len, payload_words...]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageSrcView<'a> {
    /// Borrowed UTF-8 URL/URI string stored in the resource arena.
    Url(&'a str),
    /// Borrowed inline encoded image byte slice stored in the resource arena.
    EncodedBytes(&'a [u8]),
}

impl ImageSrcView<'_> {
    /// Clones the borrowed view into an owned [`ImageSrc`].
    pub fn to_owned(self) -> ImageSrc {
        match self {
            Self::Url(u) => ImageSrc::Url(u.to_owned()),
            Self::EncodedBytes(b) => ImageSrc::EncodedBytes(Arc::from(b)),
        }
    }
}

impl FlatResource for ImageSrc {
    const KIND: Key64 = Key64::of("nv.res.image_src");
    type View<'a> = ImageSrcView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        let start = out.len();
        let ok = match self {
            Self::Url(u) => {
                out.push(0);
                write_str_words(out, u, MAX_IMAGE_URL_BYTES)
            }
            Self::EncodedBytes(b) => {
                out.push(1);
                write_bytes_words(out, b, MAX_IMAGE_BYTES)
            }
        };
        if !ok {
            out.truncate(start);
        }
        ok
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&tag) = words.first() else {
            return false;
        };
        let mut pos = 1usize;
        let ok = match tag {
            0 => validate_str_words(words, &mut pos, MAX_IMAGE_URL_BYTES),
            1 => validate_bytes_words(words, &mut pos, MAX_IMAGE_BYTES),
            _ => false,
        };
        ok && pos == words.len()
    }

    #[inline]
    fn view(words: ValidatedWords<'_, Self>) -> ImageSrcView<'_> {
        let slice = words.as_slice();
        let mut pos = 1usize;
        match slice.first().copied() {
            // SAFETY: `ValidatedWords<ImageSrc>` guarantees `Self::validate` verified UTF-8 via
            // `validate_str_words` for tag `0`.
            Some(0) => ImageSrcView::Url(
                unsafe { read_str_words_unchecked(slice, &mut pos) }.unwrap_or(""),
            ),
            Some(1) => ImageSrcView::EncodedBytes(read_bytes_words(slice, &mut pos).unwrap_or(&[])),
            _ => ImageSrcView::Url(""),
        }
    }

    #[inline]
    fn shared_bytes(&self) -> Option<Arc<[u8]>> {
        self.as_shared_bytes()
    }
}

/// Image node table (`nv.image`, 19 words / 76 bytes).
///
/// `fit`, `position_*` and `view_*` together are the image's [`Framing`] (CSS `object-fit`,
/// `object-position`, `object-view-box`); read and write them as one value with
/// [`ImageRef::framing`] / [`ImageMut::framing`].
///
/// Optional responsive delivery (`srcset`, `sizes`), progressive reveal (`placeholder_uri`,
/// [`ImageFlags::BLUR_UP`]), subtle semi-transparent border ([`ImageFlags::INSET_RING`]), and
/// deferred loading ([`ImageFlags::LAZY_LOAD`]) ride alongside the core source and framing words.
#[derive(NvTable)]
#[nv_table(
    name = "nv.image",
    storage = "sparse",
    flags = "publish | no_inline_context",
    priority = 50,
    semantic_role = AriaRole::Image
)]
pub struct Image {
    /// Image source flat resource (`nv.res.image_src`).
    #[effect(realize, paint, measure)]
    pub src: Res<ImageSrc>,
    /// Accessible alternative text describing the image.
    #[effect(semantics)]
    pub alt: Str,
    /// Object-fit placement mode ([`ImageFit`]).
    #[effect(paint)]
    pub fit: ImageFit,
    /// Texture / pixel resampling filter mode ([`ImageSampling`]).
    #[effect(paint)]
    #[default(ImageSampling::Auto)]
    pub sampling: ImageSampling,
    /// Optional tint color (`None` = no tint).
    #[effect(paint)]
    pub tint: Option<Rgba>,
    /// Optional intrinsic width hint in px (`None` = unknown).
    #[effect(measure)]
    pub intrinsic_width: Option<u16>,
    /// Optional intrinsic height hint in px (`None` = unknown).
    #[effect(measure)]
    pub intrinsic_height: Option<u16>,
    /// Horizontal alignment fraction of the fitted image ([`ObjectPosition::x`]).
    #[effect(paint)]
    #[default(0.5)]
    pub position_x: f32,
    /// Vertical alignment fraction of the fitted image ([`ObjectPosition::y`]).
    #[effect(paint)]
    #[default(0.5)]
    pub position_y: f32,
    /// Left edge of the framed part, as a fraction of the natural width ([`ViewBox::x`]).
    #[effect(paint)]
    pub view_x: f32,
    /// Top edge of the framed part, as a fraction of the natural height ([`ViewBox::y`]).
    #[effect(paint)]
    pub view_y: f32,
    /// Width of the framed part, as a fraction of the natural width ([`ViewBox::w`]).
    #[effect(paint)]
    #[default(1.0)]
    pub view_w: f32,
    /// Height of the framed part, as a fraction of the natural height ([`ViewBox::h`]).
    #[effect(paint)]
    #[default(1.0)]
    pub view_h: f32,
    /// Presentation bitmask ([`ImageFlags`]: blur-up, inset ring, lazy load).
    /// Named `presentation_flags` rather than `flags` to avoid colliding with generated table
    /// metadata (`NV_TABLE_IMAGE_FLAGS`, `NvImageTables.Image.flags`, `ImageTable.flags`).
    #[effect(paint)]
    pub presentation_flags: ImageFlags,
    /// Optional responsive `srcset` candidate list (e.g. `"/a-400.avif 400w, /a-800.avif 800w"`).
    #[effect(realize, paint)]
    pub srcset: Str,
    /// Optional responsive `sizes` media-condition list (e.g. `"(max-width: 600px) 100vw, 50vw"`).
    #[effect(realize, paint)]
    pub sizes: Str,
    /// Optional low-resolution placeholder URI (e.g. tiny `data:image/...` LQIP) for blur-up reveal.
    #[effect(paint)]
    pub placeholder_uri: Str,
}

const _: () = assert!(Image::DESC.words() == 19);

impl ImageRef<'_> {
    /// The row's [`Framing`]: `fit`, `position_*` and `view_*`.
    #[inline]
    pub fn framing(&self) -> Framing {
        Framing::new(self.fit())
            .with_position(ObjectPosition::new(self.position_x(), self.position_y()))
            .with_view_box(ViewBox::new(self.view_x(), self.view_y(), self.view_w(), self.view_h()))
    }

    /// Typed [`ImageFlags`] view over `self.presentation_flags()`.
    #[inline]
    pub fn image_flags(&self) -> ImageFlags {
        self.presentation_flags()
    }

    /// Whether smooth blur-up reveal is enabled.
    #[inline]
    pub fn blur_up(&self) -> bool {
        self.image_flags().contains(ImageFlags::BLUR_UP)
    }

    /// Whether the subtle semi-transparent inset ring (`natural image border`) is enabled.
    #[inline]
    pub fn inset_ring(&self) -> bool {
        self.image_flags().contains(ImageFlags::INSET_RING)
    }

    /// Whether deferred off-screen loading (`loading="lazy"`) is enabled.
    #[inline]
    pub fn lazy_load(&self) -> bool {
        self.image_flags().contains(ImageFlags::LAZY_LOAD)
    }

    /// Validated `sizes` attribute string (`None` when unset or exceeding policy bounds).
    #[inline]
    pub fn validated_sizes(&self) -> Option<&str> {
        validate_sizes(self.sizes())
    }

    /// Validated safe `placeholder_uri` (`None` when unset, oversized, or disallowed scheme).
    #[inline]
    pub fn validated_placeholder_uri(&self) -> Option<&str> {
        validate_placeholder_uri(self.placeholder_uri())
    }

    /// Borrowed parsed responsive `srcset` candidates (`Ok(vec![])` when unset).
    #[inline]
    pub fn parsed_srcset(&self) -> Result<Vec<ParsedSrcsetCandidate<'_>>, SrcsetError> {
        let raw = self.srcset().trim();
        if raw.is_empty() {
            Ok(Vec::new())
        } else {
            parse_srcset(raw)
        }
    }
}

impl ImageMut<'_> {
    /// Writes `framing` into `fit`, `position_*` and `view_*` (like the generated setters, the
    /// write happens here; the returned `Self` only continues the chain).
    #[inline]
    pub fn framing(self, framing: Framing) -> Self {
        let (p, v) = (framing.position, framing.view_box);
        self.fit(framing.fit)
            .position_x(p.x)
            .position_y(p.y)
            .view_x(v.x)
            .view_y(v.y)
            .view_w(v.w)
            .view_h(v.h)
    }

    /// Writes `flags` into `Image::presentation_flags`.
    #[inline]
    pub fn image_flags(self, flags: ImageFlags) -> Self {
        self.presentation_flags(flags)
    }

    /// Writes `srcset` filtering candidates through [`is_safe_image_uri`] and `srcset` validation.
    #[inline]
    pub fn validated_srcset(self, raw: &str) -> Self {
        let sanitized = sanitize_srcset_with(raw, |u| {
            is_safe_image_uri(u).then_some(std::borrow::Cow::Borrowed(u))
        });
        self.srcset(&sanitized)
    }

    /// Writes `sizes` only if valid under [`validate_sizes`], otherwise clears the column.
    #[inline]
    pub fn validated_sizes(self, raw: &str) -> Self {
        self.sizes(validate_sizes(raw).unwrap_or(""))
    }

    /// Writes `placeholder_uri` only if valid under [`validate_placeholder_uri`], otherwise clears.
    #[inline]
    pub fn validated_placeholder_uri(self, raw: &str) -> Self {
        self.placeholder_uri(validate_placeholder_uri(raw).unwrap_or(""))
    }
}

impl ImageValue {
    /// `self` with `framing` written into `fit`, `position_*` and `view_*`.
    #[inline]
    #[must_use]
    pub fn with_framing(mut self, framing: Framing) -> Self {
        let (p, v) = (framing.position, framing.view_box);
        self.fit = framing.fit;
        (self.position_x, self.position_y) = (p.x, p.y);
        (self.view_x, self.view_y, self.view_w, self.view_h) = (v.x, v.y, v.w, v.h);
        self
    }

    /// `self` with typed [`ImageFlags`] written into `presentation_flags`.
    #[inline]
    #[must_use]
    pub const fn with_image_flags(mut self, flags: ImageFlags) -> Self {
        self.presentation_flags = flags;
        self
    }

    /// `self` with `srcset` sanitized through [`is_safe_image_uri`] and `srcset` rules.
    #[inline]
    #[must_use]
    pub fn with_validated_srcset(mut self, raw: &str) -> Self {
        self.srcset = sanitize_srcset_with(raw, |u| {
            is_safe_image_uri(u).then_some(std::borrow::Cow::Borrowed(u))
        });
        self
    }

    /// `self` with `sizes` written only when valid under [`validate_sizes`].
    #[inline]
    #[must_use]
    pub fn with_validated_sizes(mut self, raw: &str) -> Self {
        self.sizes = validate_sizes(raw).unwrap_or("").to_owned();
        self
    }

    /// `self` with `placeholder_uri` written only when valid under [`validate_placeholder_uri`].
    #[inline]
    #[must_use]
    pub fn with_validated_placeholder_uri(mut self, raw: &str) -> Self {
        self.placeholder_uri = validate_placeholder_uri(raw).unwrap_or("").to_owned();
        self
    }
}

/// Reads an `nv.res.image_src` flat resource from `store` (`0`-alloc).
#[inline]
pub fn read_image_src(store: &NodeStore, id: ResourceId) -> Option<ImageSrcView<'_>> {
    if id.is_none() {
        return None;
    }
    store.resource::<ImageSrc>(id)
}

/// Reads an inline [`ImageSrcView::EncodedBytes`] resource as [`InlineImageBytes`], returning the
/// store-owned `Arc<[u8]>` tied directly to `id`'s resource lifetime (zero extra copy, automatic
/// release on removal/overwrite/drop).
#[inline]
pub fn read_image_src_shared<'a>(
    store: &'a NodeStore,
    id: ResourceId,
) -> Option<InlineImageBytes<'a>> {
    match read_image_src(store, id)? {
        ImageSrcView::EncodedBytes(bytes) => Some(match store.resource_shared_bytes(id) {
            Some(arc) => InlineImageBytes::Shared(arc),
            None => InlineImageBytes::Borrowed(bytes),
        }),
        ImageSrcView::Url(_) => None,
    }
}
