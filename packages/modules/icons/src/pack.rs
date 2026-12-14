//! Zero-copy borrowed [`IconPack`], owned [`OwnedIconPack`], and zero-allocation
//! word-aligned [`StaticIconPack`] readers over `NVIP` v1 binary packs.

use std::sync::Arc;

use nativeview_codec::ByteReader;
use nativeview_hash::Key64;
use nativeview_svg::SvgPicture;

use crate::def::{IconFlags, ResolvedIcon};
use crate::format::{
    parse_header_bytes, parse_header_words, parse_header_words_const, parse_metadata,
    read_index_entry_bytes, read_index_entry_words, read_name_at, IconIndexEntry, IconPackError,
    IconPackHeader, IconPackInfo, NVIP_INDEX_ENTRY_BYTES, NVIP_INDEX_ENTRY_WORDS,
};
use crate::{icon_key, icon_key_parts};

/// Zero-copy borrowed reader over an `NVIP` v1 binary icon pack (`&[u8]`).
///
/// Opening a pack allocates zero heap memory; lookups run in O(log N) binary search over the
/// sorted `Key64` index.
#[derive(Debug, Clone, Copy)]
pub struct IconPack<'a> {
    bytes: &'a [u8],
    header: IconPackHeader,
    info: IconPackInfo<'a>,
}

impl<'a> IconPack<'a> {
    /// Validates and opens an `NVIP` v1 pack from raw bytes without allocating.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, IconPackError> {
        let header = parse_header_bytes(bytes)?;
        let meta = &bytes[header.meta_offset as usize..header.meta_offset as usize + header.meta_len.as_usize()];
        let info = parse_metadata(meta, header.icon_count, header.has_names())?;
        let names = if header.has_names() {
            &bytes[header.names_offset as usize..header.names_offset as usize + header.names_len.as_usize()]
        } else {
            &[]
        };
        let mut prev_key: Option<u64> = None;
        for i in 0..header.icon_count as usize {
            let off = header.index_offset as usize + i * NVIP_INDEX_ENTRY_BYTES;
            let entry = read_index_entry_bytes(bytes, off).ok_or(IconPackError::InvalidIndexEntry)?;
            if let Some(prev) = prev_key
                && entry.key.0 <= prev
            {
                return Err(IconPackError::UnsortedOrDuplicateKey);
            }
            prev_key = Some(entry.key.0);
            validate_entry(entry, header, names)?;
        }
        Ok(Self { bytes, header, info })
    }

    /// Returns the decoded `NVIP` v1 file header.
    #[inline]
    pub const fn header(&self) -> IconPackHeader {
        self.header
    }

    /// Returns the pack's decoded metadata (`prefix`, license, author, version).
    #[inline]
    pub const fn info(&self) -> IconPackInfo<'a> {
        self.info
    }

    /// Returns the Iconify collection prefix (e.g. `"lucide"`).
    #[inline]
    pub const fn prefix(&self) -> &'a str {
        self.info.prefix
    }

    /// Returns the number of icons indexed in this pack.
    #[inline]
    pub const fn len(&self) -> usize {
        self.header.icon_count as usize
    }

    /// Returns `true` if this pack contains zero icons.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.header.icon_count == 0
    }

    /// Returns the underlying validated `NVIP` byte slice.
    #[inline]
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Copies this entire validated pack into the word layout used by [`StaticIconPack`].
    pub fn to_words(self) -> Vec<u32> {
        let mut words = Vec::new();
        ByteReader::new(self.bytes)
            .read_u32_words_into(self.bytes.len() / 4, &mut words)
            .expect("validated NVIP length is a multiple of four");
        words
    }

    /// O(log N) binary search for `key` (`Key64::of("prefix:name")`), zero allocations.
    #[inline]
    pub fn lookup_entry(&self, key: Key64) -> Option<IconIndexEntry> {
        let mut lo = 0usize;
        let mut hi = self.header.icon_count as usize;
        let base = self.header.index_offset as usize;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let entry = read_index_entry_bytes(self.bytes, base + mid * NVIP_INDEX_ENTRY_BYTES)?;
            if entry.key.0 == key.0 {
                return Some(entry);
            } else if entry.key.0 < key.0 {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        None
    }

    /// Looks up by short name (e.g., `"search"` inside the `"lucide"` pack), zero allocations.
    #[inline]
    pub fn lookup_name(&self, short_name: &str) -> Option<IconIndexEntry> {
        self.lookup_entry(icon_key_parts(self.info.prefix, short_name))
    }

    /// Looks up by full `"<prefix>:<name>"` identifier, zero allocations.
    #[inline]
    pub fn lookup_id(&self, full_id: &str) -> Option<IconIndexEntry> {
        self.lookup_entry(icon_key(full_id))
    }

    /// Copies the canonical `nv.res.svg_picture` `u32` words for `entry` into `out` (reusing
    /// `out`'s capacity for zero steady-state allocations).
    pub fn read_words_into(&self, entry: IconIndexEntry, out: &mut Vec<u32>) -> bool {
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

    /// Resolves `key` into a validated [`ResolvedIcon`] (`SvgPicture` + `IconFlags`).
    pub fn get_key(&self, key: Key64) -> Option<ResolvedIcon> {
        let entry = self.lookup_entry(key)?;
        self.decode_entry(entry)
    }

    /// Resolves a short name (e.g. `"search"`) into a [`ResolvedIcon`].
    #[inline]
    pub fn get_name(&self, short_name: &str) -> Option<ResolvedIcon> {
        self.get_key(icon_key_parts(self.info.prefix, short_name))
    }

    /// Resolves a full `"<prefix>:<name>"` identifier into a [`ResolvedIcon`].
    #[inline]
    pub fn get(&self, full_id: &str) -> Option<ResolvedIcon> {
        self.get_key(icon_key(full_id))
    }

    /// Decodes a located [`IconIndexEntry`] into a validated [`ResolvedIcon`].
    pub fn decode_entry(&self, entry: IconIndexEntry) -> Option<ResolvedIcon> {
        let mut words = Vec::with_capacity(entry.word_len.as_usize());
        if !self.read_words_into(entry, &mut words) {
            return None;
        }
        let picture = SvgPicture::from_words(&words)?;
        Some(ResolvedIcon::new(picture, entry.flags))
    }

    /// Iterates over every `(short_name, IconIndexEntry)` in the pack (empty if `!has_names`).
    pub fn iter_names(&self) -> impl Iterator<Item = (&'a str, IconIndexEntry)> + '_ {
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
            let entry = read_index_entry_bytes(self.bytes, base + i * NVIP_INDEX_ENTRY_BYTES)?;
            let name = read_name_at(names, entry.name_offset)?;
            Some((name, entry))
        })
    }

    /// Returns up to `limit` closest short icon names to `query` (Levenshtein distance <= 3) for
    /// compile-time typo diagnostics and CLI search.
    pub fn suggest(&self, query: &str, limit: usize) -> Vec<&'a str> {
        if !self.header.has_names() || limit == 0 {
            return Vec::new();
        }
        let mut scored: Vec<(usize, &'a str)> = self
            .iter_names()
            .filter_map(|(name, _)| {
                let d = levenshtein_bounded(query, name, 3)?;
                Some((d, name))
            })
            .collect();
        scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
        scored.truncate(limit);
        scored.into_iter().map(|(_, n)| n).collect()
    }
}

