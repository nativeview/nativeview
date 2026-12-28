//! Concrete per-node parameter override registry ([`ParamOverrideStore`]) and shared
//! zero-allocation sorting, slicing, and diff helpers for [`NvParamOverride`] slabs.

use core::cmp::Ordering as CmpOrdering;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use nativeview_abi::{NodeId, NvParamOverride, NV_PARAM_OVERRIDE_KIND_MAX};

/// Closure sampling live [`NvParamOverride`] entries for `node` into `out`, returning `true`
/// when any sampled parameter is still actively animating.
pub type ParamSamplerFn = Arc<dyn Fn(NodeId, &mut Vec<NvParamOverride>) -> bool + Send + Sync>;

type ParamWakeFn = Arc<dyn Fn() + Send + Sync>;

/// Process-wide or standalone concrete registry of per-node [`NvParamOverride`] samplers and
/// wake subscribers.
///
/// Designed for zero-allocation steady-state sampling (`sample_into`) and deadlock-free
/// re-entrant wakeups (`notify_changed` snapshots and releases its lock before invoking callbacks).
pub struct ParamOverrideStore {
    has_samplers: AtomicBool,
    samplers: RwLock<Vec<(u64, ParamSamplerFn)>>,
    wakes: Mutex<Vec<(u64, ParamWakeFn)>>,
    next_wake_id: AtomicU64,
}

impl Default for ParamOverrideStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ParamOverrideStore {
    /// Creates an empty [`ParamOverrideStore`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            has_samplers: AtomicBool::new(false),
            samplers: RwLock::new(Vec::new()),
            wakes: Mutex::new(Vec::new()),
            next_wake_id: AtomicU64::new(1),
        }
    }

    /// Returns the process-wide shared [`ParamOverrideStore`].
    #[must_use]
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<ParamOverrideStore> = OnceLock::new();
        GLOBAL.get_or_init(Self::new)
    }

    /// Lock-free O(1) check returning `true` when at least one sampler is registered.
    #[inline]
    pub fn has_samplers(&self) -> bool {
        self.has_samplers.load(Ordering::Acquire)
    }

    /// Registers or replaces the parameter sampler owned by `owner`.
    pub fn register_sampler(&self, owner: u64, sampler: ParamSamplerFn) {
        let mut guard = self.samplers.write().unwrap_or_else(|e| e.into_inner());
        if let Some((_, existing)) = guard.iter_mut().find(|(id, _)| *id == owner) {
            *existing = sampler;
        } else {
            guard.push((owner, sampler));
        }
        self.has_samplers.store(!guard.is_empty(), Ordering::Release);
    }

    /// Removes the parameter sampler owned by `owner`, updating [`Self::has_samplers`].
    pub fn unregister_sampler(&self, owner: u64) {
        let mut guard = self.samplers.write().unwrap_or_else(|e| e.into_inner());
        guard.retain(|(id, _)| *id != owner);
        self.has_samplers.store(!guard.is_empty(), Ordering::Release);
    }

    /// Subscribes a wake callback invoked by [`Self::notify_changed`], returning its handle ID.
    pub fn subscribe_wake(&self, cb: Arc<dyn Fn() + Send + Sync>) -> u64 {
        let id = self.next_wake_id.fetch_add(1, Ordering::Relaxed);
        let mut guard = self.wakes.lock().unwrap_or_else(|e| e.into_inner());
        guard.push((id, cb));
        id
    }

    /// Unsubscribes the wake callback previously registered under `id`.
    pub fn unsubscribe_wake(&self, id: u64) {
        let mut guard = self.wakes.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|(wid, _)| *wid != id);
    }

    /// Notifies every subscribed wake callback. Snapshots callbacks under lock and releases the
    /// lock BEFORE invoking them so re-entrant [`Self::sample_into`], subscribe, or notify calls
    /// can never deadlock.
    pub fn notify_changed(&self) {
        let callbacks: Vec<ParamWakeFn> = {
            let guard = self.wakes.lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_empty() {
                return;
            }
            guard.iter().map(|(_, cb)| Arc::clone(cb)).collect()
        };
        for cb in callbacks {
            cb();
        }
    }

    /// Clears `out` (preserving capacity), samples every registered sampler for `node`, filters
    /// invalid entries, sanitizes, stably sorts by `(node_id.raw(), key)`, and deduplicates in
    /// place keeping the last writer (0 allocations once `out` is warm). Returns `true` when any
    /// sampler reported an actively animating parameter.
    pub fn sample_into(&self, node: NodeId, out: &mut Vec<NvParamOverride>) -> bool {
        out.clear();
        if !self.has_samplers() {
            return false;
        }
        let mut any_animating = false;
        {
            let guard = self.samplers.read().unwrap_or_else(|e| e.into_inner());
            for (_, sampler) in guard.iter() {
                any_animating |= sampler(node, out);
            }
        }
        finalize_param_overrides_vec(out);
        any_animating
    }
}

