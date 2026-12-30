//! Embedded PDF Image XObject encoding: JPEG `DCTDecode` zero-recompression passthrough and
//! pure-Rust PNG / raw RGBA / RGB `FlateDecode` encoding with optional `/SMask` alpha channel
//! and `xxh64` content-addressed deduplication.

use nativeview_abi::xxh64;

use super::encode::flate_compress;
use super::{jpeg, png};
use nativeview_codec::raster::{ImageDecodeLimits, checked_png_rgba_len};

/// Maximum supported image dimension in pixels (prevents corrupt-header OOM).
pub(crate) const MAX_IMAGE_DIM: u32 = 16_384;
/// Maximum decoded pixel count (16 megapixels = 64 MiB RGBA upper bound).
pub(crate) const MAX_DECODED_PIXELS: u64 = 16_777_216;

pub(super) const LIMITS: ImageDecodeLimits = ImageDecodeLimits {
    max_dimension: MAX_IMAGE_DIM,
    max_pixels: MAX_DECODED_PIXELS,
    // 16-bit RGBA plus scanline filters and chunk overhead.
    max_source_bytes: MAX_DECODED_PIXELS as usize * 9,
};

pub(super) fn valid_size(w: u32, h: u32) -> bool {
    w <= LIMITS.max_dimension
        && h <= LIMITS.max_dimension
        && u64::from(w) * u64::from(h) <= LIMITS.max_pixels
        && checked_png_rgba_len(w, h).is_some()
}

/// Pixel encoding carried by [`PdfImage`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PdfImageFormat {
    /// JPEG bitstream (baseline EXIF frames use upright pixels), normally passed via `/Filter /DCTDecode`.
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfImage {
    /// Image payload format.
    pub format: PdfImageFormat,
    /// Pixel width (`0` allowed for JPEG/PNG, inferred from bitstream header).
    pub width: u32,
    /// Pixel height (`0` allowed for JPEG/PNG, inferred from bitstream header).
    pub height: u32,
    /// Raw encoded JPEG/PNG bytes or tightly packed RGB/RGBA pixel bytes.
    pub data: Vec<u8>,
}

impl PdfImage {
    /// Creates a JPEG image normally embedded with `/Filter /DCTDecode` (zero recompression).
    pub fn jpeg(bytes: impl Into<Vec<u8>>) -> Self {
        let data = bytes.into();
        let (width, height) = jpeg::parse(&data)
            .map(|h| (h.width, h.height))
            .unwrap_or((0, 0));
        Self {
            format: PdfImageFormat::Jpeg,
            width,
            height,
            data,
        }
    }

    /// Creates a PNG image decoded into `/Filter /FlateDecode` RGB/Gray + optional `/SMask` alpha.
    pub fn png(bytes: impl Into<Vec<u8>>) -> Self {
        let data = bytes.into();
        let (width, height) = png::decode(&data)
            .map(|(h, _)| (h.width, h.height))
            .unwrap_or((0, 0));
        Self {
            format: PdfImageFormat::Png,
            width,
            height,
            data,
        }
    }

    /// Creates a raw 8-bit RGB image (`width * height * 3` bytes).
    pub fn rgb(width: u32, height: u32, pixels: impl Into<Vec<u8>>) -> Self {
        Self {
            format: PdfImageFormat::Rgb,
            width,
            height,
            data: pixels.into(),
        }
    }

    /// Creates a raw 8-bit RGBA image (`width * height * 4` bytes).
    pub fn rgba(width: u32, height: u32, pixels: impl Into<Vec<u8>>) -> Self {
        Self {
            format: PdfImageFormat::Rgba,
            width,
            height,
            data: pixels.into(),
        }
    }

    /// Returns validated `(width, height)` pixel dimensions using the exact same format,
    /// bit-depth, component, and payload-length checks as PDF XObject encoding so pagination
    /// and export never disagree.
    pub fn dimensions(&self) -> Option<(u32, u32)> {
        match self.format {
            PdfImageFormat::Jpeg => jpeg::parse(&self.data).map(|j| (j.width, j.height)),
            PdfImageFormat::Png => png::decode(&self.data).map(|(p, _)| (p.width, p.height)),
            PdfImageFormat::Rgb => validate_raw_dims(self.width, self.height, 3, self.data.len()),
            PdfImageFormat::Rgba => validate_raw_dims(self.width, self.height, 4, self.data.len()),
        }
    }
}

