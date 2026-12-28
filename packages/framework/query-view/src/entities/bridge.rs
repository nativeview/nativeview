//! Zero-allocation steady-state entity/table/outbox detached [`Trigger`] bridge
//! ([`EntityBridge`]) with atomic `TempIdPromotion` trigger migration and refcounted cleanup.

use std::collections::BTreeMap;

use nativeview_query::{EntityDirtyBatch, EntityId, EntityStore};
use nativeview_reactive::Trigger;

/// Stable handle identifying one mounted [`super::UseEntity`] subscription inside [`EntityBridge`].
///
/// Survives atomic `tmp:` -> server ID promotions without leaking: releasing by token always
/// locates the record's current bucket even after `EntityStore::clear()`.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct EntityRecordToken(u64);

struct RecordTriggerBucket {
    primary: Trigger,
    extra: Vec<Trigger>,
    last_ver: u32,
    tokens: Vec<EntityRecordToken>,
}

struct TableTriggerBucket {
    trigger: Trigger,
    last_ver: u32,
    refcount: u32,
}

#[inline]
pub(crate) fn push_unique_trigger(out: &mut Vec<Trigger>, trig: Trigger) {
    if !out.contains(&trig) {
        out.push(trig);
    }
}

/// Manages detached per-record and per-table [`Trigger`]s plus a reusable [`EntityDirtyBatch`]
/// buffer so steady-state `QueryBridge::flush_dirty_slots` allocates zero heap memory.
pub(crate) struct EntityBridge {
    next_token: u64,
    last_clear_epoch: u64,
    record_triggers: BTreeMap<String, BTreeMap<EntityId, RecordTriggerBucket>>,
    token_index: BTreeMap<EntityRecordToken, (String, EntityId)>,
    table_triggers: BTreeMap<String, TableTriggerBucket>,
    pub(crate) dirty_buf: EntityDirtyBatch,
}

impl EntityBridge {
    pub(crate) fn new(initial_clear_epoch: u64) -> Self {
        Self {
            next_token: 0,
            last_clear_epoch: initial_clear_epoch,
            record_triggers: BTreeMap::new(),
            token_index: BTreeMap::new(),
            table_triggers: BTreeMap::new(),
            dirty_buf: EntityDirtyBatch::new(),
        }
    }

    /// Acquires (or refcount-increments) the detached [`Trigger`] for `(table, raw_id)`, resolving
    /// any already-promoted `tmp:` ID immediately.
    pub(crate) fn acquire_record(
        &mut self,
        store: &EntityStore,
        table: &str,
        raw_id: &EntityId,
    ) -> (EntityRecordToken, Trigger) {
        let id = store.resolve_id(raw_id);
        self.next_token = self.next_token.wrapping_add(1).max(1);
        let token = EntityRecordToken(self.next_token);
        let initial_ver = store.record_version(table, id.as_str());

        let tbl = self.record_triggers.entry(table.to_owned()).or_default();
        let trigger = if let Some(bucket) = tbl.get_mut(&id) {
            bucket.tokens.push(token);
            bucket.primary
        } else {
            let trig = Trigger::new_detached();
            tbl.insert(
                id.clone(),
                RecordTriggerBucket {
                    primary: trig,
                    extra: Vec::new(),
                    last_ver: initial_ver,
                    tokens: vec![token],
                },
            );
            trig
        };
        self.token_index.insert(token, (table.to_owned(), id));
        (token, trigger)
    }

    /// Releases `token`, pushing any detached triggers whose bucket reached refcount zero into
    /// `dispose_out` so callers dispose them outside outer borrows.
    pub(crate) fn release_record(&mut self, token: EntityRecordToken, dispose_out: &mut Vec<Trigger>) {
        let Some((table, id)) = self.token_index.remove(&token) else {
            return;
        };
        let remove_table = if let Some(tbl) = self.record_triggers.get_mut(&table) {
            let remove_record = if let Some(bucket) = tbl.get_mut(&id) {
                bucket.tokens.retain(|t| *t != token);
                bucket.tokens.is_empty()
            } else {
                false
            };
            if remove_record && let Some(bucket) = tbl.remove(&id) {
                dispose_out.push(bucket.primary);
                dispose_out.extend(bucket.extra);
            }
            tbl.is_empty()
        } else {
            false
        };
        if remove_table {
            self.record_triggers.remove(&table);
        }
    }

    /// Acquires (or refcount-increments) the detached table-level [`Trigger`] for `table`.
    pub(crate) fn acquire_table(&mut self, store: &EntityStore, table: &str) -> Trigger {
        if let Some(bucket) = self.table_triggers.get_mut(table) {
            bucket.refcount = bucket.refcount.saturating_add(1);
            return bucket.trigger;
        }
        let trigger = Trigger::new_detached();
        let initial_ver = store.table_version(table);
        self.table_triggers.insert(
            table.to_owned(),
            TableTriggerBucket {
                trigger,
                last_ver: initial_ver,
                refcount: 1,
            },
        );
        trigger
    }

    /// Decrements the refcount for `table`, returning its detached [`Trigger`] to dispose when 0.
    pub(crate) fn release_table(&mut self, table: &str) -> Option<Trigger> {
        let should_remove = {
            let bucket = self.table_triggers.get_mut(table)?;
            bucket.refcount = bucket.refcount.saturating_sub(1);
            bucket.refcount == 0
        };
        if should_remove {
            self.table_triggers.remove(table).map(|b| b.trigger)
        } else {
            None
        }
    }

