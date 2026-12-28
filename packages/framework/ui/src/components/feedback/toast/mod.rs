//! Accessible toast notification queue (`ToastProvider`, `use_toast`, `ToastController`,
//! `ToastViewport`, `UndoToastBridge`) composed directly over [`nativeview_primitives::toast`]
//! (`OverlayLayer::Toast`, hoisted above `OverlayLayer::Modal`).

mod queue;
mod undo;
mod viewport;

pub use queue::{
    ToastAction, ToastItem, ToastLive, ToastMeta, ToastOptions, ToastPresentation, ToastQueue,
    ToastSurface, ToastVariant,
};
pub use undo::{
    DEFAULT_UNDO_TOAST_DURATION_MS, UndoToastBridge, UndoToastConfig, UndoToastHandle,
    UndoToastState,
};
pub use viewport::ToastViewport;

use std::future::Future;

use nativeview_interop::traits::{HostToolkit, SizeClass, use_trait};
use nativeview_primitives::toast as prim_toast;
use nativeview_reactive::{
    ScopeId, Signal, StoredValue, Task, create_effect, current_scope_id, on_cleanup,
    provide_context, spawn_in_scope, try_use_context, untrack,
};
use nativeview_view::{AnyView, OptTextProp, Prop, Show, View, component};

use super::island_toast::IslandToastViewport;
use crate::components::layout::safe_area::use_display_cutout;

#[inline]
fn notify_removed_one(record: ToastItem) {
    if let Some(cb) = record.meta.on_remove {
        let _ = cb.try_call(());
    }
}

#[inline]
fn notify_removed(records: Vec<ToastItem>) {
    for record in records {
        notify_removed_one(record);
    }
}

/// Imperative handle returned by [`use_toast()`] to push, upsert by string key, update in-place,
/// bind async promises, dismiss, pause, and tick notifications.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ToastController {
    inner: prim_toast::ToastController<ToastMeta>,
    scope_id: ScopeId,
    viewport_paused: Signal<bool>,
    drag_tokens: StoredValue<Vec<(u64, u64)>>,
}

impl ToastController {
    fn new_in_current_scope(max_visible: usize) -> Self {
        Self {
            inner: prim_toast::ToastController::new(max_visible),
            scope_id: current_scope_id(),
            viewport_paused: Signal::new(false),
            drag_tokens: StoredValue::new(Vec::new()),
        }
    }

    /// Returns the owning [`ToastProvider`]'s [`ScopeId`] so caller bridges (e.g.
    /// [`UndoToastBridge`]) can bind callbacks to the provider's lifetime rather than a transient
    /// list row that unmounts immediately.
    #[inline]
    pub const fn scope_id(&self) -> ScopeId {
        self.scope_id
    }

    /// Returns `true` while the owning [`ToastProvider`] reactive storage is still alive.
    #[inline]
    pub fn is_alive(&self) -> bool {
        self.inner.is_alive()
    }

    /// Fallibly probes the owning [`ToastProvider`] storage (`Ok(())`, `Disposed`,
    /// `WrongRuntime`, or `NoCurrentRuntime`) without panicking across runtimes.
    #[inline]
    pub(crate) fn storage_status(&self) -> Result<(), nativeview_reactive::ReactiveError> {
        self.inner.storage_status()
    }

    #[inline]
    fn sync_effective_pause(&self) {
        if !self.inner.is_alive() {
            return;
        }
        let vp = untrack(|| self.viewport_paused.try_peek().unwrap_or(false));
        let drag = untrack(|| {
            self.drag_tokens
                .try_with(|v| !v.is_empty())
                .unwrap_or(false)
        });
        self.inner.set_paused(vp || drag);
    }

    /// Enqueues or updates a toast and returns `(id, revision)` (invoking `on_remove` for any
    /// replaced or evicted records).
    pub fn push_with_revision(&self, opts: ToastOptions) -> (u64, u64) {
        let (key, title, description, priority, duration_ms, meta) = opts.into_parts();
        let (id, rev, removed) = self.inner.push_keyed_with_meta_removed(
            key,
            title,
            description,
            priority,
            duration_ms,
            meta,
        );
        notify_removed(removed);
        (id, rev)
    }

    /// Enqueues a toast with full [`ToastOptions`] (updating in-place if `opts.key` already exists).
    pub fn push(&self, opts: ToastOptions) -> u64 {
        self.push_with_revision(opts).0
    }

