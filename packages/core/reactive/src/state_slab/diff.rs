//! Pure binary `StateSlab` snapshot inspection ([`inspect_state_snapshot`]) and deterministic
//! slot-level diffing ([`diff_state_snapshots`]) backing time-travel replay inspectors.
//!
//! Reuses [`ParsedSnapshot::parse`] so magic, version, bounds, and `XXH64` checksum validation
//! stay single-sourced with `StateSlab` hydration and hot-reload.

use nativeview_abi::ByteLen;

use super::flat::SlabData;
use super::snapshot::ParsedSnapshot;
use super::SnapshotError;

/// Zero-cost `#[repr(transparent)]` word-pool length in `u32` words.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WordCount(pub u32);

impl WordCount {
    /// Zero words (`0`).
    pub const ZERO: Self = Self(0);

    /// Returns the raw `u32` word count.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the word count widened to `usize`.
    #[inline(always)]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

impl From<u32> for WordCount {
    #[inline(always)]
    fn from(v: u32) -> Self {
        Self(v)
    }
}

/// Compact metadata summary decoded from a validated `NVSS` binary `StateSlab` snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SnapshotSummary {
    /// Number of live signal slots stored in the snapshot.
    pub slot_count: u32,
    /// Number of `u32` words in the snapshot's word pool.
    pub words_len: WordCount,
    /// Number of `u8` bytes in the snapshot's byte pool.
    pub bytes_len: ByteLen,
    /// Verified `XXH64` checksum over the snapshot payload.
    pub checksum: u64,
}

/// Kind of change detected for a single `StateSlab` slot between two snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SlotChangeKind {
    /// Slot key exists in `after` but not in `before`.
    Added,
    /// Slot key exists in `before` but not in `after`.
    Removed,
    /// Slot key and `type_tag` match, but raw word/byte payload changed.
    Modified,
    /// Slot key exists in both snapshots with a different `type_tag`.
    TypeChanged,
}

/// One deterministic slot-level difference between two `StateSlab` snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SlotChange {
    /// 64-bit deterministic slot key (`slot_key(name)` or call-site hash).
    pub key: u64,
    /// Compile-time `XXH64` `FlatState::TYPE_TAG` (from `after`, or `before` for [`SlotChangeKind::Removed`]).
    pub type_tag: u64,
    /// Classification of the slot mutation.
    pub kind: SlotChangeKind,
}

/// Deterministic slot-level diff between two validated `NVSS` `StateSlab` snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SnapshotDiff {
    /// Live slot count in the `before` snapshot.
    pub before_slots: u32,
    /// Live slot count in the `after` snapshot.
    pub after_slots: u32,
    /// Slot-level changes sorted ascending by [`SlotChange::key`].
    pub changes: Vec<SlotChange>,
}

impl SnapshotDiff {
    /// Returns `true` when both snapshots have identical live slot sets and payloads.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

#[inline]
fn slab_data_eq(a: SlabData<'_>, b: SlabData<'_>) -> bool {
    match (a, b) {
        (SlabData::Words(wa), SlabData::Words(wb)) => wa == wb,
        (SlabData::Bytes(ba), SlabData::Bytes(bb)) => ba == bb,
        _ => false,
    }
}

/// Validated, pre-parsed `NVSS` binary `StateSlab` snapshot reusable across both summary
/// inspection and multiple diff computations without re-verifying `XXH64` checksums.
pub struct ParsedStateSnapshot {
    inner: ParsedSnapshot,
}

impl ParsedStateSnapshot {
    /// Parses and checksum-validates `raw` (`NVSS`) once.
    #[inline]
    pub fn parse(raw: &[u8]) -> Result<Self, SnapshotError> {
        ParsedSnapshot::parse(raw).map(|inner| Self { inner })
    }

    /// Returns the compact metadata [`SnapshotSummary`] for this snapshot.
    #[inline]
    pub fn summary(&self) -> SnapshotSummary {
        self.inner.summary()
    }

