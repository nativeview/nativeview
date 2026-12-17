//! `nv.image` word table and `nv.res.image_src` flat resource (`ImageSrc` / `ImageSrcView`).

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_media_fit::{Framing, ImageFit, ImageSampling, ObjectPosition, ViewBox};
use nativeview_store::{
    read_bytes_words, read_str_words_unchecked, validate_bytes_words, validate_str_words,
    write_bytes_words, write_str_words, FlatResource, NodeStore, NvTable, Res, ResourceId,
    Rgba, Str, ValidatedWords,
};

use nativeview_tables::tables::AriaRole;

use crate::policy::MAX_IMAGE_URL_BYTES;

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
}

/// Image node table (`nv.image`, 13 words).
///
/// `fit`, `position_*` and `view_*` together are the image's [`Framing`] (CSS `object-fit`,
/// `object-position`, `object-view-box`); read and write them as one value with
/// [`ImageRef::framing`] / [`ImageMut::framing`].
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
}

const _: () = assert!(Image::DESC.words() == 13);

impl ImageRef<'_> {
    /// The row's [`Framing`]: `fit`, `position_*` and `view_*`.
    #[inline]
    pub fn framing(&self) -> Framing {
        Framing::new(self.fit())
            .with_position(ObjectPosition::new(self.position_x(), self.position_y()))
            .with_view_box(ViewBox::new(self.view_x(), self.view_y(), self.view_w(), self.view_h()))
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
}

/// Reads an `nv.res.image_src` flat resource from `store` (`0`-alloc).
#[inline]
pub fn read_image_src(store: &NodeStore, id: ResourceId) -> Option<ImageSrcView<'_>> {
    if id.is_none() {
        return None;
    }
    store.resource::<ImageSrc>(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn image_table_wire_layout_and_roundtrip() {
        assert_eq!(Image::DESC.name, "nv.image");
        assert_eq!(Image::DESC.key, Key64::of("nv.image"));
        assert_eq!(Image::DESC.words(), 13, "Image must stay 13 words (52 bytes)");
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
}