    /// Convenience alias for `push(opts.with_key(key))`.
    pub fn push_keyed(&self, key: impl Into<String>, opts: ToastOptions) -> u64 {
        self.push(opts.with_key(key))
    }

    fn update_checked(&self, id: u64, expected_rev: Option<u64>, opts: ToastOptions) -> bool {
        let (_, t, d, p, dur, m) = opts.into_parts();
        if let Some((_, prev)) =
            self.inner
                .update_with_meta_checked(id, expected_rev, t, d, p, dur, m)
        {
            notify_removed_one(prev);
            true
        } else {
            false
        }
    }

    /// Updates an active toast by numeric `id` in-place (resetting its auto-dismiss timer).
    pub fn update(&self, id: u64, opts: ToastOptions) -> bool {
        self.update_checked(id, None, opts)
    }

    /// Updates an active toast only if its `(id, expected_rev)` still matches the queue entry;
    /// returns `true` if updated (preventing stale async promises from overwriting newer toasts).
    pub fn update_if_revision(&self, id: u64, expected_rev: u64, opts: ToastOptions) -> bool {
        self.update_checked(id, Some(expected_rev), opts)
    }

    /// Updates an active toast matching string `key` in-place; returns its numeric ID if found.
    pub fn update_by_key(&self, key: &str, opts: ToastOptions) -> Option<u64> {
        let (_, t, d, p, dur, m) = opts.into_parts();
        let (id, _, prev) = self
            .inner
            .update_by_key_with_meta_checked(key, t, d, p, dur, m)?;
        notify_removed_one(prev);
        Some(id)
    }

    /// Enqueues an informational toast and returns its ID.
    pub fn info(&self, title: impl Into<String>) -> u64 {
        self.push(ToastOptions::new(title).with_variant(ToastVariant::Info))
    }
    /// Enqueues a success toast and returns its ID.
    pub fn success(&self, title: impl Into<String>) -> u64 {
        self.push(ToastOptions::new(title).with_variant(ToastVariant::Success))
    }
    /// Enqueues a warning toast and returns its ID.
    pub fn warning(&self, title: impl Into<String>) -> u64 {
        self.push(ToastOptions::new(title).with_variant(ToastVariant::Warning))
    }
    /// Enqueues a danger/error toast and returns its ID.
    pub fn danger(&self, title: impl Into<String>) -> u64 {
        self.push(ToastOptions::new(title).with_variant(ToastVariant::Danger))
    }
    /// Enqueues a sticky loading toast (`ToastVariant::Loading`, `duration_ms: None`).
    pub fn loading(&self, title: impl Into<String>) -> u64 {
        self.push(ToastOptions::loading(title))
    }
    /// Enqueues or updates a keyed sticky loading toast and returns its ID.
    pub fn loading_keyed(&self, key: impl Into<String>, title: impl Into<String>) -> u64 {
        self.push(ToastOptions::loading(title).with_key(key))
    }

    /// Tracks an async `Future<Output = Result<T, E>>` scoped to the owning [`ToastProvider`]:
    /// immediately shows a sticky `Loading` toast and updates it in-place when `fut` resolves
    /// (dropping stale completions if dismissed, evicted, or superseded by a newer keyed operation).
    pub fn promise<F, T, E>(
        &self,
        fut: F,
        loading: impl Into<String>,
        on_success: impl FnOnce(&T) -> ToastOptions + 'static,
        on_error: impl FnOnce(&E) -> ToastOptions + 'static,
    ) -> u64
    where
        F: Future<Output = Result<T, E>> + 'static,
    {
        self.promise_inner(None, fut, loading, on_success, on_error)
    }

    /// Keyed variant of [`Self::promise`]: deduplicates repeated triggers sharing `key` and guards
    /// settlement by operation revision so stale promises never overwrite newer runs.
    pub fn promise_keyed<F, T, E>(
        &self,
        key: impl Into<String>,
        fut: F,
        loading: impl Into<String>,
        on_success: impl FnOnce(&T) -> ToastOptions + 'static,
        on_error: impl FnOnce(&E) -> ToastOptions + 'static,
    ) -> u64
    where
        F: Future<Output = Result<T, E>> + 'static,
    {
        self.promise_inner(Some(key.into()), fut, loading, on_success, on_error)
    }

