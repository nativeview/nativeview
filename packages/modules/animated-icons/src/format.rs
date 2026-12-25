//! `NVAP` v1 binary animated icon pack wire format constants, header, metadata, and strict
//! validation.
//!
//! Layout (all sections 4-byte aligned, little-endian `u32` words):
//! ```text
//! [0..56)              Header (14 u32 words: magic, version, flags, counts, offsets, XXH64 hash)
//! [meta_offset..)      Metadata (4 len-prefixed UTF-8 strings: prefix, license_spdx, author, version)
//! [index_offset..)     Sorted Index (icon_count × 24 bytes: key_lo, key_hi, word_off, word_len, flags, name_off)
//! [names_offset..)     Optional Name Table (u16 len + UTF-8 short name per icon, when HAS_NAMES)
//! [blobs_offset..)     Canonical validated `nv.res.lottie` (`NVLT` v2) u32 word slab
//! ```

use std::fmt;

use nativeview_codec::{ByteReader, CodecError};
use nativeview_hash::{Key64, Xxh64Hasher};

use crate::def::AnimatedIconFlags;

/// Little-endian magic word `"NVAP"` (`0x5041_564E`).
pub const NVAP_MAGIC: u32 = u32::from_le_bytes(*b"NVAP");
/// Current `NVAP` binary pack format version.
pub const NVAP_VERSION: u32 = 1;
/// Header flag: pack includes the short-name UTF-8 string table (for search & typo suggestions).
pub const NVAP_FLAG_HAS_NAMES: u32 = 1 << 0;
/// Mask of all recognized `NVAP` header flags.
pub const NVAP_ALL_FLAGS: u32 = NVAP_FLAG_HAS_NAMES;

/// Header size in `u32` words (`14`).
pub const NVAP_HEADER_WORDS: usize = 14;
/// Header size in bytes (`56`).
pub const NVAP_HEADER_BYTES: usize = NVAP_HEADER_WORDS * 4;
/// Index entry size in `u32` words (`6`).
pub const NVAP_INDEX_ENTRY_WORDS: usize = 6;
/// Index entry size in bytes (`24`).
pub const NVAP_INDEX_ENTRY_BYTES: usize = NVAP_INDEX_ENTRY_WORDS * 4;

/// Maximum animated icons allowed in a single `NVAP` pack.
pub const MAX_PACK_ICONS: u32 = 65_536;
/// Maximum byte length of a single `NVAP` pack (128 MiB).
pub const MAX_PACK_BYTES: usize = 128 * 1024 * 1024;
/// Maximum byte length of the metadata section.
pub const MAX_META_BYTES: usize = 4096;
/// Maximum byte length of a single animated icon short name.
pub const MAX_ICON_NAME_BYTES: usize = 128;

/// Zero-cost byte length of an `NVAP` v1 section.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ByteLen(pub u32);

impl ByteLen {
    /// Zero-byte length.
    pub const ZERO: Self = Self(0);

    /// Returns the raw `u32` byte count.
    #[inline]
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Returns the byte count widened to `usize`.
    #[inline]
    #[must_use]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

/// Zero-cost `u32` word length of an `NVAP` v1 `nv.res.lottie` blob.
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

/// Decoded `NVAP` v1 file header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimatedIconPackHeader {
    /// Binary format version (`NVAP_VERSION`).
    pub version: u32,
    /// Header feature flags bitmask (e.g. [`NVAP_FLAG_HAS_NAMES`]).
    pub flags: u32,
    /// Total number of animated icons indexed in this pack.
    pub icon_count: u32,
    /// 4-byte-aligned byte offset of the metadata section.
    pub meta_offset: u32,
    /// Unpadded byte length of the metadata section.
    pub meta_len: ByteLen,
    /// 4-byte-aligned byte offset of the sorted index table.
    pub index_offset: u32,
    /// 4-byte-aligned byte offset of the optional short-name table (`0` if absent).
    pub names_offset: u32,
    /// Unpadded byte length of the optional short-name table (`0` if absent).
    pub names_len: ByteLen,
    /// 4-byte-aligned byte offset of the deduplicated `NVLT` v2 word slab.
    pub blobs_offset: u32,
    /// Total number of `u32` words in the `NVLT` v2 blob slab.
    pub blob_word_count: u32,
    /// XXH64 integrity digest sealing header words `0..12` and all payload bytes `56..`.
    pub pack_hash: u64,
}

