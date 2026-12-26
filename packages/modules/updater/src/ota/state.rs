//! Persistent O(1) A/B slot state model, process-wide `state.lock`, [`BootToken`], independent
//! native release identity, and atomic `state.json` / `state.json.bak` JSON codec.

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;

use nativeview_codec::json::{JsonLimits, JsonScanner, JsonValueKind, push_string};

use crate::error::UpdaterError;
use crate::policy::{MAX_BLACKLIST_ENTRIES, MAX_STATE_FILE_BYTES};
use crate::spec::ActiveSlotInfo;

const STATE_SCHEMA_VERSION: u32 = 2;
const LOCK_FILENAME: &str = "state.lock";

/// One of the two on-disk A/B OTA slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotId {
    /// Slot A (`slots/a`).
    A,
    /// Slot B (`slots/b`).
    B,
}

impl SlotId {
    /// Returns the lowercase directory name (`"a"` or `"b"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::A => "a",
            Self::B => "b",
        }
    }

    /// Returns the opposite A/B slot.
    #[must_use]
    pub const fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }

    /// Parses `"a"` or `"b"`.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "a" | "A" => Some(Self::A),
            "b" | "B" => Some(Self::B),
            _ => None,
        }
    }
}

/// Token returned by [`OtaSlotManager::resolve_boot_slot`](crate::ota::slots::OtaSlotManager::resolve_boot_slot)
/// and required by [`OtaSlotManager::mark_healthy_with_token`](crate::ota::slots::OtaSlotManager::mark_healthy_with_token)
/// to bind health confirmation strictly to the exact booted `(slot, update_id, generation)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootToken {
    /// Booted OTA slot (`None` when booted on the embedded bundle).
    pub slot: Option<SlotId>,
    /// Update identifier active for the booted slot (empty string for embedded).
    pub update_id: String,
    /// Monotonic `SlotState::generation` captured when the boot was recorded.
    pub generation: u64,
}

/// O(1) metadata recorded for one populated A/B slot inside `state.json`.
///
/// Per-file asset digests are NEVER stored in `state.json`; they live inside the immutable
/// `slots/{a,b}/assets.nvmanifest` (`NVAM0001`) authenticated by `assets_manifest_sha256`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotMetadata {
    /// Stable update identifier (e.g. `"ota-1.2.0-5"`).
    pub update_id: String,
    /// Bundle semantic version.
    pub version: String,
    /// Monotonic release sequence number.
    pub sequence: u64,
    /// Verified lowercase hex SHA-256 of `app.wasm`.
    pub wasm_sha256: String,
    /// Optional verified 64-char lowercase hex SHA-256 of `slots/{a,b}/assets.nvmanifest`.
    pub assets_manifest_sha256: Option<String>,
}

/// Persistent A/B slot and native release identity state written atomically to `state.json`
/// (with `state.json.bak` recovery and `state.lock` serialization).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotState {
    /// Persisted state schema version (`2`).
    pub schema_version: u32,
    /// Application identifier scoping this state file.
    pub app_id: String,
    /// Release channel scoping this state file (e.g. `"stable"`).
    pub channel: String,
    /// Native host build fingerprint; mismatch triggers full OTA cache invalidation on upgrade.
    pub native_build_fingerprint: String,
    /// Native host binary semantic version string (tracked independently from OTA version).
    pub native_version: String,
    /// Active/pending OTA bundle semantic version (`None` before the first OTA — never inherited
    /// from `native_version`).
    pub ota_version: Option<String>,
    /// Native host monotonic release sequence number (tracked independently from OTA sequence).
    pub native_sequence: u64,
    /// Optional verified SHA-256 of the installed native binary/artifact (for native deltas).
    pub native_artifact_sha256: Option<String>,
    /// Monotonic state mutation generation counter bound into [`BootToken`].
    pub generation: u64,
    /// Currently promoted healthy OTA slot (`None` means the embedded host bundle is active).
    pub active_slot: Option<SlotId>,
    /// Newly staged slot awaiting `mark_healthy()`.
    pub pending_slot: Option<SlotId>,
    /// Number of boot attempts made on `pending_slot` prior to `mark_healthy()`.
    pub boot_attempts: u32,
    /// Metadata for Slot A, if populated.
    pub slot_a: Option<SlotMetadata>,
    /// Metadata for Slot B, if populated.
    pub slot_b: Option<SlotMetadata>,
    /// Bounded FIFO ring (`<= MAX_BLACKLIST_ENTRIES`) of crashed/rejected `update_id`s.
    pub blacklisted_releases: Vec<String>,
}

