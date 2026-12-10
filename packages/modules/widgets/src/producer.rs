//! Framework-agnostic widget producer and scoped thread-confined batch session traits (`ADR-002`).

use std::fmt;
use std::sync::Arc;

use nativeview_abi::NvRuntimeStatus;
use nativeview_codec::NvCodec;
use nativeview_store::{NodeStore, WordEnum};

/// Cross-platform widget presentation family.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum, NvCodec)]
pub enum WidgetFamily {
    #[default]
    SystemSmall = 0,
    SystemMedium = 1,
    SystemLarge = 2,
    SystemExtraLarge = 3,
    AccessoryCircular = 4,
    AccessoryRectangular = 5,
    AccessoryInline = 6,
    LiveActivityLockScreen = 7,
    LiveActivityDynamicIslandCompactLeading = 8,
    LiveActivityDynamicIslandCompactTrailing = 9,
    LiveActivityDynamicIslandMinimal = 10,
    LiveActivityDynamicIslandExpandedLeading = 11,
    LiveActivityDynamicIslandExpandedTrailing = 12,
    LiveActivityDynamicIslandExpandedCenter = 13,
    LiveActivityDynamicIslandExpandedBottom = 14,
}

/// Borrowed input supplied to [`WidgetBatchSession::render_entry`] for one timeline entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WidgetEntryInput<'a> {
    pub kind: &'a str,
    pub family: WidgetFamily,
    pub config: &'a [u8],
    pub effective_epoch_s: i64,
    pub state_bytes: &'a [u8],
}

/// Schedule hint telling the OS host when to request the next timeline refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, NvCodec)]
pub enum WidgetReloadPolicy {
    /// Reload after the final entry in the returned timeline expires.
    #[default]
    AtEnd,
    /// Reload no earlier than the given UNIX epoch timestamp (seconds).
    AfterEpochS(i64),
    /// Do not automatically schedule a reload; wait for explicit `reload_timelines`.
    Never,
}

/// One scheduled timeline entry returned by [`WidgetProducer::get_timeline`].
#[derive(Debug, Clone, PartialEq, NvCodec)]
pub struct WidgetTimelineEntry {
    pub effective_epoch_s: i64,
    pub relevance_score: f32,
    pub state_bytes: Vec<u8>,
}

/// Complete timeline metadata returned by [`WidgetProducer::get_timeline`].
#[derive(Debug, Clone, PartialEq, Default, NvCodec)]
pub struct WidgetTimelineMeta {
    pub entries: Vec<WidgetTimelineEntry>,
    pub reload_policy: WidgetReloadPolicy,
}

/// One selectable v1 entity option returned by `nv_widget_list_config_options`.
#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
pub struct WidgetConfigOption {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
}

/// Identifies which cross-platform widget budget was exceeded by a rendered scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BudgetKind {
    Depth,
    Nodes,
    SvgOpBytes,
}

/// Error returned by [`WidgetProducer`], [`WidgetBatchSession`], and `WidgetScenePublisher`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WidgetError {
    InvalidArg(String),
    UnknownKind(String),
    UnsupportedFamily(WidgetFamily),
    BudgetExceeded {
        kind: BudgetKind,
        actual: usize,
        limit: usize,
    },
    InlineRasterForbidden,
    Codec(String),
    Io(String),
    State(String),
    RuntimeNotInstalled,
    WrongThread,
    Custom(String),
}

impl WidgetError {
    /// Maps this error onto the shared C ABI [`NvRuntimeStatus`] code.
    #[inline]
    pub const fn to_runtime_status(&self) -> NvRuntimeStatus {
        match self {
            Self::InvalidArg(_)
            | Self::BudgetExceeded { .. }
            | Self::InlineRasterForbidden
            | Self::Codec(_) => NvRuntimeStatus::InvalidArg,
            Self::UnknownKind(_) => NvRuntimeStatus::NotFound,
            Self::UnsupportedFamily(_) => NvRuntimeStatus::Unsupported,
            Self::Io(_) => NvRuntimeStatus::Io,
            Self::WrongThread => NvRuntimeStatus::Busy,
            Self::State(_) | Self::RuntimeNotInstalled | Self::Custom(_) => NvRuntimeStatus::Error,
        }
    }
}

