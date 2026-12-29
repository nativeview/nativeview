//! Shared binary indexed `u32` word-pack primitives (`NVIP` / `NVAP` v1 wire format helpers,
//! identifier validation, bounded edit-distance typo suggestions, blob interning, and generic
//! memory-pressure-aware [`WordPackRegistry`]).

mod names;
mod registry;

use std::collections::HashMap;
use std::sync::Arc;

use nativeview_abi::codec::{ByteReader, CodecError};
use nativeview_abi::Key64;

pub use names::{
    collect_pack_names, edit_distance_bounded, is_directional_icon_name, is_valid_pack_segment,
    iter_pack_names_typed, pack_key, pack_key_parts, read_pack_name_at, split_pack_id,
    suggest_pack_names, suggest_pack_names_in, NamesByteLen, PackNamesSpan, WordPackHeaderLayout,
    MAX_PACK_NAME_BYTES,
};
pub use registry::{OwnedPackSourceItem, PackDefItem, PackSourceItem, WordPackRegistry};

/// Index entry size in `u32` words (`6`).
pub const PACK_INDEX_ENTRY_WORDS: usize = 6;
/// Index entry size in bytes (`24`).
pub const PACK_INDEX_ENTRY_BYTES: usize = PACK_INDEX_ENTRY_WORDS * 4;
/// Maximum byte length of the metadata section (`4096`).
pub const MAX_PACK_META_BYTES: usize = 4096;

/// Borrowed metadata decoded from a binary word-pack metadata section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WordPackMeta<'a> {
    /// Collection prefix (e.g. `"lucide"`, `"signature"`).
    pub prefix: &'a str,
    /// SPDX license identifier for the collection (may be empty).
    pub license_spdx: &'a str,
    /// Collection author or upstream credit (may be empty).
    pub author: &'a str,
    /// Collection version string (may be empty).
    pub version: &'a str,
    /// Total number of items in the pack.
    pub item_count: u32,
    /// Whether the short-name string table is embedded.
    pub has_names: bool,
}

impl<'a> WordPackMeta<'a> {
    /// Destructures metadata into `(prefix, license_spdx, author, version, item_count, has_names)`.
    #[inline]
    #[must_use]
    pub const fn into_tuple(self) -> (&'a str, &'a str, &'a str, &'a str, u32, bool) {
        (self.prefix, self.license_spdx, self.author, self.version, self.item_count, self.has_names)
    }
}

/// Zero-cost `u32` word length of a binary word-pack payload blob.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WordLen(pub u32);

impl WordLen {
    /// Zero-word length.
    pub const ZERO: Self = Self(0);

    /// Returns the raw `u32` word count.
    #[inline]
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Returns the word count widened to `usize`.
    #[inline]
    #[must_use]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

/// Typed 6-word index entry from a sorted `Key64` word-pack index table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WordPackIndexEntry<F> {
    /// Canonical `Key64("prefix:name")` lookup key.
    pub key: Key64,
    /// Starting `u32` word offset within the blob slab.
    pub word_offset: u32,
    /// Length of the blob payload in `u32` words.
    pub word_len: WordLen,
    /// Per-item rendering metadata flags.
    pub flags: F,
    /// Byte offset of the item's short name inside the names section (`0` if absent).
    pub name_offset: u32,
}

impl<F: From<u32>> From<RawPackIndexEntry> for WordPackIndexEntry<F> {
    #[inline]
    fn from(raw: RawPackIndexEntry) -> Self {
        Self {
            key: raw.key,
            word_offset: raw.word_offset,
            word_len: raw.word_len,
            flags: F::from(raw.flags),
            name_offset: raw.name_offset,
        }
    }
}

impl<F: Into<u32>> From<WordPackIndexEntry<F>> for RawPackIndexEntry {
    #[inline]
    fn from(e: WordPackIndexEntry<F>) -> Self {
        Self::new(e.key, e.word_offset, e.word_len.get(), e.flags.into(), e.name_offset)
    }
}

/// Raw decoded 6-word index entry from a sorted `Key64` word-pack index table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawPackIndexEntry {
    /// Canonical `Key64("prefix:name")` lookup key.
    pub key: Key64,
    /// Starting `u32` word offset within the blob slab.
    pub word_offset: u32,
    /// Length of the blob payload in `u32` words.
    pub word_len: WordLen,
    /// Raw 32-bit per-item metadata flags.
    pub flags: u32,
    /// Byte offset of the item's short name inside the names section (`0` if absent).
    pub name_offset: u32,
}

