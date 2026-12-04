//! Portable `<QuerySuspense>` streaming boundary, per-boundary [`BoundaryQuerySet`] handle
//! attribution, nested-SSR [`InDeferredSuspense`] guard, and server-side [`SsrBoundaryRegistry`].

use core::ops::Deref;

use dioxus_core::{
    provide_context, try_consume_context, use_hook, Element, EventHandler, SuspenseBoundary,
    SuspenseContext,
};
use dioxus_core_macro::{component, Props};
use nativeview_dioxus::prelude::dioxus_elements;
use nativeview_dioxus::rsx;
use nativeview_dioxus::{ErrorBoundary, ErrorFallback, UiErrorReport};
use nativeview_query::QueryMode;
pub use nativeview_query::{
    BoundaryKey, BoundaryQuerySet, InDeferredSuspense, SuspenseIdAllocator,
};
pub use nativeview_web_html::NV_SUSPENSE_ATTR;
use nativeview_web_html::{suspense_boundary_attr, NvStreamSlot};

use crate::bridge::DioxusQueryBridge;

/// Metadata tracked per top-level streaming [`QuerySuspense`] boundary inside
/// [`SsrBoundaryRegistry`].
pub type SsrBoundaryEntry = nativeview_query::SsrBoundaryEntry<SuspenseContext>;

/// Optional server-only context injected on `ScopeId::ROOT` by `nativeview-ssr` to coordinate
/// out-of-order streaming `<QuerySuspense>` boundaries (`None` on client/desktop).
#[derive(Clone)]
pub struct SsrBoundaryRegistry(nativeview_query::SsrBoundaryRegistry<SuspenseContext>);

impl Default for SsrBoundaryRegistry {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl SsrBoundaryRegistry {
    #[inline]
    pub fn new() -> Self {
        Self(nativeview_query::SsrBoundaryRegistry::new(
            SuspenseContext::has_suspended_tasks,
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

/// Portable query suspense + error boundary uniting Declarative Shadow DOM SSR streaming
/// ([`NvStreamSlot`]), per-boundary `NV0Q` v2 handle attribution ([`BoundaryQuerySet`]), and
/// client/native interactive suspense + [`ErrorBoundary`] recovery.
#[component]
pub fn QuerySuspense(
    #[props(default)] id: Option<String>,
    fallback: Element,
    #[props(into, default)] error_fallback: ErrorFallback,
    #[props(default)] on_error: Option<EventHandler<UiErrorReport>>,
    #[props(default)] on_reset: Option<EventHandler<u32>>,
    children: Element,
) -> Element {
    let bridge = try_consume_context::<DioxusQueryBridge>();
    let registry = try_consume_context::<SsrBoundaryRegistry>();
    let in_deferred = try_consume_context::<InDeferredSuspense>().is_some_and(|d| d.0);
    let is_ssr = registry.is_some()
        || bridge
            .as_ref()
            .is_some_and(|b| b.client().mode() == QueryMode::Ssr);

    // `InDeferredSuspense(true)` is only ever provided by an outer SSR `<QuerySuspense>`, which
    // always provides its `BoundaryQuerySet` alongside, so a nested SSR boundary records into the
    // outer boundary's set.
    let nested_ssr = is_ssr && in_deferred;
    let (slot_id, boundary_handles, boundary_key) = use_hook(|| {
        let resolved_id = if let Some(ref reg) = registry {
            reg.allocate_slot_id(id.as_deref())
        } else if let Some(ref b) = bridge {
            b.allocate_suspense_id(id.as_deref())
        } else {
            SuspenseIdAllocator::default().allocate(id.as_deref())
        };
        if nested_ssr {
            let enclosing = try_consume_context::<BoundaryQuerySet>().unwrap_or_default();
            return (resolved_id, enclosing, None);
        }
        let (key, handles) = match registry {
            Some(ref reg) => {
                let (key, handles) = reg.register(resolved_id.clone());
                (Some(key), handles)
            }
            None => (None, BoundaryQuerySet::new()),
        };
        provide_context(handles.clone());
        if is_ssr {
            provide_context(InDeferredSuspense(true));
        }
        (resolved_id, handles, key)
    });

    let bridge_for_reset = bridge.clone();
    let handles_for_err = boundary_handles.clone();
    let handles_for_reset = boundary_handles.clone();

    // Nested `<QuerySuspense>` during SSR: NEVER emit a nested `NvStreamSlot` (unprojectable in
    // Declarative Shadow DOM). Suspension bubbles directly to the outer boundary's
    // `SuspenseContext` so the outer boundary resolves atomically once its entire subtree settles
    // while preserving local error isolation.
    if nested_ssr {
        return rsx! {
            view {
                nv_table: suspense_boundary_attr(slot_id.clone()),
                ErrorBoundary {
                    fallback: error_fallback,
                    on_error: move |report: UiErrorReport| {
                        handles_for_err.retain_live_as_errored();
                        if let Some(cb) = on_error {
                            cb.call(report);
                        }
                    },
                    on_reset: move |reset_count: u32| {
                        handles_for_reset
                            .invalidate_on_client(bridge_for_reset.as_ref().map(DioxusQueryBridge::client));
                        if let Some(cb) = on_reset {
                            cb.call(reset_count);
                        }
                    },
                    {children}
                }
            }
        };
    }

    let slot_id_for_fb = slot_id.clone();
    let registry_for_fb = registry.clone();

    rsx! {
        view {
            nv_table: suspense_boundary_attr(slot_id.clone()),
            SuspenseBoundary {
                fallback: move |ctx: SuspenseContext| {
                    if let (Some(reg), Some(key)) = (&registry_for_fb, boundary_key) {
                        reg.attach_suspense_context(key, ctx);
                    }
                    rsx! {
                        NvStreamSlot {
                            slot_id: slot_id_for_fb.clone(),
                            {fallback.clone()}
                        }
                    }
                },
                ErrorBoundary {
                    fallback: error_fallback,
                    on_error: move |report: UiErrorReport| {
                        handles_for_err.retain_live_as_errored();
                        if let Some(cb) = on_error {
                            cb.call(report);
                        }
                    },
                    on_reset: move |reset_count: u32| {
                        handles_for_reset
                            .invalidate_on_client(bridge_for_reset.as_ref().map(DioxusQueryBridge::client));
                        if let Some(cb) = on_reset {
                            cb.call(reset_count);
                        }
                    },
                    {children}
                }
            }
        }
    }
}
