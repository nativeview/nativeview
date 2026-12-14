//! Reusable little-endian binary writers (`ByteWriter`, `SliceWriter`, `ByteSink`, `write_fixed`).

mod slice;

pub(crate) use slice::delegate_slice_sink;
pub use slice::{try_write_fixed, write_fixed, write_fixed_into, SliceWriter};

use crate::{canonical_f32_bits, canonical_f64_bits, CodecError, NvEncode};

/// Shared little-endian primitive writing sink implemented by [`ByteWriter`], [`SliceWriter`], and
/// [`crate::StackWriter`], enabling wire types to share one zero-alloc serialization path.
pub trait ByteSink {
    /// Appends raw `bytes` verbatim to this sink.
    fn put_raw(&mut self, bytes: &[u8]) -> Result<(), CodecError>;

    /// Appends `count` zero bytes to this sink.
    fn put_zeroes(&mut self, count: usize) -> Result<(), CodecError>;

    /// Writes one unsigned byte (`u8`).
    #[inline]
    fn put_u8(&mut self, v: u8) -> Result<(), CodecError> {
        self.put_raw(&[v])
    }

    /// Writes one signed byte (`i8`).
    #[inline]
    fn put_i8(&mut self, v: i8) -> Result<(), CodecError> {
        self.put_raw(&[v as u8])
    }

    /// Writes a strict boolean byte (`0` or `1`).
    #[inline]
    fn put_bool(&mut self, v: bool) -> Result<(), CodecError> {
        self.put_raw(&[u8::from(v)])
    }

    /// Writes a little-endian `u16`.
    #[inline]
    fn put_u16(&mut self, v: u16) -> Result<(), CodecError> {
        self.put_raw(&v.to_le_bytes())
    }

    /// Writes a little-endian `i16`.
    #[inline]
    fn put_i16(&mut self, v: i16) -> Result<(), CodecError> {
        self.put_raw(&v.to_le_bytes())
    }

    /// Writes a little-endian `u32`.
    #[inline]
    fn put_u32(&mut self, v: u32) -> Result<(), CodecError> {
        self.put_raw(&v.to_le_bytes())
    }

    /// Writes a little-endian `i32`.
    #[inline]
    fn put_i32(&mut self, v: i32) -> Result<(), CodecError> {
        self.put_raw(&v.to_le_bytes())
    }

    /// Writes a little-endian `u64`.
    #[inline]
    fn put_u64(&mut self, v: u64) -> Result<(), CodecError> {
        self.put_raw(&v.to_le_bytes())
    }

    /// Writes a little-endian `i64`.
    #[inline]
    fn put_i64(&mut self, v: i64) -> Result<(), CodecError> {
        self.put_raw(&v.to_le_bytes())
    }

