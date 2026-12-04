//! Portable [`QuerySuspense`] streaming boundary, per-boundary [`BoundaryQuerySet`] handle
//! attribution, nested-SSR [`InDeferredSuspense`] guard, and server-side [`SsrBoundaryRegistry`].
//!
//! Emits a dedicated `data-nv-suspense` wrapper `Node` (`StreamBoundaryView`) as the sole
//! `parent_node_id` owning `NvStreamSlot` as its direct child (with debug assertion enforcing no
//! external sibling regions share `data-nv-suspense`), and preserves
//! [`BoundaryQuerySet::retain_live_as_errored`] before `ErrorBoundary` scope disposal.

use core::cell::RefCell;
use std::rc::Rc;

use nativeview_query::{QueryHandle, QueryMode};
use nativeview_reactive::{
    create_child_scope, current_scope_id, in_scope, provide_context_in_scope, try_use_context,
    Callback, ErrorBoundaryReset, SuspenseContext, UiErrorReport,
};
use nativeview_store::NodeId;
use nativeview_view::{
    AnyView, ChildTarget, ErrorBoundary, Modifier, MountCx, SuspenseBoundary, Text, View,
};
pub use nativeview_web_html::NV_SUSPENSE_ATTR;
use nativeview_web_html::view::StreamBoundaryView;
use nativeview_web_html::{StreamBoundary, StreamSlotRole};

use crate::bridge::QueryBridge;

/// Sanitizes an explicit boundary `id` to safe ASCII `[A-Za-z0-9_-]` characters matching
/// `nativeview-backend-web`'s Declarative Shadow DOM `<slot>` naming contract, stripping leading `_`
/// (reserved for auto IDs, see [`SuspenseIdAllocator`]).
pub(crate) fn sanitize_slot_id(raw: Option<&str>) -> Option<String> {
    let clean: String = raw?
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .skip_while(|&c| c == '_')
        .collect();
    (!clean.is_empty()).then_some(clean)
}

/// Shared `<QuerySuspense>` ID allocator used by both server ([`SsrBoundaryRegistry`]) and client
/// ([`QueryBridge`]), so both assign identical `data-nv-suspense` IDs in render order.
#[derive(Debug, Default)]
pub(crate) struct SuspenseIdAllocator {
    next_auto: u32,
}

impl SuspenseIdAllocator {
    pub(crate) fn allocate(&mut self, explicit_id: Option<&str>) -> String {
        if let Some(clean) = sanitize_slot_id(explicit_id) {
            return clean;
        }
        let id = format!("_s{}", self.next_auto);
        self.next_auto = self.next_auto.wrapping_add(1);
        id
    }
}

#[derive(Default)]
struct BoundaryQuerySetInner {
    live: Vec<(QueryHandle, u32)>,
    errored: Vec<QueryHandle>,
}

/// Context provided inside [`QuerySuspense`] so [`crate::UseQuery::suspend`] /
/// [`crate::UseQuery::suspend_result`] record every [`QueryHandle`] belonging strictly to THAT
/// boundary (zero sibling leakage during per-boundary SSR delta dehydration).
#[derive(Clone, Default)]
pub struct BoundaryQuerySet(Rc<RefCell<BoundaryQuerySetInner>>);

impl BoundaryQuerySet {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one live hook's reference to `handle`.
    pub fn record(&self, handle: QueryHandle) {
        let mut inner = self.0.borrow_mut();
        match inner.live.iter_mut().find(|(h, _)| *h == handle) {
            Some((_, refs)) => *refs = refs.saturating_add(1),
            None => inner.live.push((handle, 1)),
        }
    }

    /// Drops one live hook's reference to `handle` (key switch or unmount), removing it once no
    /// live hook in this boundary reads it.
    pub fn forget(&self, handle: QueryHandle) {
        let mut inner = self.0.borrow_mut();
        if let Some(pos) = inner.live.iter().position(|(h, _)| *h == handle) {
            inner.live[pos].1 -= 1;
            if inner.live[pos].1 == 0 {
                inner.live.swap_remove(pos);
            }
        }
    }

