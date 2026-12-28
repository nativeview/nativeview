//! Headless in-memory location provider and RAII watch guard for deterministic tests and
//! hosts without location hardware.

use crate::geo::{
    GeofenceEvaluator, passes_distance_filter, validate_geofence, validate_lat_lon,
    validate_watch_config,
};
use crate::spec::{
    Accuracy, AuthorizationStatus, GeofenceRegion, GeofenceTransition, LocationAsyncBackend,
    LocationBackend, LocationFix, Placemark, WatchConfig,
};
use nativeview_abi::NvModStatus;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

type Done<T> = Box<dyn FnOnce(Result<T, NvModStatus>) + Send>;
type PositionListener = Arc<dyn Fn(u32, &LocationFix) + Send + Sync>;
type AuthListener = Arc<dyn Fn(AuthorizationStatus) + Send + Sync>;
type GeofenceListener = Arc<dyn Fn(&str, GeofenceTransition, &LocationFix) + Send + Sync>;

struct WatchEntry {
    config: WatchConfig,
    last_fix: Option<LocationFix>,
}

struct State {
    supported: bool,
    status: AuthorizationStatus,
    latest_fix: Option<LocationFix>,
    watches: HashMap<u32, WatchEntry>,
    geofences: GeofenceEvaluator,
    placemarks: Vec<((i64, i64), Placemark)>,
    pending_auth: Vec<(u64, bool, Done<AuthorizationStatus>)>,
    pending_fixes: Vec<(u64, Done<LocationFix>)>,
    position_listeners: Vec<PositionListener>,
    auth_listeners: Vec<AuthListener>,
    geofence_listeners: Vec<GeofenceListener>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            supported: true,
            status: AuthorizationStatus::NotDetermined,
            latest_fix: None,
            watches: HashMap::new(),
            geofences: GeofenceEvaluator::default(),
            placemarks: Vec::new(),
            pending_auth: Vec::new(),
            pending_fixes: Vec::new(),
            position_listeners: Vec::new(),
            auth_listeners: Vec::new(),
            geofence_listeners: Vec::new(),
        }
    }
}

/// Deterministic in-memory location backend supporting multi-watch distance filtering,
/// circular geofencing, authorization prompts, reverse geocoding, and unsupported hardware simulation.
pub struct MemoryLocation {
    state: Mutex<State>,
    next_watch_id: AtomicU32,
    next_request_id: AtomicU64,
}

impl Default for MemoryLocation {
    fn default() -> Self {
        Self {
            state: Mutex::new(State::default()),
            next_watch_id: AtomicU32::new(1),
            next_request_id: AtomicU64::new(1),
        }
    }
}

