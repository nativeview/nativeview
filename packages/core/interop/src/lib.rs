//! Universal framework-compatibility orchestration layer for Native View Engine.
//!
//! `nativeview-interop` enables embedding Native View Engine surfaces cleanly inside any host
//! framework (React Native Fabric, Flutter, SwiftUI/UIKit, Jetpack Compose, Web DOM, or native
//! desktop shells) with a unified surface lifecycle ([`SurfaceOrchestrator`]), inherited theme
//! and environment propagation ([`ThemeContext`], [`SurfaceEnvironment`]), memoized layout
//! negotiation (`layout`), binary pub/sub channels (`channel`), multi-window / flyout lifecycle
//! management (`window`), extensible environment traits (`traits`), offline-first CRDTs (`crdt`),
//! 3-way divergence reconciliation (`reconcile`), and sandboxed plugin hosting (`plugin-host`).
//! Most application authors consume these primitives via the
//! [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.
//!
//! ![Native View Engine Architecture Overview](https://nativeview.org/assets/docs/arch-overview.svg)
//!
//! ## Quick Start
//!
//! Orchestrate a parent/child surface hierarchy and propagate theme updates across framework
//! boundaries via [`InteropRuntime`]:
//!
//! ```rust
//! use nativeview_interop::{
//!     ColorScheme, FrameworkKind, InteropRuntime, LifecycleState, SurfaceEnvironment, ThemeContext,
//! };
//!
//! let mut runtime = InteropRuntime::new();
//! let root = runtime
//!     .register_root(FrameworkKind::SwiftUI, "HostScreen", SurfaceEnvironment::default())
//!     .unwrap();
//! let child = runtime
//!     .register_child(root, FrameworkKind::Nv, "EmbeddedChart")
//!     .unwrap();
//!
//! // Propagate dark theme down the entire surface tree.
//! let updated = runtime.set_theme(root, ThemeContext::dark()).unwrap();
//! assert_eq!(updated, vec![root, child]);
//! assert_eq!(
//!     runtime.surfaces().get(child).unwrap().environment.theme.color_scheme,
//!     Some(ColorScheme::Dark)
//! );
//!
//! // Tear down cleanly in bottom-up order.
//! let torn_down = runtime.destroy_surface_cascade(root).unwrap();
//! assert_eq!(torn_down.len(), 2);
//! assert_eq!(torn_down[0].surface_id, child);
//! assert_eq!(torn_down[1].surface_id, root);
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Default | Description |
//! | :--- | :---: | :--- |
//! | `crdt` | **Yes** | Hybrid Logical Clock, LWW register, G/PN counters, OR-Set, RGA list, and `XXH64`-verified binary `NvCrdtDelta` wire framing. |
//! | `traits` | **Yes** | Zero-allocation built-in & custom `TraitKey` environment store with breakpoint-only viewport revisions. |
//! | `window` | **Yes** | Multi-window / flyout `WindowManager`, presentation modes, and zero-alloc flyout anchor placement. |
//! | `plugin-host` | **Yes** | Sandboxed in-process and hot-swappable `cdylib` plugin host (`NvPluginHost`). |
//! | `channel` | **Yes** | Zero-copy binary pub/sub and retained shared-state bus (`NvChannelBus`). |
//! | `layout` | **Yes** | Memoized cross-framework box-constraint layout negotiation (`LayoutNegotiator`). |
//! | `reconcile` | **Yes** | Generic 3-way state divergence reconciler (`StateReconciler`). |
//! | `reactive` | No | Bridges `TraitStore` and `TraitScopeContext` into `nativeview-reactive` signals (enables `traits`). |
//!
//! ## Architecture & Key Types
//!
//! - [`InteropRuntime`] — unified facade keeping [`SurfaceOrchestrator`] and all enabled
//!   subsystems strictly synchronized on cascade teardown.
//! - [`surface`] — generational surface registry ([`SurfaceOrchestrator`]), [`ThemeContext`],
//!   [`SafeAreaInsets`], and [`SurfaceEnvironment`] inheritance/override propagation.
//! - `channel` — O(N) binary pub/sub and retained state bus (`NvChannelBus`).
//! - `layout` — box constraints (`SizeConstraints`), baseline metrics, and memoized
//!   `LayoutNegotiator`.
//! - `traits` — 19 compact `Copy` built-in traits (`BuiltinTraits`), extensible `TraitKey`,
//!   short-circuiting `TraitResolver`, and breakpoint-only `TraitStore`.
//! - `window` — single-source `SurfaceId`-keyed `WindowManager`, `SurfacePresentation`, and
//!   flyout geometry solver.
//! - `crdt` & `reconcile` — convergent CRDT data structures (`HlcClock`, `LwwRegister`, `OrSet`,
//!   `RgaList`, `NvCrdtDelta`) and 3-way divergence reconciliation (`StateReconciler`).
//! - `plugin_host` — panic-isolated, capability-checked `NvPluginHost` with transactional hot-swap.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

