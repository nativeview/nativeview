//! Lock-free server-baseline typed reads and partial server patches on [`super::EntityStore`].

use std::collections::BTreeSet;

use crate::types::Shared;

use super::store::EntityStore;
use super::value::{Entity, TEMP_ID_PREFIX};

impl EntityStore {
    /// Zero-allocation warm read of ONLY the live server-committed [`Entity`] in `E::TABLE`,
    /// automatically resolving rewritten `tmp:` IDs without allocating and ignoring all active
    /// optimistic overlays.
    ///
    /// Returns `None` if no live server baseline of type `E` exists (including tombstoned rows or
    /// optimistic-only inserts).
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

    /// Patches ONLY the live server-committed baseline of `(E::TABLE, id)` via `f`, leaving all
    /// active optimistic overlays intact and rebasing them onto the updated server baseline.
    ///
    /// The user closure `f` runs strictly outside the store lock on a cloned baseline so
    /// re-entrant store reads never deadlock (native) or panic (`wasm32`). If the server baseline
    /// is concurrently deleted, cleared, or replaced before commit, the stale patch is discarded
    /// and `false` is returned without clobbering newer server state.
    ///
    /// Returns `true` when the server baseline was updated and observers were notified.
    pub fn patch_server<E: Entity + Clone>(&self, id: &str, f: impl FnOnce(&mut E)) -> bool {
        let Some((baseline, before_ver, to_fields, before_clear_epoch)) =
            self.inner.state.with(|s| {
                let resolved = if id.starts_with(TEMP_ID_PREFIX) {
                    s.outbox.resolve_id_str(id)
                } else {
                    id
                };
                let (baseline, ver, to_fields) = s.cache.server_typed_snapshot::<E>(resolved)?;
                Some((baseline, ver, to_fields, self.clear_epoch()))
            })
        else {
            return false;
        };

        // Run user closure and optional `EntityRecord` field sync strictly outside `CacheLock`.
        let mut next = (*baseline).clone();
        f(&mut next);
        let next_fields = to_fields.and_then(|tf| tf(&next));
        let expected_ptr = Shared::as_ptr(&baseline).cast::<()>();

        let outcome = self.inner.state.with(|s| {
            if self.clear_epoch() != before_clear_epoch {
                return Err((next, next_fields));
            }
            let resolved = if id.starts_with(TEMP_ID_PREFIX) {
                s.outbox.resolve_id_str(id)
            } else {
                id
            };
            let mut changed = BTreeSet::new();
            let mut jobs = Vec::new();
            let old_tv = s.cache.commit_patched_server_typed_inner(
                resolved,
                next,
                next_fields,
                Some((expected_ptr, before_ver)),
                &mut changed,
                &mut jobs,
            )?;
            s.cache.apply_recompute_jobs_inline(jobs);
            s.cache.notify_changed(&changed);
            let wake = s.cache.has_dirty().then(|| s.wake_cb.clone()).flatten();
            Ok((
                old_tv,
                s.cache.take_deferred_jobs(),
                s.cache.take_deferred_notifications(),
                wake,
            ))
        });

        drop(baseline);
        match outcome {
            Ok((old_tv, jobs, notifs, wake)) => {
                drop(old_tv);
                self.flush_deferred(jobs, notifs, wake, None);
                true
            }
            Err(rejected) => {
                drop(rejected);
                false
            }
        }
    }
}
