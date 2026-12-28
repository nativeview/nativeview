//! Hardened form draft scoping ([`DraftScope`]), TTL expiry & conditional eviction,
//! [`DraftPolicy`], [`TypedFormDraft`], atomic compare-and-save persistence, and cross-tab sync
//! ([`FormDraftSyncHub`]).

use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_codec::CodecError;

use crate::form::controller::FormController;
use crate::form::draft::{DraftStorageAtomicity, FormDraftStorage};
pub(crate) use crate::form::draft_codec::encode_string_entries_v2;
use crate::form::draft_codec::{
    decode_typed_form_draft_raw, encode_cleared_tombstone_v2, encode_controller_draft_v2,
    encode_typed_form_draft_with_arrays_v2, peek_v2_header, validate_draft_atomic_budget,
};
use crate::form::ref_key::{
    ArrayRowId, DraftArraySnapshot, FieldRef, should_redact_array_cell, should_redact_field,
};
pub use crate::form::ref_key::{
    DEFAULT_FORM_DRAFT_TTL_MS, DraftPolicy, DraftScope, DraftSyncEvent, DraftSyncSubscription,
    FormDraftSyncHub,
};
use crate::form::schema::FormSchema;
use crate::form::value::{DraftValue, parse_array_path};

/// Binary envelope header for typed, TTL-aware, multi-tenant form drafts (`NV_FORM_DRAFT_V02`).
pub const FORM_DRAFT_V2_MAGIC: &[u8; 17] = b"NV_FORM_DRAFT_V02";
/// Binary envelope schema version (`2`).
pub const FORM_DRAFT_V2_SCHEMA_VERSION: u32 = 2;
/// Maximum total scalar + array cells materialized during atomic draft encode/decode/restore.
pub const MAX_DRAFT_MATERIALIZED_CELLS: usize = 4096;

/// Metadata stored inside an `NV_FORM_DRAFT_V02` envelope for TTL expiry and cross-tab sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DraftMetadata {
    /// Explicit wall-clock save timestamp in milliseconds (`Some(0)` is distinct from absent).
    pub saved_at_ms: Option<u64>,
    /// Optional TTL duration in milliseconds.
    pub ttl_ms: Option<u64>,
    /// Monotonic draft revision incremented on each write or versioned clear.
    pub revision: u64,
    /// Unique tab/controller writer identity used to ignore self-echoes and break revision ties.
    pub writer_id: u64,
}

