//! Cross-platform [`LazyView`] and [`LazyCache`] for asynchronous and code-split views.
//!
//! [`LazyView`] mounts an optional fallback (or suspends an enclosing [`crate::SuspenseBoundary`]
//! via [`nativeview_reactive::SuspenseContext`]) while an async loader or [`SplitChunk`] resolves,
//! then transitions cleanly into the resolved [`AnyView`] (or optional error fallback /
//! [`crate::ErrorBoundary`]) inside a zero-wrapper [`crate::region::RegionId`].

use core::cell::RefCell;
use core::fmt::Display;
use core::future::Future;
use core::panic::Location;
use core::pin::Pin;
use std::rc::Rc;

use nativeview_reactive::{
    ChildPlace, create_child_scope_at, create_effect_with_payload_in_scope, current_scope_id,
    in_scope, spawn_in_scope, throw_ui_error, try_use_context, untrack, ScopeId, SuspendGuard,
    SuspenseContext, Trigger,
};

use crate::context::{with_mount_cx, ChildTarget, MountCx};
use crate::control::split::SplitChunk;
use crate::view::{AnyView, ChildrenFn, View};

type LazyViewFuture = Pin<Box<dyn Future<Output = Result<AnyView, String>> + 'static>>;
type LazyChildrenFuture = Pin<Box<dyn Future<Output = Result<ChildrenFn, String>> + 'static>>;
type FallbackFn = Box<dyn Fn() -> AnyView>;
type ErrorFallbackFn = Box<dyn Fn(&str) -> AnyView>;

enum LazySource {
    Sync(Box<dyn FnOnce() -> AnyView>),
    Async(Box<dyn FnOnce() -> LazyViewFuture>),
    Cached(LazyCache),
}

enum LazyState {
    Pending,
    Ready(Option<AnyView>),
    Error(String),
}

// ===========================================================================
// LazyCache — Reusable Cached Async View Factory Across Remounts
// ===========================================================================

enum CacheState {
    Unloaded,
    Loading(Vec<Rc<RefCell<Option<Trigger>>>>),
    Loaded(ChildrenFn),
    Failed(String),
}

struct LazyCacheInner {
    loader: Option<Box<dyn FnOnce() -> LazyChildrenFuture>>,
    state: CacheState,
}

/// Cloneable cache for an asynchronous repeatable view factory ([`ChildrenFn`]).
///
/// Guarantees the underlying async loader executes **at most once** across concurrent mounts and
/// subsequent remounts (such as tab or route switches). Once loaded, every subsequent
/// [`LazyView::from_cached`] mount renders synchronously on Frame 0 without flashing a fallback.
#[derive(Clone)]
pub struct LazyCache {
    inner: Rc<RefCell<LazyCacheInner>>,
}

impl LazyCache {
    /// Creates a [`LazyCache`] from an infallible async loader producing a repeatable view factory.
    pub fn new<F, Fut, VF, V>(loader: F) -> Self
    where
        F: FnOnce() -> Fut + 'static,
        Fut: Future<Output = VF> + 'static,
        VF: Fn() -> V + 'static,
        V: View + 'static,
    {
        Self::try_new(move || {
            let fut = loader();
            async move { Ok::<VF, String>(fut.await) }
        })
    }

    /// Creates a [`LazyCache`] from a fallible async loader producing `Result<VF, E>`.
    pub fn try_new<F, Fut, VF, V, E>(loader: F) -> Self
    where
        F: FnOnce() -> Fut + 'static,
        Fut: Future<Output = Result<VF, E>> + 'static,
        VF: Fn() -> V + 'static,
        V: View + 'static,
        E: Display + 'static,
    {
        let boxed: Box<dyn FnOnce() -> LazyChildrenFuture> = Box::new(move || {
            let fut = loader();
            Box::pin(async move {
                fut.await
                    .map(ChildrenFn::new)
                    .map_err(|err| err.to_string())
            })
        });
        Self {
            inner: Rc::new(RefCell::new(LazyCacheInner {
                loader: Some(boxed),
                state: CacheState::Unloaded,
            })),
        }
    }

    /// Returns `true` if the cached view factory has finished loading successfully.
    #[inline]
    #[must_use]
    pub fn is_loaded(&self) -> bool {
        matches!(self.inner.borrow().state, CacheState::Loaded(_))
    }

