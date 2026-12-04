//! Dioxus 0.7 [`WidgetProducer`] and scoped thread-confined [`DioxusWidgetBatchSession`].
//!
//! Holds one [`DioxusSurface`] + root `Signal<WidgetEntryState>` + `NodeStore` per batch session.
//! Entry 0 initializes via `VirtualDom::rebuild`; entries `1..N` mutate the root signal inside
//! `surface.in_root_scope(|| ...)` and call `surface.reconcile(frame_id)`, reusing `NodeStore`
//! slabs with zero `NoCurrentRuntime` panics.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use dioxus_core::{Element, ScopeId};
use dioxus_signals::{Signal, WritableExt};
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_codec::{ByteReader, CodecError, NvDecode};
use nativeview_dioxus::DioxusSurface;
use nativeview_store::NodeStore;
use nativeview_tables::tables::register_core_tables;
use nativeview_widgets::{
    register_widget_tables, WidgetBatchSession, WidgetConfigOption, WidgetEntryInput, WidgetError,
    WidgetFamily, WidgetProducer, WidgetTimelineMeta,
};

static NEXT_WIDGET_SURFACE_ID: AtomicU32 = AtomicU32::new(1);

/// Reactive entry state provided as `Signal<WidgetEntryState>` in `ScopeId::ROOT` of every
/// [`DioxusWidgetBatchSession`].
///
/// Updated in-place across entries `1..N` inside `DioxusSurface::in_root_scope` to preserve buffer
/// capacities and avoid steady-state heap reallocations.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WidgetEntryState {
    pub kind: String,
    pub family: WidgetFamily,
    pub config: Vec<u8>,
    pub effective_epoch_s: i64,
    pub state_bytes: Vec<u8>,
}

impl WidgetEntryState {
    /// Creates an initial state from `kind`, `family`, and `config` before entry 0 renders.
    #[inline]
    pub fn for_batch(kind: &str, family: WidgetFamily, config: &[u8]) -> Self {
        Self {
            kind: kind.to_owned(),
            family,
            config: config.to_vec(),
            effective_epoch_s: 0,
            state_bytes: Vec::new(),
        }
    }

    /// Creates a state directly from a [`WidgetEntryInput`].
    #[inline]
    pub fn from_input(input: &WidgetEntryInput<'_>) -> Self {
        Self {
            kind: input.kind.to_owned(),
            family: input.family,
            config: input.config.to_vec(),
            effective_epoch_s: input.effective_epoch_s,
            state_bytes: input.state_bytes.to_vec(),
        }
    }

    /// Updates all fields in-place from `input`, preserving allocated string/vec capacities.
    #[inline]
    pub fn update_from_input(&mut self, input: &WidgetEntryInput<'_>) {
        if self.kind != input.kind {
            self.kind.clear();
            self.kind.push_str(input.kind);
        }
        self.family = input.family;
        if self.config != input.config {
            self.config.clear();
            self.config.extend_from_slice(input.config);
        }
        self.effective_epoch_s = input.effective_epoch_s;
        if self.state_bytes != input.state_bytes {
            self.state_bytes.clear();
            self.state_bytes.extend_from_slice(input.state_bytes);
        }
    }

    /// Decodes `self.state_bytes` using canonical `nativeview-codec` (rejecting trailing bytes).
    pub fn decode_state<T: NvDecode>(&self) -> Result<T, CodecError> {
        decode_canonical(&self.state_bytes)
    }

    /// Decodes `self.config` using canonical `nativeview-codec` (rejecting trailing bytes).
    pub fn decode_config<T: NvDecode>(&self) -> Result<T, CodecError> {
        decode_canonical(&self.config)
    }
}

fn decode_canonical<T: NvDecode>(bytes: &[u8]) -> Result<T, CodecError> {
    let mut reader = ByteReader::new(bytes);
    let value = T::decode(&mut reader)?;
    if reader.remaining() != 0 {
        return Err(CodecError::TrailingBytes(reader.remaining()));
    }
    Ok(value)
}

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
            sig.write().update_from_input(input);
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

type TimelineFn =
    Arc<dyn Fn(WidgetFamily, &[u8]) -> Result<WidgetTimelineMeta, WidgetError> + Send + Sync>;
type ConfigOptionsFn =
    Arc<dyn Fn(&str) -> Result<Vec<WidgetConfigOption>, WidgetError> + Send + Sync>;
type SurfaceInitFn = Arc<dyn Fn(&mut DioxusSurface) + Send + Sync>;

struct RegisteredWidget {
    kind: String,
    root: fn() -> Element,
    timeline: TimelineFn,
    config_options: Option<ConfigOptionsFn>,
    surface_init: Option<SurfaceInitFn>,
}

/// Builder for registering one or more Dioxus widget kinds on a [`DioxusWidgetProducer`].
#[derive(Default)]
pub struct DioxusWidgetProducerBuilder {
    widgets: Vec<RegisteredWidget>,
    pending_config_options: Vec<(String, ConfigOptionsFn)>,
    pending_surface_inits: Vec<(String, SurfaceInitFn)>,
    default_surface_init: Option<SurfaceInitFn>,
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
        self.default_surface_init = Some(Arc::new(init));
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
        let kind = kind.into();
        self.widgets.retain(|w| w.kind != kind);
        self.widgets.push(RegisteredWidget {
            kind,
            root,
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
        init: impl Fn(&mut DioxusSurface) + Send + Sync + 'static,
    ) -> Self {
        self.pending_surface_inits
            .push((kind.to_owned(), Arc::new(init)));
        self
    }

    /// Finalizes the immutable, thread-safe [`DioxusWidgetProducer`].
    ///
    /// # Panics
    /// Panics if any `with_config_options` or `with_widget_surface_init` call named an unregistered
    /// widget `kind`.
    pub fn build(mut self) -> DioxusWidgetProducer {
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
        DioxusWidgetProducer {
            widgets: self.widgets.into_boxed_slice(),
            default_surface_init: self.default_surface_init,
        }
    }
}

/// Thread-safe (`Send + Sync`) Dioxus [`WidgetProducer`] spawning scoped
/// [`DioxusWidgetBatchSession`]s on the caller's thread.
pub struct DioxusWidgetProducer {
    widgets: Box<[RegisteredWidget]>,
    default_surface_init: Option<SurfaceInitFn>,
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

    fn lookup(&self, kind: &str) -> Result<&RegisteredWidget, WidgetError> {
        let idx = self
            .widgets
            .binary_search_by(|w| w.kind.as_str().cmp(kind))
            .map_err(|_| WidgetError::UnknownKind(kind.to_owned()))?;
        Ok(&self.widgets[idx])
    }
}

impl WidgetProducer for DioxusWidgetProducer {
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
        let init = entry
            .surface_init
            .as_deref()
            .or(self.default_surface_init.as_deref());
        Ok(Box::new(DioxusWidgetBatchSession::new(
            entry.root, kind, family, config, init,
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
