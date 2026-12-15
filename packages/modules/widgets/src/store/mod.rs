//! Crash-safe, clock-jump-proof, zero-`0xdead10cc` cross-process widget state & HLC outbox.
//!
//! - **Zero cross-process locks**: avoids `flock`/`fcntl`/SQLite locks across suspension in iOS
//!   App Groups (which trigger `SIGKILL 0xdead10cc`).
//! - **Monotonic Hybrid Logical Clock `OpId` (16 B)**: immune to NTP/DST backward clock jumps
//!   and PID resets.
//! - **Stateless reads**: reads `widget-state.nv` via [`StateFile::decode_envelope`] (never
//!   `StateFile::open`, which rotates files).
//! - **Idempotent 4-step drain & fold**: safe under crashes at every line and concurrent publish
//!   + reload.
//! - **iOS pre-write File Protection**: sets `F_SETPROTECTIONCLASS = CLASS_C` (`3`) on temp file
//!   descriptors *before* writing bytes and renaming.

mod drain;
mod fs_io;

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_codec::{ByteReader, ByteSink, CodecError, NvCodec, NvDecode, NvEncode};
use nativeview_engine::persistence::StateFile;

use crate::domain::WidgetDomain;

pub use fs_io::{IOS_F_SETPROTECTIONCLASS, IOS_PROTECTION_CLASS_C};

/// Filename of the canonical folded state snapshot inside the shared container directory.
pub const WIDGET_STATE_FILENAME: &str = "widget-state.nv";
/// Subdirectory holding individual lock-free outbox op envelopes.
pub const WIDGET_OUTBOX_DIRNAME: &str = "outbox";
/// File extension of committed outbox op files.
pub const WIDGET_OP_EXTENSION: &str = ".nv-op";

/// StateFile schema version for `widget-state.nv`.
pub const WIDGET_STATE_SCHEMA_VERSION: u32 = 2;

/// 8-byte magic header of every `outbox/*.nv-op` envelope.
pub const OUTBOX_OP_MAGIC: [u8; 8] = *b"NV_OP001";
/// Fixed 24-byte header size: `[magic: 8B | len: 4B LE | reserved: 4B LE | xxh64: 8B LE]`.
pub const OUTBOX_OP_HEADER_SIZE: usize = 24;

/// Maximum pending `.nv-op` files allowed in `outbox/` before rejecting new normal ops.
pub const MAX_PENDING_OPS: usize = 64;
/// Maximum total unsettled suffix ops (`snapshot.pending_suffix` + `outbox/`) retained behind a
/// stalled `PendingApply` before rejecting new normal ops (control ops still bypass to settle it).
pub const MAX_PENDING_SUFFIX_OPS: usize = 1_024;
/// Maximum serialized byte size of a single outbox op payload (`4 KiB`).
pub const MAX_OP_BYTES: usize = 4_096;
/// Maximum recent `OpId`s retained in `WidgetStateSnapshot::applied_op_ids`.
pub const MAX_APPLIED_OP_IDS: usize = 256;
/// Default TTL (`120 s` in ns) for optimistic pending HTTP ops before fold expires them.
pub const DEFAULT_PENDING_OP_TTL_NS: u64 = 120 * 1_000_000_000;

static WRITER_NONCE_COUNTER: AtomicU32 = AtomicU32::new(1);

/// Monotonic 16-byte Hybrid Logical Clock operation identity.
///
/// Ordered lexicographically by `(hlc_ns, logical_seq, writer_nonce)` — matching filename sort
/// order (`<hlc_ns:020>-<logical_seq:010>-<writer_nonce:08x>.nv-op`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, NvCodec)]
pub struct OpId {
    pub hlc_ns: u64,
    pub logical_seq: u32,
    pub writer_nonce: u32,
}

const _: () = {
    assert!(core::mem::size_of::<OpId>() == 16);
};

impl OpId {
    /// Zero sentinel used before any op has been recorded.
    pub const ZERO: Self = Self {
        hlc_ns: 0,
        logical_seq: 0,
        writer_nonce: 0,
    };

