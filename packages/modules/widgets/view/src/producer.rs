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
    WidgetFamily, WidgetProducer, WidgetTimelineMeta,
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
type TimelineFn =
    Arc<dyn Fn(WidgetFamily, &[u8]) -> Result<WidgetTimelineMeta, WidgetError> + Send + Sync>;
type ConfigOptionsFn =
    Arc<dyn Fn(&str) -> Result<Vec<WidgetConfigOption>, WidgetError> + Send + Sync>;
type SurfaceInitFn = Arc<dyn Fn(&mut ReactiveSurface) + Send + Sync>;

struct RegisteredWidget {
    kind: String,
    root: RootViewFn,
    timeline: TimelineFn,
    config_options: Option<ConfigOptionsFn>,
    surface_init: Option<SurfaceInitFn>,
}

/// Builder for registering one or more `nativeview-view` widget kinds on a [`ViewWidgetProducer`].
#[derive(Default)]
pub struct ViewWidgetProducerBuilder {
    widgets: Vec<RegisteredWidget>,
    pending_config_options: Vec<(String, ConfigOptionsFn)>,
    pending_surface_inits: Vec<(String, SurfaceInitFn)>,
    default_surface_init: Option<SurfaceInitFn>,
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
        self.default_surface_init = Some(Arc::new(init));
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
        let kind = kind.into();
        self.widgets.retain(|w| w.kind != kind);
        self.widgets.push(RegisteredWidget {
            kind,
            root: Arc::new(move || AnyView::new(root())),
            timeline: Arc::new(timeline),
            config_options: None,
            surface_init: None,
        });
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
        self.pending_config_options
            .push((kind.to_owned(), Arc::new(options)));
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
        self.pending_surface_inits
            .push((kind.to_owned(), Arc::new(init)));
        self
    }

    /// Finalizes the immutable, thread-safe [`ViewWidgetProducer`].
    ///
    /// # Panics
    /// Panics if any `with_config_options` or `with_widget_surface_init` call named an unregistered
    /// widget `kind`.
    pub fn build(mut self) -> ViewWidgetProducer {
        for (kind, options) in self.pending_config_options {
            let entry = self
                .widgets
                .iter_mut()
                .find(|w| w.kind == kind)
                .expect("with_config_options called for an unregistered widget kind");
            entry.config_options = Some(options);
        }
        for (kind, init) in self.pending_surface_inits {
            let entry = self
                .widgets
                .iter_mut()
                .find(|w| w.kind == kind)
                .expect("with_widget_surface_init called for an unregistered widget kind");
            entry.surface_init = Some(init);
        }
        self.widgets.sort_unstable_by(|a, b| a.kind.cmp(&b.kind));
        ViewWidgetProducer {
            widgets: self.widgets.into_boxed_slice(),
            default_surface_init: self.default_surface_init,
        }
    }
}

/// Thread-safe (`Send + Sync`) `nativeview-view` [`WidgetProducer`] spawning scoped
/// [`ViewWidgetBatchSession`]s on the caller's thread.
pub struct ViewWidgetProducer {
    widgets: Box<[RegisteredWidget]>,
    default_surface_init: Option<SurfaceInitFn>,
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

    fn lookup(&self, kind: &str) -> Result<&RegisteredWidget, WidgetError> {
        let idx = self
            .widgets
            .binary_search_by(|w| w.kind.as_str().cmp(kind))
            .map_err(|_| WidgetError::UnknownKind(kind.to_owned()))?;
        Ok(&self.widgets[idx])
    }
}

impl WidgetProducer for ViewWidgetProducer {
    fn get_timeline(
        &self,
        kind: &str,
        family: WidgetFamily,
        config: &[u8],
    ) -> Result<WidgetTimelineMeta, WidgetError> {
        let entry = self.lookup(kind)?;
        (entry.timeline)(family, config)
    }

    fn begin_batch(
        &self,
        kind: &str,
        family: WidgetFamily,
        config: &[u8],
    ) -> Result<Box<dyn WidgetBatchSession>, WidgetError> {
        let entry = self.lookup(kind)?;
        let root_fn = Arc::clone(&entry.root);
        let init = entry
            .surface_init
            .as_deref()
            .or(self.default_surface_init.as_deref());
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
        let entry = self.lookup(kind)?;
        match &entry.config_options {
            Some(f) => f(query),
            None => Ok(Vec::new()),
        }
    }
}
