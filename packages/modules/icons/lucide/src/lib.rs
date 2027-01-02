//! Official opt-in bundled Lucide `0.511.0` `NVIP` v1 binary icon pack and typed [`IconId`]
//! constants built on top of [`nativeview_icons`].
//!
//! All 134 canonical icons are 24x24 `currentColor` stroked vector paths (`stroke-width="2"`,
//! round caps and joins) precompiled into a 4-byte-aligned [`StaticIconPack`]
//! (`assets/pack.nvpack`). Steady-state lookups perform zero heap allocations and require zero
//! runtime XML or JSON parsing. Ergonomic v0.x / Feather aliases (`EDIT`, `FILTER`, `HOME`,
//! `CHECK_CIRCLE`, `SIDEBAR`, `SORT_ASC`, etc.) point directly to their canonical `0.511.0`
//! [`IconId`]s (`SQUARE_PEN`, `FUNNEL`, `HOUSE`, `CIRCLE_CHECK`, `PANEL_LEFT`,
//! `ARROW_UP_NARROW_WIDE`).
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_icons::IconRegistry;
//! use nativeview_icons_lucide::{self as icons, ARROW_RIGHT, CHECK, EDIT, SEARCH, SQUARE_PEN};
//!
//! let check = CHECK.resolve().expect("bundled check icon");
//! assert!(!check.mirror_rtl());
//! assert!(check.picture.as_static_words().is_some());
//!
//! assert_eq!(EDIT, SQUARE_PEN);
//! let arrow = icons::get(ARROW_RIGHT).expect("bundled arrow-right icon");
//! assert!(arrow.mirror_rtl());
//!
//! let registry = IconRegistry::new();
//! icons::mount(&registry);
//! assert!(registry.resolve(SEARCH.id()).is_some());
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg(feature = "builder")]
mod builder;
#[cfg(feature = "builder")]
mod catalog;
mod id;
mod names;

use nativeview_icons::{
    icon_key_parts, IconPack, IconPackError, IconRegistry, ResolvedIcon, StaticIconPack,
    NVIP_FLAG_HAS_NAMES, NVIP_HEADER_BYTES, NVIP_INDEX_ENTRY_BYTES,
};

#[cfg(feature = "builder")]
pub use builder::{build_pack, build_pack_with_names};
pub use id::IconId;
pub use names::*;

/// Canonical Iconify collection prefix (`"lucide"`).
pub const PREFIX: &str = "lucide";
/// SPDX license identifier for Lucide icon geometry (`"ISC"`).
pub const LICENSE_SPDX: &str = "ISC";
/// Upstream attribution string embedded in pack metadata.
pub const AUTHOR: &str = "Lucide Contributors";
/// Curated Lucide icon set version string embedded in pack metadata.
pub const PACK_VERSION: &str = "0.511.0";

/// Raw canonical `NVIP` v1 binary icon pack bytes (`assets/pack.nvpack`).
///
/// Useful for [`IconPack::parse`], [`nativeview_icons::OwnedIconPack::from_bytes`], typo
/// suggestions (`IconPack::suggest`), or forwarding to non-Rust Direct-FFI hosts.
pub const PACK_BYTES: &[u8] = include_bytes!("../assets/pack.nvpack");

const WORD_LEN: usize = PACK_BYTES.len() / 4;

const fn decode_le_words<const N: usize>(bytes: &[u8]) -> [u32; N] {
    assert!(
        bytes.len() == N * 4,
        "bundled NVIP icon pack byte length must be a multiple of 4"
    );
    let words = bytes.as_chunks().0;
    let mut out = [0u32; N];
    let mut i = 0;
    while i < N {
        out[i] = u32::from_le_bytes(words[i]);
        i += 1;
    }
    out
}

static PACK_WORDS: [u32; WORD_LEN] = decode_le_words::<WORD_LEN>(PACK_BYTES);

/// Pre-validated, 4-byte-aligned static `NVIP` v1 icon pack (`&'static [u32]`).
///
/// Header, section layout, XXH64 integrity digest, sorted keys, flags, and blob bounds are all
/// verified at compile time.
pub const PACK: StaticIconPack = StaticIconPack::from_static_words_const(&PACK_WORDS, PREFIX);

