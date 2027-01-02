//! Uniform zero-alloc [`EventRegistry`], HRTB [`EventListener`], [`EventCx`], and borrowed
//! [`DragPayloadView`].

mod capture;
mod contact;
mod cx;
mod dispatch;
mod focus_within;
mod frame;
mod frame_job;
mod listeners;
mod modifiers;
mod notice;
mod post_dispatch;

use std::any::Any;
use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{
    DragPayload, EventBatchBuf, EventEnum, EventId, EventSet, InteractionEvent, LayoutEvent, ValidatedEvent,
};
use nativeview_engine::ext::input::{
    InputChain, InputHookId, InputInterceptor, InputKinds, InputPriority, ScrollKinds,
};
use nativeview_engine::tracker::PointerCaptureRequests;
use nativeview_reactive::ScopeId;
use nativeview_store::{HasEvents, NodeId, NodeSlotTable, NvTable, TableKey, Transaction};
use nativeview_tables::tables::{Interaction, Layout, MenuInputs};
use smallvec::SmallVec;

pub use contact::{ContactFollower, PointerContact};
pub use cx::{DragPayloadView, EventCx, ViewInputCtx};
pub use focus_within::FocusWithin;
pub use frame::ViewFrameTick;
pub(crate) use frame_job::FrameJobs;
pub use frame_job::{
    FrameJob, FrameJobHandle, FrameRank, FrameShare, FrameStep, create_deferred_effect,
    register_frame_job,
};
pub use modifiers::{ContextMenuModifier, CustomEventModifier, RawEventModifier, TypedEventModifier};
pub use nativeview_engine::ext::gesture::ContactNotice;
pub use notice::ContactWatcher;
pub use post_dispatch::{
    PostDispatchHookId, PostDispatchModifier, ReconcileEndModifier, on_dispatch_batch_end,
    on_reconcile_end,
};

/// Uniform HRTB event listener signature receiving `&mut EventCx<'_, ValidatedEvent<'_>>` with
/// zero per-event wrapper allocations.
pub type EventListener = Rc<dyn for<'a, 'b> Fn(&mut EventCx<'a, ValidatedEvent<'b>>)>;

/// Boxed pre-dispatch [`InputInterceptor`] (X1) installed on [`EventRegistry`] /
/// [`crate::ReactiveSurface`].
pub type ViewInputInterceptor = dyn for<'a> InputInterceptor<ViewInputCtx<'a>>;

pub use listeners::ListenerToken;
pub(crate) use listeners::{
    CustomListenerBucket, ListenerBucket, NodeListeners, PassiveSubscription, RegisteredListener,
    SyncListenersFn,
};
use listeners::{sync_typed_listeners, sync_typed_listeners_if_attached};

/// Per-surface event listener registry backed by `NodeSlotTable<NodeListeners>` with zero-alloc
/// stack bubbling, automatic `T::LISTENERS` synchronization, and reusable re-entrant buffering.
#[derive(Default)]
pub struct EventRegistry {
    pub(crate) nodes: NodeSlotTable<NodeListeners>,
    pub(crate) global_key_targets: Vec<NodeId>,
    pub(crate) interceptors: InputChain<ViewInputInterceptor>,
    interceptor_keys: SmallVec<[u64; 4]>,
    surface_state: SmallVec<[(u64, Rc<dyn Any>); 2]>,
    contact_watchers: SmallVec<[(u64, ContactWatcher); 1]>,
    frame_ticks: frame::FrameTicks,
    pub(crate) frame_jobs: FrameJobs,
    next_token: u64,
    pub(crate) drag_scratch: DragPayload,
    pub(crate) reentrant_buf: EventBatchBuf,
    pub(crate) drain_buf: EventBatchBuf,
    /// Zero until a host supplies the surface's gesture settings.
    pub(crate) touch_slop_dp: f32,
    pub(crate) capture_requests: PointerCaptureRequests,
    /// The app-side pending capture of every pointer (`EventCx::has_pointer_capture`).
    pub(crate) pointer_captures: capture::CaptureMirror,
    pub(crate) post_dispatch: post_dispatch::PostDispatchQueue,
    pub(crate) dispatching: bool,
    pub(crate) close_request: bool,
    pub(crate) default_prevented: bool,
    pub(crate) key_outcome: nativeview_abi::KeyOutcome,
    pub(crate) reentrant_overflow_count: u64,
}

