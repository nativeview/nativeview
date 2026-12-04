//! Lightweight 3-way conflict merge for `StateSlab` pre-mount hot-reload reconciliation.
//!
//! Lives directly inside `nativeview-reactive` so `nativeview-interop[reactive] -> nativeview-reactive`
//! remains a 100% acyclic DAG.

/// Policy governing how true 3-way conflicts (`local != base && incoming != base && local != incoming`)
/// are resolved during pre-mount hot-reload state reconciliation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SlabConflictPolicy {
    /// Keep the archived user-mutated value (default for hot-reload and hydration).
    #[default]
    PreferLocal,
    /// Adopt the newly compiled code's default value.
    PreferIncoming,
}

/// Classification of one 3-way merge between `base` (previous Frame-0 default), `local`
/// (archived live user state), and `incoming` (new code default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MergeOutcome {
    /// Neither side changed relative to `base`.
    Clean,
    /// Only user state diverged from `base`; keep `local`.
    LocalOnlyDirty,
    /// Only new code default diverged from `base`; adopt `incoming`.
    IncomingOnly,
    /// Both sides changed to the exact same representation.
    Converged,
    /// True conflict resolved by keeping `local` (`SlabConflictPolicy::PreferLocal`).
    ConflictLocal,
    /// True conflict resolved by adopting `incoming` (`SlabConflictPolicy::PreferIncoming`).
    ConflictIncoming,
}

/// Performs a pure, zero-allocation 3-way merge over raw slab slices (`&[u32]` or `&[u8]`).
///
/// Returns `(outcome, use_local)` where `use_local == true` means keep `local` (archived user
/// value) and `use_local == false` means adopt `incoming` (new code default).
#[inline]
pub fn merge_three_way<T: PartialEq>(
    base: Option<&[T]>,
    local: &[T],
    incoming: &[T],
    policy: SlabConflictPolicy,
) -> (MergeOutcome, bool) {
    let Some(base) = base else {
        // Without a base snapshot, fall back to preserving archived user state.
        return if local == incoming {
            (MergeOutcome::Converged, true)
        } else {
            (MergeOutcome::LocalOnlyDirty, true)
        };
    };

    let local_changed = local != base;
    let incoming_changed = incoming != base;

    match (local_changed, incoming_changed) {
        (false, false) => (MergeOutcome::Clean, false),
        (true, false) => (MergeOutcome::LocalOnlyDirty, true),
        (false, true) => (MergeOutcome::IncomingOnly, false),
        (true, true) if local == incoming => (MergeOutcome::Converged, true),
        (true, true) => match policy {
            SlabConflictPolicy::PreferLocal => (MergeOutcome::ConflictLocal, true),
            SlabConflictPolicy::PreferIncoming => (MergeOutcome::ConflictIncoming, false),
        },
    }
}
