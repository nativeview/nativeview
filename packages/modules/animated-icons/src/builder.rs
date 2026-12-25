//! Deterministic `NVAP` v1 binary animated icon pack builder with XXH64 content-hash blob
//! deduplication.

use std::collections::HashMap;
use std::fmt;

use nativeview_codec::ByteWriter;
use nativeview_hash::Key64;
use nativeview_lottie::{validate_lottie_words, LottieAsset};
use nativeview_store::FlatResource;

use crate::def::AnimatedIconFlags;
use crate::format::{
    align4, compute_pack_hash, MAX_ICON_NAME_BYTES, MAX_META_BYTES, MAX_PACK_ICONS,
    NVAP_FLAG_HAS_NAMES, NVAP_HEADER_BYTES, NVAP_INDEX_ENTRY_BYTES, NVAP_MAGIC, NVAP_VERSION,
};
use crate::{icon_key_parts, is_valid_segment};

/// Why [`AnimatedIconPackBuilder::build`] or [`AnimatedIconPackBuilder::add_icon`] failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnimatedIconPackBuildError {
    /// Pack collection prefix failed [`crate::is_valid_segment`] validation.
    InvalidPrefix(String),
    /// Icon short name failed segment or length validation.
    InvalidIconName(String),
    /// Icon metadata flags contained undefined bits.
    InvalidFlags(u32),
    /// Two staged icons produced the same name or `Key64` hash.
    DuplicateIcon(String),
    /// Staged icon count exceeded [`crate::MAX_PACK_ICONS`].
    TooManyIcons,
    /// Encoded pack metadata exceeded [`crate::MAX_META_BYTES`].
    MetadataTooLarge,
    /// Icon's [`LottieAsset`] failed canonical `nv.res.lottie` v2 encoding or validation.
    InvalidLottie(String),
}

impl fmt::Display for AnimatedIconPackBuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPrefix(p) => write!(f, "invalid animated icon pack prefix {p:?}"),
            Self::InvalidIconName(n) => write!(f, "invalid animated icon name {n:?}"),
            Self::InvalidFlags(fl) => write!(f, "invalid animated icon flags {fl:#x}"),
            Self::DuplicateIcon(n) => {
                write!(f, "duplicate animated icon name or Key64 collision: {n:?}")
            }
            Self::TooManyIcons => {
                write!(f, "animated icon pack exceeds max {MAX_PACK_ICONS} icons")
            }
            Self::MetadataTooLarge => {
                write!(
                    f,
                    "animated icon pack metadata exceeds {MAX_META_BYTES} bytes"
                )
            }
            Self::InvalidLottie(n) => {
                write!(f, "animated icon {n:?} failed nv.res.lottie v2 encoding")
            }
        }
    }
}

impl std::error::Error for AnimatedIconPackBuildError {}

struct PendingAnimatedIcon {
    name: String,
    key: Key64,
    content_hash: u64,
    words: Vec<u32>,
    flags: AnimatedIconFlags,
}

/// Deterministic `NVAP` v1 animated icon pack encoder.
///
/// Sorts entries by `Key64("prefix:name")`, deduplicates identical `nv.res.lottie` blobs by
/// content hash + exact word equality, optionally embeds the UTF-8 short-name table, and seals the
/// file with an XXH64 integrity digest.
#[derive(Default)]
pub struct AnimatedIconPackBuilder {
    prefix: String,
    license_spdx: String,
    author: String,
    version: String,
    include_names: bool,
    icons: Vec<PendingAnimatedIcon>,
}

impl AnimatedIconPackBuilder {
    /// Creates a new builder for animated icon collection `prefix` (e.g. `"generative-icons"`).
    #[must_use]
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

    /// Sets the SPDX license identifier stored in pack metadata (e.g. `"MIT"`).
    #[must_use]
    pub fn license_spdx(mut self, license: impl Into<String>) -> Self {
        self.license_spdx = license.into();
        self
    }

    /// Sets the author or upstream maintainer string stored in pack metadata.
    #[must_use]
    pub fn author(mut self, author: impl Into<String>) -> Self {
        self.author = author.into();
        self
    }