    /// Returns a cloned [`ChildrenFn`] if already loaded.
    #[inline]
    #[must_use]
    pub fn loaded_children(&self) -> Option<ChildrenFn> {
        match &self.inner.borrow().state {
            CacheState::Loaded(c) => Some(c.clone()),
            _ => None,
        }
    }

    /// Returns a cloned error string if the cached loader failed.
    #[inline]
    #[must_use]
    pub fn error_message(&self) -> Option<String> {
        match &self.inner.borrow().state {
            CacheState::Failed(msg) => Some(msg.clone()),
            _ => None,
        }
    }

    /// Subscribes `trigger` to cache completion and starts the loader if not yet started.
    fn subscribe_and_start(&self, owner_scope: ScopeId, trigger: Trigger) -> Option<Result<ChildrenFn, String>> {
        let mut inner = self.inner.borrow_mut();
        match &mut inner.state {
            CacheState::Loaded(children) => Some(Ok(children.clone())),
            CacheState::Failed(msg) => Some(Err(msg.clone())),
            CacheState::Loading(waiters) => {
                waiters.push(Rc::new(RefCell::new(Some(trigger))));
                None
            }
            CacheState::Unloaded => {
                let Some(loader) = inner.loader.take() else {
                    return Some(Err("lazy cache loader already consumed".to_string()));
                };
                inner.state = CacheState::Loading(vec![Rc::new(RefCell::new(Some(trigger)))]);
                drop(inner);

                let shared = Rc::clone(&self.inner);
                let fut = loader();
                let _ = owner_scope;
                // Spawn on the root scope so disposing one subscriber's branch (e.g. a tab
                // switch) never strands other subscribers or future remounts in `Loading`.
                spawn_in_scope(ScopeId::ROOT, async move {
                    let result = fut.await;
                    let waiters = {
                        let mut st = shared.borrow_mut();
                        let prev = core::mem::replace(
                            &mut st.state,
                            match result {
                                Ok(children) => CacheState::Loaded(children),
                                Err(msg) => CacheState::Failed(msg),
                            },
                        );
                        match prev {
                            CacheState::Loading(w) => w,
                            _ => Vec::new(),
                        }
                    };
                    for slot in waiters {
                        if let Some(trig) = slot.borrow_mut().take() {
                            trig.notify();
                        }
                    }
                });
                None
            }
        }
    }
}

// ===========================================================================
// LazyView
// ===========================================================================

/// Cross-platform lazy / code-split view combinator.
///
/// Renders an optional local `fallback` (or suspends an enclosing [`crate::SuspenseBoundary`]
/// when no local fallback is configured) while an async loader resolves, then mounts the
/// resulting [`AnyView`] into a zero-wrapper [`crate::region::RegionId`].
///
/// On native targets (`not(target_arch = "wasm32")`), [`LazyView::from_split`] and
/// [`LazyView::sync`] resolve synchronously on Frame 0 with zero async overhead.
pub struct LazyView {
    source: LazySource,
    fallback: Option<FallbackFn>,
    error_fallback: Option<ErrorFallbackFn>,
    suspend_enclosing: Option<bool>,
    place: &'static Location<'static>,
}

impl LazyView {
    /// Creates a [`LazyView`] from an infallible async loader producing any [`View`].
    #[track_caller]
    pub fn new<F, Fut, V>(loader: F) -> Self
    where
        F: FnOnce() -> Fut + 'static,
        Fut: Future<Output = V> + 'static,
        V: View + 'static,
    {
        Self::try_new(move || {
            let fut = loader();
            async move { Ok::<V, String>(fut.await) }
        })
    }

    /// Creates a [`LazyView`] from a fallible async loader producing `Result<V, E>`.
    #[track_caller]
    pub fn try_new<F, Fut, V, E>(loader: F) -> Self
    where
        F: FnOnce() -> Fut + 'static,
        Fut: Future<Output = Result<V, E>> + 'static,
        V: View + 'static,
        E: Display + 'static,
    {
        Self {
            source: LazySource::Async(Box::new(move || {
                let fut = loader();
                Box::pin(async move {
                    fut.await
                        .map(AnyView::new)
                        .map_err(|err| err.to_string())
                })
            })),
            fallback: None,
            error_fallback: None,
            suspend_enclosing: None,
            place: Location::caller(),
        }
    }

