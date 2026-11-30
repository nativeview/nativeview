//! RGBA PNG encode for references and failure artifacts, and decode of any PNG to straight-alpha
//! `RGBA8` (via the `png` crate, so a reference written by another tool still compares).

use png::{BitDepth, ColorType, Decoder, Encoder, Transformations};

use crate::config::GoldenDiffError;
use crate::image::{RgbaImage, RgbaView};

/// Encodes `image` as an 8-bit straight-alpha RGBA PNG.
pub fn encode_png(image: RgbaView<'_>) -> Result<Vec<u8>, GoldenDiffError> {
    let err = |e: png::EncodingError| GoldenDiffError::PngEncode(e.to_string());
    if image.width() == 0 || image.height() == 0 {
        return Err(GoldenDiffError::PngEncode(format!("empty {}x{} image", image.width(), image.height())));
    }
    let mut out = Vec::new();
    let mut encoder = Encoder::new(&mut out, image.width(), image.height());
    encoder.set_color(ColorType::Rgba);
    encoder.set_depth(BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(err)?;
    let mut stream = writer.stream_writer().map_err(err)?;
    for y in 0..image.height() {
        std::io::Write::write_all(&mut stream, image.row(y)).map_err(|e| GoldenDiffError::PngEncode(e.to_string()))?;
    }
    stream.finish().map_err(err)?;
    writer.finish().map_err(err)?;
    Ok(out)
}

/// Decodes any PNG (palette, gray, 16-bit, interlaced, with or without alpha) into straight-alpha
/// `RGBA8`.
pub fn decode_png(bytes: &[u8]) -> Result<RgbaImage, GoldenDiffError> {
    let err = |e: png::DecodingError| GoldenDiffError::PngDecode(e.to_string());
    let mut decoder = Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(Transformations::normalize_to_color8() | Transformations::ALPHA);
    let mut reader = decoder.read_info().map_err(err)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| GoldenDiffError::PngDecode("PNG output size overflows".to_string()))?;
    let mut buf = vec![0u8; size];
    let frame = reader.next_frame(&mut buf).map_err(err)?;
    buf.truncate(frame.buffer_size());
    let rgba = match frame.color_type {
        ColorType::Rgba => buf,
        ColorType::GrayscaleAlpha => buf.as_chunks::<2>().0.iter().flat_map(|&[g, a]| [g, g, g, a]).collect(),
        other => return Err(GoldenDiffError::PngDecode(format!("unexpected decoded color type {other:?}"))),
    };
    RgbaImage::from_rgba(frame.width, frame.height, rgba)
}
