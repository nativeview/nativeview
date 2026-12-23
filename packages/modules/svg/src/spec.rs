//! Declarative Hybrid FFI specification for `nativeview-svg`.
//!
//! Compiles static SVG XML markup into canonical validated flat `nv.res.svg_picture` bytes and
//! inspects/validates compiled pictures across Rust, C++20, Swift 6, Kotlin, Dart, and TypeScript.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "svg")]
pub mod ffi {
    /// Decoded header metadata of a validated flat `nv.res.svg_picture` buffer.
    #[nv_hybrid_struct]
    pub struct SvgPictureInfo {
        /// SVG `viewBox` origin X.
        pub view_box_x: f32,
        /// SVG `viewBox` origin Y.
        pub view_box_y: f32,
        /// SVG `viewBox` width.
        pub view_box_w: f32,
        /// SVG `viewBox` height.
        pub view_box_h: f32,
        /// Total flat op count stored in header word 0.
        pub op_count: u32,
        /// Total 32-bit word count of the flat `nv.res.svg_picture` buffer.
        pub word_count: u32,
        /// Lower 32 bits of the deterministic XXH64 content hash.
        pub hash_lo: u32,
        /// Upper 32 bits of the deterministic XXH64 content hash.
        pub hash_hi: u32,
    }

    /// Stateless SVG markup compiler and flat `nv.res.svg_picture` inspector.
    #[nv_hybrid_module(name = "Svg", binding = "direct", impl = "rust")]
    pub trait SvgHybridSpec {
        /// Parses static `<svg>` XML markup into canonical validated little-endian
        /// `nv.res.svg_picture` bytes.
        fn parse_markup(markup: String) -> Result<Vec<u8>, NvModStatus>;

        /// Parses static `<svg>` XML markup from UTF-8 bytes into canonical validated little-endian
        /// `nv.res.svg_picture` bytes.
        fn parse_markup_bytes(bytes: Vec<u8>) -> Result<Vec<u8>, NvModStatus>;

        /// Validates canonical little-endian `nv.res.svg_picture` bytes and returns header metadata.
        fn inspect_picture(picture_bytes: Vec<u8>) -> Result<SvgPictureInfo, NvModStatus>;

        /// Returns true when `picture_bytes` is a valid canonical little-endian
        /// `nv.res.svg_picture` buffer.
        fn validate_picture(picture_bytes: Vec<u8>) -> bool;
    }
}

pub use ffi::*;
