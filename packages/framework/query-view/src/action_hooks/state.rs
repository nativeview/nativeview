//! Internal UI state, `clear_epoch` session isolation, per-key [`ActionKey`] tracking, and RAII
//! guards for [`super::UseAction`].

use nativeview_query::{ActionKey, EntityOptimisticHandle, EntityStore, Shared};
use nativeview_reactive::{untrack, LocalSignal};
use nativeview_rpc::RpcError;

use crate::bridge::ErasedQueryClient;

pub(super) struct KeyActionState<E> {
    pub(super) key: ActionKey,
    pub(super) pending_count: u32,
    pub(super) latest_seq: u64,
    pub(super) error: Option<Shared<RpcError<E>>>,
}

pub(super) struct ActionUiState<O, E> {
    pub(super) pending_count: u32,
    pub(super) latest_seq: u64,
    pub(super) last_clear_epoch: u64,
    pub(super) data: Option<Shared<O>>,
    pub(super) error: Option<Shared<RpcError<E>>>,
    pub(super) keys: Vec<KeyActionState<E>>,
}

impl<O, E> ActionUiState<O, E> {
    pub(super) fn new(initial_clear_epoch: u64) -> Self {
        Self {
            pending_count: 0,
            latest_seq: 0,
            last_clear_epoch: initial_clear_epoch,
            data: None,
            error: None,
            keys: Vec::new(),
        }
    }

    pub(super) fn sync_clear_epoch(&mut self, cur_clear_epoch: u64) {
        if self.last_clear_epoch != cur_clear_epoch {
            self.last_clear_epoch = cur_clear_epoch;
            self.pending_count = 0;
            self.latest_seq = self.latest_seq.wrapping_add(1);
            self.data = None;
            self.error = None;
            self.keys.clear();
        }
    }

    pub(super) fn begin_key(&mut self, key: ActionKey, req_seq: u64) {
        if let Some(entry) = self.keys.iter_mut().find(|e| e.key == key) {
            entry.pending_count = entry.pending_count.saturating_add(1);
            entry.latest_seq = req_seq;
            entry.error = None;
        } else {
            self.keys.push(KeyActionState {
                key,
                pending_count: 1,
                latest_seq: req_seq,
                error: None,
            });
        }
    }

    pub(super) fn dec_key_pending(&mut self, key: ActionKey) {
        if let Some(pos) = self.keys.iter().position(|e| e.key == key) {
            self.keys[pos].pending_count = self.keys[pos].pending_count.saturating_sub(1);
            if self.keys[pos].pending_count == 0 && self.keys[pos].error.is_none() {
                self.keys.swap_remove(pos);
            }
        }
    }

    pub(super) fn clear_error_for_key(&mut self, key: ActionKey) {
        if let Some(pos) = self.keys.iter().position(|e| e.key == key) {
            self.keys[pos].error = None;
            if self.keys[pos].pending_count == 0 {
                self.keys.swap_remove(pos);
            }
        }
    }

    pub(super) fn record_ok(
        &mut self,
        start_clear_epoch: u64,
        req_seq: u64,
        key: Option<ActionKey>,
        value: Shared<O>,
    ) {
        if self.last_clear_epoch != start_clear_epoch {
            return;
        }
        if self.latest_seq == req_seq {
            self.data = Some(value);
            self.error = None;
        }
        if let Some(k) = key
            && let Some(entry) = self.keys.iter_mut().find(|e| e.key == k)
            && entry.latest_seq == req_seq
        {
            entry.error = None;
        }
    }

    pub(super) fn record_err(
        &mut self,
        start_clear_epoch: u64,
        req_seq: u64,
        key: Option<ActionKey>,
        err: Shared<RpcError<E>>,
    ) {
        if self.last_clear_epoch != start_clear_epoch {
            return;
        }
        if self.latest_seq == req_seq {
            self.error = Some(Shared::clone(&err));
        }
        if let Some(k) = key
            && let Some(entry) = self.keys.iter_mut().find(|e| e.key == k)
            && entry.latest_seq == req_seq
        {
            entry.error = Some(err);
        }
    }
}

