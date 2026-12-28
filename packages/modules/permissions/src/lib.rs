//! Runtime checks, coalesced prompts and changes to previously checked permissions.
pub mod spec;
pub use spec::*;

use nativeview_abi::NvModStatus;
use nativeview_host_services::{TypedEventBus, TypedEventSubscription};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

impl Permission {
    /// Corresponding key in the application manifest's permissions table.
    pub const fn manifest_key(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Microphone => "microphone",
            Self::Location => "location",
            Self::Notifications => "notifications",
            Self::Photos => "photos",
            Self::Contacts => "contacts",
            Self::Bluetooth => "bluetooth",
            Self::PhotosAdd => "photos_add",
            Self::LocationAlways => "location_always",
            Self::Calendars => "calendars",
            Self::Motion => "motion",
            Self::LocalNetwork => "local_network",
        }
    }

    pub fn from_manifest_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.manifest_key() == key)
    }
}

type Done<T> = Box<dyn FnOnce(Result<T, NvModStatus>) + Send>;

#[derive(Default)]
struct Slot {
    state: PermissionState,
    prompt: Option<u64>,
    waiters: Vec<(u64, Done<PermissionState>)>,
}

/// Headless prompt provider. A simulated OS response is associated with a prompt,
/// not an individual waiter, so withdrawing the first caller does not cancel others.
#[derive(Default)]
pub struct MemoryPermissions {
    slots: Mutex<[Slot; Permission::COUNT]>,
    changes: [TypedEventBus; Permission::COUNT],
    next: AtomicU64,
}

impl MemoryPermissions {
    fn lock(&self) -> std::sync::MutexGuard<'_, [Slot; Permission::COUNT]> {
        self.slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn current(&self, permission: Permission) -> PermissionState {
        self.lock()[permission as usize].state
    }

    pub fn pending(&self, permission: Permission) -> Option<u64> {
        self.lock()[permission as usize].prompt
    }

    /// Subscribe to this key, replaying its current value first.
    pub fn observe(
        &self,
        permission: Permission,
        listener: impl Fn(PermissionState) + Send + Sync + 'static,
    ) -> TypedEventSubscription {
        let bus = &self.changes[permission as usize];
        {
            // The first retained value is created before any subscriber exists.
            let slots = self.lock();
            if bus.retained::<PermissionState>().is_none() {
                bus.publish_retained_notify(slots[permission as usize].state);
            }
        }
        bus.subscribe(true, move |s: &PermissionState| listener(*s))
    }

    pub fn unobserve(&self, permission: Permission, id: TypedEventSubscription) -> bool {
        self.changes[permission as usize].unsubscribe(id)
    }

    /// Simulate an external change, including revocation in Settings.
    pub fn set(&self, permission: Permission, state: PermissionState) {
        self.resolve(Some(permission), None, state);
    }

    /// Return false for a cancelled, stale or already completed prompt.
    pub fn answer(&self, prompt: u64, state: PermissionState) -> bool {
        self.resolve(None, Some(prompt), state)
    }

    fn resolve(
        &self,
        key: Option<Permission>,
        prompt: Option<u64>,
        state: PermissionState,
    ) -> bool {
        let mut slots = self.lock();
        let Some(permission) = key.or_else(|| {
            Permission::ALL
                .into_iter()
                .find(|p| slots[*p as usize].prompt == prompt)
        }) else {
            return false;
        };
        let slot = &mut slots[permission as usize];
        let changed = slot.state != state;
        slot.state = state;
        slot.prompt = None;
        let waiters = std::mem::take(&mut slot.waiters);
        drop(slots);
        if changed {
            self.changes[permission as usize].publish_retained_notify(state);
        }
        for (_, done) in waiters {
            done(Ok(state));
        }
        true
    }
}

impl PermissionsAsyncBackend for MemoryPermissions {
    fn check(&self, permission: Permission, done: Done<PermissionState>) -> Option<u64> {
        done(Ok(self.current(permission)));
        None
    }

    fn request(&self, permission: Permission, done: Done<PermissionState>) -> Option<u64> {
        let mut slots = self.lock();
        let slot = &mut slots[permission as usize];
        if matches!(
            slot.state,
            PermissionState::NotDetermined | PermissionState::Denied
        ) {
            let id = self.next.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
            slot.prompt.get_or_insert(id);
            slot.waiters.push((id, done));
            return Some(id);
        }
        let state = slot.state;
        drop(slots);
        done(Ok(state));
        None
    }

    fn open_app_settings(&self, done: Done<bool>) -> Option<u64> {
        done(Ok(false));
        None
    }

    fn cancel(&self, id: u64) {
        let mut slots = self.lock();
        for slot in slots.iter_mut() {
            if let Some(i) = slot.waiters.iter().position(|(key, _)| *key == id) {
                let cancelled = slot.waiters.remove(i);
                if slot.waiters.is_empty() {
                    slot.prompt = None;
                }
                drop(slots);
                drop(cancelled);
                return;
            }
        }
    }
}
