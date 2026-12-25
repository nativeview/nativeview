//! Zero-copy borrowed [`AnimatedIconPack`], owned [`OwnedAnimatedIconPack`], and zero-allocation
//! word-aligned [`StaticAnimatedIconPack`] readers over `NVAP` v1 binary packs.

use std::collections::HashSet;
use std::sync::Arc;

use nativeview_codec::ByteReader;
use nativeview_hash::Key64;
use nativeview_lottie::{validate_lottie_words, LottieAsset};

use crate::def::ResolvedAnimatedIcon;
use crate::format::{
    parse_header_bytes, parse_metadata, read_index_entry_bytes, read_name_at,
    AnimatedIconIndexEntry, AnimatedIconPackError, AnimatedIconPackHeader, AnimatedIconPackInfo,
    NVAP_INDEX_ENTRY_BYTES,
};
use crate::{icon_key, icon_key_parts};

/// Zero-copy borrowed reader over an `NVAP` v1 binary animated icon pack (`&[u8]`).
///
/// Validates header, XXH64 seal, metadata, strictly ascending index keys, bounds, name offsets,
/// and every unique `nv.res.lottie` (`NVLT` v2) blob via `nativeview_lottie::validate_lottie_words`.
#[derive(Debug, Clone, Copy)]
pub struct AnimatedIconPack<'a> {
    bytes: &'a [u8],
    header: AnimatedIconPackHeader,
    info: AnimatedIconPackInfo<'a>,
}

impl<'a> AnimatedIconPack<'a> {
    /// Strictly validates and opens an `NVAP` v1 pack from raw bytes.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, AnimatedIconPackError> {
        let header = parse_header_bytes(bytes)?;
        let meta = &bytes[header.meta_offset as usize
            ..header.meta_offset as usize + header.meta_len.as_usize()];
        let info = parse_metadata(meta, header.icon_count, header.has_names())?;
        let names = if header.has_names() {
            &bytes[header.names_offset as usize
                ..header.names_offset as usize + header.names_len.as_usize()]
        } else {
            &[]
        };