impl DraftMetadata {
    /// Deterministic total-order rank `(revision, writer_id)` used for conflict resolution.
    #[inline]
    pub const fn rank(&self) -> (u64, u64) {
        (self.revision, self.writer_id)
    }
    /// Returns `true` when `ttl_ms` is active and `now_ms` is at or past `saved_at + ttl`.
    #[inline]
    pub const fn is_expired(&self, now_ms: u64, policy_ttl: Option<u64>) -> bool {
        let effective_ttl = match (self.ttl_ms, policy_ttl) {
            (Some(a), Some(b)) => Some(if a < b { a } else { b }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        match (self.saved_at_ms, effective_ttl) {
            (Some(saved), Some(ttl)) => now_ms.saturating_sub(saved) >= ttl,
            _ => false,
        }
    }
}

/// Decoded typed form draft with envelope metadata, scalar fields, and explicit array snapshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedFormDraft {
    /// Envelope metadata (timestamp, TTL, revision, writer identity).
    pub metadata: DraftMetadata,
    /// Typed scalar/nested field values keyed by canonical field path.
    pub fields: BTreeMap<String, DraftValue>,
    /// Explicit dynamic field array snapshots preserving stable row IDs, order, and empty rows.
    pub arrays: BTreeMap<String, DraftArraySnapshot>,
    /// `true` when this persisted record represents a versioned clear tombstone.
    pub cleared: bool,
}

/// Filters out secret keys according to `policy` and returns a clean map safe to persist.
#[must_use]
pub fn filter_draft_fields(
    fields: &BTreeMap<String, DraftValue>,
    policy: &DraftPolicy,
) -> BTreeMap<String, DraftValue> {
    let mut scratch = String::new();
    fields
        .iter()
        .filter(|(k, _)| !should_redact_field(policy, None, k, &mut scratch))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// Encodes typed scalar fields into an XXH64-checksummed `NV_FORM_DRAFT_V02` binary blob.
pub fn encode_typed_form_draft(
    fields: &BTreeMap<String, DraftValue>,
    metadata: DraftMetadata,
    policy: &DraftPolicy,
) -> Result<Vec<u8>, CodecError> {
    encode_typed_form_draft_with_arrays_v2(fields, &BTreeMap::new(), metadata, policy)
}

/// Encodes typed scalar fields AND explicit dynamic array snapshots (including stable row IDs)
/// into `NV_FORM_DRAFT_V02`, sharing structural & budget checks with restoration.
pub fn encode_typed_form_draft_with_arrays(
    fields: &BTreeMap<String, DraftValue>,
    arrays: &BTreeMap<String, DraftArraySnapshot>,
    metadata: DraftMetadata,
    policy: &DraftPolicy,
) -> Result<Vec<u8>, CodecError> {
    encode_typed_form_draft_with_arrays_v2(fields, arrays, metadata, policy)
}

/// Strictly decodes, verifies, and structurally validates (including strict unique nonzero
/// `row_ids`) an active (non-tombstone) `NV_FORM_DRAFT_V02` binary blob.
pub fn decode_typed_form_draft(bytes: &[u8]) -> Option<TypedFormDraft> {
    let draft = decode_typed_form_draft_raw(bytes)?;
    if draft.cleared || !validate_draft_atomic_budget(&draft, &BTreeSet::new()) {
        return None;
    }
    Some(draft)
}

fn load_typed_draft_raw_with_ttl(
    storage: &mut dyn FormDraftStorage,
    key: &str,
    now_ms: u64,
    policy: &DraftPolicy,
    schema: Option<&FormSchema>,
) -> Option<TypedFormDraft> {
    let raw = storage.load_draft(key)?;
    let mut draft = decode_typed_form_draft_raw(&raw)?;
    if draft.metadata.is_expired(now_ms, policy.ttl_ms) {
        // Exact-record conditional eviction ONLY on Atomic backends: comparing exact observed
        // bytes prevents evicting even a same-rank fresher replacement, while BestEffort backends
        // reject expired reads non-destructively!
        if storage.atomicity() == DraftStorageAtomicity::Atomic {
            let _ = storage.compare_and_clear_draft(key, &mut |cur| cur == Some(raw.as_slice()));
        }
        return None;
    }
    if !draft.cleared {
        // Validate the complete raw decoded snapshot BEFORE policy redaction filtering so invalid
        // paths matching redaction (e.g. `"password."`) are rejected identically by BOTH
        // `decode_typed_form_draft` AND `load_typed_draft_with_ttl`!
        if !validate_draft_atomic_budget(&draft, &BTreeSet::new()) {
            return None;
        }
        let mut scratch = String::with_capacity(64);
        draft
            .fields
            .retain(|k, _| !should_redact_field(policy, schema, k, &mut scratch));
        for (arr_name, snap) in &mut draft.arrays {
            for (idx, row) in snap.rows.iter_mut().enumerate() {
                row.retain(|sub, _| {
                    !should_redact_array_cell(policy, schema, arr_name, idx, sub, &mut scratch)
                });
            }
        }
    }
    Some(draft)
}

/// Loads an active typed draft from `storage`, enforcing tightened TTL (`min(stored_ttl,
/// policy_ttl)`) at `now_ms`, conditional lock-safe eviction, pre-redaction structural validation
/// matching [`decode_typed_form_draft`], and canonical zero-alloc redaction.
pub fn load_typed_draft_with_ttl(
    storage: &mut dyn FormDraftStorage,
    key: &str,
    now_ms: u64,
    policy: &DraftPolicy,
) -> Option<TypedFormDraft> {
    let draft = load_typed_draft_raw_with_ttl(storage, key, now_ms, policy, None)?;
    (!draft.cleared).then_some(draft)
}

/// Returns current wall-clock time in milliseconds (`None` if unavailable on non-DOM WASM).
pub fn current_epoch_ms() -> Option<u64> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| u64::try_from(d.as_millis()).ok())
    }
    #[cfg(target_arch = "wasm32")]
    {
        #[cfg(feature = "web-dom")]
        if let Some(perf) = web_sys::window().and_then(|w| w.performance()) {
            let ms = perf.time_origin() + perf.now();
            if ms.is_finite() && ms >= 0.0 {
                return Some(ms as u64);
            }
        }
        None
    }
}

