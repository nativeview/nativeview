//! Embedded PDF Image XObjects: JPEG `DCTDecode` passthrough, and PNG / raw RGBA / RGB as
//! `FlateDecode` with an optional `/SMask` alpha channel. A [`PdfImage`] is read once, when it is
//! made. Pagination, preview and every export share the result.

use std::sync::Arc;

use super::encode::flate_compress;
use super::{jpeg, png};
use nativeview_codec::raster::ImageDecodeLimits;

/// Limits of an image. `max_pixels` (64 MiB of RGBA) is for the formats that are held as pixels: a
/// JPEG is copied as it is, whatever it would decode to.
pub(super) const LIMITS: ImageDecodeLimits = ImageDecodeLimits {
    max_dimension: 16_384,
    max_pixels: 16_777_216,
    // 16-bit RGBA plus scanline filters and chunk overhead.
    max_source_bytes: 16_777_216 * 9,
};

/// Pixel encoding carried by [`PdfImage`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PdfImageFormat {
    /// JPEG bitstream, passed on via `/Filter /DCTDecode` and turned upright where it is drawn.
    Jpeg,
    /// Raw PNG bitstream decoded and re-encoded as `/Filter /FlateDecode` (+ `/SMask` if translucent).
    Png,
    /// Tightly packed 8-bit RGB (`width * height * 3` bytes).
    Rgb,
    /// Tightly packed 8-bit RGBA (`width * height * 4` bytes; emits `/SMask` when any alpha `< 255`).
    Rgba,
}

/// Raster image embeddable into a [`super::super::types::DocumentSpec`] or
/// [`super::super::types::PaginatedDocument`] as a PDF Image XObject.
///
/// Clones share the image. One that is corrupt, empty or over the limits has no
/// [`PdfImage::dimensions`] and is left out of the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfImage {
    format: PdfImageFormat,
    object: Option<Arc<ImageObject>>,
}

impl PdfImage {
    /// Creates a JPEG image embedded with `/Filter /DCTDecode` (zero recompression), upright as its
    /// EXIF orientation says.
    pub fn jpeg(bytes: impl Into<Vec<u8>>) -> Self {
        let mut stream = bytes.into();
        let object = jpeg::parse(&stream).map(|head| {
            stream.truncate(head.len);
            ImageObject {
                width: head.width,
                height: head.height,
                orientation: head.orientation,
                color_space: head.space,
                inverted: head.inverted,
                filter: "/DCTDecode",
                stream,
                smask_stream: None,
            }
        });
        Self::new(PdfImageFormat::Jpeg, object)
    }

    /// Creates a PNG image decoded into `/Filter /FlateDecode` RGB/Gray + optional `/SMask` alpha.
    pub fn png(bytes: impl Into<Vec<u8>>) -> Self {
        let object = png::decode(&bytes.into())
            .and_then(|(frame, gray)| encode_rgba(frame.width, frame.height, &frame.rgba, gray));
        Self::new(PdfImageFormat::Png, object)
    }

    /// Creates a raw 8-bit RGB image (`width * height * 3` bytes).
    pub fn rgb(width: u32, height: u32, pixels: impl Into<Vec<u8>>) -> Self {
        let pixels = pixels.into();
        let object = (pixel_count(width, height).and_then(|n| n.checked_mul(3))
            == Some(pixels.len()))
        .then(|| ImageObject::flate(width, height, "/DeviceRGB", &pixels, None))
        .flatten();
        Self::new(PdfImageFormat::Rgb, object)
    }

    /// Creates a raw 8-bit RGBA image (`width * height * 4` bytes).
    pub fn rgba(width: u32, height: u32, pixels: impl Into<Vec<u8>>) -> Self {
        let object = encode_rgba(width, height, &pixels.into(), false);
        Self::new(PdfImageFormat::Rgba, object)
    }

    fn new(format: PdfImageFormat, object: Option<ImageObject>) -> Self {
        Self {
            format,
            object: object.map(Arc::new),
        }
    }

    /// Returns the format the image was made from.
    pub fn format(&self) -> PdfImageFormat {
        self.format
    }

    /// Returns the `(width, height)` in pixels of the upright picture, or `None` for an image that
    /// cannot be embedded.
    pub fn dimensions(&self) -> Option<(u32, u32)> {
        let object = self.object.as_ref()?;
        Some(if object.orientation.swaps_axes() {
            (object.height, object.width)
        } else {
            (object.width, object.height)
        })
    }
}

/// The eight EXIF orientations: how the stored samples have to be turned to stand upright.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Orientation(u8);

impl Orientation {
    pub(super) const UPRIGHT: Self = Self(1);

