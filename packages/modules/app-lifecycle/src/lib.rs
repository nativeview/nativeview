//! Process-level app lifecycle hooks: reactive foreground/background visibility, `pagehide` /
//! `pageshow` bfcache transitions, RAII `beforeunload` unsaved-work guards, and OS background task
//! scheduling (`BGTaskScheduler` on Apple, `WorkManager` on Android).

pub mod contract;
mod memory;
pub mod spec;

pub use contract::{
    validate_background_task_request, validate_task_id, validate_unload_reason,
    AppLifecycleRules, MAX_SCHEDULE_SECS, MAX_TASK_ID_BYTES, MAX_UNLOAD_REASON_BYTES,
    MIN_PERIODIC_INTERVAL_SECS,
};
pub use memory::{
    BackgroundTaskObservation, MemoryAppLifecycle, PageTransitionObservation, StateObservation,
};
pub use spec::*;

use std::sync::Arc;

use nativeview_abi::NvModStatus;

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct UnloadGuardId(u64);

/// RAII handle for a registered unsaved-work unload guard.
///
/// Unregisters the guard automatically when dropped (or immediately via [`Self::release`]),
/// ensuring zero leaked `beforeunload` listeners and preserving browser bfcache eligibility as
/// soon as unsaved work is cleared.
#[must_use = "dropping UnloadGuard immediately unregisters the unload guard"]
pub struct UnloadGuard {
    backend: Option<Arc<dyn AppLifecycleBackend>>,
    guard_id: UnloadGuardId,
}

impl UnloadGuard {
    /// Registers a new unsaved-work unload guard on `backend`.
    pub fn register(
        backend: Arc<dyn AppLifecycleBackend>,
        reason: impl AsRef<str>,
    ) -> Result<Self, NvModStatus> {
        let guard_id = UnloadGuardId(backend.register_unload_guard(reason.as_ref())?);
        Ok(Self {
            backend: Some(backend),
            guard_id,
        })
    }

    /// Returns the non-zero host guard identifier.
    #[must_use]
    #[inline]
    pub const fn id(&self) -> u64 {
        self.guard_id.0
    }

    /// Returns `true` if this guard is still active (not yet released).
    #[must_use]
    #[inline]
    pub const fn is_active(&self) -> bool {
        self.backend.is_some()
    }

    /// Explicitly unregisters this guard and reports whether it was still active on the host.
    pub fn release(mut self) -> Result<bool, NvModStatus> {
        let Some(backend) = self.backend.take() else {
            return Ok(false);
        };
        backend.unregister_unload_guard(self.guard_id.0)
    }
}

impl Drop for UnloadGuard {
    fn drop(&mut self) {
        if let Some(backend) = self.backend.take() {
            let _ = backend.unregister_unload_guard(self.guard_id.0);
        }
    }
}

/// RAII unload guard bound directly to a [`DirectAppLifecycleClient`] (zero trait-object
/// allocation).
#[must_use = "dropping DirectUnloadGuard immediately unregisters the unload guard"]
pub struct DirectUnloadGuard<'a> {
    client: Option<&'a DirectAppLifecycleClient>,
    guard_id: UnloadGuardId,
}

impl<'a> DirectUnloadGuard<'a> {
    /// Registers a scoped unload guard through `client`.
    pub fn register(
        client: &'a DirectAppLifecycleClient,
        reason: impl AsRef<str>,
    ) -> Result<Self, NvModStatus> {
        let guard_id = UnloadGuardId(client.register_unload_guard(reason.as_ref())?);
        Ok(Self {
            client: Some(client),
            guard_id,
        })
    }

    /// Returns the non-zero host guard identifier.
    #[must_use]
    #[inline]
    pub const fn id(&self) -> u64 {
        self.guard_id.0
    }

    /// Explicitly unregisters this guard before scope exit.
    pub fn release(mut self) -> Result<bool, NvModStatus> {
        let Some(client) = self.client.take() else {
            return Ok(false);
        };
        client.unregister_unload_guard(self.guard_id.0)
    }
}

impl Drop for DirectUnloadGuard<'_> {
    fn drop(&mut self) {
        if let Some(client) = self.client.take() {
            let _ = client.unregister_unload_guard(self.guard_id.0);
        }
    }
}

impl BackgroundTaskRequest {
    /// Creates a one-shot [`BackgroundTaskKind::AppRefresh`] request.
    #[must_use]
    pub fn app_refresh(task_id: impl Into<String>, earliest_begin_delay_secs: u32) -> Self {
        Self {
            task_id: task_id.into(),
            kind: BackgroundTaskKind::AppRefresh,
            earliest_begin_delay_secs,
            periodic_interval_secs: 0,
            requires_network: false,
            requires_charging: false,
        }
    }

    /// Creates a one-shot [`BackgroundTaskKind::Processing`] request.
    #[must_use]
    pub fn processing(task_id: impl Into<String>, earliest_begin_delay_secs: u32) -> Self {
        Self {
            task_id: task_id.into(),
            kind: BackgroundTaskKind::Processing,
            earliest_begin_delay_secs,
            periodic_interval_secs: 0,
            requires_network: false,
            requires_charging: false,
        }
    }

    /// Sets a periodic repeat interval in seconds (must be `0` or `>= 900`).
    #[must_use]
    #[inline]
    pub const fn with_periodic_interval_secs(mut self, secs: u32) -> Self {
        self.periodic_interval_secs = secs;
        self
    }

    /// Sets whether network connectivity is required before execution.
    #[must_use]
    #[inline]
    pub const fn with_requires_network(mut self, required: bool) -> Self {
        self.requires_network = required;
        self
    }

    /// Sets whether external power / charging is required before execution.
    #[must_use]
    #[inline]
    pub const fn with_requires_charging(mut self, required: bool) -> Self {
        self.requires_charging = required;
        self
    }
}