    fn promise_inner<F, T, E>(
        &self,
        key: Option<String>,
        fut: F,
        loading: impl Into<String>,
        on_success: impl FnOnce(&T) -> ToastOptions + 'static,
        on_error: impl FnOnce(&E) -> ToastOptions + 'static,
    ) -> u64
    where
        F: Future<Output = Result<T, E>> + 'static,
    {
        let mut init = ToastOptions::loading(loading);
        if let Some(ref k) = key {
            init = init.with_key(k.clone());
        }
        let (id, rev) = self.push_with_revision(init);
        let ctrl = *self;
        let _ = spawn_in_scope(self.scope_id, async move {
            let outcome = fut.await;
            if !ctrl.inner.is_alive() {
                return;
            }
            let settled = match &outcome {
                Ok(v) => on_success(v),
                Err(e) => on_error(e),
            };
            let _ = ctrl.update_if_revision(id, rev, settled);
        });
        id
    }

    /// Schedules `opts` to be pushed after `delay_ms` milliseconds on the provider's scope.
    pub fn push_after_ms(&self, delay_ms: u32, opts: ToastOptions) {
        let ctrl = *self;
        let _ = spawn_in_scope(self.scope_id, async move {
            nativeview_timer::sleep_ms(delay_ms).await;
            if ctrl.inner.is_alive() {
                let _ = ctrl.push(opts);
            }
        });
    }

    /// Dismisses the toast matching `id`, returning `true` if removed (and firing `on_remove`).
    pub fn dismiss(&self, id: u64) -> bool {
        self.inner
            .dismiss_record(id, None)
            .map(notify_removed_one)
            .is_some()
    }
    /// Dismisses the toast matching `(id, expected_rev)`, returning `true` if removed.
    pub fn dismiss_if_revision(&self, id: u64, expected_rev: u64) -> bool {
        self.inner
            .dismiss_record(id, Some(expected_rev))
            .map(notify_removed_one)
            .is_some()
    }
    /// Dismisses the toast matching string `key`, returning `true` if removed.
    pub fn dismiss_by_key(&self, key: &str) -> bool {
        self.inner
            .dismiss_by_key_record(key)
            .map(notify_removed_one)
            .is_some()
    }

    /// Returns the numeric ID of an active toast matching string `key`, if any.
    #[inline]
    pub fn find_id_by_key(&self, key: &str) -> Option<u64> {
        self.inner.find_id_by_key(key)
    }

    /// Dismisses all active toasts (invoking `on_remove` for each).
    pub fn clear(&self) {
        let removed = self.inner.clear_records();
        notify_removed(removed);
    }

    /// Advances toast auto-dismiss timers by `delta_ms` (gated by pause) and returns expired IDs
    /// (invoking `on_remove` for every expired toast).
    pub fn tick(&self, delta_ms: u64) -> Vec<u64> {
        let expired = self.inner.tick_records(delta_ms);
        let ids: Vec<u64> = expired.iter().map(|r| r.id).collect();
        notify_removed(expired);
        ids
    }

    /// Returns `true` when at least one active toast has a finite `duration_ms` (zero allocations).
    #[inline]
    pub fn has_timed_items(&self) -> bool {
        self.inner.has_timed_items()
    }
    /// Returns a snapshot of all currently active toasts.
    #[inline]
    pub fn items(&self) -> Vec<ToastItem> {
        self.inner.items()
    }
    /// Returns the number of currently active toasts.
    #[inline]
    pub fn len(&self) -> usize {
        self.inner.len()
    }
    /// Returns `true` when no toasts are currently active.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }
    /// Returns `true` while auto-dismiss timers are paused.
    #[inline]
    pub fn is_paused(&self) -> bool {
        self.inner.is_paused()
    }

    /// Sets viewport hover/focus pause independently of swipe drag pause.
    #[inline]
    pub fn set_viewport_paused(&self, paused: bool) {
        let _ = self.viewport_paused.try_set(paused);
        self.sync_effective_pause();
    }

    /// Begins swipe-drag pause scoped to one specific toast `(id, rev)` so unmounting or removing
    /// a different toast never clears pause while another row is being swiped.
    #[inline]
    pub fn begin_drag_pause(&self, id: u64, rev: u64) {
        let _ = self.drag_tokens.try_write(|v| {
            if !v.contains(&(id, rev)) {
                v.push((id, rev));
            }
        });
        self.sync_effective_pause();
    }