    /// Creates a [`LazyView`] with an infallible async loader and a local loading `fallback`.
    #[track_caller]
    #[inline]
    pub fn with_fallback<F, Fut, V, FB, FV>(loader: F, fallback: FB) -> Self
    where
        F: FnOnce() -> Fut + 'static,
        Fut: Future<Output = V> + 'static,
        V: View + 'static,
        FB: Fn() -> FV + 'static,
        FV: View + 'static,
    {
        Self::new(loader).fallback(fallback)
    }

    /// Creates a [`LazyView`] with a fallible async loader and a local loading `fallback`.
    #[track_caller]
    #[inline]
    pub fn try_with_fallback<F, Fut, V, E, FB, FV>(loader: F, fallback: FB) -> Self
    where
        F: FnOnce() -> Fut + 'static,
        Fut: Future<Output = Result<V, E>> + 'static,
        V: View + 'static,
        E: Display + 'static,
        FB: Fn() -> FV + 'static,
        FV: View + 'static,
    {
        Self::try_new(loader).fallback(fallback)
    }

    /// Creates a synchronous [`LazyView`] that mounts `build()` immediately on Frame 0 with zero
    /// async overhead.
    #[track_caller]
    #[inline]
    pub fn sync<V: View + 'static>(build: impl FnOnce() -> V + 'static) -> Self {
        Self {
            source: LazySource::Sync(Box::new(move || AnyView::passed_on(build()))),
            fallback: None,
            error_fallback: None,
            suspend_enclosing: None,
            place: Location::caller(),
        }
    }

    /// Wraps a [`SplitChunk`] into a [`LazyView`] (synchronous on native; async chunk load on `wasm32`).
    #[track_caller]
    #[inline]
    pub fn from_split(chunk: SplitChunk) -> Self {
        let mut view = chunk.into_lazy_view();
        view.place = Location::caller();
        view
    }

    /// Creates a [`LazyView`] backed by a reusable [`LazyCache`].
    #[track_caller]
    #[inline]
    pub fn from_cached(cache: LazyCache) -> Self {
        Self {
            source: LazySource::Cached(cache),
            fallback: None,
            error_fallback: None,
            suspend_enclosing: None,
            place: Location::caller(),
        }
    }

    /// Attaches a local fallback view rendered while the async loader is pending.
    #[inline]
    pub fn fallback<FV: View + 'static>(mut self, fallback: impl Fn() -> FV + 'static) -> Self {
        self.fallback = Some(Box::new(move || AnyView::passed_on(fallback())));
        self
    }

    /// Attaches a local error fallback view rendered if the loader returns `Err`.
    ///
    /// When omitted, loader errors are routed via [`throw_ui_error`] to the nearest enclosing
    /// [`crate::ErrorBoundary`].
    #[inline]
    pub fn error_fallback<EV: View + 'static>(
        mut self,
        error_fallback: impl Fn(&str) -> EV + 'static,
    ) -> Self {
        self.error_fallback = Some(Box::new(move |msg| AnyView::passed_on(error_fallback(msg))));
        self
    }

    /// Overrides the callsite location used to key this [`LazyView`]'s child scope.
    #[inline]
    pub(crate) fn with_place(mut self, place: &'static Location<'static>) -> Self {
        self.place = place;
        self
    }

    /// Explicitly enables or disables suspending an enclosing [`crate::SuspenseBoundary`] while
    /// loading.
    ///
    /// By default, [`LazyView`] suspends an enclosing [`crate::SuspenseBoundary`] whenever no
    /// local `.fallback(...)` is attached, and uses its own local fallback otherwise.
    #[inline]
    pub fn suspend(mut self, enabled: bool) -> Self {
        self.suspend_enclosing = Some(enabled);
        self
    }
}

