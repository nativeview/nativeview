//! Thin re-export adapter over the single-source [`nativeview_rpc::raster`] pure-Rust PNG codec
//! and premultiplied BoxAverage downscaler for sans-I/O on-demand server image resizing.

pub use nativeview_rpc::raster::{
    ImageDecodeLimits, RgbaFrame as DecodedFrame, encode_png, inflate_zlib_bounded,
    resize_rgba as resize_frame,
};

/// Decodes a standard or Adam7-interlaced PNG (1/2/4/8/16-bit, Gray/RGB/PLTE/GrayA/RGBA, full
/// `tRNS` transparency) into straight-alpha RGBA8888, enforcing strict size/pixel ceilings.
pub fn decode_png_strict(
    bytes: &[u8],
    max_source_bytes: usize,
    max_dim: u32,
    max_pixels: u64,
) -> Result<DecodedFrame, String> {
    nativeview_rpc::raster::decode_png(
        bytes,
        ImageDecodeLimits {
            max_source_bytes,
            max_dimension: max_dim,
            max_pixels,
        },
    )
}
