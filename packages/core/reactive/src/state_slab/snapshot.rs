//! Snapshot encoding (`dump_all`, `dump_persisted`), XXH64 checksum validation,
//! zero-copy adoption (`load_snapshot`), pre-mount 3-way hot-reload merge, and `StateFile` I/O.

use nativeview_abi::codec::{ByteReader, NvDecode};
use nativeview_abi::{
    xxh64, PlaceRemap, RemappedPlace, PLACE_REMAP_META_TAG, STATE_SLOT_HEADER_BYTES,
    STATE_SNAPSHOT_HEADER_BYTES, STATE_SNAPSHOT_MAGIC, STATE_SNAPSHOT_VERSION,
};
use nativeview_engine::{PersistenceError, StateFile, StateSaveOutcome};
use nativeview_store::Span;
use rustc_hash::FxHashMap;

use crate::ids::SlotId;

use super::flat::{FlatState, SlabData};
use super::merge::{merge_three_way, MergeOutcome, SlabConflictPolicy};
use super::scoped::{SCOPE_ROOT_META_TAG, SLOT_SCOPE_META};
use super::{Callsite, SlotHeader, StateSlab, SLOT_LIVE, SLOT_PERSIST, SLOT_STORAGE_BYTES, SLOT_VOLATILE};
pub use super::types::{HydrationReport, SnapshotError};

/// Magic bytes prefixing every `StateSlab` snapshot (`"NVSS"`).
pub const SNAPSHOT_MAGIC: [u8; 4] = STATE_SNAPSHOT_MAGIC;
/// Snapshot format version.
pub const SNAPSHOT_VERSION: u32 = STATE_SNAPSHOT_VERSION;
/// Fixed snapshot file header length in bytes.
pub const SNAPSHOT_HEADER_BYTES: usize = STATE_SNAPSHOT_HEADER_BYTES;
/// Encoded size of one [`SlotHeader`] record in bytes.
pub const SLOT_HEADER_BYTES: usize = STATE_SLOT_HEADER_BYTES;

/// Validated snapshot ready for O(1) key lookup during Frame-0 mount.
pub(crate) struct ParsedSnapshot {
    headers: Vec<SlotHeader>,
    by_key: FxHashMap<u64, usize>,
    claimed: Vec<bool>,
    words: Vec<u32>,
    bytes: Vec<u8>,
    checksum: u64,
    pub(crate) scope_root_path_hash: Option<u64>,
    pub(crate) place_remap: Option<PlaceRemap>,
}

