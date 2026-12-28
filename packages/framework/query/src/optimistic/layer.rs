//! Rebaseable optimistic patch layers and lock-free [`RecomputeJob`] folding.

use core::any::Any;

use nativeview_rpc::{MaybeSend, MaybeSync};

use crate::slab::{QueryMeta, QueryPayload, QuerySlotId};
use crate::types::{into_shared_any, MutationId, Shared, SharedAny};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) type PatchFn = Shared<dyn Fn(Option<&dyn Any>) -> Option<SharedAny> + Send + Sync>;

#[cfg(target_arch = "wasm32")]
pub(crate) type PatchFn = Shared<dyn Fn(Option<&dyn Any>) -> Option<SharedAny>>;

pub(crate) struct OptimisticLayer {
    pub mutation_id: MutationId,
    /// When `Some(gen)`, this layer was created by a mutation that succeeded and invalidated this
    /// slot at `fetch_gen == gen`; it retires automatically once a fetch `>= gen` commits.
    pub settle_on_fetch_gen: Option<u32>,
    /// `true` for `upsert_query` / `seed_query` layers that can synthesize an optimistic value
    /// even when `payload.committed` is `None`.
    pub can_seed: bool,
    pub apply: PatchFn,
}

impl OptimisticLayer {
    pub(crate) fn typed<T, F>(mutation_id: MutationId, f: F) -> Self
    where
        T: MaybeSend + MaybeSync + 'static,
        F: Fn(&T) -> T + MaybeSend + MaybeSync + 'static,
    {
        Self {
            mutation_id,
            settle_on_fetch_gen: None,
            can_seed: false,
            apply: Shared::new(move |cur: Option<&dyn Any>| {
                let any = cur?;
                #[expect(
                    clippy::disallowed_methods,
                    reason = "type-erased query optimistic patch layer"
                )]
                let typed = any.downcast_ref::<T>()?;
                Some(into_shared_any(f(typed)))
            }),
        }
    }

    pub(crate) fn upsert<T, F>(mutation_id: MutationId, f: F) -> Self
    where
        T: MaybeSend + MaybeSync + 'static,
        F: Fn(Option<&T>) -> T + MaybeSend + MaybeSync + 'static,
    {
        Self {
            mutation_id,
            settle_on_fetch_gen: None,
            can_seed: true,
            apply: Shared::new(move |cur: Option<&dyn Any>| {
                let typed = cur.and_then(|any| {
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "type-erased query optimistic upsert layer"
                    )]
                    any.downcast_ref::<T>()
                });
                Some(into_shared_any(f(typed)))
            }),
        }
    }

    pub(crate) fn from_typed_fn(mutation_id: MutationId, apply: PatchFn) -> Self {
        Self {
            mutation_id,
            settle_on_fetch_gen: None,
            can_seed: false,
            apply,
        }
    }

    pub(crate) fn seed(mutation_id: MutationId, value: SharedAny) -> Self {
        Self {
            mutation_id,
            settle_on_fetch_gen: None,
            can_seed: true,
            apply: Shared::new(move |_cur: Option<&dyn Any>| Some(Shared::clone(&value))),
        }
    }
}

/// Snapshot of a slot's committed value and optimistic layer closures prepared under the cache
/// lock so all user transforms execute strictly OUTSIDE the lock (preventing native deadlocks and
/// `wasm32` `RefCell` re-entrancy panics).
pub(crate) struct RecomputeJob {
    pub slot: QuerySlotId,
    pub generation: u32,
    pub rev: u16,
    pub committed: Option<SharedAny>,
    pub layers: Vec<PatchFn>,
}