impl fmt::Display for WidgetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArg(msg) => write!(f, "invalid widget argument: {msg}"),
            Self::UnknownKind(kind) => write!(f, "unknown widget kind `{kind}`"),
            Self::UnsupportedFamily(family) => write!(f, "unsupported widget family {family:?}"),
            Self::BudgetExceeded {
                kind,
                actual,
                limit,
            } => write!(f, "widget budget {kind:?} exceeded: {actual} > {limit}"),
            Self::InlineRasterForbidden => {
                write!(
                    f,
                    "inline raw raster bitmaps are forbidden in widgets; reference pre-downsampled files/URIs"
                )
            }
            Self::Codec(msg) => write!(f, "widget codec error: {msg}"),
            Self::Io(msg) => write!(f, "widget I/O error: {msg}"),
            Self::State(msg) => write!(f, "widget state error: {msg}"),
            Self::RuntimeNotInstalled => write!(f, "WidgetRuntime is not installed"),
            Self::WrongThread => write!(f, "NvWidgetBatch used from non-owner thread"),
            Self::Custom(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for WidgetError {}

/// Thread-confined multi-entry rendering session (`!Send` implementations allowed).
///
/// Created inside `nv_widget_batch_begin` and dropped on the same thread in
/// `nv_widget_batch_end`. Reuse of internal `NodeStore` (and `ReactiveSurface` in
/// `nativeview-widgets-view`) amortizes setup across all entries in one timeline update.
pub trait WidgetBatchSession {
    /// Renders `input` into the session's internal `NodeStore` and returns a borrow valid until
    /// the next `render_entry` call or drop.
    fn render_entry(&mut self, input: &WidgetEntryInput<'_>) -> Result<&NodeStore, WidgetError>;

    /// Returns the most recently rendered `NodeStore`, if any.
    ///
    /// Used by `nv_widget_batch_resource_payload` between `batch_render` calls without
    /// introducing self-referential lifetimes or aliasing hazards.
    fn current_store(&self) -> Option<&NodeStore>;
}

/// Thread-safe application entry point producing widget timelines, scoped render batches, and
/// configuration options.
pub trait WidgetProducer: Send + Sync + 'static {
    /// Computes timeline entries and reload schedule for `(kind, family, config)`.
    fn get_timeline(
        &self,
        kind: &str,
        family: WidgetFamily,
        config: &[u8],
    ) -> Result<WidgetTimelineMeta, WidgetError>;

    /// Opens a thread-confined render batch on the calling thread.
    fn begin_batch(
        &self,
        kind: &str,
        family: WidgetFamily,
        config: &[u8],
    ) -> Result<Box<dyn WidgetBatchSession>, WidgetError>;

    /// Lists v1 configuration picker options for `kind` filtered by `query`.
    fn list_config_options(
        &self,
        _kind: &str,
        _query: &str,
    ) -> Result<Vec<WidgetConfigOption>, WidgetError> {
        Ok(Vec::new())
    }
}

/// Owned reactive entry state updated in-place across timeline batch entries to preserve buffer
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

    /// Returns `true` iff every field of `self` already matches `input`.
    #[inline]
    pub fn matches_input(&self, input: &WidgetEntryInput<'_>) -> bool {
        self.kind == input.kind
            && self.family == input.family
            && self.config == input.config
            && self.effective_epoch_s == input.effective_epoch_s
            && self.state_bytes == input.state_bytes
    }

    /// Updates all fields in-place from `input`, preserving allocated string/vec capacities.
    /// Returns `true` iff at least one field changed.
    #[inline]
    pub fn update_from_input(&mut self, input: &WidgetEntryInput<'_>) -> bool {
        let mut changed = false;
        if self.kind != input.kind {
            self.kind.clear();
            self.kind.push_str(input.kind);
            changed = true;
        }
        if self.family != input.family {
            self.family = input.family;
            changed = true;
        }
        if self.config != input.config {
            self.config.clear();
            self.config.extend_from_slice(input.config);
            changed = true;
        }
        if self.effective_epoch_s != input.effective_epoch_s {
            self.effective_epoch_s = input.effective_epoch_s;
            changed = true;
        }
        if self.state_bytes != input.state_bytes {
            self.state_bytes.clear();
            self.state_bytes.extend_from_slice(input.state_bytes);
            changed = true;
        }
        changed
    }

    /// Decodes `self.state_bytes` using canonical `nativeview-codec` (rejecting trailing bytes).
    pub fn decode_state<T: nativeview_codec::NvDecode>(
        &self,
    ) -> Result<T, nativeview_codec::CodecError> {
        decode_canonical(&self.state_bytes)
    }

    /// Decodes `self.config` using canonical `nativeview-codec` (rejecting trailing bytes).
    pub fn decode_config<T: nativeview_codec::NvDecode>(
        &self,
    ) -> Result<T, nativeview_codec::CodecError> {
        decode_canonical(&self.config)
    }
}

fn decode_canonical<T: nativeview_codec::NvDecode>(
    bytes: &[u8],
) -> Result<T, nativeview_codec::CodecError> {
    let mut reader = nativeview_codec::ByteReader::new(bytes);
    let value = T::decode(&mut reader)?;
    if reader.remaining() != 0 {
        return Err(nativeview_codec::CodecError::TrailingBytes(reader.remaining()));
    }
    Ok(value)
}

/// Shared type-erased timeline callback stored inside [`WidgetRegistry`].
pub type WidgetTimelineFn =
    Arc<dyn Fn(WidgetFamily, &[u8]) -> Result<WidgetTimelineMeta, WidgetError> + Send + Sync>;