impl MemoryLocation {
    /// Create a provider representing a host without location hardware (`Unsupported`).
    #[must_use]
    pub fn unsupported() -> Self {
        let provider = Self::default();
        {
            let mut state = provider.lock();
            state.supported = false;
            state.status = AuthorizationStatus::Unsupported;
        }
        provider
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Number of currently active location watches.
    #[must_use]
    pub fn active_watch_count(&self) -> usize {
        self.lock().watches.len()
    }

    /// Number of registered circular geofences.
    #[must_use]
    pub fn geofence_count(&self) -> usize {
        self.lock().geofences.len()
    }

    /// Register a listener invoked whenever an active watch delivers a fix.
    pub fn on_position(&self, listener: impl Fn(u32, &LocationFix) + Send + Sync + 'static) {
        self.lock().position_listeners.push(Arc::new(listener));
    }

    /// Register a listener invoked whenever authorization status changes.
    pub fn on_authorization_changed(&self, listener: impl Fn(AuthorizationStatus) + Send + Sync + 'static) {
        self.lock().auth_listeners.push(Arc::new(listener));
    }

    /// Register a listener invoked whenever a circular geofence boundary transition occurs.
    pub fn on_geofence(
        &self,
        listener: impl Fn(&str, GeofenceTransition, &LocationFix) + Send + Sync + 'static,
    ) {
        self.lock().geofence_listeners.push(Arc::new(listener));
    }

    /// Seed a reverse-geocode placemark keyed by `(lat * 1e4, lon * 1e4)` micro-grid bucket.
    pub fn set_placemark(&self, latitude: f64, longitude: f64, placemark: Placemark) {
        let key = geocode_key(latitude, longitude);
        let mut state = self.lock();
        if let Some(existing) = state.placemarks.iter_mut().find(|(k, _)| *k == key) {
            existing.1 = placemark;
        } else {
            state.placemarks.push((key, placemark));
        }
    }

    /// Set the current authorization state, completing pending authorization requests and
    /// notifying listeners if the state changed.
    pub fn set_authorization(&self, next: AuthorizationStatus) {
        let (changed, auth_listeners, pending) = {
            let mut state = self.lock();
            let changed = state.status != next;
            state.status = next;
            let listeners = if changed {
                state.auth_listeners.clone()
            } else {
                Vec::new()
            };
            let pending = std::mem::take(&mut state.pending_auth);
            (changed, listeners, pending)
        };
        if changed {
            for listener in auth_listeners {
                listener(next);
            }
        }
        for (_, _, done) in pending {
            done(Ok(next));
        }
    }

    /// Deliver a simulated OS position fix to pending one-shot requests, distance-filtered
    /// watches, and registered circular geofences.
    pub fn push_fix(&self, fix: LocationFix) -> Result<(), NvModStatus> {
        validate_lat_lon(fix.latitude, fix.longitude)?;
        let (pending_fixes, watch_deliveries, pos_listeners, fence_events, fence_listeners) = {
            let mut state = self.lock();
            state.latest_fix = Some(fix);
            let pending_fixes = std::mem::take(&mut state.pending_fixes);
            let mut watch_ids: Vec<u32> = Vec::new();
            for (&watch_id, entry) in &mut state.watches {
                if passes_distance_filter(
                    entry.last_fix.as_ref(),
                    &fix,
                    entry.config.distance_filter_m,
                ) {
                    entry.last_fix = Some(fix);
                    watch_ids.push(watch_id);
                }
            }
            watch_ids.sort_unstable();
            let fence_events = state.geofences.evaluate(&fix);
            let pos_listeners = if watch_ids.is_empty() {
                Vec::new()
            } else {
                state.position_listeners.clone()
            };
            let fence_listeners = if fence_events.is_empty() {
                Vec::new()
            } else {
                state.geofence_listeners.clone()
            };
            (
                pending_fixes,
                watch_ids,
                pos_listeners,
                fence_events,
                fence_listeners,
            )
        };
        for (_, done) in pending_fixes {
            done(Ok(fix));
        }
        for watch_id in watch_deliveries {
            for listener in &pos_listeners {
                listener(watch_id, &fix);
            }
        }
        for (id, transition) in fence_events {
            for listener in &fence_listeners {
                listener(&id, transition, &fix);
            }
        }
        Ok(())
    }

    /// Start a watch and return an RAII guard that stops it automatically when dropped.
    pub fn watch(self: &Arc<Self>, config: WatchConfig) -> Result<LocationWatchGuard, NvModStatus> {
        let watch_id = WatchId(self.start_watch(config)?);
        let backend: Arc<dyn LocationBackend> = Arc::<MemoryLocation>::clone(self);
        Ok(LocationWatchGuard { backend, watch_id })
    }
}

fn geocode_key(lat: f64, lon: f64) -> (i64, i64) {
    ((lat * 10_000.0).round() as i64, (lon * 10_000.0).round() as i64)
}

impl LocationBackend for MemoryLocation {
    fn authorization_status(&self) -> Result<AuthorizationStatus, NvModStatus> {
        Ok(self.lock().status)
    }

    fn start_watch(&self, config: WatchConfig) -> Result<u32, NvModStatus> {
        validate_watch_config(&config)?;
        let mut state = self.lock();
        if !state.supported {
            return Err(NvModStatus::Unsupported);
        }
        if !matches!(
            state.status,
            AuthorizationStatus::Granted | AuthorizationStatus::Limited
        ) {
            return Err(NvModStatus::PermissionDenied);
        }
        let id = self.next_watch_id.fetch_add(1, Ordering::Relaxed).max(1);
        state.watches.insert(
            id,
            WatchEntry {
                config,
                last_fix: None,
            },
        );
        Ok(id)
    }

