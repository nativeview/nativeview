//! Iconify-compatible vector icon definitions, deterministic `NVIP` v1 binary packs, and a
//! memory-pressure-aware runtime [`IconRegistry`] built on [`nativeview_svg`] (`nv.svg`), with
//! zero runtime XML/JSON parsing dependencies.
//!
//! Most applications access icons through the [`nativeview`](https://crates.io/crates/nativeview)
//! umbrella crate (`features = ["ui"]`) or pair `nativeview-icons` with
//! [`nativeview-icons-macros`](https://docs.rs/nativeview-icons-macros) (`icon!()` / `icon_pack!()`).
//!
//! ![nativeview-icons Compile-Time Vector Icons](https://nativeview.org/assets/docs/module-icons.svg)
//!
//! ## Quick Start
//!
//! Encode validated `SvgPicture` icons into a deterministic `NVIP` v1 pack and resolve them via
//! [`IconPack`] or [`IconRegistry`]:
//!
//! ```rust
//! use nativeview_icons::{IconFlags, IconPack, IconPackBuilder, IconRegistry, OwnedIconPack};
//! use nativeview_svg::SvgPicture;
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let pic = SvgPicture::from_markup(
//!         r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="8"/></svg>"#,
//!     )?;
//!
//!     let mut builder = IconPackBuilder::new("lucide").license_spdx("ISC");
//!     builder.add_icon("search", &pic, IconFlags::NONE)?;
//!     builder.add_icon("arrow-right", &pic, IconFlags::MIRROR_RTL)?;
//!     let bytes = builder.build()?;
//!
//!     let pack = IconPack::parse(&bytes)?;
//!     let arrow = pack.get("lucide:arrow-right").expect("icon");
//!     assert!(arrow.mirror_rtl());
//!     assert_eq!(pack.suggest("serch", 1), vec!["search"]);
//!
//!     let registry = IconRegistry::new();
//!     registry.mount_pack(OwnedIconPack::from_bytes(bytes)?);
//!     assert!(registry.resolve("lucide:search").is_some());
//!     Ok(())
//! }
//! ```
//!
//! ## Platforms & Guides
//!
//! `nativeview-icons` is pure Rust and renders through `nv.svg` across Web (WASM), Skia desktop,
//! iOS/macOS, Android, Linux/Windows, Flutter, and headless tests.
//!
//! Full guides live in `packages/modules/icons/docs/` (and on
//! [nativeview.org/docs/modules/icons](https://nativeview.org/docs/modules/icons)):
//!
//! - [`IconDef`] / [`IconFlags`] / [`ResolvedIcon`] — `Copy` compile-time icon handle and resolved `SvgPicture` + RTL/multicolor flags.
//! - [`IconPackBuilder`] — Deterministic `NVIP` v1 encoder with content-hash blob deduplication and XXH64 sealing.
//! - [`IconPack`] / [`OwnedIconPack`] / [`StaticIconPack`] — Borrowed, `Arc<[u8]>`, and word-aligned `'static` readers.
//! - [`IconRegistry`] — Thread-safe resolver combining static defs, static/owned packs, and lazy asset loading.
//! - [`split_icon_id`] / [`icon_key`] / [`is_directional_icon_name`] — Canonical Iconify identifier helpers.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[macro_use]
pub mod spec;

mod builder;
mod def;
pub mod direct;
mod format;
mod pack;
mod registry;
pub mod runtime_service;

#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;

pub use builder::{IconPackBuildError, IconPackBuilder};
pub use def::{IconDef, IconFlags, ResolvedIcon};
pub use direct::DirectIconsEngine;
pub use format::{
    ByteLen, IconIndexEntry, IconPackError, IconPackHeader, IconPackInfo, WordLen, MAX_PACK_BYTES,
    MAX_PACK_ICONS, NVIP_FLAG_HAS_NAMES, NVIP_HEADER_BYTES, NVIP_HEADER_WORDS,
    NVIP_INDEX_ENTRY_BYTES, NVIP_INDEX_ENTRY_WORDS, NVIP_MAGIC, NVIP_VERSION,
};
pub use pack::{IconPack, OwnedIconPack, StaticIconPack};
pub use registry::{IconRegistry, DEFAULT_ICON_ASSET_DIR};
pub use runtime_service::{
    icons_runtime_service, icons_runtime_service_with_engine, register_icons_direct_service,
    unregister_icons_direct_service, wire_to_direct_icons_service, IconsRuntimeServiceHandle,
    IconsRuntimeServiceOps,
};

use nativeview_hash::Key64;

/// Splits a canonical Iconify identifier `"<prefix>:<name>"` into `(prefix, name)`.
///
/// Rejects empty prefixes, empty names, whitespace, and path separators.
///
/// # Examples
///
/// ```rust
/// use nativeview_icons::split_icon_id;
///
/// assert_eq!(split_icon_id("lucide:search"), Some(("lucide", "search")));
/// assert_eq!(split_icon_id("../bad:name"), None);
/// ```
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

#[cfg(doctest)]
#[allow(rustdoc::invalid_codeblock_attributes)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/packs-and-registry.mdx")]
    mod packs_and_registry {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}
