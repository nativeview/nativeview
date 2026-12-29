//! Single-source pure-Rust PNG/JPEG codecs and premultiplied BoxAverage downscaler re-exported
//! from [`nativeview_web_delivery::raster`] (`nativeview-codec`).

pub use nativeview_web_delivery::raster::{
    ImageDecodeLimits, RgbaFrame, decode_jpeg, decode_png, encode_jpeg, encode_png,
    resize_rgba as resize_box_average,
};