    /// Formats the canonical sortable filename (`<hlc_ns:020>-<logical_seq:010>-<writer_nonce:08x>.nv-op`).
    pub fn filename(self) -> String {
        format!(
            "{:020}-{:010}-{:08x}{WIDGET_OP_EXTENSION}",
            self.hlc_ns, self.logical_seq, self.writer_nonce
        )
    }

    /// Checked variant of [`Self::advance`]: returns `None` when both `hlc_ns == u64::MAX` and
    /// `logical_seq == u32::MAX` (preventing sequence reset/regression).
    #[inline]
    pub const fn try_advance(high_water: Self, wall_ns: u64, writer_nonce: u32) -> Option<Self> {
        if wall_ns > high_water.hlc_ns {
            Some(Self {
                hlc_ns: wall_ns,
                logical_seq: 0,
                writer_nonce,
            })
        } else if high_water.logical_seq < u32::MAX {
            Some(Self {
                hlc_ns: high_water.hlc_ns,
                logical_seq: high_water.logical_seq + 1,
                writer_nonce,
            })
        } else if let Some(next_ns) = high_water.hlc_ns.checked_add(1) {
            Some(Self {
                hlc_ns: next_ns,
                logical_seq: 0,
                writer_nonce,
            })
        } else {
            None
        }
    }

    /// Computes the next strictly greater HLC `OpId` given a `high_water` mark and `wall_ns`.
    ///
    /// Survives arbitrary NTP/DST backward clock jumps and PID resets without colliding or
    /// regressing order. At the absolute `(u64::MAX, u32::MAX)` boundary it saturates cleanly
    /// without resetting `logical_seq` to `0`.
    #[inline]
    pub const fn advance(high_water: Self, wall_ns: u64, writer_nonce: u32) -> Self {
        match Self::try_advance(high_water, wall_ns, writer_nonce) {
            Some(next) => next,
            None => Self {
                hlc_ns: u64::MAX,
                logical_seq: u32::MAX,
                writer_nonce: if writer_nonce > high_water.writer_nonce {
                    writer_nonce
                } else {
                    u32::MAX
                },
            },
        }
    }
}

/// Discriminated operation record stored inside an `outbox/*.nv-op` envelope.
#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
pub enum OutboxOpKind {
    /// Confirmed local domain op encoded via `NvEncode`.
    Apply { op_bytes: Vec<u8> },
    /// Optimistic op awaiting OS-native HTTP completion; expires after `expires_at_ns`.
    PendingApply {
        expires_at_ns: u64,
        op_bytes: Vec<u8>,
    },
    /// Confirms an earlier [`OutboxOpKind::PendingApply`] so it will never TTL-expire.
    CommitPending { target_op_id: OpId },
    /// Cancels an earlier [`OutboxOpKind::PendingApply`] after HTTP error or timeout.
    RollbackOp { target_op_id: OpId },
}

/// Complete decoded payload of one `outbox/*.nv-op` file.
#[derive(Debug, Clone, PartialEq, Eq, NvCodec)]
pub struct OutboxOpEnvelope {
    pub id: OpId,
    pub kind: OutboxOpKind,
}

/// Canonical snapshot persisted in `widget-state.nv` inside a `StateFile` envelope.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WidgetStateSnapshot<D: WidgetDomain> {
    pub snapshot_version: u64,
    pub high_water_hlc: OpId,
    /// Maximum `OpId` ever evicted from `applied_op_ids` when trimming to [`MAX_APPLIED_OP_IDS`].
    /// Strictly bounded below every unsettled op in `pending_suffix` and `outbox/`; any op with
    /// `op_id <= applied_floor_hlc` belongs to the already-compacted settled prefix.
    pub applied_floor_hlc: Option<OpId>,
    pub applied_op_ids: Vec<OpId>,
    /// Ordered, deduplicated unsettled suffix starting at the earliest unsettled `PendingApply`
    /// that blocked settled-prefix compaction. Replayed on top of `domain` in `OpId` order
    /// together with any newer `outbox/*.nv-op` files until the head settles.
    pub pending_suffix: Vec<OutboxOpEnvelope>,
    pub domain: D,
}

