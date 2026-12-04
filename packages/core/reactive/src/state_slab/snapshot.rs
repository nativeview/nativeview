//! Snapshot encoding (`dump_all`, `dump_persisted`), XXH64 checksum validation,
//! zero-copy adoption (`load_snapshot`), pre-mount 3-way hot-reload merge, and `StateFile` I/O.

use nativeview_abi::xxh64;
use nativeview_engine::{PersistenceError, StateFile, StateSaveOutcome};
use nativeview_store::Span;
use rustc_hash::FxHashMap;

use crate::ids::SlotId;

use super::flat_state::{FlatState, SlabData};
use super::merge::{merge_three_way, MergeOutcome, SlabConflictPolicy};
use super::{SlotHeader, StateSlab, SLOT_LIVE, SLOT_PERSIST, SLOT_STORAGE_BYTES, SLOT_VOLATILE};

/// Magic bytes prefixing every `StateSlab` snapshot (`"NVSS"`).
pub const SNAPSHOT_MAGIC: [u8; 4] = *b"NVSS";
/// Snapshot format version.
pub const SNAPSHOT_VERSION: u32 = 1;
/// Fixed snapshot file header length in bytes (`magic + version + slot_count + words_len + bytes_len + checksum`).
pub const SNAPSHOT_HEADER_BYTES: usize = 28;
/// Encoded size of one [`SlotHeader`] record in bytes.
pub const SLOT_HEADER_BYTES: usize = 28;

/// Errors produced when validating or loading a [`StateSlab`] snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotError {
    TooShort,
    BadMagic,
    UnsupportedVersion(u32),
    ChecksumMismatch,
    BoundsOutOfRange,
    CorruptSlotHeader,
}

impl SnapshotError {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TooShort => "StateSlab snapshot truncated",
            Self::BadMagic => "StateSlab snapshot bad magic",
            Self::UnsupportedVersion(_) => "unsupported StateSlab snapshot version",
            Self::ChecksumMismatch => "StateSlab snapshot XXH64 checksum mismatch",
            Self::BoundsOutOfRange => "StateSlab snapshot slot offset/len out of range",
            Self::CorruptSlotHeader => "StateSlab snapshot corrupt slot header",
        }
    }
}

impl core::fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnsupportedVersion(v) => write!(f, "unsupported StateSlab snapshot version {v}"),
            _ => f.write_str(self.as_str()),
        }
    }
}

impl std::error::Error for SnapshotError {}

/// Telemetry summarizing how a snapshot or hot-reload archive hydrated mounted signals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HydrationReport {
    pub adopted: usize,
    pub adopted_incoming: usize,
    pub conflicts_local: usize,
    pub conflicts_incoming: usize,
    pub defaults_used: usize,
    pub type_mismatches: usize,
    pub validation_failures: usize,
    pub unclaimed_snapshot_slots: usize,
}

/// Validated snapshot ready for O(1) key lookup during Frame-0 mount.
pub(crate) struct ParsedSnapshot {
    headers: Vec<SlotHeader>,
    by_key: FxHashMap<u64, usize>,
    claimed: Vec<bool>,
    words: Vec<u32>,
    bytes: Vec<u8>,
}

impl ParsedSnapshot {
    pub(crate) fn parse(raw: &[u8]) -> Result<Self, SnapshotError> {
        if raw.len() < SNAPSHOT_HEADER_BYTES {
            return Err(SnapshotError::TooShort);
        }
        if raw[0..4] != SNAPSHOT_MAGIC {
            return Err(SnapshotError::BadMagic);
        }
        let version = u32::from_le_bytes(
            raw[4..8].try_into().map_err(|_| SnapshotError::TooShort)?,
        );
        if version != SNAPSHOT_VERSION {
            return Err(SnapshotError::UnsupportedVersion(version));
        }
        let slot_count = u32::from_le_bytes(
            raw[8..12].try_into().map_err(|_| SnapshotError::TooShort)?,
        ) as usize;
        let words_len = u32::from_le_bytes(
            raw[12..16].try_into().map_err(|_| SnapshotError::TooShort)?,
        ) as usize;
        let bytes_len = u32::from_le_bytes(
            raw[16..20].try_into().map_err(|_| SnapshotError::TooShort)?,
        ) as usize;
        let expected_checksum = u64::from_le_bytes(
            raw[20..28].try_into().map_err(|_| SnapshotError::TooShort)?,
        );

        let payload = &raw[SNAPSHOT_HEADER_BYTES..];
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
        for i in 0..slot_count {
            let start = i * SLOT_HEADER_BYTES;
            let hdr = SlotHeader::decode_le(&payload[start..start + SLOT_HEADER_BYTES])
                .ok_or(SnapshotError::CorruptSlotHeader)?;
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
            }
            headers.push(hdr);
        }

        let words_slice = &payload[headers_bytes..headers_bytes + words_bytes];
        let mut words = Vec::with_capacity(words_len);
        for chunk in words_slice.as_chunks::<4>().0 {
            words.push(u32::from_le_bytes(*chunk));
        }

        let bytes_start = headers_bytes + words_bytes;
        let bytes = payload[bytes_start..bytes_start + bytes_len].to_vec();
        let claimed = vec![false; headers.len()];

