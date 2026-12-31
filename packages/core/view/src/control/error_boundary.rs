//! Fault-isolating [`ErrorBoundary`] view combinator and [`ErrorBoundaryContext`] handle.

use core::fmt::Display;
use core::panic::Location;

use nativeview_reactive::{
    catch_boundary_panic, create_child_scope_at, create_effect_with_payload_in_scope,
    current_scope_id, find_absorbable_error_context, in_scope, provide_context_in_scope,
    try_is_scope_alive, untrack, Callback, CapturedError, ChildPlace, CopyProp, ErrorBoundaryReset,
    ErrorContext, FieldSignal, FlatStateOwned, LocalSignal, Memo, ReadSignal, ScopeId,
    SharedAtomHandle, SharedSignalHandle, Signal, UiError, UiErrorReport,
};

use crate::context::{with_mount_cx, ChildTarget, MountCx};
use crate::prop::{IntoProp, Prop};
use crate::view::{AnyView, View};

type OnErrorFn = Box<dyn Fn(&UiErrorReport)>;
type ResetKeyWatcher = Box<dyn FnMut(bool) -> bool>;

/// Reactive key source accepted by [`ErrorBoundary::reset_key`] with unambiguous type inference.
pub trait IntoResetKey {
    /// Comparable key type observed for boundary resets.
    type Key: PartialEq + Clone + 'static;

    /// Converts this reactive source into a [`Prop<Self::Key>`].
    fn into_reset_key(self) -> Prop<Self::Key>;
}

impl<K: PartialEq + Clone + 'static> IntoResetKey for Prop<K> {
    type Key = K;
    #[inline]
    fn into_reset_key(self) -> Prop<K> {
        self
    }
}

impl<K: FlatStateOwned + PartialEq + Clone + 'static> IntoResetKey for Signal<K> {
    type Key = K;
    #[inline]
    fn into_reset_key(self) -> Prop<K> {
        self.into_prop()
    }
}

impl<K: PartialEq + Clone + 'static> IntoResetKey for LocalSignal<K> {
    type Key = K;
    #[inline]
    fn into_reset_key(self) -> Prop<K> {
        self.into_prop()
    }
}

impl<K: PartialEq + Clone + 'static> IntoResetKey for ReadSignal<K> {
    type Key = K;
    #[inline]
    fn into_reset_key(self) -> Prop<K> {
        self.into_prop()
    }
}

impl<K: PartialEq + Clone + 'static> IntoResetKey for Memo<K> {
    type Key = K;
    #[inline]
    fn into_reset_key(self) -> Prop<K> {
        self.into_prop()
    }
}

impl<K: FlatStateOwned + PartialEq + Clone + 'static> IntoResetKey for FieldSignal<K> {
    type Key = K;
    #[inline]
    fn into_reset_key(self) -> Prop<K> {
        self.into_prop()
    }
}

impl<K: Copy + PartialEq + 'static> IntoResetKey for CopyProp<K> {
    type Key = K;
    #[inline]
    fn into_reset_key(self) -> Prop<K> {
        self.into_prop()
    }
}

impl<K: Copy + Send + Sync + PartialEq + 'static> IntoResetKey for SharedAtomHandle<K> {
    type Key = K;
    #[inline]
    fn into_reset_key(self) -> Prop<K> {
        self.into_prop()
    }
}

impl<K: Send + Sync + PartialEq + Clone + 'static> IntoResetKey for SharedSignalHandle<K> {
    type Key = K;
    #[inline]
    fn into_reset_key(self) -> Prop<K> {
        self.into_prop()
    }
}

impl<K: PartialEq + Clone + 'static, F: Fn() -> K + 'static> IntoResetKey for F {
    type Key = K;
    #[inline]
    fn into_reset_key(self) -> Prop<K> {
        self.into_prop()
    }
}

