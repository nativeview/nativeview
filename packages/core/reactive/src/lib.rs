//! Pure, `!Send`, `NodeStore`-native Push-Pull reactive kernel for Native View Engine.
//!
//! `nativeview-reactive` powers Native View Engine's zero-VDOM reactivity with owner-qualified
//! `Copy` handles, glitch-free Push-Pull memos, deterministic two-wave effects, stack-local 3-phase
//! scope disposal, a flat byte/word [`StateSlab`] with verbatim snapshots and 3-way hot-reload
//! merging, and cross-thread [`SharedAtom`] / [`SharedSignal`] bridges. Most applications access
//! these APIs through the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate
//! (`nativeview::reactive` / `nativeview::prelude::*`).
//!
//! ![Native View Engine Reactivity Flow](https://nativeview.org/assets/docs/reactivity-flow.svg)
//!
//! ## Quick Start
//!
//! Create a [`ReactiveRuntime`], allocate fine-grained [`Signal`]s, derive glitch-free [`Memo`]s,
//! and react to updates with [`create_effect`]:
//!
//! ```rust
//! use std::cell::Cell;
//! use std::rc::Rc;
//! use nativeview_reactive::{create_effect, FlushMode, Memo, ReactiveRuntime, Signal};
//!
//! let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
//! rt.run(|| {
//!     let count = Signal::new(2i32);
//!     let doubled = Memo::new(move || count.get() * 2);
//!
//!     let seen = Rc::new(Cell::new(0i32));
//!     let seen_cb = Rc::clone(&seen);
//!     create_effect(move || {
//!         seen_cb.set(doubled.get());
//!     });
//!     assert_eq!(seen.get(), 4);
//!
//!     count.set(21);
//!     assert_eq!(seen.get(), 42);
//! });
//! ```
//!
//! Persist and restore [`StateSlab`] state verbatim across reloads or restarts:
//!
//! ```rust
//! use nativeview_reactive::{FlushMode, ReactiveRuntime, Signal};
//!
//! let rt1 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
//! let snapshot = rt1.run(|| {
//!     let theme = Signal::persisted("theme", String::from("light"));
//!     theme.set(String::from("dark"));
//!     rt1.dump_persisted_state()
//! });
//!
//! let rt2 = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
//! rt2.load_state_snapshot(&snapshot).expect("valid snapshot");
//! rt2.run(|| {
//!     let restored = Signal::persisted("theme", String::from("light"));
//!     restored.with_view(|s| assert_eq!(s, "dark"));
//! });
//! ```
//!
//! ## Key Types & Modules
//!
//! - [`ReactiveRuntime`] & [`FlushMode`] — thread-local runtime owning scopes, signals, memos, effects, and async tasks.
//! - [`Signal`], [`LocalSignal`], [`StoredValue`], [`ReadSignal`], [`WriteSignal`], & [`CopyProp`] — owner-qualified `Copy` reactive handles.
//! - [`Memo`], [`create_effect`], [`batch`], [`untrack`], & [`flush`] — glitch-free Push-Pull dependency graph and deterministic flushes.
//! - [`StateSlab`], [`FlatState`], & [`FlatStateOwned`] — pointer-free flat word/byte state storage with `XXH64` snapshots and 3-way hot-reload merge.
//! - [`ScopeId`], [`create_child_scope`], [`dispose_scope`], [`provide_context`], & [`on_cleanup`] — deterministic hierarchical ownership.
//! - [`spawn`], [`SurfaceWaker`], & [`Task`] — scope-owned `!Send` async executor.
//! - [`ErrorContext`], [`SuspenseContext`], & [`SuspendGuard`] — error and suspense boundaries.
//! - [`SharedAtom`], [`SharedSignal`], & [`SharedAtomBridge`] — lock-free cross-thread / cross-surface reactive state.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

extern crate self as nativeview_reactive;

pub mod boundary;
#[cfg(feature = "devtools")]
pub mod devtools;
pub mod effect;
pub mod executor;
pub mod ids;
pub mod local_slab;
pub mod memo;
#[cfg(feature = "origins")]
mod origins;
pub mod runtime;
pub mod scope;
pub mod shared;
pub mod signal;
pub mod slot_triggers;
pub mod state_slab;
pub mod store;
mod wave_queue;