/// Owned, cheaply cloneable `Arc<[u8]>` wrapper around a validated `NVIP` v1 binary pack.
#[derive(Debug, Clone)]
pub struct OwnedIconPack {
    bytes: Arc<[u8]>,
    header: IconPackHeader,
    prefix: Arc<str>,
}

impl OwnedIconPack {
    /// Validates and wraps raw `NVIP` v1 bytes in an `OwnedIconPack`.
    pub fn from_bytes(bytes: impl Into<Arc<[u8]>>) -> Result<Self, IconPackError> {
        let bytes: Arc<[u8]> = bytes.into();
        let pack = IconPack::parse(&bytes)?;
        let header = pack.header();
        let prefix: Arc<str> = Arc::from(pack.prefix());
        Ok(Self {
            bytes,
            header,
            prefix,
        })
    }

    /// Borrows this pack as a zero-copy [`IconPack`].
    #[inline]
    pub fn as_pack(&self) -> IconPack<'_> {
        let meta = &self.bytes[self.header.meta_offset as usize
            ..self.header.meta_offset as usize + self.header.meta_len.as_usize()];
        let info = parse_metadata(meta, self.header.icon_count, self.header.has_names())
            .unwrap_or(IconPackInfo {
                prefix: &self.prefix,
                license_spdx: "",
                author: "",
                version: "",
                icon_count: self.header.icon_count,
                has_names: self.header.has_names(),
            });
        IconPack {
            bytes: &self.bytes,
            header: self.header,
            info,
        }
    }

    /// Returns the Iconify collection prefix (e.g. `"lucide"`).
    #[inline]
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// Returns the backing `NVIP` buffer size in bytes.
    #[inline]
    pub fn byte_len(&self) -> usize {
        self.bytes.len()
    }

    /// Resolves `key` into a validated [`ResolvedIcon`].
    #[inline]
    pub fn get_key(&self, key: Key64) -> Option<ResolvedIcon> {
        self.as_pack().get_key(key)
    }

    /// Resolves a full `"<prefix>:<name>"` identifier into a [`ResolvedIcon`].
    #[inline]
    pub fn get(&self, full_id: &str) -> Option<ResolvedIcon> {
        self.as_pack().get(full_id)
    }

    /// Resolves a short icon name (e.g. `"search"`) into a [`ResolvedIcon`].
    #[inline]
    pub fn get_name(&self, short_name: &str) -> Option<ResolvedIcon> {
        self.as_pack().get_name(short_name)
    }
}

