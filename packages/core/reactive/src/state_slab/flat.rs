//! Core `FlatState` / `FlatStateOwned` traits and built-in codecs for primitives, `String`
//! (`FlatStr`), `Option<T>`, and tuples `(A, B)` / `(A, B, C)`.

use nativeview_abi::xxh64;
use nativeview_store::{read_str_words, validate_str_words, write_str_words};

/// Maximum byte length allowed for nested strings inside word-encoded `Option`/`Vec`/tuples.
const MAX_NESTED_STR_BYTES: usize = 64 * 1024 * 1024;

/// Borrowed slice into a `StateSlab` slot's backing storage.
#[derive(Clone, Copy, Debug)]
pub enum SlabData<'a> {
    /// Little-endian `u32` word slice from the slab's word pool.
    Words(&'a [u32]),
    /// Raw UTF-8/binary byte slice from the slab's byte pool.
    Bytes(&'a [u8]),
}

impl<'a> SlabData<'a> {
    /// Returns the borrowed word slice if this slot uses word storage.
    #[inline(always)]
    pub fn as_words(self) -> Option<&'a [u32]> {
        match self {
            Self::Words(w) => Some(w),
            Self::Bytes(_) => None,
        }
    }

    /// Returns the borrowed byte slice if this slot uses byte storage.
    #[inline(always)]
    pub fn as_bytes(self) -> Option<&'a [u8]> {
        match self {
            Self::Bytes(b) => Some(b),
            Self::Words(_) => None,
        }
    }
}

/// Deterministic `const fn` tag mixer built strictly on `xxh64`.
#[inline]
pub const fn combine_type_tag(domain: &[u8], a: u64, b: u64, c: u64) -> u64 {
    let d = xxh64(domain, 0);
    let mut buf = [0u8; 32];
    let d_b = d.to_le_bytes();
    let a_b = a.to_le_bytes();
    let b_b = b.to_le_bytes();
    let c_b = c.to_le_bytes();
    let mut i = 0;
    while i < 8 {
        buf[i] = d_b[i];
        buf[8 + i] = a_b[i];
        buf[16 + i] = b_b[i];
        buf[24 + i] = c_b[i];
        i += 1;
    }
    xxh64(&buf, 0)
}

/// A value whose live representation lives directly inside [`crate::StateSlab`]'s contiguous
/// pointer-free little-endian `SpanPool<u32>` or `SpanPool<u8>`.
pub trait FlatState: Sized + 'static {
    /// Compile-time deterministic `XXH64` schema hash rejecting mismatched snapshot layouts.
    const TYPE_TAG: u64;
    /// Set to `true` when this type stores its top-level payload in the byte pool (e.g. `String`).
    const USES_BYTE_SLAB: bool = false;
    /// Fixed word width for zero-directory fast-path encoding (`None` for variable-width types).
    const FIXED_WORDS: Option<usize> = None;

    /// Zero-copy borrowed view projected directly from slab words or bytes.
    type View<'a>;

    /// Encodes `self` into the slab's word or byte scratch buffer.
    fn write_to_slab(&self, words_out: &mut Vec<u32>, bytes_out: &mut Vec<u8>);
    /// Validates raw slab storage before projecting [`Self::View`] or materializing an owned value.
    #[inline]
    fn validate_slab_bytes(data: SlabData<'_>) -> bool {
        match data {
            SlabData::Words(w) => Self::validate_words(w) == Some(w.len()),
            SlabData::Bytes(_) => false,
        }
    }
    /// Projects a zero-copy [`Self::View`] from previously validated [`SlabData`].
    fn view_from_slab<'a>(data: SlabData<'a>) -> Self::View<'a>;

    /// Encodes `self` as little-endian `u32` words for nested composition inside structs/vecs/enums.
    fn encode_words(&self, out: &mut Vec<u32>);
    /// Validates a nested word slice, returning the exact number of `u32` words consumed.
    fn validate_words(words: &[u32]) -> Option<usize>;
    /// Projects a zero-copy [`Self::View`] and consumed word count from validated `words`.
    fn view_from_words<'a>(words: &'a [u32]) -> (Self::View<'a>, usize);
}