        Ok(Self {
            headers,
            by_key,
            claimed,
            words,
            bytes,
        })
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
        self.headers
            .iter()
            .zip(self.claimed.iter())
            .filter(|(h, c)| (h.flags & SLOT_LIVE) != 0 && !**c)
            .count()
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
        old_word_span: Span<u32>,
        old_byte_span: Span<u8>,
    ) -> (Span<u32>, Span<u8>, u32, u32, bool) {
        let (ws, bs, off, len, missed, _) =
            self.hydrate_spans_impl::<T>(key, old_word_span, old_byte_span, true);
        (ws, bs, off, len, missed)
    }

    /// Re-hydrates an already-allocated slot after `.persist(name)` changes its key.
    /// Returns `(word_span, byte_span, offset, len, missed_default, changed)`.
    pub(crate) fn rehydrate_existing_spans<T: FlatState>(
        &mut self,
        key: u64,
        old_word_span: Span<u32>,
        old_byte_span: Span<u8>,
    ) -> (Span<u32>, Span<u8>, u32, u32, bool, bool) {
        self.hydrate_spans_impl::<T>(key, old_word_span, old_byte_span, false)
    }

    fn hydrate_spans_impl<T: FlatState>(
        &mut self,
        key: u64,
        old_word_span: Span<u32>,
        old_byte_span: Span<u8>,
        write_default_on_miss: bool,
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

        if let Some(hr) = self.pending_hot_reload.as_mut() {
            if let Some((arch_idx, hdr, arch_data)) = hr.archived.get_by_key(key) {
                if hdr.type_tag != T::TYPE_TAG {
                    hr.archived.claimed[arch_idx] = true;
                    report.type_mismatches += 1;
                } else if !T::validate_slab_bytes(arch_data) {
                    hr.archived.claimed[arch_idx] = true;
                    report.validation_failures += 1;
                } else {
                    let base_data = hr.base.as_ref().and_then(|b| {
                        let (_, bhdr, bd) = b.get_by_key(key)?;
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
                        match arch_data {
                            SlabData::Bytes(b) => {
                                let changed = bytes_pool.get(old_byte_span) != b;
                                let sp = if changed || write_default_on_miss {
                                    bytes_pool.replace(old_byte_span, b)
                                } else {
                                    old_byte_span
                                };
                                adopted_span = Some(AdoptedSpan {
                                    words: Span::EMPTY,
                                    bytes: sp,
                                    offset: sp.off(),
                                    len: sp.len(),
                                    changed,
                                });
                            }
                            SlabData::Words(w) => {
                                let changed = words_pool.get(old_word_span) != w;
                                let sp = if changed || write_default_on_miss {
                                    words_pool.replace(old_word_span, w)
                                } else {
                                    old_word_span
                                };
                                adopted_span = Some(AdoptedSpan {
                                    words: sp,
                                    bytes: Span::EMPTY,
                                    offset: sp.off(),
                                    len: sp.len(),
                                    changed,
                                });
                            }
                        }
                    }
                    hr.archived.claimed[arch_idx] = true;
                }
            } else {
                report.defaults_used += 1;
                missed_default = true;
            }
        } else if let Some(snap) = self.pending_snapshot.as_mut() {
            if let Some((snap_idx, hdr, snap_data)) = snap.get_by_key(key) {
                if hdr.type_tag != T::TYPE_TAG {
                    snap.claimed[snap_idx] = true;
                    report.type_mismatches += 1;
                } else if !T::validate_slab_bytes(snap_data) {
                    snap.claimed[snap_idx] = true;
                    report.validation_failures += 1;
                } else {
                    match snap_data {
                        SlabData::Bytes(b) => {
                            let changed = bytes_pool.get(old_byte_span) != b;
                            let sp = if changed || write_default_on_miss {
                                bytes_pool.replace(old_byte_span, b)
                            } else {
                                old_byte_span
                            };
                            adopted_span = Some(AdoptedSpan {
                                words: Span::EMPTY,
                                bytes: sp,
                                offset: sp.off(),
                                len: sp.len(),
                                changed,
                            });
                        }
                        SlabData::Words(w) => {
                            let changed = words_pool.get(old_word_span) != w;
                            let sp = if changed || write_default_on_miss {
                                words_pool.replace(old_word_span, w)
                            } else {
                                old_word_span
                            };
                            adopted_span = Some(AdoptedSpan {
                                words: sp,
                                bytes: Span::EMPTY,
                                offset: sp.off(),
                                len: sp.len(),
                                changed,
                            });
                        }
                    }
                    snap.claimed[snap_idx] = true;
                    report.adopted += 1;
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

    fn finalize_header(out: &mut [u8], slot_count: usize, words_len: usize, bytes_len: usize) {
        let checksum = xxh64(&out[SNAPSHOT_HEADER_BYTES..], 0);
        out[0..4].copy_from_slice(&SNAPSHOT_MAGIC);
        out[4..8].copy_from_slice(&SNAPSHOT_VERSION.to_le_bytes());
        out[8..12].copy_from_slice(&(slot_count as u32).to_le_bytes());
        out[12..16].copy_from_slice(&(words_len as u32).to_le_bytes());
        out[16..20].copy_from_slice(&(bytes_len as u32).to_le_bytes());
        out[20..28].copy_from_slice(&checksum.to_le_bytes());
    }
}
