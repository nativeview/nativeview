//! `NVIP` v1 binary icon pack wire format constants, header, metadata, and strict validation.
//!
//! Layout (all sections 4-byte aligned, little-endian `u32` words):
//! ```text
//! [0..56)              Header (14 u32 words: magic, version, flags, counts, offsets, XXH64 hash)
//! [meta_offset..)      Metadata (4 len-prefixed UTF-8 strings: prefix, license_spdx, author, version)
//! [index_offset..)     Sorted Index (icon_count × 24 bytes: key_lo, key_hi, word_off, word_len, flags, name_off)
//! [names_offset..)     Optional Name Table (u16 len + UTF-8 short name per icon, when HAS_NAMES)
//! [blobs_offset..)     Canonical validated `nv.res.svg_picture` u32 word slab
//! ```

use std::fmt;

use nativeview_codec::{ByteReader, CodecError};
use nativeview_hash::{Key64, Xxh64Hasher};

use crate::def::IconFlags;

/// Little-endian magic word `"NVIP"` (`0x5049_564E`).
pub const NVIP_MAGIC: u32 = u32::from_le_bytes(*b"NVIP");
/// Current `NVIP` binary pack format version.
pub const NVIP_VERSION: u32 = 1;
/// Header flag: pack includes the short-name UTF-8 string table (for search & typo suggestions).
pub const NVIP_FLAG_HAS_NAMES: u32 = 1 << 0;
/// Mask of all recognized header flags.
pub const NVIP_ALL_FLAGS: u32 = NVIP_FLAG_HAS_NAMES;

/// Header size in `u32` words (`14`).
pub const NVIP_HEADER_WORDS: usize = 14;
/// Header size in bytes (`56`).
pub const NVIP_HEADER_BYTES: usize = NVIP_HEADER_WORDS * 4;
/// Index entry size in `u32` words (`6`).
pub const NVIP_INDEX_ENTRY_WORDS: usize = 6;
/// Index entry size in bytes (`24`).
pub const NVIP_INDEX_ENTRY_BYTES: usize = NVIP_INDEX_ENTRY_WORDS * 4;

/// Maximum icons allowed in a single `NVIP` pack (bounds adversarial inputs).
pub const MAX_PACK_ICONS: u32 = 65_536;
/// Maximum byte length of a single `NVIP` pack (64 MiB).
pub const MAX_PACK_BYTES: usize = 64 * 1024 * 1024;
/// Maximum byte length of the metadata section.
pub const MAX_META_BYTES: usize = 4096;
/// Maximum byte length of a single icon short name.
pub const MAX_ICON_NAME_BYTES: usize = 128;

/// Zero-cost byte length of an `NVIP` v1 section.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ByteLen(pub u32);

impl ByteLen {
    /// Zero-byte length.
    pub const ZERO: Self = Self(0);

    /// Returns the raw `u32` byte count.
    #[inline]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Returns the byte count widened to `usize`.
    #[inline]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

/// Zero-cost `u32` word length of an `NVIP` v1 SVG picture blob.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WordLen(pub u32);

impl WordLen {
    /// Zero-word length.
    pub const ZERO: Self = Self(0);

    /// Returns the raw `u32` word count.
    #[inline]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Returns the word count widened to `usize`.
    #[inline]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

/// Decoded `NVIP` v1 file header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconPackHeader {
    /// Binary format version (`NVIP_VERSION`).
    pub version: u32,
    /// Header feature flags bitmask (e.g. [`NVIP_FLAG_HAS_NAMES`]).
    pub flags: u32,
    /// Total number of icons indexed in this pack.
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
    /// 4-byte-aligned byte offset of the deduplicated `SvgPicture` word slab.
    pub blobs_offset: u32,
    /// Total number of `u32` words in the picture blob slab.
    pub blob_word_count: u32,
    /// XXH64 integrity digest sealing header words `0..12` and all payload bytes.
    pub pack_hash: u64,
}

impl IconPackHeader {
    /// Returns `true` when the pack includes the optional UTF-8 short-name table.
    #[inline]
    pub const fn has_names(&self) -> bool {
        (self.flags & NVIP_FLAG_HAS_NAMES) != 0
    }
}

/// Borrowed metadata decoded from an `NVIP` v1 pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconPackInfo<'a> {
    /// Iconify collection prefix (e.g. `"lucide"`).
    pub prefix: &'a str,
    /// SPDX license identifier for the collection (may be empty).
    pub license_spdx: &'a str,
    /// Collection author or upstream credit (may be empty).
    pub author: &'a str,
    /// Collection version string (may be empty).
    pub version: &'a str,
    /// Total number of icons in the pack.
    pub icon_count: u32,
    /// Whether the short-name string table is embedded.
    pub has_names: bool,
}

