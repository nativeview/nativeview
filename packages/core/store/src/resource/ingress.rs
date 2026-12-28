//! Safe 4-byte-aligned byte-slice and UTF-8 string encoding/validation/reading helpers for
//! [`crate::FlatResource`] implementations.
//!
//! Each byte/string block occupies `1 + byte_len.div_ceil(4)` `u32` words:
//! `[byte_len: u32, payload_words...]`, with trailing padding bytes in the final word required
//! to be zero so identical content hashes deterministically under `xxh64`.

use core::marker::PhantomData;
use core::ops::Deref;

use nativeview_abi::Key64;

use crate::id::ResourceId;

/// Zero-copy little-endian byte view of a `u32` word slice (used for `xxh64` hashing, wire copy,
/// and length-prefixed byte/UTF-8 payloads).
#[inline(always)]
pub fn words_as_le_bytes(words: &[u32]) -> &[u8] {
    // SAFETY: Compile-time assert guarantees little-endian; `u32` has no uninitialized padding
    // bytes, `u8` has alignment 1, and `core::mem::size_of_val(words) <= isize::MAX`.
    unsafe {
        core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), core::mem::size_of_val(words))
    }
}

/// A 4-byte-aligned flat-word blob stored directly inside [`crate::ResourceStore`]'s contiguous
/// `SpanPool<u32>` slab.
///
/// # Soundness Contract
///
/// [`Self::view`] receives [`ValidatedWords<'a, Self>`], which can only be constructed after
/// [`Self::validate`] returned `true`. Implementations may elide redundant per-read UTF-8 scans
/// only on spans explicitly verified inside [`Self::validate`]. [`crate::ResourceStore::get`]
/// validates wire-origin entries once (caching the validated [`std::any::TypeId`] in an atomic
/// [`std::sync::OnceLock`]) and verifies every child [`ResourceId`] reported by
/// [`Self::child_resources`] is tracked in the entry's refcounted child span before returning
/// `Some(Self::view(words))`.
pub trait FlatResource: 'static {
    /// Stable kind identity (`Key64::of("nv.res.box_shadows")`).
    const KIND: Key64;

    /// Zero-copy borrowed view directly over the flat `u32` slab words.
    type View<'a>;

    /// Serializes `self` into flat `u32` words in `out` (returning `false` if an encode-side limit
    /// is exceeded).
    fn write_words(&self, out: &mut Vec<u32>) -> bool;

    /// Validates tags, lengths, bounds, UTF-8, and nested payloads of `words`.
    fn validate(words: &[u32]) -> bool;

    /// Constructs a zero-copy typed view over ingress-validated `words`.
    fn view<'a>(words: ValidatedWords<'a, Self>) -> Self::View<'a>;

    /// Visits every non-none nested [`ResourceId`] embedded in `words` so [`crate::ResourceStore`]
    /// can retain/release transitive dependencies and topologically order `NV02` `DefineResources`.
    #[inline]
    fn child_resources(_words: &[u32], _visit: &mut dyn FnMut(ResourceId)) {}

    /// Optional zero-encode, zero-validate, zero-rehash fast path for resources already backed by
    /// canonical validated words and a precomputed [`crate::ResourceStore`] dedup hash
    /// (`nativeview_hash::xxh64(words_as_le_bytes(words), Self::KIND.0)`).
    ///
    /// Implementors must construct [`PrevalidatedWords`] via its `unsafe fn new_unchecked`, proving
    /// validation, length bounds, dedup hash equality, and zero child resources.
    #[inline]
    fn validated_words_with_hash(&self) -> Option<PrevalidatedWords<'_, Self>> {
        None
    }

    /// Optional retainable shared byte buffer (`Arc<[u8]>`) carried alongside flat words on
    /// in-process insertion so consumers (e.g. off-thread decode workers) receive the exact caller
    /// buffer with zero extra copy. Released automatically on refcount zero, live overwrite, or
    /// [`crate::NodeStore`] drop.
    #[inline]
    fn shared_bytes(&self) -> Option<std::sync::Arc<[u8]>> {
        None
    }
}

