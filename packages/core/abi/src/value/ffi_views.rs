use super::ffi_types::{guarded_slice, NvMapEntry, NvValue, NvValueTag};

/// Zero-copy, zero-allocation borrowed view of an FFI `NvValue`.
#[derive(Clone, Copy)]
pub struct NvValueRef<'a> {
    pub(super) raw: &'a NvValue,
}

impl<'a> NvValueRef<'a> {
    /// Wraps a raw FFI `&NvValue` as a borrowed [`NvValueRef`].
    ///
    /// # Safety
    /// All nested pointers reachable from `raw` must remain valid and immutable for `'a`.
    #[inline] pub const unsafe fn from_raw(raw: &'a NvValue) -> Self { Self { raw } }
    /// Returns the underlying raw [`NvValue`] reference.
    #[inline] pub const fn raw(&self) -> &'a NvValue { self.raw }
    /// Decodes the discriminant tag, returning `None` if unknown.
    #[inline] pub const fn tag(&self) -> Option<NvValueTag> { NvValueTag::try_from_u32(self.raw.tag) }
    /// Returns `true` when this value has tag [`NvValueTag::Null`].
    #[inline] pub const fn is_null(&self) -> bool { self.raw.tag == NvValueTag::Null as u32 }
    /// Returns the boolean value if tagged [`NvValueTag::Bool`].
    #[inline] pub const fn as_bool(&self) -> Option<bool> {
        if self.raw.tag == NvValueTag::Bool as u32 {
            // SAFETY: Tag checked equal to `Bool`, selecting the active union field.
            Some(unsafe { self.raw.data.bool_val } != 0)
        } else {
            None
        }
    }
    /// Returns the `i64` value if tagged [`NvValueTag::I64`].
    #[inline] pub const fn as_i64(&self) -> Option<i64> {
        if self.raw.tag == NvValueTag::I64 as u32 {
            // SAFETY: Tag checked equal to `I64`, selecting the active union field.
            Some(unsafe { self.raw.data.i64_val })
        } else {
            None
        }
    }
    /// Returns the `f64` value if tagged [`NvValueTag::F64`].
    #[inline] pub const fn as_f64(&self) -> Option<f64> {
        if self.raw.tag == NvValueTag::F64 as u32 {
            // SAFETY: Tag checked equal to `F64`, selecting the active union field.
            Some(unsafe { self.raw.data.f64_val })
        } else {
            None
        }
    }
    /// Returns numeric value as `f64` for either `F64` or `I64` tags.
    #[inline] pub const fn as_number(&self) -> Option<f64> {
        match self.tag() {
            // SAFETY: Tag matched as `F64`, selecting the active union field.
            Some(NvValueTag::F64) => Some(unsafe { self.raw.data.f64_val }),
            // SAFETY: Tag matched as `I64`, selecting the active union field.
            Some(NvValueTag::I64) => Some(unsafe { self.raw.data.i64_val } as f64),
            _ => None,
        }
    }
    /// Returns the borrowed UTF-8 string if tagged [`NvValueTag::Str`] and valid UTF-8.
    #[inline] pub fn as_str(&self) -> Option<&'a str> {
        (self.raw.tag == NvValueTag::Str as u32)
            .then(|| {
                // SAFETY: Tag checked equal to `Str` and `NvValueRef` guarantees valid nested pointers for `'a`.
                unsafe { self.raw.data.str_val.as_str() }.ok()
            })
            .flatten()
    }
    /// Like [`Self::as_str`], but says why it fails: `UnexpectedTag`, `Truncated` (a null or
    /// oversized pointer), or `InvalidUtf8`.
    #[inline] pub fn try_as_str(&self) -> Result<&'a str, crate::DecodeError> {
        if self.raw.tag != NvValueTag::Str as u32 {
            return Err(crate::DecodeError::UnexpectedTag { expected: NvValueTag::Str, found: self.raw.tag });
        }
        // SAFETY: Tag checked equal to `Str` and `NvValueRef` guarantees valid nested pointers for `'a`.
        unsafe { self.raw.data.str_val.as_str() }
    }
    /// Returns the borrowed byte slice if tagged [`NvValueTag::Bytes`] and pointer/len are valid.
    #[inline] pub fn as_bytes(&self) -> Option<&'a [u8]> {
        (self.raw.tag == NvValueTag::Bytes as u32).then(|| {
            // SAFETY: Tag checked equal to `Bytes` and `NvValueRef` guarantees valid nested pointers for `'a`.
            unsafe {
                let s = self.raw.data.bytes_val;
                guarded_slice(s.ptr, s.len)
            }
        })?
    }
    /// Returns a borrowed [`NvArrayRef`] view if tagged [`NvValueTag::Array`].
    #[inline] pub fn as_array(&self) -> Option<NvArrayRef<'a>> {
        (self.raw.tag == NvValueTag::Array as u32).then(|| {
            // SAFETY: Tag checked equal to `Array` and `NvValueRef` guarantees valid nested pointers for `'a`.
            unsafe {
                let a = self.raw.data.array_val;
                guarded_slice(a.ptr, a.len)
            }
            .map(|elems| NvArrayRef { elems })
        })?
    }
    /// Returns a borrowed [`NvMapRef`] view if tagged [`NvValueTag::Map`].
    #[inline] pub fn as_map(&self) -> Option<NvMapRef<'a>> {
        (self.raw.tag == NvValueTag::Map as u32).then(|| {
            // SAFETY: Tag checked equal to `Map` and `NvValueRef` guarantees valid nested pointers for `'a`.
            unsafe {
                let m = self.raw.data.map_val;
                guarded_slice(m.ptr, m.len)
            }
            .map(|entries| NvMapRef { entries })
        })?
    }
    /// Zero-copy key lookup when this value is a map.
    #[inline] pub fn get(&self, key: &str) -> Option<NvValueRef<'a>> { self.as_map()?.get(key) }
}

