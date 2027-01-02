//! Zero-unsafe, zero-runtime-dependency Tier-2 little-endian binary codec primitives,
//! stack-first transport writers, and `#[derive(NvCodec)]`.
//!
//! ![NodeStore Data-Oriented Layout](https://nativeview.org/assets/docs/nodestore-layout.svg)
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate (which re-exports this crate as `nativeview::codec`). Depend on `nativeview-codec`
//! directly when building bounds-checked binary wire formats, IPC transports, or flat word-op
//! stream codecs without pulling in `serde` or `unsafe` code.
//!
//! ## Quick Start
//!
//! Derive [`NvCodec`] for automatic little-endian [`NvEncode`] / [`NvDecode`] or use
//! [`ByteWriter`] / [`ByteReader`] directly:
//!
//! ```rust
//! use nativeview_codec::{ByteReader, ByteWriter, NvCodec, NvDecode, NvEncode};
//!
//! #[derive(Debug, PartialEq, NvCodec)]
//! struct Point {
//!     x: f32,
//!     y: f32,
//!     label: String,
//! }
//!
//! let point = Point { x: 12.5, y: -4.0, label: "origin".into() };
//! let bytes = point.encode_to_vec().expect("encode");
//! let decoded = Point::decode_exact(&bytes).expect("decode");
//! assert_eq!(decoded, point);
//!
//! // Low-level streaming reader/writer with strict bounds checks:
//! let mut w = ByteWriter::new();
//! w.write_u32(42);
//! w.write_str("nv").expect("write str");
//! let mut r = ByteReader::new(w.as_slice());
//! assert_eq!(r.read_u32().unwrap(), 42);
//! assert_eq!(r.read_str(64).unwrap(), "nv");
//! r.finish().unwrap();
//! ```
//!
//! ## Architecture & Key Types
//!
//! - [`ByteReader`] — Strictly bounds-checked, DoS-hardened little-endian reader with nesting
//!   depth limits ([`DEFAULT_MAX_DEPTH`]) and zero-byte amplification budgets.
//! - [`ByteSink`], [`ByteWriter`], [`SliceWriter`], and [`StackWriter`] — Shared writing trait
//!   covering heap buffers, fixed-size stack slices ([`write_fixed`]), and stack-first spill
//!   writers ([`with_stack_writer`]).
//! - [`NvEncode`], [`NvDecode`], and [`NvCodec`] — Deterministic binary serialization traits and
//!   derive macro (canonicalizing `-0.0` and `NaN` floats via [`canonical_f32_bits`] /
//!   [`canonical_f64_bits`]).
//! - [`transport`] — Framework-agnostic [`ByteTransport`] trait and [`TransportError`].
//! - [`FlatOpStreamDesc`] & `flat_op_str` helpers — Schema descriptors and 4-byte-aligned word
//!   string codecs for flat `u32` operation streams.
//! - [`FlatRecordDesc`] — Schema descriptor of flat `u32` records that are read by field,
//!   [`FlatRecordRules`], its validator resolved at compile time, and [`resource_uri_allowed`], the
//!   rule for URI strings in them.
//! - [`cbor`] — Iterative, zero-allocation RFC 8949 CBOR byte-slice ingress validator
//!   ([`cbor::validate_cbor`], [`cbor::CborLimits`], [`cbor::CborValidationError`]).
//! - [`json`] — Strict, bounded RFC 8259 JSON pull scanner ([`json::JsonScanner`]) and string
//!   escaper ([`json::push_string`]) for the small JSON text formats the engine reads and writes
//!   (Connect error bodies, manifests).
//! - [`percent`] — Single RFC 3986 percent-encoding and `application/x-www-form-urlencoded`
//!   decoder with typed [`percent::PercentDecodeError`] and zero-allocation borrowing when the
//!   input requires no decoding.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]
#![forbid(unsafe_code)]
#![deny(clippy::let_underscore_must_use)]