impl EventRegistry {
    /// Creates an empty [`EventRegistry`].
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a pre-dispatch [`ViewInputInterceptor`] (X1) for `kinds` at `priority`.
    pub fn add_input_interceptor_with_priority(
        &mut self,
        kinds: InputKinds,
        priority: InputPriority,
        interceptor: Box<ViewInputInterceptor>,
    ) -> InputHookId {
        self.interceptors
            .push_with_priority(kinds, priority, interceptor)
    }

    /// Registers a pre-dispatch [`ViewInputInterceptor`] (X1) for both interaction `kinds` and
    /// `scroll_kinds` at `priority`.
    pub fn add_input_interceptor_with_scroll_kinds(
        &mut self,
        kinds: InputKinds,
        scroll_kinds: ScrollKinds,
        priority: InputPriority,
        interceptor: Box<ViewInputInterceptor>,
    ) -> InputHookId {
        self.interceptors
            .push_with_scroll_kinds(kinds, scroll_kinds, priority, interceptor)
    }

    /// Registers a keyed pre-dispatch [`ViewInputInterceptor`] once per [`EventRegistry`].
    /// Subsequent calls with the same `key` are O(1) no-ops without invoking `make`.
    pub fn ensure_input_interceptor(
        &mut self,
        key: u64,
        kinds: InputKinds,
        priority: InputPriority,
        make: impl FnOnce() -> Box<ViewInputInterceptor>,
    ) -> bool {
        self.ensure_input_interceptor_with_scroll_kinds(
            key,
            kinds,
            ScrollKinds::EMPTY,
            priority,
            make,
        )
    }

    /// Registers a keyed pre-dispatch [`ViewInputInterceptor`] once per [`EventRegistry`]
    /// watching both interaction `kinds` and `scroll_kinds`.
    pub fn ensure_input_interceptor_with_scroll_kinds(
        &mut self,
        key: u64,
        kinds: InputKinds,
        scroll_kinds: ScrollKinds,
        priority: InputPriority,
        make: impl FnOnce() -> Box<ViewInputInterceptor>,
    ) -> bool {
        if self.interceptor_keys.contains(&key) {
            return false;
        }
        self.interceptor_keys.push(key);
        self.interceptors
            .push_with_scroll_kinds(kinds, scroll_kinds, priority, make());
        true
    }

