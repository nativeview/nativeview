//! Opt-in React Native Yoga C++20 [`nativeview_layout::StoreLayoutEngine`] for `native-view-engine`.
//!
//! When built with Yoga C++20 sources (from `RN_REACT_COMMON_DIR`, `RN_COMMON_DIR`, or the cache
//! populated by `scripts/fetch-yoga.sh`), `build.rs` compiles `facebook/yoga` and links
//! [`YogaLayoutEngine`] directly to `NodeStore` word tables with `TextMeasurer` and
//! `LeafMeasureHook` callbacks. Without Yoga sources, or on `wasm32` / `NV_DISABLE_YOGA=1`, the
//! crate still compiles cleanly with [`YogaLayoutEngine::is_available()`] returning `false` and
//! [`YogaLayoutEngine::new()`] returning [`YogaUnavailableError`].
//!
//! **Rust-only crate:** `nativeview-layout-yoga` is an internal `StoreLayoutEngine` adapter that
//! runs inside the Rust runtime before scene publication and does not ship Swift, Kotlin, Dart,
//! C++, or TypeScript client bindings. Native host shells read the published `LayoutRect` values
//! directly; see [Language SDKs](https://nativeview.org/docs/sdks).
//!
//! # Quickstart
//!
//! ```rust
//! use nativeview_engine::Viewport;
//! use nativeview_layout::StoreLayoutEngine;
//! use nativeview_layout_yoga::YogaLayoutEngine;
//! use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
//! use nativeview_tables::tables::Layout;
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut store = NodeStore::new();
//! let mut changes = ChangeSet::default();
//! let child = {
//!     let mut tx = store.tx();
//!     let child = tx.create();
//!     tx.edit::<Layout>(child)
//!         .width(Length::points(120.0))
//!         .height(Length::points(40.0));
//!     tx.set_children(NodeId::ROOT, &[child]);
//!     tx.commit_into(&mut changes);
//!     child
//! };
//!
//! if YogaLayoutEngine::is_available() {
//!     let mut engine = YogaLayoutEngine::new()?;
//!     engine.sync_changes(&store, &changes);
//!     engine.compute_layout(
//!         &store,
//!         NodeId::ROOT,
//!         Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 },
//!     );
//!     let rect = engine.layout_of(child).expect("child rect");
//!     assert_eq!((rect.width, rect.height), (120.0, 40.0));
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Platforms & Guides
//!
//! Supported on macOS, Linux, Windows, iOS, and Android via `cc` C++20 builds, and in headless
//! tests. On Web (`wasm32`), `YogaLayoutEngine` compiles in stub mode; use `TaffyStoreLayout`.
//!
//! See the guides in `packages/modules/layout-yoga/docs/` (`index.mdx`, `getting-started.mdx`,
//! `measurement-and-caching.mdx`, and `testing-and-platforms.mdx`).

#[cfg(nv_has_rn_yoga)]
mod anchor;
pub mod ffi;
#[cfg(nv_has_rn_yoga)]
mod measure;
#[cfg(nv_has_rn_yoga)]
mod measure_root;
#[cfg(nv_has_rn_yoga)]
mod overlay_fit;
#[cfg(nv_has_rn_yoga)]
mod overlay_sync;
#[cfg(nv_has_rn_yoga)]
mod real;
#[cfg(nv_has_rn_yoga)]
mod replaced_ratio;
#[cfg(nv_has_rn_yoga)]
mod responsive;
#[cfg(nv_has_rn_yoga)]
mod sizing;
#[cfg(nv_has_rn_yoga)]
mod sizing_ratio;
#[cfg(nv_has_rn_yoga)]
mod sync;
#[cfg(nv_has_rn_yoga)]
mod width_pass;
#[cfg(nv_has_rn_yoga)]
mod width_sizing;

use std::fmt;

/// Error returned by [`YogaLayoutEngine::new`] when `nativeview-layout-yoga` was compiled without
/// `RN_REACT_COMMON_DIR` pointing to a React Native `ReactCommon/yoga` checkout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YogaUnavailableError {
    message: &'static str,
}

impl YogaUnavailableError {
    pub const fn new() -> Self {
        Self {
            message: "React Native Yoga was not compiled into nativeview-layout-yoga; set RN_REACT_COMMON_DIR=/path/to/react-native/packages/react-native/ReactCommon and rebuild",
        }
    }