impl ParsedSnapshot {
    pub(crate) fn parse(raw: &[u8]) -> Result<Self, SnapshotError> {
        let mut r = ByteReader::new(raw);
        // A short file is `TooShort` even when its first bytes are not the magic.
        r.ensure_remaining(SNAPSHOT_HEADER_BYTES)?;
        r.expect_magic(&SNAPSHOT_MAGIC)?;
        let version = r.read_u32()?;
        if version != SNAPSHOT_VERSION {
            return Err(SnapshotError::UnsupportedVersion(version));
        }
        let slot_count = r.read_u32()? as usize;
        let words_len = r.read_u32()? as usize;
        let bytes_len = r.read_u32()? as usize;
        let expected_checksum = r.read_u64()?;

        let payload = r.remaining_slice();
        let headers_bytes = slot_count
            .checked_mul(SLOT_HEADER_BYTES)
            .ok_or(SnapshotError::BoundsOutOfRange)?;
        let words_bytes = words_len
            .checked_mul(4)
            .ok_or(SnapshotError::BoundsOutOfRange)?;
        let expected_payload_len = headers_bytes
            .checked_add(words_bytes)
            .and_then(|n| n.checked_add(bytes_len))
            .ok_or(SnapshotError::BoundsOutOfRange)?;
        if payload.len() != expected_payload_len {
            return Err(SnapshotError::TooShort);
        }
        if xxh64(payload, 0) != expected_checksum {
            return Err(SnapshotError::ChecksumMismatch);
        }

        let mut headers = Vec::with_capacity(slot_count);
        let mut by_key = FxHashMap::with_capacity_and_hasher(slot_count, Default::default());
        let mut scope_root_path_hash = None;
        let mut remap_span: Option<(usize, usize)> = None;
        for _ in 0..slot_count {
            let hdr = SlotHeader::decode_le(&mut r)?;
            let end = (hdr.offset as usize)
                .checked_add(hdr.len as usize)
                .ok_or(SnapshotError::BoundsOutOfRange)?;
            if (hdr.flags & SLOT_STORAGE_BYTES) != 0 {
                if end > bytes_len {
                    return Err(SnapshotError::BoundsOutOfRange);
                }
            } else if end > words_len {
                return Err(SnapshotError::BoundsOutOfRange);
            }
            if (hdr.flags & SLOT_LIVE) != 0 {
                by_key.insert(hdr.key, headers.len());
            } else if hdr.flags == SLOT_SCOPE_META && hdr.type_tag == SCOPE_ROOT_META_TAG {
                scope_root_path_hash = Some(hdr.key);
            } else if hdr.flags == (SLOT_SCOPE_META | SLOT_STORAGE_BYTES)
                && hdr.type_tag == PLACE_REMAP_META_TAG
            {
                remap_span = Some((hdr.offset as usize, end));
            }
            headers.push(hdr);
        }

        let mut words = Vec::new();
        r.read_u32_words_into(words_len, &mut words)?;
        let bytes = r.read_exact(bytes_len)?.to_vec();
        r.finish()?;
        // Corrupt place-remap metadata is ignored rather than rejecting the whole snapshot so
        // surviving unshifted signals still restore cleanly.
        let place_remap = remap_span.and_then(|(start, end)| {
            PlaceRemap::decode_exact(&bytes[start..end]).ok().filter(|r| !r.is_empty())
        });
        let claimed = vec![false; headers.len()];

        Ok(Self {
            headers,
            by_key,
            claimed,
            words,
            bytes,
            checksum: expected_checksum,
            scope_root_path_hash,
            place_remap,
        })
    }

    #[inline]
    pub(super) fn live_keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.by_key.keys().copied()
    }

    #[inline]
    pub(super) fn summary(&self) -> super::diff::SnapshotSummary {
        super::diff::SnapshotSummary {
            slot_count: self.by_key.len() as u32,
            words_len: super::diff::WordCount(self.words.len() as u32),
            bytes_len: nativeview_abi::ByteLen(self.bytes.len() as u32),
            checksum: self.checksum,
        }
    }

    pub(crate) fn get_by_key(&self, key: u64) -> Option<(usize, &SlotHeader, SlabData<'_>)> {
        let &idx = self.by_key.get(&key)?;
        let hdr = &self.headers[idx];
        let start = hdr.offset as usize;
        let end = start + hdr.len as usize;
        let data = if (hdr.flags & SLOT_STORAGE_BYTES) != 0 {
            SlabData::Bytes(&self.bytes[start..end])
        } else {
            SlabData::Words(&self.words[start..end])
        };
        Some((idx, hdr, data))
    }

    pub(crate) fn unclaimed_count(&self) -> usize {
        self.by_key
            .values()
            .filter(|&&idx| !self.claimed[idx])
            .count()
    }

    #[inline]
    pub(crate) fn lookup_slot(
        &self,
        new_key: u64,
        callsite: Option<Callsite<'_>>,
    ) -> Option<(u64, usize, &SlotHeader, SlabData<'_>)> {
        let lookup = |k| self.get_by_key(k).map(|(idx, hdr, data)| (k, idx, hdr, data));
        let (Some(remap), Some(cs)) = (self.place_remap.as_ref(), callsite) else {
            return lookup(new_key);
        };
        let old_path_hash = cs.old_path_hash?;
        match remap.map_to_old(cs.file, cs.line, cs.col) {
            RemappedPlace::Unchanged => {
                if old_path_hash == cs.path_hash {
                    lookup(new_key)
                } else {
                    lookup(super::slot_key_from_fingerprint(
                        cs.cs_hash,
                        old_path_hash,
                        cs.ord,
                    ))
                }
            }
            RemappedPlace::Moved(old_line, old_col) => {
                let old_key =
                    super::callsite_slot_key(cs.file, old_line, old_col, old_path_hash, cs.ord);
                lookup(old_key)
            }
            RemappedPlace::Replaced => None,
        }
    }
}

