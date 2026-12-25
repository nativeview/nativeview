//! Zero-allocation, 4-byte word-aligned static `NVAP` v1 pack reader ([`StaticAnimatedIconPack`]).

use std::collections::HashSet;

use nativeview_hash::Key64;
use nativeview_lottie::{
    compute_lottie_resource_hash, validate_lottie_words, BakedLottieWords, LottieAsset,
};

use crate::def::{AnimatedIconFlags, ResolvedAnimatedIcon};
use crate::format::{
    parse_header_words, parse_header_words_const, parse_metadata, read_index_entry_words,
    AnimatedIconPackError, AnimatedIconPackHeader, ByteLen, MAX_ICON_NAME_BYTES,
    NVAP_INDEX_ENTRY_WORDS,
};
use crate::pack::{edit_distance_bounded, validate_entry_bounds};
use crate::{icon_key, icon_key_parts};

/// Zero-allocation, 4-byte word-aligned static `NVAP` v1 pack (`&'static [u32]`).
///
/// Embedded via `nativeview_animated_icons_macros::animated_icon_pack!`: every dynamic lookup
/// (`get`, `get_key`, `get_name`, `get_words`) returns a `&'static [u32]`-backed [`LottieAsset`]
/// with **zero heap allocations** and **zero byte copies**.
#[derive(Debug, Clone, Copy)]
pub struct StaticAnimatedIconPack {
    words: &'static [u32],
    header: AnimatedIconPackHeader,
    prefix: &'static str,
    blobs_validated: bool,
}

const fn validate_static_words_const(
    words: &'static [u32],
    prefix: &'static str,
) -> AnimatedIconPackHeader {
    let maybe = parse_header_words_const(words);
    assert!(maybe.is_some(), "invalid static NVAP animated icon pack words");
    let header = match maybe {
        Some(h) => h,
        None => AnimatedIconPackHeader {
            version: 0,
            flags: 0,
            icon_count: 0,
            meta_offset: 0,
            meta_len: ByteLen::ZERO,
            index_offset: 0,
            names_offset: 0,
            names_len: ByteLen::ZERO,
            blobs_offset: 0,
            blob_word_count: 0,
            pack_hash: 0,
        },
    };
    let meta_off = header.meta_offset as usize;
    let meta_len = header.meta_len.as_usize();
    assert!(meta_len >= 2, "corrupt NVAP metadata");
    let pbytes = prefix.as_bytes();
    let stored_len = (words[meta_off / 4] & 0xFFFF) as usize;
    assert!(
        stored_len == pbytes.len() && 2 + stored_len <= meta_len,
        "NVAP static pack prefix length mismatch"
    );
    let mut k = 0usize;
    while k < stored_len {
        let abs = meta_off + 2 + k;
        let b = ((words[abs / 4] >> ((abs % 4) * 8)) & 0xFF) as u8;
        assert!(b == pbytes[k], "NVAP static pack prefix mismatch");
        k += 1;
    }
    let base = header.index_offset as usize / 4;
    let count = header.icon_count as usize;
    let mut prev_set = false;
    let mut prev_key = 0u64;
    let mut i = 0usize;
    while i < count {
        let w_idx = base + i * NVAP_INDEX_ENTRY_WORDS;
        let key = (words[w_idx] as u64) | ((words[w_idx + 1] as u64) << 32);
        let word_off = words[w_idx + 2];
        let word_len = words[w_idx + 3];
        let flags = AnimatedIconFlags(words[w_idx + 4]);
        assert!(
            !prev_set || key > prev_key,
            "unsorted or duplicate NVAP index key"
        );
        assert!(flags.is_valid() && word_len > 0, "invalid NVAP index entry");
        assert!(
            word_off as u64 + word_len as u64 <= header.blob_word_count as u64,
            "NVAP index entry out of blob bounds"
        );
        prev_set = true;
        prev_key = key;
        i += 1;
    }
    header
}

impl StaticAnimatedIconPack {
    /// Compile-time `const fn` constructor over a 4-byte-aligned `NVAP` v1 word buffer.
    ///
    /// Validates header, section layout, XXH64 seal, metadata prefix, sorted index keys, flags,
    /// and blob bounds at compile time (panics on invalid packs, failing const-eval).
    #[must_use]
    pub const fn from_static_words_const(words: &'static [u32], prefix: &'static str) -> Self {
        let header = validate_static_words_const(words, prefix);
        Self {
            words,
            header,
            prefix,
            blobs_validated: false,
        }
    }

