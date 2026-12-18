//! Tier-2 little-endian binary serialization traits ([`NvEncode`], [`NvDecode`]) and standard
//! implementations across primitives, slices, arrays, strings, options, and vectors.

use crate::{
    ByteBuf, ByteReader, ByteSink, ByteWriter, CodecError, DEFAULT_MAX_BYTES, DEFAULT_MAX_ITEMS,
};

/// Trait for Tier-2 little-endian binary serialization into any [`ByteSink`].
///
/// # Examples
///
/// ```rust
/// use nativeview_codec::{NvDecode, NvEncode};
///
/// let bytes = (42u32, String::from("hi")).encode_to_vec().unwrap();
/// let decoded = <(u32, String)>::decode_exact(&bytes).unwrap();
/// assert_eq!(decoded, (42, String::from("hi")));
/// ```
pub trait NvEncode {
    /// Encodes `self` into the little-endian sink `w`.
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError>;

    #[doc(hidden)]
    #[inline]
    fn encode_slice<W: ByteSink + ?Sized>(slice: &[Self], w: &mut W) -> Result<(), CodecError>
    where
        Self: Sized,
    {
        w.put_len_max(slice.len(), DEFAULT_MAX_ITEMS)?;
        for item in slice {
            item.encode(w)?;
        }
        Ok(())
    }

    #[doc(hidden)]
    #[inline]
    fn encode_array<W: ByteSink + ?Sized, const N: usize>(
        arr: &[Self; N],
        w: &mut W,
    ) -> Result<(), CodecError>
    where
        Self: Sized,
    {
        for item in arr {
            item.encode(w)?;
        }
        Ok(())
    }

    /// Convenience helper encoding `self` into a newly allocated `Vec<u8>`.
    #[inline]
    fn encode_to_vec(&self) -> Result<Vec<u8>, CodecError> {
        let mut w = ByteWriter::new();
        self.encode(&mut w)?;
        Ok(w.into_bytes())
    }
}

/// Trait for Tier-2 little-endian binary deserialization from a [`ByteReader`].
pub trait NvDecode: Sized {
    /// Conservative minimum encoded byte size used to bound vector pre-allocation.
    const MIN_ENCODED_BYTES: usize;

    /// Decodes a value of type `Self` from `r`.
    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError>;

    #[doc(hidden)]
    #[inline]
    fn decode_vec(r: &mut ByteReader<'_>) -> Result<Vec<Self>, CodecError> {
        r.read_vec(DEFAULT_MAX_ITEMS, Self::MIN_ENCODED_BYTES, Self::decode)
    }

    #[doc(hidden)]
    #[inline]
    fn decode_array<const N: usize>(r: &mut ByteReader<'_>) -> Result<[Self; N], CodecError> {
        r.ensure_remaining(N.saturating_mul(Self::MIN_ENCODED_BYTES))?;
        let mut err = None;
        let arr: [Option<Self>; N] = core::array::from_fn(|_| {
            if err.is_some() {
                return None;
            }
            match Self::decode(r) {
                Ok(v) => Some(v),
                Err(e) => {
                    err = Some(e);
                    None
                }
            }
        });
        if let Some(e) = err {
            return Err(e);
        }
        Ok(arr.map(|slot| slot.expect("every array element decoded without error")))
    }

    /// Decodes `Self` from `bytes` and verifies that zero trailing bytes remain.
    #[inline]
    fn decode_exact(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = ByteReader::new(bytes);
        let value = Self::decode(&mut r)?;
        r.finish()?;
        Ok(value)
    }
}

impl<T: NvEncode + ?Sized> NvEncode for &T {
    #[inline]
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        (**self).encode(w)
    }
}

impl<T: NvEncode + ?Sized> NvEncode for Box<T> {
    #[inline]
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        (**self).encode(w)
    }
}

impl<T: NvDecode> NvDecode for Box<T> {
    // Conservative 0 avoids rustc recursive associated-const cycles on `enum Expr { Neg(Box<Expr>) }`.
    const MIN_ENCODED_BYTES: usize = 0;

    #[inline]
    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        r.with_depth(|r| T::decode(r).map(Box::new))
    }
}

impl NvEncode for () {
    #[inline]
    fn encode<W: ByteSink + ?Sized>(&self, _w: &mut W) -> Result<(), CodecError> {
        Ok(())
    }
}

impl NvDecode for () {
    const MIN_ENCODED_BYTES: usize = 0;

    #[inline]
    fn decode(_r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(())
    }

    #[inline]
    fn decode_array<const N: usize>(_r: &mut ByteReader<'_>) -> Result<[Self; N], CodecError> {
        Ok([(); N])
    }
}

impl NvEncode for bool {
    #[inline]
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        w.put_bool(*self)
    }
}

impl NvDecode for bool {
    const MIN_ENCODED_BYTES: usize = 1;

    #[inline]
    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        r.read_bool()
    }

    #[inline]
    fn decode_array<const N: usize>(r: &mut ByteReader<'_>) -> Result<[Self; N], CodecError> {
        r.ensure_remaining(N)?;
        let mut out = [false; N];
        for slot in &mut out {
            *slot = r.read_bool()?;
        }
        Ok(out)
    }
}

impl NvEncode for u8 {
    #[inline]
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        w.put_u8(*self)
    }

    #[inline]
    fn encode_slice<W: ByteSink + ?Sized>(slice: &[Self], w: &mut W) -> Result<(), CodecError> {
        w.put_bytes_max(slice, DEFAULT_MAX_BYTES)
    }

    #[inline]
    fn encode_array<W: ByteSink + ?Sized, const N: usize>(
        arr: &[Self; N],
        w: &mut W,
    ) -> Result<(), CodecError> {
        w.put_raw(arr)
    }
}

