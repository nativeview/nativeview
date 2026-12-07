//! Zero-cost Iconify-compatible vector icons built on [`nativeview_svg`] (`nv.svg`).
//!
//! - [`IconDef`]: 32-byte `Copy` compile-time icon handle backed by `&'static SvgPicture` (zero
//!   decode, zero hash, zero allocation at runtime).
//! - [`StaticIconPack`] / [`IconPack`] / [`OwnedIconPack`]: 4-byte-aligned `NVIP` v1 binary icon
//!   packs with sorted `Key64` (`const fn xxh64`) O(log N) lookup, alias blob deduplication, and
//!   zero JSON/XML runtime dependencies.
//! - [`IconPackBuilder`]: deterministic `NVIP` v1 encoder validating every picture before packing.
//! - [`IconRegistry`]: process-wide or scoped resolver combining static `IconDef`s, zero-alloc
//!   `StaticIconPack`s, mounted `OwnedIconPack`s, and optional `AssetSourceChain` lazy pack loads.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod builder;
mod def;
mod format;
mod pack;
mod registry;

pub use builder::{IconPackBuildError, IconPackBuilder};
pub use def::{IconDef, IconFlags, ResolvedIcon};
pub use format::{
    ByteLen, IconIndexEntry, IconPackError, IconPackHeader, IconPackInfo, WordLen, MAX_PACK_BYTES,
    MAX_PACK_ICONS, NVIP_FLAG_HAS_NAMES, NVIP_HEADER_BYTES, NVIP_HEADER_WORDS,
    NVIP_INDEX_ENTRY_BYTES, NVIP_INDEX_ENTRY_WORDS, NVIP_MAGIC, NVIP_VERSION,
};
pub use pack::{IconPack, OwnedIconPack, StaticIconPack};
pub use registry::{IconRegistry, DEFAULT_ICON_ASSET_DIR};

use nativeview_hash::Key64;

/// Splits a canonical Iconify identifier `"<prefix>:<name>"` into `(prefix, name)`.
///
/// Rejects empty prefixes, empty names, whitespace, and path separators.
#[inline]
pub fn split_icon_id(id: &str) -> Option<(&str, &str)> {
    let (prefix, name) = id.split_once(':')?;
    if !is_valid_segment(prefix) || !is_valid_segment(name) {
        return None;
    }
    Some((prefix, name))
}

/// Validates one Iconify identifier segment (`prefix` or `name`): non-empty ASCII
/// `[a-z0-9_-]` (plus `.` for versioned names), never containing `/` or `\`.
#[inline]
pub const fn is_valid_segment(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > 128 {
        return false;
    }
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let ok = b.is_ascii_lowercase()
            || b.is_ascii_digit()
            || b == b'-'
            || b == b'_'
            || b == b'.';
        if !ok {
            return false;
        }
        i += 1;
    }
    true
}

/// Canonical `Key64` (`const fn xxh64`) for a full `"<prefix>:<name>"` icon identifier.
#[inline]
pub const fn icon_key(full_id: &str) -> Key64 {
    Key64::of(full_id)
}

/// Canonical `Key64` (`const fn xxh64`) for a `(prefix, name)` pair without allocating `"prefix:name"`.
#[inline]
pub const fn icon_key_parts(prefix: &str, name: &str) -> Key64 {
    let mut h = nativeview_hash::Xxh64Hasher::new(0);
    h.update(prefix.as_bytes());
    h.update(b":");
    h.update(name.as_bytes());
    Key64(h.digest())
}

/// Heuristic for directional icon names (arrows, chevrons, undo/redo, reply/forward, logout,
/// list/indent/align directional glyphs) that should default to `IconFlags::MIRROR_RTL`.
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
    SUFFIXES.iter().any(|s| name.ends_with(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_key_parts_matches_icon_key() {
        assert_eq!(icon_key("lucide:search"), icon_key_parts("lucide", "search"));
        assert_eq!(icon_key("mdi:home-outline"), icon_key_parts("mdi", "home-outline"));
        assert_eq!(split_icon_id("lucide:search"), Some(("lucide", "search")));
        assert_eq!(split_icon_id("lucide:"), None);
        assert_eq!(split_icon_id(":search"), None);
        assert_eq!(split_icon_id("../evil:search"), None);
        assert_eq!(split_icon_id("lucide:Search"), None);
        assert!(is_directional_icon_name("arrow-right"));
        assert!(is_directional_icon_name("chevron-left"));
        assert!(is_directional_icon_name("align-left"));
        assert!(!is_directional_icon_name("search"));
        assert!(!is_directional_icon_name("home"));
    }
}