/// Returns the compile-time validated [`StaticIconPack`] for Lucide.
#[inline]
pub const fn pack() -> StaticIconPack {
    PACK
}

/// Returns the raw canonical `NVIP` v1 bytes (`assets/pack.nvpack`).
#[inline]
pub const fn pack_bytes() -> &'static [u8] {
    PACK_BYTES
}

/// Opens a zero-copy borrowed [`IconPack`] reader over [`PACK_BYTES`] (for name iteration and
/// Levenshtein typo suggestions).
#[inline]
pub fn icon_pack() -> Result<IconPack<'static>, IconPackError> {
    IconPack::parse(PACK_BYTES)
}

/// Resolves a typed [`IconId`] into a zero-allocation `&'static [u32]`-backed [`ResolvedIcon`].
#[inline]
pub fn get(id: IconId) -> Option<ResolvedIcon> {
    PACK.get_key(id.key())
}

/// Resolves an icon by canonical Lucide `0.511.0` short name (`"square-pen"`), full ID
/// (`"lucide:square-pen"`), or supported legacy alias (`"edit"` / `"lucide:edit"`) with zero
/// heap allocations.
#[inline]
pub fn lookup(name_or_id: &str) -> Option<ResolvedIcon> {
    let direct = if name_or_id.contains(':') {
        PACK.get(name_or_id)
    } else {
        PACK.get_name(name_or_id)
    };
    if direct.is_some() {
        return direct;
    }
    IconId::by_name(name_or_id).and_then(get)
}

/// Mounts [`PACK`] into `registry` under the `"lucide"` prefix.
///
/// Because [`PACK`] is a [`StaticIconPack`], mounting allocates no icon payload copies and
/// survives OS memory-pressure trims. `IconRegistry` indexes canonical Lucide `0.511.0` IDs
/// directly (for example `"lucide:square-pen"`, which alias constants like `EDIT.id()` already
/// return); use [`lookup`] or [`IconId::by_name`] when resolving raw legacy alias strings.
#[inline]
pub fn mount(registry: &IconRegistry) {
    registry.mount_static_pack(PACK);
}

/// Mounts [`PACK`] into [`IconRegistry::global`] under the `"lucide"` prefix.
#[inline]
pub fn mount_global() {
    mount(IconRegistry::global());
}

