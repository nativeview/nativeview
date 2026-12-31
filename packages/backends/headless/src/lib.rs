//! Pure-Rust headless [`nativeview_engine::StoreBackend`] for testing, layout inspection,
//! hit-testing, accessibility semantics, and deterministic Frame-0 verification without creating
//! an OS window or GPU context.
//!
//! [`HeadlessBackend`] wraps [`nativeview_layout::LaidOutScene`] directly over
//! [`nativeview_store::NodeStore`] word columns (generic over any
//! [`nativeview_layout::StoreLayoutEngine`], defaulting to `TaffyStoreLayout`), adding mutation
//! diffing ([`HeadlessMutation`]), synthetic pointer/focus dispatch, hit testing, semantic tree
//! queries, and ASCII layout dumps.
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate with `features = ["headless"]` (re-exported as `nativeview::headless`).
//!
//! ![Backends Pipeline](https://nativeview.org/assets/docs/backends-pipeline.svg)
//!
//! ## Quick Start
//!
//! Add `nativeview-backend-headless` to your `[dev-dependencies]` (or `[dependencies]`):
//!
//! ```toml
//! [dev-dependencies]
//! nativeview-backend-headless = "0.1"
//! ```
//!
//! Commit a [`nativeview_store::NodeStore`] transaction, compute real Taffy Flexbox/Grid layout,
//! and inspect rects, hit-testing, and the ASCII tree:
//!
//! ```rust
//! use nativeview_abi::{EventSet, InteractionEvent, SurfaceId};
//! use nativeview_backend_headless::HeadlessBackend;
//! use nativeview_engine::{StoreBackend, Viewport};
//! use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
//! use nativeview_tables::tables::{
//!     core_realization_order, Interaction, Layout, TextContent, Visual,
//! };
//!
//! let mut store = NodeStore::new();
//! store.set_realization_order(core_realization_order());
//! let mut changes = ChangeSet::default();
//! let button = {
//!     let mut tx = store.tx();
//!     let id = tx.create();
//!     tx.set_children(NodeId::ROOT, &[id]);
//!     tx.edit::<Layout>(id)
//!         .width(Length::points(160.0))
//!         .height(Length::points(40.0));
//!     tx.edit::<Visual>(id).background(Rgba::rgb(30, 41, 59));
//!     tx.edit::<Interaction>(id).listeners(EventSet::one(InteractionEvent::Press));
//!     tx.edit::<TextContent>(id).text("Hello Headless");
//!     tx.commit_into(&mut changes);
//!     id
//! };
//!
//! let mut backend = HeadlessBackend::new();
//! backend.set_viewport(
//!     SurfaceId::ROOT,
//!     Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 },
//! );
//! backend.commit(&store, &changes).expect("commit");
//!
//! let rect = backend.layout_of(button).expect("computed layout");
//! assert_eq!((rect.width, rect.height), (160.0, 40.0));
//! assert_eq!(backend.hit_test(&store, 10.0, 10.0), Some(button));
//! assert!(backend.render_ascii_tree(&store).contains("Hello Headless"));
//! ```
//!
//! ## Key Types & Capabilities
//!
//! - [`HeadlessBackend`]: Zero-copy [`nativeview_engine::StoreBackend`] backed by
//!   `LaidOutScene<TaffyStoreLayout>`, supporting hot-swappable layout engines via
//!   [`HeadlessBackend::swap_layout_engine`].
//! - [`HeadlessMutation`]: Diff records captured on each commit when mutation tracking is enabled.
//! - **Interaction & Hit-Testing**: [`HeadlessBackend::dispatch_mouse`],
//!   [`HeadlessBackend::dispatch_pointer`], [`HeadlessBackend::set_focus`],
//!   [`HeadlessBackend::hit_test`], and [`HeadlessBackend::effective_visual`].
//! - **Inspection & Semantics**: [`HeadlessBackend::render_ascii_tree`],
//!   [`HeadlessBackend::dump_tree`], [`SemanticTree`], and [`RoleQuery`].

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

mod commit;
mod hit_test;
mod interaction;
mod semantics;

use std::fmt::Write as _;
use std::sync::Arc;

use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{LaidOutScene, StoreLayoutEngine, TaffyStoreLayout, TextMeasurer};
use nativeview_store::{EventBatchBuf, NodeId, NodeStore, SurfaceId, TableSlot, TimestampUs};
use nativeview_tables::tables::TextContent;