/// Zero-alloc header rank check used inside `compare_and_save_draft`: returns the stored
/// revision when a structurally valid, unexpired record outranks `candidate_rank` (declining the
/// write). Records whose checksum passes but whose body does not decode and validate (or empty
/// tombstones) are only fully decoded on that outranking path, so corrupt high-revision payloads
/// can always be overwritten while the common case stays O(1) auxiliary space.
fn existing_rank_blocks(
    existing_raw: Option<&[u8]>,
    candidate_rank: (u64, u64),
    now_ms: Option<u64>,
    policy: &DraftPolicy,
) -> Option<u64> {
    let raw = existing_raw?;
    let (meta, _) = peek_v2_header(raw)?;
    if now_ms.is_some_and(|now| meta.is_expired(now, policy.ttl_ms))
        || candidate_rank >= meta.rank()
    {
        return None;
    }
    let draft = decode_typed_form_draft_raw(raw)?;
    (draft.cleared || validate_draft_atomic_budget(&draft, &BTreeSet::new()))
        .then_some(meta.revision)
}

static NEXT_WRITER_SEQ: AtomicU64 = AtomicU64::new(1);

/// Allocates a process-unique, hard-to-collide nonzero draft writer identity.
pub(crate) fn alloc_writer_id() -> u64 {
    let seq = NEXT_WRITER_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut h1 = RandomState::new().build_hasher();
    h1.write_u64(seq);
    if let Some(ms) = current_epoch_ms() {
        h1.write_u64(ms);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        h1.write_u32(std::process::id());
        if let Ok(d) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            h1.write_u128(d.as_nanos());
        }
    }
    #[cfg(all(target_arch = "wasm32", feature = "web-dom"))]
    if let Some(perf) = web_sys::window().and_then(|w| w.performance()) {
        h1.write_u64(perf.now().to_bits());
        h1.write_u64(perf.time_origin().to_bits());
    }
    let mut h2 = RandomState::new().build_hasher();
    h2.write_u64(h1.finish() ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut mixed = h1.finish() ^ h2.finish().rotate_left(19);
    mixed ^= mixed >> 30;
    mixed = mixed.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed ^= mixed >> 27;
    mixed.max(1)
}

impl FormController {
    /// Restores any previously saved draft for `persist_key` using the controller's wall clock.
    pub fn restore_draft(&mut self) -> bool {
        self.restore_draft_at(self.now_ms().unwrap_or(0))
    }

