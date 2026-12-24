//! Reactive control flow and boundaries: [`Show`], [`Match`], [`For`], [`ForKeyed`],
//! [`KeyedRemount`], [`SuspenseBoundary`], [`ErrorBoundary`], [`LazyView`], and [`SplitChunk`].

mod keyed;
pub mod lazy;
mod list;
mod progressive;
mod range;
pub mod retain;
mod rows;
pub mod split;

use core::marker::PhantomData;

use nativeview_reactive::{
    catch_boundary_panic, create_child_scope, create_effect_with_payload_in_scope,
    current_scope_id, in_scope, provide_context_in_scope, try_use_context, untrack, Callback,
    CapturedError, ChildPlace, ErrorBoundaryReset, ErrorContext, ScopeId, SuspenseContext, SuspenseRegistry,
    UiError, UiErrorReport,
};

use crate::context::{with_mount_cx, ChildTarget, MountCx};
use crate::prop::{IntoProp, Prop};
use crate::view::{AnyView, View};

pub use keyed::ForKeyed;
pub use lazy::{LazyCache, LazyView};
pub use list::For;
pub use progressive::{Deferred, MountBudget, ProgressiveHandle, ProgressiveMount};
pub use range::ForKeyedRange;
pub use retain::{
    KeepAlive, KeepAliveSwitch, MemoryPressurePolicy, RetainPolicy, RetainSet, RetainSlot,
    SuspendedHideMode, DEFAULT_MAX_HIDDEN, DEFAULT_MAX_SNAPSHOTS,
};
pub use split::{
    clear_split_chunk_prefetcher, clear_wasm_chunk_loader, is_valid_chunk_id,
    is_wasm_chunk_loaded, load_wasm_chunk, mark_split_chunk_loaded, prefetch_split_chunk,
    reset_wasm_chunk_cache, set_default_split_chunk_is_loaded, set_default_split_chunk_prefetcher,
    set_default_wasm_chunk_loader, set_split_chunk_prefetcher, set_wasm_chunk_loader,
    split_export_symbol, validate_chunk_id,
    ChunkLoadFuture, ChunkLoaderFn, ChunkPrefetcherFn, LoadWasmChunkFuture, SplitChunk,
    SplitChunkError, MAX_CHUNK_ID_LEN, SPLIT_CHUNK_FILE_PREFIX, SPLIT_HOST_FN, SPLIT_HOST_OBJECT,
    SPLIT_HOST_PREFETCH_FN, SPLIT_SYMBOL_PREFIX,
};

// ===========================================================================
// Show
// ===========================================================================

/// Conditionally mounts `view()` when `when` is `true`, otherwise mounts optional `fallback()`.
///
/// Switching branches disposes the previous branch's `ScopeId` and mounts the new branch into the
/// same [`crate::region::RegionId`] with zero wrapper nodes in `NodeStore`.
pub struct Show<V, F, FB = fn() -> ()> {
    when: Prop<bool>,
    view: F,
    fallback: Option<FB>,
    _marker: PhantomData<fn() -> V>,
}

impl<V: View + 'static, F: Fn() -> V + 'static> Show<V, F, fn() -> ()> {
    /// Creates a conditional [`Show`] view mounting `view()` whenever `when` is `true`.
    #[inline]
    pub fn new<M>(when: impl IntoProp<bool, M>, view: F) -> Self {
        Self {
            when: when.into_prop(),
            view,
            fallback: None,
            _marker: PhantomData,
        }
    }
}