pub(crate) struct PendingHotReload {
    pub(crate) base: Option<ParsedSnapshot>,
    pub(crate) archived: ParsedSnapshot,
    pub(crate) policy: SlabConflictPolicy,
}

impl StateSlab {
    /// Stages a validated snapshot for mount-time adoption (`load_snapshot`).
    pub fn load_snapshot(&mut self, raw: &[u8]) -> Result<(), SnapshotError> {
        let parsed = ParsedSnapshot::parse(raw)?;
        self.pending_snapshot = Some(parsed);
        self.pending_hot_reload = None;
        self.hydration_report = HydrationReport::default();
        Ok(())
    }

    /// Validates `raw` and hydrates matching live slots in place by `(key, type_tag)`, appending
    /// every modified [`SlotId`] into `changed_slots` so the runtime can notify subscribers.
    pub(crate) fn hydrate_live_snapshot(
        &mut self,
        raw: &[u8],
        changed_slots: &mut Vec<SlotId>,
    ) -> Result<HydrationReport, SnapshotError> {
        let mut snap = ParsedSnapshot::parse(raw)?;
        self.pending_snapshot = None;
        self.pending_hot_reload = None;
        let mut report = HydrationReport::default();

        for i in 0..self.headers.len() {
            let hdr = self.headers[i];
            if (hdr.flags & SLOT_LIVE) == 0 {
                continue;
            }
            let Some((snap_idx, snap_hdr, snap_data)) = snap.get_by_key(hdr.key) else {
                report.defaults_used += 1;
                continue;
            };
            let same_storage =
                (snap_hdr.flags & SLOT_STORAGE_BYTES) == (hdr.flags & SLOT_STORAGE_BYTES);
            if snap_hdr.type_tag != hdr.type_tag || !same_storage {
                snap.claimed[snap_idx] = true;
                report.type_mismatches += 1;
                continue;
            }
            if !(self.meta[i].validate)(snap_data) {
                snap.claimed[snap_idx] = true;
                report.validation_failures += 1;
                continue;
            }
            let updated = match snap_data {
                SlabData::Bytes(b) if self.bytes.get(self.meta[i].byte_span) != b => {
                    let sp = self.bytes.replace(self.meta[i].byte_span, b);
                    self.meta[i].byte_span = sp;
                    Some((sp.off(), sp.len()))
                }
                SlabData::Words(w) if self.words.get(self.meta[i].word_span) != w => {
                    let sp = self.words.replace(self.meta[i].word_span, w);
                    self.meta[i].word_span = sp;
                    Some((sp.off(), sp.len()))
                }
                _ => None,
            };
            snap.claimed[snap_idx] = true;
            if let Some((off, len)) = updated {
                self.headers[i].offset = off;
                self.headers[i].len = len;
                changed_slots.push(SlotId::new(i as u32, self.meta[i].generation));
            }
            report.adopted += 1;
        }

        report.unclaimed_snapshot_slots = snap.unclaimed_count();
        self.hydration_report = report;
        Ok(report)
    }

    /// Stages a pre-mount 3-way hot-reload merge (cleared strictly after Frame-0 `flush()`).
    pub fn stage_hot_reload(
        &mut self,
        base_raw: Option<&[u8]>,
        archived_raw: &[u8],
        policy: SlabConflictPolicy,
    ) -> Result<(), SnapshotError> {
        let base = match base_raw {
            Some(b) => Some(ParsedSnapshot::parse(b)?),
            None => None,
        };
        let archived = ParsedSnapshot::parse(archived_raw)?;
        self.pending_snapshot = None;
        self.pending_hot_reload = Some(PendingHotReload {
            base,
            archived,
            policy,
        });
        self.hydration_report = HydrationReport::default();
        Ok(())
    }

