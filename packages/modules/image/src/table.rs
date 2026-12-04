//! `nv.image` word table and `nv.res.image_src` flat resource (`ImageSrc` / `ImageSrcView`).

use std::sync::Arc;

use nativeview_abi::Key64;
use nativeview_media_fit::{ImageFit, ImageSampling};
use nativeview_store::{
    read_bytes_words, read_str_words_unchecked, validate_bytes_words, validate_str_words,
    write_bytes_words, write_str_words, FlatResource, NodeId, NodeStore, NvTable, Res, ResourceId,
    Rgba, Str, Transaction, ValidatedWords,
};

use crate::policy::MAX_IMAGE_URL_BYTES;

/// Maximum encoded `ImageSrc::EncodedBytes` payload size (32 MiB).
pub const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;

/// Image source payload: either a URL/URI string or inline encoded image bytes (PNG/WebP/JPEG).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageSrc {
    Url(String),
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
    Url(&'a str),
    EncodedBytes(&'a [u8]),
}

impl ImageSrcView<'_> {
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

/// Image node table (`nv.image`, 7 words).
#[derive(NvTable)]
#[nv_table(name = "nv.image", storage = "sparse", flags = "publish | no_inline_context", priority = 50)]
pub struct Image {
    #[effect(realize, paint, measure)]
    pub src: Res<ImageSrc>,
    #[effect(semantics)]
    pub alt: Str,
    #[effect(paint)]
    pub fit: ImageFit,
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
}

const _: () = assert!(Image::DESC.words() == 7);

/// Value-keyed snapshot of an [`Image`] row for declarative UI builders (`nativeview_view::table_effect`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRow {
    pub src: Option<ImageSrc>,
    pub alt: String,
    pub fit: ImageFit,
    pub sampling: ImageSampling,
    pub tint: Option<Rgba>,
    pub intrinsic_width: Option<u16>,
    pub intrinsic_height: Option<u16>,
}

impl Default for ImageRow {
    fn default() -> Self {
        Self {
            src: None,
            alt: String::new(),
            fit: ImageFit::Cover,
            sampling: ImageSampling::Auto,
            tint: None,
            intrinsic_width: None,
            intrinsic_height: None,
        }
    }
}

impl ImageRow {
    /// Writes all fields of `self` onto `node`'s [`Image`] row inside `tx`.
    pub fn write(tx: &mut Transaction<'_>, node: NodeId, row: &Self) {
        tx.edit::<Image>(node)
            .src(row.src.as_ref())
            .alt(&row.alt)
            .fit(row.fit)
            .sampling(row.sampling)
            .tint(row.tint)
            .intrinsic_width(row.intrinsic_width)
            .intrinsic_height(row.intrinsic_height);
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
        assert_eq!(Image::DESC.words(), 7, "Image must stay 7 words (28 bytes)");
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

            let encoded_row = ImageRow {
                src: Some(ImageSrc::EncodedBytes(Arc::from(&b"\x89PNG\r\n\x1a\n"[..]))),
                alt: "badge".into(),
                fit: ImageFit::ScaleDown,
                sampling: ImageSampling::Nearest,
                tint: Some(Rgba::new(0x11, 0x22, 0x33, 0xCC)),
                intrinsic_width: Some(48),
                intrinsic_height: Some(32),
            };
            ImageRow::write(&mut tx, n_encoded, &encoded_row);

            let empty_row = ImageRow {
                src: Some(ImageSrc::Url(String::new())),
                alt: String::new(),
                fit: ImageFit::None,
                sampling: ImageSampling::High,
                tint: None,
                intrinsic_width: None,
                intrinsic_height: None,
            };
            ImageRow::write(&mut tx, n_empty, &empty_row);

            tx.commit_into(&mut changes);
            (n_encoded, n_empty)
        };

        let enc = store.try_row::<Image>(n_encoded).expect("encoded image row");
        assert_eq!(enc.alt(), "badge");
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
        ImageRow::write(&mut tx, n_empty, &ImageRow::default());
        tx.commit_into(&mut changes);
        let cleared = store.try_row::<Image>(n_empty).expect("cleared row");
        assert_eq!(read_image_src(&store, cleared.src()), None);
    }
}
