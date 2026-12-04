#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod actions;
pub mod engine;
pub mod erased;
pub mod fetch;
pub mod hydrate;
pub mod invalidation;
pub mod optimistic;
pub mod slab;
pub mod sleep;
pub mod slot_tasks;
pub(crate) mod state;
pub mod suspense;
pub mod types;

pub use engine::{DehydrateError, QueryClient, WakeCallback};
#[cfg(not(target_arch = "wasm32"))]
pub use erased::{erased_query_client, erased_ssr_query_client};
pub use erased::{
    erased_query_client_with_clock, fetch_query_handle_with_retry, DynTransport, ErasedQueryClient,
    OptimisticDropGuard,
};
pub use hydrate::{nv0q_entry_count, DehydrateCursor};
pub use optimistic::{OptimisticHandle, OptimisticTx};
pub use slab::{QueryMeta, QuerySlotId};
pub use sleep::{SleepCallback, SleepHandle};
pub use slot_tasks::{SlotTaskEntry, SlotTaskTable};
pub use suspense::{
    sanitize_slot_id, BoundaryHookRecord, BoundaryKey, BoundaryQuerySet, InDeferredSuspense,
    SsrBoundaryEntry, SsrBoundaryRegistry, SuspenseIdAllocator,
};
#[cfg(not(target_arch = "wasm32"))]
pub use types::SystemClock;
pub use types::{
    Clock, FetchTicket, ManualClock, MutationId, QueryClientConfig, QueryHandle, QueryMode,
    QueryOptions, QuerySnapshot, Shared,
};