    /// Writes an unsigned LEB128 varint-encoded `u32` (1–5 bytes).
    #[inline]
    fn put_var_u32(&mut self, mut v: u32) -> Result<(), CodecError> {
        loop {
            let byte = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                return self.put_u8(byte);
            }
            self.put_u8(byte | 0x80)?;
        }
    }

    /// Writes an unsigned LEB128 varint-encoded `u64` (1–10 bytes).
    #[inline]
    fn put_var_u64(&mut self, mut v: u64) -> Result<(), CodecError> {
        loop {
            let byte = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                return self.put_u8(byte);
            }
            self.put_u8(byte | 0x80)?;
        }
    }

    /// Writes a canonical little-endian `f32` (`-0.0` -> `+0.0`, NaN -> canonical quiet NaN).
    #[inline]
    fn put_f32(&mut self, v: f32) -> Result<(), CodecError> {
        self.put_raw(&canonical_f32_bits(v).to_le_bytes())
    }

    /// Writes a raw little-endian `f32` preserving exact IEEE-754 bit patterns.
    #[inline]
    fn put_f32_raw(&mut self, v: f32) -> Result<(), CodecError> {
        self.put_raw(&v.to_bits().to_le_bytes())
    }

    /// Writes a canonical little-endian `f64` (`-0.0` -> `+0.0`, NaN -> canonical quiet NaN).
    #[inline]
    fn put_f64(&mut self, v: f64) -> Result<(), CodecError> {
        self.put_raw(&canonical_f64_bits(v).to_le_bytes())
    }

    /// Writes a raw little-endian `f64` preserving exact IEEE-754 bit patterns.
    #[inline]
    fn put_f64_raw(&mut self, v: f64) -> Result<(), CodecError> {
        self.put_raw(&v.to_bits().to_le_bytes())
    }

    /// Writes a `u32` length prefix, failing with [`CodecError::LenOverflow`] if `len > u32::MAX`.
    #[inline]
    fn put_len(&mut self, len: usize) -> Result<(), CodecError> {
        self.put_len_max(len, u32::MAX as usize)
    }

    /// Writes a `u32` length prefix bounded by `max` (and `u32::MAX`).
    #[inline]
    fn put_len_max(&mut self, len: usize, max: usize) -> Result<(), CodecError> {
        let limit = max.min(u32::MAX as usize);
        if len > limit {
            return Err(CodecError::LenOverflow { len, max: limit });
        }
        self.put_u32(len as u32)
    }

    /// Writes a `u32`-length-prefixed byte slice.
    #[inline]
    fn put_bytes(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        self.put_bytes_max(bytes, u32::MAX as usize)
    }

    /// Writes a `u32`-length-prefixed byte slice bounded by `max`.
    #[inline]
    fn put_bytes_max(&mut self, bytes: &[u8], max: usize) -> Result<(), CodecError> {
        self.put_len_max(bytes.len(), max)?;
        self.put_raw(bytes)
    }

    /// Writes a `u16`-length-prefixed byte slice.
    #[inline]
    fn put_bytes_u16(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        let raw = u16::try_from(bytes.len()).map_err(|_| CodecError::LenOverflow {
            len: bytes.len(),
            max: usize::from(u16::MAX),
        })?;
        self.put_u16(raw)?;
        self.put_raw(bytes)
    }

    /// Writes a `u8`-length-prefixed byte slice.
    #[inline]
    fn put_bytes_u8(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        let raw = u8::try_from(bytes.len()).map_err(|_| CodecError::LenOverflow {
            len: bytes.len(),
            max: usize::from(u8::MAX),
        })?;
        self.put_u8(raw)?;
        self.put_raw(bytes)
    }

    /// Writes a `u32`-length-prefixed UTF-8 string.
    #[inline]
    fn put_str(&mut self, s: &str) -> Result<(), CodecError> {
        self.put_bytes(s.as_bytes())
    }

    /// Writes a `u32`-length-prefixed UTF-8 string bounded by `max` bytes.
    #[inline]
    fn put_str_max(&mut self, s: &str, max: usize) -> Result<(), CodecError> {
        self.put_bytes_max(s.as_bytes(), max)
    }

    /// Writes a `u16`-length-prefixed UTF-8 string.
    #[inline]
    fn put_str_u16(&mut self, s: &str) -> Result<(), CodecError> {
        self.put_bytes_u16(s.as_bytes())
    }

    /// Writes a `u8`-length-prefixed UTF-8 string.
    #[inline]
    fn put_str_u8(&mut self, s: &str) -> Result<(), CodecError> {
        self.put_bytes_u8(s.as_bytes())
    }

    /// Writes an optional value tagged by a strict boolean byte (`0 = None`, `1 = Some`).
    #[inline]
    fn put_opt<T>(
        &mut self,
        opt: Option<T>,
        write_some: impl FnOnce(&mut Self, T) -> Result<(), CodecError>,
    ) -> Result<(), CodecError>
    where
        Self: Sized,
    {
        match opt {
            Some(v) => {
                self.put_bool(true)?;
                write_some(self, v)
            }
            None => self.put_bool(false),
        }
    }
}

/// Reusable little-endian binary writer backed by an owned `Vec<u8>`.
///
/// # Examples
///
/// ```rust
/// use nativeview_codec::{ByteReader, ByteWriter};
///
/// let mut w = ByteWriter::with_capacity(16);
/// w.write_u32(0); // placeholder length
/// w.write_str("hello").unwrap();
/// let total = w.len() as u32;
/// w.patch_u32(0, total).unwrap();
///
/// let mut r = ByteReader::new(w.as_slice());
/// assert_eq!(r.read_u32().unwrap(), 4 + 4 + 5);
/// assert_eq!(r.read_str(16).unwrap(), "hello");
/// r.finish().unwrap();
/// ```
#[derive(Debug, Default, Clone)]
pub struct ByteWriter {
    buf: Vec<u8>,
}

impl ByteSink for ByteWriter {
    #[inline]
    fn put_raw(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        self.write_raw(bytes);
        Ok(())
    }

    #[inline]
    fn put_zeroes(&mut self, count: usize) -> Result<(), CodecError> {
        self.write_zeroes(count)
    }
}