/// Zero-cost proof wrapper guaranteeing `words` passed `R::validate(words)` at ingress.
///
/// Constructible only by [`crate::ResourceStore::get`] (after local intern validation or cached
/// wire-origin validation) or [`Self::try_new`], so [`FlatResource::view`] implementations can
/// soundly elide redundant per-read UTF-8 validation.
#[repr(transparent)]
pub struct ValidatedWords<'a, R: ?Sized> {
    words: &'a [u32],
    _marker: PhantomData<fn() -> R>,
}

impl<R: ?Sized> Clone for ValidatedWords<'_, R> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<R: ?Sized> Copy for ValidatedWords<'_, R> {}

impl<R: ?Sized> core::fmt::Debug for ValidatedWords<'_, R> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("ValidatedWords").field(&self.words).finish()
    }
}

impl<R: ?Sized> PartialEq for ValidatedWords<'_, R> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.words == other.words
    }
}

impl<R: ?Sized> Eq for ValidatedWords<'_, R> {}

impl<'a, R: ?Sized> ValidatedWords<'a, R> {
    /// Sealed constructor used exclusively by [`crate::ResourceStore::get`] after `R::validate`.
    #[inline(always)]
    pub(crate) const fn new_unchecked(words: &'a [u32]) -> Self {
        Self {
            words,
            _marker: PhantomData,
        }
    }

    /// Underlying validated `u32` word slice.
    #[inline(always)]
    pub const fn as_slice(self) -> &'a [u32] {
        self.words
    }
}

impl<'a, R: FlatResource> ValidatedWords<'a, R> {
    /// Validates `words` via `R::validate` and wraps them on success.
    #[inline]
    pub fn try_new(words: &'a [u32]) -> Option<Self> {
        R::validate(words).then_some(Self::new_unchecked(words))
    }

    /// Decodes little-endian `u32` words from `bytes` (zero-copy when 4-byte aligned on
    /// little-endian targets, stack-buffered up to 256 words otherwise), validates them via
    /// `R::validate`, and invokes `f` with the resulting [`ValidatedWords`].
    ///
    /// Returns `None` if `bytes` is empty, not 4-byte aligned in length, exceeds `max_words`,
    /// or fails `R::validate`.
    pub fn with_le_bytes<T>(
        bytes: &[u8],
        max_words: usize,
        f: impl FnOnce(ValidatedWords<'_, R>) -> T,
    ) -> Option<T> {
        if bytes.is_empty() || (bytes.len() & 3) != 0 {
            return None;
        }
        let word_count = bytes.len() / 4;
        if word_count > max_words {
            return None;
        }
        #[cfg(target_endian = "little")]
        if (bytes.as_ptr() as usize).is_multiple_of(core::mem::align_of::<u32>()) {
            // SAFETY: `bytes.len()` is a multiple of 4, pointer is `u32`-aligned, and host is
            // little-endian.
            let words = unsafe {
                core::slice::from_raw_parts(bytes.as_ptr().cast::<u32>(), word_count)
            };
            return ValidatedWords::<R>::try_new(words).map(f);
        }
        const STACK_WORDS: usize = 256;
        let (chunks, _) = bytes.as_chunks::<4>();
        if word_count <= STACK_WORDS {
            let mut buf = [0u32; STACK_WORDS];
            for (dst, &chunk) in buf[..word_count].iter_mut().zip(chunks) {
                *dst = u32::from_le_bytes(chunk);
            }
            ValidatedWords::<R>::try_new(&buf[..word_count]).map(f)
        } else {
            let mut buf = Vec::with_capacity(word_count);
            for &chunk in chunks {
                buf.push(u32::from_le_bytes(chunk));
            }
            ValidatedWords::<R>::try_new(&buf).map(f)
        }
    }
}

impl<R: ?Sized> Deref for ValidatedWords<'_, R> {
    type Target = [u32];

    #[inline(always)]
    fn deref(&self) -> &Self::Target {
        self.words
    }
}

/// Sealed proof token for [`FlatResource::validated_words_with_hash`] guaranteeing that `words`
/// already passed `R::validate(words)`, `words.len() <= MAX_RESOURCE_WORDS`, `hash` equals
/// `nativeview_hash::xxh64(words_as_le_bytes(words), R::KIND.0)`, and `R::child_resources` visits
/// zero child resources.
#[derive(Debug, PartialEq, Eq)]
pub struct PrevalidatedWords<'a, R: ?Sized> {
    words: &'a [u32],
    hash: u64,
    _marker: PhantomData<fn() -> R>,
}

