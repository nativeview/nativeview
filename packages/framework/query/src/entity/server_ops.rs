//! Lock-free server-baseline typed/record reads, partial server patches, and lock-free overlay
//! recomputation on [`super::EntityStore`].

use std::borrow::Cow;
use std::collections::BTreeSet;

use crate::state::WakeCallback;
use crate::types::{Shared, SharedAny};

use super::payload::TypedValue;
use super::store::EntityStore;
use super::table::{
    dedup_latest_recompute_jobs, fold_entity_recompute_job, upsert_recompute_job,
    EntityRecomputeJob,
};
use super::typed::ServerRecordSnapshot;
use super::value::{Entity, EntityId, EntityRecord, FieldMap, RecordKey, TEMP_ID_PREFIX};
use super::EntityCache;

enum ServerRecordRead<R: EntityRecord> {
    Hit(Shared<R>),
    Decode {
        row_id: EntityId,
        fields: FieldMap,
        server_rev: u64,
        resolved_id: String,
        clear_epoch: u64,
    },
    Missing,
}

impl EntityStore {
    /// Returns the total number of live effective records across all tables (server non-tombstone
    /// records plus optimistic inserts minus optimistic deletes; zero heap allocations).
    #[inline]
    pub fn len(&self) -> usize {
        self.inner.state.with(|s| s.cache.record_count())
    }

