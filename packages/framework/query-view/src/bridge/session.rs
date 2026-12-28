//! Realtime bridge attachment, zero-polling coalescing timer, atomic session reset, centralized
//! UI-thread `401 Unauthorized` delivery, and provider unmount teardown for [`super::QueryBridge`].

use core::cell::RefCell;
use core::sync::atomic::Ordering;
use std::rc::Rc;

use nativeview_query::{
    RealtimeBridge, RealtimeBridgeConfig, RealtimeDecoder, RealtimeSource, Shared,
    UnauthorizedEvent,
};
use nativeview_reactive::{notify_triggers, Task, Trigger};

use crate::entities::bridge::push_unique_trigger;

use super::{BridgeSlots, QueryBridge};

pub(super) type UiUnauthorizedCallback = Rc<dyn Fn(UnauthorizedEvent) + 'static>;
pub(super) type UiRemoteClearCallback = Rc<dyn Fn(u64) + 'static>;

#[cfg(not(target_arch = "wasm32"))]
pub(super) type PendingUnauthQueue = std::sync::Arc<std::sync::Mutex<Vec<UnauthorizedEvent>>>;
#[cfg(target_arch = "wasm32")]
pub(super) type PendingUnauthQueue = Rc<RefCell<Vec<UnauthorizedEvent>>>;

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn new_unauth_queue() -> PendingUnauthQueue {
    std::sync::Arc::new(std::sync::Mutex::new(Vec::new()))
}

