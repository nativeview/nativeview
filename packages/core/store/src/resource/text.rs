//! Flat UTF-8 text resource ([`TextRes`] / [`TextResView`], `nv.res.text`).
//!
//! Layout (`[u32]`, little-endian): `[byte_len: u32, zero_padded_utf8_words...]`, identical to
//! [`crate::write_str_words`] / [`crate::validate_str_words`]. Strict ingress validation guarantees
//! `byte_len <= MAX_TEXT_RES_BYTES`, exact word count, zeroed trailing padding bytes, and valid
//! UTF-8 so [`TextResView::as_str`] is zero-copy and zero-allocation.

use core::fmt;
use core::ops::Deref;
use std::borrow::Cow;

use nativeview_abi::Key64;

use crate::resource::ingress::{
    read_str_words_unchecked, validate_str_words, write_str_words, FlatResource, ValidatedWords,
};

/// Maximum UTF-8 byte length permitted for a [`TextRes`] payload (`256 KiB`).
pub const MAX_TEXT_RES_BYTES: usize = nativeview_abi::NV_RES_TEXT_MAX_BYTES as usize;

/// Owned UTF-8 text value stored as a flat deduplicated [`FlatResource`] (`nv.res.text`).
///
/// Using `Res<TextRes>` instead of inline `Str` occupies 1 table word (instead of 2), reuses
/// `WordOpKind::Resource` + refcounting + `NV02` wire deduplication, and makes text-valued style
/// fields (`Typography::list_marker`, `Typography::text_overflow_token`, and in S0b
/// `Typography::font_family`) patchable in every [`crate::RowPatch`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct TextRes(pub Cow<'static, str>);

impl TextRes {
    /// Creates a [`TextRes`] from a `'static` string slice or owned `String` without copying
    /// static literals.
    #[inline]
    pub fn new(text: impl Into<Cow<'static, str>>) -> Self {
        Self(text.into())
    }

    /// Borrows the underlying UTF-8 string slice.
    #[inline(always)]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Encodes any borrowed `&str` directly into `out` as `[byte_len: u32, utf8_words...]` for
    /// zero-allocation interning via `ResourceStore::try_intern_with` / `RowWriter::put_resource_with`.
    #[inline]
    pub fn write_str(out: &mut Vec<u32>, text: &str) -> bool {
        write_str_words(out, text, MAX_TEXT_RES_BYTES)
    }

    /// Zero-copy validates and decodes canonical LE wire bytes `[byte_len: u32, utf8_words...]`
    /// (such as from `NvRuntimeApi::resource_payload` or `ResourceLookup::resource_payload`).
    #[inline]
    pub fn decode_bytes(bytes: &[u8]) -> Option<&str> {
        if bytes.len() < 4 || (bytes.len() & 3) != 0 {
            return None;
        }
        let byte_len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
        let payload_len = bytes.len() - 4;
        if byte_len > MAX_TEXT_RES_BYTES || byte_len > payload_len {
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
}

impl AsRef<str> for TextRes {
    #[inline(always)]
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl Deref for TextRes {
    type Target = str;

    #[inline(always)]
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl From<&'static str> for TextRes {
    #[inline(always)]
    fn from(s: &'static str) -> Self {
        Self(Cow::Borrowed(s))
    }
}

impl From<String> for TextRes {
    #[inline(always)]
    fn from(s: String) -> Self {
        Self(Cow::Owned(s))
    }
}

impl From<Cow<'static, str>> for TextRes {
    #[inline(always)]
    fn from(s: Cow<'static, str>) -> Self {
        Self(s)
    }
}

impl fmt::Display for TextRes {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Zero-copy borrowed UTF-8 view over ingress-validated flat [`TextRes`] words.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextResView<'a>(&'a [u32]);

impl<'a> TextResView<'a> {
    /// Static empty view (`""`).
    pub const EMPTY: Self = Self(&[0]);

    /// Validates `words` via [`TextRes::validate`] and returns a zero-copy [`TextResView`].
    #[inline]
    pub fn from_words(words: &'a [u32]) -> Option<Self> {
        TextRes::validate(words).then_some(Self(words))
    }

    /// Borrows the validated UTF-8 string directly from `ResourceStore`'s contiguous `u32` slab
    /// with zero copies and zero allocations.
    #[inline(always)]
    pub fn as_str(self) -> &'a str {
        let mut pos = 0usize;
        // SAFETY: `TextResView` can only be constructed from `ValidatedWords<TextRes>`,
        // `Self::from_words`, or `Self::EMPTY` (`&[0]`), all of which pass `validate_str_words`.
        unsafe { read_str_words_unchecked(self.0, &mut pos) }.unwrap_or("")
    }

    /// Borrows the UTF-8 byte slice directly from the slab.
    #[inline(always)]
    pub fn as_bytes(self) -> &'a [u8] {
        self.as_str().as_bytes()
    }

    /// Byte length of the UTF-8 payload.
    #[inline(always)]
    pub const fn len(self) -> usize {
        if self.0.is_empty() {
            0
        } else {
            self.0[0] as usize
        }
    }

    /// Returns `true` when the string has zero bytes.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Underlying flat `u32` words (`[byte_len, utf8_words...]`).
    #[inline(always)]
    pub const fn raw_words(self) -> &'a [u32] {
        self.0
    }
}

impl AsRef<str> for TextResView<'_> {
    #[inline(always)]
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl Deref for TextResView<'_> {
    type Target = str;

    #[inline(always)]
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Debug for TextResView<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("TextResView").field(&self.as_str()).finish()
    }
}

