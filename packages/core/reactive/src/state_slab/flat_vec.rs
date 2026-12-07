//! Flat `Vec<T>` (`FlatSlice<'a, T>`) and `FlatRes<R: FlatResource>` codecs for `StateSlab`.

use core::marker::PhantomData;

use nativeview_store::{FlatResource, ValidatedWords};

use super::flat::{combine_type_tag, FlatState, FlatStateOwned, SlabData};

/// Hard cap on zero-sized `Vec<T>` (`FIXED_WORDS == Some(0)`) element counts in untrusted
/// snapshots to prevent OOM/DoS via crafted `count = u32::MAX` payloads.
pub const MAX_ZST_VEC_LEN: usize = 65_536;

/// Zero-copy read-only view over a flat `Vec<T: FlatState>` stored in `StateSlab`'s `SpanPool<u32>`.
pub struct FlatSlice<'a, T: FlatState> {
    words: &'a [u32],
    _marker: PhantomData<fn() -> T>,
}

impl<T: FlatState> Clone for FlatSlice<'_, T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: FlatState> Copy for FlatSlice<'_, T> {}

impl<'a, T: FlatState> FlatSlice<'a, T> {
    #[inline]
    pub(crate) fn from_validated_words(words: &'a [u32]) -> Self {
        Self {
            words,
            _marker: PhantomData,
        }
    }

    /// Returns the number of elements in this flat slice.
    #[inline]
    pub fn len(&self) -> usize {
        self.words.first().copied().unwrap_or(0) as usize
    }

    /// Returns `true` if this flat slice contains zero elements.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// O(1) random-access zero-copy view of element `index`.
    #[inline]
    pub fn get(&self, index: usize) -> Option<T::View<'a>> {
        if index >= self.len() {
            return None;
        }
        if let Some(w) = T::FIXED_WORDS {
            let start = 1usize.checked_add(index.checked_mul(w)?)?;
            let slice = self.words.get(start..start.checked_add(w)?)?;
            Some(T::view_from_words(slice).0)
        } else {
            let dir_idx = 1 + index * 2;
            let off = *self.words.get(dir_idx)? as usize;
            let len = *self.words.get(dir_idx + 1)? as usize;
            let slice = self.words.get(off..off.checked_add(len)?)?;
            Some(T::view_from_words(slice).0)
        }
    }

    /// Returns a zero-copy iterator yielding `T::View<'a>` for each element.
    #[inline]
    pub fn iter(&self) -> FlatSliceIter<'a, T> {
        FlatSliceIter {
            slice: *self,
            index: 0,
            len: self.len(),
        }
    }

    /// Materializes the slice into an owned `Vec<T>`.
    pub fn to_vec(&self) -> Vec<T>
    where
        T: FlatStateOwned,
    {
        let count = self.len();
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            if let Some(elem_words) = self.elem_words(i)
                && let Some((v, _)) = T::decode_words(elem_words)
            {
                out.push(v);
            }
        }
        out
    }

    #[inline]
    fn elem_words(&self, index: usize) -> Option<&'a [u32]> {
        if index >= self.len() {
            return None;
        }
        if let Some(w) = T::FIXED_WORDS {
            let start = 1 + index * w;
            self.words.get(start..start + w)
        } else {
            let dir_idx = 1 + index * 2;
            let off = *self.words.get(dir_idx)? as usize;
            let len = *self.words.get(dir_idx + 1)? as usize;
            self.words.get(off..off.checked_add(len)?)
        }
    }
}

/// Iterator over a [`FlatSlice<'a, T>`].
pub struct FlatSliceIter<'a, T: FlatState> {
    slice: FlatSlice<'a, T>,
    index: usize,
    len: usize,
}

impl<'a, T: FlatState> Iterator for FlatSliceIter<'a, T> {
    type Item = T::View<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.index >= self.len {
            return None;
        }
        let item = self.slice.get(self.index)?;
        self.index += 1;
        Some(item)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = self.len.saturating_sub(self.index);
        (rem, Some(rem))
    }
}

impl<T: FlatState> ExactSizeIterator for FlatSliceIter<'_, T> {}

impl<T: FlatState> FlatState for Vec<T> {
    const TYPE_TAG: u64 = combine_type_tag(b"nv.flat.vec", T::TYPE_TAG, 0, 0);
    type View<'a> = FlatSlice<'a, T>;

