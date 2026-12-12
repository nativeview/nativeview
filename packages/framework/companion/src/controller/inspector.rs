//! Dev Sheet telemetry snapshot, recent history queries, and origin permissions / storage
//! inspector methods on [`CompanionController`].

use std::sync::Arc;

use nativeview_guest_wasm::{Capability, ClearOriginReport, OriginId, PermissionDecision};

use super::{CompanionController, CompanionMode, DevSheetSnapshot, OriginInspectorItem};
use crate::storage::{dir_size_bytes, RecentAppEntry, RecentPairEntry};
use crate::uri::format_open_deep_link;

impl CompanionController {
    /// Builds a fresh, non-blocking [`DevSheetSnapshot`] for the secondary Dev Sheet surface.
    #[must_use]
    pub fn dev_sheet_snapshot(&self) -> DevSheetSnapshot {
        let (mode, telemetry, primary) = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            (
                inner.mode.clone(),
                inner.active_telemetry.clone(),
                inner.primary.clone(),
            )
        };

        let deep_link = match &mode {
            CompanionMode::Launcher => "nv://home".to_owned(),
            CompanionMode::WasmGuest(g) => format_open_deep_link(&g.url),
            CompanionMode::PairSession(p) => p.uri.clone(),
            CompanionMode::ErrorRecovery(e) => e
                .target_url
                .as_deref()
                .map(format_open_deep_link)
                .unwrap_or_else(|| "nv://home".to_owned()),
        };

        let (
            console_logs,
            memory_bytes,
            max_memory_bytes,
            fuel_remaining,
            fuel_used,
            fuel_budget,
            trapped,
        ) = if let Some(tel) = telemetry {
            (
                tel.log_records(),
                tel.memory_bytes(),
                tel.max_memory_bytes(),
                tel.fuel_remaining(),
                tel.fuel_used_last_call(),
                tel.call_fuel_budget(),
                tel.trap_state(),
            )
        } else {
            (
                Vec::new(),
                0,
                self.config.guest_limits.max_memory_bytes,
                0,
                0,
                self.config.guest_limits.call_fuel,
                None,
            )
        };

        let (pair_connected, wire_bytes_rx, wire_bytes_tx, frame_count) = primary
            .and_then(|rt| rt.metrics().ok())
            .map_or((false, 0, 0, 0), |m| {
                (
                    m.pair_connected != 0,
                    m.wire_bytes_rx,
                    m.wire_bytes_tx,
                    m.frame_id,
                )
            });

        DevSheetSnapshot {
            mode,
            deep_link,
            console_logs,
            memory_bytes,
            max_memory_bytes,
            fuel_remaining,
            fuel_used,
            fuel_budget,
            pair_connected,
            wire_bytes_rx,
            wire_bytes_tx,
            frame_count,
            trapped,
        }
    }

    /// Returns persisted recent WASM apps (most recent first).
    #[must_use]
    pub fn recent_apps(&self) -> Vec<RecentAppEntry> {
        self.store.recent_apps()
    }

    /// Removes one recent app by URL and notifies reactive UI subscribers.
    pub fn remove_recent_app(&self, url: &str) -> bool {
        let removed = self.store.remove_recent_app(url);
        if removed {
            self.bump_revision();
        }
        removed
    }

    /// Returns persisted recent `nv://pair` sessions (most recent first).
    #[must_use]
    pub fn recent_pairs(&self) -> Vec<RecentPairEntry> {
        self.store.recent_pairs()
    }

    /// Removes one recent pair session by URI and notifies reactive UI subscribers.
    pub fn remove_recent_pair(&self, uri: &str) -> bool {
        let removed = self.store.remove_recent_pair(uri);
        if removed {
            self.bump_revision();
        }
        removed
    }

    /// Lists all visited origins with cached `.wasm` size, disk footprint, tracked secure keys,
    /// and per-capability permission decisions.
    #[must_use]
    pub fn list_origins(&self) -> Vec<OriginInspectorItem> {
        self.store
            .known_origins()
            .into_iter()
            .map(|rec| {
                let origin_id = OriginId::from_canonical_origin(&rec.canonical_origin);
                let storage_bytes = self
                    .permissions
                    .origin_storage_dir(&origin_id)
                    .map_or(0, |p| dir_size_bytes(&p))
                    .saturating_add(
                        self.permissions
                            .origin_tmp_dir(&origin_id)
                            .map_or(0, |p| dir_size_bytes(&p)),
                    );
                let secure_key_count = self.permissions.tracked_secure_keys(&origin_id).len();
                let permissions = self.permissions.list_decisions(&origin_id);
                OriginInspectorItem {
                    origin_id,
                    canonical_origin: rec.canonical_origin,
                    name: rec.name,
                    cached_wasm_bytes: rec.cached_wasm_bytes,
                    storage_bytes,
                    secure_key_count,
                    permissions,
                }
            })
            .collect()
    }

    /// Updates a per-origin capability decision in [`PermissionStore`].
    pub fn set_permission(
        &self,
        origin: &OriginId,
        cap: Capability,
        decision: PermissionDecision,
    ) {
        self.permissions.set_decision(origin, cap, decision);
        self.bump_revision();
    }

    /// Clears all permissions, tracked secure keys, per-origin storage/tmp directories, and
    /// inspector history for `origin`. If `origin` is currently running on the primary surface,
    /// detaches it back to the Launcher first so no in-flight storage write can race teardown.
    pub fn clear_origin_data(self: &Arc<Self>, origin: &OriginId) -> ClearOriginReport {
        let is_active_origin = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            matches!(&inner.mode, CompanionMode::WasmGuest(g) if &g.origin_id == origin)
        };
        if is_active_origin {
            let _ = self.go_home();
        }
        let report = self.permissions.clear_origin_data(origin, None);
        self.store.remove_origin(origin.as_hex());
        self.bump_revision();
        report
    }
}