pub use nativeview_engine::InteractionTracker;
pub use nativeview_tables::interaction::{CursorKind, FocusModality, InteractionState};
pub use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
pub use nativeview_engine::semantics::{NativeRole, ResolvedRole, SemanticScratch, SemanticStyleOracle};
pub use nativeview_engine::semantics_query::{RoleQuery, SemanticQueryError, SemanticTree, TextMatch};
pub use nativeview_tables::tables::{AriaRole, AriaTriState, GridAutoFlow};
pub use nativeview_tables::layout_ext::{
    GridItemPlacement, GridLayout, GridLine, GridSingleTrack, GridTrack, GridTrackPlacement,
    GridTrackUnit, LayoutDirection, LayoutExt, LogicalInlineEdges, PositionInsets, PositionMode, RepeatCount,
};
pub use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient, RadialGradient};
pub use nativeview_engine::snapshots::{LayoutSnapshot, VisualSnapshot};
pub use nativeview_tables::tables::Display;
pub use nativeview_tables::{RowPatch, StylePatchExt};
pub use nativeview_layout::{layout_snapshot_of, visual_snapshot_of};

pub(crate) use nativeview_layout::MAX_TREE_DEPTH;

/// Recorded diff entry emitted by [`HeadlessBackend`] during [`nativeview_engine::StoreBackend::commit`]
/// when mutation tracking is enabled.
#[derive(Debug, Clone, PartialEq)]
pub enum HeadlessMutation {
    /// A node was created with its primary table slot.
    Create(NodeId, TableSlot),
    /// A node was removed from the store.
    Remove(NodeId),
    /// A node's computed [`LayoutRect`] changed.
    UpdateLayout(NodeId, LayoutRect),
    /// A node's text content changed.
    UpdateText(NodeId, String),
    /// A node's visual or style table row changed.
    UpdateStyle(NodeId),
}

/// Pure-Rust headless [`nativeview_engine::StoreBackend`] backed by a zero-copy [`LaidOutScene`].
///
/// Holds ZERO duplicate copies of the UI tree, strings, or style props — reads directly from
/// `&NodeStore` during `commit` and inspection methods.
///
/// # Examples
///
/// ```rust
/// use nativeview_backend_headless::HeadlessBackend;
///
/// let backend = HeadlessBackend::new().with_mutation_tracking(false);
/// assert!(backend.last_mutations().is_empty());
/// ```
pub struct HeadlessBackend<L: StoreLayoutEngine = TaffyStoreLayout> {
    pub(crate) surface_id: SurfaceId,
    pub(crate) scene: LaidOutScene<L>,
    pub(crate) host_measurer: nativeview_engine::HostTextMeasurer,
    pub(crate) prev_rects: Vec<(u64, LayoutRect)>,
    pub(crate) rect_gen: u64,
    pub(crate) track_mutations: bool,
    pub(crate) last_mutations: Vec<HeadlessMutation>,
    pub(crate) pending_events: EventBatchBuf,
    pub(crate) event_time: TimestampUs,
    pub(crate) pending_layout_entries: Vec<(NodeId, LayoutRect, nativeview_abi::EventSet<nativeview_abi::LayoutEvent>)>,
    pub(crate) pending_layout_slots: Vec<u32>,
    pub(crate) resized_scrollers_scratch: Vec<NodeId>,
    pub(crate) walk_stack: Vec<(NodeId, usize)>,
}

impl Default for HeadlessBackend<TaffyStoreLayout> {
    fn default() -> Self {
        Self::new()
    }
}

impl HeadlessBackend<TaffyStoreLayout> {
    /// Creates a new [`HeadlessBackend`] using the default [`TaffyStoreLayout`] engine.
    pub fn new() -> Self {
        Self::with_layout(TaffyStoreLayout::new())
    }
}