impl ByteWriter {
    /// Creates an empty [`ByteWriter`] without allocating.
    #[inline]
    pub const fn new() -> Self {
        Self { buf: Vec::new() }
    }

    /// Creates an empty [`ByteWriter`] with pre-allocated capacity for `cap` bytes.
    #[inline]
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
        }
    }

    /// Wraps an existing `Vec<u8>`, appending subsequent writes after its current length.
    #[inline]
    pub fn from_vec(buf: Vec<u8>) -> Self {
        Self { buf }
    }

    /// Borrows an existing `Vec<u8>` into a [`ByteWriter`] with zero allocation, restoring it on return.
    #[inline]
    pub fn with_buf<R>(buf: &mut Vec<u8>, f: impl FnOnce(&mut Self) -> R) -> R {
        let mut w = Self {
            buf: core::mem::take(buf),
        };
        let res = f(&mut w);
        *buf = w.buf;
        res
    }

    /// Clears all written bytes while retaining allocated capacity.
    #[inline]
    pub fn clear(&mut self) {
        self.buf.clear();
    }

    /// Reserves capacity for at least `additional` more bytes.
    #[inline]
    pub fn reserve(&mut self, additional: usize) {
        self.buf.reserve(additional);
    }

    /// Returns the number of bytes written so far.
    #[inline]
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    /// Returns `true` if zero bytes have been written.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Returns the written bytes as a shared slice.
    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        &self.buf
    }

    /// Returns the written bytes as a mutable slice.
    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        &mut self.buf
    }

    /// Consumes this writer and returns the underlying `Vec<u8>`.
    #[inline]
    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    /// Writes one unsigned byte (`u8`).
    #[inline]
    pub fn write_u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    /// Writes one signed byte (`i8`).
    #[inline]
    pub fn write_i8(&mut self, v: i8) {
        self.buf.push(v as u8);
    }

    /// Writes a strict boolean byte (`0` or `1`).
    #[inline]
    pub fn write_bool(&mut self, v: bool) {
        self.buf.push(u8::from(v));
    }

    /// Writes a little-endian `u16`.
    #[inline]
    pub fn write_u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Writes a little-endian `i16`.
    #[inline]
    pub fn write_i16(&mut self, v: i16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Writes a little-endian `u32`.
    #[inline]
    pub fn write_u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Writes a little-endian `i32`.
    #[inline]
    pub fn write_i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Writes a little-endian `u64`.
    #[inline]
    pub fn write_u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Writes a little-endian `i64`.
    #[inline]
    pub fn write_i64(&mut self, v: i64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Writes an unsigned LEB128 varint-encoded `u32` (1–5 bytes).
    #[inline]
    pub fn write_var_u32(&mut self, mut v: u32) {
        loop {
            let byte = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                self.buf.push(byte);
                return;
            }
            self.buf.push(byte | 0x80);
        }
    }

    /// Writes an unsigned LEB128 varint-encoded `u64` (1–10 bytes).
    #[inline]
    pub fn write_var_u64(&mut self, mut v: u64) {
        loop {
            let byte = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                self.buf.push(byte);
                return;
            }
            self.buf.push(byte | 0x80);
        }
    }

    /// Writes a canonical little-endian `f32` (`-0.0` -> `+0.0`, NaN -> canonical quiet NaN).
    #[inline]
    pub fn write_f32(&mut self, v: f32) {
        self.buf
            .extend_from_slice(&canonical_f32_bits(v).to_le_bytes());
    }

    /// Writes a raw little-endian `f32` preserving exact IEEE-754 bit patterns.
    #[inline]
    pub fn write_f32_raw(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_bits().to_le_bytes());
    }

    /// Writes a canonical little-endian `f64` (`-0.0` -> `+0.0`, NaN -> canonical quiet NaN).
    #[inline]
    pub fn write_f64(&mut self, v: f64) {
        self.buf
            .extend_from_slice(&canonical_f64_bits(v).to_le_bytes());
    }

    /// Writes a raw little-endian `f64` preserving exact IEEE-754 bit patterns.
    #[inline]
    pub fn write_f64_raw(&mut self, v: f64) {
        self.buf.extend_from_slice(&v.to_bits().to_le_bytes());
    }

    /// Appends raw `bytes` verbatim.
    #[inline]
    pub fn write_raw(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Appends `count` zero bytes, failing gracefully if allocation would overflow.
    #[inline]
    pub fn write_zeroes(&mut self, count: usize) -> Result<(), CodecError> {
        let max = (isize::MAX as usize).saturating_sub(self.buf.len());
        if count > max || self.buf.try_reserve(count).is_err() {
            return Err(CodecError::LenOverflow { len: count, max });
        }
        self.buf.resize(self.buf.len() + count, 0);
        Ok(())
    }

    /// Overwrites an already-written 4-byte little-endian `u32` at `offset..offset + 4`.
    #[inline]
    pub fn patch_u32(&mut self, offset: usize, v: u32) -> Result<(), CodecError> {
        let end = offset.checked_add(4).ok_or(CodecError::LenOverflow {
            len: offset,
            max: self.buf.len().saturating_sub(4),
        })?;
        let Some(dst) = self.buf.get_mut(offset..end) else {
            return Err(CodecError::Truncated {
                needed: 4,
                remaining: self.buf.len().saturating_sub(offset),
            });
        };
        dst.copy_from_slice(&v.to_le_bytes());
        Ok(())
    }

    /// Writes a `u32` length prefix bounded by `u32::MAX`.
    #[inline]
    pub fn write_len(&mut self, len: usize) -> Result<(), CodecError> {
        self.write_len_max(len, u32::MAX as usize)
    }

    /// Writes a `u32` length prefix bounded by `max` (and `u32::MAX`), rejecting oversized
    /// payloads at encode time so an encoder never emits bytes its own decoder rejects.
    #[inline]
    pub fn write_len_max(&mut self, len: usize, max: usize) -> Result<(), CodecError> {
        let limit = max.min(u32::MAX as usize);
        if len > limit {
            return Err(CodecError::LenOverflow { len, max: limit });
        }
        self.write_u32(len as u32);
        Ok(())
    }

    /// Writes a `u32`-length-prefixed byte slice.
    #[inline]
    pub fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        self.write_bytes_max(bytes, u32::MAX as usize)
    }

    /// Writes a `u32`-length-prefixed byte slice bounded by `max`.
    #[inline]
    pub fn write_bytes_max(&mut self, bytes: &[u8], max: usize) -> Result<(), CodecError> {
        self.write_len_max(bytes.len(), max)?;
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    /// Writes a `u16`-length-prefixed byte slice.
    #[inline]
    pub fn write_bytes_u16(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        let raw = u16::try_from(bytes.len()).map_err(|_| CodecError::LenOverflow {
            len: bytes.len(),
            max: usize::from(u16::MAX),
        })?;
        self.write_u16(raw);
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    /// Writes a `u8`-length-prefixed byte slice.
    #[inline]
    pub fn write_bytes_u8(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        let raw = u8::try_from(bytes.len()).map_err(|_| CodecError::LenOverflow {
            len: bytes.len(),
            max: usize::from(u8::MAX),
        })?;
        self.write_u8(raw);
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    /// Writes a `u32`-length-prefixed UTF-8 string.
    #[inline]
    pub fn write_str(&mut self, s: &str) -> Result<(), CodecError> {
        self.write_bytes(s.as_bytes())
    }

    /// Writes a `u32`-length-prefixed UTF-8 string bounded by `max` bytes.
    #[inline]
    pub fn write_str_max(&mut self, s: &str, max: usize) -> Result<(), CodecError> {
        self.write_bytes_max(s.as_bytes(), max)
    }

    /// Writes a `u16`-length-prefixed UTF-8 string.
    #[inline]
    pub fn write_str_u16(&mut self, s: &str) -> Result<(), CodecError> {
        self.write_bytes_u16(s.as_bytes())
    }

    /// Writes a `u8`-length-prefixed UTF-8 string.
    #[inline]
    pub fn write_str_u8(&mut self, s: &str) -> Result<(), CodecError> {
        self.write_bytes_u8(s.as_bytes())
    }

    /// Writes an optional value tagged by a strict boolean byte (`0 = None`, `1 = Some`).
    #[inline]
    pub fn write_opt<T>(
        &mut self,
        opt: Option<T>,
        write_some: impl FnOnce(&mut Self, T) -> Result<(), CodecError>,
    ) -> Result<(), CodecError> {
        match opt {
            Some(v) => {
                self.write_bool(true);
                write_some(self, v)
            }
            None => {
                self.write_bool(false);
                Ok(())
            }
        }
    }

    /// Encodes a value implementing [`NvEncode`] into this writer.
    #[inline]
    pub fn write_value<T: NvEncode>(&mut self, value: &T) -> Result<(), CodecError> {
        value.encode(self)
    }
}
