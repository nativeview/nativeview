//! Framework-agnostic scene engine traits, hot-reload `cdylib` loader, interaction and focus
//! trackers, 6-stage [`FrameProfiler`], and crash-atomic Frame-0 / state persistence.
//!
//! `nativeview-engine` sits between the reactive UI layer (`nativeview-view` / `nativeview-app`)
//! and concrete rendering backends (`nativeview-runtime` / Skia / Web / Apple / Android). It
//! defines the zero-copy [`StoreBackend`] and [`RuntimeApp`] contracts, the cross-boundary
//! [`StoreWireReplica`] for `NV02` wire frames, the [`HotPatchMsg`] 2-tier hot-reload protocol,
//! and crash-atomic [`Frame0File`] / [`StateFile`] persistence. Most application authors depend on
//! the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate rather than importing
//! `nativeview-engine` directly.
//!
//! ![Native View Engine NodeStore & Pipeline Layout](https://nativeview.org/assets/docs/nodestore-layout.svg)
//!
//! ## Quick Start
//!
//! Drive a [`StoreBackend`] through [`SurfaceRunner`] and inspect exact per-stage timings via
//! [`FrameProfiler`]:
//!
//! ```rust
//! use nativeview_abi::{DurationUs, FrameId, NodeId, SurfaceId};
//! use nativeview_engine::{
//!     BackendApplyStats, BackendError, StoreBackend, SurfaceRunner, Viewport,
//! };
//! use nativeview_store::{ChangeSet, NodeStore};
//! use nativeview_tables::tables::register_core_tables;
//!
//! struct CountingBackend {
//!     commits: usize,
//! }
//!
//! impl StoreBackend for CountingBackend {
//!     fn name(&self) -> &'static str { "counting" }
//!     fn set_viewport(&mut self, _surface: SurfaceId, _viewport: Viewport) {}
//!     fn commit(
//!         &mut self,
//!         _store: &NodeStore,
//!         changes: &ChangeSet,
//!     ) -> Result<BackendApplyStats, BackendError> {
//!         self.commits += 1;
//!         Ok(BackendApplyStats {
//!             op_count: changes.created.len() as u32,
//!             mutation_count: changes.created.len() as u32,
//!             decode_us: DurationUs(0),
//!             layout_us: DurationUs(12),
//!             diff_us: DurationUs(4),
//!             mount_us: DurationUs(6),
//!         })
//!     }
//!     fn reset(&mut self) { self.commits = 0; }
//! }
//!
//! # register_core_tables();
//! let mut runner = SurfaceRunner::new(
//!     SurfaceId::from_raw_or_null(1),
//!     Viewport::default(),
//!     CountingBackend { commits: 0 },
//! );
//! let mut store = NodeStore::new();
//! let mut changes = ChangeSet::default();
//! let mut tx = store.tx();
//! let child = tx.create();
//! tx.set_children(NodeId::ROOT, &[child]);
//! tx.commit_into(&mut changes);
//!
//! let frame_id = runner.next_frame_id();
//! let timing = runner.commit_store(frame_id, 10, &store, &changes).unwrap();
//! assert_eq!(runner.backend().commits, 1);
//! assert_eq!(timing.total_us(), 32);
//! assert_eq!(runner.profiler().frames().len(), 1);
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Description |
//! | :--- | :---: | :--- |
//! | `dynamic-loader` | **Yes** | Enables `loader` (`HotAppInstance` and `StagedDylib`) on non-WASM targets via `libloading`. |
//! | `serde` | No | Opt-in `serde` derives for profiler, layout, and ABI types. |
//! | `editing` | No | Opt-in UAX #29 grapheme and BiDi text-editing helpers (`editing::grapheme`, `editing::bidi`). |
//! | `physics` | No | Opt-in physics-backed VRR pacing and gesture arena velocity tracking (`ext::vrr`, `ext::gesture::GestureArenas`). |
//! | `devtools` | No | Opt-in binary DevTools protocol types and codec (`nativeview-store/devtools` + `serde`). |
//!
//! ## Architecture & Key Types
//!
//! - [`StoreBackend`], [`SurfaceRunner`], & [`StoreWireReplica`] — direct zero-copy commit trait,
//!   surface frame sequencer, and `NV02` binary wire replica for cross-process / `cdylib` hosts.
//! - [`RuntimeApp`] & [`NvApp`] — framework-agnostic application traits bridging reactive frontends
//!   and C-ABI `cdylib` modules into `nativeview-runtime`.
//! - [`InteractionTracker`] & [`focus`] — zero-allocation `:hover`, `:active`, `:focus-visible`,
//!   multi-pointer W3C capture, and deterministic post-commit focus recovery.
//! - [`ext`] — host extension points (`FrameTickRegistry`, `VsyncPacer`, `InputChain`,
//!   `GestureArenas`, `SlotRegistry`, and `ScenePublishOverrides`).
//! - `loader` — transactional `cdylib` hot-swap loading (`dynamic-loader` feature), driven by
//!   binary [`HotPatchMsg`] frames.
//! - [`persistence`] — crash-atomic [`Frame0File`] (`frame0.nv02`) and [`StateFile`] (`state.nv`)
//!   storage with `XXH64` integrity verification.
//! - [`FrameProfiler`] & [`FrameTiming`] — 6-stage microsecond telemetry with Chrome/Perfetto JSON
//!   trace export.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod app;
pub use app::module as app_module;
#[cfg(feature = "devtools")]
pub mod devtools;
pub mod drag;
pub mod editing;
pub mod ext;
pub mod focus;
pub mod focus_query;
/// Unified 2-tier binary hot-reload wire protocol (`HotPatchMsg`).
pub mod launch_props;
#[cfg(all(not(target_arch = "wasm32"), feature = "dynamic-loader"))]
pub mod loader;
pub mod param_overrides;
pub mod persistence;
pub mod press_focus;
/// 6-stage microsecond frame profiler with Chrome/Perfetto trace export.
pub mod profiler;
pub mod runtime_app;
pub mod semantics;
pub use semantics::query as semantics_query;
pub mod shape;
pub mod snapshots;
pub mod store_backend;
pub mod visibility;
pub mod wake;
pub mod tracker;

