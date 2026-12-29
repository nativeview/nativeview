//! Strict RFC 4648 standard base64 (`A–Z a–z 0–9 + /`, `=` padding) with zero dependencies.
//!
//! ```rust
//! use nativeview_codec::base64;
//!
//! let mut text = String::new();
//! base64::encode_into(b"nv!?", &mut text);
//! assert_eq!(text, "bnYhPw==");
//! assert_eq!(base64::decode(&text).unwrap(), b"nv!?");
//! assert_eq!(base64::decode("bnYhPx=="), Err(base64::Base64Error::NonZeroPadBits));
//! ```

use core::fmt;

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Why [`decode`] rejected its input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Base64Error {
    /// The input length is not a multiple of 4.
    Length(usize),
    /// `byte` at `offset` is outside the alphabet (or `=` outside the final padding).
    InvalidByte {
        /// Byte offset into the input.
        offset: usize,
        /// The offending byte.
        byte: u8,
    },
    /// `=` padding appears before the final 4-byte quantum.
    MisplacedPadding,
    /// The bits discarded by the final padding are not zero (non-canonical encoding).
    NonZeroPadBits,
}

impl fmt::Display for Base64Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Length(len) => write!(f, "base64 length {len} is not a multiple of 4"),
            Self::InvalidByte { offset, byte } => write!(f, "invalid base64 byte 0x{byte:02x} at offset {offset}"),
            Self::MisplacedPadding => f.write_str("unexpected '=' padding before final base64 quantum"),
            Self::NonZeroPadBits => f.write_str("non-zero trailing bits before '=' padding"),
        }
    }
}

impl std::error::Error for Base64Error {}

/// Encoded length of `raw_len` bytes, padding included.
#[inline]
pub const fn encoded_len(raw_len: usize) -> usize {
    raw_len.div_ceil(3) * 4
}

/// Appends the padded base64 encoding of `input` to `out`.
pub fn encode_into(input: &[u8], out: &mut String) {
    out.reserve(encoded_len(input.len()));
    let (chunks, rem) = input.as_chunks::<3>();
    for &[b0, b1, b2] in chunks {
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        let quad = [
            ALPHABET[((n >> 18) & 0x3f) as usize],
            ALPHABET[((n >> 12) & 0x3f) as usize],
            ALPHABET[((n >> 6) & 0x3f) as usize],
            ALPHABET[(n & 0x3f) as usize],
        ];
        if let Ok(s) = core::str::from_utf8(&quad) {
            out.push_str(s);
        }
    }
    match *rem {
        [b0] => {
            let n = u32::from(b0) << 16;
            let quad = [
                ALPHABET[((n >> 18) & 0x3f) as usize],
                ALPHABET[((n >> 12) & 0x3f) as usize],
                b'=',
                b'=',
            ];
            if let Ok(s) = core::str::from_utf8(&quad) {
                out.push_str(s);
            }
        }
        [b0, b1] => {
            let n = (u32::from(b0) << 16) | (u32::from(b1) << 8);
            let quad = [
                ALPHABET[((n >> 18) & 0x3f) as usize],
                ALPHABET[((n >> 12) & 0x3f) as usize],
                ALPHABET[((n >> 6) & 0x3f) as usize],
                b'=',
            ];
            if let Ok(s) = core::str::from_utf8(&quad) {
                out.push_str(s);
            }
        }
        _ => {}
    }
}

/// The 6-bit value of one alphabet byte.
#[inline]
pub const fn sextet(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Decodes padded standard base64, rejecting every non-canonical input (see [`Base64Error`]).
/// The empty string decodes to no bytes.
///
/// # Errors
/// See [`Base64Error`].
pub fn decode(input: &str) -> Result<Vec<u8>, Base64Error> {
    let bytes = input.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return Err(Base64Error::Length(bytes.len()));
    }
    let quanta = bytes.len() / 4;
    let mut out = Vec::with_capacity(quanta * 3);
    for (q, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let pad = chunk.iter().rev().take_while(|&&b| b == b'=').count().min(2);
        if pad > 0 && q + 1 != quanta {
            return Err(Base64Error::MisplacedPadding);
        }
        let mut n = 0u32;
        for (i, &byte) in chunk[..4 - pad].iter().enumerate() {
            let v = sextet(byte).ok_or(Base64Error::InvalidByte { offset: q * 4 + i, byte })?;
            n |= u32::from(v) << (18 - 6 * i);
        }
        if n & ((1u32 << (8 * pad)) - 1) != 0 {
            return Err(Base64Error::NonZeroPadBits);
        }
        out.extend_from_slice(&n.to_be_bytes()[1..4 - pad]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_remainder_length() {
        let data: Vec<u8> = (0..=255u8).collect();
        for len in 0..=9 {
            let mut text = String::new();
            encode_into(&data[..len], &mut text);
            assert_eq!(text.len(), encoded_len(len));
            assert_eq!(decode(&text).unwrap(), &data[..len], "len {len}");
        }
        let mut text = String::new();
        encode_into(&data, &mut text);
        assert_eq!(decode(&text).unwrap(), data);
    }

    #[test]
    fn matches_rfc4648_vectors() {
        for (raw, enc) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
            let mut text = String::new();
            encode_into(raw.as_bytes(), &mut text);
            assert_eq!(text, enc);
            assert_eq!(decode(enc).unwrap(), raw.as_bytes());
        }
    }

    #[test]
    fn rejects_non_canonical_input() {
        assert_eq!(decode("Zm9"), Err(Base64Error::Length(3)));
        assert_eq!(decode("Zm9v!A=="), Err(Base64Error::InvalidByte { offset: 4, byte: b'!' }));
        assert_eq!(decode("Zg==Zm9v"), Err(Base64Error::MisplacedPadding));
        assert_eq!(decode("Zh=="), Err(Base64Error::NonZeroPadBits));
        assert_eq!(decode("Zm9="), Err(Base64Error::NonZeroPadBits));
        assert_eq!(decode("Z==="), Err(Base64Error::InvalidByte { offset: 1, byte: b'=' }));
        assert_eq!(decode("===="), Err(Base64Error::InvalidByte { offset: 0, byte: b'=' }));
        assert_eq!(decode("Zm=v"), Err(Base64Error::InvalidByte { offset: 2, byte: b'=' }));
        for bad in ["Z", "Zg", "Zg=", "A===", "AA=A", "AA==AAAA", "AAB=", "Zm9!", "Zm9\n"] {
            assert!(decode(bad).is_err(), "expected reject for {bad:?}");
        }
        let mut text = String::new();
        encode_into(&[0x00, 0xff, 0xfb, 0x3e, 0x7f, 0x80], &mut text);
        assert_eq!(text, "AP/7Pn+A");
    }
}