impl<R: ?Sized> Clone for PrevalidatedWords<'_, R> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<R: ?Sized> Copy for PrevalidatedWords<'_, R> {}

impl<'a, R: ?Sized> PrevalidatedWords<'a, R> {
    /// Constructs a pre-validated flat-word proof for [`FlatResource::validated_words_with_hash`].
    ///
    /// # Safety
    ///
    /// Caller must guarantee:
    /// - `R::validate(words)` returns `true` and `words.len() <= crate::MAX_RESOURCE_WORDS`,
    /// - `hash == nativeview_hash::xxh64(words_as_le_bytes(words), R::KIND.0)`, and
    /// - `R::child_resources(words, ...)` emits zero child resources.
    #[inline(always)]
    pub const unsafe fn new_unchecked(words: &'a [u32], hash: u64) -> Self {
        Self {
            words,
            hash,
            _marker: PhantomData,
        }
    }

    /// Underlying pre-validated `u32` word slice.
    #[inline(always)]
    pub const fn as_slice(self) -> &'a [u32] {
        self.words
    }

    /// Precomputed `ResourceStore` dedup hash (`xxh64(words_as_le_bytes(words), R::KIND.0)`).
    #[inline(always)]
    pub const fn hash(self) -> u64 {
        self.hash
    }
}

/// Number of `u32` payload words required to hold `byte_len` bytes (rounded up to 4 bytes).
#[inline(always)]
pub const fn padded_word_len(byte_len: usize) -> usize {
    nativeview_codec::flat_op_str_word_len(byte_len)
}

/// Appends `[byte_len: u32, zero_padded_le_words...]` to `out`, returning `false` if `bytes.len()`
/// exceeds `max_bytes` or `u32::MAX` (leaving `out` unchanged on failure).
#[inline]
pub fn write_bytes_words(out: &mut Vec<u32>, bytes: &[u8], max_bytes: usize) -> bool {
    nativeview_codec::write_flat_op_bytes_words(out, bytes, max_bytes)
}

/// Appends `[byte_len: u32, zero_padded_utf8_words...]` to `out`.
#[inline]
pub fn write_str_words(out: &mut Vec<u32>, text: &str, max_bytes: usize) -> bool {
    write_bytes_words(out, text.as_bytes(), max_bytes)
}

/// Validates a length-prefixed byte block starting at `words[*pos]` (enforcing `len <= max_bytes`,
/// sufficient words, and zeroed trailing pad bytes) and advances `*pos` past it.
#[inline]
pub fn validate_bytes_words(words: &[u32], pos: &mut usize, max_bytes: usize) -> bool {
    let Ok((_, end, _)) = nativeview_codec::check_flat_op_bytes_words(words, *pos, max_bytes) else {
        return false;
    };
    *pos = end;
    true
}

/// Validates a length-prefixed UTF-8 string block starting at `words[*pos]` (enforcing
/// `len <= max_bytes`, zeroed trailing pad bytes, and valid UTF-8) and advances `*pos` past it.
#[inline]
pub fn validate_str_words(words: &[u32], pos: &mut usize, max_bytes: usize) -> bool {
    let start = *pos;
    if !validate_bytes_words(words, pos, max_bytes) {
        return false;
    }
    let len = words[start] as usize;
    let payload = &words[start + 1..*pos];
    let raw = &words_as_le_bytes(payload)[..len];
    core::str::from_utf8(raw).is_ok()
}

/// Zero-copy validates and decodes canonical LE wire bytes `[byte_len: u32, utf8_words...]`
/// (enforcing 4-byte framing, `byte_len <= max_bytes`, zeroed trailing pad bytes, and valid UTF-8).
#[inline]
pub fn decode_str_words_le_bytes(bytes: &[u8], max_bytes: usize) -> Option<&str> {
    if bytes.len() < 4 || (bytes.len() & 3) != 0 {
        return None;
    }
    let byte_len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let payload_len = bytes.len() - 4;
    if byte_len > max_bytes || byte_len > payload_len {
        return None;
    }
    let expected_words = byte_len.div_ceil(4);
    if expected_words * 4 != payload_len {
        return None;
    }
    if bytes[4 + byte_len..].iter().any(|&b| b != 0) {
        return None;
    }
    core::str::from_utf8(&bytes[4..4 + byte_len]).ok()
}