/// Extension of [`FlatState`] for types that can also be materialized into owned Rust values.
pub trait FlatStateOwned: FlatState {
    /// Materializes an owned `Self` from previously validated [`SlabData`].
    fn from_slab(data: SlabData<'_>) -> Self;
    /// Decodes an owned `Self` and consumed word count from a nested `u32` word slice.
    fn decode_words(words: &[u32]) -> Option<(Self, usize)>;
}

/// Ergonomic alias for flat UTF-8 string signals stored directly in `StateSlab`'s `SpanPool<u8>`.
pub type FlatStr = String;

/// Ergonomic alias for flat vector signals stored directly in `StateSlab`'s `SpanPool<u32>`.
pub type FlatVec<T> = Vec<T>;

// ---------------------------------------------------------------------------
// Primitives
// ---------------------------------------------------------------------------

impl FlatState for () {
    const TYPE_TAG: u64 = xxh64(b"nv.flat.unit", 0);
    const FIXED_WORDS: Option<usize> = Some(0);
    type View<'a> = ();

    #[inline]
    fn write_to_slab(&self, _words_out: &mut Vec<u32>, _bytes_out: &mut Vec<u8>) {}
    #[inline]
    fn validate_slab_bytes(data: SlabData<'_>) -> bool {
        matches!(data, SlabData::Words([]))
    }
    #[inline]
    fn view_from_slab<'a>(_data: SlabData<'a>) -> Self::View<'a> {}
    #[inline]
    fn encode_words(&self, _out: &mut Vec<u32>) {}
    #[inline]
    fn validate_words(_words: &[u32]) -> Option<usize> {
        Some(0)
    }
    #[inline]
    fn view_from_words<'a>(_words: &'a [u32]) -> (Self::View<'a>, usize) {
        ((), 0)
    }
}

impl FlatStateOwned for () {
    #[inline]
    fn from_slab(_data: SlabData<'_>) -> Self {}
    #[inline]
    fn decode_words(_words: &[u32]) -> Option<(Self, usize)> {
        Some(((), 0))
    }
}

macro_rules! impl_single_word_flat {
    ($ty:ty, $tag:literal, $to_word:expr, $validate:expr, $from_word:expr) => {
        impl FlatState for $ty {
            const TYPE_TAG: u64 = xxh64($tag, 0);
            const FIXED_WORDS: Option<usize> = Some(1);
            type View<'a> = $ty;

            #[inline]
            fn write_to_slab(&self, words_out: &mut Vec<u32>, _bytes_out: &mut Vec<u8>) {
                words_out.push(($to_word)(*self));
            }
            #[inline]
            fn validate_slab_bytes(data: SlabData<'_>) -> bool {
                match data {
                    SlabData::Words([w]) => ($validate)(*w),
                    _ => false,
                }
            }
            #[inline]
            fn view_from_slab<'a>(data: SlabData<'a>) -> Self::View<'a> {
                match data {
                    SlabData::Words([w, ..]) => ($from_word)(*w),
                    _ => ($from_word)(0),
                }
            }
            #[inline]
            fn encode_words(&self, out: &mut Vec<u32>) {
                out.push(($to_word)(*self));
            }
            #[inline]
            fn validate_words(words: &[u32]) -> Option<usize> {
                let &w = words.first()?;
                ($validate)(w).then_some(1)
            }
            #[inline]
            fn view_from_words<'a>(words: &'a [u32]) -> (Self::View<'a>, usize) {
                let w = words.first().copied().unwrap_or(0);
                (($from_word)(w), 1)
            }
        }

        impl FlatStateOwned for $ty {
            #[inline]
            fn from_slab(data: SlabData<'_>) -> Self {
                Self::view_from_slab(data)
            }
            #[inline]
            fn decode_words(words: &[u32]) -> Option<(Self, usize)> {
                let &w = words.first()?;
                if !($validate)(w) {
                    return None;
                }
                Some((($from_word)(w), 1))
            }
        }
    };
}