    fn stop_watch(&self, watch_id: u32) -> Result<(), NvModStatus> {
        if watch_id == 0 {
            return Err(NvModStatus::InvalidArg);
        }
        let mut state = self.lock();
        if state.watches.remove(&watch_id).is_none() {
            return Err(NvModStatus::NotFound);
        }
        Ok(())
    }

    fn add_geofence(&self, region: GeofenceRegion) -> Result<(), NvModStatus> {
        validate_geofence(&region)?;
        let mut state = self.lock();
        if !state.supported {
            return Err(NvModStatus::Unsupported);
        }
        state.geofences.add(region)
    }

    fn remove_geofence(&self, id: &str) -> Result<(), NvModStatus> {
        if id.trim().is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let mut state = self.lock();
        if !state.geofences.remove(id) {
            return Err(NvModStatus::NotFound);
        }
        Ok(())
    }
}

impl LocationAsyncBackend for MemoryLocation {
    fn request_authorization(
        &self,
        always: bool,
        done: Done<AuthorizationStatus>,
    ) -> Option<u64> {
        let mut state = self.lock();
        if !state.supported {
            drop(state);
            done(Ok(AuthorizationStatus::Unsupported));
            return None;
        }
        if matches!(
            state.status,
            AuthorizationStatus::NotDetermined | AuthorizationStatus::Denied
        ) || (always && state.status == AuthorizationStatus::Limited)
        {
            let id = self.next_request_id.fetch_add(1, Ordering::Relaxed).max(1);
            state.pending_auth.push((id, always, done));
            return Some(id);
        }
        let status = state.status;
        drop(state);
        done(Ok(status));
        None
    }

    fn current_position(
        &self,
        _accuracy: Accuracy,
        _timeout_ms: u32,
        done: Done<LocationFix>,
    ) -> Option<u64> {
        let mut state = self.lock();
        if !state.supported {
            drop(state);
            done(Err(NvModStatus::Unsupported));
            return None;
        }
        if !matches!(
            state.status,
            AuthorizationStatus::Granted | AuthorizationStatus::Limited
        ) {
            drop(state);
            done(Err(NvModStatus::PermissionDenied));
            return None;
        }
        if let Some(fix) = state.latest_fix {
            drop(state);
            done(Ok(fix));
            return None;
        }
        let id = self.next_request_id.fetch_add(1, Ordering::Relaxed).max(1);
        state.pending_fixes.push((id, done));
        Some(id)
    }

    fn reverse_geocode(
        &self,
        latitude: f64,
        longitude: f64,
        done: Done<Placemark>,
    ) -> Option<u64> {
        if let Err(err) = validate_lat_lon(latitude, longitude) {
            done(Err(err));
            return None;
        }
        let state = self.lock();
        if !state.supported {
            drop(state);
            done(Err(NvModStatus::Unsupported));
            return None;
        }
        let key = geocode_key(latitude, longitude);
        let found = state
            .placemarks
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, p)| p.clone());
        drop(state);
        match found {
            Some(placemark) => done(Ok(placemark)),
            None => done(Err(NvModStatus::NotFound)),
        }
        None
    }

    fn cancel(&self, request_id: u64) {
        let mut state = self.lock();
        state.pending_auth.retain(|(id, _, _)| *id != request_id);
        state.pending_fixes.retain(|(id, _)| *id != request_id);
    }
}

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct WatchId(u32);

/// RAII handle that automatically stops its location watch on drop to release OS location hardware.
#[must_use]
pub struct LocationWatchGuard {
    backend: Arc<dyn LocationBackend>,
    watch_id: WatchId,
}

impl LocationWatchGuard {
    /// Wrap an active `watch_id` owned by `backend`.
    pub fn new(backend: Arc<dyn LocationBackend>, watch_id: u32) -> Self {
        Self { backend, watch_id: WatchId(watch_id) }
    }

    /// Underlying non-zero watch identifier.
    #[must_use]
    pub const fn watch_id(&self) -> u32 {
        self.watch_id.0
    }
}

impl Drop for LocationWatchGuard {
    fn drop(&mut self) {
        let _ = self.backend.stop_watch(self.watch_id.0);
    }
}
