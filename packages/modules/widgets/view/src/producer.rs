//! `nativeview-view` [`WidgetProducer`] and scoped thread-confined [`ViewWidgetBatchSession`].
//!
//! Holds one [`ReactiveSurface`] + root `LocalSignal<WidgetEntryState>` + `NodeStore` per batch
//! session. Entry 0 mounts the root view once; entries `1..N` mutate `WidgetEntryState` in-place
//! inside `surface.in_root_scope(|| ...)` and call `surface.reconcile(frame_id)`, reusing
//! `NodeStore` slabs with zero VDOM overhead and zero steady-state allocations.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_reactive::{
    provide_context_in_scope, try_use_context, LocalSignal, ScopeId,
};
use nativeview_store::NodeStore;
use nativeview_tables::tables::register_core_tables;
use nativeview_view::{AnyView, ReactiveSurface, View};
pub use nativeview_widgets::WidgetEntryState;
use nativeview_widgets::{
    register_widget_tables, WidgetBatchSession, WidgetConfigOption, WidgetEntryInput, WidgetError,
    WidgetFamily, WidgetProducer, WidgetRegistry, WidgetRegistryBuilder, WidgetTimelineMeta,
};

static NEXT_WIDGET_SURFACE_ID: AtomicU32 = AtomicU32::new(1);

/// Consumes the root `LocalSignal<WidgetEntryState>` provided by [`ViewWidgetBatchSession`].
///
/// Returns `None` outside a widget render context (e.g. when a component is embedded inside a
/// normal app without a widget entry provider).
#[inline]
pub fn try_use_widget_entry() -> Option<LocalSignal<WidgetEntryState>> {
    try_use_context::<LocalSignal<WidgetEntryState>>()
}

/// Consumes the root `LocalSignal<WidgetEntryState>` provided by [`ViewWidgetBatchSession`].
///
/// # Panics
/// Panics if called outside a [`ViewWidgetBatchSession`] (or a scope where
/// `LocalSignal<WidgetEntryState>` was provided via `nativeview_reactive::provide_context`).
#[inline]
pub fn use_widget_entry() -> LocalSignal<WidgetEntryState> {
    try_use_widget_entry()
        .expect("use_widget_entry called outside a ViewWidgetBatchSession scope")
}

/// Thread-confined (`!Send`) `nativeview-view` batch session implementing [`WidgetBatchSession`].
///
/// Reuses one [`ReactiveSurface`] and one root `LocalSignal<WidgetEntryState>` across every entry
/// in a timeline batch.
pub struct ViewWidgetBatchSession {
    surface: ReactiveSurface,
    entry_signal: LocalSignal<WidgetEntryState>,
    frame_seq: u64,
    has_rendered: bool,
}

impl ViewWidgetBatchSession {
    /// Creates a new thread-confined batch session for `root` with optional `surface_init` hook.
    pub fn new<V: View + 'static>(
        root: impl FnOnce() -> V + 'static,
        kind: &str,
        family: WidgetFamily,
        config: &[u8],
        surface_init: Option<&(dyn Fn(&mut ReactiveSurface) + Send + Sync)>,
    ) -> Self {
        register_core_tables();
        register_widget_tables();

        let raw_idx = (NEXT_WIDGET_SURFACE_ID.fetch_add(1, Ordering::Relaxed) & 0x00FF_FFFF).max(1);
        let mut surface = ReactiveSurface::new(SurfaceId::new(raw_idx, 0), root);

        // Provision `LocalSignal<WidgetEntryState>` BEFORE invoking `surface_init` so initializers
        // can inspect `try_use_widget_entry()` during setup.
        let initial = WidgetEntryState::for_batch(kind, family, config);
        let entry_signal = surface.in_root_scope(|| {
            let sig = LocalSignal::new_in_scope(ScopeId::ROOT, initial);
            provide_context_in_scope(ScopeId::ROOT, sig);
            sig
        });
        if let Some(init) = surface_init {
            init(&mut surface);
        }

        Self {
            surface,
            entry_signal,
            frame_seq: 0,
            has_rendered: false,
        }
    }

    /// Borrows the underlying [`ReactiveSurface`] (useful in tests and preview adapters).
    #[inline]
    pub fn surface(&self) -> &ReactiveSurface {
        &self.surface
    }

    /// Mutably borrows the underlying [`ReactiveSurface`].
    #[inline]
    pub fn surface_mut(&mut self) -> &mut ReactiveSurface {
        &mut self.surface
    }

    /// Returns the number of entries rendered in this session so far.
    #[inline]
    pub const fn rendered_frames(&self) -> u64 {
        self.frame_seq
    }
}

impl WidgetBatchSession for ViewWidgetBatchSession {
    fn render_entry(&mut self, input: &WidgetEntryInput<'_>) -> Result<&NodeStore, WidgetError> {
        self.frame_seq = self.frame_seq.wrapping_add(1).max(1);
        let sig = self.entry_signal;
        self.surface.in_root_scope(|| {
            let needs_update = sig.with_untracked(|state| !state.matches_input(input));
            if needs_update {
                sig.with_mut(|state| {
                    let _ = state.update_from_input(input);
                });
            }
        });
        let _ = self.surface.reconcile(nativeview_abi::FrameId(self.frame_seq));
        self.has_rendered = true;
        Ok(self.surface.store())
    }