impl NvDecode for u8 {
    const MIN_ENCODED_BYTES: usize = 1;

    #[inline]
    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        r.read_u8()
    }

    #[inline]
    fn decode_vec(r: &mut ByteReader<'_>) -> Result<Vec<Self>, CodecError> {
        Ok(r.read_bytes(DEFAULT_MAX_BYTES)?.to_vec())
    }

    #[inline]
    fn decode_array<const N: usize>(r: &mut ByteReader<'_>) -> Result<[Self; N], CodecError> {
        r.read_array::<N>()
    }
}

macro_rules! impl_prim_codec {
    ($($ty:ty => ($read:ident, $put:ident, $size:expr, $zero:expr)),+ $(,)?) => {
        $(
            impl NvEncode for $ty {
                #[inline]
                fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
                    w.$put(*self)
                }
            }

            impl NvDecode for $ty {
                const MIN_ENCODED_BYTES: usize = $size;

                #[inline]
                fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
                    r.$read()
                }

                #[inline]
                fn decode_array<const N: usize>(
                    r: &mut ByteReader<'_>,
                ) -> Result<[Self; N], CodecError> {
                    r.ensure_remaining(N.saturating_mul($size))?;
                    let mut out = [$zero; N];
                    for slot in &mut out {
                        *slot = r.$read()?;
                    }
                    Ok(out)
                }
            }
        )+
    };
}

impl_prim_codec!(
    i8 => (read_i8, put_i8, 1, 0),
    u16 => (read_u16, put_u16, 2, 0),
    i16 => (read_i16, put_i16, 2, 0),
    u32 => (read_u32, put_u32, 4, 0),
    i32 => (read_i32, put_i32, 4, 0),
    u64 => (read_u64, put_u64, 8, 0),
    i64 => (read_i64, put_i64, 8, 0),
    f32 => (read_f32, put_f32, 4, 0.0),
    f64 => (read_f64, put_f64, 8, 0.0),
);

impl NvEncode for usize {
    #[inline]
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        w.put_u64(*self as u64)
    }
}

impl NvDecode for usize {
    const MIN_ENCODED_BYTES: usize = 8;

    #[inline]
    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        usize::try_from(r.read_u64()?).map_err(|_| CodecError::LenOverflow {
            len: usize::MAX,
            max: usize::MAX,
        })
    }

    #[inline]
    fn decode_array<const N: usize>(r: &mut ByteReader<'_>) -> Result<[Self; N], CodecError> {
        r.ensure_remaining(N.saturating_mul(8))?;
        let mut out = [0usize; N];
        for slot in &mut out {
            *slot = Self::decode(r)?;
        }
        Ok(out)
    }
}

impl<T: NvEncode, const N: usize> NvEncode for [T; N] {
    #[inline]
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        T::encode_array(self, w)
    }
}

impl<T: NvDecode, const N: usize> NvDecode for [T; N] {
    const MIN_ENCODED_BYTES: usize = N.saturating_mul(T::MIN_ENCODED_BYTES);

    #[inline]
    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        T::decode_array(r)
    }
}

impl NvEncode for ByteBuf {
    #[inline]
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        w.put_bytes_max(&self.0, DEFAULT_MAX_BYTES)
    }
}

impl NvDecode for ByteBuf {
    const MIN_ENCODED_BYTES: usize = 4;

    #[inline]
    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self(r.read_bytes(DEFAULT_MAX_BYTES)?.to_vec()))
    }
}

impl NvEncode for str {
    #[inline]
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        w.put_str_max(self, DEFAULT_MAX_BYTES)
    }
}

impl NvEncode for String {
    #[inline]
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        w.put_str_max(self, DEFAULT_MAX_BYTES)
    }
}

impl NvDecode for String {
    const MIN_ENCODED_BYTES: usize = 4;

    #[inline]
    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        r.read_string(DEFAULT_MAX_BYTES)
    }
}

impl<T: NvEncode> NvEncode for Option<T> {
    #[inline]
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        match self {
            Some(v) => {
                w.put_bool(true)?;
                v.encode(w)
            }
            None => w.put_bool(false),
        }
    }
}

impl<T: NvDecode> NvDecode for Option<T> {
    const MIN_ENCODED_BYTES: usize = 1;

    #[inline]
    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        r.read_opt(T::decode)
    }
}

impl<T: NvEncode> NvEncode for [T] {
    #[inline]
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        T::encode_slice(self, w)
    }
}

impl<T: NvEncode> NvEncode for Vec<T> {
    #[inline]
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        self.as_slice().encode(w)
    }
}

impl<T: NvDecode> NvDecode for Vec<T> {
    const MIN_ENCODED_BYTES: usize = 4;

    #[inline]
    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        T::decode_vec(r)
    }
}

impl<A: NvEncode, B: NvEncode> NvEncode for (A, B) {
    #[inline]
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        self.0.encode(w)?;
        self.1.encode(w)
    }
}

impl<A: NvDecode, B: NvDecode> NvDecode for (A, B) {
    const MIN_ENCODED_BYTES: usize = A::MIN_ENCODED_BYTES + B::MIN_ENCODED_BYTES;

    #[inline]
    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok((A::decode(r)?, B::decode(r)?))
    }
}