/// Prepares a lock-free [`RecomputeJob`] for `slot`, or clears `effective_optimistic` immediately
/// when no layers exist or no layer can seed an uncommitted slot, pushing any cleared
/// `effective_optimistic` value into `drops` so callers holding `CacheLock` drop user values
/// strictly outside the lock.
pub(crate) fn prepare_recompute_job_collecting(
    slot: QuerySlotId,
    meta: &mut QueryMeta,
    payload: &mut QueryPayload,
    drops: &mut Vec<SharedAny>,
) -> Option<RecomputeJob> {
    meta.optimistic_rev = meta.optimistic_rev.wrapping_add(1);
    if payload.optimistic_layers.is_empty() {
        if let Some(old) = payload.effective_optimistic.take() {
            drops.push(old);
        }
        return None;
    }
    if payload.committed.is_none() && payload.raw_response.is_some() {
        // Defer folding until lazy `read()` decodes the hydrated `raw_response` so `upsert_query`
        // never executes with a bogus `None` over hydrated data.
        if let Some(old) = payload.effective_optimistic.take() {
            drops.push(old);
        }
        return None;
    }
    if payload.committed.is_none()
        && !payload.optimistic_layers.iter().any(|layer| layer.can_seed)
    {
        if let Some(old) = payload.effective_optimistic.take() {
            drops.push(old);
        }
        return None;
    }
    let layers = payload
        .optimistic_layers
        .iter()
        .map(|l| Shared::clone(&l.apply))
        .collect();
    Some(RecomputeJob {
        slot,
        generation: meta.slot_gen,
        rev: meta.optimistic_rev,
        committed: payload.committed.as_ref().map(Shared::clone),
        layers,
    })
}

/// Executes every optimistic layer closure in submission order outside the cache lock, starting
/// from `job.committed` (`Option<SharedAny>`).
pub(crate) fn fold_recompute_job(job: &RecomputeJob) -> Option<SharedAny> {
    fold_layers(job.committed.as_ref().map(Shared::clone), &job.layers)
}

/// Folds `layers` in submission order onto `initial` strictly outside the cache lock.
pub(crate) fn fold_layers(initial: Option<SharedAny>, layers: &[PatchFn]) -> Option<SharedAny> {
    let mut cur = initial;
    for layer in layers {
        let cur_ref = cur.as_deref().map(|a| a as &dyn Any);
        if let Some(next) = (layer)(cur_ref) {
            cur = Some(next);
        }
    }
    cur
}

/// Retires optimistic layers settled by a fetch at `completed_fetch_gen`, moving retired layers
/// into `dropped_layers` so callers drop closures and seeded payloads strictly outside `CacheLock`
/// (caller recomputes effective value outside the lock via [`prepare_recompute_job_collecting`]).
pub(crate) fn settle_layers_up_to(
    payload: &mut QueryPayload,
    completed_fetch_gen: u32,
    dropped_layers: &mut Vec<OptimisticLayer>,
) {
    if payload.optimistic_layers.is_empty() {
        return;
    }
    let mut kept = Vec::with_capacity(payload.optimistic_layers.len());
    for layer in payload.optimistic_layers.drain(..) {
        let keep = match layer.settle_on_fetch_gen {
            Some(target_gen) => (completed_fetch_gen.wrapping_sub(target_gen) as i32) < 0,
            None => true,
        };
        if keep {
            kept.push(layer);
        } else {
            dropped_layers.push(layer);
        }
    }
    payload.optimistic_layers = kept;
}

/// Removes every optimistic layer owned by `mutation_id`, moving removed layers into
/// `dropped_layers` so callers drop closures and seeded payloads strictly outside `CacheLock`.
pub(crate) fn remove_mutation_layers(
    payload: &mut QueryPayload,
    mutation_id: MutationId,
    dropped_layers: &mut Vec<OptimisticLayer>,
) -> bool {
    if payload.optimistic_layers.is_empty() {
        return false;
    }
    let before = payload.optimistic_layers.len();
    let mut kept = Vec::with_capacity(before);
    for layer in payload.optimistic_layers.drain(..) {
        if layer.mutation_id == mutation_id {
            dropped_layers.push(layer);
        } else {
            kept.push(layer);
        }
    }
    payload.optimistic_layers = kept;
    payload.optimistic_layers.len() != before
}

/// Marks every layer owned by `mutation_id` on `payload` to settle once `settle_gen` commits.
pub(crate) fn mark_mutation_settling(
    payload: &mut QueryPayload,
    mutation_id: MutationId,
    settle_gen: u32,
) -> bool {
    if payload.optimistic_layers.is_empty() {
        return false;
    }
    let mut touched = false;
    for layer in &mut payload.optimistic_layers {
        if layer.mutation_id == mutation_id {
            layer.settle_on_fetch_gen = Some(settle_gen);
            touched = true;
        }
    }
    touched
}

pub(crate) fn apply_layer_to_slot(payload: &mut QueryPayload, layer: OptimisticLayer) {
    payload.optimistic_layers.push(layer);
}