pub(crate) struct PendingGuard<O: 'static, E: 'static> {
    pub(super) client: ErasedQueryClient,
    pub(super) sig: Option<LocalSignal<ActionUiState<O, E>>>,
    pub(crate) req_seq: u64,
    pub(crate) start_clear_epoch: u64,
    pub(super) key: Option<ActionKey>,
}

impl<O: 'static, E: 'static> PendingGuard<O, E> {
    /// Atomically commits a successful output and decrements pending counts in a single
    /// `LocalSignal::try_write` notification, disarming [`Drop`].
    pub(crate) fn finish_ok(&mut self, value: Shared<O>) {
        self.finish_with(Ok(value));
    }

    /// Atomically commits an error and decrements pending counts in a single
    /// `LocalSignal::try_write` notification, disarming [`Drop`].
    pub(crate) fn finish_err(&mut self, err: Shared<RpcError<E>>) {
        self.finish_with(Err(err));
    }

    fn finish_with(&mut self, outcome: Result<Shared<O>, Shared<RpcError<E>>>) {
        let Some(sig) = self.sig.take() else {
            return;
        };
        let cur_clear = self.client.clear_epoch();
        if cur_clear != self.start_clear_epoch {
            let needs_sync = untrack(|| {
                sig.try_with(|st| st.last_clear_epoch == self.start_clear_epoch)
                    .unwrap_or(false)
            });
            if needs_sync {
                let _ = sig.try_write(|w| {
                    if w.last_clear_epoch == self.start_clear_epoch {
                        w.sync_clear_epoch(cur_clear);
                    }
                });
            }
            return;
        }
        let still_same_epoch = untrack(|| {
            sig.try_with(|st| st.last_clear_epoch == self.start_clear_epoch)
                .unwrap_or(false)
        });
        if !still_same_epoch {
            return;
        }
        let req_seq = self.req_seq;
        let start_clear_epoch = self.start_clear_epoch;
        let key = self.key;
        let _ = sig.try_write(|w| {
            if w.last_clear_epoch != start_clear_epoch {
                return;
            }
            // Record outcome BEFORE decrementing key pending count so a key error is preserved
            // when `pending_count` drops to 0.
            match outcome {
                Ok(value) => w.record_ok(start_clear_epoch, req_seq, key, value),
                Err(err) => w.record_err(start_clear_epoch, req_seq, key, err),
            }
            w.pending_count = w.pending_count.saturating_sub(1);
            if let Some(k) = key {
                w.dec_key_pending(k);
            }
        });
    }
}

impl<O: 'static, E: 'static> Drop for PendingGuard<O, E> {
    fn drop(&mut self) {
        let Some(sig) = self.sig.take() else {
            return;
        };
        let cur_clear = self.client.clear_epoch();
        if cur_clear != self.start_clear_epoch {
            let needs_sync = untrack(|| {
                sig.try_with(|st| st.last_clear_epoch == self.start_clear_epoch)
                    .unwrap_or(false)
            });
            if needs_sync {
                let _ = sig.try_write(|w| {
                    if w.last_clear_epoch == self.start_clear_epoch {
                        w.sync_clear_epoch(cur_clear);
                    }
                });
            }
            return;
        }
        let still_same_epoch = untrack(|| {
            sig.try_with(|st| st.last_clear_epoch == self.start_clear_epoch)
                .unwrap_or(false)
        });
        if !still_same_epoch {
            return;
        }
        let _ = sig.try_write(|w| {
            if w.last_clear_epoch == self.start_clear_epoch {
                w.pending_count = w.pending_count.saturating_sub(1);
                if let Some(key) = self.key {
                    w.dec_key_pending(key);
                }
            }
        });
    }
}

/// Pre-spawn / in-flight RAII guard rolling back an [`EntityStore`] optimistic handle on error,
/// future cancellation, or provider unmount if still within the same session `clear_epoch`.
pub(crate) struct EntityOptimisticDropGuard {
    pub(crate) entities: EntityStore,
    pub(crate) start_clear_epoch: u64,
    pub(crate) handle: Option<EntityOptimisticHandle>,
}

impl Drop for EntityOptimisticDropGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take()
            && handle.touched_count() > 0
            && self.entities.clear_epoch() == self.start_clear_epoch
        {
            self.entities.rollback_optimistic(&handle);
        }
    }
}
