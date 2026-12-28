//! Toast data types, options builder, and pure deterministic [`ToastQueue`] state machine.

use nativeview_primitives::toast as prim_toast;
use nativeview_reactive::Callback;

/// Visual severity for a toast item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToastVariant {
    /// Neutral informational toast.
    #[default]
    Info,
    /// Positive completion confirmation toast.
    Success,
    /// Caution / warning toast.
    Warning,
    /// Error / failure alert toast (defaults to [`ToastLive::Assertive`]).
    Danger,
    /// In-progress asynchronous operation toast (defaults to sticky `duration_ms: None`).
    Loading,
}

nativeview_abi::impl_variant_cases!(ToastVariant => Info, Success, Warning, Danger, Loading);

/// Visual material surface for a toast item (especially [`super::super::island_toast::IslandToastViewport`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToastSurface {
    /// Automatically chooses obsidian pill on Dynamic Island / notch or honors `ChromeMaterial`.
    #[default]
    Auto,
    /// Solid high-contrast opaque surface.
    Opaque,
    /// Translucent Liquid Glass (`nv.glass`) material.
    Glass,
}

/// Presentation layout used by [`super::ToastProvider`] when `render_viewport` is `true`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToastPresentation {
    /// Traditional corner stack ([`super::ToastViewport`]).
    #[default]
    Corner,
    /// Cutout-anchored spring-morphing capsule ([`super::super::island_toast::IslandToastViewport`]).
    Island,
    /// Uses [`super::super::island_toast::IslandToastViewport`] on hardware cutouts/compact viewports,
    /// else [`super::ToastViewport`].
    Adaptive,
}

/// Optional interactive button (`action` or `cancel`) attached to a toast notification.
#[derive(Clone)]
pub struct ToastAction {
    /// Short button label (e.g. `"Undo"`, `"Retry"`, `"Cancel"`).
    pub label: String,
    /// Callback invoked when the user presses the button.
    pub on_action: Callback<()>,
    /// Whether pressing the button also dismisses the toast (default `true`).
    pub dismiss_on_press: bool,
}

impl ToastAction {
    /// Creates an action button that dismisses the toast when pressed.
    pub fn new(label: impl Into<String>, on_action: impl Into<Callback<()>>) -> Self {
        Self {
            label: label.into(),
            on_action: on_action.into(),
            dismiss_on_press: true,
        }
    }

    /// Controls whether pressing the button dismisses the toast.
    pub fn with_dismiss_on_press(mut self, dismiss: bool) -> Self {
        self.dismiss_on_press = dismiss;
        self
    }
}

impl std::fmt::Debug for ToastAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToastAction")
            .field("label", &self.label)
            .field("dismiss_on_press", &self.dismiss_on_press)
            .finish()
    }
}

impl PartialEq for ToastAction {
    fn eq(&self, other: &Self) -> bool {
        self.label == other.label
            && self.dismiss_on_press == other.dismiss_on_press
            && self.on_action == other.on_action
    }
}

impl Eq for ToastAction {}

/// Styled metadata carried by each [`ToastItem`] in [`ToastQueue`].
#[derive(Clone, PartialEq, Eq, Default)]
pub struct ToastMeta {
    /// Visual severity variant.
    pub variant: ToastVariant,
    /// Visual surface material (`Auto`, `Opaque`, `Glass`).
    pub surface: ToastSurface,
    /// Optional primary interactive action button (`"Undo"`, `"Retry"`, etc.).
    pub action: Option<ToastAction>,
    /// Optional secondary cancel/dismiss action button (`"Cancel"`, `"Ignore"`, etc.).
    pub cancel: Option<ToastAction>,
    /// Optional lifecycle callback invoked once whenever this record leaves the queue (expiry,
    /// dismiss, swipe, eviction, keyed replacement, or clear).
    pub on_remove: Option<Callback<()>>,
}

impl std::fmt::Debug for ToastMeta {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToastMeta")
            .field("variant", &self.variant)
            .field("surface", &self.surface)
            .field("action", &self.action)
            .field("cancel", &self.cancel)
            .field("has_on_remove", &self.on_remove.is_some())
            .finish()
    }
}