mod flat;
pub mod base64;
pub mod cbor;
pub mod font_display;
pub mod html_entity;
pub mod json;
pub mod media_type;
pub mod percent;
pub mod raster;
mod reader;
pub mod route_delivery;
mod traits;
pub mod transport;
pub mod web_url;
mod wire_protocol;
mod writer;

pub use traits::{NvDecode, NvEncode};

#[cfg(test)]
mod tests;

use core::fmt;
use core::ops::{Deref, DerefMut};

pub use flat::op::{
    flat_op_bit_flags_mask, validate_flat_op_bit_flags, FlatOpDesc, FlatOpFieldDesc,
    FlatOpFieldType, FlatOpFlagBitDesc, FlatOpScopeDesc, FlatOpStreamDesc, FlatOpZeroMask,
    FloatConstraint,
};
pub use flat::op_str::{
    check_flat_op_bytes_words, flat_op_str_pad_mask, flat_op_str_padded_bytes,
    flat_op_str_word_len, for_each_padded_le_word, read_flat_op_padded_bytes,
    read_flat_op_str_bytes, read_flat_op_str_words, read_flat_op_str_words_into,
    validate_flat_op_str_bytes, validate_flat_op_str_words, write_flat_op_bytes_words,
    write_flat_op_str_bytes, write_flat_op_str_words, FlatOpStrError,
};
pub use flat::record::{
    flat_record_words, FlatHeaderField, FlatRange, FlatRecordDesc, FlatRecordField, FlatRecordHeader,
    FlatRecordList, FlatRecordShape, FlatRecordStr, FlatRecordTail, FlatRecordWordSlices,
    FlatStrPolicy, OutOfRange,
};
pub use flat::resource_uri::resource_uri_allowed;
pub use flat::rules::{FlatRecordRules, FLAT_RECORD_MAX_SLOTS};
/// Derives [`NvEncode`] and [`NvDecode`] for Tier-2 little-endian structs and enums.
///
/// # Compile-Time Guards
///
/// Generics are rejected:
/// ```compile_fail
/// use nativeview_codec::NvCodec;
/// #[derive(NvCodec)]
/// struct BadGeneric<T: nativeview_codec::NvEncode + nativeview_codec::NvDecode>(T);
/// ```
///
/// `where` clauses are rejected:
/// ```compile_fail
/// use nativeview_codec::NvCodec;
/// #[derive(NvCodec)]
/// struct BadWhere(u8) where u8: Copy;
/// ```
///
/// Field-level `#[nativeview_codec(...)]` attributes are rejected:
/// ```compile_fail
/// use nativeview_codec::NvCodec;
/// #[derive(NvCodec)]
/// struct BadFieldAttr {
///     #[nativeview_codec(skip)]
///     a: u8,
/// }
/// ```
///
/// Conflicting `#[nativeview_codec(tag = ...)]` and `= discriminant` are rejected:
/// ```compile_fail
/// use nativeview_codec::NvCodec;
/// #[repr(u8)]
/// #[derive(NvCodec)]
/// enum ConflictingTag {
///     #[nativeview_codec(tag = 1)]
///     A(u8) = 2,
/// }
/// ```
///
/// Duplicate enum tags are rejected:
/// ```compile_fail
/// use nativeview_codec::NvCodec;
/// #[derive(NvCodec)]
/// enum DupTag {
///     #[nativeview_codec(tag = 1)]
///     A(u8),
///     #[nativeview_codec(tag = 1)]
///     B(u16),
/// }
/// ```
///
/// Out-of-range tags are rejected:
/// ```compile_fail
/// use nativeview_codec::NvCodec;
/// #[derive(NvCodec)]
/// enum OutOfRange {
///     #[nativeview_codec(tag = 256)]
///     TooBig(u8),
/// }
/// ```
///
/// Non-`u8` data-carrying enums are rejected:
/// ```compile_fail
/// use nativeview_codec::NvCodec;
/// #[repr(u16)]
/// #[derive(NvCodec)]
/// enum BadDataRepr {
///     A(u32),
/// }
/// ```
///
/// Unknown `#[nativeview_codec(...)]` keys are rejected:
/// ```compile_fail
/// use nativeview_codec::NvCodec;
/// #[derive(NvCodec)]
/// #[nativeview_codec(unknown_key = "x")]
/// struct BadKey(u8);
/// ```
///
/// Unit-only enums must use Rust discriminants instead of `#[nativeview_codec(tag = ...)]`:
/// ```compile_fail
/// use nativeview_codec::NvCodec;
/// #[repr(u8)]
/// #[derive(NvCodec)]
/// enum BadUnitTag {
///     #[nativeview_codec(tag = 7)]
///     A,
/// }
/// ```
///
/// Unsupported integer `#[repr(...)]` attributes are rejected:
/// ```compile_fail
/// use nativeview_codec::NvCodec;
/// #[repr(i8)]
/// #[derive(NvCodec)]
/// enum BadRepr {
///     A = 1,
/// }
/// ```
pub use nativeview_abi_macros::NvCodec;
pub use nativeview_abi_macros::ReprEnum;
pub use reader::{ByteReader, DEFAULT_MAX_DEPTH};
pub use transport::{
    call_sync_decode, call_sync_decode_with_schema, decode_opt_raw_str, encode_f32_stack,
    encode_f64_stack, encode_opt_raw_str, encode_opt_raw_str_into,
    try_with_stack_writer, with_stack_writer, ByteTransport, StackWriter, TransportDoneFn,
    TransportError,
};
pub use wire_protocol::{WireField, WireFieldDesc, WireFieldType, WireProtocolDesc, WireVariantDesc};
pub use writer::{
    encode_var_u64, try_write_fixed, write_fixed, write_fixed_into, ByteSink, ByteWriter, SliceWriter,
    MAX_VAR_U64_LEN,
};