impl<V: View + 'static, F: Fn() -> V + 'static, FB> Show<V, F, FB> {
    /// Attaches a fallback branch rendered when `when` is `false`.
    #[inline]
    pub fn fallback<FV: View + 'static, NewFB: Fn() -> FV + 'static>(
        self,
        fallback: NewFB,
    ) -> Show<V, F, NewFB> {
        Show {
            when: self.when,
            view: self.view,
            fallback: Some(fallback),
            _marker: PhantomData,
        }
    }
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
pub(crate) fn mount_show_erased(
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
    when: Prop<bool>,
    view_fn: Box<dyn Fn(&mut MountCx<'_>, &mut ChildTarget<'_>)>,
    fb_fn: Option<Box<dyn Fn(&mut MountCx<'_>, &mut ChildTarget<'_>)>>,
) {
    let parent = target.parent();
    let palette = target.token_palette();
    let group = target.push_group(cx);
    let parent_scope = current_scope_id();
    let mut current_state: Option<bool> = None;
    let place = ChildPlace::reserve(parent_scope);
    let mut branch_scope: Option<ScopeId> = None;

    create_effect_with_payload_in_scope(parent_scope, move |payload| {
        let next = when.get();
        if current_state == Some(next) {
            return;
        }
        current_state = Some(next);
        untrack(|| {
            let _ = with_mount_cx(payload, |cx| {
                if let Some(old) = branch_scope.take() {
                    cx.dispose_scope(old);
                }
                cx.regions.clear_region(group);
                if !next && fb_fn.is_none() {
                    return;
                }
                let Some(child_scope) = place.create_scope() else {
                    return;
                };
                branch_scope = Some(child_scope);
                in_scope(child_scope, || {
                    let mut sub = ChildTarget::region(parent, group, palette);
                    if next {
                        view_fn(cx, &mut sub);
                    } else if let Some(ref fb) = fb_fn {
                        fb(cx, &mut sub);
                    }
                });
            });
        });
    });
}

impl<V, F, FV, FB> View for Show<V, F, FB>
where
    V: View + 'static,
    F: Fn() -> V + 'static,
    FV: View + 'static,
    FB: Fn() -> FV + 'static,
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        match self.when {
            Prop::Static(true) => (self.view)().mount(cx, target),
            Prop::Static(false) => {
                if let Some(fb) = self.fallback {
                    fb().mount(cx, target);
                }
            }
            reactive_when => {
                let view_fn = self.view;
                let fb_fn = self.fallback;
                mount_show_erased(
                    cx,
                    target,
                    reactive_when,
                    Box::new(move |cx, sub| (view_fn)().mount(cx, sub)),
                    fb_fn.map(|fb| -> Box<dyn Fn(&mut MountCx<'_>, &mut ChildTarget<'_>)> {
                        Box::new(move |cx, sub| fb().mount(cx, sub))
                    }),
                );
            }
        }
    }
}

// ===========================================================================
// Match
// ===========================================================================

/// Remounts `render(&value)` whenever `value` changes according to `PartialEq`.
pub struct Match<T: PartialEq + Clone + 'static, V, F> {
    value: Prop<T>,
    render: F,
    _marker: PhantomData<fn() -> V>,
}

impl<T: PartialEq + Clone + 'static, V: View + 'static, F: Fn(&T) -> V + 'static> Match<T, V, F> {
    /// Creates a [`Match`] view remounting `render(&value)` whenever `value` changes.
    #[inline]
    pub fn new<M>(value: impl IntoProp<T, M>, render: F) -> Self {
        Self {
            value: value.into_prop(),
            render,
            _marker: PhantomData,
        }
    }
}

impl<T: PartialEq + Clone + 'static, V: View + 'static, F: Fn(&T) -> V + 'static> View
    for Match<T, V, F>
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        match self.value {
            Prop::Static(val) => (self.render)(&val).mount(cx, target),
            reactive_val => {
                let parent = target.parent();
                let palette = target.token_palette();
                let group = target.push_group(cx);
                let parent_scope = current_scope_id();
                let render = self.render;
                let mut prev: Option<T> = None;
                let place = ChildPlace::reserve(parent_scope);
                let mut branch_scope: Option<ScopeId> = None;

                create_effect_with_payload_in_scope(parent_scope, move |payload| {
                    let changed = reactive_val.with(|next| {
                        if prev.as_ref() == Some(next) {
                            None
                        } else {
                            Some(next.clone())
                        }
                    });
                    let Some(next_val) = changed else {
                        return;
                    };
                    untrack(|| {
                        let _ = with_mount_cx(payload, |cx| {
                            if let Some(old) = branch_scope.take() {
                                cx.dispose_scope(old);
                            }
                            cx.regions.clear_region(group);
                            let Some(child_scope) = place.create_scope() else {
                                return;
                            };
                            branch_scope = Some(child_scope);
                            in_scope(child_scope, || {
                                let mut sub = ChildTarget::region(parent, group, palette);
                                (render)(&next_val).mount(cx, &mut sub);
                            });
                        });
                    });
                    prev = Some(next_val);
                });
            }
        }
    }
}