    /// Returns the total count of live detached record + table triggers owned by mounted hooks.
    pub(crate) fn live_trigger_count(&self) -> usize {
        let rec: usize = self
            .record_triggers
            .values()
            .flat_map(|tbl| tbl.values())
            .map(|b| 1 + b.extra.len())
            .sum();
        rec + self.table_triggers.len()
    }

    /// Drains all live record and table triggers for provider unmount cleanup.
    pub(crate) fn drain_all_triggers(&mut self) -> Vec<Trigger> {
        let mut out = Vec::with_capacity(self.live_trigger_count());
        for (_, tbl) in core::mem::take(&mut self.record_triggers) {
            for (_, bucket) in tbl {
                out.push(bucket.primary);
                out.extend(bucket.extra);
            }
        }
        self.token_index.clear();
        for (_, bucket) in core::mem::take(&mut self.table_triggers) {
            out.push(bucket.trigger);
        }
        self.dirty_buf.clear();
        out
    }

    /// Resets tracked versions to `0` and appends every live record and table trigger into `out`
    /// (used on `EntityStore::clear()` and `QueryBridge::reset_session()`).
    pub(crate) fn collect_all_triggers_and_reset_versions(&mut self, out: &mut Vec<Trigger>) {
        for tbl in self.record_triggers.values_mut() {
            for bucket in tbl.values_mut() {
                bucket.last_ver = 0;
                push_unique_trigger(out, bucket.primary);
                for &extra in &bucket.extra {
                    push_unique_trigger(out, extra);
                }
            }
        }
        for bucket in self.table_triggers.values_mut() {
            bucket.last_ver = 0;
            push_unique_trigger(out, bucket.trigger);
        }
    }

    /// Synchronizes `last_clear_epoch` after an explicit `reset_session()`.
    #[inline]
    pub(crate) fn sync_clear_epoch(&mut self, store: &EntityStore) {
        self.last_clear_epoch = store.clear_epoch();
    }

    /// Drains `store`'s dirty records, tables, `tmp:` promotions, and outbox flag into `to_notify`
    /// with **0 heap allocations** in steady state.
    pub(crate) fn flush_into(
        &mut self,
        store: &EntityStore,
        outbox_trigger: Trigger,
        to_notify: &mut Vec<Trigger>,
    ) {
        let cur_clear = store.clear_epoch();
        if cur_clear != self.last_clear_epoch {
            self.last_clear_epoch = cur_clear;
            store.drain_dirty(&mut self.dirty_buf);
            self.collect_all_triggers_and_reset_versions(to_notify);
            push_unique_trigger(to_notify, outbox_trigger);
            return;
        }

        store.drain_dirty(&mut self.dirty_buf);
        if self.dirty_buf.is_empty() {
            return;
        }

        // 1. Migrate any `tmp:` -> server ID promotions FIRST so hooks subscribed to `tmp_id`
        //    transition seamlessly in place and receive exactly 1 coalesced notification.
        if !self.dirty_buf.temp_promotions.is_empty() {
            for promo in self.dirty_buf.temp_promotions.drain(..) {
                let removed = self
                    .record_triggers
                    .get_mut(&promo.table)
                    .and_then(|tbl| tbl.remove(&promo.tmp_id));
                let Some(mut old_bucket) = removed else {
                    continue;
                };
                for tok in &old_bucket.tokens {
                    if let Some(entry) = self.token_index.get_mut(tok) {
                        entry.1 = promo.server_id.clone();
                    }
                }
                let new_ver = store.record_version(&promo.table, promo.server_id.as_str());
                let tbl = self.record_triggers.entry(promo.table).or_default();
                if let Some(existing) = tbl.get_mut(&promo.server_id) {
                    existing.tokens.extend(old_bucket.tokens);
                    existing.extra.push(old_bucket.primary);
                    existing.extra.extend(old_bucket.extra);
                    existing.last_ver = new_ver;
                    push_unique_trigger(to_notify, existing.primary);
                    for &extra in &existing.extra {
                        push_unique_trigger(to_notify, extra);
                    }
                } else {
                    old_bucket.last_ver = new_ver;
                    push_unique_trigger(to_notify, old_bucket.primary);
                    for &extra in &old_bucket.extra {
                        push_unique_trigger(to_notify, extra);
                    }
                    tbl.insert(promo.server_id, old_bucket);
                }
            }
        }

        // 2. Notify dirty per-record triggers (0 heap allocations via `Borrow<str>`).
        for (table, id, ver) in &self.dirty_buf.dirty_records {
            if let Some(tbl) = self.record_triggers.get_mut(table.as_str())
                && let Some(bucket) = tbl.get_mut(id.as_str())
                && bucket.last_ver != *ver
            {
                bucket.last_ver = *ver;
                push_unique_trigger(to_notify, bucket.primary);
                for &extra in &bucket.extra {
                    push_unique_trigger(to_notify, extra);
                }
            }
        }

        // 3. Notify dirty per-table triggers (0 heap allocations via `Borrow<str>`).
        for (table, ver) in &self.dirty_buf.dirty_tables {
            if let Some(bucket) = self.table_triggers.get_mut(table.as_str())
                && bucket.last_ver != *ver
            {
                bucket.last_ver = *ver;
                push_unique_trigger(to_notify, bucket.trigger);
            }
        }

        // 4. Notify outbox UI subscribers whenever outbox status/offline/undo changed.
        if self.dirty_buf.outbox_dirty {
            push_unique_trigger(to_notify, outbox_trigger);
        }
    }
}