impl SlotState {
    pub(crate) fn fresh(
        app_id: &str,
        channel: &str,
        native_version: &str,
        native_sequence: u64,
        native_artifact_sha256: Option<String>,
        native_build_fingerprint: &str,
    ) -> Self {
        Self {
            schema_version: STATE_SCHEMA_VERSION,
            app_id: app_id.to_owned(),
            channel: channel.to_owned(),
            native_build_fingerprint: native_build_fingerprint.to_owned(),
            native_version: native_version.to_owned(),
            ota_version: None,
            native_sequence,
            native_artifact_sha256,
            generation: 1,
            active_slot: None,
            pending_slot: None,
            boot_attempts: 0,
            slot_a: None,
            slot_b: None,
            blacklisted_releases: Vec::new(),
        }
    }

    /// Returns the metadata stored for `slot`, if present.
    #[must_use]
    pub fn slot_meta(&self, slot: SlotId) -> Option<&SlotMetadata> {
        match slot {
            SlotId::A => self.slot_a.as_ref(),
            SlotId::B => self.slot_b.as_ref(),
        }
    }

    pub(crate) fn set_slot_meta(&mut self, slot: SlotId, meta: Option<SlotMetadata>) {
        match slot {
            SlotId::A => self.slot_a = meta,
            SlotId::B => self.slot_b = meta,
        }
    }

    /// Appends `update_id` to the bounded blacklist ring (deduplicated, evicting oldest at capacity).
    pub fn record_blacklist(&mut self, update_id: &str) {
        if update_id.is_empty() {
            return;
        }
        if let Some(pos) = self
            .blacklisted_releases
            .iter()
            .position(|existing| existing == update_id)
        {
            self.blacklisted_releases.remove(pos);
        }
        while self.blacklisted_releases.len() >= MAX_BLACKLIST_ENTRIES as usize {
            self.blacklisted_releases.remove(0);
        }
        self.blacklisted_releases.push(update_id.to_owned());
    }

    /// Returns `true` if `update_id` is currently blacklisted.
    #[must_use]
    pub fn is_blacklisted(&self, update_id: &str) -> bool {
        self.blacklisted_releases.iter().any(|id| id == update_id)
    }

    /// Returns the active or pending OTA semantic version, or `None` when running the embedded
    /// bundle before any OTA has been staged/activated (NEVER inherited from `native_version`).
    #[must_use]
    pub fn active_ota_version(&self) -> Option<&str> {
        let current_slot = self.pending_slot.or(self.active_slot);
        current_slot
            .and_then(|s| self.slot_meta(s))
            .map(|m| m.version.as_str())
            .or(self.ota_version.as_deref())
    }

    /// Returns the active or pending OTA release sequence (`0` when running embedded).
    #[must_use]
    pub fn active_ota_sequence(&self) -> u64 {
        self.pending_slot
            .or(self.active_slot)
            .and_then(|s| self.slot_meta(s))
            .map_or(0, |m| m.sequence)
    }

    /// Synchronizes cached `ota_version` from the currently active/pending OTA slot metadata.
    pub(crate) fn sync_ota_version(&mut self) {
        self.ota_version = self
            .pending_slot
            .or(self.active_slot)
            .and_then(|s| self.slot_meta(s))
            .map(|m| m.version.clone());
    }