    /// Atomically restores any non-expired draft at `now_ms`. Validates the entire active
    /// snapshot BEFORE advancing `draft_revision` / `last_synced_writer_id` or mutating state.
    pub fn restore_draft_at(&mut self, now_ms: u64) -> bool {
        let Some(key) = self.persist_key.clone() else {
            return false;
        };
        let Some(draft) = load_typed_draft_raw_with_ttl(
            self.storage.as_mut(),
            &key,
            now_ms,
            &self.draft_policy,
            self.schema.as_ref(),
        ) else {
            return false;
        };
        if draft.cleared {
            if draft.metadata.rank() > (self.draft_revision, self.last_synced_writer_id) {
                self.draft_revision = draft.metadata.revision;
                self.last_synced_writer_id = draft.metadata.writer_id;
            }
            return false;
        }
        let reg_arrays: BTreeSet<&str> = self.arrays.keys().map(String::as_str).collect();
        if !validate_draft_atomic_budget(&draft, &reg_arrays) {
            return false;
        }
        if draft.metadata.rank() > (self.draft_revision, self.last_synced_writer_id) {
            self.draft_revision = draft.metadata.revision;
            self.last_synced_writer_id = draft.metadata.writer_id;
        }
        let applied = self.apply_draft_snapshot(draft);
        if applied {
            self.restored_draft = true;
        }
        applied
    }

    /// Adopts a newer external draft update OR versioned clear at `now_ms` using deterministic
    /// `(revision, writer_id)` conflict resolution across storage and [`FormDraftSyncHub`].
    pub fn sync_from_external_draft(&mut self, now_ms: u64) -> bool {
        let Some(key) = self.persist_key.clone() else {
            return false;
        };
        let local_rank = (self.draft_revision, self.last_synced_writer_id);
        let hub_ev = self.sync_hub.as_ref().and_then(|h| h.latest_event(&key));
        let stored = load_typed_draft_raw_with_ttl(
            self.storage.as_mut(),
            &key,
            now_ms,
            &self.draft_policy,
            self.schema.as_ref(),
        );
        let stored_rank = stored.as_ref().map(|d| d.metadata.rank());
        let hub_rank = hub_ev.as_ref().map(DraftSyncEvent::rank);

        if let Some(DraftSyncEvent::Cleared {
            revision,
            writer_id,
            ..
        }) = hub_ev
            && writer_id != self.writer_id
            && (revision, writer_id) > local_rank
            && stored_rank.is_none_or(|sr| (revision, writer_id) >= sr)
        {
            self.draft_revision = revision;
            self.last_synced_writer_id = writer_id;
            self.reset_without_broadcast();
            return true;
        }
        let Some(draft) = stored else {
            return false;
        };
        if draft.metadata.writer_id == self.writer_id
            || draft.metadata.rank() <= local_rank
            || hub_rank.is_some_and(|hr| hr > draft.metadata.rank())
        {
            return false;
        }
        if draft.cleared {
            self.draft_revision = draft.metadata.revision;
            self.last_synced_writer_id = draft.metadata.writer_id;
            self.reset_without_broadcast();
            return true;
        }
        let reg_arrays: BTreeSet<&str> = self.arrays.keys().map(String::as_str).collect();
        if !validate_draft_atomic_budget(&draft, &reg_arrays) {
            return false;
        }
        self.draft_revision = draft.metadata.revision;
        self.last_synced_writer_id = draft.metadata.writer_id;
        let applied = self.apply_draft_snapshot(draft);
        if applied {
            self.restored_draft = true;
        }
        applied
    }

    /// Removes any saved draft via one `compare_and_save_draft` transaction persisting a
    /// versioned `Cleared` tombstone and broadcasting [`DraftSyncEvent::Cleared`]. An explicit clear
    /// always wins: a higher stored revision is leapfrogged (one retry) instead of deadlocking.
    pub fn clear_draft(&mut self) {
        self.restored_draft = false;
        self.unclaimed_restored.clear();
        let Some(key) = self.persist_key.clone() else {
            return;
        };
        let now_ms = self.now_ms();
        if let Some(rev) = self.persist_ranked(&key, now_ms, |_, meta| {
            encode_cleared_tombstone_v2(meta).ok()
        }) && let Some(ref hub) = self.sync_hub
        {
            hub.publish(DraftSyncEvent::Cleared {
                key,
                revision: rev,
                writer_id: self.writer_id,
            });
        }
    }