impl AnimatedIconPackHeader {
    /// Returns `true` when the pack includes the optional UTF-8 short-name table.
    #[inline]
    #[must_use]
    pub const fn has_names(&self) -> bool {
        (self.flags & NVAP_FLAG_HAS_NAMES) != 0
    }
}

/// Borrowed metadata decoded from an `NVAP` v1 pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimatedIconPackInfo<'a> {
    /// Collection prefix (e.g. `"generative-icons"` or `"signature"`).
    pub prefix: &'a str,
    /// SPDX license identifier for the collection (may be empty).
    pub license_spdx: &'a str,
    /// Collection author or upstream credit (may be empty).
    pub author: &'a str,
    /// Collection version string (may be empty).
    pub version: &'a str,
    /// Total number of animated icons in the pack.
    pub icon_count: u32,
    /// Whether the short-name string table is embedded.
    pub has_names: bool,
}

/// One entry in the sorted `NVAP` v1 index table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimatedIconIndexEntry {
    /// Canonical `Key64("prefix:name")` lookup key.
    pub key: Key64,
    /// Starting `u32` word offset within the blob slab.
    pub word_offset: u32,
    /// Length of the icon's `NVLT` v2 payload in `u32` words.
    pub word_len: WordLen,
    /// Per-icon metadata flags (`MIRROR_RTL`, `MULTICOLOR`, `HAS_SLOTS`, `STATEFUL`).
    pub flags: AnimatedIconFlags,
    /// Byte offset of the icon's short name inside the names section (`0` if absent).
    pub name_offset: u32,
}

/// Why an `NVAP` v1 binary pack failed validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnimatedIconPackError {
    /// Input buffer is shorter than the 56-byte `NVAP` header.
    TooShort,
    /// Input buffer exceeds [`MAX_PACK_BYTES`].
    TooLarge,
    /// Input byte length is not a multiple of 4.
    UnalignedLength,
    /// Header magic word did not match [`NVAP_MAGIC`].
    BadMagic(u32),
    /// Header version is not [`NVAP_VERSION`].
    UnsupportedVersion(u32),
    /// Header flags contained unrecognized bits.
    UnknownFlags(u32),
    /// Declared icon count exceeded [`MAX_PACK_ICONS`].
    TooManyIcons(u32),
    /// Section offsets, alignment, or sizes violated pack bounds.
    BadSectionLayout(&'static str),
    /// Computed XXH64 digest did not match the header's `pack_hash`.
    HashMismatch,
    /// Metadata UTF-8 strings failed decoding or prefix validation.
    CorruptMetadata(String),
    /// Index table keys were not strictly ascending.
    UnsortedOrDuplicateKey,
    /// An index entry referenced out-of-bounds blob/name ranges or unknown flags.
    InvalidIndexEntry,
    /// A Lottie blob failed `nativeview_lottie::validate_lottie_words` validation.
    InvalidLottieBlob,
}

impl fmt::Display for AnimatedIconPackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => f.write_str("NVAP pack is shorter than the 56-byte header"),
            Self::TooLarge => f.write_str("NVAP pack exceeds maximum allowed size"),
            Self::UnalignedLength => f.write_str("NVAP pack byte length must be a multiple of 4"),
            Self::BadMagic(m) => write!(f, "invalid NVAP magic {m:#010x}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported NVAP version {v}"),
            Self::UnknownFlags(fl) => write!(f, "unknown NVAP header flags {fl:#x}"),
            Self::TooManyIcons(n) => {
                write!(f, "NVAP icon count {n} exceeds cap {MAX_PACK_ICONS}")
            }
            Self::BadSectionLayout(msg) => write!(f, "invalid NVAP section layout: {msg}"),
            Self::HashMismatch => f.write_str("NVAP pack integrity hash mismatch"),
            Self::CorruptMetadata(msg) => write!(f, "corrupt NVAP metadata: {msg}"),
            Self::UnsortedOrDuplicateKey => {
                f.write_str("NVAP index keys are not strictly ascending")
            }
            Self::InvalidIndexEntry => {
                f.write_str("NVAP index entry out of bounds or invalid flags")
            }
            Self::InvalidLottieBlob => {
                f.write_str("NVAP blob failed nv.res.lottie v2 validation")
            }
        }
    }
}

impl std::error::Error for AnimatedIconPackError {}

/// Computes the canonical `NVAP` XXH64 seal over header words `0..12` (48 bytes) followed by all
/// payload bytes starting at byte 56.
#[inline]
pub(crate) fn compute_pack_hash(bytes: &[u8]) -> u64 {
    let mut h = Xxh64Hasher::new(0);
    h.update(&bytes[..48]);
    h.update(&bytes[NVAP_HEADER_BYTES..]);
    h.digest()
}

