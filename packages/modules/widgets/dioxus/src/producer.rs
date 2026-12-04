//! Dioxus 0.7 [`WidgetProducer`] and scoped thread-confined [`DioxusWidgetBatchSession`].
//!
//! Holds one [`DioxusSurface`] + root `Signal<WidgetEntryState>` + `NodeStore` per batch session.
//! Entry 0 initializes via `VirtualDom::rebuild`; entries `1..N` mutate the root signal inside
//! `surface.in_root_scope(|| ...)` and call `surface.reconcile(frame_id)`, reusing `NodeStore`
//! slabs with zero `NoCurrentRuntime` panics.

use std::sync::atomic::{AtomicU32, Ordering};

use dioxus_core::{Element, ScopeId};
use dioxus_signals::{ReadableExt, Signal, WritableExt};
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_dioxus::DioxusSurface;
use nativeview_store::NodeStore;
use nativeview_tables::tables::register_core_tables;
pub use nativeview_widgets::WidgetEntryState;
use nativeview_widgets::{
    register_widget_tables, WidgetBatchSession, WidgetConfigOption, WidgetEntryInput, WidgetError,
    WidgetFamily, WidgetProducer, WidgetRegistry, WidgetRegistryBuilder, WidgetTimelineMeta,
};

static NEXT_WIDGET_SURFACE_ID: AtomicU32 = AtomicU32::new(1);

/// Consumes the root `Signal<WidgetEntryState>` provided by [`DioxusWidgetBatchSession`].
///
/// Returns `None` outside a widget render context (e.g. when the component is embedded inside a
/// normal app without a widget entry provider).
#[inline]
pub fn try_use_widget_entry() -> Option<Signal<WidgetEntryState>> {
    dioxus_core::try_consume_context::<Signal<WidgetEntryState>>()
}

/// Consumes the root `Signal<WidgetEntryState>` provided by [`DioxusWidgetBatchSession`].
///
/// # Panics
/// Panics if called outside a [`DioxusWidgetBatchSession`] (or a scope where
/// `Signal<WidgetEntryState>` was provided via `dioxus_core::provide_context`).
#[inline]
pub fn use_widget_entry() -> Signal<WidgetEntryState> {
    dioxus_core::consume_context::<Signal<WidgetEntryState>>()
}

/// Thread-confined (`!Send`) Dioxus batch session implementing [`WidgetBatchSession`].
///
/// Reuses one [`DioxusSurface`] (`VirtualDom` + `NodeStore`) and one root
/// `Signal<WidgetEntryState>` across every entry in a timeline batch.
pub struct DioxusWidgetBatchSession {
    surface: DioxusSurface,
    entry_signal: Signal<WidgetEntryState>,
    frame_seq: u64,
    has_rendered: bool,
}