impl fmt::Display for TextResView<'_> {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FlatResource for TextRes {
    const KIND: Key64 = Key64::of("nv.res.text");
    type View<'a> = TextResView<'a>;

    #[inline]
    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        Self::write_str(out, self.as_str())
    }

    #[inline]
    fn validate(words: &[u32]) -> bool {
        let mut pos = 0usize;
        validate_str_words(words, &mut pos, MAX_TEXT_RES_BYTES) && pos == words.len()
    }

    #[inline(always)]
    fn view<'a>(words: ValidatedWords<'a, Self>) -> TextResView<'a> {
        TextResView(words.as_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChangeSet, NodeStore, ResourceId};

    #[test]
    fn text_res_round_trip_ascii_unicode_empty_and_dedup() {
        let mut store = NodeStore::new();
        let cases = ["", "a", "ab", "abc", "abcd", "… more", "Part {n} — 日本語🚀"];
        let mut ids = Vec::new();
        for &s in &cases {
            let mut words = Vec::new();
            assert!(TextRes::write_str(&mut words, s));
            assert!(TextRes::validate(&words));
            let view = TextResView::from_words(&words).expect("valid TextResView");
            assert_eq!(view.as_str(), s);
            assert_eq!(view.len(), s.len());
            assert_eq!(view.is_empty(), s.is_empty());

            let id = store.resources.try_intern(&TextRes::new(s.to_owned())).unwrap();
            let id_dup = store
                .resources
                .try_intern_with::<TextRes>(|out| TextRes::write_str(out, s))
                .unwrap();
            assert_eq!(id, id_dup, "identical TextRes payloads must deduplicate");
            assert_eq!(store.text_res(id), s);
            let (boff, blen) = store.resources.text_res_byte_range(id);
            assert_eq!(blen as usize, s.len());
            if blen > 0 {
                let slab = crate::words_as_le_bytes(store.resources.word_slab());
                assert_eq!(&slab[boff as usize..(boff + blen) as usize], s.as_bytes());
            } else {
                assert_eq!(boff, 0);
            }
            ids.push(id);
        }
        assert_eq!(store.resources.text_res_byte_range(ResourceId::NONE), (0, 0));
        assert_eq!(store.text_res(ResourceId::NONE), "");
        assert_eq!(TextResView::EMPTY.as_str(), "");
        for id in ids {
            store.resources.release(id);
        }
        let mut changes = ChangeSet::default();
        store.tx().commit_into(&mut changes);
    }

    #[test]
    fn text_res_security_rejects_malformed_utf8_lying_length_nonzero_pad_and_oversized() {
        // Empty word slice rejected.
        assert!(!TextRes::validate(&[]));
        assert!(TextResView::from_words(&[]).is_none());

        // Lying byte length: claims 8 bytes with only 1 payload word (4 bytes).
        assert!(!TextRes::validate(&[8, u32::from_le_bytes(*b"abcd")]));
        // Lying byte length: claims 1 byte with 2 payload words (trailing garbage word).
        assert!(!TextRes::validate(&[1, u32::from_le_bytes([b'a', 0, 0, 0]), 0]));
        // Lying byte length: claims 0 bytes with trailing payload word.
        assert!(!TextRes::validate(&[0, 0]));
        // u32::MAX overflow guard.
        assert!(!TextRes::validate(&[u32::MAX, 0]));

        // Non-zero trailing padding byte (canonical hash smuggling).
        assert!(!TextRes::validate(&[1, u32::from_le_bytes([b'a', 0xFF, 0, 0])]));
        assert!(!TextRes::validate(&[2, u32::from_le_bytes([b'a', b'b', 0, 0x01])]));
        assert!(!TextRes::validate(&[3, u32::from_le_bytes([b'a', b'b', b'c', 0x80])]));

        // Invalid UTF-8 sequences (lone continuation, invalid start byte, truncated multi-byte, overlong).
        assert!(!TextRes::validate(&[1, u32::from_le_bytes([0x80, 0, 0, 0])]));
        assert!(!TextRes::validate(&[1, u32::from_le_bytes([0xFF, 0, 0, 0])]));
        assert!(!TextRes::validate(&[2, u32::from_le_bytes([0xC3, 0x28, 0, 0])]));
        assert!(!TextRes::validate(&[2, u32::from_le_bytes([0xC0, 0xAF, 0, 0])]));
        assert!(!TextRes::validate(&[3, u32::from_le_bytes([0xE2, 0x82, 0x28, 0])]));

        // Oversized payload > MAX_TEXT_RES_BYTES rejected both on encode and validate.
        let mut out = Vec::new();
        let big = "a".repeat(MAX_TEXT_RES_BYTES + 1);
        assert!(!TextRes::write_str(&mut out, &big));
        assert!(out.is_empty(), "failed encode must not mutate out");

        let oversized_words = vec![0x6161_6161u32; (MAX_TEXT_RES_BYTES + 4) / 4];
        let mut hostile = Vec::with_capacity(1 + oversized_words.len());
        hostile.push((MAX_TEXT_RES_BYTES + 1) as u32);
        hostile.extend_from_slice(&oversized_words);
        assert!(!TextRes::validate(&hostile));

        // Exact MAX_TEXT_RES_BYTES boundary passes.
        let exact = "a".repeat(MAX_TEXT_RES_BYTES);
        assert!(TextRes::write_str(&mut out, &exact));
        assert!(TextRes::validate(&out));
    }
}