    /// The surface-local state registered under `key`, created by `make` on first use (a
    /// capability module's modifiers and interceptor share it). `None` when `key` holds another
    /// type.
    pub fn surface_state<T: 'static>(
        &mut self,
        key: u64,
        make: impl FnOnce() -> T,
    ) -> Option<Rc<T>> {
        if let Some((_, state)) = self.surface_state.iter().find(|(k, _)| *k == key) {
            return Rc::clone(state).downcast().ok();
        }
        let state = Rc::new(make());
        self.surface_state
            .push((key, Rc::clone(&state) as Rc<dyn Any>));
        Some(state)
    }

    /// Removes a previously registered [`ViewInputInterceptor`].
    pub fn remove_input_interceptor(&mut self, id: InputHookId) -> bool {
        self.interceptors.remove(id).is_some()
    }

    /// Registers a scope-owned post-dispatch batch flush hook (invoked once per batch when marked).
    #[inline]
    pub fn add_post_dispatch_hook(
        &mut self,
        scope: ScopeId,
        handler: Rc<dyn Fn()>,
    ) -> PostDispatchHookId {
        self.post_dispatch.add(scope, handler)
    }

    /// Unregisters a previously registered post-dispatch batch flush hook.
    #[inline]
    pub fn remove_post_dispatch_hook(&mut self, id: PostDispatchHookId) -> bool {
        self.post_dispatch.remove(id)
    }

    fn alloc_token(&mut self) -> ListenerToken {
        self.next_token = self.next_token.wrapping_add(1).max(1);
        ListenerToken(self.next_token)
    }

    #[inline]
    fn layout_rect_extra_mask(table: TableKey, has_rect_observer: bool) -> u32 {
        if has_rect_observer && table == Layout::DESC.key {
            1u32 << LayoutEvent::Layout.event_id().raw()
        } else {
            0
        }
    }

    /// Registers a typed `HasEvents` listener on `node` and syncs `T::LISTENERS` in `tx`.
    #[inline]
    pub fn add_typed_listener<T: HasEvents>(
        &mut self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        event: T::Event,
        handler: EventListener,
        scope: ScopeId,
    ) -> ListenerToken {
        T::mark_events(EventSet::one(event));
        self.add_typed_listener_with_rect_observer::<T>(tx, node, event, handler, scope, false)
    }

    pub(crate) fn add_typed_listener_with_rect_observer<T: HasEvents>(
        &mut self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        event: T::Event,
        handler: EventListener,
        scope: ScopeId,
        has_rect_observer: bool,
    ) -> ListenerToken {
        let token = self.alloc_token();
        let table = T::DESC.key;
        let event_id = event.event_id();
        let sync_fn: SyncListenersFn = sync_typed_listeners::<T>;
        let mask = self.insert_bucket_listener(
            node,
            table,
            event_id,
            Some(sync_fn),
            RegisteredListener {
                token,
                scope,
                handler,
                menu_inputs: MenuInputs::ALL,
            },
        ) | Self::layout_rect_extra_mask(table, has_rect_observer);
        self.sync_row(tx, node, table, mask, sync_fn);
        token
    }

    /// Registers a listener for the requests for a context menu in `inputs` and tells the hosts.
    pub(crate) fn add_menu_listener(
        &mut self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        menu_inputs: MenuInputs,
        handler: EventListener,
        scope: ScopeId,
    ) -> ListenerToken {
        let token = self.alloc_token();
        let (table, event) = (Interaction::DESC.key, InteractionEvent::ContextMenu.event_id());
        let sync: SyncListenersFn = sync_typed_listeners::<Interaction>;
        let listener = RegisteredListener { token, scope, handler, menu_inputs };
        let mask = self.insert_bucket_listener(node, table, event, Some(sync), listener);
        self.sync_row(tx, node, table, mask, sync);
        token
    }

    /// Writes the listeners of `table` into the row of `node`, and the requests for a context menu
    /// that they take.
    fn sync_row(&self, tx: &mut Transaction<'_>, node: NodeId, table: TableKey, mask: u32, sync: SyncListenersFn) {
        sync(tx, node, mask);
        if table == Interaction::DESC.key
            && mask & (1 << InteractionEvent::ContextMenu.event_id().raw()) != 0
            && let Some(listeners) = self.nodes.get(node)
        {
            listeners.sync_menu_inputs(tx, node);
        }
    }

    /// Registers a passive host-event subscription for `(T, event)` without installing any
    /// listener callback (never sets `any_handled = true`). When `only_if_attached` is `true`,
    /// `T::LISTENERS` is only written if `node` already has table `T` attached.
    #[inline]
    pub fn add_passive_subscription<T: HasEvents>(
        &mut self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        event: T::Event,
        only_if_attached: bool,
    ) -> ListenerToken {
        T::mark_events(EventSet::one(event));
        let token = self.alloc_token();
        let table = T::DESC.key;
        let event_id = event.event_id();
        let sync_fn: SyncListenersFn = if only_if_attached {
            sync_typed_listeners_if_attached::<T>
        } else {
            sync_typed_listeners::<T>
        };
        let nl = if self.nodes.get(node).is_some() {
            match self.nodes.get_mut(node) {
                Some(v) => v,
                None => return token,
            }
        } else {
            self.nodes.insert(node, NodeListeners::default());
            match self.nodes.get_mut(node) {
                Some(v) => v,
                None => return token,
            }
        };
        nl.passive.push(PassiveSubscription {
            token,
            table,
            event: event_id,
            sync_fn,
        });
        let (mask, effective_sync) = nl.table_mask_and_sync(table);
        (effective_sync.unwrap_or(sync_fn))(tx, node, mask);
        token
    }

    /// Removes a passive host-event subscription by `token` and re-syncs `T::LISTENERS` unless
    /// `node_scope_disposing`.
    pub fn remove_passive_subscription(
        &mut self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        token: ListenerToken,
        node_scope_disposing: bool,
    ) {
        let Some(nl) = self.nodes.get_mut(node) else {
            return;
        };
        let mut resync: Option<(u32, SyncListenersFn)> = None;
        if let Some(pos) = nl.passive.iter().position(|p| p.token == token) {
            let removed = nl.passive.remove(pos);
            if !node_scope_disposing {
                let (mask, effective_sync) = nl.table_mask_and_sync(removed.table);
                resync = Some((mask, effective_sync.unwrap_or(removed.sync_fn)));
            }
        }
        if nl.is_empty() {
            let _ = self.nodes.remove(node);
        }
        if let Some((mask, sf)) = resync {
            sf(tx, node, mask);
        }
    }

    /// Registers a raw `(TableKey, EventId)` listener without requiring a static `HasEvents` type.
    pub fn add_raw_listener(
        &mut self,
        node: NodeId,
        table: TableKey,
        event: EventId,
        handler: EventListener,
        scope: ScopeId,
    ) -> ListenerToken {
        let token = self.alloc_token();
        let _ = self.insert_bucket_listener(
            node,
            table,
            event,
            None,
            RegisteredListener {
                token,
                scope,
                handler,
                menu_inputs: MenuInputs::ALL,
            },
        );
        token
    }

    /// Registers a named custom event listener (`NV_TABLE_CUSTOM`).
    pub fn add_custom_listener(
        &mut self,
        node: NodeId,
        name: Cow<'static, str>,
        handler: EventListener,
        scope: ScopeId,
    ) -> ListenerToken {
        let token = self.alloc_token();
        let reg = RegisteredListener {
            token,
            scope,
            handler,
            menu_inputs: MenuInputs::ALL,
        };
        if let Some(nl) = self.nodes.get_mut(node) {
            if let Some(bucket) = nl.custom.iter_mut().find(|b| b.name == name) {
                bucket.listeners.push(reg);
            } else {
                let mut listeners = SmallVec::new();
                listeners.push(reg);
                nl.custom.push(CustomListenerBucket { name, listeners });
            }
        } else {
            let mut listeners = SmallVec::new();
            listeners.push(reg);
            let mut nl = NodeListeners::default();
            nl.custom.push(CustomListenerBucket { name, listeners });
            self.nodes.insert(node, nl);
        }
        token
    }

    fn insert_bucket_listener(
        &mut self,
        node: NodeId,
        table: TableKey,
        event: EventId,
        sync_fn: Option<SyncListenersFn>,
        reg: RegisteredListener,
    ) -> u32 {
        let nl = if self.nodes.get(node).is_some() {
            match self.nodes.get_mut(node) {
                Some(v) => v,
                None => return 0,
            }
        } else {
            self.nodes.insert(node, NodeListeners::default());
            match self.nodes.get_mut(node) {
                Some(v) => v,
                None => return 0,
            }
        };
        if let Some(bucket) = nl
            .buckets
            .iter_mut()
            .find(|b| b.table == table && b.event == event)
        {
            if bucket.sync_fn.is_none() {
                bucket.sync_fn = sync_fn;
            }
            bucket.listeners.push(reg);
        } else {
            let mut listeners = SmallVec::new();
            listeners.push(reg);
            nl.buckets.push(ListenerBucket {
                table,
                event,
                sync_fn,
                listeners,
            });
        }
        nl.table_mask_and_sync(table).0
    }

    /// Removes one listener by `token` and updates `T::LISTENERS` unless `node_scope_disposing`.
    pub fn remove_listener(
        &mut self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        token: ListenerToken,
        node_scope_disposing: bool,
    ) {
        self.remove_listener_with_rect_observer(tx, node, token, node_scope_disposing, false);
    }

    pub(crate) fn remove_listener_with_rect_observer(
        &mut self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        token: ListenerToken,
        node_scope_disposing: bool,
        has_rect_observer: bool,
    ) {
        let Some(nl) = self.nodes.get_mut(node) else {
            return;
        };
        let mut resync: Option<(TableKey, u32, SyncListenersFn)> = None;
        for idx in 0..nl.buckets.len() {
            let b = &mut nl.buckets[idx];
            if let Some(pos) = b.listeners.iter().position(|l| l.token == token) {
                b.listeners.remove(pos);
                let table = b.table;
                let sync_fn = b.sync_fn;
                if b.listeners.is_empty() {
                    nl.buckets.remove(idx);
                }
                if !node_scope_disposing && let Some(sf) = sync_fn {
                    let (mask, _) = nl.table_mask_and_sync(table);
                    let mask = mask | Self::layout_rect_extra_mask(table, has_rect_observer);
                    resync = Some((table, mask, sf));
                }
                break;
            }
        }
        if resync.is_none() {
            for idx in 0..nl.custom.len() {
                let b = &mut nl.custom[idx];
                if let Some(pos) = b.listeners.iter().position(|l| l.token == token) {
                    b.listeners.remove(pos);
                    if b.listeners.is_empty() {
                        nl.custom.remove(idx);
                    }
                    break;
                }
            }
        }
        if nl.is_empty() {
            let _ = self.nodes.remove(node);
        }
        if let Some((table, mask, sf)) = resync {
            self.sync_row(tx, node, table, mask, sf);
        }
    }

    /// Re-attaches `T::LISTENERS` on `node` if this registry still holds any live listeners for
    /// `table` (used by [`crate::WhenTableModifier`] after detaching `T`).
    pub fn resync_table_listeners(&self, tx: &mut Transaction<'_>, node: NodeId, table: TableKey) {
        self.resync_table_listeners_with_rect_observer(tx, node, table, false);
    }

    pub(crate) fn resync_table_listeners_with_rect_observer(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        table: TableKey,
        has_rect_observer: bool,
    ) {
        let extra = Self::layout_rect_extra_mask(table, has_rect_observer);
        let (base_mask, sync_fn) = self
            .nodes
            .get(node)
            .map_or((0, None), |nl| nl.table_mask_and_sync(table));
        let mask = base_mask | extra;
        if mask != 0 {
            if let Some(sf) = sync_fn {
                self.sync_row(tx, node, table, mask, sf);
            } else if extra != 0 {
                sync_typed_listeners::<Layout>(tx, node, mask);
            }
        }
    }

    /// Synchronizes `Layout::LISTENERS` on `node` combining registered `Layout` listeners with
    /// `has_rect_observer` (`use_node_rect`), avoiding redundant writes when unchanged.
    pub(crate) fn resync_layout_listeners(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        has_rect_observer: bool,
    ) {
        if has_rect_observer {
            nativeview_tables::usage::LAYOUT_EVENTS.mark();
        }
        if !tx.store().is_live(node) {
            return;
        }
        let base_mask = self
            .nodes
            .get(node)
            .map_or(0, |nl| nl.table_mask_and_sync(Layout::DESC.key).0);
        let mask = base_mask | Self::layout_rect_extra_mask(Layout::DESC.key, has_rect_observer);
        let next = EventSet::<LayoutEvent>::from_raw(mask);
        let cur = tx
            .store()
            .try_row::<Layout>(node)
            .map_or(EventSet::EMPTY, |r| r.listeners());
        if next != cur {
            tx.set(node, Layout::LISTENERS, next);
        }
    }

    /// Registers `node` as a fallback global `KeyDown` target (deduplicated).
    pub fn add_global_key_target(&mut self, node: NodeId) {
        nativeview_tables::usage::KEY_EVENTS.mark();
        if !node.is_null() && !self.global_key_targets.contains(&node) {
            self.global_key_targets.push(node);
        }
    }

    /// Removes `node` from the global `KeyDown` fallback list.
    pub fn remove_global_key_target(&mut self, node: NodeId) {
        self.global_key_targets.retain(|&n| n != node);
    }

    /// Removes all listeners and global-key registrations owned by `node`.
    pub fn remove_node(&mut self, node: NodeId) {
        let _ = self.nodes.remove(node);
        self.remove_global_key_target(node);
    }

    /// Takes the close-request flag from the last `dispatch_events` call.
    #[inline]
    pub fn take_close_request(&mut self) -> bool {
        core::mem::take(&mut self.close_request)
    }

    /// Takes the [`nativeview_abi::KeyOutcome`] of the last `KeyDown` of the last
    /// `dispatch_events` call.
    #[inline]
    pub fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        core::mem::take(&mut self.key_outcome)
    }

    /// Number of times re-entrant event draining exceeded `MAX_REENTRANT_ROUNDS`.
    #[inline]
    pub fn reentrant_overflow_count(&self) -> u64 {
        self.reentrant_overflow_count
    }

    /// Returns `true` if `node` has at least one listener registered for `(table, event)`.
    #[inline]
    pub fn has_listener(&self, node: NodeId, table: TableKey, event: EventId) -> bool {
        self.nodes.get(node).is_some_and(|nl| {
            nl.buckets
                .iter()
                .any(|b| b.table == table && b.event == event && !b.listeners.is_empty())
        })
    }
}