/// Computes the canonical `NVAP` XXH64 seal from aligned `u32` words.
#[inline]
pub(crate) fn compute_pack_hash_words(words: &[u32]) -> u64 {
    let mut h = Xxh64Hasher::new(0);
    for &w in &words[..12] {
        h.update_u32(w);
    }
    for &w in &words[NVAP_HEADER_WORDS..] {
        h.update_u32(w);
    }
    h.digest()
}

/// Validates and parses an `NVAP` v1 header from raw bytes.
pub(crate) fn parse_header_bytes(
    bytes: &[u8],
) -> Result<AnimatedIconPackHeader, AnimatedIconPackError> {
    if bytes.len() < NVAP_HEADER_BYTES {
        return Err(AnimatedIconPackError::TooShort);
    }
    if bytes.len() > MAX_PACK_BYTES {
        return Err(AnimatedIconPackError::TooLarge);
    }
    if !bytes.len().is_multiple_of(4) {
        return Err(AnimatedIconPackError::UnalignedLength);
    }
    let mut r = ByteReader::new(&bytes[..NVAP_HEADER_BYTES]);
    let mut words = [0u32; NVAP_HEADER_WORDS];
    for slot in &mut words {
        *slot = r.read_u32().map_err(|_| AnimatedIconPackError::TooShort)?;
    }
    let header = validate_header_words(&words, bytes.len())?;
    if compute_pack_hash(bytes) != header.pack_hash {
        return Err(AnimatedIconPackError::HashMismatch);
    }
    Ok(header)
}

/// Validates an `NVAP` v1 header from aligned `u32` words.
pub(crate) fn parse_header_words(
    words: &[u32],
) -> Result<AnimatedIconPackHeader, AnimatedIconPackError> {
    if words.len() < NVAP_HEADER_WORDS {
        return Err(AnimatedIconPackError::TooShort);
    }
    let byte_len = words
        .len()
        .checked_mul(4)
        .filter(|&n| n <= MAX_PACK_BYTES)
        .ok_or(AnimatedIconPackError::TooLarge)?;
    let mut hdr = [0u32; NVAP_HEADER_WORDS];
    hdr.copy_from_slice(&words[..NVAP_HEADER_WORDS]);
    let header = validate_header_words(&hdr, byte_len)?;
    if compute_pack_hash_words(words) != header.pack_hash {
        return Err(AnimatedIconPackError::HashMismatch);
    }
    Ok(header)
}

fn validate_header_words(
    w: &[u32; NVAP_HEADER_WORDS],
    byte_len: usize,
) -> Result<AnimatedIconPackHeader, AnimatedIconPackError> {
    if w[0] != NVAP_MAGIC {
        return Err(AnimatedIconPackError::BadMagic(w[0]));
    }
    if w[1] != NVAP_VERSION {
        return Err(AnimatedIconPackError::UnsupportedVersion(w[1]));
    }
    if (w[2] & !NVAP_ALL_FLAGS) != 0 {
        return Err(AnimatedIconPackError::UnknownFlags(w[2]));
    }
    if w[3] > MAX_PACK_ICONS {
        return Err(AnimatedIconPackError::TooManyIcons(w[3]));
    }
    if w[11] != 0 {
        return Err(AnimatedIconPackError::BadSectionLayout(
            "reserved header word must be 0",
        ));
    }
    let header = AnimatedIconPackHeader {
        version: w[1],
        flags: w[2],
        icon_count: w[3],
        meta_offset: w[4],
        meta_len: ByteLen(w[5]),
        index_offset: w[6],
        names_offset: w[7],
        names_len: ByteLen(w[8]),
        blobs_offset: w[9],
        blob_word_count: w[10],
        pack_hash: u64::from(w[12]) | (u64::from(w[13]) << 32),
    };
    validate_section_bounds(&header, byte_len)?;
    Ok(header)
}

