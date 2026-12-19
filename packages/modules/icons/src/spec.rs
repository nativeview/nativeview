//! Declarative Hybrid FFI specification for `nativeview-icons`.
//!
//! Deterministic binary `NVIP` icon pack building, inspection, registry mounting, vector icon
//! resolution (canonical `nv.res.svg_picture` words + XSS-safe inline `<svg>`), fuzzy name
//! suggestions, and directional RTL heuristics shared across Rust, C++20, Swift 6, Kotlin, Dart,
//! and TypeScript.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "icons")]
pub mod ffi {
    /// Handle to an isolated runtime icon registry owned by the icons service.
    #[nv_hybrid_handle(close = "destroy_registry")]
    pub struct IconRegistryHandle;

    /// Host memory pressure tier passed to registry trimming.
    #[nv_hybrid_enum]
    pub enum MemoryPressure {
        /// Mild pressure; keeps mounted packs resident.
        Moderate = 0,
        /// Application moved to the background; evicts dynamically mounted packs.
        Background = 1,
        /// Critical memory pressure; evicts all dynamically mounted packs.
        Critical = 2,
    }

    /// Decoded metadata header for a validated binary `NVIP` icon pack.
    #[nv_hybrid_struct]
    pub struct IconPackInfo {
        /// Icon collection prefix (for example `"lucide"`).
        pub prefix: String,
        /// SPDX license identifier for the collection, or empty when unspecified.
        pub license_spdx: String,
        /// Collection author or upstream credit, or empty when unspecified.
        pub author: String,
        /// Collection version string, or empty when unspecified.
        pub version: String,
        /// Total number of icons indexed in the pack.
        pub icon_count: u32,
        /// True when the pack embeds the UTF-8 short-name table for listing and suggestions.
        pub has_names: bool,
    }

    /// One SVG icon entry supplied when building a binary `NVIP` pack.
    #[nv_hybrid_struct]
    pub struct IconSourceEntry {
        /// Short lowercase identifier segment (for example `"search"` or `"arrow-right"`).
        pub name: String,
        /// Raw `<svg ...>...</svg>` markup parsed into canonical vector operations.
        pub svg_markup: String,
        /// Bitmask of icon rendering metadata flags (`1` = mirror in RTL, `2` = multicolor).
        pub flags: u32,
    }

    /// Input payload for encoding a deterministic `NVIP` binary icon pack.
    #[nv_hybrid_struct]
    pub struct IconPackBuildInput {
        /// Icon collection prefix (lowercase ASCII `[a-z0-9_.-]`).
        pub prefix: String,
        /// SPDX license identifier stored in pack metadata.
        pub license_spdx: String,
        /// Author or upstream maintainer stored in pack metadata.
        pub author: String,
        /// Collection version string stored in pack metadata.
        pub version: String,
        /// Whether to embed the UTF-8 short-name table for listing and fuzzy suggestions.
        pub include_names: bool,
        /// Icon entries to parse, deduplicate, and seal into the pack.
        pub icons: Vec<IconSourceEntry>,
    }

    /// Resolved icon payload combining metadata flags, canonical vector words, and inline SVG.
    #[nv_hybrid_struct]
    pub struct ResolvedIconData {
        /// Canonical `"<prefix>:<name>"` icon identifier.
        pub full_id: String,
        /// Requested render width in logical pixels (or intrinsic viewBox width when non-positive).
        pub width: f32,
        /// Requested render height in logical pixels (or intrinsic viewBox height when non-positive).
        pub height: f32,
        /// Raw icon metadata flags bitmask (`1` = mirror in RTL, `2` = multicolor).
        pub flags: u32,
        /// True when the icon should mirror horizontally under right-to-left layouts.
        pub mirror_rtl: bool,
        /// True when the icon carries fixed authored colors instead of `currentColor`.
        pub multicolor: bool,
        /// Canonical validated `nv.res.svg_picture` 32-bit word stream for native host renderers.
        pub svg_words: Vec<u32>,
        /// Self-contained, XSS-safe inline `<svg viewBox="...">...</svg>` markup.
        pub inline_svg: String,
    }

    /// Validated `(prefix, name)` components split from a canonical `"<prefix>:<name>"` icon ID.
    #[nv_hybrid_struct]
    pub struct IconIdParts {
        /// Icon collection prefix segment.
        pub prefix: String,
        /// Icon short name segment.
        pub name: String,
    }

    /// Stateful binary icon pack builder, inspector, and registry resolution service.
    #[nv_hybrid_module(name = "Icons", binding = "direct", impl = "rust")]
    pub trait IconsSpec {
        /// Creates a new isolated icon registry and returns its handle.
        fn create_registry(&self) -> IconRegistryHandle;

        /// Destroys an icon registry handle and releases its mounted packs.
        fn destroy_registry(&self, registry: IconRegistryHandle) -> Result<(), NvModStatus>;

        /// Validates and mounts a binary `NVIP` icon pack into `registry`, returning its metadata.
        fn mount_pack(
            &self,
            registry: IconRegistryHandle,
            bytes: Vec<u8>,
        ) -> Result<IconPackInfo, NvModStatus>;

        /// Unmounts the dynamically mounted pack for `prefix` from `registry`, returning true if one was removed.
        fn unmount_pack(
            &self,
            registry: IconRegistryHandle,
            prefix: String,
        ) -> Result<bool, NvModStatus>;

        /// Validates raw binary `NVIP` pack bytes and returns their decoded metadata without mounting.
        fn inspect_pack(&self, bytes: Vec<u8>) -> Result<IconPackInfo, NvModStatus>;

        /// Lists all short icon names embedded in the mounted pack for `prefix` (empty if absent or built without names).
        fn list_pack_names(
            &self,
            registry: IconRegistryHandle,
            prefix: String,
        ) -> Result<Vec<String>, NvModStatus>;

        /// Resolves `"<prefix>:<name>"` from `registry`, returning vector words and inline SVG tinted with `tint_rgba` (`0xRRGGBBAA`) when provided.
        fn resolve(
            &self,
            registry: IconRegistryHandle,
            full_id: String,
            width: f32,
            height: f32,
            tint_rgba: Option<u32>,
        ) -> Result<Option<ResolvedIconData>, NvModStatus>;

        /// Returns up to `limit` closest short icon names to `query` (edit distance at most 3) from the mounted pack for `prefix`.
        fn suggest(
            &self,
            registry: IconRegistryHandle,
            prefix: String,
            query: String,
            limit: u32,
        ) -> Result<Vec<String>, NvModStatus>;

        /// Builds and seals a deterministic binary `NVIP` icon pack from SVG markup entries.
        fn build_pack(&self, input: IconPackBuildInput) -> Result<Vec<u8>, NvModStatus>;

        /// Returns true when `name` matches a directional glyph heuristic that defaults to horizontal mirroring in RTL layouts.
        fn is_directional_name(&self, name: String) -> bool;

        /// Validates and splits a canonical `"<prefix>:<name>"` identifier into its prefix and short name, or returns empty if invalid.
        fn split_id(&self, full_id: String) -> Option<IconIdParts>;

        /// Trims dynamically mounted packs in `registry` under `level`, returning the number of evicted packs.
        fn trim_memory(
            &self,
            registry: IconRegistryHandle,
            level: MemoryPressure,
        ) -> Result<u32, NvModStatus>;
    }
}

pub use ffi::*;