// ===========================================================================
// MatchSwitch (reactive `match` / `if let` lowering for `view!`)
// ===========================================================================

/// Outcome returned by a [`MatchSwitch`] reactive branch evaluator.
pub enum BranchUpdate<V> {
    /// Keep the currently mounted branch scope and nodes untouched.
    Keep,
    /// Dispose the previous branch scope and mount `V` into the same `RegionId`.
    Replace(V),
}

/// Reactive branch switcher powering `view!` `match` and `if let` expressions without requiring
/// `PartialEq` or `Clone` on scrutinees, supporting owned pattern bindings, guards, and arm-keyed
/// reuse on binding-free arms.
pub struct MatchSwitch<F, V> {
    eval: F,
    _marker: PhantomData<fn() -> V>,
}

impl<V: View + 'static, F: FnMut() -> BranchUpdate<V> + 'static> MatchSwitch<F, V> {
    /// Creates a [`MatchSwitch`] driven by reactive branch evaluator `eval`.
    #[inline]
    pub fn new(eval: F) -> Self {
        Self {
            eval,
            _marker: PhantomData,
        }
    }
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
pub(crate) fn mount_match_switch_erased(
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
    mut eval: Box<dyn FnMut() -> BranchUpdate<AnyView>>,
) {
    let parent = target.parent();
    let palette = target.token_palette();
    let group = target.push_group(cx);
    let parent_scope = current_scope_id();
    let place = ChildPlace::reserve(parent_scope);
    let mut branch_scope: Option<ScopeId> = None;

    create_effect_with_payload_in_scope(parent_scope, move |payload| {
        let update = (eval)();
        let BranchUpdate::Replace(next_view) = update else {
            return;
        };
        untrack(|| {
            let _ = with_mount_cx(payload, |cx| {
                if let Some(old) = branch_scope.take() {
                    cx.dispose_scope(old);
                }
                cx.regions.clear_region(group);
                let Some(child_scope) = place.create_scope() else {
                    return;
                };
                branch_scope = Some(child_scope);
                in_scope(child_scope, || {
                    let mut sub = ChildTarget::region(parent, group, palette);
                    next_view.mount(cx, &mut sub);
                });
            });
        });
    });
}

impl<V: View + 'static, F: FnMut() -> BranchUpdate<V> + 'static> View for MatchSwitch<F, V> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let mut eval = self.eval;
        mount_match_switch_erased(
            cx,
            target,
            Box::new(move || match (eval)() {
                BranchUpdate::Keep => BranchUpdate::Keep,
                BranchUpdate::Replace(v) => BranchUpdate::Replace(AnyView::passed_on(v)),
            }),
        );
    }
}

// ===========================================================================
// KeyedRemount
// ===========================================================================

/// Disposes and completely remounts `render(&key)` whenever `key` changes (`PartialEq`).
pub struct KeyedRemount<K: PartialEq + Clone + 'static, V, F> {
    key: Prop<K>,
    render: F,
    _marker: PhantomData<fn() -> V>,
}

impl<K: PartialEq + Clone + 'static, V: View + 'static, F: Fn(&K) -> V + 'static>
    KeyedRemount<K, V, F>
{
    /// Creates a [`KeyedRemount`] view that disposes and remounts `render(&key)` on key change.
    #[inline]
    pub fn new<M>(key: impl IntoProp<K, M>, render: F) -> Self {
        Self {
            key: key.into_prop(),
            render,
            _marker: PhantomData,
        }
    }
}

impl<K: PartialEq + Clone + 'static, V: View + 'static, F: Fn(&K) -> V + 'static> View
    for KeyedRemount<K, V, F>
{
    #[inline]
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        Match {
            value: self.key,
            render: self.render,
            _marker: PhantomData,
        }
        .mount(cx, target);
    }
}

// ===========================================================================
// SuspenseBoundary
// ===========================================================================

type OnSuspendFn = Box<dyn Fn(&SuspenseContext)>;