const MAX_DEBUG_DEPTH: usize = 16;
const MAX_DEBUG_BYTES_PREVIEW: usize = 64;
const MAX_DEBUG_STR_PREVIEW: usize = 64;
const MAX_DEBUG_CONTAINER_ITEMS: usize = 32;
const MAX_DEBUG_TOTAL_ITEMS: usize = 256;

/// Formats the value for diagnostics, capping recursion depth (16), total visited items (256),
/// per-container entries (32), and string/byte previews (64 bytes) so deeply nested, cyclic, or
/// wide FFI trees and huge buffers never overflow the stack, blow up exponentially, or flood logs;
/// an invalid pointer or key prints as `Invalid`.
impl std::fmt::Debug for NvValueRef<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut budget = MAX_DEBUG_TOTAL_ITEMS;
        self.fmt_bounded(f, 0, &mut budget)
    }
}

impl NvValueRef<'_> {
    fn fmt_bounded(
        &self,
        f: &mut std::fmt::Formatter<'_>,
        depth: usize,
        budget: &mut usize,
    ) -> std::fmt::Result {
        struct Invalid;
        impl std::fmt::Debug for Invalid {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("Invalid")
            }
        }
        struct More(usize);
        impl std::fmt::Debug for More {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, ".. (+{} more)", self.0)
            }
        }
        struct KvEntry<K, V>(K, V);
        impl<K: std::fmt::Debug, V: std::fmt::Debug> std::fmt::Debug for KvEntry<K, V> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)?;
                f.write_str(": ")?;
                self.1.fmt(f)
            }
        }
        struct Bounded<'a>(NvValueRef<'a>, usize, &'a std::cell::Cell<usize>);
        impl std::fmt::Debug for Bounded<'_> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                let mut rem = self.2.get();
                let res = self.0.fmt_bounded(f, self.1, &mut rem);
                self.2.set(rem);
                res
            }
        }
        struct StrPreview<'a>(&'a str);
        impl std::fmt::Debug for StrPreview<'_> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                if self.0.len() <= MAX_DEBUG_STR_PREVIEW {
                    self.0.fmt(f)
                } else {
                    let mut end = MAX_DEBUG_STR_PREVIEW;
                    while !self.0.is_char_boundary(end) {
                        end -= 1;
                    }
                    write!(f, "{:?}.. ({} bytes)", &self.0[..end], self.0.len())
                }
            }
        }
        struct BytesPreview<'a>(&'a [u8]);
        impl std::fmt::Debug for BytesPreview<'_> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                if self.0.len() <= MAX_DEBUG_BYTES_PREVIEW {
                    self.0.fmt(f)
                } else {
                    write!(f, "{:?}.. ({} bytes)", &self.0[..MAX_DEBUG_BYTES_PREVIEW], self.0.len())
                }
            }
        }
        if *budget == 0 {
            return f.write_str("...");
        }
        *budget -= 1;
        match self.tag() {
            Some(NvValueTag::Null) => f.write_str("Null"),
            Some(NvValueTag::Bool) => f.debug_tuple("Bool").field(&self.as_bool()).finish(),
            Some(NvValueTag::I64) => f.debug_tuple("I64").field(&self.as_i64()).finish(),
            Some(NvValueTag::F64) => f.debug_tuple("F64").field(&self.as_f64()).finish(),
            Some(NvValueTag::Str) => {
                f.debug_tuple("Str").field(&self.try_as_str().map(StrPreview)).finish()
            }
            Some(NvValueTag::Bytes) => {
                f.debug_tuple("Bytes").field(&self.as_bytes().map(BytesPreview)).finish()
            }
            Some(NvValueTag::Array) => {
                if depth >= MAX_DEBUG_DEPTH {
                    return f.write_str("[...]");
                }
                match self.as_array() {
                    Some(a) => {
                        let cell = std::cell::Cell::new(*budget);
                        let mut list = f.debug_list();
                        let mut shown = 0usize;
                        for v in a.iter() {
                            if shown >= MAX_DEBUG_CONTAINER_ITEMS || cell.get() == 0 {
                                break;
                            }
                            list.entry(&Bounded(v, depth + 1, &cell));
                            shown += 1;
                        }
                        if let Some(omitted) = a.len().checked_sub(shown).filter(|&n| n > 0) {
                            list.entry(&More(omitted));
                        }
                        let res = list.finish();
                        *budget = cell.get();
                        res
                    }
                    None => f.write_str("Invalid"),
                }
            }
            Some(NvValueTag::Map) => {
                if depth >= MAX_DEBUG_DEPTH {
                    return f.write_str("{...}");
                }
                match self.as_map() {
                    Some(m) => {
                        let cell = std::cell::Cell::new(*budget);
                        let mut set = f.debug_set();
                        let mut shown = 0usize;
                        for e in m.try_iter() {
                            if shown >= MAX_DEBUG_CONTAINER_ITEMS || cell.get() == 0 {
                                break;
                            }
                            match e {
                                Ok((k, v)) => {
                                    set.entry(&KvEntry(
                                        Ok::<_, Invalid>(StrPreview(k)),
                                        Some(Bounded(v, depth + 1, &cell)),
                                    ));
                                }
                                Err(_) => {
                                    cell.set(cell.get().saturating_sub(1));
                                    set.entry(&KvEntry(
                                        Err::<StrPreview<'_>, _>(Invalid),
                                        Option::<Bounded<'_>>::None,
                                    ));
                                }
                            }
                            shown += 1;
                        }
                        if let Some(omitted) = m.len().checked_sub(shown).filter(|&n| n > 0) {
                            set.entry(&More(omitted));
                        }
                        let res = set.finish();
                        *budget = cell.get();
                        res
                    }
                    None => f.write_str("Invalid"),
                }
            }
            None => f.debug_tuple("InvalidTag").field(&self.raw.tag).finish(),
        }
    }
}