/// One entry in the sorted `NVIP` index table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconIndexEntry {
    /// Canonical `Key64("prefix:name")` lookup key.
    pub key: Key64,
    /// Starting `u32` word offset within the blob slab.
    pub word_offset: u32,
    /// Length of the icon's `SvgPicture` payload in `u32` words.
    pub word_len: WordLen,
    /// Per-icon rendering metadata flags.
    pub flags: IconFlags,
    /// Byte offset of the icon's short name inside the names section (`0` if absent).
    pub name_offset: u32,
}

/// Why an `NVIP` binary pack failed validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IconPackError {
    /// Input buffer is shorter than the 56-byte `NVIP` header.
    TooShort,
    /// Input buffer exceeds [`MAX_PACK_BYTES`].
    TooLarge,
    /// Input byte length is not a multiple of 4.
    UnalignedLength,
    /// Header magic word did not match [`NVIP_MAGIC`].
    BadMagic(u32),
    /// Header version is not [`NVIP_VERSION`].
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
    /// A picture blob failed `nv.res.svg_picture` validation.
    InvalidPictureBlob,
}

impl fmt::Display for IconPackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => f.write_str("NVIP pack is shorter than the 56-byte header"),
            Self::TooLarge => f.write_str("NVIP pack exceeds maximum allowed size"),
            Self::UnalignedLength => f.write_str("NVIP pack byte length must be a multiple of 4"),
            Self::BadMagic(m) => write!(f, "invalid NVIP magic {m:#010x}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported NVIP version {v}"),
            Self::UnknownFlags(fl) => write!(f, "unknown NVIP header flags {fl:#x}"),
            Self::TooManyIcons(n) => write!(f, "NVIP icon count {n} exceeds cap {MAX_PACK_ICONS}"),
            Self::BadSectionLayout(msg) => write!(f, "invalid NVIP section layout: {msg}"),
            Self::HashMismatch => f.write_str("NVIP pack integrity hash mismatch"),
            Self::CorruptMetadata(msg) => write!(f, "corrupt NVIP metadata: {msg}"),
            Self::UnsortedOrDuplicateKey => f.write_str("NVIP index keys are not strictly ascending"),
            Self::InvalidIndexEntry => f.write_str("NVIP index entry out of bounds or invalid flags"),
            Self::InvalidPictureBlob => f.write_str("NVIP picture blob failed nv.res.svg_picture validation"),
        }
    }
}

impl std::error::Error for IconPackError {}

/// Computes the canonical `NVIP` XXH64 integrity digest over header words `0..12` (48 bytes)
/// followed by all payload bytes starting at byte 56.
#[inline]
pub(crate) fn compute_pack_hash(bytes: &[u8]) -> u64 {
    let mut h = Xxh64Hasher::new(0);
    h.update(&bytes[..48]);
    h.update(&bytes[NVIP_HEADER_BYTES..]);
    h.digest()
}

/// Computes the canonical `NVIP` XXH64 integrity digest from `u32` words (word-aligned fast path).
#[inline]
pub(crate) fn compute_pack_hash_words(words: &[u32]) -> u64 {
    let mut h = Xxh64Hasher::new(0);
    for &w in &words[..12] {
        h.update_u32(w);
    }
    for &w in &words[NVIP_HEADER_WORDS..] {
        h.update_u32(w);
    }
    h.digest()
}

/// Validates and parses an `NVIP` v1 header from raw bytes.
pub(crate) fn parse_header_bytes(bytes: &[u8]) -> Result<IconPackHeader, IconPackError> {
    if bytes.len() < NVIP_HEADER_BYTES {
        return Err(IconPackError::TooShort);
    }
    if bytes.len() > MAX_PACK_BYTES {
        return Err(IconPackError::TooLarge);
    }
    if !bytes.len().is_multiple_of(4) {
        return Err(IconPackError::UnalignedLength);
    }
    let mut r = ByteReader::new(&bytes[..NVIP_HEADER_BYTES]);
    let w = |r: &mut ByteReader<'_>| r.read_u32().map_err(|_| IconPackError::TooShort);
    let words = [
        w(&mut r)?,
        w(&mut r)?,
        w(&mut r)?,
        w(&mut r)?,
        w(&mut r)?,
        w(&mut r)?,
        w(&mut r)?,
        w(&mut r)?,
        w(&mut r)?,
        w(&mut r)?,
        w(&mut r)?,
        w(&mut r)?,
        w(&mut r)?,
        w(&mut r)?,
    ];
    let header = validate_header_words(&words, bytes.len())?;
    if compute_pack_hash(bytes) != header.pack_hash {
        return Err(IconPackError::HashMismatch);
    }
    Ok(header)
}

