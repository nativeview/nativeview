//! Dev Sheet telemetry snapshot, recent history queries, and origin permissions / storage
//! inspector methods on [`CompanionController`].

use core::ffi::c_void;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;

use nativeview_abi::{
    DirectHostRegistry, DirectWireBridgeRegistry, InterfaceId, SurfaceToken,
};
use nativeview_codec::{ByteSink, ByteWriter};
use nativeview_guest_wasm::{Capability, ClearOriginReport, OriginId, PermissionDecision};
use nativeview_secure_store::{
    DirectSecureStoreClient, SecureStoreBackend as _, METHOD_DELETE,
    NV_MOD_SECURE_STORE_SERVICE_ID,
};

use super::{
    fire_wake, CompanionController, CompanionError, CompanionMode, DevSheetSnapshot,
    OriginInspectorItem,
};
use crate::storage::{dir_size_bytes, RecentAppEntry, RecentPairEntry};
use crate::uri::{classify_uri_scheme, format_open_deep_link, UriSchemeKind};

unsafe extern "C" fn noop_wire_done(
    _ctx: *mut c_void,
    _request_id: u64,
    _status: i32,
    _ptr: *const u8,
    _len: usize,
) {
}

fn delete_host_secure_secret(service: &str, account: &str) {
    if let Some(client) = DirectSecureStoreClient::for_surface(SurfaceToken::NULL) {
        let _ = client.delete(service, account);
        return;
    }
    let iid = InterfaceId(NV_MOD_SECURE_STORE_SERVICE_ID.0);
    let Some((ops, schema_hash, _keep_alive)) =
        DirectHostRegistry::global().acquire_by_interface_id(iid)
    else {
        return;
    };
    let mut w = ByteWriter::new();
    if w.put_str(service).is_err() || w.put_str(account).is_err() {
        return;
    }
    let req = w.into_bytes();
    // SAFETY: `_keep_alive` pins `ops` for this synchronous call; `done_ctx` is null and
    // `noop_wire_done` ignores all arguments safely.
    let _ = unsafe {
        DirectWireBridgeRegistry::global().invoke_with_call_id(
            0,
            iid,
            schema_hash,
            ops,
            SurfaceToken::NULL,
            METHOD_DELETE,
            &req,
            noop_wire_done,
            core::ptr::null_mut(),
        )
    };
}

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
            CompanionMode::Loading(url) => format_open_deep_link(url),
            CompanionMode::WasmGuest(g) => format_open_deep_link(&g.url),
            CompanionMode::PairSession(p) => p.uri.clone(),
            CompanionMode::ErrorRecovery(e) => e
                .target_url
                .as_deref()
                .map(|url| match classify_uri_scheme(url) {
                    UriSchemeKind::NvHome | UriSchemeKind::NvOpen | UriSchemeKind::NvPair => {
                        url.to_owned()
                    }
                    _ => format_open_deep_link(url),
                })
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
            let remaining = tel.fuel_remaining();
            let used = tel.fuel_used_last_call();
            (
                tel.log_records(),
                tel.memory_bytes(),
                tel.max_memory_bytes(),
                remaining,
                used,
                remaining.saturating_add(used),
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

    /// Returns whether at least one visited origin is recorded (zero-allocation, zero disk I/O).
    #[must_use]
    pub fn has_known_origins(&self) -> bool {
        self.store.has_known_origins()
    }

    /// Non-blocking UI snapshot of all visited origins. Reads permissions, tracked secrets, and
    /// cached disk footprints from memory with zero filesystem walks on the calling thread;
    /// triggers an asynchronous background `dir_size_bytes()` refresh when any origin's footprint
    /// is not yet cached, bumping `state_revision` and firing `wake_callback` on completion.
    #[must_use]
    pub fn list_origins_cached(self: &Arc<Self>) -> Vec<OriginInspectorItem> {
        let records = self.store.known_origins();
        let mut missing_sizes = false;
        let has_disk_root = self.permissions.data_root().is_some();
        let cache = self
            .inspector_storage_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let items: Vec<OriginInspectorItem> = records
            .into_iter()
            .map(|rec| {
                let origin_id = OriginId::from_canonical_origin(&rec.canonical_origin);
                let storage_bytes = match cache.get(origin_id.as_hex()).copied() {
                    Some(bytes) => bytes,
                    None => {
                        if has_disk_root {
                            missing_sizes = true;
                        }
                        0
                    }
                };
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
            .collect();
        drop(cache);
        if missing_sizes {
            self.refresh_origin_storage_sizes_async();
        }
        items
    }

    /// Spawns a coalesced background directory-size refresh for all known origins, updating
    /// `inspector_storage_cache` and waking UI subscribers when complete.
    pub fn refresh_origin_storage_sizes_async(self: &Arc<Self>) {
        if self.permissions.data_root().is_none() {
            return;
        }
        if self
            .inspector_refresh_in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let this = Arc::clone(self);
        if thread::Builder::new()
            .name("nv-inspector-scan".into())
            .spawn(move || {
                let records = this.store.known_origins();
                let mut computed = Vec::with_capacity(records.len());
                for rec in &records {
                    let origin_id = OriginId::from_canonical_origin(&rec.canonical_origin);
                    let bytes = this
                        .permissions
                        .origin_storage_dir(&origin_id)
                        .map_or(0, |p| dir_size_bytes(&p))
                        .saturating_add(
                            this.permissions
                                .origin_tmp_dir(&origin_id)
                                .map_or(0, |p| dir_size_bytes(&p)),
                        );
                    computed.push((origin_id.as_hex().to_owned(), bytes));
                }
                let still_known: std::collections::BTreeSet<String> = this
                    .store
                    .known_origins()
                    .into_iter()
                    .map(|r| OriginId::from_canonical_origin(&r.canonical_origin).as_hex().to_owned())
                    .collect();
                let mut changed = false;
                {
                    let mut cache = this
                        .inspector_storage_cache
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    for (hex, bytes) in computed {
                        if still_known.contains(&hex) && cache.insert(hex, bytes) != Some(bytes) {
                            changed = true;
                        }
                    }
                }
                this.inspector_refresh_in_flight
                    .store(false, Ordering::Release);
                if changed {
                    this.bump_revision();
                    fire_wake(&this.wake_callback);
                }
            })
            .is_err()
        {
            self.inspector_refresh_in_flight
                .store(false, Ordering::Release);
        }
    }

    /// Lists all visited origins with cached `.wasm` size, fresh disk footprint, tracked secure
    /// keys, and per-capability permission decisions.
    #[must_use]
    pub fn list_origins(&self) -> Vec<OriginInspectorItem> {
        let records = self.store.known_origins();
        let mut cache = self
            .inspector_storage_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        records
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
                cache.insert(origin_id.as_hex().to_owned(), storage_bytes);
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

    /// Clears all permissions, tracked secure keys (including host secure-store deletion),
    /// cached `.wasm` and manifest entries, per-origin storage/tmp directories, and inspector
    /// history for `origin`. If `origin` is currently running on the primary surface, detaches it
    /// back to the Launcher first and propagates any teardown error before touching storage.
    pub fn clear_origin_data(
        self: &Arc<Self>,
        origin: &OriginId,
    ) -> Result<ClearOriginReport, CompanionError> {
        let is_active_origin = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            matches!(&inner.mode, CompanionMode::WasmGuest(g) if &g.origin_id == origin)
        };
        if is_active_origin {
            self.go_home()?;
        }
        let deleter = |service: &str, account: &str| {
            delete_host_secure_secret(service, account);
        };
        let report = self.permissions.clear_origin_data(origin, Some(&deleter));
        let _ = self.loader.cache().evict_origin(origin);
        self.store.remove_origin(origin.as_hex());
        self.inspector_storage_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(origin.as_hex());
        self.bump_revision();
        Ok(report)
    }

    /// Non-blocking UI-thread variant of [`Self::clear_origin_data`]. Synchronously detaches the
    /// active guest if it matches `origin` and optimistically removes `origin` from in-memory
    /// permissions, recents, and inspector caches, then offloads Keychain secret deletion,
    /// `remove_dir_all`, and disk cache eviction to a background thread.
    pub fn clear_origin_data_async(
        self: &Arc<Self>,
        origin: &OriginId,
    ) -> Result<(), CompanionError> {
        let is_active_origin = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            matches!(&inner.mode, CompanionMode::WasmGuest(g) if &g.origin_id == origin)
        };
        if is_active_origin {
            self.go_home()?;
        }
        let (_cleared, keys) = self.permissions.take_origin_for_clear(origin);
        self.store.remove_origin(origin.as_hex());
        self.inspector_storage_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(origin.as_hex());
        self.bump_revision();

        let this = Arc::clone(self);
        let origin_owned = origin.clone();
        let keys_arc = Arc::new(keys);
        let keys_for_bg = Arc::clone(&keys_arc);
        if thread::Builder::new()
            .name("nv-origin-clear".into())
            .spawn(move || {
                for (svc, acct) in keys_for_bg.iter() {
                    delete_host_secure_secret(svc, acct);
                }
                let _ = this.permissions.remove_origin_dirs(&origin_owned);
                let _ = this.loader.cache().evict_origin(&origin_owned);
                this.bump_revision();
                fire_wake(&this.wake_callback);
            })
            .is_err()
        {
            for (svc, acct) in keys_arc.iter() {
                delete_host_secure_secret(svc, acct);
            }
            let _ = self.permissions.remove_origin_dirs(origin);
            let _ = self.loader.cache().evict_origin(origin);
            self.bump_revision();
        }
        Ok(())
    }
}