pub use nativeview_abi as abi;
use nativeview_abi::{DecodeError, DurationUs, FrameId, NodeId, SurfaceId};
use nativeview_store::{ChangeSet, NodeStore};

pub use app::{
    clear_last_ffi_panic, default_measure_constraints, last_ffi_panic, take_last_ffi_panic, NvApp,
};
pub use app::c_abi::{CAbiAppError, CAbiAppInstance, CAbiAppTables};
pub use app::c_abi_hook::{CAbiTickHook, SharedTickHooks};
pub use app::raw_tick_hook::{read_tick_hook_vtable, tick_hook_priority};
pub use app::tick_hooks::{
    AppTickHook, CompositorAnimSink, ParamOverrideSink, PublishOverrideSink, TickHookRegistrar,
    TickHookWaker,
};
pub use param_overrides::{
    diff_param_overrides, finalize_param_overrides_vec, param_overrides_slice_of,
    ParamOverrideStore, ParamSamplerFn,
};
pub use app_module::NvAppModule;
pub use editing::{
    default_text_exchange, InMemoryTextExchange, PasteClipboardFile, PasteClipboardSnapshot,
    TextExchange,
};
pub use ext::frame::{
    FrameDeadline, FrameTickHook, FrameTickRegistry, FrameWaker, NodePublishOverride, ScenePublishOverrides,
    SlotWaker, TickDemand, TickHookId, TickPriority, WallClock, OVERRIDE_BACKGROUND,
    OVERRIDE_BORDER_COLOR, OVERRIDE_BORDER_RADIUS, OVERRIDE_MIX_BLEND_MODE, OVERRIDE_RESOURCES, OVERRIDE_RES_BACKDROP_FILTER, OVERRIDE_RES_BORDER_SHAPE, OVERRIDE_RES_BOX_BORDERS, OVERRIDE_RES_FIELDS, OVERRIDE_RES_FILTER, OVERRIDE_RES_MASK_IMAGE, OVERRIDE_CLIP_RECT, OVERRIDE_OPACITY, OVERRIDE_RECT,
    OVERRIDE_PERSPECTIVE, OVERRIDE_ROTATE_DEG, OVERRIDE_ROTATE_X, OVERRIDE_ROTATE_Y,
    OVERRIDE_SCALE_X, OVERRIDE_SCALE_Y, OVERRIDE_SKEW_X, OVERRIDE_SKEW_Y, OVERRIDE_TEXT_COLOR,
    OVERRIDE_TOP_LAYER_PROMOTE,
    OVERRIDE_TRANSFORM, OVERRIDE_TRANSFORM_ANY_MASK, OVERRIDE_TRANSFORM_CHANNELS_MASK,
    OVERRIDE_TRANSLATE_X, OVERRIDE_TRANSLATE_Y, OVERRIDE_TRANSLATE_Z, OVERRIDE_VISUAL_MASK,
};
#[cfg(feature = "physics")]
pub use ext::vrr::VrrVsyncController;
pub use ext::vsync::{
    interval_us_from_millihertz, sanitize_refresh_rate_millihertz, FrameRateHint,
    ManualVsyncHandle, ManualVsyncPacer, TimerVsyncPacer, VsyncPacer,
    DEFAULT_REFRESH_RATE_MILLIHERTZ,
};
pub use runtime_app::{AppFrame, CapabilityUnsupported, RuntimeApp};
pub use store_backend::{
    BackendExtensionRegistrar, HostTextMeasurer, StoreBackend, StoreWireReplica,
};
pub use visibility::{
    read_visibility_key, read_visibility_options, write_visibility_options, VisibilityObserverKey,
};
pub use wake::{AppWake, WakeBridge, WakeCallback, WakeDeferGuard, WakeToken};
pub use focus::{
    first_focusable_in_subtree, first_matching_in_subtree, is_composite_aria_group,
    is_focusable_node, is_focusable_self, is_subtree_closed_overlay, is_subtree_disabled,
    is_tabbable_self, is_text_entry_node, is_within_subtree, resolve_focus_recovery,
    snapshot_focus_anchor, topmost_open_modal, FocusAnchor, FocusRecoveryResult,
};
pub use focus_query::{
    collect_subtree_tab_order, find_node_by_focus_label, is_a11y_target_reachable,
    is_interactive_activation_target, is_subtree_inert, is_subtree_until_found,
    autofocus_in_subtree, node_authored_dom_id, node_focus_label, pick_modal_initial_focus,
    stable_sort_positive_tab_index,
};
pub use press_focus::{FocusPress, FocusPressSample, press_focus_target};
pub use semantics::ModalAwareSemanticOracle;
pub use tracker::InteractionTracker;