/// Validates an `NVIP` v1 header from aligned `u32` words.
pub(crate) fn parse_header_words(words: &[u32]) -> Result<IconPackHeader, IconPackError> {
    if words.len() < NVIP_HEADER_WORDS {
        return Err(IconPackError::TooShort);
    }
    let byte_len = words
        .len()
        .checked_mul(4)
        .filter(|&n| n <= MAX_PACK_BYTES)
        .ok_or(IconPackError::TooLarge)?;
    let mut hdr = [0u32; NVIP_HEADER_WORDS];
    hdr.copy_from_slice(&words[..NVIP_HEADER_WORDS]);
    let header = validate_header_words(&hdr, byte_len)?;
    if compute_pack_hash_words(words) != header.pack_hash {
        return Err(IconPackError::HashMismatch);
    }
    Ok(header)
}

fn validate_header_words(
    w: &[u32; NVIP_HEADER_WORDS],
    byte_len: usize,
) -> Result<IconPackHeader, IconPackError> {
    if w[0] != NVIP_MAGIC {
        return Err(IconPackError::BadMagic(w[0]));
    }
    if w[1] != NVIP_VERSION {
        return Err(IconPackError::UnsupportedVersion(w[1]));
    }
    if (w[2] & !NVIP_ALL_FLAGS) != 0 {
        return Err(IconPackError::UnknownFlags(w[2]));
    }
    if w[3] > MAX_PACK_ICONS {
        return Err(IconPackError::TooManyIcons(w[3]));
    }
    if w[11] != 0 {
        return Err(IconPackError::BadSectionLayout("reserved header word must be 0"));
    }
    let header = IconPackHeader {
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

fn validate_section_bounds(h: &IconPackHeader, byte_len: usize) -> Result<(), IconPackError> {
    let check_align = |off: u32, msg: &'static str| {
        if !off.is_multiple_of(4) {
            Err(IconPackError::BadSectionLayout(msg))
        } else {
            Ok(off as usize)
        }
    };
    let meta_off = check_align(h.meta_offset, "meta_offset not 4-byte aligned")?;
    let meta_len = h.meta_len.as_usize();
    if meta_off < NVIP_HEADER_BYTES || meta_len > MAX_META_BYTES {
        return Err(IconPackError::BadSectionLayout("meta section out of range"));
    }
    let meta_end = meta_off
        .checked_add(meta_len)
        .filter(|&e| e <= byte_len)
        .ok_or(IconPackError::BadSectionLayout("meta section exceeds pack length"))?;

    let index_off = check_align(h.index_offset, "index_offset not 4-byte aligned")?;
    let index_bytes = (h.icon_count as usize)
        .checked_mul(NVIP_INDEX_ENTRY_BYTES)
        .ok_or(IconPackError::BadSectionLayout("index byte length overflow"))?;
    let index_end = index_off
        .checked_add(index_bytes)
        .filter(|&e| index_off >= meta_end && e <= byte_len)
        .ok_or(IconPackError::BadSectionLayout("index section out of bounds"))?;

    let names_end = if h.has_names() {
        let names_off = check_align(h.names_offset, "names_offset not 4-byte aligned")?;
        names_off
            .checked_add(h.names_len.as_usize())
            .filter(|&e| names_off >= index_end && e <= byte_len)
            .ok_or(IconPackError::BadSectionLayout("names section out of bounds"))?
    } else {
        if h.names_offset != 0 || h.names_len.get() != 0 {
            return Err(IconPackError::BadSectionLayout("names offset/len non-zero without HAS_NAMES"));
        }
        index_end
    };

    let blobs_off = check_align(h.blobs_offset, "blobs_offset not 4-byte aligned")?;
    let blobs_bytes = (h.blob_word_count as usize)
        .checked_mul(4)
        .ok_or(IconPackError::BadSectionLayout("blob slab byte length overflow"))?;
    let blobs_end = blobs_off
        .checked_add(blobs_bytes)
        .filter(|&e| blobs_off >= names_end && e == byte_len)
        .ok_or(IconPackError::BadSectionLayout("blob slab bounds mismatch"))?;
    let _ = blobs_end;
    Ok(())
}

/// `const fn` header + section bounds validation for `StaticIconPack::from_static_words_const`.
pub(crate) const fn parse_header_words_const(words: &[u32]) -> Option<IconPackHeader> {
    if words.len() < NVIP_HEADER_WORDS {
        return None;
    }
    if words.len() > MAX_PACK_BYTES / 4 {
        return None;
    }
    let byte_len = words.len() * 4;
    if words[0] != NVIP_MAGIC
        || words[1] != NVIP_VERSION
        || (words[2] & !NVIP_ALL_FLAGS) != 0
        || words[3] > MAX_PACK_ICONS
        || words[11] != 0
    {
        return None;
    }
    let header = IconPackHeader {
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
    if meta_off < NVIP_HEADER_BYTES || meta_len > MAX_META_BYTES || meta_off + meta_len > byte_len {
        return None;
    }
    let index_off = header.index_offset as usize;
    let index_bytes = (header.icon_count as usize) * NVIP_INDEX_ENTRY_BYTES;
    if index_off < meta_off + meta_len || index_off + index_bytes > byte_len {
        return None;
    }
    let names_end = if header.has_names() {
        if !header.names_offset.is_multiple_of(4) {
            return None;
        }
        let noff = header.names_offset as usize;
        let nlen = header.names_len.as_usize();
        if noff < index_off + index_bytes || noff + nlen > byte_len {
            return None;
        }
        noff + nlen
    } else {
        if header.names_offset != 0 || header.names_len.get() != 0 {
            return None;
        }
        index_off + index_bytes
    };
    let blobs_off = header.blobs_offset as usize;
    let blobs_bytes = (header.blob_word_count as usize) * 4;
    if blobs_off < names_end || blobs_off + blobs_bytes != byte_len {
        return None;
    }
    // Verify XXH64 integrity hash in const fn.
    let mut h = Xxh64Hasher::new(0);
    let mut i = 0;
    while i < 12 {
        h.update_u32(words[i]);
        i += 1;
    }
    let mut j = NVIP_HEADER_WORDS;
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
) -> Result<IconPackInfo<'_>, IconPackError> {
    let mut r = ByteReader::new(meta);
    let prefix = read_meta_str(&mut r)?;
    if !crate::is_valid_segment(prefix) {
        return Err(IconPackError::CorruptMetadata(format!("invalid prefix {prefix:?}")));
    }
    let license_spdx = read_meta_str(&mut r)?;
    let author = read_meta_str(&mut r)?;
    let version = read_meta_str(&mut r)?;
    Ok(IconPackInfo {
        prefix,
        license_spdx,
        author,
        version,
        icon_count,
        has_names,
    })
}

fn read_meta_str<'a>(r: &mut ByteReader<'a>) -> Result<&'a str, IconPackError> {
    r.read_str_u16(MAX_META_BYTES).map_err(map_meta_err)
}