pub use boundary::{
    catch_boundary_panic, find_absorbable_error_context, throw_error, throw_ui_error, ui_error,
    CapturedError, ErrorBoundaryReset, ErrorContext, SuspendGuard, SuspenseContext,
    SuspenseRegistry, UiError, UiErrorReport,
};
pub use effect::{
    batch, create_effect, create_effect_in_scope, create_effect_with_payload,
    create_effect_with_payload_in_scope, flush, flush_with_payload, untrack, FlushResult,
    MAX_FLUSH_ROUNDS,
};
pub use executor::{
    register_drain_hook, spawn, spawn_in_scope, SurfaceWaker, Task, WaitForWork,
};
pub use ids::{DrainHookId, EffectId, ReactiveError, ScopeId, TaskId};
pub use local_slab::{use_local_from, use_rehydrated, ReadGuard, Rehydrate, CHUNK};
pub use memo::{Memo, MemoState};
pub use runtime::{
    ancestor_owner_will_run, current_surface_waker, effect_direct_dep_version_sum,
    effect_dirty_count, effect_will_run, has_current_runtime, has_pending_ancestor_owner,
    has_pending_payload_ancestor_owner, has_pending_wave_effects, in_scope, is_effect_pending,
    is_payloadless_flush, on_post_mount, scope_fault_epoch, with_component_mount, BatchGuard,
    ComponentMountGuard, EnterGuard, FlushMode, ReactiveRuntime, RuntimeHandle, ScopeGuard,
    UntrackGuard, UntrackedReadWarning,
};
pub use scope::{
    create_child_scope, create_child_scope_at, create_keyed_child_scope, current_scope_id,
    current_scope_is_faulted, dispose_scope, parent_scope_of,
    dispose_scope_with_payload, dump_scope_subtree, is_scope_active, is_scope_alive,
    is_scope_faulted, on_activate, on_activate_in_scope, on_cleanup, on_cleanup_in_scope,
    on_deactivate, on_deactivate_in_scope, on_node_cleanup, on_node_cleanup_in_scope,
    provide_context, provide_context_in_scope, provides_context, set_scope_activity, try_is_scope_alive,
    try_use_context, use_is_active,
    with_context, with_scope_snapshot, ChildPlace, NodeCleanupFn, ScopeActivity, ScopeState,
};
pub use shared::{
    use_shared_atom, use_shared_signal, SharedAtom, SharedAtomBridge, SharedAtomHandle,
    SharedReadGuard, SharedSignal, SharedSignalHandle,
};
pub use signal::{
    Callback, CopyProp, ErasedReadHandle, LocalSignal, ReadSignal, Signal, StoredValue, Trigger,
    WriteSignal,
};
pub use slot_triggers::{notify_triggers, SlotTriggerTable};
pub use nativeview_abi::{
    attach_place_remap, FilePlaceRemap, PlaceHunk, PlaceRemap, RemappedPlace,
};
pub use state_slab::{
    callsite_slot_key, combine_type_tag, diff_state_snapshots, inspect_state_snapshot,
    merge_three_way, slot_key, FlatRes, FlatSlice, FlatSliceIter, FlatState, FlatStateOwned,
    FlatStr, FlatVec, HydrationReport, MergeOutcome, ParsedStateSnapshot, SlabConflictPolicy,
    SlabData, SlotChange, SlotChangeKind, SlotHeader, SnapshotDiff, SnapshotError,
    SnapshotSummary, StateSlab, WordCount, MAX_ZST_VEC_LEN, SLOT_HEADER_BYTES, SLOT_LIVE,
    SLOT_PERSIST,
    SLOT_STORAGE_BYTES, SLOT_VOLATILE, SNAPSHOT_HEADER_BYTES, SNAPSHOT_MAGIC, SNAPSHOT_VERSION,
};
pub use store::{FieldSignal, ReactiveStore};
