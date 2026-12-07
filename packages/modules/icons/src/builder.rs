//! Deterministic `NVIP` v1 binary icon pack builder with content-hash blob deduplication.

use std::collections::HashMap;
use std::fmt;

use nativeview_codec::ByteWriter;
use nativeview_hash::Key64;
use nativeview_store::FlatResource;
use nativeview_svg::SvgPicture;

use crate::def::IconFlags;
use crate::format::{
    align4, compute_pack_hash, MAX_ICON_NAME_BYTES, MAX_META_BYTES, MAX_PACK_ICONS,
    NVIP_FLAG_HAS_NAMES, NVIP_HEADER_BYTES, NVIP_INDEX_ENTRY_BYTES, NVIP_MAGIC, NVIP_VERSION,
};
use crate::{icon_key_parts, is_valid_segment};

/// Why [`IconPackBuilder::build`] failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IconPackBuildError {
    /// Pack collection prefix failed [`crate::is_valid_segment`] validation.
    InvalidPrefix(String),
    /// Icon short name failed segment or length validation.
    InvalidIconName(String),
    /// Two staged icons produced the same name or `Key64` hash.
    DuplicateIcon(String),
    /// Staged icon count exceeded [`crate::MAX_PACK_ICONS`].
    TooManyIcons,
    /// Encoded pack metadata exceeded the 4 KiB cap.
    MetadataTooLarge,
    /// Icon's `SvgPicture` failed canonical `nv.res.svg_picture` encoding or validation.
    InvalidPicture(String),
}

impl fmt::Display for IconPackBuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPrefix(p) => write!(f, "invalid icon pack prefix {p:?}"),
            Self::InvalidIconName(n) => write!(f, "invalid icon name {n:?}"),
            Self::DuplicateIcon(n) => write!(f, "duplicate icon name or Key64 collision: {n:?}"),
            Self::TooManyIcons => write!(f, "icon pack exceeds max {MAX_PACK_ICONS} icons"),
            Self::MetadataTooLarge => write!(f, "icon pack metadata exceeds {MAX_META_BYTES} bytes"),
            Self::InvalidPicture(n) => write!(f, "icon {n:?} failed nv.res.svg_picture encoding"),
        }
    }
}

impl std::error::Error for IconPackBuildError {}

struct PendingIcon {
    name: String,
    key: Key64,
    content_hash: u64,
    words: Vec<u32>,
    flags: IconFlags,
}

/// Deterministic `NVIP` v1 icon pack encoder.
///
/// Sorts entries by `Key64("prefix:name")`, deduplicates identical pictures (including aliases)
/// into a single shared blob slice, optionally writes the UTF-8 short-name table, and seals the
/// file with an XXH64 integrity hash.
#[derive(Default)]
pub struct IconPackBuilder {
    prefix: String,
    license_spdx: String,
    author: String,
    version: String,
    include_names: bool,
    icons: Vec<PendingIcon>,
}