fn validate_raw_dims(width: u32, height: u32, bpp: u64, byte_len: usize) -> Option<(u32, u32)> {
    if !valid_size(width, height) {
        return None;
    }
    let count = u64::from(width) * u64::from(height);
    let expected = usize::try_from(count.checked_mul(bpp)?).ok()?;
    (byte_len == expected).then_some((width, height))
}

/// Ready-to-serialize PDF Image XObject (plus optional compressed 8-bit alpha `/SMask`).
#[derive(Debug, Clone)]
pub(crate) struct EncodedPdfImage {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bits_per_component: u8,
    pub(crate) color_space: &'static str,
    pub(crate) filter: &'static str,
    pub(crate) stream: Vec<u8>,
    pub(crate) smask_stream: Option<Vec<u8>>,
}

/// Deduplicates identical embedded images across pages by `xxh64` + exact structural equality.
#[derive(Default)]
pub(crate) struct PdfImageRegistry {
    entries: Vec<(u64, PdfImage, EncodedPdfImage)>,
}

impl PdfImageRegistry {
    /// Registers `image` and returns its 1-based PDF resource index (`/Im{idx}`), or `None` if
    /// the image is corrupt, empty, or exceeds safety limits.
    pub(crate) fn insert(&mut self, image: &PdfImage) -> Option<usize> {
        let hash = xxh64(
            &image.data,
            (image.format as u64) ^ (u64::from(image.width) << 32) ^ u64::from(image.height),
        );
        for (idx, (h, existing, _)) in self.entries.iter().enumerate() {
            if *h == hash && existing == image {
                return Some(idx + 1);
            }
        }
        let encoded = encode_pdf_image(image)?;
        self.entries.push((hash, image.clone(), encoded));
        Some(self.entries.len())
    }

    pub(crate) fn images(&self) -> impl Iterator<Item = (usize, &EncodedPdfImage)> {
        self.entries
            .iter()
            .enumerate()
            .map(|(i, (_, _, enc))| (i + 1, enc))
    }
}

fn encode_pdf_image(image: &PdfImage) -> Option<EncodedPdfImage> {
    match image.format {
        PdfImageFormat::Jpeg => encode_jpeg(&image.data),
        PdfImageFormat::Png => {
            let (p, gray) = png::decode(&image.data)?;
            encode_rgba(p.width, p.height, &p.rgba, gray)
        }
        PdfImageFormat::Rgb => encode_rgb(image.width, image.height, &image.data),
        PdfImageFormat::Rgba => encode_rgba(image.width, image.height, &image.data, false),
    }
}

fn encode_jpeg(data: &[u8]) -> Option<EncodedPdfImage> {
    let hdr = jpeg::parse(data)?;
    if let Some(frame) = hdr.upright {
        return encode_rgba(
            frame.width,
            frame.height,
            &frame.rgba,
            hdr.space == "/DeviceGray",
        );
    }
    Some(EncodedPdfImage {
        width: hdr.width,
        height: hdr.height,
        bits_per_component: 8,
        color_space: hdr.space,
        filter: "/DCTDecode",
        stream: data.to_vec(),
        smask_stream: None,
    })
}

fn encode_rgb(width: u32, height: u32, pixels: &[u8]) -> Option<EncodedPdfImage> {
    validate_raw_dims(width, height, 3, pixels.len())?;
    Some(EncodedPdfImage {
        width,
        height,
        bits_per_component: 8,
        color_space: "/DeviceRGB",
        filter: "/FlateDecode",
        stream: flate_compress(pixels)?,
        smask_stream: None,
    })
}

fn encode_rgba(width: u32, height: u32, pixels: &[u8], gray: bool) -> Option<EncodedPdfImage> {
    validate_raw_dims(width, height, 4, pixels.len())?;
    let px = (width as usize) * (height as usize);
    let channels = if gray { 1 } else { 3 };
    let mut colors = Vec::with_capacity(px * channels);
    let mut alpha = Vec::with_capacity(px);
    let mut has_alpha = false;
    for chunk in pixels.as_chunks::<4>().0 {
        colors.extend_from_slice(&chunk[..channels]);
        alpha.push(chunk[3]);
        if chunk[3] < 255 {
            has_alpha = true;
        }
    }
    let smask_stream = if has_alpha {
        Some(flate_compress(&alpha)?)
    } else {
        None
    };
    Some(EncodedPdfImage {
        width,
        height,
        bits_per_component: 8,
        color_space: if gray { "/DeviceGray" } else { "/DeviceRGB" },
        filter: "/FlateDecode",
        stream: flate_compress(&colors)?,
        smask_stream,
    })
}
