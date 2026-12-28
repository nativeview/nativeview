//! Headless in-memory sensor hub and RAII subscription guard that unsubscribes on drop.

use crate::interval::{effective_interval_ms, normalize_interval_ms};
use crate::spec::{
    AttitudeSample, PedometerSample, SensorAvailability, SensorCapabilities, SensorKind,
    SensorsAsyncBackend, SensorsBackend, Vec3Sample,
};
use nativeview_abi::NvModStatus;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

type Done<T> = Box<dyn FnOnce(Result<T, NvModStatus>) + Send>;
type Vec3Listener = Arc<dyn Fn(u32, SensorKind, &Vec3Sample) + Send + Sync>;
type AttitudeListener = Arc<dyn Fn(u32, &AttitudeSample) + Send + Sync>;
type PedometerListener = Arc<dyn Fn(u32, &PedometerSample) + Send + Sync>;

struct SubEntry {
    kind: SensorKind,
    interval_ms: u32,
}

struct State {
    capabilities: SensorCapabilities,
    availability: [SensorAvailability; SensorKind::COUNT],
    subs: HashMap<u32, SubEntry>,
    pending_perms: Vec<(u64, SensorKind, Done<SensorAvailability>)>,
    vec3_listeners: Vec<Vec3Listener>,
    attitude_listeners: Vec<AttitudeListener>,
    pedometer_listeners: Vec<PedometerListener>,
}

impl State {
    fn with_caps(capabilities: SensorCapabilities) -> Self {
        let mut availability = [SensorAvailability::Unsupported; SensorKind::COUNT];
        if capabilities.accelerometer {
            availability[SensorKind::Accelerometer as usize] = SensorAvailability::Available;
        }
        if capabilities.gyroscope {
            availability[SensorKind::Gyroscope as usize] = SensorAvailability::Available;
        }
        if capabilities.magnetometer {
            availability[SensorKind::Magnetometer as usize] = SensorAvailability::Available;
        }
        if capabilities.attitude {
            availability[SensorKind::Attitude as usize] = SensorAvailability::Available;
        }
        if capabilities.pedometer {
            availability[SensorKind::Pedometer as usize] = SensorAvailability::Available;
        }
        Self {
            capabilities,
            availability,
            subs: HashMap::new(),
            pending_perms: Vec::new(),
            vec3_listeners: Vec::new(),
            attitude_listeners: Vec::new(),
            pedometer_listeners: Vec::new(),
        }
    }
}

/// Deterministic in-memory sensor provider for tests and desktop hosts without IMU hardware.
pub struct MemorySensors {
    state: Mutex<State>,
    next_sub_id: AtomicU32,
    next_req_id: AtomicU64,
}

impl Default for MemorySensors {
    fn default() -> Self {
        Self::with_capabilities(SensorCapabilities {
            accelerometer: true,
            gyroscope: true,
            magnetometer: true,
            attitude: true,
            pedometer: true,
            ..Default::default()
        })
    }
}

impl MemorySensors {
    /// Construct a provider exposing only the given hardware capabilities.
    #[must_use]
    pub fn with_capabilities(capabilities: SensorCapabilities) -> Self {
        Self {
            state: Mutex::new(State::with_caps(capabilities)),
            next_sub_id: AtomicU32::new(1),
            next_req_id: AtomicU64::new(1),
        }
    }

    /// Construct a provider representing a desktop host without IMU or pedometer hardware.
    #[must_use]
    pub fn unsupported() -> Self {
        Self::with_capabilities(SensorCapabilities::default())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Override the permission/availability state for a sensor kind and resolve waiting prompts.
    pub fn set_availability(&self, kind: SensorKind, next: SensorAvailability) {
        let pending: Vec<Done<SensorAvailability>> = {
            let mut state = self.lock();
            state.availability[kind as usize] = next;
            let mut resolved = Vec::new();
            let mut remaining = Vec::new();
            for (id, k, done) in std::mem::take(&mut state.pending_perms) {
                if k == kind {
                    resolved.push(done);
                } else {
                    remaining.push((id, k, done));
                }
            }
            state.pending_perms = remaining;
            resolved
        };
        for done in pending {
            done(Ok(next));
        }
    }

    /// Count of active subscriptions for `kind` (0 means hardware is powered down).
    #[must_use]
    pub fn active_count(&self, kind: SensorKind) -> usize {
        self.lock()
            .subs
            .values()
            .filter(|s| s.kind == kind)
            .count()
    }

    /// Effective hardware sampling interval for `kind` across all active subscribers.
    #[must_use]
    pub fn active_interval_ms(&self, kind: SensorKind) -> Option<u32> {
        let state = self.lock();
        effective_interval_ms(
            state
                .subs
                .values()
                .filter(|s| s.kind == kind)
                .map(|s| s.interval_ms),
        )
    }

    /// Subscribe to simulated 3-axis sample deliveries.
    pub fn on_vec3(&self, listener: impl Fn(u32, SensorKind, &Vec3Sample) + Send + Sync + 'static) {
        self.lock().vec3_listeners.push(Arc::new(listener));
    }

    /// Subscribe to simulated attitude quaternion deliveries.
    pub fn on_attitude(&self, listener: impl Fn(u32, &AttitudeSample) + Send + Sync + 'static) {
        self.lock().attitude_listeners.push(Arc::new(listener));
    }

    /// Subscribe to simulated pedometer deliveries.
    pub fn on_pedometer(&self, listener: impl Fn(u32, &PedometerSample) + Send + Sync + 'static) {
        self.lock().pedometer_listeners.push(Arc::new(listener));
    }

    /// Push a 3-axis sample to every active subscriber of `kind`.
    pub fn push_vec3(&self, kind: SensorKind, sample: Vec3Sample) {
        let (ids, listeners) = {
            let state = self.lock();
            let mut ids: Vec<u32> = state
                .subs
                .iter()
                .filter_map(|(&id, s)| (s.kind == kind).then_some(id))
                .collect();
            ids.sort_unstable();
            (ids, state.vec3_listeners.clone())
        };
        for id in ids {
            for listener in &listeners {
                listener(id, kind, &sample);
            }
        }
    }

    /// Push an attitude quaternion sample to every active attitude subscriber.
    pub fn push_attitude(&self, sample: AttitudeSample) {
        let (ids, listeners) = {
            let state = self.lock();
            let mut ids: Vec<u32> = state
                .subs
                .iter()
                .filter_map(|(&id, s)| (s.kind == SensorKind::Attitude).then_some(id))
                .collect();
            ids.sort_unstable();
            (ids, state.attitude_listeners.clone())
        };
        for id in ids {
            for listener in &listeners {
                listener(id, &sample);
            }
        }
    }

    /// Push a pedometer sample to every active pedometer subscriber.
    pub fn push_pedometer(&self, sample: PedometerSample) {
        let (ids, listeners) = {
            let state = self.lock();
            let mut ids: Vec<u32> = state
                .subs
                .iter()
                .filter_map(|(&id, s)| (s.kind == SensorKind::Pedometer).then_some(id))
                .collect();
            ids.sort_unstable();
            (ids, state.pedometer_listeners.clone())
        };
        for id in ids {
            for listener in &listeners {
                listener(id, &sample);
            }
        }
    }

    /// Start a sensor stream and return an RAII guard that automatically unsubscribes on drop.
    pub fn subscribe_guard(
        self: &Arc<Self>,
        kind: SensorKind,
        interval_ms: u32,
    ) -> Result<SensorSubscriptionGuard, NvModStatus> {
        let id = self.subscribe(kind, interval_ms)?;
        let backend: Arc<dyn SensorsBackend> = Arc::<MemorySensors>::clone(self);
        Ok(SensorSubscriptionGuard {
            backend,
            subscription_id: SubscriptionId(id),
        })
    }
}

impl SensorsBackend for MemorySensors {
    fn capabilities(&self) -> Result<SensorCapabilities, NvModStatus> {
        Ok(self.lock().capabilities)
    }