    /// Returns `true` when no live effective records exist across any table (zero heap
    /// allocations).
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.state.with(|s| s.cache.is_empty())
    }

    /// Zero-allocation warm read of ONLY the live server-committed typed [`Entity`] in `E::TABLE`,
    /// automatically resolving rewritten `tmp:` IDs without allocating and ignoring all active
    /// optimistic overlays.
    ///
    /// Reads typed ([`Self::upsert`]) and populated dual-payload ([`Self::upsert_record`]) rows.
    /// Returns `None` if no live typed server baseline of type `E` exists (including tombstoned
    /// rows, optimistic-only inserts, or undecoded relational rows populated by
    /// [`Self::apply_table_snapshot`], [`Self::apply_realtime_patch`], or outbox commits — use
    /// [`Self::get_server_record`] for relational [`EntityRecord`] rows).
    #[inline]
    pub fn get_server<E: Entity>(&self, id: &str) -> Option<Shared<E>> {
        self.inner.state.with(|s| {
            let resolved = if id.starts_with(TEMP_ID_PREFIX) {
                s.outbox.resolve_id_str(id)
            } else {
                id
            };
            s.cache.get_server_typed::<E>(resolved)
        })
    }

    /// Reads ONLY the live server-committed [`EntityRecord`] in `R::TABLE`, automatically
    /// resolving rewritten `tmp:` IDs and ignoring all active optimistic overlays.
    ///
    /// Works across typed, dual-payload, and relational rows populated by
    /// [`Self::apply_table_snapshot`], [`Self::apply_realtime_patch`], or outbox commits.
    /// When the row is already populated with `R`, this returns with zero heap allocations; when
    /// field-backed, [`EntityRecord::from_fields`] decodes strictly outside the store lock and
    /// memoizes the typed companion back if the server row has not changed.
    pub fn get_server_record<R: EntityRecord>(&self, id: &str) -> Option<Shared<R>> {
        let read = self.inner.state.with(|s| {
            let resolved = if id.starts_with(TEMP_ID_PREFIX) {
                s.outbox.resolve_id_str(id)
            } else {
                id
            };
            match s.cache.server_record_snapshot::<R>(resolved) {
                Some(ServerRecordSnapshot::Typed { baseline, .. }) => {
                    ServerRecordRead::Hit(baseline)
                }
                Some(ServerRecordSnapshot::Fields {
                    row_id,
                    fields,
                    server_rev,
                }) => ServerRecordRead::Decode {
                    row_id,
                    fields,
                    server_rev,
                    resolved_id: resolved.to_owned(),
                    clear_epoch: self.clear_epoch(),
                },
                None => ServerRecordRead::Missing,
            }
        });

        match read {
            ServerRecordRead::Hit(hit) => Some(hit),
            ServerRecordRead::Missing => None,
            ServerRecordRead::Decode {
                row_id,
                fields,
                server_rev,
                resolved_id,
                clear_epoch,
            } => {
                // Decode strictly outside `CacheLock`.
                let decoded = R::from_fields(&row_id, &fields)?;
                let shared = Shared::new(decoded);
                let tv = TypedValue::from_shared_record(Shared::clone(&shared));
                let discarded = self.inner.state.with(|s| {
                    if self.clear_epoch() != clear_epoch {
                        return (Some(tv.into_value()), None);
                    }
                    let resolved = if id.starts_with(TEMP_ID_PREFIX) {
                        s.outbox.resolve_id_str(id)
                    } else {
                        id
                    };
                    if resolved != resolved_id {
                        return (Some(tv.into_value()), None);
                    }
                    s.cache
                        .memoize_server_record_typed::<R>(resolved, server_rev, tv)
                });
                drop(discarded);
                Some(shared)
            }
        }
    }

    /// Patches ONLY the live server-committed baseline of `(E::TABLE, id)` via `f`, preserving its
    /// authoritative server version, leaving all active optimistic overlays intact, and rebasing
    /// them onto the updated server baseline.
    ///
    /// Operates on typed ([`Self::upsert`]) and populated dual-payload ([`Self::upsert_record`])
    /// rows; for relational [`EntityRecord`] rows populated by snapshots, realtime patches, or
    /// outbox commits, use [`Self::patch_server_record`].
    ///
    /// The user closure `f`, baseline clone, optional [`EntityRecord::to_fields`] sync, value
    /// drops, overlay rebasing, subscriber notifications, and wake callbacks all run strictly
    /// outside the store lock. `f` must not mutate `entity_id()`: if `entity_id()` changes, or if
    /// the server baseline is concurrently deleted, cleared, promoted, or replaced before commit,
    /// the patch is discarded and `false` is returned without modifying newer server state.
    pub fn patch_server<E: Entity + Clone>(&self, id: &str, f: impl FnOnce(&mut E)) -> bool {
        let Some((baseline, resolved_id, before_server_rev, to_fields, before_clear_epoch)) =
            self.inner.state.with(|s| {
                let resolved = if id.starts_with(TEMP_ID_PREFIX) {
                    Cow::Owned(s.outbox.resolve_id_str(id).to_owned())
                } else {
                    Cow::Borrowed(id)
                };
                let (baseline, server_rev, to_fields) =
                    s.cache.server_typed_snapshot::<E>(&resolved)?;
                Some((baseline, resolved, server_rev, to_fields, self.clear_epoch()))
            })
        else {
            return false;
        };

        // Run user closure, PK immutability check, and optional field sync outside `CacheLock`.
        let mut next = (*baseline).clone();
        f(&mut next);
        if next.entity_id().as_str() != resolved_id.as_ref() {
            drop(next);
            drop(baseline);
            return false;
        }
        let next_fields = to_fields.and_then(|tf| tf(&next));

        self.finish_server_patch(
            before_clear_epoch,
            id,
            &resolved_id,
            (next, next_fields),
            Some(baseline),
            |cache, resolved, (next, next_fields), changed, jobs| {
                cache.commit_patched_server_typed_inner(
                    resolved,
                    next,
                    next_fields,
                    Some(before_server_rev),
                    changed,
                    jobs,
                )
            },
        )
    }

    /// Patches ONLY the live server-committed [`EntityRecord`] baseline of `(R::TABLE, id)` via
    /// `f`, preserving its authoritative server version, syncing relational [`FieldMap`] fields,
    /// leaving all active optimistic overlays intact, and rebasing them onto the updated baseline.
    ///
    /// Works seamlessly across typed, dual-payload, and undecoded relational rows populated by
    /// [`Self::apply_table_snapshot`], [`Self::apply_realtime_patch`], or outbox commits.
    /// Decoding (`R::from_fields`), `f`, serialization (`R::to_fields`), value drops, overlay
    /// rebasing, notifications, and wakes all execute strictly outside the store lock.
    ///
    /// `f` must not mutate `entity_id()`: if `entity_id()` changes, or if the server baseline is
    /// concurrently deleted, cleared, promoted, or replaced before commit, the patch is discarded
    /// and `false` is returned without modifying newer server state.
    pub fn patch_server_record<R: EntityRecord>(&self, id: &str, f: impl FnOnce(&mut R)) -> bool {
        let Some((snap, resolved_id, before_clear_epoch)) = self.inner.state.with(|s| {
            let resolved = if id.starts_with(TEMP_ID_PREFIX) {
                Cow::Owned(s.outbox.resolve_id_str(id).to_owned())
            } else {
                Cow::Borrowed(id)
            };
            let snap = s.cache.server_record_snapshot::<R>(&resolved)?;
            Some((snap, resolved, self.clear_epoch()))
        }) else {
            return false;
        };

        // Decode (if field-backed), run user closure, verify PK immutability, and serialize fields
        // strictly outside `CacheLock`.
        let (mut next, baseline_opt, before_server_rev, needs_fields) = match snap {
            ServerRecordSnapshot::Typed {
                baseline,
                server_rev,
                is_fields_backed,
            } => ((*baseline).clone(), Some(baseline), server_rev, is_fields_backed),
            ServerRecordSnapshot::Fields {
                row_id,
                fields,
                server_rev,
            } => {
                let Some(decoded) = R::from_fields(&row_id, &fields) else {
                    return false;
                };
                (decoded, None, server_rev, true)
            }
        };

        f(&mut next);
        if next.entity_id().as_str() != resolved_id.as_ref() {
            drop(next);
            drop(baseline_opt);
            return false;
        }
        let next_fields = needs_fields.then(|| next.to_fields());

        self.finish_server_patch(
            before_clear_epoch,
            id,
            &resolved_id,
            (next, next_fields),
            baseline_opt,
            |cache, resolved, (next, next_fields), changed, jobs| {
                cache.commit_patched_server_record_inner(
                    resolved,
                    next,
                    next_fields,
                    Some(before_server_rev),
                    changed,
                    jobs,
                )
            },
        )
    }

    fn finish_server_patch<T, B>(
        &self,
        before_clear_epoch: u64,
        id: &str,
        resolved_id: &str,
        payload: T,
        baseline: Option<B>,
        commit: impl FnOnce(
            &mut EntityCache,
            &str,
            T,
            &mut BTreeSet<RecordKey>,
            &mut Vec<EntityRecomputeJob>,
        ) -> Result<(), T>,
    ) -> bool {
        let outcome = self.inner.state.with(|s| {
            if self.clear_epoch() != before_clear_epoch {
                return Err(payload);
            }
            let resolved = if id.starts_with(TEMP_ID_PREFIX) {
                s.outbox.resolve_id_str(id)
            } else {
                id
            };
            if resolved != resolved_id {
                return Err(payload);
            }
            let mut changed = BTreeSet::new();
            let mut jobs = Vec::new();
            commit(&mut s.cache, resolved, payload, &mut changed, &mut jobs)?;
            s.cache.apply_recompute_jobs_inline(jobs);
            s.cache.notify_changed(&changed);
            let wake = s.cache.has_dirty().then(|| s.wake_cb.clone()).flatten();
            Ok((
                s.cache.take_deferred_jobs(),
                s.cache.take_deferred_notifications(),
                wake,
            ))
        });

        drop(baseline);
        match outcome {
            Ok((jobs, notifs, wake)) => {
                self.flush_deferred(jobs, notifs, wake, None);
                true
            }
            Err(rejected) => {
                drop(rejected);
                false
            }
        }
    }

    pub(super) fn recompute_jobs_outside_lock(
        &self,
        jobs: Vec<EntityRecomputeJob>,
    ) -> Option<WakeCallback> {
        let mut jobs = dedup_latest_recompute_jobs(jobs);
        let mut wake_out = None;
        while !jobs.is_empty() {
            let computed: Vec<_> = jobs
                .iter()
                .map(|job| (job.key.clone(), job.rev, fold_entity_recompute_job(job)))
                .collect();
            jobs.clear();

            let (wake, drops) = self.inner.state.with(|s| {
                let mut wake_cb = None;
                let mut retried_keys = BTreeSet::new();
                let mut drops: Vec<SharedAny> = Vec::new();
                for (key, rev, result) in computed {
                    if let Some(tbl) = s.cache.tables.get_mut(&key.table)
                        && let Some(cell) = tbl.records.get_mut(&key.id)
                    {
                        if cell.optimistic_rev == rev {
                            if let Some((_, old)) =
                                core::mem::replace(&mut cell.materialized_typed, result)
                            {
                                drops.push(old);
                            }
                            s.cache.mark_record_dirty(&key.table, &key.id);
                            wake_cb = s.wake_cb.clone();
                        } else {
                            if let Some((_, unused)) = result {
                                drops.push(unused);
                            }
                            if retried_keys.insert(key.clone()) {
                                let (retry, replaced) =
                                    cell.prepare_recompute_job(&key.table, &key.id);
                                if let Some(old) = replaced {
                                    drops.push(old);
                                }
                                if let Some(retry) = retry {
                                    upsert_recompute_job(&mut jobs, retry, &mut drops);
                                }
                            }
                        }
                    } else if let Some((_, unused)) = result {
                        drops.push(unused);
                    }
                }
                s.cache.drain_deferred_drops_into(&mut drops);
                (wake_cb, drops)
            });
            drop(drops);
            if wake.is_some() {
                wake_out = wake;
            }
        }
        wake_out
    }
}