    #[inline]
    fn write_to_slab(&self, words_out: &mut Vec<u32>, _bytes_out: &mut Vec<u8>) {
        self.encode_words(words_out);
    }
    #[inline]
    fn view_from_slab<'a>(data: SlabData<'a>) -> Self::View<'a> {
        match data {
            SlabData::Words(w) => FlatSlice::from_validated_words(w),
            SlabData::Bytes(_) => FlatSlice::from_validated_words(&[]),
        }
    }

    fn encode_words(&self, out: &mut Vec<u32>) {
        let base = out.len();
        let count = u32::try_from(self.len()).expect("FlatVec length exceeds u32::MAX");
        out.push(count);
        if T::FIXED_WORDS.is_some() {
            for item in self {
                item.encode_words(out);
            }
        } else {
            let dir_start = out.len();
            out.resize(dir_start + self.len() * 2, 0);
            for (i, item) in self.iter().enumerate() {
                let elem_start = out.len();
                item.encode_words(out);
                let elem_len = out.len() - elem_start;
                out[dir_start + i * 2] =
                    u32::try_from(elem_start - base).expect("FlatVec offset overflow");
                out[dir_start + i * 2 + 1] =
                    u32::try_from(elem_len).expect("FlatVec elem length overflow");
            }
        }
    }

    fn validate_words(words: &[u32]) -> Option<usize> {
        let count = *words.first()? as usize;
        if let Some(w) = T::FIXED_WORDS {
            if w == 0 {
                if count > MAX_ZST_VEC_LEN {
                    return None;
                }
                if count > 0 && T::validate_words(&[])? != 0 {
                    return None;
                }
                return Some(1);
            }
            let total = 1usize.checked_add(count.checked_mul(w)?)?;
            if words.len() < total {
                return None;
            }
            for i in 0..count {
                let start = 1 + i * w;
                if T::validate_words(&words[start..start + w])? != w {
                    return None;
                }
            }
            Some(total)
        } else {
            let header_end = 1usize.checked_add(count.checked_mul(2)?)?;
            if words.len() < header_end {
                return None;
            }
            let mut cursor = header_end;
            for i in 0..count {
                let off = words[1 + i * 2] as usize;
                let len = words[1 + i * 2 + 1] as usize;
                if off != cursor {
                    return None;
                }
                let end = off.checked_add(len)?;
                if end > words.len() || T::validate_words(&words[off..end])? != len {
                    return None;
                }
                cursor = end;
            }
            Some(cursor)
        }
    }

    #[inline]
    fn view_from_words<'a>(words: &'a [u32]) -> (Self::View<'a>, usize) {
        let used = Self::validate_words(words).unwrap_or(words.len());
        (FlatSlice::from_validated_words(&words[..used]), used)
    }
}

impl<T: FlatStateOwned> FlatStateOwned for Vec<T> {
    #[inline]
    fn from_slab(data: SlabData<'_>) -> Self {
        Self::view_from_slab(data).to_vec()
    }
    fn decode_words(words: &[u32]) -> Option<(Self, usize)> {
        let used = Self::validate_words(words)?;
        let slice = FlatSlice::<T>::from_validated_words(&words[..used]);
        Some((slice.to_vec(), used))
    }
}

/// Wrapper adapting any [`nativeview_store::FlatResource`] (`ImageSrc`, `ChartSpec`,
/// `SvgPicture`, etc.) into a first-class [`FlatState`] without conflicting blanket impls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatRes<R: FlatResource>(
    /// The wrapped [`FlatResource`] value.
    pub R,
);

impl<R: FlatResource> FlatRes<R> {
    /// Wraps `resource` as a [`FlatState`]-compatible [`FlatRes`].
    #[inline]
    pub const fn new(resource: R) -> Self {
        Self(resource)
    }

    /// Unwraps and returns the inner [`FlatResource`].
    #[inline]
    pub fn into_inner(self) -> R {
        self.0
    }
}

impl<R: FlatResource> From<R> for FlatRes<R> {
    #[inline]
    fn from(resource: R) -> Self {
        Self(resource)
    }
}

impl<R: FlatResource> FlatState for FlatRes<R> {
    const TYPE_TAG: u64 = combine_type_tag(b"nv.flat.resource", R::KIND.0, 0, 0);
    type View<'a> = R::View<'a>;

    #[inline]
    fn write_to_slab(&self, words_out: &mut Vec<u32>, _bytes_out: &mut Vec<u8>) {
        let start = words_out.len();
        let ok = self.0.write_words(words_out);
        if !ok {
            words_out.truncate(start);
        }
        assert!(
            ok,
            "FlatRes::write_to_slab failed: FlatResource::write_words returned false"
        );
    }
    #[inline]
    fn validate_slab_bytes(data: SlabData<'_>) -> bool {
        match data {
            SlabData::Words(w) => R::validate(w),
            SlabData::Bytes(_) => false,
        }
    }
    #[inline]
    fn view_from_slab<'a>(data: SlabData<'a>) -> Self::View<'a> {
        let words = data.as_words().unwrap_or(&[]);
        let validated =
            ValidatedWords::<R>::try_new(words).expect("FlatRes slab words already validated");
        R::view(validated)
    }
    #[inline]
    fn encode_words(&self, out: &mut Vec<u32>) {
        let len_idx = out.len();
        out.push(0);
        let start = out.len();
        let ok = self.0.write_words(out);
        if !ok {
            out.truncate(len_idx);
        }
        assert!(
            ok,
            "FlatRes::encode_words failed: FlatResource::write_words returned false"
        );
        out[len_idx] = u32::try_from(out.len() - start).expect("FlatRes word length overflow");
    }
    #[inline]
    fn validate_words(words: &[u32]) -> Option<usize> {
        let len = *words.first()? as usize;
        let end = 1usize.checked_add(len)?;
        R::validate(words.get(1..end)?).then_some(end)
    }
    #[inline]
    fn view_from_words<'a>(words: &'a [u32]) -> (Self::View<'a>, usize) {
        let len = words.first().copied().unwrap_or(0) as usize;
        let body = words.get(1..1 + len).unwrap_or(&[]);
        let validated =
            ValidatedWords::<R>::try_new(body).expect("FlatRes nested words already validated");
        (R::view(validated), 1 + len)
    }
}