/// ARIA live region politeness level (`nativeview_primitives::toast::ToastPriority`).
pub type ToastLive = prim_toast::ToastPriority;

/// Active toast entry stored in [`ToastQueue`] (`nativeview_primitives::toast::ToastRecord`).
pub type ToastItem = prim_toast::ToastRecord<ToastMeta>;

pub(super) type ToastParts = (
    Option<String>,
    String,
    Option<String>,
    ToastLive,
    Option<u64>,
    ToastMeta,
);

/// Options used to enqueue or update a toast notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastOptions {
    /// Optional string key for deduplication and in-place updates (`loading` -> `success`/`error`).
    pub key: Option<String>,
    /// Primary toast headline.
    pub title: String,
    /// Optional supporting description text.
    pub description: Option<String>,
    /// Visual severity variant.
    pub variant: ToastVariant,
    /// Visual surface material (`Auto`, `Opaque`, `Glass`).
    pub surface: ToastSurface,
    /// Optional primary interactive action button (`"Undo"`, `"Retry"`, etc.).
    pub action: Option<ToastAction>,
    /// Optional secondary cancel button (`"Cancel"`, `"Keep"`, etc.).
    pub cancel: Option<ToastAction>,
    /// Optional lifecycle hook invoked once when this toast record is removed or replaced.
    pub on_remove: Option<Callback<()>>,
    /// Optional explicit ARIA live politeness override.
    pub live: Option<ToastLive>,
    /// Auto-dismiss duration in milliseconds (`None` = sticky until dismissed).
    pub duration_ms: Option<u64>,
}

impl ToastOptions {
    /// Creates an informational toast with a default 4-second auto-dismiss timer.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            key: None,
            title: title.into(),
            description: None,
            variant: ToastVariant::Info,
            surface: ToastSurface::Auto,
            action: None,
            cancel: None,
            on_remove: None,
            live: None,
            duration_ms: Some(prim_toast::DEFAULT_TOAST_DURATION_MS),
        }
    }
    /// Creates a sticky loading toast (`ToastVariant::Loading`, `duration_ms: None`).
    pub fn loading(title: impl Into<String>) -> Self {
        Self::new(title)
            .with_variant(ToastVariant::Loading)
            .with_duration_ms(None)
    }
    /// Assigns a string key for deduplication and in-place updates.
    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        let k = key.into();
        self.key = (!k.is_empty()).then_some(k);
        self
    }
    /// Attaches a secondary description string.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }
    /// Sets the visual [`ToastVariant`].
    pub fn with_variant(mut self, variant: ToastVariant) -> Self {
        self.variant = variant;
        self
    }
    /// Sets the visual [`ToastSurface`] (`Auto`, `Opaque`, or `Glass`).
    pub fn with_surface(mut self, surface: ToastSurface) -> Self {
        self.surface = surface;
        self
    }
    /// Enables translucent Liquid Glass (`nv.glass`) material for this toast.
    pub fn with_glass(mut self) -> Self {
        self.surface = ToastSurface::Glass;
        self
    }
    /// Attaches a primary interactive action button (dismisses on press).
    pub fn with_action(
        mut self,
        label: impl Into<String>,
        on_action: impl Into<Callback<()>>,
    ) -> Self {
        self.action = Some(ToastAction::new(label, on_action));
        self
    }
    /// Attaches a primary action button that keeps the toast open when pressed.
    pub fn with_action_keep_open(
        mut self,
        label: impl Into<String>,
        on_action: impl Into<Callback<()>>,
    ) -> Self {
        self.action = Some(ToastAction::new(label, on_action).with_dismiss_on_press(false));
        self
    }
    /// Attaches a secondary cancel button paired with `action` (dismisses on press).
    pub fn with_cancel(
        mut self,
        label: impl Into<String>,
        on_cancel: impl Into<Callback<()>>,
    ) -> Self {
        self.cancel = Some(ToastAction::new(label, on_cancel));
        self
    }
    /// Attaches a secondary cancel button that dismisses the toast.
    pub fn with_cancel_dismiss(self, label: impl Into<String>) -> Self {
        self.with_cancel(label, |()| {})
    }
    /// Attaches a callback invoked once when this toast leaves the queue on any path.
    pub fn with_on_remove(mut self, on_remove: impl Into<Callback<()>>) -> Self {
        self.on_remove = Some(on_remove.into());
        self
    }
    /// Overrides the ARIA live region politeness level.
    pub fn with_live(mut self, live: ToastLive) -> Self {
        self.live = Some(live);
        self
    }
    /// Sets the auto-dismiss duration in milliseconds (`None` for sticky).
    pub fn with_duration_ms(mut self, duration_ms: Option<u64>) -> Self {
        self.duration_ms = duration_ms;
        self
    }
    #[inline]
    fn resolved_priority(&self) -> ToastLive {
        self.live.unwrap_or(match self.variant {
            ToastVariant::Danger => ToastLive::Assertive,
            _ => ToastLive::Polite,
        })
    }
    #[inline]
    pub(super) fn into_parts(self) -> ToastParts {
        let p = self.resolved_priority();
        let meta = ToastMeta {
            variant: self.variant,
            surface: self.surface,
            action: self.action,
            cancel: self.cancel,
            on_remove: self.on_remove,
        };
        (
            self.key,
            self.title,
            self.description,
            p,
            self.duration_ms,
            meta,
        )
    }
}