/// Zero-copy borrowed slice of `NvValue` elements.
#[derive(Clone, Copy)]
pub struct NvArrayRef<'a> {
    elems: &'a [NvValue],
}

impl<'a> NvArrayRef<'a> {
    /// Returns the number of elements in the array.
    #[inline] pub const fn len(&self) -> usize { self.elems.len() }
    /// Returns `true` when the array has zero elements.
    #[inline] pub const fn is_empty(&self) -> bool { self.elems.is_empty() }
    /// Returns the element at `index`, or `None` if out of bounds.
    #[inline] pub fn get(&self, index: usize) -> Option<NvValueRef<'a>> {
        self.elems.get(index).map(|raw| NvValueRef { raw })
    }
    /// Iterates over every element as a zero-copy [`NvValueRef`].
    #[inline] pub fn iter(&self) -> impl ExactSizeIterator<Item = NvValueRef<'a>> + 'a {
        self.elems.iter().map(|raw| NvValueRef { raw })
    }
}

/// Zero-copy borrowed slice of `NvMapEntry` key/value pairs (also used for direct props).
#[derive(Clone, Copy)]
pub struct NvMapRef<'a> {
    pub(super) entries: &'a [NvMapEntry],
}

/// Alias for [`NvMapRef`] representing component props passed via `NvComponentApi::set_props`.
pub type NvPropsRef<'a> = NvMapRef<'a>;