impl View for LazyView {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        match self.source {
            LazySource::Sync(build) => {
                // Mirror the async `lazy_scope(place) -> ChildPlace(0)` hierarchy so sync/preloaded
                // `SplitChunk`s and `LazyView::sync` preserve distinct callsite scopes and match
                // unloaded-then-resolved scope `path_hash` identically.
                mount_in_lazy_place(self.place, cx, target, |cx, sub| (build)().mount(cx, sub));
            }
            LazySource::Cached(cache) => {
                if let Some(children) = cache.loaded_children() {
                    mount_in_lazy_place(self.place, cx, target, |cx, sub| {
                        children.call().mount(cx, sub);
                    });
                    return;
                }
                if let Some(err) = cache.error_message() {
                    mount_in_lazy_place(self.place, cx, target, |cx, sub| {
                        mount_error_outcome(err, self.error_fallback.as_deref(), cx, sub);
                    });
                    return;
                }
                mount_cached_async(
                    cache,
                    self.fallback,
                    self.error_fallback,
                    self.suspend_enclosing,
                    self.place,
                    cx,
                    target,
                );
            }
            LazySource::Async(loader) => {
                mount_oneshot_async(
                    loader,
                    self.fallback,
                    self.error_fallback,
                    self.suspend_enclosing,
                    self.place,
                    cx,
                    target,
                );
            }
        }
    }
}

/// Opens `lazy_scope` at the caller's `place` and reserves its single shared content
/// [`ChildPlace`] at one fixed internal callsite so cold-async, warm-cached, and synchronous
/// mounts all produce the exact same content-scope `path_hash`.
fn open_lazy_place(place: &'static Location<'static>) -> Option<(ScopeId, ChildPlace)> {
    let parent_scope = current_scope_id();
    let lazy_scope = create_child_scope_at(parent_scope, place)?;
    Some((lazy_scope, ChildPlace::reserve(lazy_scope)))
}

fn mount_in_lazy_place(
    place: &'static Location<'static>,
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
    f: impl FnOnce(&mut MountCx<'_>, &mut ChildTarget<'_>),
) {
    let Some((_, content_place)) = open_lazy_place(place) else {
        return;
    };
    let Some(content_scope) = content_place.create_scope() else {
        return;
    };
    in_scope(content_scope, || f(cx, target));
}

fn mount_error_outcome(
    err: String,
    error_fallback: Option<&dyn Fn(&str) -> AnyView>,
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
) {
    if let Some(ef) = error_fallback {
        ef(&err).mount(cx, target);
    } else {
        throw_ui_error(err);
    }
}

fn acquire_suspend_guard(
    has_local_fallback: bool,
    suspend_override: Option<bool>,
) -> Option<SuspendGuard> {
    let should_suspend = suspend_override.unwrap_or(!has_local_fallback);
    if !should_suspend {
        return None;
    }
    try_use_context::<SuspenseContext>().map(|ctx| ctx.suspend())
}

fn mount_oneshot_async(
    loader: Box<dyn FnOnce() -> LazyViewFuture>,
    fallback: Option<FallbackFn>,
    error_fallback: Option<ErrorFallbackFn>,
    suspend_enclosing: Option<bool>,
    place: &'static Location<'static>,
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
) {
    let parent = target.parent();
    let palette = target.token_palette();
    let group = target.push_group(cx);
    let Some((lazy_scope, place)) = open_lazy_place(place) else {
        return;
    };

    let suspend_guard = acquire_suspend_guard(fallback.is_some(), suspend_enclosing);
    let trigger = Trigger::new_in_scope(lazy_scope);
    let state = Rc::new(RefCell::new(LazyState::Pending));

    let fut = loader();
    let state_task = Rc::clone(&state);
    spawn_in_scope(lazy_scope, async move {
        let _guard = suspend_guard;
        let outcome = fut.await;
        {
            let mut st = state_task.borrow_mut();
            *st = match outcome {
                Ok(view) => LazyState::Ready(Some(view)),
                Err(msg) => LazyState::Error(msg),
            };
        }
        trigger.notify();
        // `_guard` drops here after `trigger.notify()` so `SuspenseBoundary` switches back to
        // content in the same reconcile flush where `LazyView` mounts the resolved view.
    });

    let mut mounted_phase: u8 = 0; // 0 = none, 1 = pending/fallback, 2 = resolved/error
    let mut branch_scope: Option<ScopeId> = None;

    create_effect_with_payload_in_scope(lazy_scope, move |payload| {
        trigger.track();
        let next_phase = match &*state.borrow() {
            LazyState::Pending => 1,
            LazyState::Ready(_) | LazyState::Error(_) => 2,
        };
        if mounted_phase == next_phase {
            return;
        }
        mounted_phase = next_phase;

        untrack(|| {
            let _ = with_mount_cx(payload, |cx| {
                if let Some(old) = branch_scope.take() {
                    cx.dispose_scope(old);
                }
                cx.regions.clear_region(group);

                if next_phase == 1 {
                    let Some(ref fb) = fallback else {
                        return;
                    };
                    let Some(cs) = place.create_scope() else {
                        return;
                    };
                    branch_scope = Some(cs);
                    in_scope(cs, || {
                        let mut sub = ChildTarget::region(parent, group, palette);
                        fb().mount(cx, &mut sub);
                    });
                    return;
                }

                let Some(cs) = place.create_scope() else {
                    return;
                };
                branch_scope = Some(cs);
                let resolved = {
                    let mut st = state.borrow_mut();
                    match &mut *st {
                        LazyState::Ready(v) => Ok(v.take()),
                        LazyState::Error(msg) => Err(msg.clone()),
                        LazyState::Pending => Ok(None),
                    }
                };
                in_scope(cs, || {
                    let mut sub = ChildTarget::region(parent, group, palette);
                    match resolved {
                        Ok(Some(view)) => view.mount(cx, &mut sub),
                        Ok(None) => {}
                        Err(msg) => {
                            mount_error_outcome(msg, error_fallback.as_deref(), cx, &mut sub);
                        }
                    }
                });
            });
        });
    });
}

