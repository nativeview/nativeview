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

pub use nativeview_resources::word_pack::{
    is_directional_icon_name, is_valid_pack_segment as is_valid_segment, pack_key as icon_key,
    pack_key_parts as icon_key_parts, split_pack_id as split_icon_id,
};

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