    pub(super) fn new(tag: u16) -> Option<Self> {
        u8::try_from(tag)
            .ok()
            .filter(|tag| (1..=8).contains(tag))
            .map(Self)
    }

    fn swaps_axes(self) -> bool {
        self.0 >= 5
    }

    /// `cm` operands that draw the stored image upright into the rectangle at `x`, `y`. An image
    /// fills the unit square of its own coordinates, bottom-up.
    pub(super) fn matrix(self, x: f32, y: f32, width: f32, height: f32) -> [f32; 6] {
        let [a, b, c, d, e, f] = match self.0 {
            2 => [-1., 0., 0., 1., 1., 0.],
            3 => [-1., 0., 0., -1., 1., 1.],
            4 => [1., 0., 0., -1., 0., 1.],
            5 => [0., -1., -1., 0., 1., 1.],
            6 => [0., -1., 1., 0., 0., 1.],
            7 => [0., 1., 1., 0., 0., 0.],
            8 => [0., 1., -1., 0., 1., 0.],
            _ => [1., 0., 0., 1., 0., 0.],
        };
        [
            a * width,
            b * height,
            c * width,
            d * height,
            x + e * width,
            y + f * height,
        ]
    }
}

/// Ready-to-serialize PDF Image XObject (plus optional compressed 8-bit alpha `/SMask`) of 8 bits
/// per component.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ImageObject {
    /// Size of the stored samples, before `orientation` turns them.
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) orientation: Orientation,
    pub(crate) color_space: &'static str,
    /// Whether full samples mean no ink.
    pub(crate) inverted: bool,
    pub(crate) filter: &'static str,
    pub(crate) stream: Vec<u8>,
    pub(crate) smask_stream: Option<Vec<u8>>,
}

impl ImageObject {
    fn flate(
        width: u32,
        height: u32,
        color_space: &'static str,
        colors: &[u8],
        alpha: Option<&[u8]>,
    ) -> Option<Self> {
        let smask_stream = match alpha {
            Some(alpha) => Some(flate_compress(alpha)?),
            None => None,
        };
        Some(Self {
            width,
            height,
            orientation: Orientation::UPRIGHT,
            color_space,
            inverted: false,
            filter: "/FlateDecode",
            stream: flate_compress(colors)?,
            smask_stream,
        })
    }
}

/// Embeds an image that several primitives or pages show only once.
#[derive(Default)]
pub(crate) struct PdfImageRegistry(Vec<Arc<ImageObject>>);

impl PdfImageRegistry {
    /// Registers `image` and returns its 1-based PDF resource index (`/Im{idx}`) with the
    /// orientation to draw it in, or `None` if it cannot be embedded.
    pub(crate) fn insert(&mut self, image: &PdfImage) -> Option<(usize, Orientation)> {
        let object = image.object.as_ref()?;
        // Clones compare by pointer, and different images mostly by length.
        let index = self
            .0
            .iter()
            .position(|known| known == object)
            .unwrap_or_else(|| {
                self.0.push(Arc::clone(object));
                self.0.len() - 1
            });
        Some((index + 1, object.orientation))
    }

    pub(crate) fn images(&self) -> impl Iterator<Item = (usize, &ImageObject)> {
        self.0
            .iter()
            .enumerate()
            .map(|(i, object)| (i + 1, object.as_ref()))
    }
}

/// The number of pixels of an image held as pixels, within [`LIMITS`].
fn pixel_count(width: u32, height: u32) -> Option<usize> {
    let count = u64::from(width) * u64::from(height);
    let fits =
        width.max(height) <= LIMITS.max_dimension && (1..=LIMITS.max_pixels).contains(&count);
    usize::try_from(count).ok().filter(|_| fits)
}

fn encode_rgba(width: u32, height: u32, pixels: &[u8], gray: bool) -> Option<ImageObject> {
    let count = pixel_count(width, height)?;
    let (chunks, []) = pixels.as_chunks::<4>() else {
        return None;
    };
    if chunks.len() != count {
        return None;
    }
    let (channels, color_space) = if gray {
        (1, "/DeviceGray")
    } else {
        (3, "/DeviceRGB")
    };
    let mut colors = Vec::with_capacity(count * channels);
    let mut alpha = Vec::with_capacity(count);
    for pixel in chunks {
        colors.extend_from_slice(&pixel[..channels]);
        alpha.push(pixel[3]);
    }
    let translucent = alpha.iter().any(|&a| a < 255);
    ImageObject::flate(
        width,
        height,
        color_space,
        &colors,
        translucent.then_some(&alpha),
    )
}