fn validate_section_bounds(
    h: &AnimatedIconPackHeader,
    byte_len: usize,
) -> Result<(), AnimatedIconPackError> {
    let aligned = |off: u32, msg: &'static str| {
        if !off.is_multiple_of(4) {
            Err(AnimatedIconPackError::BadSectionLayout(msg))
        } else {
            Ok(off as usize)
        }
    };
    let meta_off = aligned(h.meta_offset, "meta_offset not 4-byte aligned")?;
    let meta_len = h.meta_len.as_usize();
    if meta_off < NVAP_HEADER_BYTES || meta_len > MAX_META_BYTES {
        return Err(AnimatedIconPackError::BadSectionLayout(
            "meta section out of range",
        ));
    }
    let meta_end = meta_off
        .checked_add(meta_len)
        .filter(|&e| e <= byte_len)
        .ok_or(AnimatedIconPackError::BadSectionLayout(
            "meta section exceeds pack length",
        ))?;

    let index_off = aligned(h.index_offset, "index_offset not 4-byte aligned")?;
    let index_bytes = (h.icon_count as usize)
        .checked_mul(NVAP_INDEX_ENTRY_BYTES)
        .ok_or(AnimatedIconPackError::BadSectionLayout(
            "index byte length overflow",
        ))?;
    let index_end = index_off
        .checked_add(index_bytes)
        .filter(|&e| index_off >= meta_end && e <= byte_len)
        .ok_or(AnimatedIconPackError::BadSectionLayout(
            "index section out of bounds",
        ))?;

    let names_end = if h.has_names() {
        let names_off = aligned(h.names_offset, "names_offset not 4-byte aligned")?;
        names_off
            .checked_add(h.names_len.as_usize())
            .filter(|&e| names_off >= index_end && e <= byte_len)
            .ok_or(AnimatedIconPackError::BadSectionLayout(
                "names section out of bounds",
            ))?
    } else {
        if h.names_offset != 0 || h.names_len.get() != 0 {
            return Err(AnimatedIconPackError::BadSectionLayout(
                "names offset/len non-zero without HAS_NAMES",
            ));
        }
        index_end
    };

    let blobs_off = aligned(h.blobs_offset, "blobs_offset not 4-byte aligned")?;
    let blobs_bytes = (h.blob_word_count as usize)
        .checked_mul(4)
        .ok_or(AnimatedIconPackError::BadSectionLayout(
            "blob slab byte length overflow",
        ))?;
    let _blobs_end = blobs_off
        .checked_add(blobs_bytes)
        .filter(|&e| blobs_off >= names_end && e == byte_len)
        .ok_or(AnimatedIconPackError::BadSectionLayout(
            "blob slab bounds mismatch",
        ))?;
    Ok(())
}

/// `const fn` header, section-bounds, and XXH64 integrity check for
/// `StaticAnimatedIconPack::from_static_words_const`.
pub(crate) const fn parse_header_words_const(words: &[u32]) -> Option<AnimatedIconPackHeader> {
    if words.len() < NVAP_HEADER_WORDS {
        return None;
    }
    let Some(byte_len) = words.len().checked_mul(4) else {
        return None;
    };
    if byte_len > MAX_PACK_BYTES {
        return None;
    }
    if words[0] != NVAP_MAGIC
        || words[1] != NVAP_VERSION
        || (words[2] & !NVAP_ALL_FLAGS) != 0
        || words[3] > MAX_PACK_ICONS
        || words[11] != 0
    {
        return None;
    }
    let header = AnimatedIconPackHeader {
        version: words[1],
        flags: words[2],
        icon_count: words[3],
        meta_offset: words[4],
        meta_len: ByteLen(words[5]),
        index_offset: words[6],
        names_offset: words[7],
        names_len: ByteLen(words[8]),
        blobs_offset: words[9],
        blob_word_count: words[10],
        pack_hash: (words[12] as u64) | ((words[13] as u64) << 32),
    };
    if !header.meta_offset.is_multiple_of(4)
        || !header.index_offset.is_multiple_of(4)
        || !header.blobs_offset.is_multiple_of(4)
    {
        return None;
    }
    let meta_off = header.meta_offset as usize;
    let meta_len = header.meta_len.as_usize();
    let Some(meta_end) = meta_off.checked_add(meta_len) else {
        return None;
    };
    if meta_off < NVAP_HEADER_BYTES || meta_len > MAX_META_BYTES || meta_end > byte_len {
        return None;
    }
    let index_off = header.index_offset as usize;
    let Some(index_bytes) = (header.icon_count as usize).checked_mul(NVAP_INDEX_ENTRY_BYTES) else {
        return None;
    };
    let Some(index_end) = index_off.checked_add(index_bytes) else {
        return None;
    };
    if index_off < meta_end || index_end > byte_len {
        return None;
    }
    let names_end = if header.has_names() {
        if !header.names_offset.is_multiple_of(4) {
            return None;
        }
        let noff = header.names_offset as usize;
        let nlen = header.names_len.as_usize();
        let Some(nend) = noff.checked_add(nlen) else {
            return None;
        };
        if noff < index_end || nend > byte_len {
            return None;
        }
        nend
    } else {
        if header.names_offset != 0 || header.names_len.get() != 0 {
            return None;
        }
        index_end
    };
    let blobs_off = header.blobs_offset as usize;
    let Some(blobs_bytes) = (header.blob_word_count as usize).checked_mul(4) else {
        return None;
    };
    let Some(blobs_end) = blobs_off.checked_add(blobs_bytes) else {
        return None;
    };
    if blobs_off < names_end || blobs_end != byte_len {
        return None;
    }
    let mut h = Xxh64Hasher::new(0);
    let mut i = 0;
    while i < 12 {
        h.update_u32(words[i]);
        i += 1;
    }
    let mut j = NVAP_HEADER_WORDS;
    while j < words.len() {
        h.update_u32(words[j]);
        j += 1;
    }
    if h.digest() != header.pack_hash {
        return None;
    }
    Some(header)
}

