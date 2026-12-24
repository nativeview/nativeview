//! Single-sourced wire layout constants for `nv.res.mask_image` (`Visual::mask_image`),
//! shared across Rust and every generated host ABI binding (C/C++, Swift, Java, Kotlin, Dart, TS).
//!
//! ## Wire Layout (`[u32]`)
//!
//! - Word `0` (`hdr: u32`):
//!   - bits `0..8`: `tag` (`1 = Linear`, `2 = Radial`, `3 = Conic`, `4 = Image`)
//!   - bits `8..16`: `mask_mode` (`0 = Alpha`, `1 = Luminance`)
//!   - bits `16..32`: reserved (must be `0`)
//! - Tag `1` (`Linear`): `[hdr, angle_deg_bits, stop_count, (offset_bits, rgba)*]`
//!   - `angle_deg` is CSS linear-gradient clockwise degrees (`180.0` = top to bottom).
//!   - `stop_count` in `2..=4096`; offsets finite and monotonically non-decreasing in `[0.0, 1.0]`.
//! - Tag `2` (`Radial`): `[hdr, cx_bits, cy_bits, rx_bits, ry_bits, stop_count, (offset_bits, rgba)*]`
//!   - `(cx, cy)` normalized center (`0.5, 0.5` = box center), `(rx, ry)` normalized radii relative
//!     to box half-extent (finite, `>= 0.0`).
//!   - `stop_count` in `2..=4096`; offsets finite and monotonically non-decreasing in `[0.0, 1.0]`.
//! - Tag `3` (`Conic`): `[hdr, cx_bits, cy_bits, start_angle_rad_bits, stop_count, (offset_bits, rgba)*]`
//!   - `(cx, cy)` normalized center (off-box centers allowed), `start_angle_rad` clockwise from
//!     12 o'clock.
//!   - `stop_count` in `2..=4096`; offsets finite and monotonically non-decreasing in `[0.0, 1.0]`.
//! - Tag `4` (`Image`): `[hdr, byte_len, packed_utf8_words...]`
//!   - Self-contained validated UTF-8 URI/asset string (`1..=4096` bytes), little-endian packed into
//!     `ceil(byte_len / 4)` words with exact zero-padded trailing bytes.

use nativeview_abi_macros::abi_consts;

abi_consts! {
    pub(crate) const MASK_IMAGE_CONSTS;

    /// Bit mask for the `tag` field in `nv.res.mask_image` header word 0 (`bits 0..8`).
    #[nativeview_abi(hex)]
    pub const NV_MASK_IMAGE_TAG_MASK: u32 = 0x0000_00FF;
    /// Bit shift for the `mask_mode` field in `nv.res.mask_image` header word 0 (`bits 8..16`).
    pub const NV_MASK_IMAGE_MODE_SHIFT: u32 = 8;
    /// Bit mask for the `mask_mode` field in `nv.res.mask_image` header word 0 (`bits 8..16`).
    #[nativeview_abi(hex)]
    pub const NV_MASK_IMAGE_MODE_MASK: u32 = 0x0000_FF00;
    /// Bit mask for reserved upper bits in `nv.res.mask_image` header word 0 (must be `0`).
    #[nativeview_abi(hex)]
    pub const NV_MASK_IMAGE_RESERVED_MASK: u32 = 0xFFFF_0000;

    /// `nv.res.mask_image` header tag: linear gradient mask.
    pub const NV_MASK_IMAGE_TAG_LINEAR: u32 = 1;
    /// `nv.res.mask_image` header tag: radial gradient mask.
    pub const NV_MASK_IMAGE_TAG_RADIAL: u32 = 2;
    /// `nv.res.mask_image` header tag: conic (angular sweep) gradient mask.
    pub const NV_MASK_IMAGE_TAG_CONIC: u32 = 3;
    /// `nv.res.mask_image` header tag: external/asset image URI mask.
    pub const NV_MASK_IMAGE_TAG_IMAGE: u32 = 4;

    /// `nv.res.mask_image` mask mode: alpha channel masks target (`mask-mode: alpha`, default).
    pub const NV_MASK_MODE_ALPHA: u32 = 0;
    /// `nv.res.mask_image` mask mode: Rec. 709 luminance × alpha masks target (`mask-mode: luminance`).
    pub const NV_MASK_MODE_LUMINANCE: u32 = 1;
    /// Largest valid `MaskMode` discriminant (`0 = Alpha`, `1 = Luminance`).
    pub const NV_MASK_MODE_MAX: u32 = 1;

    /// Minimum color stops required for a gradient `nv.res.mask_image`.
    pub const NV_MASK_IMAGE_MIN_STOPS: u32 = 2;
    /// Maximum color stops permitted in a gradient `nv.res.mask_image`.
    pub const NV_MASK_IMAGE_MAX_STOPS: u32 = 4096;
    /// Maximum UTF-8 byte length permitted for an `Image` URI `nv.res.mask_image`.
    pub const NV_MASK_IMAGE_MAX_URI_BYTES: u32 = 4096;

    /// Header word count preceding stops in a `Linear` mask (`[hdr, angle_deg_bits, stop_count]`).
    pub const NV_MASK_IMAGE_LINEAR_HDR_WORDS: u32 = 3;
    /// Header word count preceding stops in a `Radial` mask (`[hdr, cx, cy, rx, ry, stop_count]`).
    pub const NV_MASK_IMAGE_RADIAL_HDR_WORDS: u32 = 6;
    /// Header word count preceding stops in a `Conic` mask (`[hdr, cx, cy, start_angle_rad, stop_count]`).
    pub const NV_MASK_IMAGE_CONIC_HDR_WORDS: u32 = 5;
    /// Header word count preceding packed UTF-8 words in an `Image` mask (`[hdr, byte_len]`).
    pub const NV_MASK_IMAGE_IMAGE_HDR_WORDS: u32 = 2;
}