/// Pure, deterministic toast queue state machine backed by [`nativeview_primitives::toast::ToastQueue`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToastQueue {
    inner: prim_toast::ToastQueue<ToastMeta>,
}

impl ToastQueue {
    /// Creates an empty toast queue retaining at most `max_visible` active items (clamped to `>= 1`).
    pub fn new(max_visible: usize) -> Self {
        Self {
            inner: prim_toast::ToastQueue::new(max_visible),
        }
    }
    /// Returns active toasts in insertion order.
    #[inline]
    pub fn items(&self) -> &[ToastItem] {
        self.inner.items()
    }
    /// Returns the number of active toasts.
    #[inline]
    pub fn len(&self) -> usize {
        self.inner.len()
    }
    /// Returns `true` when no toasts are active.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }
    /// Returns `true` when auto-dismiss timers are currently paused.
    #[inline]
    pub fn is_paused(&self) -> bool {
        self.inner.is_paused()
    }
    /// Pauses or resumes auto-dismiss timers.
    #[inline]
    pub fn set_paused(&mut self, paused: bool) {
        self.inner.set_paused(paused);
    }
    /// Looks up an active toast by string `key`.
    #[inline]
    pub fn find_by_key(&self, key: &str) -> Option<&ToastItem> {
        self.inner.find_by_key(key)
    }
    /// Enqueues (or updates in-place when `opts.key` matches an active toast) and returns its ID.
    pub fn push(&mut self, opts: ToastOptions) -> u64 {
        let (k, t, d, p, dur, m) = opts.into_parts();
        self.inner.push_keyed_record(k, t, d, p, dur, m)
    }
    /// Updates an active toast by numeric `id` in-place; returns `true` if found.
    pub fn update(&mut self, id: u64, opts: ToastOptions) -> bool {
        let (_, t, d, p, dur, m) = opts.into_parts();
        self.inner.update_record(id, t, d, p, dur, m)
    }
    /// Updates an active toast matching string `key` in-place; returns its ID if found.
    pub fn update_by_key(&mut self, key: &str, opts: ToastOptions) -> Option<u64> {
        let (_, t, d, p, dur, m) = opts.into_parts();
        self.inner.update_by_key(key, t, d, p, dur, m)
    }
    /// Dismisses a toast by ID, returning `true` if removed.
    #[inline]
    pub fn dismiss(&mut self, id: u64) -> bool {
        self.inner.dismiss(id)
    }
    /// Dismisses a toast by string `key`, returning `true` if removed.
    #[inline]
    pub fn dismiss_by_key(&mut self, key: &str) -> bool {
        self.inner.dismiss_by_key(key)
    }
    /// Removes all active toasts from the queue.
    #[inline]
    pub fn clear(&mut self) {
        self.inner.clear();
    }
    /// Advances elapsed time by `delta_ms` and removes expired toasts, returning dismissed IDs.
    #[inline]
    pub fn tick(&mut self, delta_ms: u64) -> Vec<u64> {
        self.inner.tick(delta_ms)
    }
}