/// Binary pub/sub and retained shared-state channel bus (`NvChannelBus`).
#[cfg(feature = "channel")]
pub mod channel;
#[cfg(feature = "crdt")]
pub mod crdt;
/// Unified cross-framework interop error type ([`InteropError`]).
pub mod error;
/// Cross-framework box-constraint and baseline layout negotiation (`LayoutNegotiator`).
#[cfg(feature = "layout")]
pub mod layout;
#[cfg(feature = "plugin-host")]
pub mod plugin_host;
#[cfg(feature = "reconcile")]
pub mod reconcile;
pub mod surface;
#[cfg(feature = "traits")]
pub mod traits;
#[cfg(feature = "window")]
pub mod window;

#[cfg(feature = "channel")]
pub use channel::{
    CHANNEL_ID_AUTH, CHANNEL_ID_LOCALE, CHANNEL_ID_NAVIGATION, CHANNEL_ID_THEME, ChannelId,
    ChannelMessage, ChannelPayload, NvChannelBus, PayloadEncoding, SubscriptionId, TOPIC_AUTH,
    TOPIC_LOCALE, TOPIC_NAVIGATION, TOPIC_THEME,
};
pub use error::InteropError;
#[cfg(feature = "layout")]
pub use layout::{
    BaselineMetrics, IntrinsicSize, LayoutNegotiator, LayoutProposal, LayoutResult,
    MeasurableSurface, SizeConstraints,
};
#[cfg(feature = "plugin-host")]
pub use plugin_host::{
    NvPluginHost, NvPluginSlot, PluginCapabilities, PluginError, PluginId, PluginMetadata,
    PluginRequirement, PluginSlotMut, PluginSourceKind,
};
#[cfg(feature = "reconcile")]
pub use reconcile::{
    ConflictPolicy, DivergenceKind, LogicalClock, ReconcileBatch, ReconcileDecision,
    StateReconciler, ThreeWayEntry, reconcile_three_way,
};
pub use surface::{
    ColorScheme, ContrastLevel, EnvironmentOverrides, FrameworkKind, LifecycleState,
    SafeAreaEdges, SafeAreaInsets, SurfaceDescriptor, SurfaceEnvironment, SurfaceEvent,
    SurfaceOrchestrator, SurfaceRecord, TeardownRecord, ThemeContext,
};
#[cfg(feature = "window")]
pub use window::{
    compute_flyout_placement, compute_flyout_rect, snap_rect_to_scale, AppPresence, BarEdge,
    DismissPolicy, FlyoutAnchor, FlyoutChrome, FlyoutEdge, FlyoutPlacement, FlyoutSizing,
    ManagedWindow, SceneState, SurfaceMaterial, SurfacePresentation, ToggleDebounce, WindowCommand,
    WindowDescriptor, WindowError, WindowFlags, WindowLifecycleEvent, WindowLifecycleState,
    WindowManager, WindowRect, WindowState, DEFAULT_FLYOUT_ANCHOR_GAP_PX,
    DEFAULT_FLYOUT_SCREEN_MARGIN_PX, DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS,
};
#[cfg(feature = "traits")]
pub use traits::{
    BUILTIN_TRAIT_COUNT, BuiltinTraitSlot, BuiltinTraits, CanHover, ChromeRect, ContainerSize,
    DEFAULT_RESIZE_BORDER_DP, DeviceFormFactor, DisplayCapabilities, DisplayColorGamut,
    DisplayHdrHeadroom, DisplayRefreshRate, HasHardwareKeyboard, HighContrast, HostToolkit,
    KeyboardInsetFlags, KeyboardInsets, LINUX_TITLEBAR_HEIGHT_DP, Locale, MACOS_TITLEBAR_HEIGHT_DP,
    MACOS_TRAFFIC_LIGHTS_WIDTH_DP, PlatformOs, PointerKind, ReducedMotion, ScaleFactor, SizeClass,
    TextScale, TitlebarHitTestInput, TitlebarInsets, TraitEnvironment, TraitKey, TraitOverrides,
    TraitResolver, TraitStore, UiDensity, VISUAL_VIEWPORT_KEYBOARD_THRESHOLD_PX, VerticalSizeClass,
    ViewportChangeMask, ViewportOrientation, WINDOWS_CAPTION_CONTROLS_WIDTH_DP,
    WINDOWS_TITLEBAR_HEIGHT_DP, WindowChromeHit, WindowControlsSide, classify_window_chrome_hit,
    display_frame_budget_us, effective_bottom_inset, keyboard_insets_from_visual_viewport,
    sanitize_hdr_headroom, sanitize_refresh_rate_hz,
};

