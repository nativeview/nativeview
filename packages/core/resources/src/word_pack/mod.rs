//! Shared binary indexed `u32` word-pack primitives (`NVIP` / `NVAP` v1 wire format helpers,
//! identifier validation, bounded edit-distance typo suggestions, blob interning, and generic
//! memory-pressure-aware [`WordPackRegistry`]).

mod registry;

use std::collections::HashMap;
use std::sync::Arc;

use nativeview_abi::codec::{ByteReader, CodecError};
use nativeview_abi::{Key64, Xxh64Hasher};

pub use registry::{OwnedPackSourceItem, PackDefItem, PackSourceItem, WordPackRegistry};

/// Index entry size in `u32` words (`6`).
pub const PACK_INDEX_ENTRY_WORDS: usize = 6;
/// Index entry size in bytes (`24`).
pub const PACK_INDEX_ENTRY_BYTES: usize = PACK_INDEX_ENTRY_WORDS * 4;
/// Maximum byte length of the metadata section (`4096`).
pub const MAX_PACK_META_BYTES: usize = 4096;
/// Maximum byte length of a single short item name (`128`).
pub const MAX_PACK_NAME_BYTES: usize = 128;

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

/// Validates one identifier segment (`prefix` or `name`): non-empty ASCII `[a-z0-9_.-]`, up to
/// [`MAX_PACK_NAME_BYTES`] bytes, never containing `/` or `\`.
#[inline]
#[must_use]
pub const fn is_valid_pack_segment(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_PACK_NAME_BYTES {
        return false;
    }
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let valid = b.is_ascii_lowercase()
            || b.is_ascii_digit()
            || b == b'-'
            || b == b'_'
            || b == b'.';
        if !valid {
            return false;
        }
        i += 1;
    }
    true
}

/// Splits a canonical `"<prefix>:<name>"` pack item identifier into `(prefix, name)`.
///
/// Rejects empty prefixes, empty names, uppercase characters, whitespace, and path separators.
#[inline]
#[must_use]
pub fn split_pack_id(id: &str) -> Option<(&str, &str)> {
    let (prefix, name) = id.split_once(':')?;
    if !is_valid_pack_segment(prefix) || !is_valid_pack_segment(name) {
        return None;
    }
    Some((prefix, name))
}

/// Canonical `Key64` (`const fn xxh64`) for a full `"<prefix>:<name>"` identifier.
#[inline]
#[must_use]
pub const fn pack_key(full_id: &str) -> Key64 {
    Key64::of(full_id)
}

/// Canonical `Key64` (`const fn xxh64`) for a `(prefix, name)` pair without allocating.
#[inline]
#[must_use]
pub const fn pack_key_parts(prefix: &str, name: &str) -> Key64 {
    let mut h = Xxh64Hasher::new(0);
    h.update(prefix.as_bytes());
    h.update(b":");
    h.update(name.as_bytes());
    Key64(h.digest())
}

/// Heuristic for directional icon names (arrows, chevrons, undo/redo, reply/forward, login/logout,
/// indent/outdent, media transport) that should default to RTL mirroring.
#[must_use]
pub fn is_directional_icon_name(name: &str) -> bool {
    const EXACT: &[&str] = &[
        "arrow-left",
        "arrow-right",
        "chevron-left",
        "chevron-right",
        "chevrons-left",
        "chevrons-right",
        "corner-up-left",
        "corner-up-right",
        "corner-down-left",
        "corner-down-right",
        "undo",
        "redo",
        "undo-2",
        "redo-2",
        "reply",
        "reply-all",
        "forward",
        "log-in",
        "log-out",
        "sign-in",
        "sign-out",
        "external-link",
        "indent",
        "outdent",
        "send",
        "step-back",
        "step-forward",
        "skip-back",
        "skip-forward",
        "rewind",
        "fast-forward",
    ];
    if EXACT.contains(&name) {
        return true;
    }
    const SUFFIXES: &[&str] = &[
        "-left",
        "-right",
        "-back",
        "-forward",
        "-previous",
        "-next",
        "-prev",
        "-indent",
        "-outdent",
    ];
    SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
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
    let slice = bytes.get(off..off + PACK_INDEX_ENTRY_BYTES)?;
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
    let s = words.get(word_idx..word_idx + PACK_INDEX_ENTRY_WORDS)?;
    Some(RawPackIndexEntry {
        key: Key64(u64::from(s[0]) | (u64::from(s[1]) << 32)),
        word_offset: s[2],
        word_len: WordLen(s[3]),
        flags: s[4],
        name_offset: s[5],
    })
}

