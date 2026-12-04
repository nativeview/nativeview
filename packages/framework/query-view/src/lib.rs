//! Zero-Dioxus reactive query/action hooks, detached `Trigger` slot bridge, portable
//! [`QuerySuspense`] streaming boundary with RAII `SuspendGuard`, and progressive [`ActionForm`]
//! built on [`nativeview_query`], [`nativeview_reactive`], [`nativeview_view`], and
//! [`nativeview_web_html`].
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod action_form;
pub mod action_hooks;
pub mod bridge;
pub mod hooks;
pub mod suspense;

pub mod sleep {
    pub use nativeview_query::sleep::{SleepCallback, SleepHandle};
    pub use nativeview_timer::default_sleep_callback;
}

pub use action_form::{use_action_form, ActionForm, UseActionForm};
pub use action_hooks::{use_action, UseAction};
pub use bridge::{
    erased_query_client_with_clock, DynTransport, ErasedQueryClient, QueryBridge,
    QueryClientProvider,
};
#[cfg(not(target_arch = "wasm32"))]
pub use bridge::{erased_query_client, erased_ssr_query_client};
pub use hooks::{use_query, use_query_client, use_query_with, QueryOutcome, UseQuery};
pub use nativeview_query::{DehydrateCursor, DehydrateError};
pub use nativeview_reactive::{ErrorBoundaryReset, UiError, UiErrorReport};
pub use sleep::{default_sleep_callback, SleepCallback, SleepHandle};
pub use suspense::{
    BoundaryKey, BoundaryQuerySet, InDeferredSuspense, QuerySuspense, SsrBoundaryEntry,
    SsrBoundaryRegistry, NV_SUSPENSE_ATTR,
};

pub mod prelude {
    pub use crate::action_form::{use_action_form, ActionForm, UseActionForm};
    pub use crate::action_hooks::{use_action, UseAction};
    pub use crate::bridge::{
        erased_query_client_with_clock, DynTransport, ErasedQueryClient, QueryBridge,
        QueryClientProvider,
    };
    #[cfg(not(target_arch = "wasm32"))]
    pub use crate::bridge::{erased_query_client, erased_ssr_query_client};
    pub use crate::hooks::{use_query, use_query_client, use_query_with, QueryOutcome, UseQuery};
    pub use crate::sleep::{default_sleep_callback, SleepCallback, SleepHandle};
    pub use crate::suspense::{
        BoundaryKey, BoundaryQuerySet, InDeferredSuspense, QuerySuspense, SsrBoundaryEntry,
        SsrBoundaryRegistry, NV_SUSPENSE_ATTR,
    };
    pub use nativeview_query::{DehydrateCursor, DehydrateError};
    pub use nativeview_reactive::{ErrorBoundaryReset, UiError, UiErrorReport};
}