    /// Host-validated compile-time constructor emitted by `animated_icon_pack!()`.
    ///
    /// # Safety
    /// Every `NVLT` v2 blob referenced by `words`'s index must have already passed
    /// `nativeview_lottie::validate_lottie_words`.
    #[doc(hidden)]
    #[must_use]
    pub const unsafe fn from_baked_words_const(
        words: &'static [u32],
        prefix: &'static str,
    ) -> Self {
        let header = validate_static_words_const(words, prefix);
        Self {
            words,
            header,
            prefix,
            blobs_validated: true,
        }
    }

    /// Strictly validates and wraps a `'static` aligned `NVAP` v1 word buffer, verifying header,
    /// metadata prefix, sorted keys, bounds, and every `nv.res.lottie` blob.
    pub fn from_static_words(
        words: &'static [u32],
        prefix: &'static str,
    ) -> Result<Self, AnimatedIconPackError> {
        let header = parse_header_words(words)?;
        let meta_start = header.meta_offset as usize / 4;
        let meta_words = header.meta_len.as_usize().div_ceil(4);
        let mut meta_buf = Vec::with_capacity(meta_words * 4);
        for &w in words
            .get(meta_start..meta_start + meta_words)
            .ok_or(AnimatedIconPackError::BadSectionLayout("meta word range"))?
        {
            meta_buf.extend_from_slice(&w.to_le_bytes());
        }
        meta_buf.truncate(header.meta_len.as_usize());
        let info = parse_metadata(&meta_buf, header.icon_count, header.has_names())?;
        if info.prefix != prefix {
            return Err(AnimatedIconPackError::CorruptMetadata(format!(
                "prefix mismatch: expected {prefix:?}, pack has {:?}",
                info.prefix
            )));
        }
        let index_word_base = header.index_offset as usize / 4;
        let blob_word_base = header.blobs_offset as usize / 4;
        let mut prev_key: Option<u64> = None;
        let mut validated_blobs: HashSet<(u32, u32)> = HashSet::new();
        for i in 0..header.icon_count as usize {
            let entry =
                read_index_entry_words(words, index_word_base + i * NVAP_INDEX_ENTRY_WORDS)
                    .ok_or(AnimatedIconPackError::InvalidIndexEntry)?;
            if let Some(prev) = prev_key
                && entry.key.0 <= prev
            {
                return Err(AnimatedIconPackError::UnsortedOrDuplicateKey);
            }
            prev_key = Some(entry.key.0);
            validate_entry_bounds(entry, header)?;
            let range = (entry.word_offset, entry.word_len.get());
            if validated_blobs.insert(range) {
                let start = blob_word_base + entry.word_offset as usize;
                let end = start + entry.word_len.as_usize();
                let slice = words
                    .get(start..end)
                    .ok_or(AnimatedIconPackError::InvalidIndexEntry)?;
                if !validate_lottie_words(slice) {
                    return Err(AnimatedIconPackError::InvalidLottieBlob);
                }
            }
        }
        Ok(Self {
            words,
            header,
            prefix,
            blobs_validated: true,
        })
    }