impl_single_word_flat!(bool, b"nv.flat.bool", |v: bool| u32::from(v), |w: u32| w <= 1, |w: u32| w != 0);
impl_single_word_flat!(u8, b"nv.flat.u8", |v: u8| u32::from(v), |w: u32| w <= u32::from(u8::MAX), |w: u32| w as u8);
impl_single_word_flat!(u16, b"nv.flat.u16", |v: u16| u32::from(v), |w: u32| w <= u32::from(u16::MAX), |w: u32| w as u16);
impl_single_word_flat!(u32, b"nv.flat.u32", |v: u32| v, |_w: u32| true, |w: u32| w);
impl_single_word_flat!(i8, b"nv.flat.i8", |v: i8| (v as i32) as u32, |w: u32| i8::try_from(w as i32).is_ok(), |w: u32| (w as i32) as i8);
impl_single_word_flat!(i16, b"nv.flat.i16", |v: i16| (v as i32) as u32, |w: u32| i16::try_from(w as i32).is_ok(), |w: u32| (w as i32) as i16);
impl_single_word_flat!(i32, b"nv.flat.i32", |v: i32| v as u32, |_w: u32| true, |w: u32| w as i32);
impl_single_word_flat!(f32, b"nv.flat.f32", |v: f32| v.to_bits(), |_w: u32| true, f32::from_bits);
impl_single_word_flat!(
    char,
    b"nv.flat.char",
    |v: char| v as u32,
    |w: u32| char::from_u32(w).is_some(),
    |w: u32| char::from_u32(w).unwrap_or('\0')
);

macro_rules! impl_two_word_flat {
    ($ty:ty, $tag:literal, $to_u64:expr, $from_u64:expr) => {
        impl FlatState for $ty {
            const TYPE_TAG: u64 = xxh64($tag, 0);
            const FIXED_WORDS: Option<usize> = Some(2);
            type View<'a> = $ty;

            #[inline]
            fn write_to_slab(&self, words_out: &mut Vec<u32>, _bytes_out: &mut Vec<u8>) {
                let bits: u64 = ($to_u64)(*self);
                words_out.push(bits as u32);
                words_out.push((bits >> 32) as u32);
            }
            #[inline]
            fn validate_slab_bytes(data: SlabData<'_>) -> bool {
                matches!(data, SlabData::Words([_, _]))
            }
            #[inline]
            fn view_from_slab<'a>(data: SlabData<'a>) -> Self::View<'a> {
                match data {
                    SlabData::Words([lo, hi, ..]) => {
                        ($from_u64)(u64::from(*lo) | (u64::from(*hi) << 32))
                    }
                    _ => ($from_u64)(0),
                }
            }
            #[inline]
            fn encode_words(&self, out: &mut Vec<u32>) {
                let bits: u64 = ($to_u64)(*self);
                out.push(bits as u32);
                out.push((bits >> 32) as u32);
            }
            #[inline]
            fn validate_words(words: &[u32]) -> Option<usize> {
                (words.len() >= 2).then_some(2)
            }
            #[inline]
            fn view_from_words<'a>(words: &'a [u32]) -> (Self::View<'a>, usize) {
                let lo = words.first().copied().unwrap_or(0);
                let hi = words.get(1).copied().unwrap_or(0);
                (($from_u64)(u64::from(lo) | (u64::from(hi) << 32)), 2)
            }
        }

        impl FlatStateOwned for $ty {
            #[inline]
            fn from_slab(data: SlabData<'_>) -> Self {
                Self::view_from_slab(data)
            }
            #[inline]
            fn decode_words(words: &[u32]) -> Option<(Self, usize)> {
                if words.len() < 2 {
                    return None;
                }
                let bits = u64::from(words[0]) | (u64::from(words[1]) << 32);
                Some((($from_u64)(bits), 2))
            }
        }
    };
}

impl_two_word_flat!(u64, b"nv.flat.u64", |v: u64| v, |b: u64| b);
impl_two_word_flat!(i64, b"nv.flat.i64", |v: i64| v as u64, |b: u64| b as i64);
impl_two_word_flat!(f64, b"nv.flat.f64", f64::to_bits, f64::from_bits);

// ---------------------------------------------------------------------------
// String / FlatStr
// ---------------------------------------------------------------------------

impl FlatState for String {
    const TYPE_TAG: u64 = xxh64(b"nv.flat.string", 0);
    const USES_BYTE_SLAB: bool = true;
    const FIXED_WORDS: Option<usize> = None;
    type View<'a> = &'a str;