    /// Retains `handle` in the boundary's caught-error set when [`crate::UseQuery::suspend`]
    /// throws into `ErrorBoundary`.
    pub(crate) fn retain_errored(&self, handle: QueryHandle) {
        let mut inner = self.0.borrow_mut();
        if !inner.errored.contains(&handle) {
            inner.errored.push(handle);
        }
    }

    /// Snapshots every currently live handle in this boundary into the caught-error set when the
    /// boundary's [`ErrorBoundary`] catches an error (strictly BEFORE `dispose_scope` drops child
    /// hooks), preserving earlier `Ok` waterfall/sibling queries and non-query errors for SSR
    /// delta dehydration and client reset invalidation.
    pub fn retain_live_as_errored(&self) {
        let mut inner = self.0.borrow_mut();
        let live_len = inner.live.len();
        for i in 0..live_len {
            let handle = inner.live[i].0;
            if !inner.errored.contains(&handle) {
                inner.errored.push(handle);
            }
        }
    }

    /// Removes `handle` from the caught-error set once a hook in this boundary resolves `Ok(_)`.
    pub(crate) fn clear_errored_handle(&self, handle: QueryHandle) {
        let mut inner = self.0.borrow_mut();
        if let Some(pos) = inner.errored.iter().position(|&h| h == handle) {
            inner.errored.swap_remove(pos);
        }
    }

    /// Clears all boundary-caught errored handles after `ErrorBoundary` reset invalidates them.
    pub(crate) fn clear_errored(&self) {
        self.0.borrow_mut().errored.clear();
    }

    /// Returns a deduplicated snapshot of all live and boundary-caught errored [`QueryHandle`]s.
    pub fn handles(&self) -> Vec<QueryHandle> {
        let inner = self.0.borrow();
        let mut out = Vec::with_capacity(inner.live.len() + inner.errored.len());
        for &(h, _) in &inner.live {
            out.push(h);
        }
        for &h in &inner.errored {
            if !out.contains(&h) {
                out.push(h);
            }
        }
        out
    }

    /// Whether `self` and `other` are the same boundary.
    #[inline]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Typed key of one registered boundary in [`SsrBoundaryRegistry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct BoundaryKey(u32);

/// Context set to `true` inside an enclosing SSR [`QuerySuspense`] boundary so nested
/// [`QuerySuspense`] boundaries never emit unprojectable nested `NvStreamSlot` markers inside
/// Declarative Shadow DOM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InDeferredSuspense(pub bool);

/// Metadata tracked per top-level streaming [`QuerySuspense`] boundary inside
/// [`SsrBoundaryRegistry`].
#[derive(Clone)]
pub struct SsrBoundaryEntry {
    pub slot_id: String,
    pub handles: BoundaryQuerySet,
    pub suspense_ctx: Option<SuspenseContext>,
    pub flushed: bool,
}

impl SsrBoundaryEntry {
    /// Returns `true` when this boundary suspended and still has active `SuspendGuard`s.
    #[inline]
    pub fn is_pending(&self) -> bool {
        self.suspense_ctx
            .as_ref()
            .is_some_and(SuspenseContext::is_suspended_untracked)
    }

    /// Returns `true` when this boundary suspended, all its `SuspendGuard`s have dropped, and it
    /// has not yet been flushed to the streaming response.
    #[inline]
    pub fn is_ready_to_flush(&self) -> bool {
        !self.flushed
            && self
                .suspense_ctx
                .as_ref()
                .is_some_and(|ctx| !ctx.is_suspended_untracked())
    }