    #[cfg(nv_has_rn_yoga)]
    pub(crate) const fn with_message(message: &'static str) -> Self {
        Self { message }
    }

    pub const fn message(&self) -> &'static str {
        self.message
    }
}

impl Default for YogaUnavailableError {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for YogaUnavailableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for YogaUnavailableError {}

#[cfg(not(nv_has_rn_yoga))]
mod unavailable_impl {
    use std::sync::Arc;

    use nativeview_engine::{LayoutRect, Viewport};
    use nativeview_layout::{
        LeafMeasureHook, SizeConstraints, StoreLayoutEngine, SurfaceMeasure, TextMeasurer,
        TopLayerIndex,
    };
    use nativeview_store::{ChangeSet, NodeId, NodeStore, TableSlot};

    use crate::YogaUnavailableError;

    /// Stub handle compiled when `RN_REACT_COMMON_DIR` was not set at build time.
    pub struct YogaLayoutEngine {
        _uninhabited: std::convert::Infallible,
    }

    impl YogaLayoutEngine {
        pub const fn is_available() -> bool {
            false
        }

        pub fn new() -> Result<Self, YogaUnavailableError> {
            Err(YogaUnavailableError::new())
        }

        pub fn with_text_measurer(
            _text_measurer: Arc<dyn TextMeasurer>,
        ) -> Result<Self, YogaUnavailableError> {
            Err(YogaUnavailableError::new())
        }

        pub fn hoist_reconcile_count(&self) -> u64 {
            match self._uninhabited {}
        }

        pub fn yoga_node_count(&self) -> usize {
            match self._uninhabited {}
        }

        pub fn has_yoga_node(&self, _id: NodeId) -> bool {
            match self._uninhabited {}
        }

        pub fn has_measure_hook_allocated(&self, _id: NodeId) -> bool {
            match self._uninhabited {}
        }
    }

    impl StoreLayoutEngine for YogaLayoutEngine {
        fn name(&self) -> &'static str {
            match self._uninhabited {}
        }

        fn sync_changes(&mut self, _store: &NodeStore, _changes: &ChangeSet) {
            match self._uninhabited {}
        }

        fn top_layer(&self) -> &TopLayerIndex {
            match self._uninhabited {}
        }

        fn compute_layout(
            &mut self,
            _store: &NodeStore,
            _root: NodeId,
            _viewport: Viewport,
        ) -> bool {
            match self._uninhabited {}
        }

        fn measure_root(
            &mut self,
            _store: &NodeStore,
            _root: NodeId,
            _constraints: SizeConstraints,
            _ideal: bool,
        ) -> SurfaceMeasure {
            match self._uninhabited {}
        }

        fn layout_of(&self, _id: NodeId) -> Option<LayoutRect> {
            match self._uninhabited {}
        }

        fn changed_rects(&self) -> Option<&[NodeId]> {
            match self._uninhabited {}
        }

        fn set_text_measurer(&mut self, _measurer: Arc<dyn TextMeasurer>) {
            match self._uninhabited {}
        }

        fn register_measure_hook(
            &mut self,
            _slot: TableSlot,
            _hook: Arc<dyn LeafMeasureHook>,
        ) -> bool {
            match self._uninhabited {}
        }

        fn reset(&mut self) {
            match self._uninhabited {}
        }
    }
}

#[cfg(nv_has_rn_yoga)]
pub use real::YogaLayoutEngine;
#[cfg(not(nv_has_rn_yoga))]
pub use unavailable_impl::YogaLayoutEngine;

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/measurement-and-caching.mdx")]
    mod measurement_and_caching {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_layout::StoreLayoutEngine;

    #[test]
    fn availability_matches_constructor() {
        if YogaLayoutEngine::is_available() {
            let engine = YogaLayoutEngine::new().expect("real RN Yoga should initialize");
            assert_eq!(engine.name(), "yoga");
        } else {
            let err = YogaLayoutEngine::new()
                .err()
                .expect("expected YogaUnavailableError");
            assert!(err.to_string().contains("RN_REACT_COMMON_DIR"));
        }
    }
}