    /// Sets the collection version string stored in pack metadata.
    #[must_use]
    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.version = version.into();
        self
    }

    /// Controls whether the UTF-8 short-name table is embedded (default `true`).
    #[must_use]
    pub fn include_names(mut self, include: bool) -> Self {
        self.include_names = include;
        self
    }

    /// Adds an animated icon by short name with its [`LottieAsset`] and [`AnimatedIconFlags`].
    ///
    /// Automatically sets [`AnimatedIconFlags::HAS_SLOTS`] if `asset.header().slot_count > 0`.
    pub fn add_icon(
        &mut self,
        short_name: impl Into<String>,
        asset: &LottieAsset,
        flags: AnimatedIconFlags,
    ) -> Result<(), AnimatedIconPackBuildError> {
        let name = short_name.into();
        if !is_valid_segment(&name) || name.len() > MAX_ICON_NAME_BYTES {
            return Err(AnimatedIconPackBuildError::InvalidIconName(name));
        }
        if !flags.is_valid() {
            return Err(AnimatedIconPackBuildError::InvalidFlags(flags.0));
        }
        let mut words = Vec::with_capacity(asset.as_words().len());
        if !asset.write_words(&mut words) || !validate_lottie_words(&words) {
            return Err(AnimatedIconPackBuildError::InvalidLottie(name));
        }
        let flags = if asset.header().slot_count > 0 {
            flags.union(AnimatedIconFlags::HAS_SLOTS)
        } else {
            flags
        };
        let key = icon_key_parts(&self.prefix, &name);
        self.icons.push(PendingAnimatedIcon {
            name,
            key,
            content_hash: asset.content_hash(),
            words,
            flags,
        });
        Ok(())
    }

    /// Number of animated icons currently staged.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.icons.len()
    }

    /// Returns `true` when no icons have been staged yet.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.icons.is_empty()
    }

    /// Encodes the pack into canonical 4-byte-aligned `NVAP` v1 bytes.
    pub fn build(mut self) -> Result<Vec<u8>, AnimatedIconPackBuildError> {
        if !is_valid_segment(&self.prefix) {
            return Err(AnimatedIconPackBuildError::InvalidPrefix(self.prefix));
        }
        if self.icons.len() > MAX_PACK_ICONS as usize {
            return Err(AnimatedIconPackBuildError::TooManyIcons);
        }
        self.icons.sort_by_key(|i| i.key.0);
        for pair in self.icons.windows(2) {
            if pair[0].key.0 == pair[1].key.0 {
                return Err(AnimatedIconPackBuildError::DuplicateIcon(
                    pair[1].name.clone(),
                ));
            }
        }

        let mut meta = ByteWriter::new();
        for field in [&self.prefix, &self.license_spdx, &self.author, &self.version] {
            meta.write_str_u16(field)
                .map_err(|_| AnimatedIconPackBuildError::MetadataTooLarge)?;
        }
        let meta_bytes = meta.into_bytes();
        if meta_bytes.len() > MAX_META_BYTES {
            return Err(AnimatedIconPackBuildError::MetadataTooLarge);
        }
        let meta_offset = NVAP_HEADER_BYTES;
        let meta_len = meta_bytes.len();
        let meta_padded = align4(meta_len);

        let mut blob_words: Vec<u32> = Vec::new();
        let mut dedup: HashMap<u64, Vec<(u32, u32)>> = HashMap::new();
        let mut names = ByteWriter::new();
        let mut index_entries: Vec<[u32; 6]> = Vec::with_capacity(self.icons.len());

        for icon in &self.icons {
            let (word_offset, word_len) = intern_blob(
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
        let index_bytes = index_entries.len() * NVAP_INDEX_ENTRY_BYTES;
        let names_vec = names.into_bytes();
        let (flags, names_offset, names_len, blobs_offset) = if self.include_names {
            let noff = index_offset + index_bytes;
            let nlen = names_vec.len();
            let boff = noff + align4(nlen);
            (NVAP_FLAG_HAS_NAMES, noff, nlen, boff)
        } else {
            (0u32, 0usize, 0usize, index_offset + index_bytes)
        };

        let total_bytes = blobs_offset + blob_words.len() * 4;
        let mut out = ByteWriter::with_capacity(total_bytes);

        let header_words: [u32; 14] = [
            NVAP_MAGIC,
            NVAP_VERSION,
            flags,
            index_entries.len() as u32,
            meta_offset as u32,
            meta_len as u32,
            index_offset as u32,
            names_offset as u32,
            names_len as u32,
            blobs_offset as u32,
            blob_words.len() as u32,
            0, // reserved
            0, // hash_lo placeholder
            0, // hash_hi placeholder
        ];
        for w in header_words {
            out.write_u32(w);
        }

        out.write_raw(&meta_bytes);
        for _ in 0..(meta_padded - meta_len) {
            out.write_u8(0);
        }

        for entry in &index_entries {
            for &w in entry {
                out.write_u32(w);
            }
        }

        if self.include_names {
            out.write_raw(&names_vec);
            for _ in 0..(align4(names_len) - names_len) {
                out.write_u8(0);
            }
        }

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

fn intern_blob(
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