    #[inline]
    fn write_to_slab(&self, _words_out: &mut Vec<u32>, bytes_out: &mut Vec<u8>) {
        bytes_out.extend_from_slice(self.as_bytes());
    }
    #[inline]
    fn validate_slab_bytes(data: SlabData<'_>) -> bool {
        match data {
            SlabData::Bytes(b) => core::str::from_utf8(b).is_ok(),
            SlabData::Words(_) => false,
        }
    }
    #[inline]
    fn view_from_slab<'a>(data: SlabData<'a>) -> Self::View<'a> {
        match data {
            SlabData::Bytes(b) => core::str::from_utf8(b).unwrap_or(""),
            SlabData::Words(_) => "",
        }
    }
    #[inline]
    fn encode_words(&self, out: &mut Vec<u32>) {
        let start = out.len();
        let ok = write_str_words(out, self.as_str(), MAX_NESTED_STR_BYTES);
        if !ok {
            out.truncate(start);
        }
        assert!(
            ok,
            "String::encode_words failed: length {} exceeds MAX_NESTED_STR_BYTES ({MAX_NESTED_STR_BYTES})",
            self.len()
        );
    }
    #[inline]
    fn validate_words(words: &[u32]) -> Option<usize> {
        let mut cursor = 0usize;
        validate_str_words(words, &mut cursor, MAX_NESTED_STR_BYTES).then_some(cursor)
    }
    #[inline]
    fn view_from_words<'a>(words: &'a [u32]) -> (Self::View<'a>, usize) {
        let mut cursor = 0usize;
        let s = read_str_words(words, &mut cursor).unwrap_or("");
        (s, cursor)
    }
}

impl FlatStateOwned for String {
    #[inline]
    fn from_slab(data: SlabData<'_>) -> Self {
        Self::view_from_slab(data).to_owned()
    }
    #[inline]
    fn decode_words(words: &[u32]) -> Option<(Self, usize)> {
        let mut cursor = 0usize;
        let s = read_str_words(words, &mut cursor)?;
        Some((s.to_owned(), cursor))
    }
}

// ---------------------------------------------------------------------------
// Option<T> & Tuples (A, B) / (A, B, C)
// ---------------------------------------------------------------------------

impl<T: FlatState> FlatState for Option<T> {
    const TYPE_TAG: u64 = combine_type_tag(b"nv.flat.option", T::TYPE_TAG, 0, 0);
    type View<'a> = Option<T::View<'a>>;

    #[inline]
    fn write_to_slab(&self, words_out: &mut Vec<u32>, _bytes_out: &mut Vec<u8>) {
        self.encode_words(words_out);
    }
    #[inline]
    fn view_from_slab<'a>(data: SlabData<'a>) -> Self::View<'a> {
        match data {
            SlabData::Words(w) => Self::view_from_words(w).0,
            SlabData::Bytes(_) => None,
        }
    }
    #[inline]
    fn encode_words(&self, out: &mut Vec<u32>) {
        match self {
            None => out.push(0),
            Some(v) => {
                out.push(1);
                v.encode_words(out);
            }
        }
    }
    #[inline]
    fn validate_words(words: &[u32]) -> Option<usize> {
        match *words.first()? {
            0 => Some(1),
            1 => Some(1 + T::validate_words(&words[1..])?),
            _ => None,
        }
    }
    #[inline]
    fn view_from_words<'a>(words: &'a [u32]) -> (Self::View<'a>, usize) {
        match words.first().copied() {
            Some(1) => {
                let (v, used) = T::view_from_words(&words[1..]);
                (Some(v), 1 + used)
            }
            _ => (None, 1.min(words.len())),
        }
    }
}

impl<T: FlatStateOwned> FlatStateOwned for Option<T> {
    #[inline]
    fn from_slab(data: SlabData<'_>) -> Self {
        match data {
            SlabData::Words(w) => Self::decode_words(w).map(|(v, _)| v).unwrap_or(None),
            SlabData::Bytes(_) => None,
        }
    }
    #[inline]
    fn decode_words(words: &[u32]) -> Option<(Self, usize)> {
        match *words.first()? {
            0 => Some((None, 1)),
            1 => {
                let (v, used) = T::decode_words(&words[1..])?;
                Some((Some(v), 1 + used))
            }
            _ => None,
        }
    }
}

impl<A: FlatState, B: FlatState> FlatState for (A, B) {
    const TYPE_TAG: u64 = combine_type_tag(b"nv.flat.tuple2", A::TYPE_TAG, B::TYPE_TAG, 0);
    const FIXED_WORDS: Option<usize> = match (A::FIXED_WORDS, B::FIXED_WORDS) {
        (Some(a), Some(b)) => Some(a + b),
        _ => None,
    };
    type View<'a> = (A::View<'a>, B::View<'a>);