    /// Releases the swipe-drag pause owned by `(id, rev)` (preserving any other active drag or
    /// viewport hover/focus pause).
    #[inline]
    pub fn end_drag_pause(&self, id: u64, rev: u64) {
        let _ = self
            .drag_tokens
            .try_write(|v| v.retain(|tok| *tok != (id, rev)));
        self.sync_effective_pause();
    }

    /// Releases all swipe-drag pause tokens (used on viewport teardown).
    #[inline]
    pub fn clear_drag_pauses(&self) {
        let _ = self.drag_tokens.try_write(Vec::clear);
        self.sync_effective_pause();
    }

    /// Sets swipe-drag pause independently of viewport hover/focus pause so releasing a swipe
    /// preserves an active hover or focus pause.
    #[inline]
    pub fn set_drag_paused(&self, paused: bool) {
        if paused {
            self.begin_drag_pause(0, 0);
        } else {
            self.end_drag_pause(0, 0);
        }
    }

    /// Pauses or resumes auto-dismiss timers directly.
    #[inline]
    pub fn set_paused(&self, paused: bool) {
        let _ = self.viewport_paused.try_set(paused);
        if !paused {
            let _ = self.drag_tokens.try_write(Vec::clear);
        }
        self.inner.set_paused(paused);
    }
}

/// Provides a [`ToastController`] context and optionally renders [`ToastViewport`] or
/// [`IslandToastViewport`] (selected via `presentation`).
#[component]
pub fn ToastProvider(
    #[prop(default = 5)] max_visible: usize,
    #[prop(default = true)] render_viewport: bool,
    #[prop(default)] presentation: Prop<ToastPresentation>,
    #[prop(default = true)] auto_dismiss: bool,
    #[prop(default)] test_id: OptTextProp,
    children: AnyView,
) -> impl View {
    let ctrl = ToastController::new_in_current_scope(max_visible);
    provide_context(ctrl);
    let pres_copy = presentation.into_copy();

    if auto_dismiss {
        let timer_task = StoredValue::new(Option::<Task>::None);
        on_cleanup(move || {
            if let Some(t) = timer_task.try_write(Option::take).ok().flatten() {
                t.cancel();
            }
        });
        create_effect(move || {
            let is_live = use_trait::<HostToolkit>() != HostToolkit::Headless;
            let active_timer = is_live && ctrl.has_timed_items() && !ctrl.is_paused();
            if !active_timer {
                if let Some(t) = timer_task.try_write(Option::take).ok().flatten() {
                    t.cancel();
                }
                return;
            }
            if timer_task.try_with(|t| t.is_some()).unwrap_or(false) {
                return;
            }
            let task = nativeview_reactive::spawn(async move {
                loop {
                    nativeview_timer::sleep_ms(100).await;
                    if !ctrl.inner.is_alive() {
                        break;
                    }
                    if untrack(|| ctrl.is_paused() || !ctrl.has_timed_items()) {
                        break;
                    }
                    let _ = ctrl.tick(100);
                    if untrack(|| !ctrl.has_timed_items()) {
                        break;
                    }
                }
                let _ = timer_task.try_write(|slot| slot.take());
            });
            let _ = timer_task.try_write(|slot| *slot = task);
        });
    }

    let viewport = if render_viewport {
        let tid_init = untrack(|| test_id.get()).map(std::borrow::Cow::into_owned);
        let tid_island = tid_init.clone();
        let use_island = move || match pres_copy.get() {
            ToastPresentation::Corner => false,
            ToastPresentation::Island => true,
            ToastPresentation::Adaptive => {
                use_display_cutout().has_cutout()
                    || matches!(use_trait::<SizeClass>(), SizeClass::Compact)
            }
        };
        Some((
            Show::new(
                move || !use_island(),
                move || {
                    let mut b = ToastViewport::builder();
                    if let Some(t) = tid_init.clone() {
                        b = b.test_id(t);
                    }
                    b.build()
                },
            ),
            Show::new(use_island, move || {
                let mut b = IslandToastViewport::builder();
                if let Some(t) = tid_island.clone() {
                    b = b.test_id(t);
                }
                b.build()
            }),
        ))
    } else {
        None
    };

    (children, viewport)
}

/// Returns the [`ToastController`] from the nearest [`ToastProvider`].
pub fn use_toast() -> ToastController {
    try_use_context::<ToastController>().unwrap_or_else(|| ToastController::new_in_current_scope(5))
}