pub use nativeview_abi::{
    HotPatchDecodeError, HotPatchMsg, HOT_PATCH_VERSION, HOT_PATCH_WIRE_MAGIC,
};
pub use persistence::{
    create_file_atomic_if_absent, write_file_atomic, AppBuildId, Frame0Cache, Frame0Environment, Frame0File,
    Frame0Footer,
    Frame0Meta, Frame0Miss, launch_props_hash, PersistenceError, StateByteLen, StateFile, StateRecoveryStats,
    StateSaveOutcome, DEFAULT_FRAME0_FILE_NAME, DEFAULT_STATE_FILE_NAME, FRAME0_FOOTER_SIZE,
    MAX_FRAME0_FILE_BYTES, MAX_STATE_FILE_BYTES, STATE_FILE_HEADER_SIZE, STATE_FILE_MAGIC,
};
pub use launch_props::LaunchProps;
pub use profiler::{FrameProfiler, FrameTiming};
pub use shape::{
    BoxShapeExt, BoxShapeViewExt, CONTINUOUS_CORNER_EXTENSION, Callout, ContinuousCornerParams,
    CornerKindExt, Cutout, EdgeNotch, InsetGeometry, MAX_BLUR_SIGMA, OuterShadowGeometry, PathVerb,
    ResolvedDash, ShapeLerp, box_shape_contains_point, box_shape_perimeter,
    box_shape_view_contains_point, emit_box_shape, emit_box_shape_view, emit_continuous_rrect,
    lerp_box_shape, linear_ctm_scales, mask_image_view_contains_point, physical_blur_sigma,
    rect_shape_contains_point, resolve_circle_radius_px, resolve_dash_pattern,
    resolve_inset_geometry, resolve_outer_shadow_geometry,
    rrect_contains_point, rrect_perimeter, superellipse_corner_cubics,
    superellipse_from_half_corner, superellipse_half_corner,
};
pub use snapshots::{
    apply_patch_to_layout, apply_patch_to_layout_ext, apply_patch_to_visual,
    apply_patch_view_to_layout, apply_patch_view_to_layout_ext, apply_patch_view_to_visual,
    transform_from_patch, transform_from_patch_view, LayoutSnapshot, VisualSnapshot,
};