    #[inline]
    fn current_store(&self) -> Option<&NodeStore> {
        self.has_rendered.then(|| self.surface.store())
    }
}

type RootViewFn = Arc<dyn Fn() -> AnyView + Send + Sync>;

/// Builder for registering one or more `nativeview-view` widget kinds on a [`ViewWidgetProducer`].
#[derive(Default)]
pub struct ViewWidgetProducerBuilder {
    inner: WidgetRegistryBuilder<RootViewFn, ReactiveSurface>,
}

impl ViewWidgetProducerBuilder {
    /// Creates an empty builder.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Installs a default surface initializer (e.g. injecting shared contexts) run before entry 0
    /// on every widget kind that does not override it.
    pub fn with_surface_init(
        mut self,
        init: impl Fn(&mut ReactiveSurface) + Send + Sync + 'static,
    ) -> Self {
        self.inner = self.inner.with_surface_init(init);
        self
    }

    /// Registers a widget `kind` backed by `nativeview-view` root builder `root` and `timeline`
    /// provider.
    pub fn widget<V: View + 'static>(
        mut self,
        kind: impl Into<String>,
        root: impl Fn() -> V + Send + Sync + 'static,
        timeline: impl Fn(WidgetFamily, &[u8]) -> Result<WidgetTimelineMeta, WidgetError>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        self.inner = self
            .inner
            .register(kind, Arc::new(move || AnyView::new(root())), timeline);
        self
    }

    /// Attaches a v1 configuration picker option provider to the registered widget `kind`.
    ///
    /// # Panics
    /// [`Self::build`] panics if `kind` was never registered via [`Self::widget`].
    pub fn with_config_options(
        mut self,
        kind: &str,
        options: impl Fn(&str) -> Result<Vec<WidgetConfigOption>, WidgetError>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        self.inner = self.inner.with_config_options(kind, options);
        self
    }

    /// Attaches a per-kind surface initializer hook run before entry 0 for `kind`.
    ///
    /// # Panics
    /// [`Self::build`] panics if `kind` was never registered via [`Self::widget`].
    pub fn with_widget_surface_init(
        mut self,
        kind: &str,
        init: impl Fn(&mut ReactiveSurface) + Send + Sync + 'static,
    ) -> Self {
        self.inner = self.inner.with_widget_surface_init(kind, init);
        self
    }

    /// Finalizes the immutable, thread-safe [`ViewWidgetProducer`].
    ///
    /// # Panics
    /// Panics if any `with_config_options` or `with_widget_surface_init` call named an unregistered
    /// widget `kind`.
    pub fn build(self) -> ViewWidgetProducer {
        ViewWidgetProducer {
            registry: self.inner.build(),
        }
    }
}

/// Thread-safe (`Send + Sync`) `nativeview-view` [`WidgetProducer`] spawning scoped
/// [`ViewWidgetBatchSession`]s on the caller's thread.
pub struct ViewWidgetProducer {
    registry: WidgetRegistry<RootViewFn, ReactiveSurface>,
}

impl ViewWidgetProducer {
    /// Starts a builder for registering one or more widget kinds.
    #[inline]
    pub fn builder() -> ViewWidgetProducerBuilder {
        ViewWidgetProducerBuilder::new()
    }

    /// Convenience constructor for a single-kind `nativeview-view` widget producer.
    pub fn single<V: View + 'static>(
        kind: impl Into<String>,
        root: impl Fn() -> V + Send + Sync + 'static,
        timeline: impl Fn(WidgetFamily, &[u8]) -> Result<WidgetTimelineMeta, WidgetError>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self::builder().widget(kind, root, timeline).build()
    }
}

impl WidgetProducer for ViewWidgetProducer {
    fn get_timeline(
        &self,
        kind: &str,
        family: WidgetFamily,
        config: &[u8],
    ) -> Result<WidgetTimelineMeta, WidgetError> {
        self.registry.get_timeline(kind, family, config)
    }

    fn begin_batch(
        &self,
        kind: &str,
        family: WidgetFamily,
        config: &[u8],
    ) -> Result<Box<dyn WidgetBatchSession>, WidgetError> {
        let entry = self.registry.lookup(kind)?;
        let root_fn = Arc::clone(&entry.root);
        let init = self.registry.surface_init_for(entry);
        Ok(Box::new(ViewWidgetBatchSession::new(
            move || (root_fn)(),
            kind,
            family,
            config,
            init,
        )))
    }

    fn list_config_options(
        &self,
        kind: &str,
        query: &str,
    ) -> Result<Vec<WidgetConfigOption>, WidgetError> {
        self.registry.list_config_options(kind, query)
    }
}