        let mut prev_key: Option<u64> = None;
        let mut validated_blobs: HashSet<(u32, u32)> = HashSet::new();
        let mut blob_scratch: Vec<u32> = Vec::new();
        for i in 0..header.icon_count as usize {
            let off = header.index_offset as usize + i * NVAP_INDEX_ENTRY_BYTES;
            let entry = read_index_entry_bytes(bytes, off)
                .ok_or(AnimatedIconPackError::InvalidIndexEntry)?;
            if let Some(prev) = prev_key
                && entry.key.0 <= prev
            {
                return Err(AnimatedIconPackError::UnsortedOrDuplicateKey);
            }
            prev_key = Some(entry.key.0);
            validate_entry(entry, header, names)?;
            let range = (entry.word_offset, entry.word_len.get());
            if validated_blobs.insert(range) {
                let byte_start = header.blobs_offset as usize + (entry.word_offset as usize) * 4;
                let byte_len = entry.word_len.as_usize() * 4;
                let slice = bytes
                    .get(byte_start..byte_start + byte_len)
                    .ok_or(AnimatedIconPackError::InvalidIndexEntry)?;
                blob_scratch.clear();
                ByteReader::new(slice)
                    .read_u32_words_into(entry.word_len.as_usize(), &mut blob_scratch)
                    .map_err(|_| AnimatedIconPackError::InvalidLottieBlob)?;
                if !validate_lottie_words(&blob_scratch) {
                    return Err(AnimatedIconPackError::InvalidLottieBlob);
                }
            }
        }
        Ok(Self {
            bytes,
            header,
            info,
        })
    }

    /// Returns the decoded `NVAP` v1 file header.
    #[inline]
    #[must_use]
    pub const fn header(&self) -> AnimatedIconPackHeader {
        self.header
    }

    /// Returns the pack's decoded metadata (`prefix`, license, author, version).
    #[inline]
    #[must_use]
    pub const fn info(&self) -> AnimatedIconPackInfo<'a> {
        self.info
    }

    /// Returns the collection prefix (e.g. `"generative-icons"`).
    #[inline]
    #[must_use]
    pub const fn prefix(&self) -> &'a str {
        self.info.prefix
    }

    /// Returns the number of animated icons indexed in this pack.
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.header.icon_count as usize
    }

    /// Returns `true` if this pack contains zero icons.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.header.icon_count == 0
    }

    /// Returns the underlying validated `NVAP` byte slice.
    #[inline]
    #[must_use]
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Copies this entire validated pack into the word layout used by [`StaticAnimatedIconPack`].
    #[must_use]
    pub fn to_words(self) -> Vec<u32> {
        let mut words = Vec::with_capacity(self.bytes.len() / 4);
        let _ = ByteReader::new(self.bytes)
            .read_u32_words_into(self.bytes.len() / 4, &mut words);
        words
    }

    /// O(log N) binary search for `key` (`Key64::of("prefix:name")`), zero allocations.
    #[inline]
    #[must_use]
    pub fn lookup_entry(&self, key: Key64) -> Option<AnimatedIconIndexEntry> {
        let mut lo = 0usize;
        let mut hi = self.header.icon_count as usize;
        let base = self.header.index_offset as usize;
        while lo < hi {
            let mid = lo + ((hi - lo) >> 1);
            let entry =
                read_index_entry_bytes(self.bytes, base + mid * NVAP_INDEX_ENTRY_BYTES)?;
            if entry.key.0 == key.0 {
                return Some(entry);
            }
            if entry.key.0 < key.0 {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        None
    }

    /// Looks up by short name (e.g. `"heart"`), zero allocations.
    #[inline]
    #[must_use]
    pub fn lookup_name(&self, short_name: &str) -> Option<AnimatedIconIndexEntry> {
        self.lookup_entry(icon_key_parts(self.info.prefix, short_name))
    }

    /// Looks up by full `"<prefix>:<name>"` identifier, zero allocations.
    #[inline]
    #[must_use]
    pub fn lookup_id(&self, full_id: &str) -> Option<AnimatedIconIndexEntry> {
        self.lookup_entry(icon_key(full_id))
    }

    /// Copies the canonical `nv.res.lottie` (`NVLT` v2) `u32` words for `entry` into `out`,
    /// reusing `out`'s capacity for zero steady-state allocations.
    pub fn read_words_into(&self, entry: AnimatedIconIndexEntry, out: &mut Vec<u32>) -> bool {
        let byte_start = self.header.blobs_offset as usize + (entry.word_offset as usize) * 4;
        let byte_len = entry.word_len.as_usize() * 4;
        let Some(slice) = self.bytes.get(byte_start..byte_start + byte_len) else {
            return false;
        };
        out.clear();
        ByteReader::new(slice)
            .read_u32_words_into(entry.word_len.as_usize(), out)
            .is_ok()
    }

    /// Resolves `key` into a validated [`ResolvedAnimatedIcon`].
    #[must_use]
    pub fn get_key(&self, key: Key64) -> Option<ResolvedAnimatedIcon> {
        let entry = self.lookup_entry(key)?;
        self.decode_entry(entry)
    }

    /// Resolves a short name (e.g. `"heart"`) into a [`ResolvedAnimatedIcon`].
    #[inline]
    #[must_use]
    pub fn get_name(&self, short_name: &str) -> Option<ResolvedAnimatedIcon> {
        self.get_key(icon_key_parts(self.info.prefix, short_name))
    }

    /// Resolves a full `"<prefix>:<name>"` identifier into a [`ResolvedAnimatedIcon`].
    #[inline]
    #[must_use]
    pub fn get(&self, full_id: &str) -> Option<ResolvedAnimatedIcon> {
        self.get_key(icon_key(full_id))
    }

    /// Decodes a located [`AnimatedIconIndexEntry`] into a validated [`ResolvedAnimatedIcon`].
    #[must_use]
    pub fn decode_entry(&self, entry: AnimatedIconIndexEntry) -> Option<ResolvedAnimatedIcon> {
        let mut words = Vec::with_capacity(entry.word_len.as_usize());
        if !self.read_words_into(entry, &mut words) {
            return None;
        }
        let asset = LottieAsset::from_words(&words)?;
        Some(ResolvedAnimatedIcon::new(asset, entry.flags))
    }

    /// Iterates over every `(short_name, AnimatedIconIndexEntry)` in the pack (empty if
    /// `!has_names`).
    pub fn iter_names(&self) -> impl Iterator<Item = (&'a str, AnimatedIconIndexEntry)> + '_ {
        let names = if self.header.has_names() {
            &self.bytes[self.header.names_offset as usize
                ..self.header.names_offset as usize + self.header.names_len.as_usize()]
        } else {
            &[]
        };
        let count = if self.header.has_names() {
            self.header.icon_count as usize
        } else {
            0
        };
        let base = self.header.index_offset as usize;
        (0..count).filter_map(move |i| {
            let entry = read_index_entry_bytes(self.bytes, base + i * NVAP_INDEX_ENTRY_BYTES)?;
            let name = read_name_at(names, entry.name_offset)?;
            Some((name, entry))
        })
    }

    /// Returns up to `limit` closest short icon names to `query` (Levenshtein distance <= 3) for
    /// compile-time typo diagnostics and CLI search.
    #[must_use]
    pub fn suggest(&self, query: &str, limit: usize) -> Vec<&'a str> {
        if !self.header.has_names() || limit == 0 {
            return Vec::new();
        }
        let mut scored: Vec<(usize, &'a str)> = self
            .iter_names()
            .filter_map(|(name, _)| {
                let d = edit_distance_bounded(query.as_bytes(), name.as_bytes(), 3)?;
                Some((d, name))
            })
            .collect();
        scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
        scored.truncate(limit);
        scored.into_iter().map(|(_, n)| n).collect()
    }
}

/// Owned, cheaply cloneable `Arc<[u8]>` wrapper around a validated `NVAP` v1 binary pack.
#[derive(Debug, Clone)]
pub struct OwnedAnimatedIconPack {
    bytes: Arc<[u8]>,
    header: AnimatedIconPackHeader,
    prefix: Arc<str>,
}

impl OwnedAnimatedIconPack {
    /// Strictly validates and wraps raw `NVAP` v1 bytes in an [`OwnedAnimatedIconPack`].
    pub fn from_bytes(bytes: impl Into<Arc<[u8]>>) -> Result<Self, AnimatedIconPackError> {
        let bytes: Arc<[u8]> = bytes.into();
        let pack = AnimatedIconPack::parse(&bytes)?;
        let header = pack.header();
        let prefix: Arc<str> = Arc::from(pack.prefix());
        Ok(Self {
            bytes,
            header,
            prefix,
        })
    }

    /// Borrows this pack as a zero-copy [`AnimatedIconPack`].
    #[inline]
    #[must_use]
    pub fn as_pack(&self) -> AnimatedIconPack<'_> {
        let meta = &self.bytes[self.header.meta_offset as usize
            ..self.header.meta_offset as usize + self.header.meta_len.as_usize()];
        let info = parse_metadata(meta, self.header.icon_count, self.header.has_names())
            .unwrap_or(AnimatedIconPackInfo {
                prefix: &self.prefix,
                license_spdx: "",
                author: "",
                version: "",
                icon_count: self.header.icon_count,
                has_names: self.header.has_names(),
            });
        AnimatedIconPack {
            bytes: &self.bytes,
            header: self.header,
            info,
        }
    }

    /// Returns the collection prefix.
    #[inline]
    #[must_use]
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// Returns the backing `NVAP` buffer size in bytes.
    #[inline]
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.bytes.len()
    }

    /// Resolves `key` into a validated [`ResolvedAnimatedIcon`].
    #[inline]
    #[must_use]
    pub fn get_key(&self, key: Key64) -> Option<ResolvedAnimatedIcon> {
        self.as_pack().get_key(key)
    }

    /// Resolves a full `"<prefix>:<name>"` identifier into a [`ResolvedAnimatedIcon`].
    #[inline]
    #[must_use]
    pub fn get(&self, full_id: &str) -> Option<ResolvedAnimatedIcon> {
        self.as_pack().get(full_id)
    }

    /// Resolves a short icon name into a [`ResolvedAnimatedIcon`].
    #[inline]
    #[must_use]
    pub fn get_name(&self, short_name: &str) -> Option<ResolvedAnimatedIcon> {
        self.as_pack().get_name(short_name)
    }
}