    /// Converts current state into the Direct-FFI [`ActiveSlotInfo`] snapshot.
    #[must_use]
    pub fn active_slot_info(&self) -> ActiveSlotInfo {
        let current_slot = self.pending_slot.or(self.active_slot);
        let healthy = self.pending_slot.is_none();
        match current_slot.and_then(|s| self.slot_meta(s).map(|m| (s, m))) {
            Some((slot, meta)) => ActiveSlotInfo {
                slot_name: slot.as_str().to_owned(),
                version: meta.version.clone(),
                sequence: meta.sequence,
                healthy,
                boot_attempts: self.boot_attempts,
                pending_slot: self.pending_slot.map(|p| p.as_str().to_owned()),
                native_version: self.native_version.clone(),
            },
            None => ActiveSlotInfo {
                slot_name: "embedded".to_owned(),
                version: self.native_version.clone(),
                sequence: 0,
                healthy: true,
                boot_attempts: 0,
                pending_slot: None,
                native_version: self.native_version.clone(),
            },
        }
    }
}

/// Exclusive cross-process / cross-instance advisory lock on `<root>/state.lock`.
pub(crate) struct StateFileLock {
    file: File,
}

impl StateFileLock {
    pub(crate) fn acquire(root: &Path) -> Result<Self, UpdaterError> {
        fs::create_dir_all(root)?;
        let lock_path = root.join(LOCK_FILENAME);
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)?;
        file.lock()?;
        Ok(Self { file })
    }
}

impl Drop for StateFileLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

pub(crate) fn write_file_synced(path: &Path, bytes: &[u8]) -> Result<(), UpdaterError> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

/// Serializes `state` and verifies it fits within `MAX_STATE_FILE_BYTES`.
pub(crate) fn serialize_state_json_checked(state: &SlotState) -> Result<String, UpdaterError> {
    let json = serialize_state_json(state);
    if json.len() > MAX_STATE_FILE_BYTES as usize {
        return Err(UpdaterError::PayloadTooLarge {
            actual: json.len() as u64,
            max: u64::from(MAX_STATE_FILE_BYTES),
        });
    }
    Ok(json)
}

pub(crate) fn persist_state_atomic(root: &Path, state: &SlotState) -> Result<(), UpdaterError> {
    let json = serialize_state_json_checked(state)?;
    let state_path = root.join("state.json");
    let bak_path = root.join("state.json.bak");
    let tmp_path = root.join("state.json.tmp");

    write_file_synced(&tmp_path, json.as_bytes())?;
    if state_path.exists() {
        let _ = fs::copy(&state_path, &bak_path);
        if let Ok(bak_file) = File::open(&bak_path) {
            let _ = bak_file.sync_all();
        }
    }
    fs::rename(&tmp_path, &state_path)?;
    Ok(())
}

pub(crate) fn load_state_with_backup(root: &Path) -> Result<Option<SlotState>, UpdaterError> {
    let primary = root.join("state.json");
    let backup = root.join("state.json.bak");

    if let Ok(raw) = fs::read(&primary)
        && let Ok(parsed) = parse_state_json(&raw)
    {
        return Ok(Some(parsed));
    }
    if let Ok(raw) = fs::read(&backup)
        && let Ok(parsed) = parse_state_json(&raw)
    {
        persist_state_atomic(root, &parsed)?;
        return Ok(Some(parsed));
    }
    Ok(None)
}