macro_rules! impl_static_reset_key {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl IntoResetKey for $ty {
                type Key = $ty;
                #[inline]
                fn into_reset_key(self) -> Prop<$ty> {
                    Prop::Static(self)
                }
            }
        )+
    };
}

impl_static_reset_key!(
    bool,
    char,
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize,
    &'static str,
    String,
);

/// Cloneable handle to the nearest enclosing [`ErrorBoundary`], safe to capture inside async
/// tasks, event handlers, and deferred callbacks on both native and `wasm32` (`panic = "abort"`).
///
/// Tracks the `origin_scope` from which it was obtained: if that child scope has already been
/// disposed (for example after the boundary reset or unmounted), reporting an error is a safe
/// no-op so stale async completions never trip a newly recovered subtree.
#[derive(Clone)]
pub struct ErrorBoundaryContext {
    context: ErrorContext,
    origin_scope: ScopeId,
}

impl ErrorBoundaryContext {
    /// Returns `true` while the child scope that captured this handle is alive in the currently
    /// entered [`nativeview_reactive::ReactiveRuntime`].
    ///
    /// Returns `false` (never panics) when called outside any entered runtime or inside a
    /// different surface's runtime.
    #[inline]
    #[must_use]
    pub fn is_alive(&self) -> bool {
        try_is_scope_alive(self.origin_scope) == Some(true)
    }

    /// Propagates `error` into the enclosing [`ErrorBoundary`] without panicking.
    ///
    /// Returns `true` if delivered, or `false` if the originating child scope was already disposed,
    /// no reactive runtime is entered, or a different surface's runtime is entered.
    pub fn report_error(&self, error: impl Into<CapturedError>) -> bool {
        if !self.is_alive() {
            return false;
        }
        self.context.record_error(error.into());
        true
    }

    /// Convenience helper reporting a [`UiError`] with caller `file:line:col` location.
    #[track_caller]
    #[inline]
    pub fn report_message(&self, message: impl Into<String>) -> bool {
        self.report_error(UiError::new(message))
    }

    /// Unwraps `Ok(v)` into `Some(v)`, or reports `Err(err)` into the enclosing [`ErrorBoundary`]
    /// and returns `None` (works identically on native and `wasm32` `panic = "abort"`).
    #[track_caller]
    pub fn report_result<T, E: Display>(&self, result: Result<T, E>) -> Option<T> {
        match result {
            Ok(v) => Some(v),
            Err(err) => {
                let _ = self.report_error(UiError::new(err.to_string()));
                None
            }
        }
    }
}

/// Captures an [`ErrorBoundaryContext`] targeting the nearest enclosing [`ErrorBoundary`] that can
/// currently absorb errors, or `None` if called outside any [`ErrorBoundary`] or outside an
/// active reactive runtime.
///
/// When called inside an already-tripped boundary's fallback UI, this escalates past the tripped
/// inner boundary to the enclosing untripped [`ErrorBoundary`], matching `throw_error`.
#[must_use]
pub fn use_error_boundary() -> Option<ErrorBoundaryContext> {
    let context = find_absorbable_error_context()?;
    Some(ErrorBoundaryContext {
        context,
        origin_scope: current_scope_id(),
    })
}

/// Fault-isolating boundary capturing errors from `mount()`, `flush()`, `dispatch_events()`, and
/// async [`ErrorBoundaryContext`] reports identically on native (`catch_unwind` +
/// `Result`/`throw_error`/`report_error`) and `wasm32` (`panic = "abort"`, via
/// `Result`/`throw_error`/`report_error`).
///
/// Ordering guarantee: invokes `on_error(&report)` **before** disposing `child_scope`, clears its
/// `RegionId`, and mounts `fallback(report, reset)` inside the same `Transaction`.
pub struct ErrorBoundary {
    children: Box<dyn Fn() -> AnyView>,
    fallback: Box<dyn Fn(UiErrorReport, ErrorBoundaryReset) -> AnyView>,
    on_error: Option<OnErrorFn>,
    on_reset: Option<Callback<u32>>,
    reset_watcher: Option<ResetKeyWatcher>,
    place: &'static Location<'static>,
}