    /// Returns a snapshot of the [`QueryHandle`]s attributed to this boundary.
    #[inline]
    pub fn query_handles(&self) -> Vec<QueryHandle> {
        self.handles.handles()
    }
}

#[derive(Default)]
struct SsrBoundaryRegistryInner {
    ids: SuspenseIdAllocator,
    boundaries: Vec<SsrBoundaryEntry>,
}

impl SsrBoundaryRegistryInner {
    fn streaming_entry_pos(&self, slot_id: &str) -> Option<usize> {
        self.boundaries
            .iter()
            .position(|e| e.slot_id == slot_id && !e.flushed && e.suspense_ctx.is_some())
            .or_else(|| self.boundaries.iter().position(|e| e.slot_id == slot_id))
    }

    fn collect_pending_handles(&self) -> Vec<QueryHandle> {
        let mut out = Vec::new();
        for entry in &self.boundaries {
            if !entry.flushed && entry.suspense_ctx.is_some() {
                for h in entry.handles.handles() {
                    if !out.contains(&h) {
                        out.push(h);
                    }
                }
            }
        }
        out
    }
}

/// Optional server-only context injected on `ScopeId::ROOT` by `nativeview-ssr` to coordinate
/// out-of-order streaming [`QuerySuspense`] boundaries (`None` on client/desktop).
#[derive(Clone, Default)]
pub struct SsrBoundaryRegistry {
    inner: Rc<RefCell<SsrBoundaryRegistryInner>>,
}

impl SsrBoundaryRegistry {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Allocates a slot ID: `explicit_id` (sanitized) when valid, else the next auto `_sN`.
    pub fn allocate_slot_id(&self, explicit_id: Option<&str>) -> String {
        self.inner.borrow_mut().ids.allocate(explicit_id)
    }

    /// Registers a top-level streaming boundary with its own handle collector.
    pub fn register(&self, slot_id: String) -> (BoundaryKey, BoundaryQuerySet) {
        let mut inner = self.inner.borrow_mut();
        let key = BoundaryKey(inner.boundaries.len() as u32);
        let handles = BoundaryQuerySet::new();
        inner.boundaries.push(SsrBoundaryEntry {
            slot_id,
            handles: handles.clone(),
            suspense_ctx: None,
            flushed: false,
        });
        (key, handles)
    }

    /// Attaches the [`SuspenseContext`] observed when boundary `key` suspends.
    pub fn attach_suspense_context(&self, key: BoundaryKey, ctx: SuspenseContext) {
        if let Some(entry) = self.inner.borrow_mut().boundaries.get_mut(key.0 as usize) {
            entry.suspense_ctx = Some(ctx);
        }
    }

    /// Transitions from the pre-headers shell phase to the streaming phase.
    pub fn begin_streaming(&self) -> Vec<QueryHandle> {
        let mut inner = self.inner.borrow_mut();
        for entry in &mut inner.boundaries {
            if !entry.flushed && entry.suspense_ctx.is_some() && !entry.is_pending() {
                entry.flushed = true;
            }
        }
        inner.collect_pending_handles()
    }

    /// Marks streaming slot `slot_id` flushed, returning `true` iff it transitioned from
    /// unflushed to flushed.
    pub fn mark_flushed(&self, slot_id: &str) -> bool {
        let mut inner = self.inner.borrow_mut();
        let Some(pos) = inner.streaming_entry_pos(slot_id) else {
            return false;
        };
        let entry = &mut inner.boundaries[pos];
        if !entry.flushed {
            entry.flushed = true;
            true
        } else {
            false
        }
    }

    /// Returns a snapshot of all registered top-level boundaries in mount order.
    pub fn boundaries(&self) -> Vec<SsrBoundaryEntry> {
        self.inner.borrow().boundaries.clone()
    }

    /// Looks up the boundary streaming `slot_id`.
    pub fn entry(&self, slot_id: &str) -> Option<SsrBoundaryEntry> {
        let inner = self.inner.borrow();
        let pos = inner.streaming_entry_pos(slot_id)?;
        inner.boundaries.get(pos).cloned()
    }