fn serialize_state_json(state: &SlotState) -> String {
    let mut out = String::with_capacity(512);
    out.push('{');
    let _ = write!(out, "\"schema_version\":{},", state.schema_version);
    out.push_str("\"app_id\":");
    push_string(&mut out, &state.app_id);
    out.push_str(",\"channel\":");
    push_string(&mut out, &state.channel);
    out.push_str(",\"native_build_fingerprint\":");
    push_string(&mut out, &state.native_build_fingerprint);
    out.push_str(",\"native_version\":");
    push_string(&mut out, &state.native_version);
    if let Some(ref ota_ver) = state.ota_version {
        out.push_str(",\"ota_version\":");
        push_string(&mut out, ota_ver);
    }
    let _ = write!(out, ",\"native_sequence\":{}", state.native_sequence);
    if let Some(ref native_sha) = state.native_artifact_sha256 {
        out.push_str(",\"native_artifact_sha256\":");
        push_string(&mut out, native_sha);
    }
    let _ = write!(out, ",\"generation\":{}", state.generation);
    out.push_str(",\"active_slot\":");
    push_opt_slot(&mut out, state.active_slot);
    out.push_str(",\"pending_slot\":");
    push_opt_slot(&mut out, state.pending_slot);
    let _ = write!(out, ",\"boot_attempts\":{}", state.boot_attempts);
    out.push_str(",\"slot_a\":");
    push_opt_meta(&mut out, state.slot_a.as_ref());
    out.push_str(",\"slot_b\":");
    push_opt_meta(&mut out, state.slot_b.as_ref());
    out.push_str(",\"blacklisted_releases\":[");
    for (idx, id) in state.blacklisted_releases.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        push_string(&mut out, id);
    }
    out.push_str("]}");
    out
}

fn push_opt_slot(out: &mut String, slot: Option<SlotId>) {
    match slot {
        Some(s) => push_string(out, s.as_str()),
        None => out.push_str("null"),
    }
}

fn push_opt_meta(out: &mut String, meta: Option<&SlotMetadata>) {
    let Some(m) = meta else {
        out.push_str("null");
        return;
    };
    out.push_str("{\"update_id\":");
    push_string(out, &m.update_id);
    out.push_str(",\"version\":");
    push_string(out, &m.version);
    let _ = write!(out, ",\"sequence\":{}", m.sequence);
    out.push_str(",\"wasm_sha256\":");
    push_string(out, &m.wasm_sha256);
    if let Some(ref assets_sha) = m.assets_manifest_sha256 {
        out.push_str(",\"assets_manifest_sha256\":");
        push_string(out, assets_sha);
    }
    out.push('}');
}

fn parse_state_json(raw: &[u8]) -> Result<SlotState, UpdaterError> {
    if raw.len() > MAX_STATE_FILE_BYTES as usize {
        return Err(UpdaterError::PayloadTooLarge {
            actual: raw.len() as u64,
            max: u64::from(MAX_STATE_FILE_BYTES),
        });
    }
    let limits = JsonLimits {
        max_depth: 12,
        max_bytes: MAX_STATE_FILE_BYTES as usize,
        max_members: 1024,
    };
    let mut s = JsonScanner::from_bytes(raw, limits)?;
    s.begin_object()?;

    let mut schema_version = STATE_SCHEMA_VERSION;
    let mut app_id = String::new();
    let mut channel = "stable".to_owned();
    let mut native_build_fingerprint = None;
    let mut native_version = None;
    let mut ota_version = None;
    let mut native_sequence = 0u64;
    let mut native_artifact_sha256 = None;
    let mut generation = 1u64;
    let mut active_slot = None;
    let mut pending_slot = None;
    let mut boot_attempts = 0u32;
    let mut slot_a = None;
    let mut slot_b = None;
    let mut blacklisted_releases = Vec::new();

    while let Some(key) = s.next_key()? {
        match &*key {
            "schema_version" => {
                schema_version = u32::try_from(s.parse_u64()?).map_err(|_| {
                    UpdaterError::InvalidArg("schema_version overflows u32".into())
                })?;
            }
            "app_id" => app_id = s.parse_str()?.into_owned(),
            "channel" => channel = s.parse_str()?.into_owned(),
            "native_build_fingerprint" => {
                native_build_fingerprint = Some(s.parse_str()?.into_owned());
            }
            "native_version" => native_version = Some(s.parse_str()?.into_owned()),
            "ota_version" => {
                if s.peek_kind()? == JsonValueKind::Null {
                    s.parse_null()?;
                } else {
                    ota_version = Some(s.parse_str()?.into_owned());
                }
            }
            "native_sequence" => native_sequence = s.parse_u64()?,
            "native_artifact_sha256" => {
                if s.peek_kind()? == JsonValueKind::Null {
                    s.parse_null()?;
                } else {
                    native_artifact_sha256 = Some(s.parse_str()?.into_owned());
                }
            }
            "generation" => generation = s.parse_u64()?,
            "active_slot" => active_slot = parse_opt_slot(&mut s)?,
            "pending_slot" => pending_slot = parse_opt_slot(&mut s)?,
            "boot_attempts" => {
                boot_attempts = u32::try_from(s.parse_u64()?).map_err(|_| {
                    UpdaterError::InvalidArg("boot_attempts overflows u32".into())
                })?;
            }
            "slot_a" => slot_a = parse_opt_meta(&mut s)?,
            "slot_b" => slot_b = parse_opt_meta(&mut s)?,
            "blacklisted_releases" => {
                s.begin_array()?;
                while s.next_element()? {
                    let id = s.parse_str()?.into_owned();
                    if blacklisted_releases.len() < MAX_BLACKLIST_ENTRIES as usize {
                        blacklisted_releases.push(id);
                    }
                }
            }
            _ => s.skip_value()?,
        }
    }
    s.finish()?;

    let mut state = SlotState {
        schema_version,
        app_id,
        channel,
        native_build_fingerprint: native_build_fingerprint.ok_or_else(|| {
            UpdaterError::InvalidArg("state.json missing `native_build_fingerprint`".into())
        })?,
        native_version: native_version
            .ok_or_else(|| UpdaterError::InvalidArg("state.json missing `native_version`".into()))?,
        ota_version,
        native_sequence,
        native_artifact_sha256,
        generation,
        active_slot,
        pending_slot,
        boot_attempts,
        slot_a,
        slot_b,
        blacklisted_releases,
    };
    state.sync_ota_version();
    Ok(state)
}