impl<'a> NvMapRef<'a> {
    /// Empty map reference with zero entries.
    pub const EMPTY: Self = Self { entries: &[] };

    /// Validates pointer/count bounds and returns a borrowed [`NvMapRef`].
    ///
    /// # Safety
    /// `ptr` must be valid for `count` initialized `NvMapEntry` items and nested pointers for `'a`.
    #[inline] pub unsafe fn try_from_raw_parts(ptr: *const NvMapEntry, count: u32) -> Option<Self> {
        // SAFETY: Caller guarantees `ptr` is valid for `count` `NvMapEntry` items for `'a`.
        Some(Self { entries: unsafe { guarded_slice(ptr, count as usize) }? })
    }
    /// Wraps raw map entries, falling back to [`Self::EMPTY`] if pointer/count is invalid.
    ///
    /// # Safety
    /// `ptr` must be valid for `count` initialized `NvMapEntry` items and nested pointers for `'a`.
    #[inline] pub unsafe fn from_raw_parts(ptr: *const NvMapEntry, count: u32) -> Self {
        // SAFETY: Caller guarantees `ptr` is valid for `count` `NvMapEntry` items for `'a`.
        unsafe { Self::try_from_raw_parts(ptr, count) }.unwrap_or(Self::EMPTY)
    }
    /// Wraps a Rust slice of [`NvMapEntry`] pairs.
    ///
    /// # Safety
    /// All nested pointers inside `entries` must remain valid for `'a`.
    #[inline] pub const unsafe fn from_slice(entries: &'a [NvMapEntry]) -> Self { Self { entries } }
    /// Returns the number of key/value entries in the map.
    #[inline] pub const fn len(&self) -> usize { self.entries.len() }
    /// Returns `true` when the map has zero entries.
    #[inline] pub const fn is_empty(&self) -> bool { self.entries.is_empty() }
    /// Raw entries, e.g. to forward across `NvComponentApi::set_props` unchanged.
    #[inline] pub const fn entries(&self) -> &'a [NvMapEntry] { self.entries }
    /// Looks up the first entry whose key matches `key`.
    #[inline] pub fn get(&self, key: &str) -> Option<NvValueRef<'a>> {
        let key_bytes = key.as_bytes();
        self.entries.iter().find_map(|entry| {
            // SAFETY: `NvMapRef` guarantees entry key pointers remain valid for `'a`.
            (unsafe { entry.key.try_as_bytes() } == Some(key_bytes))
                .then_some(NvValueRef { raw: &entry.value })
        })
    }
    /// Iterates over valid UTF-8 `(key, value)` pairs, skipping any malformed keys.
    #[inline] pub fn iter(&self) -> impl Iterator<Item = (&'a str, NvValueRef<'a>)> + 'a {
        self.entries.iter().filter_map(|entry| {
            // SAFETY: `NvMapRef` guarantees entry key pointers remain valid for `'a`.
            Some((unsafe { entry.key.as_str() }.ok()?, NvValueRef { raw: &entry.value }))
        })
    }
    /// Like [`Self::iter`], but a key that is not valid UTF-8 (or has an invalid pointer) is an
    /// error instead of being skipped.
    #[inline] pub fn try_iter(&self) -> impl Iterator<Item = Result<(&'a str, NvValueRef<'a>), crate::DecodeError>> + 'a {
        self.entries.iter().map(|entry| {
            // SAFETY: `NvMapRef` guarantees entry key pointers remain valid for `'a`.
            Ok((unsafe { entry.key.as_str() }?, NvValueRef { raw: &entry.value }))
        })
    }
}