/// Decodes metadata strings from the metadata byte slice.
pub(crate) fn parse_metadata(
    meta: &[u8],
    icon_count: u32,
    has_names: bool,
) -> Result<AnimatedIconPackInfo<'_>, AnimatedIconPackError> {
    let mut r = ByteReader::new(meta);
    let prefix = read_meta_str(&mut r)?;
    if !crate::is_valid_segment(prefix) {
        return Err(AnimatedIconPackError::CorruptMetadata(format!(
            "invalid prefix {prefix:?}"
        )));
    }
    let license_spdx = read_meta_str(&mut r)?;
    let author = read_meta_str(&mut r)?;
    let version = read_meta_str(&mut r)?;
    Ok(AnimatedIconPackInfo {
        prefix,
        license_spdx,
        author,
        version,
        icon_count,
        has_names,
    })
}

fn read_meta_str<'a>(r: &mut ByteReader<'a>) -> Result<&'a str, AnimatedIconPackError> {
    r.read_str_u16(MAX_META_BYTES)
        .map_err(|err: CodecError| AnimatedIconPackError::CorruptMetadata(err.to_string()))
}

/// Decodes one [`AnimatedIconIndexEntry`] from raw bytes at byte offset `off`.
#[inline]
pub(crate) fn read_index_entry_bytes(bytes: &[u8], off: usize) -> Option<AnimatedIconIndexEntry> {
    let slice = bytes.get(off..off + NVAP_INDEX_ENTRY_BYTES)?;
    let mut r = ByteReader::new(slice);
    let key_lo = r.read_u32().ok()?;
    let key_hi = r.read_u32().ok()?;
    let word_offset = r.read_u32().ok()?;
    let word_len = r.read_u32().ok()?;
    let flags = AnimatedIconFlags(r.read_u32().ok()?);
    let name_offset = r.read_u32().ok()?;
    Some(AnimatedIconIndexEntry {
        key: Key64(u64::from(key_lo) | (u64::from(key_hi) << 32)),
        word_offset,
        word_len: WordLen(word_len),
        flags,
        name_offset,
    })
}

/// Decodes one [`AnimatedIconIndexEntry`] from aligned `u32` words at word index `word_idx`.
#[inline]
pub(crate) fn read_index_entry_words(
    words: &[u32],
    word_idx: usize,
) -> Option<AnimatedIconIndexEntry> {
    let s = words.get(word_idx..word_idx + NVAP_INDEX_ENTRY_WORDS)?;
    Some(AnimatedIconIndexEntry {
        key: Key64(u64::from(s[0]) | (u64::from(s[1]) << 32)),
        word_offset: s[2],
        word_len: WordLen(s[3]),
        flags: AnimatedIconFlags(s[4]),
        name_offset: s[5],
    })
}

/// Reads a single short name at `name_offset` inside `names_bytes`.
#[inline]
pub(crate) fn read_name_at(names_bytes: &[u8], name_offset: u32) -> Option<&str> {
    let off = name_offset as usize;
    let slice = names_bytes.get(off..)?;
    let mut r = ByteReader::new(slice);
    let name = r.read_str_u16(MAX_ICON_NAME_BYTES).ok()?;
    (!name.is_empty()).then_some(name)
}

/// Rounds `n` up to the next multiple of 4.
#[inline]
pub(crate) const fn align4(n: usize) -> usize {
    (n + 3) & !3
}