impl ErrorBoundary {
    /// Creates an [`ErrorBoundary`] wrapping `children` with a `fallback` renderer.
    #[track_caller]
    pub fn new<V, FV>(
        children: impl Fn() -> V + 'static,
        fallback: impl Fn(UiErrorReport, ErrorBoundaryReset) -> FV + 'static,
    ) -> Self
    where
        V: View + 'static,
        FV: View + 'static,
    {
        Self {
            children: Box::new(move || AnyView::passed_on(children())),
            fallback: Box::new(move |report, reset| AnyView::passed_on(fallback(report, reset))),
            on_error: None,
            on_reset: None,
            reset_watcher: None,
            place: Location::caller(),
        }
    }

    /// Creates a fallible [`ErrorBoundary`] whose `children` closure returns `Result<V, E>`.
    ///
    /// Returning `Err(err)` transitions cleanly to `fallback` without unwinding or panicking —
    /// guaranteeing identical fault isolation under `wasm32` `panic = "abort"` and native targets.
    #[track_caller]
    pub fn try_new<V, E, FV>(
        children: impl Fn() -> Result<V, E> + 'static,
        fallback: impl Fn(UiErrorReport, ErrorBoundaryReset) -> FV + 'static,
    ) -> Self
    where
        V: View + 'static,
        E: Display + 'static,
        FV: View + 'static,
    {
        let place = Location::caller();
        Self {
            children: Box::new(move || match children() {
                Ok(v) => AnyView::passed_on(v),
                Err(err) => {
                    let loc = Some(format!("{}:{}:{}", place.file(), place.line(), place.column()));
                    AnyView::passed_on(Err::<(), UiError>(UiError::with_location(
                        err.to_string(),
                        loc,
                    )))
                }
            }),
            fallback: Box::new(move |report, reset| AnyView::passed_on(fallback(report, reset))),
            on_error: None,
            on_reset: None,
            reset_watcher: None,
            place,
        }
    }

    /// Registers an observer invoked with `&UiErrorReport` **strictly before** `child_scope` is
    /// disposed.
    pub fn on_error(mut self, f: impl Fn(&UiErrorReport) + 'static) -> Self {
        self.on_error = Some(Box::new(f));
        self
    }

    /// Registers a callback invoked with the incremented reset count whenever
    /// [`ErrorBoundaryReset::reset`] is called.
    pub fn on_reset(mut self, cb: Callback<u32>) -> Self {
        self.on_reset = Some(cb);
        self
    }

    /// Automatically resets this boundary whenever `key` changes (`PartialEq`) while tripped.
    ///
    /// Changing `key` while the boundary is healthy updates the tracked key without remounting
    /// children; changing `key` after a fault cleanly resets and remounts `children`.
    pub fn reset_key<K: IntoResetKey>(mut self, key: K) -> Self {
        let prop = key.into_reset_key();
        let mut prev: Option<K::Key> = None;
        self.reset_watcher = Some(Box::new(move |capture_only: bool| {
            prop.with(|next| {
                if capture_only {
                    prev = Some(next.clone());
                    return false;
                }
                match &prev {
                    None => {
                        prev = Some(next.clone());
                        false
                    }
                    Some(old) if old == next => false,
                    Some(_) => {
                        prev = Some(next.clone());
                        true
                    }
                }
            })
        }));
        self
    }
}

impl View for ErrorBoundary {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let palette = target.token_palette();
        let group = target.push_group(cx);
        let parent_scope = current_scope_id();
        let Some(boundary_scope) = create_child_scope_at(parent_scope, self.place) else {
            return;
        };

        let error_ctx = ErrorContext::new_in_scope(boundary_scope);
        provide_context_in_scope(boundary_scope, error_ctx.clone());
        let reset_handle = ErrorBoundaryReset::new(error_ctx.clone(), self.on_reset);

