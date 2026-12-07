//! Zero-allocation slice writer ([`SliceWriter`]) and fixed-size encoding helpers.

use crate::{ByteSink, CodecError};

/// Fallible zero-allocation helper for fixed-size wire layouts (`N` bytes exact).
#[inline]
pub fn try_write_fixed<const N: usize>(
    write: impl FnOnce(&mut SliceWriter<'_>) -> Result<(), CodecError>,
) -> Result<[u8; N], CodecError> {
    let mut out = [0u8; N];
    let mut w = SliceWriter::new(&mut out);
    write(&mut w)?;
    w.finish()?;
    Ok(out)
}

/// Zero-allocation helper for infallible fixed-size wire layouts (`N` bytes exact).
///
/// Verifies in both debug and release builds that `write` succeeds and fills all `N` bytes with
/// zero unused trailing space.
///
/// # Examples
///
/// ```rust
/// use nativeview_codec::write_fixed;
///
/// let header: [u8; 8] = write_fixed(|w| {
///     w.write_raw(b"NV02")?;
///     w.write_u32(1)
/// });
/// assert_eq!(&header[..4], b"NV02");
/// ```
#[inline]
pub fn write_fixed<const N: usize>(
    write: impl FnOnce(&mut SliceWriter<'_>) -> Result<(), CodecError>,
) -> [u8; N] {
    let mut out = [0u8; N];
    write_fixed_into(&mut out, write);
    out
}

/// Zero-allocation helper filling a caller-owned `[u8; N]` fixed-size wire buffer.
#[inline]
pub fn write_fixed_into<const N: usize>(
    dst: &mut [u8; N],
    write: impl FnOnce(&mut SliceWriter<'_>) -> Result<(), CodecError>,
) {
    let mut w = SliceWriter::new(dst);
    write(&mut w).expect("fixed-size codec layout write must fit within N bytes");
    w.finish()
        .expect("fixed-size codec layout must fill all N bytes");
}

/// Zero-allocation little-endian binary writer over a caller-owned `&mut [u8]` slice.
///
/// # Examples
///
/// ```rust
/// use nativeview_codec::SliceWriter;
///
/// let mut buf = [0u8; 6];
/// let mut w = SliceWriter::new(&mut buf);
/// w.write_u32(0x0102_0304).unwrap();
/// w.write_u16(0x0506).unwrap();
/// w.finish().unwrap();
/// assert_eq!(buf, [0x04, 0x03, 0x02, 0x01, 0x06, 0x05]);
/// ```
#[derive(Debug)]
pub struct SliceWriter<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl ByteSink for SliceWriter<'_> {
    #[inline]
    fn put_raw(&mut self, bytes: &[u8]) -> Result<(), CodecError> {
        let remaining = self.remaining();
        if bytes.len() > remaining {
            return Err(CodecError::Truncated {
                needed: bytes.len(),
                remaining,
            });
        }
        let end = self.pos + bytes.len();
        self.buf[self.pos..end].copy_from_slice(bytes);
        self.pos = end;
        Ok(())
    }

    #[inline]
    fn put_zeroes(&mut self, count: usize) -> Result<(), CodecError> {
        let remaining = self.remaining();
        if count > remaining {
            return Err(CodecError::Truncated {
                needed: count,
                remaining,
            });
        }
        let end = self.pos + count;
        self.buf[self.pos..end].fill(0);
        self.pos = end;
        Ok(())
    }
}

macro_rules! delegate_slice_sink {
    () => {
        /// Appends raw `bytes` verbatim.
        #[inline]
        pub fn write_raw(&mut self, bytes: &[u8]) -> Result<(), $crate::CodecError> {
            $crate::ByteSink::put_raw(self, bytes)
        }

        /// Appends `count` zero bytes.
        #[inline]
        pub fn write_zeroes(&mut self, count: usize) -> Result<(), $crate::CodecError> {
            $crate::ByteSink::put_zeroes(self, count)
        }

        $crate::writer::delegate_slice_sink!(
            "Writes one unsigned byte (`u8`)." => write_u8 => put_u8 : u8,
            "Writes one signed byte (`i8`)." => write_i8 => put_i8 : i8,
            "Writes a strict boolean byte (`0` or `1`)." => write_bool => put_bool : bool,
            "Writes a little-endian `u16`." => write_u16 => put_u16 : u16,
            "Writes a little-endian `i16`." => write_i16 => put_i16 : i16,
            "Writes a little-endian `u32`." => write_u32 => put_u32 : u32,
            "Writes a little-endian `i32`." => write_i32 => put_i32 : i32,
            "Writes a little-endian `u64`." => write_u64 => put_u64 : u64,
            "Writes a little-endian `i64`." => write_i64 => put_i64 : i64,
            "Writes a canonical little-endian `f32`." => write_f32 => put_f32 : f32,
            "Writes a raw IEEE-754 little-endian `f32`." => write_f32_raw => put_f32_raw : f32,
            "Writes a canonical little-endian `f64`." => write_f64 => put_f64 : f64,
            "Writes a raw IEEE-754 little-endian `f64`." => write_f64_raw => put_f64_raw : f64,
            "Writes a `u32` length prefix." => write_len => put_len : usize,
            "Writes a `u32`-length-prefixed byte slice." => write_bytes => put_bytes : &[u8],
            "Writes a `u16`-length-prefixed byte slice." => write_bytes_u16 => put_bytes_u16 : &[u8],
            "Writes a `u8`-length-prefixed byte slice." => write_bytes_u8 => put_bytes_u8 : &[u8],
            "Writes a `u32`-length-prefixed UTF-8 string." => write_str => put_str : &str,
            "Writes a `u16`-length-prefixed UTF-8 string." => write_str_u16 => put_str_u16 : &str,
            "Writes a `u8`-length-prefixed UTF-8 string." => write_str_u8 => put_str_u8 : &str,
        );

        /// Writes a `u32` length prefix bounded by `max`.
        #[inline]
        pub fn write_len_max(&mut self, len: usize, max: usize) -> Result<(), $crate::CodecError> {
            $crate::ByteSink::put_len_max(self, len, max)
        }

        /// Writes a `u32`-length-prefixed byte slice bounded by `max`.
        #[inline]
        pub fn write_bytes_max(
            &mut self,
            bytes: &[u8],
            max: usize,
        ) -> Result<(), $crate::CodecError> {
            $crate::ByteSink::put_bytes_max(self, bytes, max)
        }

        /// Writes a `u32`-length-prefixed UTF-8 string bounded by `max` bytes.
        #[inline]
        pub fn write_str_max(&mut self, s: &str, max: usize) -> Result<(), $crate::CodecError> {
            $crate::ByteSink::put_str_max(self, s, max)
        }

        /// Writes an optional value tagged by a strict boolean byte (`0 = None`, `1 = Some`).
        #[inline]
        pub fn write_opt<T>(
            &mut self,
            opt: Option<T>,
            write_some: impl FnOnce(&mut Self, T) -> Result<(), $crate::CodecError>,
        ) -> Result<(), $crate::CodecError> {
            $crate::ByteSink::put_opt(self, opt, write_some)
        }
    };
    ($($doc:literal => $write:ident => $put:ident : $ty:ty),+ $(,)?) => {
        $(
            #[doc = $doc]
            #[inline]
            pub fn $write(&mut self, v: $ty) -> Result<(), $crate::CodecError> {
                $crate::ByteSink::$put(self, v)
            }
        )+
    };
}

pub(crate) use delegate_slice_sink;

impl<'a> SliceWriter<'a> {
    /// Creates a new [`SliceWriter`] starting at offset `0` in `buf`.
    #[inline]
    pub fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    /// Returns the number of bytes written so far.
    #[inline]
    pub const fn pos(&self) -> usize {
        self.pos
    }

    /// Returns the number of remaining writable bytes in the backing slice.
    #[inline]
    pub const fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }

    /// Returns the prefix slice of bytes written so far.
    #[inline]
    pub fn written(&self) -> &[u8] {
        &self.buf[..self.pos]
    }

    /// Rewinds the write cursor back to offset `0` without reallocating or touching the backing slice.
    #[inline]
    pub fn reset(&mut self) {
        self.pos = 0;
    }

    /// Overwrites an already-written 4-byte little-endian `u32` at `offset..offset + 4`.
    #[inline]
    pub fn patch_u32(&mut self, offset: usize, v: u32) -> Result<(), CodecError> {
        let end = offset.checked_add(4).ok_or(CodecError::LenOverflow {
            len: offset,
            max: self.pos.saturating_sub(4),
        })?;
        let Some(dst) = self.buf[..self.pos].get_mut(offset..end) else {
            return Err(CodecError::Truncated {
                needed: 4,
                remaining: self.pos.saturating_sub(offset),
            });
        };
        dst.copy_from_slice(&v.to_le_bytes());
        Ok(())
    }

    delegate_slice_sink!();

    /// Verifies that the destination slice was filled completely with zero unused trailing bytes.
    #[inline]
    pub fn finish(self) -> Result<(), CodecError> {
        crate::check_no_trailing(self.remaining())
    }
}