    /// Collects all unique [`QueryHandle`]s across unflushed suspended boundaries.
    pub fn pending_handles(&self) -> Vec<QueryHandle> {
        self.inner.borrow().collect_pending_handles()
    }
}

/// Debug-only modifier verifying that `NvStreamSlot`'s direct parent is the dedicated
/// `data-nv-suspense` wrapper node AND that no external sibling regions share that wrapper.
struct QuerySuspenseSlotGuard {
    expected_slot_id: String,
}

impl Modifier for QuerySuspenseSlotGuard {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        #[cfg(debug_assertions)]
        {
            let expected = self.expected_slot_id;
            cx.on_node_post_mount(node, move |tx| {
                let store = tx.store();
                let parent = store.parent(node);
                debug_assert!(
                    parent.is_some_and(|p| store
                        .try_row::<StreamBoundary>(p)
                        .is_some_and(|b| b.suspense() == expected)),
                    "QuerySuspense NvStreamSlot `{expected}` must be a direct child of its dedicated data-nv-suspense wrapper Node"
                );
                if let Some(p) = parent {
                    let children = store.children(p);
                    debug_assert!(
                        children.len() == 1 && children[0] == node,
                        "QuerySuspense data-nv-suspense wrapper `{expected}` must have NvStreamSlot as its sole direct child while suspended (no external sibling regions may share data-nv-suspense)"
                    );
                }
            });
        }
        #[cfg(not(debug_assertions))]
        {
            let _ = (self.expected_slot_id, cx, node);
        }
    }
}

type ChildrenFactory = Box<dyn Fn() -> AnyView>;
type FallbackFactory = Box<dyn Fn() -> AnyView>;
type ErrorFallbackFactory = Box<dyn Fn(UiErrorReport, ErrorBoundaryReset) -> AnyView>;
type OnErrorFn = Box<dyn Fn(&UiErrorReport)>;
type OnResetFn = Box<dyn Fn(u32)>;

/// Portable query suspense + error boundary uniting Declarative Shadow DOM SSR streaming
/// (`StreamBoundaryView` + `NvStreamSlot`), per-boundary `NV0Q` v2 handle attribution
/// ([`BoundaryQuerySet`]), and client/native interactive suspense + [`ErrorBoundary`] recovery.
pub struct QuerySuspense {
    id: Option<String>,
    children: ChildrenFactory,
    fallback: FallbackFactory,
    error_fallback: ErrorFallbackFactory,
    on_error: Option<OnErrorFn>,
    on_reset: Option<OnResetFn>,
}

impl QuerySuspense {
    /// Creates a [`QuerySuspense`] wrapping `children` with `fallback` (rendered inside
    /// `NvStreamSlot` while suspended).
    pub fn new<V, FV>(
        children: impl Fn() -> V + 'static,
        fallback: impl Fn() -> FV + 'static,
    ) -> Self
    where
        V: View + 'static,
        FV: View + 'static,
    {
        Self {
            id: None,
            children: Box::new(move || AnyView::new(children())),
            fallback: Box::new(move || AnyView::new(fallback())),
            error_fallback: Box::new(|report, _reset| {
                AnyView::new(Text(format!("Error: {}", report.message)))
            }),
            on_error: None,
            on_reset: None,
        }
    }

    /// Sets an explicit `data-nv-suspense` / `data-nv-stream-slot` ID (sanitized automatically).
    #[inline]
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Sets the fallback view rendered when an error is caught by the boundary's [`ErrorBoundary`].
    pub fn error_fallback<EV: View + 'static>(
        mut self,
        f: impl Fn(UiErrorReport, ErrorBoundaryReset) -> EV + 'static,
    ) -> Self {
        self.error_fallback = Box::new(move |report, reset| AnyView::new(f(report, reset)));
        self
    }

    /// Registers an error observer invoked with `&UiErrorReport` after
    /// `BoundaryQuerySet::retain_live_as_errored()` and before child scope disposal.
    pub fn on_error(mut self, f: impl Fn(&UiErrorReport) + 'static) -> Self {
        self.on_error = Some(Box::new(f));
        self
    }

    /// Registers a reset observer invoked after boundary handles are invalidated.
    pub fn on_reset(mut self, f: impl Fn(u32) + 'static) -> Self {
        self.on_reset = Some(Box::new(f));
        self
    }
}