    fn availability(&self, kind: SensorKind) -> Result<SensorAvailability, NvModStatus> {
        Ok(self.lock().availability[kind as usize])
    }

    fn subscribe(&self, kind: SensorKind, interval_ms: u32) -> Result<u32, NvModStatus> {
        let norm = normalize_interval_ms(interval_ms)?;
        let mut state = self.lock();
        match state.availability[kind as usize] {
            SensorAvailability::Unsupported => return Err(NvModStatus::Unsupported),
            SensorAvailability::PermissionRequired | SensorAvailability::Denied => {
                return Err(NvModStatus::PermissionDenied);
            }
            SensorAvailability::Available => {}
        }
        let id = self.next_sub_id.fetch_add(1, Ordering::Relaxed).max(1);
        state.subs.insert(
            id,
            SubEntry {
                kind,
                interval_ms: norm,
            },
        );
        Ok(id)
    }

    fn set_interval(&self, subscription_id: u32, interval_ms: u32) -> Result<(), NvModStatus> {
        if subscription_id == 0 {
            return Err(NvModStatus::InvalidArg);
        }
        let norm = normalize_interval_ms(interval_ms)?;
        let mut state = self.lock();
        let Some(entry) = state.subs.get_mut(&subscription_id) else {
            return Err(NvModStatus::NotFound);
        };
        entry.interval_ms = norm;
        Ok(())
    }

    fn unsubscribe(&self, subscription_id: u32) -> Result<(), NvModStatus> {
        if subscription_id == 0 {
            return Err(NvModStatus::InvalidArg);
        }
        let mut state = self.lock();
        if state.subs.remove(&subscription_id).is_none() {
            return Err(NvModStatus::NotFound);
        }
        Ok(())
    }
}

impl SensorsAsyncBackend for MemorySensors {
    fn request_permission(
        &self,
        kind: SensorKind,
        done: Done<SensorAvailability>,
    ) -> Option<u64> {
        let mut state = self.lock();
        let current = state.availability[kind as usize];
        if current == SensorAvailability::PermissionRequired {
            let id = self.next_req_id.fetch_add(1, Ordering::Relaxed).max(1);
            state.pending_perms.push((id, kind, done));
            return Some(id);
        }
        drop(state);
        done(Ok(current));
        None
    }

    fn cancel(&self, request_id: u64) {
        self.lock()
            .pending_perms
            .retain(|(id, _, _)| *id != request_id);
    }
}

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SubscriptionId(u32);

/// RAII sensor subscription guard that unsubscribes automatically when dropped for OS power cleanup.
#[must_use]
pub struct SensorSubscriptionGuard {
    backend: Arc<dyn SensorsBackend>,
    subscription_id: SubscriptionId,
}

impl SensorSubscriptionGuard {
    pub fn new(backend: Arc<dyn SensorsBackend>, subscription_id: u32) -> Self {
        Self {
            backend,
            subscription_id: SubscriptionId(subscription_id),
        }
    }

    #[must_use]
    pub const fn subscription_id(&self) -> u32 {
        self.subscription_id.0
    }

    /// Change the sampling interval of this live subscription.
    pub fn set_interval(&self, interval_ms: u32) -> Result<(), NvModStatus> {
        self.backend.set_interval(self.subscription_id.0, interval_ms)
    }
}

impl Drop for SensorSubscriptionGuard {
    fn drop(&mut self) {
        let _ = self.backend.unsubscribe(self.subscription_id.0);
    }
}