/// Default upper bound on element counts encoded/decoded by `NvEncode`/`NvDecode` for `Vec<T>`.
pub const DEFAULT_MAX_ITEMS: usize = 65_536;

/// Default upper bound on byte/string lengths encoded/decoded by `NvEncode`/`NvDecode` (`16 MiB`).
pub const DEFAULT_MAX_BYTES: usize = 16 * 1024 * 1024;

/// Canonical quiet NaN bit pattern for `f32` (IEEE-754 little-endian deterministic encoding).
pub const CANONICAL_F32_NAN_BITS: u32 = 0x7FC0_0000;

/// Canonical quiet NaN bit pattern for `f64` (IEEE-754 little-endian deterministic encoding).
pub const CANONICAL_F64_NAN_BITS: u64 = 0x7FF8_0000_0000_0000;

/// Canonicalizes an `f32` (`-0.0` -> `+0.0`, any `NaN` -> canonical quiet `NaN`).
#[inline]
pub const fn canonical_f32_bits(v: f32) -> u32 {
    if v.is_nan() {
        CANONICAL_F32_NAN_BITS
    } else if v == 0.0 {
        0
    } else {
        v.to_bits()
    }
}

/// Canonicalizes an `f64` (`-0.0` -> `+0.0`, any `NaN` -> canonical quiet `NaN`).
#[inline]
pub const fn canonical_f64_bits(v: f64) -> u64 {
    if v.is_nan() {
        CANONICAL_F64_NAN_BITS
    } else if v == 0.0 {
        0
    } else {
        v.to_bits()
    }
}

/// `true` for an ASCII identifier byte (`[A-Za-z0-9_]`).
#[inline]
pub const fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Lowercase hexadecimal encoding of `bytes` (two digits per byte).
///
/// ```
/// assert_eq!(nativeview_codec::encode_hex(&[0x0f, 0xa0]), "0fa0");
/// ```
pub fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(char::from(HEX[usize::from(b >> 4)]));
        out.push(char::from(HEX[usize::from(b & 0x0f)]));
    }
    out
}

