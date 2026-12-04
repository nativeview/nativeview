//! Pure, `!Send`, `NodeStore`-native Push-Pull reactive kernel (`nativeview-reactive`).
//!
//! - Flat-slab-first [`StateSlab`] (`Signal<T: FlatState>`) with verbatim snapshot dump,
//!   XXH64 checksum validation, zero-copy adoption, and pre-mount 3-way hot-reload merge.
//! - Opt-out chunked refcounted slabs (`LocalSignal<T>`, `StoredValue<T>`, [`ReadGuard<T>`],
//!   [`Rehydrate`], [`use_local_from`]).
//! - Glitch-free Push-Pull [`Memo<T>`] (`EvalGuard`), deterministic two-wave ping-pong
//!   [`create_effect`] / [`flush`], [`ReactiveStore`] / [`FieldSignal<F>`].
//! - Stack-local 3-phase panic-isolated [`dispose_scope`], [`Callback<In, Out>`], typed context.
//! - Scope-owned `!Send` [`spawn`] / [`spawn_in_scope`] executor, race-free [`SurfaceWaker`],
//!   [`ErrorContext`] / [`SuspenseContext`], and unified [`SharedAtom<T>`] / [`SharedSignal<T>`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod boundary;
pub mod effect;
pub mod executor;
pub mod ids;
pub mod local_slab;
pub mod memo;
pub mod runtime;
pub mod scope;
pub mod shared;
pub mod signal;
pub mod slot_triggers;
pub mod state_slab;
pub mod store;

pub use boundary::{
    catch_boundary_panic, throw_error, throw_ui_error, ui_error, CapturedError, ErrorBoundaryReset,
    ErrorContext, SuspendGuard, SuspenseContext, SuspenseRegistry, UiError, UiErrorReport,
};
pub use effect::{
    batch, create_effect, create_effect_in_scope, create_effect_with_payload,
    create_effect_with_payload_in_scope, flush, flush_with_payload, untrack, FlushResult,
    MAX_FLUSH_PASSES,
};
pub use executor::{
    register_drain_hook, spawn, spawn_in_scope, SurfaceWaker, Task, WaitForWork,
};
pub use ids::{DrainHookId, EffectId, ReactiveError, ScopeId, TaskId};
pub use local_slab::{use_local_from, use_rehydrated, ReadGuard, Rehydrate, CHUNK};
pub use memo::{Memo, MemoState};
pub use runtime::{
    current_surface_waker, has_current_runtime, in_scope, on_post_mount, with_component_mount,
    BatchGuard, ComponentMountGuard, EnterGuard, FlushMode, ReactiveRuntime, ScopeGuard,
    UntrackGuard, UntrackedReadWarning,
};
pub use scope::{
    create_child_scope, current_scope_id, current_scope_is_faulted, dispose_scope,
    dispose_scope_with_payload, is_scope_alive, is_scope_faulted, on_cleanup, on_cleanup_in_scope,
    on_node_cleanup, on_node_cleanup_in_scope, provide_context, provide_context_in_scope,
    try_use_context, with_context, NodeCleanupFn, ScopeState,
};
pub use shared::{
    use_shared_atom, use_shared_signal, SharedAtom, SharedAtomBridge, SharedAtomHandle,
    SharedReadGuard, SharedSignal, SharedSignalHandle,
};
pub use signal::{
    Callback, CopyProp, LocalSignal, ReadSignal, Signal, StoredValue, Trigger, WriteSignal,
};
pub use slot_triggers::{notify_triggers, SlotTriggerTable};
pub use state_slab::{
    callsite_slot_key, combine_type_tag, merge_three_way, slot_key, FlatRes, SlabConflictPolicy,
    FlatSlice, FlatSliceIter, FlatState, FlatStateOwned, FlatStr, FlatVec, HydrationReport,
    MergeOutcome, SlabData, SlotHeader, SnapshotError, StateSlab, MAX_ZST_VEC_LEN,
    SLOT_HEADER_BYTES, SLOT_LIVE, SLOT_PERSIST, SLOT_STORAGE_BYTES, SLOT_VOLATILE,
    SNAPSHOT_HEADER_BYTES, SNAPSHOT_MAGIC, SNAPSHOT_VERSION,
};
pub use store::{FieldSignal, ReactiveStore};