impl IconPackBuilder {
    /// Creates a new builder for icon collection `prefix` (e.g., `"lucide"`).
    pub fn new(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
            license_spdx: String::new(),
            author: String::new(),
            version: String::new(),
            include_names: true,
            icons: Vec::new(),
        }
    }

    /// Sets the SPDX license identifier stored in pack metadata (e.g. `"ISC"` or `"MIT"`).
    pub fn license_spdx(mut self, license: impl Into<String>) -> Self {
        self.license_spdx = license.into();
        self
    }

    /// Sets the author or upstream maintainer string stored in pack metadata.
    pub fn author(mut self, author: impl Into<String>) -> Self {
        self.author = author.into();
        self
    }

    /// Sets the icon collection version string stored in pack metadata.
    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.version = version.into();
        self
    }

    /// Controls whether the UTF-8 short-name table is embedded (default `true`; set `false` for
    /// smallest possible production bundles when search/suggestions are not needed).
    pub fn include_names(mut self, include: bool) -> Self {
        self.include_names = include;
        self
    }

    /// Adds an icon by short name (e.g., `"search"`) with its [`SvgPicture`] and [`IconFlags`].
    pub fn add_icon(
        &mut self,
        short_name: impl Into<String>,
        picture: &SvgPicture,
        flags: IconFlags,
    ) -> Result<(), IconPackBuildError> {
        let name = short_name.into();
        if !is_valid_segment(&name) || name.len() > MAX_ICON_NAME_BYTES {
            return Err(IconPackBuildError::InvalidIconName(name));
        }
        let mut words = Vec::new();
        if !picture.write_words(&mut words) || !SvgPicture::validate(&words) {
            return Err(IconPackBuildError::InvalidPicture(name));
        }
        let flags = if !picture.has_current_color() {
            flags.union(IconFlags::MULTICOLOR)
        } else {
            flags
        };
        let key = icon_key_parts(&self.prefix, &name);
        self.icons.push(PendingIcon {
            name,
            key,
            content_hash: picture.content_hash,
            words,
            flags,
        });
        Ok(())
    }

    /// Number of icons currently staged.
    #[inline]
    pub fn len(&self) -> usize {
        self.icons.len()
    }

    /// Returns `true` when no icons have been staged yet.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.icons.is_empty()
    }

    /// Encodes the pack into canonical 4-byte-aligned `NVIP` v1 bytes.
    pub fn build(mut self) -> Result<Vec<u8>, IconPackBuildError> {
        if !is_valid_segment(&self.prefix) {
            return Err(IconPackBuildError::InvalidPrefix(self.prefix));
        }
        if self.icons.len() > MAX_PACK_ICONS as usize {
            return Err(IconPackBuildError::TooManyIcons);
        }
        self.icons.sort_by_key(|i| i.key.0);
        for pair in self.icons.windows(2) {
            if pair[0].key.0 == pair[1].key.0 {
                return Err(IconPackBuildError::DuplicateIcon(pair[1].name.clone()));
            }
        }

        // 1. Metadata section.
        let mut meta = ByteWriter::new();
        write_len_str(&mut meta, &self.prefix)?;
        write_len_str(&mut meta, &self.license_spdx)?;
        write_len_str(&mut meta, &self.author)?;
        write_len_str(&mut meta, &self.version)?;
        let meta_bytes = meta.into_bytes();
        if meta_bytes.len() > MAX_META_BYTES {
            return Err(IconPackBuildError::MetadataTooLarge);
        }
        let meta_offset = NVIP_HEADER_BYTES;
        let meta_len = meta_bytes.len();
        let meta_padded = align4(meta_len);

        // 2. Deduplicated blob slab + optional names table + index entries.
        let mut blob_words: Vec<u32> = Vec::new();
        let mut dedup: HashMap<u64, Vec<(u32, u32)>> = HashMap::new();
        let mut names = ByteWriter::new();
        let mut index_entries: Vec<[u32; 6]> = Vec::with_capacity(self.icons.len());

        for icon in &self.icons {
            let (word_offset, word_len) = find_or_append_blob(
                &mut blob_words,
                &mut dedup,
                icon.content_hash,
                &icon.words,
            );
            let name_offset = if self.include_names {
                let off = names.len() as u32;
                names.write_u16(icon.name.len() as u16);
                names.write_raw(icon.name.as_bytes());
                off
            } else {
                0
            };
            index_entries.push([
                icon.key.0 as u32,
                (icon.key.0 >> 32) as u32,
                word_offset,
                word_len,
                icon.flags.0,
                name_offset,
            ]);
        }

        let index_offset = meta_offset + meta_padded;
        let index_bytes = index_entries.len() * NVIP_INDEX_ENTRY_BYTES;
        let names_vec = names.into_bytes();
        let (flags, names_offset, names_len, blobs_offset) = if self.include_names {
            let noff = index_offset + index_bytes;
            let nlen = names_vec.len();
            let boff = noff + align4(nlen);
            (NVIP_FLAG_HAS_NAMES, noff, nlen, boff)
        } else {
            (0u32, 0usize, 0usize, index_offset + index_bytes)
        };

        let total_bytes = blobs_offset + blob_words.len() * 4;
        let mut out = ByteWriter::with_capacity(total_bytes);

        // Header (14 words, hash placeholder 0 filled below).
        out.write_u32(NVIP_MAGIC);
        out.write_u32(NVIP_VERSION);
        out.write_u32(flags);
        out.write_u32(index_entries.len() as u32);
        out.write_u32(meta_offset as u32);
        out.write_u32(meta_len as u32);
        out.write_u32(index_offset as u32);
        out.write_u32(names_offset as u32);
        out.write_u32(names_len as u32);
        out.write_u32(blobs_offset as u32);
        out.write_u32(blob_words.len() as u32);
        out.write_u32(0); // reserved
        out.write_u32(0); // hash_lo placeholder
        out.write_u32(0); // hash_hi placeholder

        // Metadata + alignment padding.
        out.write_raw(&meta_bytes);
        pad_zeros(&mut out, meta_padded - meta_len);

        // Sorted index table.
        for entry in &index_entries {
            for &w in entry {
                out.write_u32(w);
            }
        }

        // Optional names table + alignment padding.
        if self.include_names {
            out.write_raw(&names_vec);
            pad_zeros(&mut out, align4(names_len) - names_len);
        }

        // Blob slab.
        for &w in &blob_words {
            out.write_u32(w);
        }

        let mut bytes = out.into_bytes();
        let hash = compute_pack_hash(&bytes);
        bytes[48..52].copy_from_slice(&(hash as u32).to_le_bytes());
        bytes[52..56].copy_from_slice(&((hash >> 32) as u32).to_le_bytes());
        Ok(bytes)
    }
}

fn write_len_str(out: &mut ByteWriter, s: &str) -> Result<(), IconPackBuildError> {
    out.write_str_u16(s)
        .map_err(|_| IconPackBuildError::MetadataTooLarge)
}

fn pad_zeros(out: &mut ByteWriter, count: usize) {
    for _ in 0..count {
        out.write_u8(0);
    }
}

fn find_or_append_blob(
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