// Compile-time invariants verified at `const`-eval:
// - `PACK` validates NVIP header, section bounds, XXH64 digest, sorted keys, flags, and blob bounds.
// - Below: verifies `ALL` and `ALIASES` are strictly sorted (for O(log N) `IconId::by_name`),
//   `ALL.len() == icon_count`, every `IconId` in `ALL` exists in `PACK_BYTES` with matching
//   `Key64`, `IconFlags`, and byte-for-byte embedded name-table string, and every alias target
//   belongs to `ALL`.
// Full `SvgPicture` op-stream decode, stroke/cap/join checks, bounding-box sanity, and byte-for-byte
// builder reproducibility are verified by `tests/integrity.rs`.
const _: () = {
    const fn array_at<const N: usize>(bytes: &[u8], off: usize) -> [u8; N] {
        let mut out = [0; N];
        let mut i = 0;
        while i < N {
            out[i] = bytes[off + i];
            i += 1;
        }
        out
    }

    const fn read_u16_le(bytes: &[u8], off: usize) -> u16 {
        u16::from_le_bytes(array_at(bytes, off))
    }

    const fn read_u32_le(bytes: &[u8], off: usize) -> u32 {
        u32::from_le_bytes(array_at(bytes, off))
    }

    const fn bytes_lt(a: &[u8], b: &[u8]) -> bool {
        let mut i = 0;
        let min_len = if a.len() < b.len() { a.len() } else { b.len() };
        while i < min_len {
            if a[i] != b[i] {
                return a[i] < b[i];
            }
            i += 1;
        }
        a.len() < b.len()
    }

    const fn bytes_eq_slice(haystack: &[u8], off: usize, expected: &[u8]) -> bool {
        if off + expected.len() > haystack.len() {
            return false;
        }
        let mut i = 0;
        while i < expected.len() {
            if haystack[off + i] != expected[i] {
                return false;
            }
            i += 1;
        }
        true
    }

    assert!(PACK_BYTES.len() >= NVIP_HEADER_BYTES);
    assert!(PACK_BYTES.len().is_multiple_of(4));

    let header_flags = read_u32_le(PACK_BYTES, 8);
    assert!(
        (header_flags & NVIP_FLAG_HAS_NAMES) != 0,
        "bundled assets/pack.nvpack must embed the short-name table"
    );
    let icon_count = read_u32_le(PACK_BYTES, 12) as usize;
    let index_offset = read_u32_le(PACK_BYTES, 24) as usize;
    let names_offset = read_u32_le(PACK_BYTES, 28) as usize;
    let names_len = read_u32_le(PACK_BYTES, 32) as usize;
    assert!(
        ALL.len() == icon_count,
        "ALL constant table length must match bundled assets/pack.nvpack icon_count"
    );

    let mut i = 0;
    while i < ALL.len() {
        let item = ALL[i];
        if i > 0 {
            assert!(
                bytes_lt(ALL[i - 1].name().as_bytes(), item.name().as_bytes()),
                "ALL must be strictly sorted by short icon name"
            );
        }
        let expected_key = icon_key_parts(PREFIX, item.name()).0;
        assert!(item.key().0 == expected_key, "IconId key mismatch");

        // Binary search PACK_BYTES sorted Key64 index for `expected_key` and verify flags + name.
        let mut lo = 0usize;
        let mut hi = icon_count;
        let mut found_entry: Option<usize> = None;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let entry_off = index_offset + mid * NVIP_INDEX_ENTRY_BYTES;
            let key_lo = read_u32_le(PACK_BYTES, entry_off) as u64;
            let key_hi = read_u32_le(PACK_BYTES, entry_off + 4) as u64;
            let key = key_lo | (key_hi << 32);
            if key == expected_key {
                found_entry = Some(entry_off);
                break;
            } else if key < expected_key {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        assert!(
            found_entry.is_some(),
            "IconId constant missing from bundled assets/pack.nvpack"
        );
        if let Some(entry_off) = found_entry {
            let flags = read_u32_le(PACK_BYTES, entry_off + 16);
            assert!(
                flags == item.flags().0,
                "IconId flags mismatch with bundled assets/pack.nvpack"
            );
            let name_off = read_u32_le(PACK_BYTES, entry_off + 20) as usize;
            assert!(
                name_off + 2 <= names_len,
                "name_offset out of names section bounds"
            );
            let str_len = read_u16_le(PACK_BYTES, names_offset + name_off) as usize;
            assert!(
                name_off + 2 + str_len <= names_len,
                "embedded name string exceeds names section bounds"
            );
            assert!(
                str_len == item.name().len()
                    && bytes_eq_slice(PACK_BYTES, names_offset + name_off + 2, item.name().as_bytes()),
                "embedded name table entry does not match IconId::name()"
            );
        }
        i += 1;
    }

    // Verify ALIASES is strictly sorted and every alias targets a canonical entry in ALL.
    let mut a = 0;
    while a < ALIASES.len() {
        let (alias, target) = ALIASES[a];
        if a > 0 {
            assert!(
                bytes_lt(ALIASES[a - 1].0.as_bytes(), alias.as_bytes()),
                "ALIASES must be strictly sorted by alias name"
            );
        }
        let mut lo = 0usize;
        let mut hi = ALL.len();
        let mut target_in_all = false;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let cur = ALL[mid].name().as_bytes();
            let want = target.name().as_bytes();
            if cur.len() == want.len() && bytes_eq_slice(cur, 0, want) {
                target_in_all = ALL[mid].key().0 == target.key().0;
                break;
            } else if bytes_lt(cur, want) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        assert!(target_in_all, "ALIASES target must exist in ALL");
        a += 1;
    }
};