pub use nativeview_abi::SurfaceId;

/// Unified facade coordinating [`SurfaceOrchestrator`] and any enabled interop subsystems
/// so teardown stays strictly synchronized with zero leaked subscriptions or locks.
///
/// `surfaces` and `plugins` are kept private so every destructive teardown goes exclusively
/// through [`Self::destroy_surface_cascade`] or `Self::unload_plugin`.
pub struct InteropRuntime {
    surfaces: SurfaceOrchestrator,
    /// Memoizing cross-framework layout negotiator.
    #[cfg(feature = "layout")]
    pub layout: LayoutNegotiator,
    /// Shared binary pub/sub and retained-state channel bus.
    #[cfg(feature = "channel")]
    pub channels: NvChannelBus,
    /// Single-source multi-window and flyout lifecycle manager.
    #[cfg(feature = "window")]
    pub windows: WindowManager,
    #[cfg(feature = "plugin-host")]
    plugins: NvPluginHost,
}

impl Default for InteropRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl InteropRuntime {
    /// Creates a fresh [`InteropRuntime`] with empty surface, layout, channel, window, and plugin state.
    pub fn new() -> Self {
        Self {
            surfaces: SurfaceOrchestrator::new(),
            #[cfg(feature = "layout")]
            layout: LayoutNegotiator::new(),
            #[cfg(feature = "channel")]
            channels: NvChannelBus::new(),
            #[cfg(feature = "window")]
            windows: WindowManager::new(),
            #[cfg(feature = "plugin-host")]
            plugins: NvPluginHost::new(),
        }
    }

    /// Read-only view of the unified surface hierarchy.
    #[inline]
    pub fn surfaces(&self) -> &SurfaceOrchestrator {
        &self.surfaces
    }

    /// Read-only view of mounted plugin slots.
    #[cfg(feature = "plugin-host")]
    #[inline]
    pub fn plugins(&self) -> &NvPluginHost {
        &self.plugins
    }