    /// Writes the record produced by `encode` at the next revision through `compare_and_save_draft`.
    /// When a structurally valid record with a higher revision blocks the write (another tab, or a
    /// stale local `draft_revision`), retries once past it so intentional local edits and clears
    /// are never permanently refused. Returns the committed revision.
    fn persist_ranked(
        &mut self,
        key: &str,
        now_ms: Option<u64>,
        encode: impl Fn(&Self, DraftMetadata) -> Option<Vec<u8>>,
    ) -> Option<u64> {
        let mut next_rev = self.draft_revision.saturating_add(1);
        for _ in 0..2 {
            let meta = DraftMetadata {
                saved_at_ms: now_ms,
                ttl_ms: self.draft_policy.ttl_ms,
                revision: next_rev,
                writer_id: self.writer_id,
            };
            let bytes = encode(self, meta)?;
            let (policy, mut blocked_by) = (&self.draft_policy, None);
            let written = self.storage.compare_and_save_draft(key, &bytes, &mut |ex| {
                blocked_by = existing_rank_blocks(ex, meta.rank(), now_ms, policy);
                blocked_by.is_none()
            });
            match written {
                Ok(true) => {
                    self.draft_revision = next_rev;
                    self.last_synced_writer_id = self.writer_id;
                    return Some(next_rev);
                }
                Ok(false) => next_rev = next_rev.max(blocked_by?.saturating_add(1)),
                Err(_) => return None,
            }
        }
        None
    }

    /// Persists the current dirty typed draft via borrowed scratch streaming encoding and
    /// `compare_and_save_draft` using zero-alloc / O(1) auxiliary space header rank checks.
    pub fn sync_draft_persistence_at(&mut self, now_ms: Option<u64>) {
        let Some(key) = self.persist_key.clone() else {
            return;
        };
        if !self.is_dirty() {
            if self.draft_revision > 0
                || self.sync_hub.is_some()
                || self.storage.load_draft(&key).is_some()
            {
                self.clear_draft();
            }
            return;
        }
        let encode = |c: &Self, meta| {
            encode_controller_draft_v2(c, meta)
                .ok()
                .filter(|b| b.len() <= c.max_draft_bytes)
        };
        if let Some(rev) = self.persist_ranked(&key, now_ms, encode)
            && let Some(ref hub) = self.sync_hub
        {
            hub.publish(DraftSyncEvent::Updated {
                key,
                revision: rev,
                writer_id: self.writer_id,
            });
        }
    }

    pub(crate) fn sync_draft_persistence(&mut self) {
        let now = self.now_ms();
        self.sync_draft_persistence_at(now);
    }