fn mount_cached_async(
    cache: LazyCache,
    fallback: Option<FallbackFn>,
    error_fallback: Option<ErrorFallbackFn>,
    suspend_enclosing: Option<bool>,
    place: &'static Location<'static>,
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
) {
    let parent = target.parent();
    let palette = target.token_palette();
    let group = target.push_group(cx);
    let Some((lazy_scope, place)) = open_lazy_place(place) else {
        return;
    };

    let trigger = Trigger::new_in_scope(lazy_scope);
    let mut suspend_guard = acquire_suspend_guard(fallback.is_some(), suspend_enclosing);
    if let Some(immediate) = cache.subscribe_and_start(lazy_scope, trigger) {
        drop(suspend_guard);
        // The same place as when it had to load first, so its state is found again.
        let Some(content_scope) = place.create_scope() else {
            return;
        };
        in_scope(content_scope, || {
            let mut sub = ChildTarget::region(parent, group, palette);
            match immediate {
                Ok(children) => children.call().mount(cx, &mut sub),
                Err(msg) => mount_error_outcome(msg, error_fallback.as_deref(), cx, &mut sub),
            }
        });
        return;
    }

    let mut mounted_phase: u8 = 0;
    let mut branch_scope: Option<ScopeId> = None;

    create_effect_with_payload_in_scope(lazy_scope, move |payload| {
        trigger.track();
        let outcome = if let Some(c) = cache.loaded_children() {
            Some(Ok(c))
        } else {
            cache.error_message().map(Err)
        };
        let next_phase = if outcome.is_some() { 2 } else { 1 };
        if mounted_phase == next_phase {
            return;
        }
        mounted_phase = next_phase;

        untrack(|| {
            let _ = with_mount_cx(payload, |cx| {
                if let Some(old) = branch_scope.take() {
                    cx.dispose_scope(old);
                }
                cx.regions.clear_region(group);

                if let Some(res) = outcome {
                    if let Some(cs) = place.create_scope() {
                        branch_scope = Some(cs);
                        in_scope(cs, || {
                            let mut sub = ChildTarget::region(parent, group, palette);
                            match res {
                                Ok(children) => children.call().mount(cx, &mut sub),
                                Err(msg) => {
                                    mount_error_outcome(
                                        msg,
                                        error_fallback.as_deref(),
                                        cx,
                                        &mut sub,
                                    );
                                }
                            }
                        });
                    }
                    // Release suspense guard after mounting the resolved view.
                    drop(suspend_guard.take());
                } else if let Some(ref fb) = fallback
                    && let Some(cs) = place.create_scope()
                {
                    branch_scope = Some(cs);
                    in_scope(cs, || {
                        let mut sub = ChildTarget::region(parent, group, palette);
                        fb().mount(cx, &mut sub);
                    });
                }
            });
        });
    });
}