    /// Returns a sealed mutable borrow guard ([`PluginSlotMut`]) for one mounted plugin slot
    /// (for `render`/`dispatch_events`/`set_props`) without exposing raw `&mut NvPluginSlot`.
    #[cfg(feature = "plugin-host")]
    #[inline]
    pub fn plugin_mut(&mut self, plugin_id: PluginId) -> Option<PluginSlotMut<'_>> {
        self.plugins.get_mut(plugin_id).map(PluginSlotMut::new)
    }

    /// Registers a surface (root or child), inheriting environment from its parent when present.
    pub fn register_surface(&mut self, desc: SurfaceDescriptor) -> Result<SurfaceId, InteropError> {
        self.surfaces.register_surface(desc)
    }

    /// Convenience helper to register a root surface.
    pub fn register_root(
        &mut self,
        framework: FrameworkKind,
        component_name: impl Into<String>,
        environment: SurfaceEnvironment,
    ) -> Result<SurfaceId, InteropError> {
        self.surfaces.register_root(framework, component_name, environment)
    }

    /// Convenience helper to register a child surface inheriting its parent's environment.
    pub fn register_child(
        &mut self,
        parent: SurfaceId,
        framework: FrameworkKind,
        component_name: impl Into<String>,
    ) -> Result<SurfaceId, InteropError> {
        self.surfaces.register_child(parent, framework, component_name)
    }

    /// Reparents `surface_id` under `new_parent` (or promotes it to a root when `None`).
    pub fn reparent_surface(
        &mut self,
        surface_id: SurfaceId,
        new_parent: Option<SurfaceId>,
    ) -> Result<(), InteropError> {
        self.surfaces.reparent(surface_id, new_parent)
    }

    /// Transitions lifecycle state on a single surface (routing `Destroyed` through
    /// [`Self::destroy_surface_cascade`] so plugins, gestures, layouts, channels, and windows stay
    /// strictly synchronized).
    pub fn transition_surface_state(
        &mut self,
        surface_id: SurfaceId,
        state: LifecycleState,
    ) -> Result<(), InteropError> {
        if state == LifecycleState::Destroyed {
            let _ = self.destroy_surface_cascade(surface_id)?;
            return Ok(());
        }
        self.surfaces.transition_state(surface_id, state)
    }

    /// Cascades a lifecycle transition down `surface_id`'s subtree.
    ///
    /// Non-destructive states (`Resumed`/`Paused`) return transitioned surface IDs in **pre-order**
    /// (parent before children); `LifecycleState::Destroyed` routes through
    /// [`Self::destroy_surface_cascade`] and returns destroyed surface IDs in **post-order**
    /// (leaves before ancestors).
    pub fn propagate_lifecycle(
        &mut self,
        surface_id: SurfaceId,
        state: LifecycleState,
    ) -> Result<Vec<SurfaceId>, InteropError> {
        if state == LifecycleState::Destroyed {
            let torn_down = self.destroy_surface_cascade(surface_id)?;
            return Ok(torn_down.into_iter().map(|r| r.surface_id).collect());
        }
        self.surfaces.propagate_lifecycle(surface_id, state)
    }

    /// Updates environment at `surface_id` and cascades down its subtree.
    pub fn update_environment(
        &mut self,
        surface_id: SurfaceId,
        environment: SurfaceEnvironment,
    ) -> Result<Vec<SurfaceId>, InteropError> {
        self.surfaces.update_environment(surface_id, environment)
    }

    /// Updates theme at `surface_id` and cascades down its subtree.
    pub fn set_theme(
        &mut self,
        surface_id: SurfaceId,
        theme: ThemeContext,
    ) -> Result<Vec<SurfaceId>, InteropError> {
        self.surfaces.set_theme(surface_id, theme)
    }

    /// Updates safe-area insets at `surface_id` and cascades down its subtree.
    pub fn set_safe_area(
        &mut self,
        surface_id: SurfaceId,
        safe_area: SafeAreaInsets,
    ) -> Result<Vec<SurfaceId>, InteropError> {
        self.surfaces.set_safe_area(surface_id, safe_area)
    }

    /// Updates display scale factor at `surface_id` and cascades down its subtree.
    pub fn set_scale_factor(
        &mut self,
        surface_id: SurfaceId,
        scale_factor: f32,
    ) -> Result<Vec<SurfaceId>, InteropError> {
        self.surfaces.set_scale_factor(surface_id, scale_factor)
    }

    /// Records the latest negotiated viewport size for `surface_id`.
    #[cfg(feature = "layout")]
    pub fn set_surface_viewport_size(
        &mut self,
        surface_id: SurfaceId,
        size: IntrinsicSize,
    ) -> Result<(), InteropError> {
        self.surfaces.set_viewport_size(surface_id, size)
    }

    /// Registers a teardown hook to fire when `surface_id` is destroyed.
    pub fn on_surface_teardown(
        &mut self,
        surface_id: SurfaceId,
        hook: impl FnOnce(&TeardownRecord) + Send + 'static,
    ) -> Result<(), InteropError> {
        self.surfaces.register_teardown_hook(surface_id, hook)
    }

    /// Drains queued surface lifecycle/environment events.
    pub fn drain_surface_events(&mut self) -> Vec<SurfaceEvent> {
        self.surfaces.drain_events()
    }

    /// Registers an in-process plugin allocating its surface from `self.surfaces`.
    #[cfg(feature = "plugin-host")]
    pub fn register_plugin_in_process(
        &mut self,
        name: impl Into<String>,
        get_interface: nativeview_abi::NvGetInterfaceFn,
        req: PluginRequirement,
    ) -> Result<PluginId, PluginError> {
        self.plugins
            .register_in_process(&mut self.surfaces, name, get_interface, req)
    }

    /// Loads a dynamic (`cdylib`) plugin allocating its surface from `self.surfaces`.
    #[cfg(all(feature = "plugin-host", not(target_arch = "wasm32")))]
    pub fn load_plugin_dynamic(
        &mut self,
        name: impl Into<String>,
        dylib_path: &std::path::Path,
        req: PluginRequirement,
    ) -> Result<PluginId, PluginError> {
        self.plugins
            .load_dynamic(&mut self.surfaces, name, dylib_path, req)
    }

    /// Transactionally hot-swaps an existing plugin to a new in-process `nv_get_interface`
    /// implementation after verifying its surface is still live in `self.surfaces`.
    #[cfg(feature = "plugin-host")]
    pub fn hot_swap_plugin_in_process(
        &mut self,
        plugin_id: PluginId,
        new_get_interface: nativeview_abi::NvGetInterfaceFn,
        req: PluginRequirement,
    ) -> Result<u64, PluginError> {
        self.plugins
            .hot_swap_in_process(&self.surfaces, plugin_id, new_get_interface, req)
    }

    /// Transactionally hot-swaps an existing plugin to a freshly built `cdylib` after verifying
    /// its surface is still live in `self.surfaces`.
    #[cfg(all(feature = "plugin-host", not(target_arch = "wasm32")))]
    pub fn hot_swap_plugin_dynamic(
        &mut self,
        plugin_id: PluginId,
        new_dylib_path: &std::path::Path,
        req: PluginRequirement,
    ) -> Result<u64, PluginError> {
        self.plugins
            .hot_swap_dynamic(&self.surfaces, plugin_id, new_dylib_path, req)
    }

    /// Unloads a plugin and cascades teardown of its surface (and any reparented child surfaces,
    /// layout caches, channel subscriptions, windows, and child plugins).
    #[cfg(feature = "plugin-host")]
    pub fn unload_plugin(&mut self, plugin_id: PluginId) -> Result<PluginMetadata, PluginError> {
        let meta = self.plugins.take_for_unload(plugin_id)?;
        let res = self.destroy_surface_cascade(meta.surface_id);
        debug_assert!(
            res.is_ok(),
            "plugin surface {:?} unexpectedly absent during unload_plugin: {res:?}",
            meta.surface_id
        );
        Ok(meta)
    }

    /// Negotiates layout for `surface_id` using its inherited display scale factor,
    /// updating the surface's recorded viewport size upon success.
    #[cfg(feature = "layout")]
    pub fn negotiate_layout<S: MeasurableSurface + ?Sized>(
        &mut self,
        surface_id: SurfaceId,
        surface: &S,
        constraints: SizeConstraints,
    ) -> Result<LayoutResult, InteropError> {
        let scale_factor = self
            .surfaces
            .get(surface_id)
            .ok_or(InteropError::SurfaceNotFound(surface_id))?
            .environment
            .scale_factor;
        let proposal = LayoutProposal::new(constraints, scale_factor);
        let result = self
            .layout
            .negotiate_surface(surface_id, surface, proposal)?;
        self.surfaces.set_viewport_size(surface_id, result.size)?;
        Ok(result)
    }

    /// Destroys `surface_id` and its entire subtree in bottom-up order, automatically cleaning up
    /// cached layouts, channel subscriptions, managed windows, and
    /// mounted plugins BEFORE firing user teardown hooks (so even a panicking hook leaves every
    /// subsystem 100% consistent and every subsequent teardown hook still runs).
    pub fn destroy_surface_cascade(
        &mut self,
        surface_id: SurfaceId,
    ) -> Result<Vec<TeardownRecord>, InteropError> {
        let (torn_down, pending_hooks) = self.surfaces.destroy_surface_parts(surface_id)?;
        #[cfg(any(
            feature = "layout",
            feature = "channel",
            feature = "window",
            feature = "plugin-host",
        ))]
        for rec in &torn_down {
            #[cfg(feature = "layout")]
            self.layout.invalidate_surface(rec.surface_id);
            #[cfg(feature = "channel")]
            self.channels.unsubscribe_surface(rec.surface_id);
            #[cfg(feature = "window")]
            if self.windows.contains(rec.surface_id) {
                let _ = self.windows.close_window(rec.surface_id);
            }
            #[cfg(feature = "plugin-host")]
            self.plugins.detach_destroyed_surface(rec.surface_id);
        }
        SurfaceOrchestrator::fire_teardown_hooks(&torn_down, pending_hooks);
        Ok(torn_down)
    }
}

#[cfg(test)]
mod runtime_edge_tests;
#[cfg(test)]
mod runtime_tests;
