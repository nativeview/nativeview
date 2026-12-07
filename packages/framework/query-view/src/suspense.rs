//! Portable [`QuerySuspense`] streaming boundary, per-boundary [`BoundaryQuerySet`] handle
//! attribution, nested-SSR [`InDeferredSuspense`] guard, and server-side [`SsrBoundaryRegistry`].
//!
//! Emits a dedicated `data-nv-suspense` wrapper `Node` (`StreamBoundaryView`) as the sole
//! `parent_node_id` owning `StreamSlot` as its direct child (with debug assertion enforcing no
//! external sibling regions share `data-nv-suspense`), and preserves
//! [`BoundaryQuerySet::retain_live_as_errored`] before `ErrorBoundary` scope disposal.

use core::ops::Deref;

use nativeview_query::QueryMode;
pub use nativeview_query::{
    BoundaryKey, BoundaryQuerySet, InDeferredSuspense, SuspenseIdAllocator,
};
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

/// Metadata tracked per top-level streaming [`QuerySuspense`] boundary inside
/// [`SsrBoundaryRegistry`].
pub type SsrBoundaryEntry = nativeview_query::SsrBoundaryEntry<SuspenseContext>;

/// Optional server-only context injected on `ScopeId::ROOT` by `nativeview-ssr` to coordinate
/// out-of-order streaming `QuerySuspense` boundaries (`None` on client/desktop).
#[derive(Clone)]
pub struct SsrBoundaryRegistry(nativeview_query::SsrBoundaryRegistry<SuspenseContext>);

impl Default for SsrBoundaryRegistry {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl SsrBoundaryRegistry {
    /// Creates an empty SSR streaming boundary registry wired to `SuspenseContext::is_suspended`.
    #[inline]
    pub fn new() -> Self {
        Self(nativeview_query::SsrBoundaryRegistry::new(
            SuspenseContext::is_suspended,
        ))
    }
}

impl Deref for SsrBoundaryRegistry {
    type Target = nativeview_query::SsrBoundaryRegistry<SuspenseContext>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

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
                    "QuerySuspense StreamSlot `{expected}` must be a direct child of its dedicated data-nv-suspense wrapper Node"
                );
                if let Some(p) = parent {
                    let children = store.children(p);
                    debug_assert!(
                        children.len() == 1 && children[0] == node,
                        "QuerySuspense data-nv-suspense wrapper `{expected}` must have StreamSlot as its sole direct child while suspended (no external sibling regions may share data-nv-suspense)"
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
/// (`StreamBoundaryView` + `StreamSlot`), per-boundary `NV0Q` v2 handle attribution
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
    /// `StreamSlot` while suspended).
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
                handles_for_reset
                    .invalidate_on_client(bridge_for_reset.as_ref().map(QueryBridge::client));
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