/// Logical surface viewport dimensions and display scale factor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    /// Logical width in density-independent points.
    pub width: f32,
    /// Logical height in density-independent points.
    pub height: f32,
    /// Physical-to-logical pixel scale factor (DPR).
    pub scale_factor: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            width: 393.0,
            height: 852.0,
            scale_factor: 3.0,
        }
    }
}

/// Axis-aligned layout rectangle in logical coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LayoutRect {
    /// Left X coordinate in logical points.
    pub x: f32,
    /// Top Y coordinate in logical points.
    pub y: f32,
    /// Rectangle width in logical points.
    pub width: f32,
    /// Rectangle height in logical points.
    pub height: f32,
}

impl LayoutRect {
    /// Returns `true` when all four fields (`x`, `y`, `width`, `height`) are finite.
    #[inline]
    pub const fn is_finite(self) -> bool {
        nativeview_abi::NvLayoutRect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
        .is_finite()
    }

    /// Returns `true` when all coordinates are finite and `width > 0.0 && height > 0.0`.
    #[inline]
    pub const fn is_finite_non_empty(self) -> bool {
        self.is_finite() && self.width > 0.0 && self.height > 0.0
    }

    /// The rect with `width` / `height` clamped to `>= 0.0`, or `None` when any field is
    /// non-finite (the publish-time override contract shared by every consumer).
    #[inline]
    pub const fn sanitized(self) -> Option<Self> {
        if !self.is_finite() {
            return None;
        }
        Some(Self {
            x: self.x,
            y: self.y,
            width: self.width.max(0.0),
            height: self.height.max(0.0),
        })
    }

    /// [`Self::sanitized`] rounded-rect clip `(rect, radius)` with `radius` clamped to `>= 0.0`,
    /// or `None` when any of the five values is non-finite.
    #[inline]
    pub const fn sanitized_clip(self, radius: f32) -> Option<(Self, f32)> {
        if !radius.is_finite() {
            return None;
        }
        match self.sanitized() {
            Some(r) => Some((r, radius.max(0.0))),
            None => None,
        }
    }
}

/// Per-frame apply statistics returned by [`StoreBackend::commit`].
#[derive(Debug, Clone, Copy, Default)]
pub struct BackendApplyStats {
    /// Number of operations processed during this frame.
    pub op_count: u32,
    /// Number of concrete backend mutations applied.
    pub mutation_count: u32,
    /// Time spent decoding wire bytes (0 for direct in-process commits).
    pub decode_us: DurationUs,
    /// Time spent computing layout.
    pub layout_us: DurationUs,
    /// Time spent diffing scene state.
    pub diff_us: DurationUs,
    /// Time spent mounting or painting native views.
    pub mount_us: DurationUs,
}