/// Reads a length-prefixed byte slice starting at `words[*pos]` and advances `*pos` past it
/// (100% safe; returns `None` on out-of-bounds).
#[inline]
pub fn read_bytes_words<'a>(words: &'a [u32], pos: &mut usize) -> Option<&'a [u8]> {
    let len = *words.get(*pos)? as usize;
    let wc = padded_word_len(len);
    let start = pos.checked_add(1)?;
    let end = start.checked_add(wc)?;
    let slice = words.get(start..end)?;
    *pos = end;
    words_as_le_bytes(slice).get(..len)
}

/// Reads a length-prefixed UTF-8 `&str` starting at `words[*pos]` and advances `*pos` past it
/// (100% safe, zero `unsafe`; returns `None` on out-of-bounds or invalid UTF-8).
#[inline]
pub fn read_str_words<'a>(words: &'a [u32], pos: &mut usize) -> Option<&'a str> {
    let bytes = read_bytes_words(words, pos)?;
    core::str::from_utf8(bytes).ok()
}

/// Reads a length-prefixed UTF-8 `&str` starting at `words[*pos]` without re-running UTF-8
/// validation, advancing `*pos` past it.
///
/// # Safety
///
/// The caller must guarantee that the length-prefixed block at `words[*pos..]` passed
/// [`validate_str_words`] (typically proven by [`ValidatedWords`]).
#[inline]
pub unsafe fn read_str_words_unchecked<'a>(words: &'a [u32], pos: &mut usize) -> Option<&'a str> {
    let bytes = read_bytes_words(words, pos)?;
    // SAFETY: Caller guarantees `bytes` was validated as UTF-8 by `validate_str_words`.
    Some(unsafe { core::str::from_utf8_unchecked(bytes) })
}

/// Validates `n` concatenated UTF-8 strings packed as `[len_0, ..., len_{n-1}, bytes_padded...]`.
#[inline]
pub fn validate_fixed_str_pack<const N: usize>(words: &[u32], max_per_str: usize) -> bool {
    if words.len() < N {
        return false;
    }
    let mut total_bytes = 0usize;
    for &l in &words[..N] {
        let lu = l as usize;
        if lu > max_per_str {
            return false;
        }
        let Some(next) = total_bytes.checked_add(lu) else {
            return false;
        };
        total_bytes = next;
    }
    let payload_words = padded_word_len(total_bytes);
    if words.len() != N + payload_words {
        return false;
    }
    let pad_mask = nativeview_codec::flat_op_str_pad_mask(total_bytes);
    if pad_mask != 0 && (words[N + payload_words - 1] & pad_mask) != 0 {
        return false;
    }
    let raw = &words_as_le_bytes(&words[N..])[..total_bytes];
    let mut off = 0usize;
    for &l in &words[..N] {
        let end = off + l as usize;
        if core::str::from_utf8(&raw[off..end]).is_err() {
            return false;
        }
        off = end;
    }
    true
}

/// Reads string `index` (`0..N`) from a `[len_0, ..., len_{N-1}, bytes_padded...]` pack
/// (100% safe; returns `""` on out-of-bounds or invalid UTF-8).
#[inline]
pub fn read_fixed_str_pack<const N: usize>(words: &[u32], index: usize) -> &str {
    if index >= N || words.len() < N {
        return "";
    }
    let mut off = 0usize;
    for &l in &words[..index] {
        off = off.saturating_add(l as usize);
    }
    let len = words[index] as usize;
    let Some(end) = off.checked_add(len) else {
        return "";
    };
    let bytes = words_as_le_bytes(&words[N..]);
    bytes
        .get(off..end)
        .and_then(|s| core::str::from_utf8(s).ok())
        .unwrap_or("")
}

/// Reads string `index` (`0..N`) from a validated `[len_0, ..., len_{N-1}, bytes_padded...]` pack
/// without re-running UTF-8 validation.
///
/// # Safety
///
/// The caller must guarantee that `words` passed [`validate_fixed_str_pack`] for `N`
/// (typically proven by [`ValidatedWords`]).
#[inline]
pub unsafe fn read_fixed_str_pack_unchecked<const N: usize>(words: &[u32], index: usize) -> &str {
    if index >= N || words.len() < N {
        return "";
    }
    let mut off = 0usize;
    for &l in &words[..index] {
        off = off.saturating_add(l as usize);
    }
    let len = words[index] as usize;
    let Some(end) = off.checked_add(len) else {
        return "";
    };
    let bytes = words_as_le_bytes(&words[N..]);
    let Some(slice) = bytes.get(off..end) else {
        return "";
    };
    // SAFETY: Caller guarantees `words` passed `validate_fixed_str_pack::<N>`.
    unsafe { core::str::from_utf8_unchecked(slice) }
}