    /// Returns the collection prefix.
    #[inline]
    #[must_use]
    pub const fn prefix(self) -> &'static str {
        self.prefix
    }

    /// Returns the number of icons indexed in this static pack.
    #[inline]
    #[must_use]
    pub const fn len(self) -> usize {
        self.header.icon_count as usize
    }

    /// Returns `true` if this static pack contains zero icons.
    #[inline]
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.header.icon_count == 0
    }

    /// O(log N) binary search returning `(&'static [u32], AnimatedIconFlags)` with **zero heap
    /// allocations**.
    #[inline]
    #[must_use]
    pub fn get_words(self, key: Key64) -> Option<(&'static [u32], AnimatedIconFlags)> {
        let mut lo = 0usize;
        let mut hi = self.header.icon_count as usize;
        let base = self.header.index_offset as usize / 4;
        while lo < hi {
            let mid = lo + ((hi - lo) >> 1);
            let entry = read_index_entry_words(self.words, base + mid * NVAP_INDEX_ENTRY_WORDS)?;
            if entry.key.0 == key.0 {
                let blob_base =
                    self.header.blobs_offset as usize / 4 + entry.word_offset as usize;
                let slice = self
                    .words
                    .get(blob_base..blob_base + entry.word_len.as_usize())?;
                return Some((slice, entry.flags));
            }
            if entry.key.0 < key.0 {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        None
    }

    /// O(log N) lookup returning a zero-allocation `&'static [u32]`-backed [`ResolvedAnimatedIcon`].
    #[inline]
    #[must_use]
    pub fn get_key(self, key: Key64) -> Option<ResolvedAnimatedIcon> {
        let (slice, flags) = self.get_words(key)?;
        let asset = if self.blobs_validated {
            let hash = compute_lottie_resource_hash(slice);
            // SAFETY: Every blob in `self.words` already passed `validate_lottie_words` during
            // `from_static_words` or proc-macro host validation (`from_baked_words_const`), and
            // `hash` matches `LottieAsset::KIND.0`.
            LottieAsset::from_baked_words(unsafe { BakedLottieWords::new_unchecked(slice, hash) })
        } else {
            LottieAsset::from_static_words(slice)?
        };
        Some(ResolvedAnimatedIcon::new(asset, flags))
    }

    /// Zero-allocation lookup by short name (e.g. `"heart"`).
    #[inline]
    #[must_use]
    pub fn get_name(self, short_name: &str) -> Option<ResolvedAnimatedIcon> {
        self.get_key(icon_key_parts(self.prefix, short_name))
    }

    /// Zero-allocation lookup by full `"<prefix>:<name>"` identifier.
    #[inline]
    #[must_use]
    pub fn get(self, full_id: &str) -> Option<ResolvedAnimatedIcon> {
        self.get_key(icon_key(full_id))
    }

    /// Returns all short icon names stored in this static pack (empty if compiled without names).
    #[must_use]
    pub fn list_names(self) -> Vec<String> {
        if !self.header.has_names() {
            return Vec::new();
        }
        let count = self.header.icon_count as usize;
        let base = self.header.index_offset as usize / 4;
        let mut out = Vec::with_capacity(count);
        let mut buf = [0u8; MAX_ICON_NAME_BYTES];
        for i in 0..count {
            if let Some(entry) =
                read_index_entry_words(self.words, base + i * NVAP_INDEX_ENTRY_WORDS)
                && let Some(name) =
                    read_name_from_words(self.words, self.header, entry.name_offset, &mut buf)
            {
                out.push(name.to_owned());
            }
        }
        out
    }

    /// Returns up to `limit` closest short icon names to `query` (Levenshtein distance <= 3).
    #[must_use]
    pub fn suggest(self, query: &str, limit: usize) -> Vec<String> {
        if !self.header.has_names() || limit == 0 {
            return Vec::new();
        }
        let count = self.header.icon_count as usize;
        let base = self.header.index_offset as usize / 4;
        let mut buf = [0u8; MAX_ICON_NAME_BYTES];
        let mut scored: Vec<(usize, String)> = Vec::new();
        for i in 0..count {
            if let Some(entry) =
                read_index_entry_words(self.words, base + i * NVAP_INDEX_ENTRY_WORDS)
                && let Some(name) =
                    read_name_from_words(self.words, self.header, entry.name_offset, &mut buf)
                && let Some(d) = edit_distance_bounded(query.as_bytes(), name.as_bytes(), 3)
            {
                scored.push((d, name.to_owned()));
            }
        }
        scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        scored.truncate(limit);
        scored.into_iter().map(|(_, n)| n).collect()
    }
}

fn read_name_from_words<'a>(
    words: &[u32],
    header: AnimatedIconPackHeader,
    name_offset: u32,
    buf: &'a mut [u8; MAX_ICON_NAME_BYTES],
) -> Option<&'a str> {
    let names_start = header.names_offset as usize;
    let names_end = names_start.checked_add(header.names_len.as_usize())?;
    let abs = names_start.checked_add(name_offset as usize)?;
    let byte_at = |pos: usize| -> Option<u8> {
        let w = *words.get(pos / 4)?;
        Some(((w >> ((pos % 4) * 8)) & 0xFF) as u8)
    };
    if abs.checked_add(2)? > names_end {
        return None;
    }
    let len = u16::from_le_bytes([byte_at(abs)?, byte_at(abs + 1)?]) as usize;
    if len == 0 || len > MAX_ICON_NAME_BYTES || abs + 2 + len > names_end {
        return None;
    }
    for (i, slot) in buf[..len].iter_mut().enumerate() {
        *slot = byte_at(abs + 2 + i)?;
    }
    std::str::from_utf8(&buf[..len]).ok()
}