/// Zero-allocation, 4-byte word-aligned static `NVIP` v1 pack (`&'static [u32]`).
///
/// Embedded via `nativeview_icons_macros::icon_pack!`: every dynamic lookup (`get`, `get_key`,
/// `get_name`, `get_words`) returns a `&'static [u32]`-backed [`SvgPicture`] with **zero heap
/// allocations** and **zero byte copies**.
#[derive(Debug, Clone, Copy)]
pub struct StaticIconPack {
    words: &'static [u32],
    header: IconPackHeader,
    prefix: &'static str,
}

impl StaticIconPack {
    /// Compile-time `const fn` constructor over a 4-byte-aligned `NVIP` v1 word buffer.
    ///
    /// Validates header, section layout, XXH64 integrity digest, sorted index keys, and blob bounds
    /// at compile time (panics on invalid packs, failing const-eval).
    pub const fn from_static_words_const(words: &'static [u32], prefix: &'static str) -> Self {
        let maybe = parse_header_words_const(words);
        assert!(maybe.is_some(), "invalid static NVIP icon pack words");
        let header = match maybe {
            Some(h) => h,
            None => IconPackHeader {
                version: 0,
                flags: 0,
                icon_count: 0,
                meta_offset: 0,
                meta_len: crate::format::ByteLen::ZERO,
                index_offset: 0,
                names_offset: 0,
                names_len: crate::format::ByteLen::ZERO,
                blobs_offset: 0,
                blob_word_count: 0,
                pack_hash: 0,
            },
        };
        let base = header.index_offset as usize / 4;
        let count = header.icon_count as usize;
        let mut prev_set = false;
        let mut prev_key = 0u64;
        let mut i = 0usize;
        while i < count {
            let w_idx = base + i * NVIP_INDEX_ENTRY_WORDS;
            let key = (words[w_idx] as u64) | ((words[w_idx + 1] as u64) << 32);
            let word_off = words[w_idx + 2];
            let word_len = words[w_idx + 3];
            let flags = IconFlags(words[w_idx + 4]);
            assert!(!prev_set || key > prev_key, "unsorted or duplicate NVIP index key");
            assert!(flags.is_valid() && word_len > 0, "invalid NVIP index entry");
            assert!(
                word_off as u64 + word_len as u64 <= header.blob_word_count as u64,
                "NVIP index entry out of blob bounds"
            );
            prev_set = true;
            prev_key = key;
            i += 1;
        }
        Self {
            words,
            header,
            prefix,
        }
    }

    /// Validates and wraps a `'static` aligned `NVIP` v1 word buffer.
    ///
    /// Also requires `prefix` matching the pack metadata (validated against the encoded metadata).
    pub fn from_static_words(words: &'static [u32], prefix: &'static str) -> Result<Self, IconPackError> {
        let header = parse_header_words(words)?;
        // Validate metadata prefix matches without keeping a byte-slice pointer cast (0 unsafe).
        let meta_start = header.meta_offset as usize / 4;
        let meta_words = header.meta_len.as_usize().div_ceil(4);
        let mut meta_buf = Vec::with_capacity(meta_words * 4);
        for &w in words
            .get(meta_start..meta_start + meta_words)
            .ok_or(IconPackError::BadSectionLayout("meta word range"))?
        {
            meta_buf.extend_from_slice(&w.to_le_bytes());
        }
        meta_buf.truncate(header.meta_len.as_usize());
        let info = parse_metadata(&meta_buf, header.icon_count, header.has_names())?;
        if info.prefix != prefix {
            return Err(IconPackError::CorruptMetadata(format!(
                "prefix mismatch: expected {prefix:?}, pack has {:?}",
                info.prefix
            )));
        }
        let index_word_base = header.index_offset as usize / 4;
        let mut prev_key: Option<u64> = None;
        for i in 0..header.icon_count as usize {
            let entry = read_index_entry_words(words, index_word_base + i * NVIP_INDEX_ENTRY_WORDS)
                .ok_or(IconPackError::InvalidIndexEntry)?;
            if let Some(prev) = prev_key
                && entry.key.0 <= prev
            {
                return Err(IconPackError::UnsortedOrDuplicateKey);
            }
            prev_key = Some(entry.key.0);
            validate_entry_bounds(entry, header)?;
        }
        Ok(Self {
            words,
            header,
            prefix,
        })
    }