impl RawPackIndexEntry {
    /// Constructs a raw index entry from its 5 fields.
    #[inline]
    #[must_use]
    pub const fn new(
        key: Key64,
        word_offset: u32,
        word_len: u32,
        flags: u32,
        name_offset: u32,
    ) -> Self {
        Self { key, word_offset, word_len: WordLen(word_len), flags, name_offset }
    }
}

/// Shared metadata fields for binary word-pack builders (`IconPackBuilder`, `AnimatedIconPackBuilder`).
#[derive(Debug, Default, Clone)]
pub struct PackBuilderMeta {
    /// Collection prefix (e.g. `"lucide"`).
    pub prefix: String,
    /// SPDX license identifier.
    pub license_spdx: String,
    /// Author or upstream credit.
    pub author: String,
    /// Collection version string.
    pub version: String,
    /// Whether to embed the UTF-8 short-name table (default `true` via [`Self::new`]).
    pub include_names: bool,
}

impl PackBuilderMeta {
    /// Creates builder metadata for collection `prefix` with name-table embedding enabled.
    #[must_use]
    pub fn new(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
            license_spdx: String::new(),
            author: String::new(),
            version: String::new(),
            include_names: true,
        }
    }
}

/// Rounds `n` up to the next multiple of 4.
#[inline]
#[must_use]
pub const fn align4(n: usize) -> usize {
    (n + 3) & !3
}

fn read_meta_str<'a>(r: &mut ByteReader<'a>) -> Result<&'a str, String> {
    r.read_str_u16(MAX_PACK_META_BYTES)
        .map_err(|err: CodecError| err.to_string())
}

/// Decodes the 4 length-prefixed UTF-8 metadata strings (`prefix`, `license_spdx`, `author`,
/// `version`) from a binary pack metadata slice.
pub fn parse_pack_metadata(
    meta: &[u8],
    item_count: u32,
    has_names: bool,
) -> Result<WordPackMeta<'_>, String> {
    let mut r = ByteReader::new(meta);
    let prefix = read_meta_str(&mut r)?;
    if !is_valid_pack_segment(prefix) {
        return Err(format!("invalid prefix {prefix:?}"));
    }
    let license_spdx = read_meta_str(&mut r)?;
    let author = read_meta_str(&mut r)?;
    let version = read_meta_str(&mut r)?;
    Ok(WordPackMeta {
        prefix,
        license_spdx,
        author,
        version,
        item_count,
        has_names,
    })
}

/// Decodes one [`RawPackIndexEntry`] from raw pack bytes at byte offset `off`.
#[inline]
#[must_use]
pub fn read_raw_index_entry_bytes(bytes: &[u8], off: usize) -> Option<RawPackIndexEntry> {
    let end = off.checked_add(PACK_INDEX_ENTRY_BYTES)?;
    let slice = bytes.get(off..end)?;
    let mut r = ByteReader::new(slice);
    let key_lo = r.read_u32().ok()?;
    let key_hi = r.read_u32().ok()?;
    let word_offset = r.read_u32().ok()?;
    let word_len = r.read_u32().ok()?;
    let flags = r.read_u32().ok()?;
    let name_offset = r.read_u32().ok()?;
    Some(RawPackIndexEntry {
        key: Key64(u64::from(key_lo) | (u64::from(key_hi) << 32)),
        word_offset,
        word_len: WordLen(word_len),
        flags,
        name_offset,
    })
}

/// Decodes one [`RawPackIndexEntry`] from aligned `u32` words at word index `word_idx`.
#[inline]
#[must_use]
pub fn read_raw_index_entry_words(words: &[u32], word_idx: usize) -> Option<RawPackIndexEntry> {
    let end = word_idx.checked_add(PACK_INDEX_ENTRY_WORDS)?;
    let s = words.get(word_idx..end)?;
    Some(RawPackIndexEntry {
        key: Key64(u64::from(s[0]) | (u64::from(s[1]) << 32)),
        word_offset: s[2],
        word_len: WordLen(s[3]),
        flags: s[4],
        name_offset: s[5],
    })
}

/// Copies `word_len` little-endian `u32` words starting at `blobs_offset + word_offset * 4`
/// into `out` (reusing `out`'s capacity for zero steady-state allocations).
pub fn read_pack_words_into(
    bytes: &[u8],
    blobs_offset: u32,
    word_offset: u32,
    word_len: u32,
    out: &mut Vec<u32>,
) -> bool {
    let Some(byte_start) = (word_offset as usize)
        .checked_mul(4)
        .and_then(|o| (blobs_offset as usize).checked_add(o))
    else {
        return false;
    };
    let Some(byte_end) = (word_len as usize)
        .checked_mul(4)
        .and_then(|len| byte_start.checked_add(len))
    else {
        return false;
    };
    let Some(slice) = bytes.get(byte_start..byte_end) else {
        return false;
    };
    out.clear();
    ByteReader::new(slice)
        .read_u32_words_into(word_len as usize, out)
        .is_ok()
}