fn parse_opt_slot(s: &mut JsonScanner<'_>) -> Result<Option<SlotId>, UpdaterError> {
    if s.peek_kind()? == JsonValueKind::Null {
        s.parse_null()?;
        Ok(None)
    } else {
        let raw = s.parse_str()?;
        let slot = SlotId::parse(&raw)
            .ok_or_else(|| UpdaterError::InvalidArg(format!("invalid slot id `{raw}`")))?;
        Ok(Some(slot))
    }
}

fn parse_opt_meta(s: &mut JsonScanner<'_>) -> Result<Option<SlotMetadata>, UpdaterError> {
    if s.peek_kind()? == JsonValueKind::Null {
        s.parse_null()?;
        return Ok(None);
    }
    s.begin_object()?;
    let mut update_id = None;
    let mut version = None;
    let mut sequence = None;
    let mut wasm_sha256 = None;
    let mut assets_manifest_sha256 = None;
    while let Some(key) = s.next_key()? {
        match &*key {
            "update_id" => update_id = Some(s.parse_str()?.into_owned()),
            "version" => version = Some(s.parse_str()?.into_owned()),
            "sequence" => sequence = Some(s.parse_u64()?),
            "wasm_sha256" => wasm_sha256 = Some(s.parse_str()?.into_owned()),
            "assets_manifest_sha256" | "assets_sha256" => {
                if s.peek_kind()? == JsonValueKind::Null {
                    s.parse_null()?;
                } else {
                    assets_manifest_sha256 = Some(s.parse_str()?.into_owned());
                }
            }
            _ => s.skip_value()?,
        }
    }
    Ok(Some(SlotMetadata {
        update_id: update_id
            .ok_or_else(|| UpdaterError::InvalidArg("slot meta missing `update_id`".into()))?,
        version: version
            .ok_or_else(|| UpdaterError::InvalidArg("slot meta missing `version`".into()))?,
        sequence: sequence
            .ok_or_else(|| UpdaterError::InvalidArg("slot meta missing `sequence`".into()))?,
        wasm_sha256: wasm_sha256
            .ok_or_else(|| UpdaterError::InvalidArg("slot meta missing `wasm_sha256`".into()))?,
        assets_manifest_sha256,
    }))
}