/// Error returned by [`StoreBackend`] commits and [`StoreWireReplica`] wire decoding.
#[derive(Debug)]
pub enum BackendError {
    /// Failed to decode a binary ABI payload.
    Decode(DecodeError),
    /// Failed to decode an `NV02` store wire frame.
    Wire(nativeview_store::wire::WireError),
    /// Replica hit a mid-frame wire failure and reset; deltas are rejected until a `frame == 1` keyframe arrives.
    NeedsKeyframe(Option<nativeview_store::wire::WireError>),
    /// Referenced a node handle that does not exist or is invalid.
    InvalidNode(NodeId),
    /// Backend-specific internal error message.
    Internal(String),
}

impl From<DecodeError> for BackendError {
    fn from(e: DecodeError) -> Self {
        Self::Decode(e)
    }
}

impl From<nativeview_store::wire::WireError> for BackendError {
    fn from(e: nativeview_store::wire::WireError) -> Self {
        Self::Wire(e)
    }
}

impl std::fmt::Display for BackendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for BackendError {}

/// Manages frame sequencing and stage profiling for one rendered surface backed by a [`StoreBackend`].
pub struct SurfaceRunner<B: StoreBackend> {
    surface_id: SurfaceId,
    next_frame_id: FrameId,
    backend: B,
    profiler: FrameProfiler,
}

impl<B: StoreBackend> SurfaceRunner<B> {
    /// Creates a new runner for `surface_id`, configures `backend`'s initial viewport, and
    /// initializes a 512-frame [`FrameProfiler`].
    pub fn new(surface_id: SurfaceId, viewport: Viewport, mut backend: B) -> Self {
        backend.set_viewport(surface_id, viewport);
        Self {
            surface_id,
            next_frame_id: FrameId(1),
            backend,
            profiler: FrameProfiler::new(512),
        }
    }

    /// Returns the surface identifier owned by this runner.
    pub fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    /// Borrows the underlying [`StoreBackend`].
    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Mutably borrows the underlying [`StoreBackend`].
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    /// Borrows the runner's [`FrameProfiler`].
    pub fn profiler(&self) -> &FrameProfiler {
        &self.profiler
    }

    /// Allocates and returns the next monotonically increasing [`FrameId`].
    pub fn next_frame_id(&mut self) -> FrameId {
        let id = self.next_frame_id;
        self.next_frame_id = self.next_frame_id.next();
        id
    }

    /// Commits one already-committed `(&NodeStore, &ChangeSet)` directly into the backend with
    /// zero wire serialization or copying, recording exact `FrameTiming` in `profiler`.
    pub fn commit_store(
        &mut self,
        frame_id: FrameId,
        reconcile_us: u64,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<FrameTiming, BackendError> {
        let stats = self.backend.commit(store, changes)?;
        let timing = FrameTiming {
            frame_id,
            op_count: stats.op_count,
            mutation_count: stats.mutation_count,
            reconcile_us: DurationUs(reconcile_us),
            encode_us: DurationUs(0),
            decode_us: stats.decode_us,
            layout_us: stats.layout_us,
            diff_us: stats.diff_us,
            mount_us: stats.mount_us,
        };
        self.profiler.record(timing);
        Ok(timing)
    }

    /// Runs a timed producer/commit closure against the backend and records exact `FrameTiming`.
    pub fn commit_with<F>(&mut self, flush: F) -> Result<FrameTiming, BackendError>
    where
        F: FnOnce(FrameId, &mut B) -> Result<(u64, BackendApplyStats), BackendError>,
    {
        let frame_id = self.next_frame_id();
        let (reconcile_us, stats) = flush(frame_id, &mut self.backend)?;
        let timing = FrameTiming {
            frame_id,
            op_count: stats.op_count,
            mutation_count: stats.mutation_count,
            reconcile_us: DurationUs(reconcile_us),
            encode_us: DurationUs(0),
            decode_us: stats.decode_us,
            layout_us: stats.layout_us,
            diff_us: stats.diff_us,
            mount_us: stats.mount_us,
        };
        self.profiler.record(timing);
        Ok(timing)
    }
}
