//! Scoped subtree dehydration (`dump_scope_subtree`) and scoped rehydration
//! (`with_scope_snapshot`) built directly on `StateSlab` and `NVSS` v1 snapshots.

use std::rc::Rc;

use nativeview_abi::xxh64;

use crate::ids::{ScopeId, SlotId};
use crate::runtime::{in_scope, RuntimeInner};

use super::snapshot::{ParsedSnapshot, SnapshotError, SLOT_HEADER_BYTES, SNAPSHOT_HEADER_BYTES};
use super::{SlotHeader, StateSlab, SLOT_STORAGE_BYTES, SLOT_VOLATILE};

/// Non-live metadata header flag used to carry subtree root metadata inside an `NVSS` v1 snapshot
/// without affecting `by_key` lookups, slot counts, or snapshot diffs.
pub(crate) const SLOT_SCOPE_META: u32 = 1 << 4;

/// Deterministic `type_tag` identifying the subtree root `path_hash` metadata record.
pub(crate) const SCOPE_ROOT_META_TAG: u64 = xxh64(b"nv.scope.subtree_root_path_hash", 0);

impl StateSlab {
    /// Returns the owning [`ScopeId`] of a live slot, if alive.
    #[inline]
    pub(crate) fn owner_scope(&self, id: SlotId) -> Option<ScopeId> {
        self.is_alive(id)
            .then(|| self.meta[id.index as usize].owner_scope)
    }

    /// Returns the index of the innermost active scoped snapshot whose root satisfies `matches`.
    #[inline]
    pub(crate) fn matching_scoped_snapshot(&self, mut matches: impl FnMut(ScopeId) -> bool) -> Option<usize> {
        self.scoped_snapshots
            .iter()
            .rposition(|(root, _)| matches(*root))
    }

    /// Pushes a parsed scoped snapshot for `scope`, returning its saved root `path_hash` (if any).
    pub(crate) fn push_scoped_snapshot(&mut self, scope: ScopeId, parsed: ParsedSnapshot) -> Option<u64> {
        let saved_hash = parsed.scope_root_path_hash;
        self.scoped_snapshots.push((scope, parsed));
        saved_hash
    }

    /// Pops the top scoped snapshot pushed by [`Self::push_scoped_snapshot`].
    pub(crate) fn pop_scoped_snapshot(&mut self) {
        if let Some((_, snap)) = self.scoped_snapshots.pop() {
            self.hydration_report.unclaimed_snapshot_slots = snap.unclaimed_count();
        }
    }

    /// Encodes all live, non-volatile slots in `slot_ids` into an `NVSS` v1 snapshot, embedding
    /// `root_path_hash` in a non-live `SLOT_SCOPE_META` record so remounting under a different
    /// parent child ordinal preserves deterministic call-site keys.
    pub(crate) fn dump_slots_for_scope(
        &self,
        root_path_hash: Option<u64>,
        slot_ids: &[SlotId],
    ) -> Vec<u8> {
        let mut filtered_headers: Vec<SlotHeader> = Vec::with_capacity(slot_ids.len() + 1);
        let mut packed_words: Vec<u32> = Vec::new();
        let mut packed_bytes: Vec<u8> = Vec::new();

        if let Some(path_hash) = root_path_hash {
            filtered_headers.push(SlotHeader {
                key: path_hash,
                type_tag: SCOPE_ROOT_META_TAG,
                offset: 0,
                len: 0,
                flags: SLOT_SCOPE_META,
            });
        }

        for &id in slot_ids {
            if !self.is_alive(id) {
                continue;
            }
            let i = id.index as usize;
            let hdr = self.headers[i];
            if (hdr.flags & SLOT_VOLATILE) != 0 {
                continue;
            }
            let mut copy = hdr;
            if (hdr.flags & SLOT_STORAGE_BYTES) != 0 {
                let slice = self.bytes.get(self.meta[i].byte_span);
                copy.offset = u32::try_from(packed_bytes.len()).expect("snapshot bytes overflow");
                copy.len = u32::try_from(slice.len()).expect("snapshot len overflow");
                packed_bytes.extend_from_slice(slice);
            } else {
                let slice = self.words.get(self.meta[i].word_span);
                copy.offset = u32::try_from(packed_words.len()).expect("snapshot words overflow");
                copy.len = u32::try_from(slice.len()).expect("snapshot len overflow");
                packed_words.extend_from_slice(slice);
            }
            filtered_headers.push(copy);
        }

        let payload_len =
            filtered_headers.len() * SLOT_HEADER_BYTES + packed_words.len() * 4 + packed_bytes.len();
        let mut out = Vec::with_capacity(SNAPSHOT_HEADER_BYTES + payload_len);
        out.resize(SNAPSHOT_HEADER_BYTES, 0);

        for hdr in &filtered_headers {
            hdr.encode_le(&mut out);
        }
        for &w in &packed_words {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out.extend_from_slice(&packed_bytes);

        Self::finalize_header(
            &mut out,
            filtered_headers.len(),
            packed_words.len(),
            packed_bytes.len(),
        );
        out
    }
}

pub(crate) fn dump_scope_subtree_inner(rt: &RuntimeInner, scope: ScopeId) -> Vec<u8> {
    let (root_path_hash, slot_ids) = rt.core.borrow().scopes.collect_subtree_flat_slots(scope);
    rt.state_slab
        .borrow()
        .dump_slots_for_scope(root_path_hash, &slot_ids)
}

struct ScopedSnapshotGuard {
    rt: Rc<RuntimeInner>,
}

impl Drop for ScopedSnapshotGuard {
    fn drop(&mut self) {
        self.rt
            .scoped_snapshot_depth
            .set(self.rt.scoped_snapshot_depth.get().saturating_sub(1));
        self.rt.state_slab.borrow_mut().pop_scoped_snapshot();
    }
}

pub(crate) fn with_scope_snapshot_inner<R>(
    rt: &Rc<RuntimeInner>,
    scope: ScopeId,
    bytes: &[u8],
    f: impl FnOnce() -> R,
) -> Result<R, SnapshotError> {
    let parsed = ParsedSnapshot::parse(bytes)?;
    let saved_hash = rt.state_slab.borrow_mut().push_scoped_snapshot(scope, parsed);
    rt.scoped_snapshot_depth
        .set(rt.scoped_snapshot_depth.get().saturating_add(1));
    let _snap_guard = ScopedSnapshotGuard { rt: Rc::clone(rt) };
    if let Some(hash) = saved_hash {
        rt.core
            .borrow_mut()
            .scopes
            .restore_fresh_path_hash(scope, hash);
    }
    Ok(in_scope(scope, f))
}