impl<L: StoreLayoutEngine> HeadlessBackend<L> {
    /// Creates a new [`HeadlessBackend`] backed by a custom [`StoreLayoutEngine`].
    pub fn with_layout(layout: L) -> Self {
        let scene = LaidOutScene::new(layout);
        let host_measurer =
            nativeview_engine::HostTextMeasurer::new(Arc::clone(scene.text_measurer()));
        Self {
            surface_id: SurfaceId::ROOT,
            scene,
            host_measurer,
            prev_rects: Vec::new(),
            rect_gen: 0,
            track_mutations: true,
            last_mutations: Vec::new(),
            pending_events: EventBatchBuf::new(),
            event_time: TimestampUs::ZERO,
            pending_layout_entries: Vec::new(),
            pending_layout_slots: Vec::new(),
            resized_scrollers_scratch: Vec::new(),
            walk_stack: Vec::new(),
        }
    }

    /// Returns a shared reference to the underlying [`LaidOutScene`].
    #[inline]
    pub fn scene(&self) -> &LaidOutScene<L> {
        &self.scene
    }

    /// Returns a mutable reference to the underlying [`LaidOutScene`].
    #[inline]
    pub fn scene_mut(&mut self) -> &mut LaidOutScene<L> {
        &mut self.scene
    }

    /// Builder toggle controlling whether [`Self::last_mutations`] records commit diffs.
    pub fn with_mutation_tracking(mut self, enabled: bool) -> Self {
        self.track_mutations = enabled;
        self
    }

    /// Enables or disables commit mutation diff tracking at runtime.
    #[inline]
    pub fn set_mutation_tracking(&mut self, enabled: bool) {
        self.track_mutations = enabled;
    }