impl DioxusWidgetBatchSession {
    /// Creates a new thread-confined batch session for `root` with optional `surface_init` hook.
    pub fn new(
        root: fn() -> Element,
        kind: &str,
        family: WidgetFamily,
        config: &[u8],
        surface_init: Option<&(dyn Fn(&mut DioxusSurface) + Send + Sync)>,
    ) -> Self {
        register_core_tables();
        register_widget_tables();

        let raw_idx = (NEXT_WIDGET_SURFACE_ID.fetch_add(1, Ordering::Relaxed) & 0x00FF_FFFF).max(1);
        let mut surface = DioxusSurface::new(SurfaceId::new(raw_idx, 0), root);

        // Provision `Signal<WidgetEntryState>` BEFORE invoking `surface_init` so initializers can
        // inspect `try_use_widget_entry()` during setup.
        let initial = WidgetEntryState::for_batch(kind, family, config);
        let entry_signal = surface.in_root_scope(|| {
            let sig = Signal::new_in_scope(initial, ScopeId::ROOT);
            dioxus_core::provide_context(sig);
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

    /// Borrows the underlying [`DioxusSurface`] (useful in tests and Studio preview adapters).
    #[inline]
    pub fn surface(&self) -> &DioxusSurface {
        &self.surface
    }

    /// Mutably borrows the underlying [`DioxusSurface`].
    #[inline]
    pub fn surface_mut(&mut self) -> &mut DioxusSurface {
        &mut self.surface
    }

    /// Returns the number of entries rendered in this session so far.
    #[inline]
    pub const fn rendered_frames(&self) -> u64 {
        self.frame_seq
    }
}

impl WidgetBatchSession for DioxusWidgetBatchSession {
    fn render_entry(&mut self, input: &WidgetEntryInput<'_>) -> Result<&NodeStore, WidgetError> {
        self.frame_seq = self.frame_seq.wrapping_add(1).max(1);
        let mut sig = self.entry_signal;
        self.surface.in_root_scope(|| {
            if !sig.peek().matches_input(input) {
                let _ = sig.write().update_from_input(input);
            }
        });
        let _ = self.surface.reconcile(FrameId(self.frame_seq));
        self.has_rendered = true;
        Ok(self.surface.store())
    }

    #[inline]
    fn current_store(&self) -> Option<&NodeStore> {
        self.has_rendered.then(|| self.surface.store())
    }
}

/// Builder for registering one or more Dioxus widget kinds on a [`DioxusWidgetProducer`].
#[derive(Default)]
pub struct DioxusWidgetProducerBuilder {
    inner: WidgetRegistryBuilder<fn() -> Element, DioxusSurface>,
}

impl DioxusWidgetProducerBuilder {
    /// Creates an empty builder.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Installs a default surface initializer (e.g. injecting shared contexts) run before entry 0
    /// on every widget kind that does not override it.
    pub fn with_surface_init(
        mut self,
        init: impl Fn(&mut DioxusSurface) + Send + Sync + 'static,
    ) -> Self {
        self.inner = self.inner.with_surface_init(init);
        self
    }

    /// Registers a widget `kind` backed by Dioxus component `root` and `timeline` provider.
    pub fn widget(
        mut self,
        kind: impl Into<String>,
        root: fn() -> Element,
        timeline: impl Fn(WidgetFamily, &[u8]) -> Result<WidgetTimelineMeta, WidgetError>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        self.inner = self.inner.register(kind, root, timeline);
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
        init: impl Fn(&mut DioxusSurface) + Send + Sync + 'static,
    ) -> Self {
        self.inner = self.inner.with_widget_surface_init(kind, init);
        self
    }

    /// Finalizes the immutable, thread-safe [`DioxusWidgetProducer`].
    ///
    /// # Panics
    /// Panics if any `with_config_options` or `with_widget_surface_init` call named an unregistered
    /// widget `kind`.
    pub fn build(self) -> DioxusWidgetProducer {
        DioxusWidgetProducer {
            registry: self.inner.build(),
        }
    }
}

/// Thread-safe (`Send + Sync`) Dioxus [`WidgetProducer`] spawning scoped
/// [`DioxusWidgetBatchSession`]s on the caller's thread.
pub struct DioxusWidgetProducer {
    registry: WidgetRegistry<fn() -> Element, DioxusSurface>,
}

impl DioxusWidgetProducer {
    /// Starts a builder for registering one or more widget kinds.
    #[inline]
    pub fn builder() -> DioxusWidgetProducerBuilder {
        DioxusWidgetProducerBuilder::new()
    }

    /// Convenience constructor for a single-kind Dioxus widget producer.
    pub fn single(
        kind: impl Into<String>,
        root: fn() -> Element,
        timeline: impl Fn(WidgetFamily, &[u8]) -> Result<WidgetTimelineMeta, WidgetError>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self::builder().widget(kind, root, timeline).build()
    }
}

impl WidgetProducer for DioxusWidgetProducer {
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
        let init = self.registry.surface_init_for(entry);
        Ok(Box::new(DioxusWidgetBatchSession::new(
            entry.root, kind, family, config, init,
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