/// Reads a single short name at `name_offset` inside `names_bytes`.
#[inline]
#[must_use]
pub fn read_pack_name_at(names_bytes: &[u8], name_offset: u32) -> Option<&str> {
    let slice = names_bytes.get(name_offset as usize..)?;
    let mut r = ByteReader::new(slice);
    let name = r.read_str_u16(MAX_PACK_NAME_BYTES).ok()?;
    (!name.is_empty()).then_some(name)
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
    let byte_start = blobs_offset as usize + (word_offset as usize) * 4;
    let byte_len = (word_len as usize) * 4;
    let Some(slice) = bytes.get(byte_start..byte_start + byte_len) else {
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

/// Zero-cost byte length of a binary word-pack short-name section.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NamesByteLen(pub usize);

/// Compact section descriptor for iterating a pack's short-name table.
#[derive(Debug, Clone, Copy)]
pub struct PackNamesSpan {
    /// Byte offset of the sorted index table.
    pub index_offset: u32,
    /// Number of items in the pack.
    pub item_count: u32,
    /// Whether the short-name table is present.
    pub has_names: bool,
    /// Byte offset of the short-name table.
    pub names_offset: u32,
    /// Byte length of the short-name table.
    pub names_len: NamesByteLen,
}

impl PackNamesSpan {
    /// Constructs a [`PackNamesSpan`] from pack header offsets and lengths.
    #[inline]
    #[must_use]
    pub const fn new(
        index_offset: u32,
        item_count: u32,
        has_names: bool,
        names_offset: u32,
        names_len: usize,
    ) -> Self {
        Self { index_offset, item_count, has_names, names_offset, names_len: NamesByteLen(names_len) }
    }
}

/// Pack header layout fields needed to construct a [`PackNamesSpan`].
pub trait WordPackHeaderLayout {
    /// Byte offset of the sorted index table.
    fn index_offset(&self) -> u32;
    /// Number of items in the pack.
    fn item_count(&self) -> u32;
    /// Whether the short-name table is present.
    fn has_names(&self) -> bool;
    /// Byte offset of the short-name table.
    fn names_offset(&self) -> u32;
    /// Byte length of the short-name table.
    fn names_len_usize(&self) -> usize;

    /// Builds the [`PackNamesSpan`] for this pack header.
    #[inline]
    fn names_span(&self) -> PackNamesSpan {
        PackNamesSpan::new(
            self.index_offset(),
            self.item_count(),
            self.has_names(),
            self.names_offset(),
            self.names_len_usize(),
        )
    }
}

/// Returns up to `limit` closest short names in `(bytes, span)` to `query` (Levenshtein `<= 3`).
#[must_use]
pub fn suggest_pack_names_in<'a>(
    bytes: &'a [u8],
    span: PackNamesSpan,
    query: &str,
    limit: usize,
) -> Vec<&'a str> {
    if !span.has_names {
        return Vec::new();
    }
    suggest_pack_names(
        iter_pack_names_typed::<RawPackIndexEntry>(bytes, span).map(|(n, _)| n),
        query,
        limit,
    )
}

/// Collects every short name from a `(name, entry)` iterator into an owned `Vec<String>`.
#[must_use]
pub fn collect_pack_names<'a, E>(iter: impl Iterator<Item = (&'a str, E)>) -> Vec<String> {
    iter.map(|(name, _)| name.to_owned()).collect()
}

/// Iterates over every `(short_name, E)` in a validated pack byte slice.
pub fn iter_pack_names_typed<'a, E: From<RawPackIndexEntry> + 'a>(
    bytes: &'a [u8],
    span: PackNamesSpan,
) -> impl Iterator<Item = (&'a str, E)> + 'a {
    let names = if span.has_names {
        &bytes[span.names_offset as usize..span.names_offset as usize + span.names_len.0]
    } else {
        &[]
    };
    let count = if span.has_names { span.item_count as usize } else { 0 };
    let base = span.index_offset as usize;
    (0..count).filter_map(move |i| {
        let entry = read_raw_index_entry_bytes(bytes, base + i * PACK_INDEX_ENTRY_BYTES)?;
        let name = read_pack_name_at(names, entry.name_offset)?;
        Some((name, E::from(entry)))
    })
}

/// Bounded Levenshtein edit distance returning `None` when distance exceeds `max_dist` (zero heap
/// allocations up to [`MAX_PACK_NAME_BYTES`]).
#[must_use]
pub fn edit_distance_bounded(a: &[u8], b: &[u8], max_dist: usize) -> Option<usize> {
    if a.len().abs_diff(b.len()) > max_dist {
        return None;
    }
    let cols = b.len() + 1;
    let mut prev = [0usize; MAX_PACK_NAME_BYTES + 1];
    let mut curr = [0usize; MAX_PACK_NAME_BYTES + 1];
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

/// Returns up to `limit` closest short names to `query` (Levenshtein distance <= 3), deterministically
/// ordered by `(distance, name)`.
#[must_use]
pub fn suggest_pack_names<'a>(
    names: impl Iterator<Item = &'a str>,
    query: &str,
    limit: usize,
) -> Vec<&'a str> {
    if limit == 0 {
        return Vec::new();
    }
    let mut scored: Vec<(usize, &'a str)> = names
        .filter_map(|name| {
            let d = edit_distance_bounded(query.as_bytes(), name.as_bytes(), 3)?;
            Some((d, name))
        })
        .collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    scored.truncate(limit);
    scored.into_iter().map(|(_, n)| n).collect()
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
    let meta = &bytes[meta_offset as usize..meta_offset as usize + meta_len];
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