        let mut reset_watcher = self.reset_watcher;
        let children_fn = self.children;
        let fallback_fn = self.fallback;
        let on_error_fn = self.on_error;

        let place = ChildPlace::reserve(boundary_scope);
        let mut child_scope: Option<ScopeId> = None;
        let mut showing_fallback = false;

        let transition_to_fallback =
            move |cx: &mut MountCx<'_>,
             error_ctx: &ErrorContext,
             on_error_fn: &Option<OnErrorFn>,
             fallback_fn: &dyn Fn(UiErrorReport, ErrorBoundaryReset) -> AnyView,
             reset_handle: &ErrorBoundaryReset,
             child_scope: &mut Option<ScopeId>,
             showing_fallback: &mut bool| {
                let err = error_ctx
                    .take_pending_error()
                    .unwrap_or_else(|| CapturedError::from_error(UiError::new("boundary error")));
                let report = UiErrorReport::from_captured(&err, reset_handle.reset_count());
                // CRITICAL: invoke `on_error(&report)` BEFORE disposing `child_scope`!
                if let Some(cb) = on_error_fn {
                    cb(&report);
                }
                if let Some(old) = child_scope.take() {
                    cx.dispose_scope(old);
                }
                cx.regions.clear_region(group);
                if let Some(fb_scope) = place.create_scope() {
                    *child_scope = Some(fb_scope);
                    *showing_fallback = true;
                    in_scope(fb_scope, || {
                        let mut sub = ChildTarget::region(group, palette);
                        (fallback_fn)(report, reset_handle.clone()).mount(cx, &mut sub);
                    });
                }
            };

        create_effect_with_payload_in_scope(boundary_scope, move |payload| {
            let was_fallback = showing_fallback;
            let key_changed = was_fallback
                && untrack(|| {
                    reset_watcher
                        .as_mut()
                        .is_some_and(|watch_key| watch_key(false))
                });
            if key_changed && error_ctx.is_tripped_untracked() {
                untrack(|| reset_handle.reset());
            }
            let tripped = error_ctx.is_tripped();
            untrack(|| {
                let _ = with_mount_cx(payload, |cx| {
                    if tripped {
                        if !showing_fallback {
                            transition_to_fallback(
                                cx,
                                &error_ctx,
                                &on_error_fn,
                                fallback_fn.as_ref(),
                                &reset_handle,
                                &mut child_scope,
                                &mut showing_fallback,
                            );
                        }
                        return;
                    }

                    if showing_fallback || child_scope.is_none() {
                        if let Some(old) = child_scope.take() {
                            cx.dispose_scope(old);
                            cx.regions.clear_region(group);
                        }
                        showing_fallback = false;
                        let Some(cs) = place.create_scope() else {
                            return;
                        };
                        child_scope = Some(cs);
                        let mount_outcome = catch_boundary_panic(|| {
                            in_scope(cs, || {
                                let mut sub = ChildTarget::region(group, palette);
                                (children_fn)().mount(cx, &mut sub);
                            });
                        });
                        if let Err(panic_err) = mount_outcome {
                            error_ctx.record_error(panic_err);
                        }
                        // If mounting synchronously threw (`Result::Err`, `throw_error`, or panic),
                        // transition to fallback immediately inside this exact `Transaction`.
                        if error_ctx.is_tripped_untracked() && !showing_fallback {
                            transition_to_fallback(
                                cx,
                                &error_ctx,
                                &on_error_fn,
                                fallback_fn.as_ref(),
                                &reset_handle,
                                &mut child_scope,
                                &mut showing_fallback,
                            );
                        }
                    }
                });
            });
            // Subscribe to `reset_key` ONLY while showing fallback so healthy `reset_key` updates
            // never dirty or wake this boundary's branch effect.
            if showing_fallback && let Some(ref mut watch_key) = reset_watcher {
                let _ = watch_key(true);
            }
        });
    }
}