    /// Finalizes Frame-0 hydration, recording unclaimed snapshot slots and strictly clearing
    /// `pending_hot_reload` and `pending_snapshot`.
    pub fn finish_frame_zero(&mut self) -> HydrationReport {
        if let Some(hr) = self.pending_hot_reload.take() {
            self.hydration_report.unclaimed_snapshot_slots = hr.archived.unclaimed_count();
        } else if let Some(snap) = self.pending_snapshot.take() {
            self.hydration_report.unclaimed_snapshot_slots = snap.unclaimed_count();
        }
        self.hydration_report
    }

    /// Saves persisted (non-volatile) slots into a [`nativeview_engine::StateFile`].
    pub fn save_to_state_file(
        &mut self,
        file: &mut StateFile,
    ) -> Result<StateSaveOutcome, PersistenceError> {
        let bytes = self.dump_persisted();
        file.save(&bytes)
    }

    /// Loads persisted slots from a [`nativeview_engine::StateFile`] into `pending_snapshot`.
    pub fn load_from_state_file(&mut self, file: &StateFile) -> Result<bool, PersistenceError> {
        let Some(raw) = file.load()? else {
            return Ok(false);
        };
        self.load_snapshot(&raw)
            .map_err(|e| PersistenceError::Corrupt(e.as_str()))?;
        Ok(true)
    }

    /// Split-borrow hydration directly into `self.words` / `self.bytes` with zero intermediate
    /// `Vec` allocations. Returns `(word_span, byte_span, offset, len, missed_default)`.
    pub(crate) fn hydrate_or_write_spans<T: FlatState>(
        &mut self,
        key: u64,
        callsite: Option<Callsite<'_>>,
        old_word_span: Span<u32>,
        old_byte_span: Span<u8>,
        scoped_snap_idx: Option<usize>,
    ) -> (Span<u32>, Span<u8>, u32, u32, bool) {
        let (ws, bs, off, len, missed, _) = self.hydrate_spans_impl::<T>(
            key, callsite, old_word_span, old_byte_span, true, scoped_snap_idx,
        );
        (ws, bs, off, len, missed)
    }

    /// Re-hydrates an already-allocated slot after `.persist(name)` changes its key.
    /// Returns `(word_span, byte_span, offset, len, missed_default, changed)`.
    pub(crate) fn rehydrate_existing_spans<T: FlatState>(
        &mut self,
        key: u64,
        old_word_span: Span<u32>,
        old_byte_span: Span<u8>,
        scoped_snap_idx: Option<usize>,
    ) -> (Span<u32>, Span<u8>, u32, u32, bool, bool) {
        self.hydrate_spans_impl::<T>(key, None, old_word_span, old_byte_span, false, scoped_snap_idx)
    }