impl<D: WidgetDomain> NvEncode for WidgetStateSnapshot<D> {
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        self.snapshot_version.encode(w)?;
        self.high_water_hlc.encode(w)?;
        self.applied_floor_hlc.encode(w)?;
        self.applied_op_ids.encode(w)?;
        self.pending_suffix.encode(w)?;
        self.domain.encode(w)?;
        Ok(())
    }
}

impl<D: WidgetDomain> NvDecode for WidgetStateSnapshot<D> {
    const MIN_ENCODED_BYTES: usize = 8
        + OpId::MIN_ENCODED_BYTES
        + Option::<OpId>::MIN_ENCODED_BYTES
        + 4
        + 4
        + D::MIN_ENCODED_BYTES;

    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let snapshot_version = u64::decode(r)?;
        let high_water_hlc = OpId::decode(r)?;
        let applied_floor_hlc = Option::<OpId>::decode(r)?;
        let applied_op_ids = Vec::<OpId>::decode(r)?;
        let pending_suffix = Vec::<OutboxOpEnvelope>::decode(r)?;
        let domain = D::decode(r)?;
        Ok(Self {
            snapshot_version,
            high_water_hlc,
            applied_floor_hlc,
            applied_op_ids,
            pending_suffix,
            domain,
        })
    }
}

impl<D: WidgetDomain> WidgetStateSnapshot<D> {
    /// Highest `OpId` compacted into `self.domain` (the end of the sealed settled prefix).
    #[inline]
    pub fn sealed_hlc(&self) -> Option<OpId> {
        drain::sealed_hlc_of(self.applied_floor_hlc, &self.applied_op_ids)
    }

    /// Returns `true` if `id` is already recorded in `applied_op_ids` or was previously evicted
    /// at or below `applied_floor_hlc`.
    #[inline]
    pub fn is_applied(&self, id: OpId) -> bool {
        if self.applied_floor_hlc.is_some_and(|floor| id <= floor) {
            return true;
        }
        self.applied_op_ids.contains(&id)
    }

    /// Records `id` in `applied_op_ids` (deduplicated, bounded to `<= MAX_APPLIED_OP_IDS` newest),
    /// advances `applied_floor_hlc` on eviction, and advances `high_water_hlc`.
    pub fn record_applied(&mut self, id: OpId) {
        if id > self.high_water_hlc {
            self.high_water_hlc = id;
        }
        if self.applied_floor_hlc.is_some_and(|floor| id <= floor) {
            return;
        }
        if !self.applied_op_ids.contains(&id) {
            self.applied_op_ids.push(id);
            self.applied_op_ids.sort_unstable();
            if self.applied_op_ids.len() > MAX_APPLIED_OP_IDS {
                let excess = self.applied_op_ids.len() - MAX_APPLIED_OP_IDS;
                if let Some(&max_evicted) = self.applied_op_ids.get(excess - 1) {
                    self.applied_floor_hlc = Some(match self.applied_floor_hlc {
                        Some(prev) if prev > max_evicted => prev,
                        _ => max_evicted,
                    });
                }
                self.applied_op_ids.drain(..excess);
            }
        }
    }
}

/// One scanned, checksum-verified outbox file on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedOutboxOp {
    pub filename: String,
    pub envelope: OutboxOpEnvelope,
}

/// Result of statelessly folding `widget-state.nv` + `outbox/*.nv-op`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldedWidgetState<D: WidgetDomain> {
    pub snapshot_version: u64,
    pub high_water_hlc: OpId,
    pub domain: D,
    pub folded_op_count: usize,
    pub expired_pending_count: usize,
    pub rolled_back_count: usize,
}