fn map_meta_err(err: CodecError) -> IconPackError {
    IconPackError::CorruptMetadata(err.to_string())
}

/// Decodes one `IconIndexEntry` from raw bytes at byte offset `off`.
#[inline]
pub(crate) fn read_index_entry_bytes(bytes: &[u8], off: usize) -> Option<IconIndexEntry> {
    let slice = bytes.get(off..off + NVIP_INDEX_ENTRY_BYTES)?;
    let mut r = ByteReader::new(slice);
    let key_lo = r.read_u32().ok()?;
    let key_hi = r.read_u32().ok()?;
    let word_offset = r.read_u32().ok()?;
    let word_len = r.read_u32().ok()?;
    let flags = IconFlags(r.read_u32().ok()?);
    let name_offset = r.read_u32().ok()?;
    Some(IconIndexEntry {
        key: Key64(u64::from(key_lo) | (u64::from(key_hi) << 32)),
        word_offset,
        word_len: WordLen(word_len),
        flags,
        name_offset,
    })
}

/// Decodes one `IconIndexEntry` from aligned `u32` words at word index `word_idx`.
#[inline]
pub(crate) fn read_index_entry_words(words: &[u32], word_idx: usize) -> Option<IconIndexEntry> {
    let s = words.get(word_idx..word_idx + NVIP_INDEX_ENTRY_WORDS)?;
    Some(IconIndexEntry {
        key: Key64(u64::from(s[0]) | (u64::from(s[1]) << 32)),
        word_offset: s[2],
        word_len: WordLen(s[3]),
        flags: IconFlags(s[4]),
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
