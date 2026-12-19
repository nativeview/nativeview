//! Visual layout inspector data model for Native View Engine (`nativeview-inspector`).
//!
//! Re-exports the platform-agnostic overlay bitflags ([`InspectorFlags`]), box-model snapshots
//! ([`InspectorNodeSnapshot`], [`CompactEdges`]), layout anomaly diagnostics
//! ([`LayoutWarningFlags`]), and per-node recomposition heat tracker ([`InspectorHeatTracker`],
//! [`NodeHeat`]) shared by the Skia (`nativeview-inspector-skia`) and Web
//! (`nativeview-inspector-web`) overlay leaves.
//!
//! **Rust-only crate:** `nativeview-inspector` exposes internal `nativeview-layout` diagnostic
//! types consumed by the Rust Skia and Web backends and does not ship Swift, Kotlin, Dart, C++, or
//! TypeScript client bindings. For runtime inspection and foreign host integration, see
//! [DevTools & Runtime Plugins](https://nativeview.org/docs/guides/devtools) and
//! [Language SDKs](https://nativeview.org/docs/sdks).
//!
//! ## Quickstart
//!
//! ```rust
//! use nativeview_inspector::{
//!     CompactEdges, InspectorFlags, InspectorHeatTracker, LayoutWarningFlags,
//! };
//!
//! fn main() {
//!     let flags = InspectorFlags::BOX_MODEL | InspectorFlags::LAYOUT_WARNINGS;
//!     assert!(flags.is_enabled());
//!     assert_eq!(CompactEdges([12.0, 16.0, 12.0, 16.0]).to_string(), "12/16");
//!
//!     let warnings = LayoutWarningFlags::OVERFLOW_CLIP;
//!     assert!(warnings.contains(LayoutWarningFlags::OVERFLOW_CLIP));
//!
//!     let mut heat = InspectorHeatTracker::new();
//!     assert!(!heat.decay_frame());
//! }
//! ```
//!
//! ## Platform Leaves
//!
//! - **Skia (Desktop & Headless)**: `nativeview-inspector-skia` (`PaintLayer`, `SkiaInspector`).
//! - **Web (WASM)**: `nativeview-inspector-web` (`DomOverlayLayer`, `WebBackendInspectorExt`,
//!   `install_inspector_shortcut`).
//! - **Guides & Example**: Colocated guides live in `packages/modules/inspector/docs/` and a
//!   runnable desktop + Web showcase lives in `packages/modules/inspector/example/`.

pub use nativeview_layout::{
    CompactEdges, InspectorFlags, InspectorHeatTracker, InspectorNodeSnapshot, LayoutWarningFlags,
    NodeHeat, DEFAULT_FLASH_TTL, MAX_FLASH_RECTS,
};

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/skia-and-web.mdx")]
    mod skia_and_web {}
}