/// Errors produced by [`WidgetOutboxStore`].
#[derive(Debug)]
pub enum OutboxError {
    Io(io::Error),
    QueueFull { current: usize, max: usize },
    PayloadTooLarge { actual: usize, max: usize },
    ClockOverflow,
    Corrupt(&'static str),
    Codec(String),
    Persistence(String),
}

impl fmt::Display for OutboxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "outbox I/O error: {e}"),
            Self::QueueFull { current, max } => {
                write!(f, "widget outbox full ({current} >= {max} pending ops)")
            }
            Self::PayloadTooLarge { actual, max } => {
                write!(f, "outbox op too large ({actual} B > {max} B)")
            }
            Self::ClockOverflow => {
                write!(f, "HLC OpId exhausted at (u64::MAX, u32::MAX)")
            }
            Self::Corrupt(msg) => write!(f, "corrupt outbox/state file: {msg}"),
            Self::Codec(msg) => write!(f, "outbox codec error: {msg}"),
            Self::Persistence(msg) => write!(f, "state file error: {msg}"),
        }
    }
}

impl std::error::Error for OutboxError {}

impl From<io::Error> for OutboxError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// Encodes `payload` into the 24-byte `NV_OP001` checksummed envelope.
pub fn encode_op_envelope(payload: &[u8]) -> Result<Vec<u8>, OutboxError> {
    if payload.len() > MAX_OP_BYTES {
        return Err(OutboxError::PayloadTooLarge {
            actual: payload.len(),
            max: MAX_OP_BYTES,
        });
    }
    let len = u32::try_from(payload.len()).map_err(|_| OutboxError::PayloadTooLarge {
        actual: payload.len(),
        max: MAX_OP_BYTES,
    })?;
    let mut out = Vec::with_capacity(OUTBOX_OP_HEADER_SIZE + payload.len());
    out.extend_from_slice(&OUTBOX_OP_MAGIC);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    let checksum = op_envelope_checksum(&out[0..16], payload);
    out.extend_from_slice(&checksum.to_le_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Validates and decodes the 24-byte `NV_OP001` checksummed envelope, returning the inner payload.
pub fn decode_op_envelope(bytes: &[u8]) -> Result<&[u8], OutboxError> {
    if bytes.len() < OUTBOX_OP_HEADER_SIZE {
        return Err(OutboxError::Corrupt("op envelope truncated"));
    }
    if bytes.len() > OUTBOX_OP_HEADER_SIZE + MAX_OP_BYTES {
        return Err(OutboxError::PayloadTooLarge {
            actual: bytes.len() - OUTBOX_OP_HEADER_SIZE,
            max: MAX_OP_BYTES,
        });
    }
    let mut r = ByteReader::new(bytes);
    r.expect_magic(&OUTBOX_OP_MAGIC)
        .map_err(|_| OutboxError::Corrupt("invalid NV_OP001 magic"))?;
    let truncated = |_| OutboxError::Corrupt("op envelope truncated");
    let len = r.read_u32().map_err(truncated)? as usize;
    r.expect_zero(4)
        .map_err(|_| OutboxError::Corrupt("non-zero reserved envelope header"))?;
    let expected_hash = r.read_u64().map_err(truncated)?;
    let payload = r.remaining_slice();
    if payload.len() != len || len > MAX_OP_BYTES {
        return Err(OutboxError::Corrupt("op envelope length mismatch"));
    }
    if op_envelope_checksum(&bytes[0..16], payload) != expected_hash {
        return Err(OutboxError::Corrupt("op envelope XXH64 mismatch"));
    }
    Ok(payload)
}

#[inline]
fn op_envelope_checksum(header16: &[u8], payload: &[u8]) -> u64 {
    let h = nativeview_hash::xxh64(header16, 0);
    nativeview_hash::xxh64(payload, h)
}

/// Returns current wall-clock nanoseconds since UNIX epoch (`0` if clock precedes epoch).
#[inline]
pub fn current_wall_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
}

/// Generates a non-zero per-write nonce resilient to PID reuse across short-lived extensions.
#[inline]
pub fn next_writer_nonce() -> u32 {
    let seq = WRITER_NONCE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let t = current_wall_ns();
    let mut raw = [0u8; 16];
    raw[0..4].copy_from_slice(&pid.to_le_bytes());
    raw[4..8].copy_from_slice(&seq.to_le_bytes());
    raw[8..16].copy_from_slice(&t.to_le_bytes());
    let h = nativeview_hash::xxh64(&raw, 0x9E37_79B9_7F4A_7C15);
    let nonce = (h as u32) ^ ((h >> 32) as u32);
    if nonce == 0 {
        1
    } else {
        nonce
    }
}

/// Lock-free, crash-safe shared-container store managing `widget-state.nv` and `outbox/*.nv-op`.
#[derive(Debug, Clone)]
pub struct WidgetOutboxStore {
    container_dir: PathBuf,
}

impl WidgetOutboxStore {
    /// Opens a store rooted at the OS shared container directory.
    #[inline]
    pub fn new(container_dir: impl Into<PathBuf>) -> Self {
        Self {
            container_dir: container_dir.into(),
        }
    }

    #[inline]
    pub fn container_dir(&self) -> &Path {
        &self.container_dir
    }

    #[inline]
    pub fn state_path(&self) -> PathBuf {
        self.container_dir.join(WIDGET_STATE_FILENAME)
    }

    #[inline]
    pub fn outbox_dir(&self) -> PathBuf {
        self.container_dir.join(WIDGET_OUTBOX_DIRNAME)
    }

    /// Reads `widget-state.nv` statelessly using `StateFile::decode_envelope` (never
    /// `StateFile::open`, so concurrent readers/writers never rotate or lock files).
    pub fn read_snapshot<D: WidgetDomain>(
        &self,
    ) -> Result<Option<WidgetStateSnapshot<D>>, OutboxError> {
        let path = self.state_path();
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(OutboxError::Io(e)),
        };
        let payload = StateFile::decode_envelope(&bytes, WIDGET_STATE_SCHEMA_VERSION)
            .map_err(|e| OutboxError::Persistence(e.to_string()))?;
        let mut r = ByteReader::new(payload);
        let snap = WidgetStateSnapshot::<D>::decode(&mut r)
            .map_err(|e| OutboxError::Codec(e.to_string()))?;
        if r.remaining() != 0 {
            return Err(OutboxError::Corrupt("trailing bytes in widget-state.nv"));
        }
        Ok(Some(snap))
    }

    /// Reads only the snapshot's `high_water_hlc` without knowing `D`, used by untyped outbox
    /// writers (`WidgetActionRouter`) to maintain strict monotonicity across clock jumps.
    pub fn read_snapshot_high_water(&self) -> OpId {
        let Ok(bytes) = fs::read(self.state_path()) else {
            return OpId::ZERO;
        };
        let Ok(payload) = StateFile::decode_envelope(&bytes, WIDGET_STATE_SCHEMA_VERSION) else {
            return OpId::ZERO;
        };
        let mut r = ByteReader::new(payload);
        let Ok(_version) = u64::decode(&mut r) else {
            return OpId::ZERO;
        };
        OpId::decode(&mut r).unwrap_or(OpId::ZERO)
    }

    /// Returns `true` if either `outbox/` or `widget-state.nv`'s persisted unsettled suffix
    /// currently contains an active [`OutboxOpKind::PendingApply`] with `id == target_op_id`.
    pub fn has_pending_op(&self, target_op_id: OpId) -> Result<bool, OutboxError> {
        if self.scan_outbox()?.iter().any(|item| {
            item.envelope.id == target_op_id
                && matches!(item.envelope.kind, OutboxOpKind::PendingApply { .. })
        }) {
            return Ok(true);
        }
        Ok(self
            .read_snapshot_header()
            .is_some_and(|h| h.has_pending_op(target_op_id)))
    }

    /// Computes the next strictly monotonic [`OpId`] above `max(snapshot.high_water_hlc, max_outbox_hlc)`.
    pub fn next_op_id(&self, wall_ns: u64) -> Result<OpId, OutboxError> {
        let mut high = self.read_snapshot_high_water();
        for op in self.scan_outbox()? {
            if op.envelope.id > high {
                high = op.envelope.id;
            }
        }
        OpId::try_advance(high, wall_ns, next_writer_nonce()).ok_or(OutboxError::ClockOverflow)
    }

    /// Appends a new operation to `outbox/<op_id>.nv-op` atomically with `NV_OP001` checksum and
    /// iOS `CLASS_C` protection.
    ///
    /// Enforces `MAX_PENDING_OPS = 64` on `outbox/` and `MAX_PENDING_SUFFIX_OPS = 1_024` across
    /// `snapshot.pending_suffix` + `outbox/` for normal ops, while always allowing control ops
    /// (`CommitPending`/`RollbackOp`). Verifies against concurrent snapshot publication so a late
    /// writer never lands below a sealed prefix floor.
    pub fn append_op(&self, kind: OutboxOpKind, wall_ns: u64) -> Result<OpId, OutboxError> {
        self.append_op_guarded(kind, wall_ns)
    }

    /// Scans `outbox/*.nv-op`, skipping hidden `.tmp` files and corrupt/truncated envelopes,
    /// returning valid ops sorted ascending by [`OpId`].
    pub fn scan_outbox(&self) -> Result<Vec<ScannedOutboxOp>, OutboxError> {
        self.scan_outbox_entries(false)
    }

    /// Stateless widget fold: reads `widget-state.nv` via `StateFile::decode_envelope`, merges its
    /// persisted unsettled suffix with `outbox/*.nv-op`, skips applied/rolled-back/TTL-expired
    /// pending ops, and folds the rest in strict `OpId` order.
    pub fn fold_state<D: WidgetDomain>(
        &self,
        now_ns: u64,
    ) -> Result<FoldedWidgetState<D>, OutboxError> {
        let snap = self.read_snapshot::<D>()?.unwrap_or_default();
        let outbox_ops = self.scan_outbox_entries(true)?;
        let (merged, claimed_ids) =
            drain::merge_suffix_and_outbox(&snap.pending_suffix, &outbox_ops);

        let applied: BTreeSet<OpId> = snap.applied_op_ids.iter().copied().collect();
        let sealed = snap.sealed_hlc();
        let (committed, rolled_back, high_water) =
            drain::collect_control_sets(&merged, snap.high_water_hlc);

        let mut domain = snap.domain;
        let mut folded_op_count = 0usize;
        let mut expired_pending_count = 0usize;
        let mut rolled_back_count = 0usize;

        for env in &merged {
            let id = env.id;
            if snap.applied_floor_hlc.is_some_and(|floor| id <= floor) || applied.contains(&id) {
                continue;
            }
            if sealed.is_some_and(|s| id <= s) && !claimed_ids.contains(&id) {
                continue;
            }
            match &env.kind {
                OutboxOpKind::Apply { op_bytes } => {
                    if let Ok(op) = decode_exact::<D::Op>(op_bytes) {
                        domain.apply(&op);
                        folded_op_count += 1;
                    }
                }
                OutboxOpKind::PendingApply {
                    expires_at_ns,
                    op_bytes,
                } => {
                    if rolled_back.contains(&id) {
                        rolled_back_count += 1;
                        continue;
                    }
                    if !committed.contains(&id) && now_ns > *expires_at_ns {
                        expired_pending_count += 1;
                        continue;
                    }
                    if let Ok(op) = decode_exact::<D::Op>(op_bytes) {
                        domain.apply(&op);
                        folded_op_count += 1;
                    }
                }
                OutboxOpKind::CommitPending { .. } | OutboxOpKind::RollbackOp { .. } => {}
            }
        }

        Ok(FoldedWidgetState {
            snapshot_version: snap.snapshot_version,
            high_water_hlc: high_water,
            domain,
            folded_op_count,
            expired_pending_count,
            rolled_back_count,
        })
    }
}

pub(crate) fn decode_exact<T: NvDecode>(bytes: &[u8]) -> Result<T, OutboxError> {
    let mut r = ByteReader::new(bytes);
    let val = T::decode(&mut r).map_err(|e| OutboxError::Codec(e.to_string()))?;
    if r.remaining() != 0 {
        return Err(OutboxError::Corrupt("trailing bytes in encoded payload"));
    }
    Ok(val)
}