/// Writes `N` strings into a compact `[len_0, ..., len_{N-1}, bytes_padded...]` pack.
pub fn write_fixed_str_pack<const N: usize>(
    out: &mut Vec<u32>,
    strs: [&str; N],
    max_per_str: usize,
) -> bool {
    let mut total_bytes = 0usize;
    for s in strs {
        if s.len() > max_per_str || s.len() > u32::MAX as usize {
            return false;
        }
        let Some(next) = total_bytes.checked_add(s.len()) else {
            return false;
        };
        total_bytes = next;
    }
    let payload_words = padded_word_len(total_bytes);
    out.reserve(N + payload_words);
    for s in strs {
        out.push(s.len() as u32);
    }
    let mut word_bytes = [0u8; 4];
    let mut fill = 0usize;
    for s in strs {
        for &b in s.as_bytes() {
            word_bytes[fill] = b;
            fill += 1;
            if fill == 4 {
                out.push(u32::from_le_bytes(word_bytes));
                word_bytes = [0u8; 4];
                fill = 0;
            }
        }
    }
    if fill != 0 {
        out.push(u32::from_le_bytes(word_bytes));
    }
    true
}

/// Sorts and deduplicates `(key, value)` string pairs by key into a shared slice.
pub fn sort_dedup_str_pairs(mut pairs: Vec<(String, String)>) -> std::sync::Arc<[(String, String)]> {
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    pairs.dedup_by(|a, b| a.0 == b.0);
    std::sync::Arc::from(pairs)
}

/// Encodes `(key, value)` string pairs as `[count, (key_str, val_str)*]`, rolling back on overflow.
pub fn write_str_pairs_words(
    out: &mut Vec<u32>,
    pairs: &[(String, String)],
    max_pairs: usize,
    max_str_bytes: usize,
) -> bool {
    if pairs.len() > max_pairs {
        return false;
    }
    let start = out.len();
    out.push(pairs.len() as u32);
    for (k, v) in pairs {
        if !write_str_words(out, k, max_str_bytes) || !write_str_words(out, v, max_str_bytes) {
            out.truncate(start);
            return false;
        }
    }
    true
}

/// Validates a `[count, (key_str, val_str)*]` word buffer against `max_pairs` and `max_str_bytes`.
pub fn validate_str_pairs_words(words: &[u32], max_pairs: usize, max_str_bytes: usize) -> bool {
    let Some(&count_u32) = words.first() else {
        return false;
    };
    let count = count_u32 as usize;
    if count > max_pairs {
        return false;
    }
    let mut pos = 1usize;
    for _ in 0..count {
        if !validate_str_words(words, &mut pos, max_str_bytes)
            || !validate_str_words(words, &mut pos, max_str_bytes)
        {
            return false;
        }
    }
    pos == words.len()
}

/// Zero-copy iterator over a validated `[count, (key_str, val_str)*]` flat resource buffer.
#[derive(Debug, Clone)]
pub struct StrPairsIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> StrPairsIter<'a> {
    /// Creates an iterator over a word buffer previously validated by [`validate_str_pairs_words`].
    ///
    /// # Safety
    ///
    /// `words` must have passed [`validate_str_pairs_words`] with `count == words[0] as usize`
    /// (typically guaranteed by [`ValidatedWords`]).
    #[inline]
    pub unsafe fn new_unchecked(words: &'a [u32], count: usize) -> Self {
        Self { words, pos: 1, remaining: count }
    }
}

impl<'a> Iterator for StrPairsIter<'a> {
    type Item = (&'a str, &'a str);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        // SAFETY: `StrPairsIter::new_unchecked` requires every key/value span passed
        // `validate_str_pairs_words`.
        let k = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
        // SAFETY: Same validated invariant as `k`.
        let v = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
        self.remaining -= 1;
        Some((k, v))
    }
}