/// Copies `entry`'s `u32` words into `out` (reusing capacity for zero steady-state allocations).
#[inline]
pub fn read_pack_entry_words_into(
    bytes: &[u8],
    blobs_offset: u32,
    entry: RawPackIndexEntry,
    out: &mut Vec<u32>,
) -> bool {
    read_pack_words_into(bytes, blobs_offset, entry.word_offset, entry.word_len.get(), out)
}

/// Interns a `u32` word blob into `slab`, deduplicating by `(content_hash, exact word slice)`.
pub fn intern_word_blob(
    slab: &mut Vec<u32>,
    dedup: &mut HashMap<u64, Vec<(u32, u32)>>,
    content_hash: u64,
    words: &[u32],
) -> (u32, u32) {
    if let Some(candidates) = dedup.get(&content_hash) {
        for &(off, len) in candidates {
            let start = off as usize;
            let end = start + len as usize;
            if slab.get(start..end) == Some(words) {
                return (off, len);
            }
        }
    }
    let off = slab.len() as u32;
    let len = words.len() as u32;
    slab.extend_from_slice(words);
    dedup.entry(content_hash).or_default().push((off, len));
    (off, len)
}

/// Re-parses metadata from an already-validated owned pack buffer with a guaranteed fallback.
#[inline]
#[must_use]
pub fn owned_pack_meta<'a>(
    bytes: &'a [u8],
    meta_offset: u32,
    meta_len: usize,
    item_count: u32,
    has_names: bool,
    fallback_prefix: &'a str,
) -> WordPackMeta<'a> {
    let start = meta_offset as usize;
    let meta = start
        .checked_add(meta_len)
        .and_then(|end| bytes.get(start..end))
        .unwrap_or(&[]);
    parse_pack_metadata(meta, item_count, has_names).unwrap_or(WordPackMeta {
        prefix: fallback_prefix,
        license_spdx: "",
        author: "",
        version: "",
        item_count,
        has_names,
    })
}

/// Uniform read-only view over a parsed binary word-pack (`IconPack`, `AnimatedIconPack`) used
/// by shared compile-time macro bakers and CLI inspection tools.
pub trait WordPackLookup: Sized {
    /// Collection prefix stored in the pack header/metadata.
    fn pack_prefix(&self) -> &str;

    /// Whether the pack embeds the optional UTF-8 short-name table.
    fn pack_has_names(&self) -> bool;

    /// Collects all short names stored in the pack (empty when `!pack_has_names()`).
    fn pack_names(&self) -> Vec<&str>;

    /// Looks up a raw 6-word index entry by short name.
    fn lookup_raw_name(&self, short_name: &str) -> Option<RawPackIndexEntry>;

    /// Copies the blob `u32` words for `entry` into `out`.
    fn read_raw_words_into(&self, entry: RawPackIndexEntry, out: &mut Vec<u32>) -> bool;

    /// Returns up to `limit` typo suggestions for `query`.
    fn suggest_raw(&self, query: &str, limit: usize) -> Vec<&str>;

    /// Converts the validated pack bytes into an aligned `u32` word vector.
    fn into_pack_words(self) -> Vec<u32>;
}

/// Format descriptor parsing raw bytes into a borrowed [`WordPackLookup`] implementation.
pub trait WordPackFormat {
    /// Borrowed pack reader type.
    type Pack<'a>: WordPackLookup;
    /// Decoded pack header stored by owned wrappers.
    type Header: Copy;
    /// Parse error type.
    type Error: core::fmt::Display;

    /// Validates and opens a borrowed pack view from `bytes`.
    fn parse(bytes: &[u8]) -> Result<Self::Pack<'_>, Self::Error>;

    /// Extracts the decoded header from a parsed pack view.
    fn header_of(pack: &Self::Pack<'_>) -> Self::Header;
}

/// Owned validated pack components `(raw_bytes, header, pack_prefix)`.
pub type OwnedWordPack<H> = (Arc<[u8]>, H, Arc<str>);
/// Strictly validates raw pack bytes using format `F` into [`OwnedWordPack`].
pub fn parse_owned_pack<F: WordPackFormat>(
    bytes: impl Into<Arc<[u8]>>,
) -> Result<OwnedWordPack<F::Header>, F::Error> {
    let bytes: Arc<[u8]> = bytes.into();
    let (header, prefix) = {
        let pack = F::parse(&bytes)?;
        (F::header_of(&pack), Arc::<str>::from(pack.pack_prefix()))
    };
    Ok((bytes, header, prefix))
}