#[cfg(target_arch = "wasm32")]
pub(super) fn new_unauth_queue() -> PendingUnauthQueue {
    Rc::new(RefCell::new(Vec::new()))
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn push_unauth_event(queue: &PendingUnauthQueue, ev: UnauthorizedEvent) {
    queue
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(ev);
}

#[cfg(target_arch = "wasm32")]
pub(super) fn push_unauth_event(queue: &PendingUnauthQueue, ev: UnauthorizedEvent) {
    queue.borrow_mut().push(ev);
}

#[cfg(not(target_arch = "wasm32"))]
fn drain_unauth_events(queue: &PendingUnauthQueue) -> Vec<UnauthorizedEvent> {
    let mut g = queue.lock().unwrap_or_else(|e| e.into_inner());
    core::mem::take(&mut *g)
}

#[cfg(target_arch = "wasm32")]
fn drain_unauth_events(queue: &PendingUnauthQueue) -> Vec<UnauthorizedEvent> {
    core::mem::take(&mut *queue.borrow_mut())
}

struct CoalesceTaskGuard {
    slots: Rc<RefCell<BridgeSlots>>,
    seq: u64,
}

impl Drop for CoalesceTaskGuard {
    fn drop(&mut self) {
        if let Ok(mut slots) = self.slots.try_borrow_mut()
            && slots
                .coalesce_task
                .as_ref()
                .is_some_and(|(s, _)| *s == self.seq)
        {
            slots.coalesce_task = None;
        }
    }
}

impl QueryBridge {
    /// Returns `true` iff this thread is currently entered inside the owning `ReactiveRuntime`
    /// and the provider has not been disposed.
    #[inline]
    pub(super) fn is_in_owner_runtime(&self) -> bool {
        self.clear_trigger.is_alive()
    }

    pub(super) fn cancel_or_queue_task(&self, task: Task) {
        if self.is_in_owner_runtime() {
            task.cancel();
        } else {
            let wake = {
                let mut slots = self.slots.borrow_mut();
                if slots.alive {
                    slots.pending_off_frame_cancels.push(task);
                    true
                } else {
                    false
                }
            };
            if wake {
                self.surface_waker.wake();
            }
        }
    }

    pub(super) fn cancel_or_queue_tasks(&self, tasks: impl IntoIterator<Item = Task>) {
        if self.is_in_owner_runtime() {
            for task in tasks {
                task.cancel();
            }
        } else {
            let wake = {
                let mut slots = self.slots.borrow_mut();
                if slots.alive {
                    let prev_len = slots.pending_off_frame_cancels.len();
                    slots.pending_off_frame_cancels.extend(tasks);
                    slots.pending_off_frame_cancels.len() > prev_len
                } else {
                    false
                }
            };
            if wake {
                self.surface_waker.wake();
            }
        }
    }

    pub(super) fn notify_or_queue_triggers(&self, triggers: &[Trigger]) {
        if triggers.is_empty() {
            return;
        }
        if self.is_in_owner_runtime() {
            notify_triggers(triggers);
        } else {
            let wake = {
                let mut slots = self.slots.borrow_mut();
                if slots.alive {
                    for &trig in triggers {
                        push_unique_trigger(&mut slots.pending_off_frame_triggers, trig);
                    }
                    true
                } else {
                    false
                }
            };
            if wake {
                self.surface_waker.wake();
            }
        }
    }

    pub(super) fn set_outbox_flusher_task(&self, task: Task) {
        let prev = self.slots.borrow_mut().outbox_flusher_task.replace(task);
        if let Some(old) = prev {
            old.cancel();
        }
    }

    pub(super) fn mark_unmounted(&self) {
        let (
            to_dispose_query,
            to_dispose_entity,
            tasks_to_cancel,
            old_rt,
            old_rt_tok,
            old_coalesce,
            old_flusher,
            old_unauth_cb,
            old_remote_clear_cb,
            pending_cancels,
        ) = {
            let mut slots = self.slots.borrow_mut();
            slots.alive = false;
            slots.enabled_counts.clear();
            slots.pending_off_frame_triggers.clear();
            slots.pending_arm_coalesce = false;
            (
                slots.triggers.drain_all(),
                slots.entities.drain_all_triggers(),
                slots.slot_tasks.drain_all(),
                slots.realtime.take(),
                slots.realtime_wake_token.take(),
                slots.coalesce_task.take().map(|(_, t)| t),
                slots.outbox_flusher_task.take(),
                slots.on_unauthorized.take(),
                slots.on_remote_clear.take(),
                core::mem::take(&mut slots.pending_off_frame_cancels),
            )
        };
        self.realtime_dirty.store(false, Ordering::Release);
        self.has_pending_unauth.store(false, Ordering::Release);
        self.clear_pending_remote_epoch_if(self.pending_remote_clear_epoch.load(Ordering::Acquire));
        let _ = drain_unauth_events(&self.pending_unauth);
        drop(old_unauth_cb);
        drop(old_remote_clear_cb);
        for task in pending_cancels {
            task.cancel();
        }
        if let Some(task) = old_coalesce {
            task.cancel();
        }
        if let Some(task) = old_flusher {
            task.cancel();
        }
        if let Some(rt) = old_rt {
            if let Some(tok) = old_rt_tok {
                rt.clear_state_wake_callback(tok);
            }
            rt.close();
        }
        for entry in tasks_to_cancel {
            entry.task.cancel();
        }
        for trig in to_dispose_query {
            trig.dispose();
        }
        for trig in to_dispose_entity {
            trig.dispose();
        }
        self.outbox_trigger.dispose();
        self.realtime_trigger.dispose();
        self.clear_trigger.dispose();
        self.dead_trigger.dispose();
    }

    /// Returns the active [`RealtimeBridge`], if one is currently attached.
    pub fn realtime(&self) -> Option<RealtimeBridge> {
        self.slots.borrow().realtime.clone()
    }

    /// Attaches a [`RealtimeSource`] to this provider's [`super::ErasedQueryClient`] and
    /// [`nativeview_query::EntityStore`], detaching and closing any previously attached
    /// [`RealtimeBridge`], wiring state and coalescing flush wakes into the reactive runtime,
    /// and notifying [`crate::use_realtime`] observers immediately.
    pub fn attach_realtime(
        &self,
        source: Shared<dyn RealtimeSource>,
        decoder: RealtimeDecoder,
        config: RealtimeBridgeConfig,
    ) -> RealtimeBridge {
        self.detach_realtime_inner(false);

        let rt = RealtimeBridge::attach_erased(
            &self.client,
            Some(self.entity_store.clone()),
            source,
            decoder,
            config,
        );
        if !self.slots.borrow().alive {
            rt.close();
            return rt;
        }

        let dirty_flag = Shared::clone(&self.realtime_dirty);
        let waker = self.surface_waker.clone();
        let wake_token = rt.set_state_wake_callback(Shared::new(move || {
            dirty_flag.store(true, Ordering::Release);
            waker.wake();
        }));

        {
            let mut slots = self.slots.borrow_mut();
            if !slots.alive {
                drop(slots);
                rt.clear_state_wake_callback(wake_token);
                rt.close();
                return rt;
            }
            slots.realtime = Some(rt.clone());
            slots.realtime_wake_token = Some(wake_token);
        }

        if rt.coalesce_ms() > 0 && rt.has_pending_coalesced() {
            self.arm_coalesce_timer(&rt);
        }
        self.notify_or_queue_triggers(&[self.realtime_trigger]);
        rt
    }

    /// Detaches and permanently closes the active [`RealtimeBridge`] (cancelling any pending
    /// coalescing timer) and notifies [`crate::use_realtime`] observers.
    pub fn detach_realtime(&self) {
        self.detach_realtime_inner(true);
    }

    fn detach_realtime_inner(&self, notify: bool) {
        let (old_rt, old_tok, old_coalesce, alive) = {
            let mut slots = self.slots.borrow_mut();
            slots.pending_arm_coalesce = false;
            (
                slots.realtime.take(),
                slots.realtime_wake_token.take(),
                slots.coalesce_task.take().map(|(_, t)| t),
                slots.alive,
            )
        };
        self.realtime_dirty.store(false, Ordering::Release);
        if let Some(task) = old_coalesce {
            self.cancel_or_queue_task(task);
        }
        if let Some(rt) = old_rt {
            if let Some(tok) = old_tok {
                rt.clear_state_wake_callback(tok);
            }
            rt.close();
        }
        if notify && alive {
            self.notify_or_queue_triggers(&[self.realtime_trigger]);
        }
    }

    pub(super) fn arm_coalesce_timer(&self, rt: &RealtimeBridge) {
        let delay_ms = rt.coalesce_ms();
        if delay_ms == 0 {
            return;
        }
        if !self.is_in_owner_runtime() {
            let wake = {
                let mut slots = self.slots.borrow_mut();
                if slots.alive {
                    slots.pending_arm_coalesce = true;
                    true
                } else {
                    false
                }
            };
            if wake {
                self.surface_waker.wake();
            }
            return;
        }
        let seq = {
            let mut slots = self.slots.borrow_mut();
            if !slots.alive || slots.coalesce_task.is_some() {
                return;
            }
            slots.coalesce_seq = slots.coalesce_seq.wrapping_add(1).max(1);
            slots.coalesce_seq
        };
        let bridge = self.clone();
        let rt_clone = rt.clone();
        let sleep = self.sleep.clone();
        let guard = CoalesceTaskGuard {
            slots: Rc::clone(&self.slots),
            seq,
        };
        let Some(task) = self.spawn_in_provider(async move {
            let mut guard = Some(guard);
            sleep.sleep_ms(delay_ms).await;
            drop(guard.take());
            if bridge.realtime().is_some_and(|cur| cur == rt_clone) {
                let flushed = rt_clone.flush_coalesced();
                if flushed > 0 {
                    let _ = bridge.flush_dirty_slots();
                }
            }
        }) else {
            return;
        };
        let mut slots = self.slots.borrow_mut();
        if slots.alive && slots.coalesce_seq == seq && slots.coalesce_task.is_none() {
            slots.coalesce_task = Some((seq, task));
        } else {
            drop(slots);
            task.cancel();
        }
    }

    /// Atomically resets the active user session and broadcasts `ClearAll` to attached multi-tab
    /// sync peers: detaches/closes realtime, cancels all active query slot tasks, clears
    /// [`super::ErasedQueryClient`] and [`nativeview_query::EntityStore`], and notifies
    /// `clear_trigger`, all mounted query/entity/table triggers, outbox, and realtime observers
    /// immediately so zero prior-session data renders.
    pub fn reset_session(&self) {
        self.reset_session_inner(true);
    }

    /// Like [`Self::reset_session`], but resets ONLY this local bridge's session without
    /// broadcasting `ClearAll` to peer tabs over multi-tab sync.
    pub fn reset_session_local(&self) {
        self.reset_session_inner(false);
    }

    fn reset_session_inner(&self, broadcast: bool) {
        let (old_rt, old_rt_tok, old_coalesce, active_tasks, mut triggers_to_notify) = {
            let mut slots = self.slots.borrow_mut();
            if !slots.alive {
                return;
            }
            slots.pending_arm_coalesce = false;
            let rt = slots.realtime.take();
            let rt_tok = slots.realtime_wake_token.take();
            let coalesce = slots.coalesce_task.take().map(|(_, t)| t);
            let tasks = slots.slot_tasks.drain_all();
            let mut trigs = Vec::with_capacity(slots.entities.live_trigger_count() + 4);
            slots
                .entities
                .collect_all_triggers_and_reset_versions(&mut trigs);
            push_unique_trigger(&mut trigs, self.clear_trigger);
            push_unique_trigger(&mut trigs, self.outbox_trigger);
            push_unique_trigger(&mut trigs, self.realtime_trigger);
            (rt, rt_tok, coalesce, tasks, trigs)
        };
        self.realtime_dirty.store(false, Ordering::Release);
        self.has_pending_unauth.store(false, Ordering::Release);
        self.clear_pending_remote_epoch_if(self.pending_remote_clear_epoch.load(Ordering::Acquire));
        let _ = drain_unauth_events(&self.pending_unauth);
        if let Some(task) = old_coalesce {
            self.cancel_or_queue_task(task);
        }
        if let Some(rt) = old_rt {
            if let Some(tok) = old_rt_tok {
                rt.clear_state_wake_callback(tok);
            }
            rt.close();
        }
        self.cancel_or_queue_tasks(active_tasks.into_iter().map(|e| e.task));

        if broadcast {
            self.client.clear();
        } else {
            self.client.clear_local();
        }
        self.entity_store.clear();

        let alive = {
            let mut slots = self.slots.borrow_mut();
            let (cur_clear, _) = self.client.clear_epochs();
            slots.last_clear_epoch = cur_clear;
            slots.last_handled_remote_clear_epoch =
                slots.last_handled_remote_clear_epoch.max(cur_clear);
            slots.entities.sync_clear_epoch(&self.entity_store);
            let BridgeSlots {
                triggers,
                dirty_buf,
                entities,
                ..
            } = &mut *slots;
            self.client.drain_dirty_slots(dirty_buf);
            for &(slot, ver) in dirty_buf.iter() {
                triggers.push_if_changed(slot.index(), ver, &mut triggers_to_notify);
            }
            self.entity_store.drain_dirty(&mut entities.dirty_buf);
            slots.alive
        };

        if alive {
            self.notify_or_queue_triggers(&triggers_to_notify);
        }
    }

    #[inline]
    fn clear_pending_remote_epoch_if(&self, expected: u64) {
        if expected != 0 {
            let _ = self.pending_remote_clear_epoch.compare_exchange(
                expected,
                0,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
    }

    #[inline]
    pub(super) fn has_pending_remote_clear(&self) -> bool {
        let queued = self.pending_remote_clear_epoch.load(Ordering::Acquire);
        if queued == 0 {
            return false;
        }
        let slots = self.slots.borrow();
        slots.alive && queued > slots.last_handled_remote_clear_epoch
    }

    pub(super) fn drain_pending_remote_clear(&self, min_known_remote: u64) -> bool {
        let queued = self.pending_remote_clear_epoch.load(Ordering::Acquire);
        let cur_clear = self.client.clear_epoch();
        let needs_check = {
            let slots = self.slots.borrow();
            if !slots.alive {
                drop(slots);
                self.clear_pending_remote_epoch_if(queued);
                return false;
            }
            queued.max(min_known_remote) > slots.last_handled_remote_clear_epoch
                || cur_clear != slots.last_clear_epoch
        };
        if !needs_check {
            self.clear_pending_remote_epoch_if(queued);
            return false;
        }

        let drained = self.pending_remote_clear_epoch.swap(0, Ordering::AcqRel);
        let (_cur_clear, client_remote_epoch) = self.client.clear_epochs();
        let remote_epoch = drained.max(min_known_remote).max(client_remote_epoch);
        if remote_epoch == 0 {
            return false;
        }

        let (old_rt, old_rt_tok, old_coalesce, active_tasks, cb) = {
            let mut slots = self.slots.borrow_mut();
            if !slots.alive || remote_epoch <= slots.last_handled_remote_clear_epoch {
                return false;
            }
            // Note: `reset_session()` / `reset_session_local()` already advance
            // `last_handled_remote_clear_epoch = max(cur_clear)` to suppress superseded remote
            // clears, whereas a raw `client.clear()` after a remote `ClearAll` leaves
            // `remote_epoch > last_handled_remote_clear_epoch` so `EntityStore::clear()`,
            // `RealtimeBridge::close()`, and `on_remote_clear(remote_epoch)` still run once.
            slots.last_handled_remote_clear_epoch = remote_epoch;
            (
                slots.realtime.take(),
                slots.realtime_wake_token.take(),
                slots.coalesce_task.take().map(|(_, t)| t),
                slots.slot_tasks.drain_all(),
                slots.on_remote_clear.clone(),
            )
        };

        self.realtime_dirty.store(false, Ordering::Release);
        self.has_pending_unauth.store(false, Ordering::Release);
        let _ = drain_unauth_events(&self.pending_unauth);
        if let Some(task) = old_coalesce {
            task.cancel();
        }
        if let Some(rt) = old_rt {
            if let Some(tok) = old_rt_tok {
                rt.clear_state_wake_callback(tok);
            }
            rt.close();
        }
        for entry in active_tasks {
            entry.task.cancel();
        }

        self.entity_store.clear();

        if let Some(cb) = cb {
            cb(remote_epoch);
        }
        true
    }

    pub(super) fn drain_pending_unauthorized(&self) {
        if !self.has_pending_unauth.load(Ordering::Acquire) {
            return;
        }
        if !self.has_pending_unauth.swap(false, Ordering::AcqRel) {
            return;
        }
        let events = drain_unauth_events(&self.pending_unauth);
        for ev in events {
            let (alive, cb) = {
                let slots = self.slots.borrow();
                (slots.alive, slots.on_unauthorized.clone())
            };
            if !alive {
                break;
            }
            if ev.clear_epoch != self.client.clear_epoch() {
                continue;
            }
            if self.auto_reset_on_unauthorized {
                self.reset_session();
            }
            if let Some(cb) = cb {
                cb(ev);
            }
        }
    }
}