impl View for QuerySuspense {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let parent_scope = current_scope_id();
        let Some(qs_scope) = create_child_scope(parent_scope) else {
            return;
        };

        in_scope(qs_scope, || {
            let bridge = try_use_context::<QueryBridge>();
            let registry = try_use_context::<SsrBoundaryRegistry>();
            let in_deferred = try_use_context::<InDeferredSuspense>().is_some_and(|d| d.0);
            let is_ssr = registry.is_some()
                || bridge
                    .as_ref()
                    .is_some_and(|b| b.client().mode() == QueryMode::Ssr);

            let nested_ssr = is_ssr && in_deferred;
            let slot_id = if let Some(ref reg) = registry {
                reg.allocate_slot_id(self.id.as_deref())
            } else if let Some(ref b) = bridge {
                b.allocate_suspense_id(self.id.as_deref())
            } else {
                SuspenseIdAllocator::default().allocate(self.id.as_deref())
            };

            let (boundary_handles, boundary_key) = if nested_ssr {
                let enclosing = try_use_context::<BoundaryQuerySet>().unwrap_or_default();
                (enclosing, None)
            } else {
                let (key, handles) = match registry {
                    Some(ref reg) => {
                        let (key, handles) = reg.register(slot_id.clone());
                        (Some(key), handles)
                    }
                    None => (None, BoundaryQuerySet::new()),
                };
                provide_context_in_scope(qs_scope, handles.clone());
                if is_ssr {
                    provide_context_in_scope(qs_scope, InDeferredSuspense(true));
                }
                (handles, key)
            };

            let bridge_for_reset = bridge.clone();
            let handles_for_err = boundary_handles.clone();
            let handles_for_reset = boundary_handles;
            let user_on_error = self.on_error;
            let user_on_reset = self.on_reset;

            let reset_cb = Callback::new_in_scope(qs_scope, move |reset_count: u32| {
                invalidate_boundary_handles(&bridge_for_reset, &handles_for_reset);
                if let Some(ref cb) = user_on_reset {
                    cb(reset_count);
                }
            });

            let error_boundary = ErrorBoundary::new(self.children, self.error_fallback)
                .on_error(move |report| {
                    handles_for_err.retain_live_as_errored();
                    if let Some(ref cb) = user_on_error {
                        cb(report);
                    }
                })
                .on_reset(reset_cb);

            if nested_ssr {
                StreamBoundaryView::new(slot_id)
                    .child(error_boundary)
                    .mount(cx, target);
                return;
            }

            let slot_id_for_fb = slot_id.clone();
            let slot_id_for_guard = slot_id.clone();
            let registry_for_suspend = registry;
            let fallback_fn = self.fallback;

            StreamBoundaryView::new(slot_id)
                .child(
                    SuspenseBoundary::new(error_boundary, move || {
                        StreamBoundaryView::for_slot(
                            slot_id_for_fb.clone(),
                            StreamSlotRole::Output,
                        )
                        .with(QuerySuspenseSlotGuard {
                            expected_slot_id: slot_id_for_guard.clone(),
                        })
                        .children((fallback_fn)())
                    })
                    .on_suspend(move |ctx| {
                        if let (Some(reg), Some(key)) = (&registry_for_suspend, boundary_key) {
                            reg.attach_suspense_context(key, ctx.clone());
                        }
                    }),
                )
                .mount(cx, target);
        });
    }
}

fn invalidate_boundary_handles(bridge: &Option<QueryBridge>, handles: &BoundaryQuerySet) {
    let list = handles.handles();
    if let Some(b) = bridge
        && !list.is_empty()
    {
        b.client().invalidate_handles(&list);
    }
    handles.clear_errored();
}