/// Shared type-erased configuration picker option callback stored inside [`WidgetRegistry`].
pub type WidgetConfigOptionsFn =
    Arc<dyn Fn(&str) -> Result<Vec<WidgetConfigOption>, WidgetError> + Send + Sync>;

/// Shared type-erased per-surface initializer hook stored inside [`WidgetRegistry`].
pub type WidgetSurfaceInitFn<S> = Arc<dyn Fn(&mut S) + Send + Sync>;

/// One registered widget entry stored inside [`WidgetRegistry`].
pub struct RegisteredWidgetEntry<R, S> {
    pub kind: String,
    pub root: R,
    pub timeline: WidgetTimelineFn,
    pub config_options: Option<WidgetConfigOptionsFn>,
    pub surface_init: Option<WidgetSurfaceInitFn<S>>,
}

/// Shared builder for immutable sorted-slice [`WidgetRegistry`]s used by UI-framework
/// [`WidgetProducer`] implementations (`nativeview-widgets-view`).
pub struct WidgetRegistryBuilder<R, S> {
    widgets: Vec<RegisteredWidgetEntry<R, S>>,
    pending_config_options: Vec<(String, WidgetConfigOptionsFn)>,
    pending_surface_inits: Vec<(String, WidgetSurfaceInitFn<S>)>,
    default_surface_init: Option<WidgetSurfaceInitFn<S>>,
}

impl<R, S> Default for WidgetRegistryBuilder<R, S> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<R, S> WidgetRegistryBuilder<R, S> {
    /// Creates an empty registry builder.
    #[inline]
    pub fn new() -> Self {
        Self {
            widgets: Vec::new(),
            pending_config_options: Vec::new(),
            pending_surface_inits: Vec::new(),
            default_surface_init: None,
        }
    }

    /// Installs a default surface initializer run before entry 0 on every kind without an override.
    pub fn with_surface_init(
        mut self,
        init: impl Fn(&mut S) + Send + Sync + 'static,
    ) -> Self {
        self.default_surface_init = Some(Arc::new(init));
        self
    }

    /// Registers a widget `kind` with root factory `root` and `timeline` provider.
    pub fn register(
        mut self,
        kind: impl Into<String>,
        root: R,
        timeline: impl Fn(WidgetFamily, &[u8]) -> Result<WidgetTimelineMeta, WidgetError>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        let kind = kind.into();
        self.widgets.retain(|w| w.kind != kind);
        self.widgets.push(RegisteredWidgetEntry {
            kind,
            root,
            timeline: Arc::new(timeline),
            config_options: None,
            surface_init: None,
        });
        self
    }

    /// Attaches a configuration picker option provider to the registered widget `kind`.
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
    pub fn with_widget_surface_init(
        mut self,
        kind: &str,
        init: impl Fn(&mut S) + Send + Sync + 'static,
    ) -> Self {
        self.pending_surface_inits
            .push((kind.to_owned(), Arc::new(init)));
        self
    }

    /// Finalizes the sorted, immutable [`WidgetRegistry`].
    ///
    /// # Panics
    /// Panics if any `with_config_options` or `with_widget_surface_init` call named an unregistered
    /// widget `kind`.
    pub fn build(mut self) -> WidgetRegistry<R, S> {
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
        WidgetRegistry {
            widgets: self.widgets.into_boxed_slice(),
            default_surface_init: self.default_surface_init,
        }
    }
}

/// Immutable sorted-slice widget registry shared across UI-framework [`WidgetProducer`] crates.
pub struct WidgetRegistry<R, S> {
    widgets: Box<[RegisteredWidgetEntry<R, S>]>,
    default_surface_init: Option<WidgetSurfaceInitFn<S>>,
}

impl<R, S> WidgetRegistry<R, S> {
    /// Looks up a registered widget entry by `kind` via binary search.
    pub fn lookup(&self, kind: &str) -> Result<&RegisteredWidgetEntry<R, S>, WidgetError> {
        let idx = self
            .widgets
            .binary_search_by(|w| w.kind.as_str().cmp(kind))
            .map_err(|_| WidgetError::UnknownKind(kind.to_owned()))?;
        Ok(&self.widgets[idx])
    }

    /// Resolves `kind`'s timeline metadata via its registered timeline callback.
    pub fn get_timeline(
        &self,
        kind: &str,
        family: WidgetFamily,
        config: &[u8],
    ) -> Result<WidgetTimelineMeta, WidgetError> {
        let entry = self.lookup(kind)?;
        (entry.timeline)(family, config)
    }

    /// Resolves `kind`'s configuration picker options via its optional callback.
    pub fn list_config_options(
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

    /// Returns the effective surface initializer hook for `entry` (per-kind override or default).
    #[inline]
    pub fn surface_init_for<'a>(
        &'a self,
        entry: &'a RegisteredWidgetEntry<R, S>,
    ) -> Option<&'a (dyn Fn(&mut S) + Send + Sync)> {
        entry
            .surface_init
            .as_deref()
            .or(self.default_surface_init.as_deref())
    }
}