#[inline]
const fn key_of(ov: &NvParamOverride) -> (u32, u64) {
    (ov.node_id.raw(), ov.key)
}

#[inline]
const fn param_eq_exact(a: &NvParamOverride, b: &NvParamOverride) -> bool {
    a.kind == b.kind
        && a.values[0].to_bits() == b.values[0].to_bits()
        && a.values[1].to_bits() == b.values[1].to_bits()
        && a.values[2].to_bits() == b.values[2].to_bits()
        && a.values[3].to_bits() == b.values[3].to_bits()
}

/// Strictly stable, zero-allocation in-place merge/insertion sort by `(node_id.raw(), key)`.
fn stable_sort_in_place(slice: &mut [NvParamOverride]) {
    const INSERTION_THRESHOLD: usize = 32;
    let n = slice.len();
    if n <= 1 {
        return;
    }
    if n <= INSERTION_THRESHOLD {
        for i in 1..n {
            let k = key_of(&slice[i]);
            let mut j = i;
            while j > 0 && key_of(&slice[j - 1]) > k {
                slice.swap(j - 1, j);
                j -= 1;
            }
        }
        return;
    }
    let mid = n / 2;
    stable_sort_in_place(&mut slice[..mid]);
    stable_sort_in_place(&mut slice[mid..]);
    merge_in_place(slice, mid);
}

fn merge_in_place(slice: &mut [NvParamOverride], mid: usize) {
    let n = slice.len();
    if mid == 0 || mid == n || key_of(&slice[mid - 1]) <= key_of(&slice[mid]) {
        return;
    }
    if mid == 1 {
        let pos = slice[1..].partition_point(|x| key_of(x) < key_of(&slice[0]));
        slice[..=pos].rotate_left(1);
        return;
    }
    if n - mid == 1 {
        let pos = slice[..mid].partition_point(|x| key_of(x) <= key_of(&slice[mid]));
        slice[pos..].rotate_right(1);
        return;
    }
    if mid >= n - mid {
        let l_mid = mid / 2;
        let pivot = key_of(&slice[l_mid]);
        let r_mid = mid + slice[mid..].partition_point(|x| key_of(x) < pivot);
        slice[l_mid..r_mid].rotate_left(mid - l_mid);
        let new_mid = l_mid + (r_mid - mid);
        merge_in_place(&mut slice[..new_mid], l_mid);
        merge_in_place(&mut slice[new_mid + 1..], mid - l_mid - 1);
    } else {
        let r_mid = mid + (n - mid) / 2;
        let pivot = key_of(&slice[r_mid]);
        let l_mid = slice[..mid].partition_point(|x| key_of(x) <= pivot);
        slice[l_mid..=r_mid].rotate_left(mid - l_mid);
        let new_mid = l_mid + (r_mid - mid);
        merge_in_place(&mut slice[..new_mid], l_mid);
        merge_in_place(&mut slice[new_mid + 1..], mid - l_mid);
    }
}