/// Decodes one ASCII hexadecimal digit (`0-9`, `a-f`, `A-F`) into its 4-bit value `0..=15`.
#[inline]
pub const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Typed, allocation-free error produced by [`ByteReader`], [`ByteWriter`], [`SliceWriter`],
/// and `#[derive(NvCodec)]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    /// Input ended before the required number of bytes could be read (or destination slice was full).
    Truncated {
        /// Number of bytes required for the operation.
        needed: usize,
        /// Number of bytes still available in the buffer.
        remaining: usize,
    },
    /// Expected fixed magic prefix did not match.
    BadMagic,
    /// Unsupported wire or archive format version.
    BadVersion(u32),
    /// Unknown enum discriminant or tag (stored as `i64` so both `u32::MAX` and `i32::MIN` are exact).
    BadEnum {
        /// Rust name of the target enum type.
        ty: &'static str,
        /// Invalid raw discriminant encountered on the wire.
        raw: i64,
    },
    /// Boolean byte was neither `0` nor `1`.
    BadBool(u8),
    /// Reserved / padding field was non-zero.
    NonZeroReserved(u64),
    /// Length or element count exceeded its configured upper bound or wire integer capacity.
    LenOverflow {
        /// Observed length or count.
        len: usize,
        /// Maximum permitted length or count.
        max: usize,
    },
    /// Unexpected unread bytes remained at [`ByteReader::finish`] / [`SliceWriter::finish`].
    TrailingBytes(usize),
    /// Length-prefixed string slice was not valid UTF-8.
    InvalidUtf8,
    /// Recursive container nesting (`read_vec`/`read_opt`) exceeded `ByteReader`'s max depth.
    DepthExceeded {
        /// Configured maximum nesting depth that was exceeded.
        max: usize,
    },
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { needed, remaining } => {
                write!(f, "truncated binary input: needed {needed}B, remaining {remaining}B")
            }
            Self::BadMagic => f.write_str("invalid binary magic header"),
            Self::BadVersion(v) => write!(f, "unsupported binary format version {v}"),
            Self::BadEnum { ty, raw } => write!(f, "invalid enum discriminant {raw} for `{ty}`"),
            Self::BadBool(b) => write!(f, "invalid boolean byte {b} (expected 0 or 1)"),
            Self::NonZeroReserved(v) => write!(f, "non-zero reserved field {v:#x}"),
            Self::LenOverflow { len, max } => {
                write!(f, "binary length {len} exceeds maximum {max}")
            }
            Self::TrailingBytes(n) => write!(f, "unexpected {n} trailing byte(s)"),
            Self::InvalidUtf8 => f.write_str("invalid UTF-8 string in binary payload"),
            Self::DepthExceeded { max } => {
                write!(f, "binary container nesting exceeded maximum depth {max}")
            }
        }
    }
}

impl std::error::Error for CodecError {}

/// Owned binary byte buffer (`u32` length prefix + raw bytes, capped at [`DEFAULT_MAX_BYTES`] =
/// 16 MiB and encoded/decoded in one bulk slice copy).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ByteBuf(pub Vec<u8>);

impl ByteBuf {
    /// Creates an empty [`ByteBuf`] without allocating.
    #[inline]
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// Consumes this buffer and returns the underlying `Vec<u8>`.
    #[inline]
    pub fn into_vec(self) -> Vec<u8> {
        self.0
    }
}

impl Deref for ByteBuf {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl DerefMut for ByteBuf {
    #[inline]
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}

impl AsRef<[u8]> for ByteBuf {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl From<Vec<u8>> for ByteBuf {
    #[inline]
    fn from(v: Vec<u8>) -> Self {
        Self(v)
    }
}

impl From<ByteBuf> for Vec<u8> {
    #[inline]
    fn from(b: ByteBuf) -> Self {
        b.0
    }
}

/// Returns `Ok(())` when `rem == 0`, else `Err(CodecError::TrailingBytes(rem))`.
#[inline]
pub(crate) const fn check_no_trailing(rem: usize) -> Result<(), CodecError> {
    if rem != 0 {
        Err(CodecError::TrailingBytes(rem))
    } else {
        Ok(())
    }
}

/// Truncates `s` to at most `max_bytes` bytes on a UTF-8 character boundary.
#[inline]
pub fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Returns `true` when `byte` is a valid RFC 9110 / RFC 6455 / RFC 6265 HTTP token character
/// (`tchar`: ASCII alphanumeric or `!#$%&'*+-.^_`|~`).
#[inline]
pub const fn is_http_tchar(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

/// Lexically normalizes `.` and `..` components of `path` without touching the filesystem.
pub fn lexical_normalize_path(path: &std::path::Path) -> std::path::PathBuf {
    let mut out = std::path::PathBuf::new();
    for comp in path.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if !out.pop() {
                    out.push(comp);
                }
            }
            other => out.push(other),
        }
    }
    out
}

