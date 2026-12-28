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

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn image_table_wire_layout_and_roundtrip() {
        assert_eq!(Image::DESC.name, "nv.image");
        assert_eq!(Image::DESC.key, Key64::of("nv.image"));
        assert_eq!(Image::DESC.words(), 19, "Image must stay 19 words (76 bytes)");
        assert_eq!(ImageSrc::KIND, Key64::of("nv.res.image_src"));

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let n = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            let src = ImageSrc::Url("https://example.com/a.png".into());
            tx.edit::<Image>(n)
                .src(Some(&src))
                .alt("logo")
                .fit(ImageFit::Contain)
                .intrinsic_width(Some(320))
                .intrinsic_height(Some(180));
            tx.commit_into(&mut changes);
            n
        };
        let row = store.try_row::<Image>(n).expect("image row");
        assert_eq!(row.fit(), ImageFit::Contain);
        assert_eq!(row.framing(), Framing::new(ImageFit::Contain));
        assert_eq!(row.sampling(), ImageSampling::Auto);
        assert_eq!(row.intrinsic_width(), Some(320));
        assert_eq!(row.intrinsic_height(), Some(180));
        assert_eq!(row.alt(), "logo");
        assert_eq!(
            store.resource::<ImageSrc>(row.src()),
            Some(ImageSrcView::Url("https://example.com/a.png"))
        );

        for mode in [
            ImageSampling::Nearest,
            ImageSampling::Linear,
            ImageSampling::High,
            ImageSampling::Auto,
        ] {
            let mut tx = store.tx();
            tx.edit::<Image>(n).sampling(mode);
            tx.commit_into(&mut changes);
            let updated = store.try_row::<Image>(n).expect("updated row");
            assert_eq!(updated.sampling(), mode);
            assert_eq!(updated.fit(), ImageFit::Contain);
        }

        let cropped = Framing::new(ImageFit::Cover)
            .with_position(ObjectPosition::new(0.2, 0.8))
            .with_view_box(ViewBox::from_px(10.0, 20.0, 30.0, 40.0, 320.0, 180.0));
        let mut tx = store.tx();
        tx.edit::<Image>(n).framing(cropped);
        tx.commit_into(&mut changes);
        let row = store.try_row::<Image>(n).expect("cropped row");
        assert_eq!(row.framing(), cropped);
        assert_eq!(row.sampling(), ImageSampling::Auto, "framing leaves other fields alone");
    }

    #[test]
    fn image_src_flat_resource_validates_tags_padding_and_utf8() {
        let mut words = Vec::new();
        assert!(ImageSrc::EncodedBytes(Arc::from(&b"\x89PNG\r\n"[..])).write_words(&mut words));
        assert!(ImageSrc::validate(&words));

        // Unknown tag rejected.
        let mut bad_tag = words.clone();
        bad_tag[0] = 2;
        assert!(!ImageSrc::validate(&bad_tag));

        // Empty rejected.
        assert!(!ImageSrc::validate(&[]));

        // Invalid UTF-8 in URL rejected.
        let bad_utf8 = vec![0u32, 2u32, 0x0000_FFFFu32];
        assert!(!ImageSrc::validate(&bad_utf8));
    }

    #[test]
    fn image_src_from_string_and_str() {
        assert_eq!(ImageSrc::from("https://example.com/x.png"), ImageSrc::Url("https://example.com/x.png".into()));
        assert_eq!(ImageSrc::from(String::from("asset://icon.png")), ImageSrc::Url("asset://icon.png".into()));
    }

    #[test]
    fn image_row_write_covers_tint_dims_fit_sampling_encoded_and_empty_url() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (n_encoded, n_empty) = {
            let mut tx = store.tx();
            let n_encoded = tx.create();
            let n_empty = tx.create();
            tx.set_children(NodeId::ROOT, &[n_encoded, n_empty]);

            let encoded_row = ImageValue {
                src: Some(ImageSrc::EncodedBytes(Arc::from(&b"\x89PNG\r\n\x1a\n"[..]))),
                alt: "badge".into(),
                fit: ImageFit::ScaleDown,
                sampling: ImageSampling::Nearest,
                tint: Some(Rgba::new(0x11, 0x22, 0x33, 0xCC)),
                intrinsic_width: Some(48),
                intrinsic_height: Some(32),
                ..ImageValue::default()
            }
            .with_framing(
                Framing::new(ImageFit::ScaleDown)
                    .with_position(ObjectPosition::BOTTOM_RIGHT)
                    .with_view_box(ViewBox::grid_cell(4, 2, 1, 1)),
            );
            encoded_row.write(&mut tx, n_encoded);

            let empty_row = ImageValue {
                src: Some(ImageSrc::Url(String::new())),
                alt: String::new(),
                fit: ImageFit::None,
                sampling: ImageSampling::High,
                tint: None,
                intrinsic_width: None,
                intrinsic_height: None,
                ..ImageValue::default()
            };
            empty_row.write(&mut tx, n_empty);

            tx.commit_into(&mut changes);
            (n_encoded, n_empty)
        };

        let enc = store.try_row::<Image>(n_encoded).expect("encoded image row");
        assert_eq!(enc.alt(), "badge");
        assert_eq!(
            enc.framing(),
            Framing::new(ImageFit::ScaleDown)
                .with_position(ObjectPosition::BOTTOM_RIGHT)
                .with_view_box(ViewBox::new(0.25, 0.5, 0.25, 0.5))
        );
        let plain = store.try_row::<Image>(n_empty).expect("empty image row");
        assert_eq!(plain.framing(), Framing::new(ImageFit::None), "defaults frame the whole image, centered");
        assert_eq!(enc.fit(), ImageFit::ScaleDown);
        assert_eq!(enc.sampling(), ImageSampling::Nearest);
        assert_eq!(enc.tint(), Some(Rgba::new(0x11, 0x22, 0x33, 0xCC)));
        assert_eq!(enc.intrinsic_width(), Some(48));
        assert_eq!(enc.intrinsic_height(), Some(32));
        assert_eq!(
            read_image_src(&store, enc.src()),
            Some(ImageSrcView::EncodedBytes(&b"\x89PNG\r\n\x1a\n"[..]))
        );

        let empty = store.try_row::<Image>(n_empty).expect("empty url image row");
        assert_eq!(empty.alt(), "");
        assert_eq!(empty.fit(), ImageFit::None);
        assert_eq!(empty.sampling(), ImageSampling::High);
        assert_eq!(empty.tint(), None);
        assert_eq!(empty.intrinsic_width(), None);
        assert_eq!(empty.intrinsic_height(), None);
        assert_eq!(read_image_src(&store, empty.src()), Some(ImageSrcView::Url("")));

        // Clearing `src` to `None` clears the resource slot cleanly.
        let mut tx = store.tx();
        ImageValue::default().write(&mut tx, n_empty);
        tx.commit_into(&mut changes);
        let cleared = store.try_row::<Image>(n_empty).expect("cleared row");
        assert_eq!(read_image_src(&store, cleared.src()), None);
    }

    #[test]
    fn resource_owned_shared_bytes_handles_520_delayed_reads_moves_replacement_and_auto_drop() {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let (mut nodes, mut ptrs, mut weaks) = (Vec::with_capacity(520), Vec::with_capacity(520), Vec::with_capacity(520));
        {
            let mut tx = store.tx();
            for i in 0..520u32 {
                let mut payload = vec![0x89, b'P', b'N', b'G', 0, 0, 0, 0];
                payload.extend_from_slice(&i.to_le_bytes());
                let arc: Arc<[u8]> = Arc::from(payload);
                ptrs.push(Arc::as_ptr(&arc) as *const u8 as usize);
                weaks.push(Arc::downgrade(&arc));
                let n = tx.create();
                tx.edit::<Image>(n).src(Some(&ImageSrc::EncodedBytes(arc)));
                nodes.push(n);
            }
            tx.set_children(NodeId::ROOT, &nodes);
            tx.commit_into(&mut changes);
        }
        let mut moved = store;
        for (i, &n) in nodes.iter().enumerate() {
            let shared = read_image_src_shared(&moved, moved.try_row::<Image>(n).unwrap().src()).unwrap();
            assert_eq!(shared.as_slice().as_ptr() as usize, ptrs[i]);
        }
        { let mut tx = moved.tx(); tx.edit::<Image>(nodes[0]).src(None); tx.commit_into(&mut changes); }
        assert_eq!(weaks[0].strong_count(), 0);
        assert_eq!(weaks[1].strong_count(), 1);

        // One caller Arc shared across two distinct stores + in-place store replacement + overwrite.
        let shared: Arc<[u8]> = Arc::from(&b"\x89PNG\r\n\x1a\nshared-two-stores"[..]);
        let shared_ptr = Arc::as_ptr(&shared) as *const u8 as usize;
        let shared_weak = Arc::downgrade(&shared);
        let (mut store_a, mut store_b) = (NodeStore::new(), NodeStore::new());
        let write_one = |s: &mut NodeStore, ch: &mut ChangeSet, bytes: Arc<[u8]>| {
            let mut tx = s.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Image>(n).src(Some(&ImageSrc::EncodedBytes(bytes)));
            tx.commit_into(ch);
            n
        };
        let na = write_one(&mut store_a, &mut changes, Arc::clone(&shared));
        let nb = write_one(&mut store_b, &mut changes, shared);
        assert_eq!(read_image_src_shared(&store_a, store_a.try_row::<Image>(na).unwrap().src()).unwrap().as_slice().as_ptr() as usize, shared_ptr);
        assert_eq!(read_image_src_shared(&store_b, store_b.try_row::<Image>(nb).unwrap().src()).unwrap().as_slice().as_ptr() as usize, shared_ptr);

        // In-place replacement (`*store_a = NodeStore::new()`) isolates stores & releases old Arc.
        store_a = NodeStore::new();
        let other: Arc<[u8]> = Arc::from(&b"\x89PNG\r\n\x1a\nreplaced-store"[..]);
        let other_ptr = Arc::as_ptr(&other) as *const u8 as usize;
        let na2 = write_one(&mut store_a, &mut changes, other);
        let got = read_image_src_shared(&store_a, store_a.try_row::<Image>(na2).unwrap().src()).unwrap();
        assert_eq!(got.as_slice().as_ptr() as usize, other_ptr);
        assert_eq!(got.as_slice(), &b"\x89PNG\r\n\x1a\nreplaced-store"[..]);

        drop(store_b);
        assert_eq!(shared_weak.strong_count(), 0);
        drop(moved);
        assert_eq!(weaks[1].strong_count(), 0);
    }
}