    /// Computes a deterministic key-sorted [`SnapshotDiff`] from `self` (`before`) to `after`.
    pub fn diff_to(&self, after: &Self) -> SnapshotDiff {
        diff_parsed(&self.inner, &after.inner)
    }
}

fn diff_parsed(a: &ParsedSnapshot, b: &ParsedSnapshot) -> SnapshotDiff {
    let a_sum = a.summary();
    let b_sum = b.summary();

    let mut changes = Vec::new();
    for key in b.live_keys() {
        let Some((_, next_hdr, next_data)) = b.get_by_key(key) else {
            continue;
        };
        match a.get_by_key(key) {
            None => changes.push(SlotChange {
                key,
                type_tag: next_hdr.type_tag,
                kind: SlotChangeKind::Added,
            }),
            Some((_, prev_hdr, prev_data)) => {
                if prev_hdr.type_tag != next_hdr.type_tag {
                    changes.push(SlotChange {
                        key,
                        type_tag: next_hdr.type_tag,
                        kind: SlotChangeKind::TypeChanged,
                    });
                } else if !slab_data_eq(prev_data, next_data) {
                    changes.push(SlotChange {
                        key,
                        type_tag: next_hdr.type_tag,
                        kind: SlotChangeKind::Modified,
                    });
                }
            }
        }
    }
    for key in a.live_keys() {
        if b.get_by_key(key).is_none()
            && let Some((_, prev_hdr, _)) = a.get_by_key(key)
        {
            changes.push(SlotChange {
                key,
                type_tag: prev_hdr.type_tag,
                kind: SlotChangeKind::Removed,
            });
        }
    }
    changes.sort_unstable_by_key(|c| c.key);

    SnapshotDiff {
        before_slots: a_sum.slot_count,
        after_slots: b_sum.slot_count,
        changes,
    }
}

/// Validates an `NVSS` binary snapshot and returns its [`SnapshotSummary`].
pub fn inspect_state_snapshot(raw: &[u8]) -> Result<SnapshotSummary, SnapshotError> {
    ParsedStateSnapshot::parse(raw).map(|parsed| parsed.summary())
}

/// Validates two `NVSS` binary snapshots and computes their deterministic slot-level
/// [`SnapshotDiff`], sorted by slot key.
pub fn diff_state_snapshots(before: &[u8], after: &[u8]) -> Result<SnapshotDiff, SnapshotError> {
    let a = ParsedStateSnapshot::parse(before)?;
    let b = ParsedStateSnapshot::parse(after)?;
    Ok(a.diff_to(&b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{slot_key, FlushMode, ReactiveRuntime, Signal};

    #[test]
    fn inspect_and_diff_detect_added_modified_removed_and_identical_snapshots() {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
        let (snap0, snap1, snap2) = rt.run(|| {
            let count = Signal::persisted("counter", 1i32);
            let title = Signal::persisted("title", String::from("Alpha"));
            let s0 = rt.dump_all_state();

            count.set(42);
            let s1 = rt.dump_all_state();

            let _flag = Signal::persisted("flag", true);
            title.set(String::from("Beta"));
            let s2 = rt.dump_all_state();
            (s0, s1, s2)
        });

        let sum0 = inspect_state_snapshot(&snap0).expect("snap0 summary");
        assert_eq!(sum0.slot_count, 2);
        assert!(diff_state_snapshots(&snap0, &snap0).unwrap().is_empty());

        let d01 = diff_state_snapshots(&snap0, &snap1).expect("diff 0->1");
        assert_eq!(d01.before_slots, 2);
        assert_eq!(d01.after_slots, 2);
        assert_eq!(d01.changes.len(), 1);
        assert_eq!(d01.changes[0].key, slot_key("counter"));
        assert_eq!(d01.changes[0].kind, SlotChangeKind::Modified);

        let d12 = diff_state_snapshots(&snap1, &snap2).expect("diff 1->2");
        assert_eq!(d12.before_slots, 2);
        assert_eq!(d12.after_slots, 3);
        assert_eq!(d12.changes.len(), 2);
        assert!(d12.changes.iter().any(|c| c.key == slot_key("flag") && c.kind == SlotChangeKind::Added));
        assert!(d12.changes.iter().any(|c| c.key == slot_key("title") && c.kind == SlotChangeKind::Modified));

        // Reversing 2 -> 1 detects `flag` as Removed and `title` as Modified.
        let d21 = diff_state_snapshots(&snap2, &snap1).expect("diff 2->1");
        assert!(d21.changes.iter().any(|c| c.key == slot_key("flag") && c.kind == SlotChangeKind::Removed));
        assert!(d21.changes.iter().any(|c| c.key == slot_key("title") && c.kind == SlotChangeKind::Modified));

        // Corrupted checksum is rejected cleanly.
        let mut bad = snap1.clone();
        *bad.last_mut().unwrap() ^= 0xFF;
        assert!(matches!(inspect_state_snapshot(&bad), Err(SnapshotError::ChecksumMismatch)));
    }

    #[test]
    fn current_handle_captures_non_owning_weak_ref_and_never_disposes_root_on_drop() {
        assert!(ReactiveRuntime::current_handle().is_none());
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
        let leaked_handle = rt.run(|| {
            let cur = ReactiveRuntime::current_handle().expect("handle inside run()");
            assert!(cur.is_alive());
            let score = Signal::persisted("score", 10i32);
            let s0 = cur.dump_all_state().expect("live dump");
            score.set(99);
            assert_eq!(score.get(), 99);
            // Dropping a cloned RuntimeHandle MUST NOT dispose ScopeId::ROOT!
            {
                let temp = cur.clone();
                let report = temp
                    .hydrate_live_state_snapshot(&s0)
                    .expect("hydrate live")
                    .expect("live runtime");
                assert_eq!(report.adopted, 1);
            }
            // Signal & root scope must still be 100% alive after `temp` dropped!
            assert_eq!(score.get(), 10);
            score.set(42);
            assert_eq!(score.get(), 42);
            cur
        });
        assert!(ReactiveRuntime::current_handle().is_none());
        assert!(leaked_handle.is_alive());
        drop(rt);
        // Once the owning runtime drops, Weak handle reports dead cleanly (zero Rc cycle).
        assert!(!leaked_handle.is_alive());
        assert!(leaked_handle.dump_all_state().is_none());
    }

    #[test]
    fn duplicate_live_keys_and_type_changes_deduplicate_without_contradictions() {
        let rt_a = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
        let snap_a = rt_a.run(|| {
            let _a1 = Signal::persisted("dup", 1i32);
            let _a2 = Signal::persisted("dup", 2i32);
            rt_a.dump_all_state()
        });
        let rt_b = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
        let snap_b = rt_b.run(|| {
            let _b1 = Signal::persisted("dup", String::from("str-value"));
            rt_b.dump_all_state()
        });
        let pa = ParsedStateSnapshot::parse(&snap_a).expect("parse a");
        let pb = ParsedStateSnapshot::parse(&snap_b).expect("parse b");
        assert_eq!(pa.summary().slot_count, 1, "duplicate live keys collapse to unique key count");
        let diff = pa.diff_to(&pb);
        assert_eq!(diff.changes.len(), 1);
        assert_eq!(diff.changes[0].key, slot_key("dup"));
        assert_eq!(diff.changes[0].kind, SlotChangeKind::TypeChanged);
    }
}