/// Filters out null nodes and invalid `kind > NV_PARAM_OVERRIDE_KIND_MAX`, canonicalizes each
/// entry via [`NvParamOverride::sanitized`], stably sorts ascending by `(node_id.raw(), key)`,
/// and deduplicates in place keeping the last writer (strictly 0 heap allocations).
pub fn finalize_param_overrides_vec(buf: &mut Vec<NvParamOverride>) {
    let mut write = 0usize;
    for read in 0..buf.len() {
        let ov = buf[read];
        if !ov.node_id.is_null() && ov.kind <= NV_PARAM_OVERRIDE_KIND_MAX {
            buf[write] = ov.sanitized();
            write += 1;
        }
    }
    buf.truncate(write);
    if buf.len() <= 1 {
        return;
    }
    let already_strictly_sorted = buf.windows(2).all(|w| key_of(&w[0]) < key_of(&w[1]));
    if already_strictly_sorted {
        return;
    }
    stable_sort_in_place(buf);
    let mut out = 0usize;
    for read in 0..buf.len() {
        if out > 0 && key_of(&buf[out - 1]) == key_of(&buf[read]) {
            buf[out - 1] = buf[read];
        } else {
            buf[out] = buf[read];
            out += 1;
        }
    }
    buf.truncate(out);
}

/// O(log N) binary-search lookup returning the contiguous slice of [`NvParamOverride`] records
/// targeting `node` from a `sorted` slab finalized by [`finalize_param_overrides_vec`].
#[inline]
#[must_use]
pub fn param_overrides_slice_of(
    sorted: &[NvParamOverride],
    node: NodeId,
) -> &[NvParamOverride] {
    if sorted.is_empty() || node.is_null() {
        return &[];
    }
    let raw = node.raw();
    let start = sorted.partition_point(|ov| ov.node_id.raw() < raw);
    if start >= sorted.len() || sorted[start].node_id.raw() != raw {
        return &[];
    }
    let end = start + sorted[start..].partition_point(|ov| ov.node_id.raw() == raw);
    &sorted[start..end]
}

/// Sorted two-pointer diff between `prev` and `cur` (both finalized via
/// [`finalize_param_overrides_vec`]) plus explicit `settled` node notifications, writing sorted,
/// deduplicated dirty `NodeId`s into `out_dirty` with zero heap allocations once warm.
///
/// Compares `kind` and `values[0..4].to_bits()` bit-exact so `I32` bit patterns and sign/value
/// transitions are never missed.
pub fn diff_param_overrides(
    prev: &[NvParamOverride],
    cur: &[NvParamOverride],
    settled: &[NodeId],
    out_dirty: &mut Vec<NodeId>,
) {
    out_dirty.clear();
    let (mut i, mut j) = (0usize, 0usize);
    while i < prev.len() && j < cur.len() {
        let a = &prev[i];
        let b = &cur[j];
        match key_of(a).cmp(&key_of(b)) {
            CmpOrdering::Less => {
                if !a.node_id.is_null() && out_dirty.last() != Some(&a.node_id) {
                    out_dirty.push(a.node_id);
                }
                i += 1;
            }
            CmpOrdering::Greater => {
                if !b.node_id.is_null() && out_dirty.last() != Some(&b.node_id) {
                    out_dirty.push(b.node_id);
                }
                j += 1;
            }
            CmpOrdering::Equal => {
                if !param_eq_exact(a, b)
                    && !b.node_id.is_null()
                    && out_dirty.last() != Some(&b.node_id)
                {
                    out_dirty.push(b.node_id);
                }
                i += 1;
                j += 1;
            }
        }
    }
    while i < prev.len() {
        let n = prev[i].node_id;
        if !n.is_null() && out_dirty.last() != Some(&n) {
            out_dirty.push(n);
        }
        i += 1;
    }
    while j < cur.len() {
        let n = cur[j].node_id;
        if !n.is_null() && out_dirty.last() != Some(&n) {
            out_dirty.push(n);
        }
        j += 1;
    }
    if !settled.is_empty() {
        let mut added = false;
        for &n in settled {
            if !n.is_null() {
                out_dirty.push(n);
                added = true;
            }
        }
        if added {
            out_dirty.sort_unstable_by_key(|n| n.raw());
            out_dirty.dedup();
        }
    }
}