pub(crate) fn validate_entry_bounds(
    entry: AnimatedIconIndexEntry,
    header: AnimatedIconPackHeader,
) -> Result<(), AnimatedIconPackError> {
    if !entry.flags.is_valid() || entry.word_len.get() == 0 {
        return Err(AnimatedIconPackError::InvalidIndexEntry);
    }
    let end = entry
        .word_offset
        .checked_add(entry.word_len.get())
        .ok_or(AnimatedIconPackError::InvalidIndexEntry)?;
    if end > header.blob_word_count {
        return Err(AnimatedIconPackError::InvalidIndexEntry);
    }
    Ok(())
}

fn validate_entry(
    entry: AnimatedIconIndexEntry,
    header: AnimatedIconPackHeader,
    names: &[u8],
) -> Result<(), AnimatedIconPackError> {
    validate_entry_bounds(entry, header)?;
    if header.has_names() && read_name_at(names, entry.name_offset).is_none() {
        return Err(AnimatedIconPackError::InvalidIndexEntry);
    }
    Ok(())
}

/// Bounded Levenshtein edit distance returning `None` when distance exceeds `max_dist`.
pub(crate) fn edit_distance_bounded(a: &[u8], b: &[u8], max_dist: usize) -> Option<usize> {
    if a.len().abs_diff(b.len()) > max_dist {
        return None;
    }
    let cols = b.len() + 1;
    let mut prev = [0usize; 129];
    let mut curr = [0usize; 129];
    if cols > prev.len() {
        return None;
    }
    for (j, slot) in prev[..cols].iter_mut().enumerate() {
        *slot = j;
    }
    for (i, &ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        let mut row_min = curr[0];
        for (j, &cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            let v = (prev[j + 1] + 1).min(curr[j] + 1).min(sub);
            curr[j + 1] = v;
            row_min = row_min.min(v);
        }
        if row_min > max_dist {
            return None;
        }
        prev[..cols].copy_from_slice(&curr[..cols]);
    }
    (prev[b.len()] <= max_dist).then_some(prev[b.len()])
}