/// Suspense boundary using `Region::Switch` (zero wrapper node in `NodeStore`) so `content`'s
/// `ScopeId` and all live `NodeStore` nodes stay alive across suspend/resolve cycles while
/// cleanly toggling `NodeStore::is_connected`.
pub struct SuspenseBoundary<V, FB, FV> {
    content: V,
    fallback: FB,
    on_suspend: Option<OnSuspendFn>,
    _marker: PhantomData<fn() -> FV>,
}

impl<V: View + 'static, FV: View + 'static, FB: Fn() -> FV + 'static> SuspenseBoundary<V, FB, FV> {
    /// Creates a [`SuspenseBoundary`] displaying `content` or `fallback()` while suspended.
    #[inline]
    pub fn new(content: V, fallback: FB) -> Self {
        Self {
            content,
            fallback,
            on_suspend: None,
            _marker: PhantomData,
        }
    }

    /// Registers an observer invoked with `&SuspenseContext` whenever this boundary enters its
    /// suspended fallback state (used by `QuerySuspense` to register `SsrBoundaryRegistry` entries).
    #[inline]
    pub fn on_suspend(mut self, f: impl Fn(&SuspenseContext) + 'static) -> Self {
        self.on_suspend = Some(Box::new(f));
        self
    }
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn mount_suspense_erased(
    cx: &mut MountCx<'_>,
    target: &mut ChildTarget<'_>,
    mount_content: &mut dyn FnMut(&mut MountCx<'_>, &mut ChildTarget<'_>),
    fallback_fn: Box<dyn Fn(&mut MountCx<'_>, &mut ChildTarget<'_>)>,
    on_suspend_fn: Option<OnSuspendFn>,
) {
    let parent = target.parent();
    let palette = target.token_palette();
    let parent_scope = current_scope_id();
    let Some(boundary_scope) = create_child_scope(parent_scope) else {
        return;
    };
    let suspense_ctx = SuspenseContext::new_in_scope(boundary_scope);
    if let Some(reg) = try_use_context::<SuspenseRegistry>() {
        reg.register(boundary_scope, suspense_ctx.clone());
    }

    let (switch_id, [content_branch, fallback_branch]) = target.push_switch(cx, 0);

    if let Some(content_scope) = create_child_scope(boundary_scope) {
        provide_context_in_scope(content_scope, suspense_ctx.clone());
        in_scope(content_scope, || {
            target.mount_into_region(content_branch, |sub| {
                mount_content(cx, sub);
            });
        });
    }

    let mut fallback_scope: Option<ScopeId> = None;

    create_effect_with_payload_in_scope(boundary_scope, move |payload| {
        let suspended = suspense_ctx.is_suspended();
        untrack(|| {
            let _ = with_mount_cx(payload, |cx| {
                if suspended {
                    if fallback_scope.is_none() {
                        if let Some(ref hook) = on_suspend_fn {
                            hook(&suspense_ctx);
                        }
                        if let Some(fb_scope) = create_child_scope(boundary_scope) {
                            fallback_scope = Some(fb_scope);
                            in_scope(fb_scope, || {
                                let mut sub =
                                    ChildTarget::region(parent, fallback_branch, palette);
                                fallback_fn(cx, &mut sub);
                            });
                        }
                    }
                    cx.regions.set_switch_active(switch_id, 1);
                } else {
                    cx.regions.set_switch_active(switch_id, 0);
                    if let Some(old_fb) = fallback_scope.take() {
                        cx.dispose_scope(old_fb);
                        cx.regions.clear_region(fallback_branch);
                    }
                }
            });
        });
    });
}

impl<V: View + 'static, FV: View + 'static, FB: Fn() -> FV + 'static> View
    for SuspenseBoundary<V, FB, FV>
{
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let mut content = Some(self.content);
        let fallback_fn = self.fallback;
        mount_suspense_erased(
            cx,
            target,
            &mut |cx, sub| {
                if let Some(c) = content.take() {
                    c.mount(cx, sub);
                }
            },
            Box::new(move |cx, sub| (fallback_fn)().mount(cx, sub)),
            self.on_suspend,
        );
    }
}

// ===========================================================================
// ErrorBoundary
// ===========================================================================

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
}

impl ErrorBoundary {
    /// Creates an [`ErrorBoundary`] wrapping `children` with a `fallback` renderer.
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
        let Some(boundary_scope) = create_child_scope(parent_scope) else {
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
