//! Fault-isolating [`ErrorBoundary`] view combinator.

use core::panic::Location;

use nativeview_reactive::{
    catch_boundary_panic, create_child_scope_at, create_effect_with_payload_in_scope,
    current_scope_id, in_scope, provide_context_in_scope, untrack, Callback, CapturedError,
    ChildPlace, ErrorBoundaryReset, ErrorContext, ScopeId, UiError, UiErrorReport,
};

use crate::context::{with_mount_cx, ChildTarget, MountCx};
use crate::view::{AnyView, View};

type OnErrorFn = Box<dyn Fn(&UiErrorReport)>;

/// Fault-isolating boundary capturing errors from `mount()`, `flush()`, and `dispatch_events()`
/// identically on native (`catch_unwind` + `Result`/`throw_error`) and `wasm32`
/// (`Result`/`throw_error`).
///
/// Ordering guarantee: invokes `on_error(&report)` **before** disposing `child_scope`, clears its
/// `RegionId`, and mounts `fallback(report, reset)` inside the same `Transaction`.
pub struct ErrorBoundary {
    children: Box<dyn Fn() -> AnyView>,
    fallback: Box<dyn Fn(UiErrorReport, ErrorBoundaryReset) -> AnyView>,
    on_error: Option<OnErrorFn>,
    on_reset: Option<Callback<u32>>,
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
            place: Location::caller(),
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
}

impl View for ErrorBoundary {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent = target.parent();
        let palette = target.token_palette();
        let group = target.push_group(cx);
        let parent_scope = current_scope_id();
        let Some(boundary_scope) = create_child_scope_at(parent_scope, self.place) else {
            return;
        };

        let error_ctx = ErrorContext::new_in_scope(boundary_scope);
        provide_context_in_scope(boundary_scope, error_ctx.clone());
        let reset_handle = ErrorBoundaryReset::new(error_ctx.clone(), self.on_reset);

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
                        let mut sub = ChildTarget::region(parent, group, palette);
                        (fallback_fn)(report, reset_handle.clone()).mount(cx, &mut sub);
                    });
                }
            };

        create_effect_with_payload_in_scope(boundary_scope, move |payload| {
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
                                let mut sub = ChildTarget::region(parent, group, palette);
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
        });
    }
}