    fn hydrate_spans_impl<T: FlatState>(
        &mut self,
        key: u64,
        callsite: Option<Callsite<'_>>,
        old_word_span: Span<u32>,
        old_byte_span: Span<u8>,
        write_default_on_miss: bool,
        scoped_snap_idx: Option<usize>,
    ) -> (Span<u32>, Span<u8>, u32, u32, bool, bool) {
        struct AdoptedSpan {
            words: Span<u32>,
            bytes: Span<u8>,
            offset: u32,
            len: u32,
            changed: bool,
        }

        let uses_bytes = T::USES_BYTE_SLAB;
        let mut missed_default = false;
        let mut adopted_span: Option<AdoptedSpan> = None;

        // Disjoint field borrows: snapshot/hot-reload vs SpanPool words/bytes vs scratch/report.
        let words_pool = &mut self.words;
        let bytes_pool = &mut self.bytes;
        let scratch_words = &self.scratch_words;
        let scratch_bytes = &self.scratch_bytes;
        let report = &mut self.hydration_report;

        let active_snap = scoped_snap_idx
            .and_then(|idx| self.scoped_snapshots.get_mut(idx))
            .map(|e| &mut e.snap);

        let adopt = |data: SlabData<'_>,
                     words_pool: &mut nativeview_store::SpanPool<u32>,
                     bytes_pool: &mut nativeview_store::SpanPool<u8>|
         -> AdoptedSpan {
            match data {
                SlabData::Bytes(b) => {
                    let changed = bytes_pool.get(old_byte_span) != b;
                    let sp = if changed || write_default_on_miss {
                        bytes_pool.replace(old_byte_span, b)
                    } else {
                        old_byte_span
                    };
                    AdoptedSpan {
                        words: Span::EMPTY,
                        bytes: sp,
                        offset: sp.off(),
                        len: sp.len(),
                        changed,
                    }
                }
                SlabData::Words(w) => {
                    let changed = words_pool.get(old_word_span) != w;
                    let sp = if changed || write_default_on_miss {
                        words_pool.replace(old_word_span, w)
                    } else {
                        old_word_span
                    };
                    AdoptedSpan {
                        words: sp,
                        bytes: Span::EMPTY,
                        offset: sp.off(),
                        len: sp.len(),
                        changed,
                    }
                }
            }
        };

        if let Some(snap) = active_snap.or(self.pending_snapshot.as_mut())
            && (scoped_snap_idx.is_some() || self.pending_hot_reload.is_none())
        {
            if let Some((_, snap_idx, hdr, snap_data)) = snap.lookup_slot(key, callsite) {
                if hdr.type_tag != T::TYPE_TAG {
                    snap.claimed[snap_idx] = true;
                    report.type_mismatches += 1;
                } else if !T::validate_slab_bytes(snap_data) {
                    snap.claimed[snap_idx] = true;
                    report.validation_failures += 1;
                } else {
                    adopted_span = Some(adopt(snap_data, words_pool, bytes_pool));
                    snap.claimed[snap_idx] = true;
                    report.adopted += 1;
                }
            } else {
                report.defaults_used += 1;
                missed_default = true;
            }
        } else if let Some(hr) = self.pending_hot_reload.as_mut() {
            if let Some((lookup_key, arch_idx, hdr, arch_data)) = hr.archived.lookup_slot(key, callsite) {
                if hdr.type_tag != T::TYPE_TAG {
                    hr.archived.claimed[arch_idx] = true;
                    report.type_mismatches += 1;
                } else if !T::validate_slab_bytes(arch_data) {
                    hr.archived.claimed[arch_idx] = true;
                    report.validation_failures += 1;
                } else {
                    let base_data = hr.base.as_ref().and_then(|b| {
                        let (_, bhdr, bd) = b.get_by_key(lookup_key)?;
                        (bhdr.type_tag == T::TYPE_TAG).then_some(bd)
                    });
                    let (outcome, use_local) = match arch_data {
                        SlabData::Bytes(local_b) => {
                            let base_b = base_data.and_then(SlabData::as_bytes);
                            merge_three_way(base_b, local_b, scratch_bytes, hr.policy)
                        }
                        SlabData::Words(local_w) => {
                            let base_w = base_data.and_then(SlabData::as_words);
                            merge_three_way(base_w, local_w, scratch_words, hr.policy)
                        }
                    };
                    match outcome {
                        MergeOutcome::Clean | MergeOutcome::IncomingOnly => {
                            report.adopted_incoming += 1;
                        }
                        MergeOutcome::LocalOnlyDirty | MergeOutcome::Converged => {
                            report.adopted += 1;
                        }
                        MergeOutcome::ConflictLocal => {
                            report.conflicts_local += 1;
                        }
                        MergeOutcome::ConflictIncoming => {
                            report.conflicts_incoming += 1;
                        }
                    }
                    if use_local {
                        adopted_span = Some(adopt(arch_data, words_pool, bytes_pool));
                    }
                    hr.archived.claimed[arch_idx] = true;
                }
            } else {
                report.defaults_used += 1;
                missed_default = true;
            }
        }

        if let Some(a) = adopted_span {
            return (a.words, a.bytes, a.offset, a.len, missed_default, a.changed);
        }

        if write_default_on_miss {
            if uses_bytes {
                let sp = bytes_pool.replace(old_byte_span, scratch_bytes.as_slice());
                (Span::EMPTY, sp, sp.off(), sp.len(), missed_default, true)
            } else {
                let sp = words_pool.replace(old_word_span, scratch_words.as_slice());
                (sp, Span::EMPTY, sp.off(), sp.len(), missed_default, true)
            }
        } else if uses_bytes {
            (
                Span::EMPTY,
                old_byte_span,
                old_byte_span.off(),
                old_byte_span.len(),
                missed_default,
                false,
            )
        } else {
            (
                old_word_span,
                Span::EMPTY,
                old_word_span.off(),
                old_word_span.len(),
                missed_default,
                false,
            )
        }
    }

