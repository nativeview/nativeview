//! Zero-copy borrowed [`AnimatedIconPack`], owned [`OwnedAnimatedIconPack`], and zero-allocation
//! word-aligned [`StaticAnimatedIconPack`] readers over `NVAP` v1 binary packs.

use std::collections::HashSet;
use std::sync::Arc;

use nativeview_codec::ByteReader;
use nativeview_hash::Key64;
use nativeview_lottie::{validate_lottie_words, LottieAsset};
use nativeview_resources::word_pack::{
    iter_pack_names_typed, suggest_pack_names_in, WordPackHeaderLayout,
};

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
        nativeview_resources::word_pack::read_pack_entry_words_into(
            self.bytes,
            self.header.blobs_offset,
            entry.into(),
            out,
        )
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
        iter_pack_names_typed(self.bytes, self.header.names_span())
    }

    /// Returns up to `limit` closest short icon names to `query` (Levenshtein distance <= 3) for
    /// compile-time typo diagnostics and CLI search.
    #[must_use]
    pub fn suggest(&self, query: &str, limit: usize) -> Vec<&'a str> {
        suggest_pack_names_in(self.bytes, self.header.names_span(), query, limit)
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
        let (bytes, header, prefix) =
            nativeview_resources::word_pack::parse_owned_pack::<AnimatedIconPack<'static>>(bytes)?;
        Ok(Self { bytes, header, prefix })
    }

    /// Borrows this pack as a zero-copy [`AnimatedIconPack`].
    #[inline]
    #[must_use]
    pub fn as_pack(&self) -> AnimatedIconPack<'_> {
        let info = AnimatedIconPackInfo::from(nativeview_resources::word_pack::owned_pack_meta(
            &self.bytes,
            self.header.meta_offset,
            self.header.meta_len.as_usize(),
            self.header.icon_count,
            self.header.has_names(),
            &self.prefix,
        ));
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
#[inline]
pub(crate) fn edit_distance_bounded(a: &[u8], b: &[u8], max_dist: usize) -> Option<usize> {
    nativeview_resources::word_pack::edit_distance_bounded(a, b, max_dist)
}

impl nativeview_resources::word_pack::WordPackLookup for AnimatedIconPack<'_> {
    #[inline]
    fn pack_prefix(&self) -> &str {
        self.prefix()
    }

    #[inline]
    fn pack_has_names(&self) -> bool {
        self.info().has_names
    }

    fn pack_names(&self) -> Vec<&str> {
        self.iter_names().map(|(n, _)| n).collect()
    }

    fn lookup_raw_name(&self, short_name: &str) -> Option<nativeview_resources::word_pack::RawPackIndexEntry> {
        self.lookup_name(short_name).map(Into::into)
    }

    fn read_raw_words_into(&self, entry: nativeview_resources::word_pack::RawPackIndexEntry, out: &mut Vec<u32>) -> bool {
        self.read_words_into(AnimatedIconIndexEntry::from(entry), out)
    }

    fn suggest_raw(&self, query: &str, limit: usize) -> Vec<&str> {
        self.suggest(query, limit)
    }

    fn into_pack_words(self) -> Vec<u32> {
        self.to_words()
    }
}

impl nativeview_resources::word_pack::WordPackFormat for AnimatedIconPack<'static> {
    type Pack<'a> = AnimatedIconPack<'a>;
    type Header = AnimatedIconPackHeader;
    type Error = AnimatedIconPackError;

    fn parse(bytes: &[u8]) -> Result<Self::Pack<'_>, Self::Error> {
        AnimatedIconPack::parse(bytes)
    }

    #[inline]
    fn header_of(pack: &Self::Pack<'_>) -> Self::Header {
        pack.header()
    }
}