    fn apply_draft_snapshot(&mut self, draft: TypedFormDraft) -> bool {
        self.raw_editing_text.clear();
        self.unclaimed_restored.clear();
        let mut applied_any = false;
        let mut scratch = String::with_capacity(64);
        for (arr_name, snap) in &draft.arrays {
            let snap = self.without_sensitive_cells(arr_name, snap);
            let cleanup = self.arrays.get_mut(arr_name).and_then(|arr| {
                let old_ids = arr.restore_snapshot(&snap)?;
                let live: BTreeSet<_> = arr.row_ids().into_iter().collect();
                let restored_refs: Vec<FieldRef> = arr
                    .rows()
                    .iter()
                    .flat_map(|row| {
                        row.subfield_names()
                            .iter()
                            .map(move |sub| FieldRef::array_cell(arr_name, row.id(), sub))
                    })
                    .collect();
                Some((old_ids, live, restored_refs))
            });
            if let Some((old_ids, live, restored_refs)) = cleanup {
                for id in old_ids {
                    if !live.contains(&id) {
                        self.cleanup_removed_array_row(arr_name, id);
                    } else {
                        self.purge_transient_meta(&|r: &FieldRef| matches!(r, FieldRef::ArrayCell { array, row_id, .. } if array == arr_name && *row_id == id));
                    }
                }
                for fref in restored_refs {
                    self.revalidate_restored(&fref);
                    self.unclaimed_restored.insert(fref);
                }
                if self.schema.is_some() {
                    self.reconcile_schema_for_array(arr_name, false);
                }
                applied_any = true;
            }
        }
        for (name, val) in draft.fields {
            if should_redact_field(
                &self.draft_policy,
                self.schema.as_ref(),
                &name,
                &mut scratch,
            ) {
                continue;
            }
            if let Some((arr, idx, sub)) = parse_array_path(&name)
                && self.arrays.contains_key(arr)
            {
                if !draft.arrays.contains_key(arr) {
                    let row_id = self
                        .arrays
                        .get(arr)
                        .and_then(|a| a.row_at(idx))
                        .map(|r| r.id());
                    if row_id.is_some_and(|rid| self.is_sensitive_cell(arr, rid, sub)) {
                        continue;
                    }
                    let Some(array) = self.arrays.get_mut(arr) else {
                        continue;
                    };
                    while array.len() <= idx {
                        array.push(BTreeMap::new());
                    }
                    if array.set_at(idx, sub, val.clone()) {
                        if let Some(row_id) = array.row_at(idx).map(|r| r.id()) {
                            let fref = FieldRef::array_cell(arr, row_id, sub);
                            self.revalidate_restored(&fref);
                            self.unclaimed_restored.insert(fref);
                        }
                        applied_any = true;
                    }
                }
                continue;
            }
            if self.is_sensitive_scalar(&name) {
                continue;
            }
            let synthetic = !self.state.has_field(&name);
            let applied = if self.typed_fields.contains(&name) {
                self.state.set_value(&name, val.clone())
            } else if self.state.field::<String>(&name).is_some() {
                self.state.set_value(&name, val.to_wire_string())
            } else if matches!(val, DraftValue::Text(_)) {
                self.state.register_field(name.clone(), String::new());
                self.state.set_value(&name, val.to_wire_string())
            } else {
                self.register_typed_field(name.clone(), DraftValue::Null);
                self.state.set_value(&name, val.clone())
            };
            if applied {
                let fref = FieldRef::scalar(&name);
                if synthetic {
                    self.restored_synthetic_baselines.insert(name.clone());
                }
                self.validate_schema_for_ref(&fref, &val, false);
                self.revalidate_restored(&fref);
                self.unclaimed_restored.insert(fref);
                applied_any = true;
            }
        }
        if applied_any && self.schema.is_some() {
            let _ = self.validate_all_schema(false);
        }
        applied_any
    }

    /// Cancels any async check left over from the replaced value and re-runs max-length validation
    /// against the restored value.
    fn revalidate_restored(&mut self, fref: &FieldRef) {
        self.cancel_async_task_for(fref);
        if self.field_max_lengths.contains_key(fref)
            && let Some(v) = self.typed_value_by_ref(fref)
        {
            self.validate_max_length_for_ref(fref, &v, false);
        }
    }

    /// Drops cells of `snap` that a mounted control marked sensitive (zero copies when none are).
    fn without_sensitive_cells<'s>(
        &self,
        arr_name: &str,
        snap: &'s DraftArraySnapshot,
    ) -> std::borrow::Cow<'s, DraftArraySnapshot> {
        let hit = |(rid, row): (&ArrayRowId, &BTreeMap<String, DraftValue>)| {
            row.keys()
                .any(|sub| self.is_sensitive_cell(arr_name, *rid, sub))
        };
        if self.sensitive_fields.is_empty() || !snap.row_ids.iter().zip(&snap.rows).any(hit) {
            return std::borrow::Cow::Borrowed(snap);
        }
        let mut owned = snap.clone();
        for (rid, row) in owned.row_ids.iter().zip(owned.rows.iter_mut()) {
            row.retain(|sub, _| !self.is_sensitive_cell(arr_name, *rid, sub));
        }
        std::borrow::Cow::Owned(owned)
    }
}