    /// Returns the Iconify collection prefix (e.g. `"lucide"`).
    #[inline]
    pub const fn prefix(self) -> &'static str {
        self.prefix
    }

    /// Returns the number of icons indexed in this static pack.
    #[inline]
    pub const fn len(self) -> usize {
        self.header.icon_count as usize
    }

    /// Returns `true` if this static pack contains zero icons.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.header.icon_count == 0
    }

    /// O(log N) binary search returning `(&'static [u32], IconFlags)` with **zero heap allocations**.
    #[inline]
    pub fn get_words(self, key: Key64) -> Option<(&'static [u32], IconFlags)> {
        let mut lo = 0usize;
        let mut hi = self.header.icon_count as usize;
        let base = self.header.index_offset as usize / 4;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let entry = read_index_entry_words(self.words, base + mid * NVIP_INDEX_ENTRY_WORDS)?;
            if entry.key.0 == key.0 {
                let blob_base = self.header.blobs_offset as usize / 4 + entry.word_offset as usize;
                let slice = self.words.get(blob_base..blob_base + entry.word_len.as_usize())?;
                return Some((slice, entry.flags));
            } else if entry.key.0 < key.0 {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        None
    }

    /// O(log N) lookup returning a zero-allocation `&'static [u32]`-backed [`ResolvedIcon`].
    #[inline]
    pub fn get_key(self, key: Key64) -> Option<ResolvedIcon> {
        let (slice, flags) = self.get_words(key)?;
        let picture = SvgPicture::from_static_words(slice)?;
        Some(ResolvedIcon::new(picture, flags))
    }

    /// Zero-allocation lookup by short name (e.g. `"search"`).
    #[inline]
    pub fn get_name(self, short_name: &str) -> Option<ResolvedIcon> {
        self.get_key(icon_key_parts(self.prefix, short_name))
    }

    /// Zero-allocation lookup by full `"<prefix>:<name>"` identifier.
    #[inline]
    pub fn get(self, full_id: &str) -> Option<ResolvedIcon> {
        self.get_key(icon_key(full_id))
    }
}

fn validate_entry_bounds(entry: IconIndexEntry, header: IconPackHeader) -> Result<(), IconPackError> {
    if !entry.flags.is_valid() || entry.word_len.get() == 0 {
        return Err(IconPackError::InvalidIndexEntry);
    }
    let end = entry
        .word_offset
        .checked_add(entry.word_len.get())
        .ok_or(IconPackError::InvalidIndexEntry)?;
    if end > header.blob_word_count {
        return Err(IconPackError::InvalidIndexEntry);
    }
    Ok(())
}

fn validate_entry(
    entry: IconIndexEntry,
    header: IconPackHeader,
    names: &[u8],
) -> Result<(), IconPackError> {
    validate_entry_bounds(entry, header)?;
    if header.has_names() && read_name_at(names, entry.name_offset).is_none() {
        return Err(IconPackError::InvalidIndexEntry);
    }
    Ok(())
}

/// Bounded Levenshtein edit distance returning `None` when distance exceeds `max_dist`.
fn levenshtein_bounded(a: &str, b: &str, max_dist: usize) -> Option<usize> {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len().abs_diff(b.len()) > max_dist {
        return None;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0usize; b.len() + 1];
    for (i, &ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        let mut row_min = curr[0];
        for (j, &cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            let v = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
            curr[j + 1] = v;
            row_min = row_min.min(v);
        }
        if row_min > max_dist {
            return None;
        }
        core::mem::swap(&mut prev, &mut curr);
    }
    (prev[b.len()] <= max_dist).then_some(prev[b.len()])
}