    /// Dumps every live slot verbatim into `out`, reusing its capacity (compacting dead spans only
    /// when fragmentation > 25%).
    pub fn dump_all_into(&mut self, out: &mut Vec<u8>) {
        self.compact_if_fragmented();
        self.encode_verbatim_all_into(out);
    }

    /// Dumps every live slot verbatim with 28-byte header + XXH64 checksum (compacting dead spans
    /// only when fragmentation > 25%).
    pub fn dump_all(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        self.dump_all_into(&mut out);
        out
    }

    /// Dumps all non-volatile live slots (skipping `SLOT_VOLATILE`) into `out`, reusing capacity.
    pub fn dump_persisted_into(&mut self, out: &mut Vec<u8>) {
        self.encode_filtered_into(out, |h| {
            (h.flags & SLOT_LIVE) != 0 && (h.flags & SLOT_VOLATILE) == 0
        });
    }

    /// Dumps all non-volatile live slots (skipping `SLOT_VOLATILE`) for cold disk persistence.
    pub fn dump_persisted(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        self.dump_persisted_into(&mut out);
        out
    }

    /// Dumps only explicitly `.persist(...)`-flagged non-volatile slots.
    pub fn dump_flagged_persisted(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode_filtered_into(&mut out, |h| {
            (h.flags & SLOT_LIVE) != 0
                && (h.flags & SLOT_PERSIST) != 0
                && (h.flags & SLOT_VOLATILE) == 0
        });
        out
    }

    fn encode_verbatim_all_into(&self, out: &mut Vec<u8>) {
        let live_count = self.live_slot_count();
        let words_data = self.words.data();
        let bytes_data = self.bytes.data();

        let payload_len = live_count * SLOT_HEADER_BYTES + words_data.len() * 4 + bytes_data.len();
        out.clear();
        out.reserve(SNAPSHOT_HEADER_BYTES + payload_len);
        out.resize(SNAPSHOT_HEADER_BYTES, 0);

        for hdr in &self.headers {
            if (hdr.flags & SLOT_LIVE) != 0 {
                hdr.encode_le(out);
            }
        }
        for &w in words_data {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out.extend_from_slice(bytes_data);

        Self::finalize_header(out, live_count, words_data.len(), bytes_data.len());
    }

    fn encode_filtered_into(&self, out: &mut Vec<u8>, predicate: impl Fn(&SlotHeader) -> bool) {
        let mut filtered_headers: Vec<SlotHeader> = Vec::new();
        let mut packed_words: Vec<u32> = Vec::new();
        let mut packed_bytes: Vec<u8> = Vec::new();

        for (i, hdr) in self.headers.iter().enumerate() {
            if !predicate(hdr) {
                continue;
            }
            let mut copy = *hdr;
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
        out.clear();
        out.reserve(SNAPSHOT_HEADER_BYTES + payload_len);
        out.resize(SNAPSHOT_HEADER_BYTES, 0);

        for hdr in &filtered_headers {
            hdr.encode_le(out);
        }
        for &w in &packed_words {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out.extend_from_slice(&packed_bytes);

        Self::finalize_header(
            out,
            filtered_headers.len(),
            packed_words.len(),
            packed_bytes.len(),
        );
    }

    pub(super) fn finalize_header(
        out: &mut [u8],
        slot_count: usize,
        words_len: usize,
        bytes_len: usize,
    ) {
        let checksum = xxh64(&out[SNAPSHOT_HEADER_BYTES..], 0);
        out[0..4].copy_from_slice(&SNAPSHOT_MAGIC);
        out[4..8].copy_from_slice(&SNAPSHOT_VERSION.to_le_bytes());
        out[8..12].copy_from_slice(&(slot_count as u32).to_le_bytes());
        out[12..16].copy_from_slice(&(words_len as u32).to_le_bytes());
        out[16..20].copy_from_slice(&(bytes_len as u32).to_le_bytes());
        out[20..28].copy_from_slice(&checksum.to_le_bytes());
    }
}