    #[inline]
    fn write_to_slab(&self, words_out: &mut Vec<u32>, _bytes_out: &mut Vec<u8>) {
        self.encode_words(words_out);
    }
    #[inline]
    fn view_from_slab<'a>(data: SlabData<'a>) -> Self::View<'a> {
        match data {
            SlabData::Words(w) => Self::view_from_words(w).0,
            SlabData::Bytes(_) => Self::view_from_words(&[]).0,
        }
    }
    #[inline]
    fn encode_words(&self, out: &mut Vec<u32>) {
        self.0.encode_words(out);
        self.1.encode_words(out);
    }
    #[inline]
    fn validate_words(words: &[u32]) -> Option<usize> {
        let a = A::validate_words(words)?;
        let b = B::validate_words(&words[a..])?;
        Some(a + b)
    }
    #[inline]
    fn view_from_words<'a>(words: &'a [u32]) -> (Self::View<'a>, usize) {
        let (a, al) = A::view_from_words(words);
        let (b, bl) = B::view_from_words(words.get(al..).unwrap_or(&[]));
        ((a, b), al + bl)
    }
}

impl<A: FlatStateOwned, B: FlatStateOwned> FlatStateOwned for (A, B) {
    #[inline]
    fn from_slab(data: SlabData<'_>) -> Self {
        Self::decode_words(data.as_words().unwrap_or(&[]))
            .expect("validated tuple2 slab words")
            .0
    }
    #[inline]
    fn decode_words(words: &[u32]) -> Option<(Self, usize)> {
        let (a, al) = A::decode_words(words)?;
        let (b, bl) = B::decode_words(&words[al..])?;
        Some(((a, b), al + bl))
    }
}

impl<A: FlatState, B: FlatState, C: FlatState> FlatState for (A, B, C) {
    const TYPE_TAG: u64 = combine_type_tag(b"nv.flat.tuple3", A::TYPE_TAG, B::TYPE_TAG, C::TYPE_TAG);
    const FIXED_WORDS: Option<usize> = match (A::FIXED_WORDS, B::FIXED_WORDS, C::FIXED_WORDS) {
        (Some(a), Some(b), Some(c)) => Some(a + b + c),
        _ => None,
    };
    type View<'a> = (A::View<'a>, B::View<'a>, C::View<'a>);

    #[inline]
    fn write_to_slab(&self, words_out: &mut Vec<u32>, _bytes_out: &mut Vec<u8>) {
        self.encode_words(words_out);
    }
    #[inline]
    fn view_from_slab<'a>(data: SlabData<'a>) -> Self::View<'a> {
        match data {
            SlabData::Words(w) => Self::view_from_words(w).0,
            SlabData::Bytes(_) => Self::view_from_words(&[]).0,
        }
    }
    #[inline]
    fn encode_words(&self, out: &mut Vec<u32>) {
        self.0.encode_words(out);
        self.1.encode_words(out);
        self.2.encode_words(out);
    }
    #[inline]
    fn validate_words(words: &[u32]) -> Option<usize> {
        let a = A::validate_words(words)?;
        let b = B::validate_words(&words[a..])?;
        let c = C::validate_words(&words[a + b..])?;
        Some(a + b + c)
    }
    #[inline]
    fn view_from_words<'a>(words: &'a [u32]) -> (Self::View<'a>, usize) {
        let (a, al) = A::view_from_words(words);
        let (b, bl) = B::view_from_words(words.get(al..).unwrap_or(&[]));
        let (c, cl) = C::view_from_words(words.get(al + bl..).unwrap_or(&[]));
        ((a, b, c), al + bl + cl)
    }
}

impl<A: FlatStateOwned, B: FlatStateOwned, C: FlatStateOwned> FlatStateOwned for (A, B, C) {
    #[inline]
    fn from_slab(data: SlabData<'_>) -> Self {
        Self::decode_words(data.as_words().unwrap_or(&[]))
            .expect("validated tuple3 slab words")
            .0
    }
    #[inline]
    fn decode_words(words: &[u32]) -> Option<(Self, usize)> {
        let (a, al) = A::decode_words(words)?;
        let (b, bl) = B::decode_words(&words[al..])?;
        let (c, cl) = C::decode_words(&words[al + bl..])?;
        Some(((a, b, c), al + bl + cl))
    }
}