    /// Returns the human-readable name of the active layout engine (e.g. `"taffy"`).
    #[inline]
    pub fn layout_engine_name(&self) -> &'static str {
        self.scene.layout_engine_name()
    }

    /// Returns a shared reference to the active layout engine.
    #[inline]
    pub fn layout_engine(&self) -> &L {
        self.scene.layout_engine()
    }

    /// Returns a mutable reference to the active layout engine.
    #[inline]
    pub fn layout_engine_mut(&mut self) -> &mut L {
        self.scene.layout_engine_mut()
    }

    /// Returns the current surface [`Viewport`].
    #[inline]
    pub fn viewport(&self) -> Viewport {
        self.scene.viewport()
    }

    /// See [`nativeview_layout::LaidOutScene::set_media_env`].
    pub fn set_media_env(&mut self, env: nativeview_tables::media::MediaEnv) -> bool {
        self.scene.set_media_env(env)
    }

    /// Updates the host display corner radii used as the root concentric radius seed.
    pub fn set_display_corners(&mut self, corners: nativeview_abi::DisplayCornerRadii) -> bool {
        self.scene.set_display_corners(corners)
    }

    /// Returns the currently configured host display corner radii.
    #[inline]
    pub fn display_corners(&self) -> nativeview_abi::DisplayCornerRadii {
        self.scene.display_corners()
    }

    /// Returns the active [`SurfaceId`] associated with this backend.
    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    /// Installs a custom [`TextMeasurer`] for intrinsic text layout computation.
    pub fn set_text_measurer(&mut self, measurer: Arc<dyn TextMeasurer>) {
        self.host_measurer = nativeview_engine::HostTextMeasurer::new(Arc::clone(&measurer));
        self.scene.set_text_measurer(measurer);
    }

    /// Returns the active [`TextMeasurer`] used during layout passes.
    #[inline]
    pub fn text_measurer(&self) -> &Arc<dyn TextMeasurer> {
        self.scene.text_measurer()
    }

    /// Hot-swaps the active layout engine while preserving viewport, scroll, and interaction state.
    pub fn swap_layout_engine<L2: StoreLayoutEngine>(
        self,
        new_layout: L2,
    ) -> HeadlessBackend<L2> {
        HeadlessBackend {
            surface_id: self.surface_id,
            scene: self.scene.swap_layout_engine(new_layout),
            host_measurer: self.host_measurer,
            prev_rects: self.prev_rects,
            rect_gen: self.rect_gen,
            track_mutations: self.track_mutations,
            last_mutations: self.last_mutations,
            pending_events: self.pending_events,
            event_time: self.event_time,
            pending_layout_entries: self.pending_layout_entries,
            pending_layout_slots: self.pending_layout_slots,
            resized_scrollers_scratch: self.resized_scrollers_scratch,
            walk_stack: self.walk_stack,
        }
    }

    /// Recomputes layout for `store` immediately (e.g. after swapping layout engines or viewport);
    /// returns whether the engine ran a pass (it self-gates clean frames).
    pub fn recompute_layout(&mut self, store: &NodeStore) -> bool {
        self.scene.recompute_layout(store)
    }

    /// Returns the mutations recorded during the most recent `commit` call.
    #[inline]
    pub fn last_mutations(&self) -> &[HeadlessMutation] {
        &self.last_mutations
    }

    /// Renders a human-readable indented tree of live nodes, layout rects, test IDs, and text.
    pub fn render_ascii_tree(&self, store: &NodeStore) -> String {
        use core::fmt::Write as _;
        fn walk<L: StoreLayoutEngine>(
            backend: &HeadlessBackend<L>,
            store: &NodeStore,
            id: NodeId,
            depth: usize,
            out: &mut String,
        ) {
            let r = backend.layout_of(id).unwrap_or_default();
            let _ = write!(out, "{:indent$}Node#{} ({:.0},{:.0} {:.0}×{:.0})", "", id.raw(), r.x, r.y, r.width, r.height, indent = depth * 2);
            if let Some(dbg) = store.try_row::<nativeview_tables::tables::DebugId>(id)
                && !dbg.test_id().is_empty()
            {
                let _ = write!(out, " [{}]", dbg.test_id());
            }
            if let Some(tc) = store.try_row::<nativeview_tables::tables::TextContent>(id)
                && !tc.text().is_empty()
            {
                let _ = write!(out, " \"{}\"", tc.text());
            }
            out.push('\n');
            for &child in store.children(id) {
                walk(backend, store, child, depth + 1, out);
            }
        }
        let mut out = String::new();
        walk(self, store, NodeId::ROOT, 0, &mut out);
        out
    }

    /// Sets the time that the events of the next commits get. A backend without a screen has no clock.
    #[inline]
    pub fn set_event_time(&mut self, now: TimestampUs) {
        self.event_time = now;
    }

    /// Events queued for the next [`nativeview_engine::StoreBackend::drain_events`] (e.g. synthetic
    /// input injected by tests or harnesses through the typed `EventBatchBuf::push_*` builders).
    #[inline]
    pub fn pending_events_mut(&mut self) -> &mut EventBatchBuf {
        &mut self.pending_events
    }

    /// Sets the raw scroll offset `(dx, dy)` for scroll container `id`.
    #[inline]
    pub fn set_scroll_offset(&mut self, id: NodeId, dx: f32, dy: f32) {
        self.scene.set_scroll_offset_raw(id, dx, dy);
    }

    /// Returns the current scroll offset `(dx, dy)` for scroll container `id`.
    #[inline]
    pub fn scroll_offset(&self, id: NodeId) -> (f32, f32) {
        self.scene.scroll_offset(id)
    }

    /// Returns the computed [`LayoutRect`] for `id`, or `None` if not laid out.
    #[inline]
    pub fn layout_of(&self, id: NodeId) -> Option<LayoutRect> {
        self.scene.layout_of(id)
    }

    /// Returns the slice of nodes whose layout rects changed on the last commit, if tracked.
    #[inline]
    pub fn changed_rects(&self) -> Option<&[NodeId]> {
        self.scene.changed_rects()
    }

    /// Formats a human-readable ASCII tree + layout rect dump of `store` for debugging and snapshot tests.
    pub fn dump_tree(&self, store: &NodeStore) -> String {
        let mut out = String::new();
        self.dump_rec(store, NodeId::ROOT, 0, &mut out);
        out
    }

    fn dump_rec(&self, store: &NodeStore, id: NodeId, depth: usize, out: &mut String) {
        if depth > MAX_TREE_DEPTH || !store.is_live(id) {
            return;
        }
        for _ in 0..depth {
            out.push_str("  ");
        }
        let rect = self.scene.layout_of(id).unwrap_or_default();
        let slot = store.primary_slot(id);
        let _ = write!(
            out,
            "#{} [slot={}] ({:.1}, {:.1}, {:.1}x{:.1})",
            id.raw(),
            slot.0,
            rect.x,
            rect.y,
            rect.width,
            rect.height
        );
        if let Some(t) = store.try_row::<TextContent>(id) {
            let s = t.text();
            if !s.is_empty() {
                let _ = write!(out, " {:?}", s);
            }
        }
        out.push('\n');
        for &cid in store.children(id) {
            self.dump_rec(store, cid, depth + 1, out);
        }
    }
}

#[cfg(test)]
mod tests;
