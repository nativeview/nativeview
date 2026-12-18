//! Strictly bounds-checked little-endian binary reader.

use crate::{canonical_f32_bits, canonical_f64_bits, CodecError, NvDecode};

/// Default maximum container nesting depth (`read_vec` / `read_opt`) guarding against
/// stack-overflow DoS on recursive `#[derive(NvCodec)]` types.
pub const DEFAULT_MAX_DEPTH: usize = 64;

/// Strictly bounds-checked little-endian binary reader.
///
/// # Examples
///
/// ```rust
/// use nativeview_codec::{ByteReader, ByteWriter};
///
/// let mut w = ByteWriter::new();
/// w.write_raw(b"NV02");
/// w.write_u16(7);
/// w.write_str("ok").unwrap();
///
/// let mut r = ByteReader::new(w.as_slice());
/// r.expect_magic(b"NV02").unwrap();
/// assert_eq!(r.read_u16().unwrap(), 7);
/// assert_eq!(r.read_str(16).unwrap(), "ok");
/// r.finish().unwrap();
/// ```
#[derive(Debug, Clone)]
pub struct ByteReader<'a> {
    data: &'a [u8],
    pos: usize,
    zero_byte_budget: usize,
    depth: usize,
    max_depth: usize,
}

impl<'a> ByteReader<'a> {
    /// Creates a new reader starting at offset `0` over `data`.
    #[inline]
    pub const fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            zero_byte_budget: data.len().saturating_add(64),
            depth: 0,
            max_depth: DEFAULT_MAX_DEPTH,
        }
    }

    /// Overrides the maximum nested container depth (default [`DEFAULT_MAX_DEPTH`] = 64).
    #[inline]
    pub const fn with_max_depth(mut self, max_depth: usize) -> Self {
        self.max_depth = max_depth;
        self
    }

    #[inline]
    fn enter_depth(&mut self) -> Result<(), CodecError> {
        if self.depth >= self.max_depth {
            return Err(CodecError::DepthExceeded {
                max: self.max_depth,
            });
        }
        self.depth += 1;
        Ok(())
    }

    /// Runs `f` with container nesting depth incremented by 1, guarding against stack-overflow DoS
    /// on recursive tagged unions and boxed payloads.
    #[inline]
    pub fn with_depth<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, CodecError>,
    ) -> Result<T, CodecError> {
        self.enter_depth()?;
        let res = f(self);
        self.depth -= 1;
        res
    }

    /// Returns the current byte offset into the input slice.
    #[inline]
    pub const fn pos(&self) -> usize {
        self.pos
    }

    /// Returns the number of unread bytes remaining.
    #[inline]
    pub const fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    /// Returns the unread tail slice without advancing the cursor.
    #[inline]
    pub fn remaining_slice(&self) -> &'a [u8] {
        &self.data[self.pos..]
    }

    /// Verifies that at least `needed` unread bytes remain, else returns [`CodecError::Truncated`].
    #[inline]
    pub fn ensure_remaining(&self, needed: usize) -> Result<(), CodecError> {
        let remaining = self.remaining();
        if needed > remaining {
            Err(CodecError::Truncated { needed, remaining })
        } else {
            Ok(())
        }
    }

    /// Reads and borrows exactly `len` bytes, advancing the cursor.
    #[inline]
    pub fn read_exact(&mut self, len: usize) -> Result<&'a [u8], CodecError> {
        self.ensure_remaining(len)?;
        let start = self.pos;
        self.pos = start + len;
        Ok(&self.data[start..self.pos])
    }

    /// Reads a fixed-size `[u8; N]` byte array, advancing the cursor.
    #[inline]
    pub fn read_array<const N: usize>(&mut self) -> Result<[u8; N], CodecError> {
        let slice = self.read_exact(N)?;
        let mut out = [0u8; N];
        out.copy_from_slice(slice);
        Ok(out)
    }

    /// Advances past `len` bytes without inspecting them (`Truncated` if fewer remain).
    #[inline]
    pub fn skip(&mut self, len: usize) -> Result<(), CodecError> {
        self.read_exact(len).map(|_| ())
    }

    /// Reads `N` bytes and verifies they match `magic`, else returns [`CodecError::BadMagic`].
    #[inline]
    pub fn expect_magic<const N: usize>(&mut self, magic: &[u8; N]) -> Result<(), CodecError> {
        let got = self.read_exact(N)?;
        if got == magic {
            Ok(())
        } else {
            Err(CodecError::BadMagic)
        }
    }

    /// Reads `len` reserved/padding bytes and verifies every byte is `0`.
    #[inline]
    pub fn expect_zero(&mut self, len: usize) -> Result<(), CodecError> {
        let slice = self.read_exact(len)?;
        for &b in slice {
            if b != 0 {
                return Err(CodecError::NonZeroReserved(u64::from(b)));
            }
        }
        Ok(())
    }

    /// Reads one unsigned byte (`u8`).
    #[inline]
    pub fn read_u8(&mut self) -> Result<u8, CodecError> {
        Ok(self.read_exact(1)?[0])
    }

    /// Reads one signed byte (`i8`).
    #[inline]
    pub fn read_i8(&mut self) -> Result<i8, CodecError> {
        Ok(self.read_u8()? as i8)
    }

    /// Reads a strict boolean (`0 => false`, `1 => true`; any other byte returns `BadBool`).
    #[inline]
    pub fn read_bool(&mut self) -> Result<bool, CodecError> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(CodecError::BadBool(other)),
        }
    }

    /// Reads a little-endian `u16`.
    #[inline]
    pub fn read_u16(&mut self) -> Result<u16, CodecError> {
        Ok(u16::from_le_bytes(self.read_array::<2>()?))
    }

    /// Reads a little-endian `i16`.
    #[inline]
    pub fn read_i16(&mut self) -> Result<i16, CodecError> {
        Ok(i16::from_le_bytes(self.read_array::<2>()?))
    }

    /// Reads a little-endian 24-bit unsigned integer (e.g. WebP `VP8X` canvas dimensions).
    #[inline]
    pub fn read_u24(&mut self) -> Result<u32, CodecError> {
        let [b0, b1, b2] = self.read_array::<3>()?;
        Ok(u32::from_le_bytes([b0, b1, b2, 0]))
    }

    /// Reads a little-endian `u32`.
    #[inline]
    pub fn read_u32(&mut self) -> Result<u32, CodecError> {
        Ok(u32::from_le_bytes(self.read_array::<4>()?))
    }

    /// Reads a little-endian `i32`.
    #[inline]
    pub fn read_i32(&mut self) -> Result<i32, CodecError> {
        Ok(i32::from_le_bytes(self.read_array::<4>()?))
    }

    /// Reads a little-endian `u64`.
    #[inline]
    pub fn read_u64(&mut self) -> Result<u64, CodecError> {
        Ok(u64::from_le_bytes(self.read_array::<8>()?))
    }

    /// Reads a little-endian `i64`.
    #[inline]
    pub fn read_i64(&mut self) -> Result<i64, CodecError> {
        Ok(i64::from_le_bytes(self.read_array::<8>()?))
    }

    /// Reads an unsigned LEB128 varint-encoded `u32` (1–5 bytes), rejecting overflows.
    #[inline]
    pub fn read_var_u32(&mut self) -> Result<u32, CodecError> {
        let mut out = 0u32;
        let mut shift = 0u32;
        loop {
            let b = self.read_u8()?;
            if shift == 28 && b >= 0x10 {
                return Err(CodecError::LenOverflow {
                    len: u32::MAX as usize,
                    max: u32::MAX as usize,
                });
            }
            out |= u32::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Ok(out);
            }
            shift += 7;
        }
    }

    /// Reads an unsigned LEB128 varint-encoded `u64` (1–10 bytes), rejecting overflows.
    #[inline]
    pub fn read_var_u64(&mut self) -> Result<u64, CodecError> {
        let mut out = 0u64;
        let mut shift = 0u32;
        loop {
            let b = self.read_u8()?;
            if shift == 63 && b >= 0x02 {
                return Err(CodecError::LenOverflow {
                    len: usize::MAX,
                    max: usize::MAX,
                });
            }
            out |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Ok(out);
            }
            shift += 7;
        }
    }

    /// Reads a canonical little-endian `f32` (`-0.0` -> `+0.0`, NaN -> canonical quiet NaN).
    #[inline]
    pub fn read_f32(&mut self) -> Result<f32, CodecError> {
        let v = f32::from_le_bytes(self.read_array::<4>()?);
        Ok(f32::from_bits(canonical_f32_bits(v)))
    }

    /// Reads a raw little-endian `f32` preserving exact IEEE-754 bit patterns.
    #[inline]
    pub fn read_f32_raw(&mut self) -> Result<f32, CodecError> {
        Ok(f32::from_le_bytes(self.read_array::<4>()?))
    }

    /// Reads a canonical little-endian `f64` (`-0.0` -> `+0.0`, NaN -> canonical quiet NaN).
    #[inline]
    pub fn read_f64(&mut self) -> Result<f64, CodecError> {
        let v = f64::from_le_bytes(self.read_array::<8>()?);
        Ok(f64::from_bits(canonical_f64_bits(v)))
    }

    /// Reads a raw little-endian `f64` preserving exact IEEE-754 bit patterns.
    #[inline]
    pub fn read_f64_raw(&mut self) -> Result<f64, CodecError> {
        Ok(f64::from_le_bytes(self.read_array::<8>()?))
    }

    /// Appends `count` raw little-endian `u32` words to `out` with one bounds check and one
    /// reservation (`Truncated` before any allocation if fewer than `count * 4` bytes remain).
    pub fn read_u32_words_into(&mut self, count: usize, out: &mut Vec<u32>) -> Result<(), CodecError> {
        let byte_len = count.checked_mul(4).ok_or(CodecError::LenOverflow {
            len: count,
            max: usize::MAX / 4,
        })?;
        let bytes = self.read_exact(byte_len)?;
        out.reserve(count);
        out.extend(bytes.as_chunks::<4>().0.iter().map(|&w| u32::from_le_bytes(w)));
        Ok(())
    }

    /// Reads a `u32` sequence length bounded by `max` AND guaranteed to fit `min_elem_bytes`
    /// within the remaining slice (prevents OOM pre-allocation on malicious buffers).
    #[inline]
    pub fn read_len(&mut self, max: usize, min_elem_bytes: usize) -> Result<usize, CodecError> {
        let len = self.read_u32()? as usize;
        if len > max {
            return Err(CodecError::LenOverflow { len, max });
        }
        if let Some(max_possible) = self.remaining().checked_div(min_elem_bytes)
            && len > max_possible
        {
            return Err(CodecError::Truncated {
                needed: len.saturating_mul(min_elem_bytes),
                remaining: self.remaining(),
            });
        }
        Ok(len)
    }

    /// Reads a `u32`-length-prefixed byte slice bounded by `max`.
    #[inline]
    pub fn read_bytes(&mut self, max: usize) -> Result<&'a [u8], CodecError> {
        let len = self.read_u32()? as usize;
        if len > max {
            return Err(CodecError::LenOverflow { len, max });
        }
        self.read_exact(len)
    }

    /// Reads a `u16`-length-prefixed byte slice bounded by `max`.
    #[inline]
    pub fn read_bytes_u16(&mut self, max: usize) -> Result<&'a [u8], CodecError> {
        let len = usize::from(self.read_u16()?);
        if len > max {
            return Err(CodecError::LenOverflow { len, max });
        }
        self.read_exact(len)
    }

    /// Reads a `u8`-length-prefixed byte slice bounded by `max`.
    #[inline]
    pub fn read_bytes_u8(&mut self, max: usize) -> Result<&'a [u8], CodecError> {
        let len = usize::from(self.read_u8()?);
        if len > max {
            return Err(CodecError::LenOverflow { len, max });
        }
        self.read_exact(len)
    }

    /// Reads a `u32`-length-prefixed UTF-8 string slice bounded by `max`.
    #[inline]
    pub fn read_str(&mut self, max: usize) -> Result<&'a str, CodecError> {
        let bytes = self.read_bytes(max)?;
        core::str::from_utf8(bytes).map_err(|_| CodecError::InvalidUtf8)
    }

    /// Reads a `u16`-length-prefixed UTF-8 string slice bounded by `max`.
    #[inline]
    pub fn read_str_u16(&mut self, max: usize) -> Result<&'a str, CodecError> {
        let bytes = self.read_bytes_u16(max)?;
        core::str::from_utf8(bytes).map_err(|_| CodecError::InvalidUtf8)
    }

    /// Reads a `u8`-length-prefixed UTF-8 string slice bounded by `max`.
    #[inline]
    pub fn read_str_u8(&mut self, max: usize) -> Result<&'a str, CodecError> {
        let bytes = self.read_bytes_u8(max)?;
        core::str::from_utf8(bytes).map_err(|_| CodecError::InvalidUtf8)
    }

    /// Reads a `u32`-length-prefixed owned `String` bounded by `max`.
    #[inline]
    pub fn read_string(&mut self, max: usize) -> Result<String, CodecError> {
        Ok(self.read_str(max)?.to_owned())
    }

    /// Reads a `u32`-length-prefixed vector bounded by `max` elements and `min_elem_bytes` per item.
    ///
    /// When `min_elem_bytes == 0`, no upfront capacity is allocated (so lying lengths fail with 0
    /// heap allocations) and zero-byte-progress items are bounded to `O(input_len)` across the
    /// reader's lifetime to prevent `Vec<Vec<()>>` CPU-amplification DoS attacks.
    pub fn read_vec<T>(
        &mut self,
        max: usize,
        min_elem_bytes: usize,
        mut decode_item: impl FnMut(&mut Self) -> Result<T, CodecError>,
    ) -> Result<Vec<T>, CodecError> {
        self.enter_depth()?;
        let res = (|| {
            let count = self.read_len(max, min_elem_bytes)?;
            if min_elem_bytes > 0 {
                let mut out = Vec::with_capacity(count);
                for _ in 0..count {
                    out.push(decode_item(self)?);
                }
                return Ok(out);
            }
            let mut out = Vec::new();
            for i in 0..count {
                let before = self.pos;
                let item = decode_item(self)?;
                if self.pos == before {
                    let remaining_items = count - i;
                    if remaining_items > self.zero_byte_budget {
                        return Err(CodecError::LenOverflow {
                            len: count,
                            max: self.zero_byte_budget,
                        });
                    }
                    self.zero_byte_budget -= 1;
                }
                out.push(item);
            }
            Ok(out)
        })();
        self.depth -= 1;
        res
    }

    /// Reads an optional value tagged by a strict boolean byte (`0 = None`, `1 = Some(T)`).
    #[inline]
    pub fn read_opt<T>(
        &mut self,
        decode_some: impl FnOnce(&mut Self) -> Result<T, CodecError>,
    ) -> Result<Option<T>, CodecError> {
        if self.read_bool()? {
            self.enter_depth()?;
            let res = decode_some(self);
            self.depth -= 1;
            Ok(Some(res?))
        } else {
            Ok(None)
        }
    }

    /// Decodes a value implementing [`NvDecode`].
    #[inline]
    pub fn read_value<T: NvDecode>(&mut self) -> Result<T, CodecError> {
        T::decode(self)
    }

    /// Asserts that no trailing unread bytes remain.
    #[inline]
    pub fn finish(self) -> Result<(), CodecError> {
        crate::check_no_trailing(self.remaining())
    }
}