const CRC32_IEEE_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

/// Extends an IEEE 802.3 CRC-32 (`0xEDB8_8320`) checksum with `bytes` without allocating.
///
/// Pass `0` as the initial `crc`: `crc32_ieee_update(0, data)` equals [`crc32_ieee(data)`](crc32_ieee),
/// and feeding slices sequentially produces the exact same checksum as hashing their concatenation.
#[must_use]
#[inline]
pub fn crc32_ieee_update(crc: u32, bytes: &[u8]) -> u32 {
    let mut state = !crc;
    for &byte in bytes {
        state = CRC32_IEEE_TABLE[((state ^ u32::from(byte)) & 0xFF) as usize] ^ (state >> 8);
    }
    !state
}

/// Standard IEEE 802.3 CRC-32 (`0xEDB8_8320`) used by PNG and ZIP streams.
#[must_use]
#[inline]
pub fn crc32_ieee(data: &[u8]) -> u32 {
    crc32_ieee_update(0, data)
}

/// The `N` bytes from `off` on, or `None` past the end of `bytes`.
#[must_use]
#[inline]
const fn array_at<const N: usize>(bytes: &[u8], off: usize) -> Option<&[u8; N]> {
    match bytes.split_at_checked(off) {
        Some((_, tail)) => tail.first_chunk(),
        None => None,
    }
}

/// Reads a big-endian `u16` at `off`, or `None` past the end of `bytes`.
#[must_use]
#[inline]
pub fn read_be_u16(bytes: &[u8], off: usize) -> Option<u16> {
    array_at(bytes, off).copied().map(u16::from_be_bytes)
}

/// Reads a big-endian `u32` at `off`, or `None` past the end of `bytes`.
#[must_use]
#[inline]
pub fn read_be_u32(bytes: &[u8], off: usize) -> Option<u32> {
    array_at(bytes, off).copied().map(u32::from_be_bytes)
}

/// Reads a big-endian `u64` at `off`, or `None` past the end of `bytes`.
#[must_use]
#[inline]
pub fn read_be_u64(bytes: &[u8], off: usize) -> Option<u64> {
    array_at(bytes, off).copied().map(u64::from_be_bytes)
}

/// Reads a little-endian `u16` at `off`, or `None` past the end of `bytes`.
#[must_use]
#[inline]
pub fn read_le_u16(bytes: &[u8], off: usize) -> Option<u16> {
    array_at(bytes, off).copied().map(u16::from_le_bytes)
}

/// Reads a little-endian `u32` at `off`, or `None` past the end of `bytes`.
#[must_use]
#[inline]
pub fn read_le_u32(bytes: &[u8], off: usize) -> Option<u32> {
    array_at(bytes, off).copied().map(u32::from_le_bytes)
}

/// Reads a little-endian `u64` at `off`, or `None` past the end of `bytes`.
#[must_use]
#[inline]
pub fn read_le_u64(bytes: &[u8], off: usize) -> Option<u64> {
    array_at(bytes, off).copied().map(u64::from_le_bytes)
}

/// Returns `true` for Unicode C1 controls (`U+0080..=U+009F`), Bidi overrides/isolates/marks
/// (`U+061C`, `U+200E..=U+200F`, `U+202A..=U+202E`, `U+2066..=U+2069`), and Unicode line/paragraph
/// separators (`U+2028..=U+2029`).
#[must_use]
#[inline]
pub const fn is_unicode_disallowed_control_or_bidi(ch: char) -> bool {
    matches!(
        ch,
        '\u{0080}'..='\u{009F}'
            | '\u{061C}'
            | '\u{200E}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

