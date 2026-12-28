//! Headless, deterministic [`MemoryAppLifecycle`] backend for testing and non-OS runtimes.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use nativeview_abi::NvModStatus;

use crate::contract::{
    validate_background_task_request, validate_task_id, validate_unload_reason,
};
use crate::spec::{
    AppLifecycleBackend, AppState, BackgroundTaskEvent, BackgroundTaskOutcome,
    BackgroundTaskRequest, LifecycleCapabilities, LifecycleSnapshot, PageTransitionEvent,
    PageTransitionKind, VisibilityState,
};

type StateListener = Arc<dyn Fn(&LifecycleSnapshot) + Send + Sync>;
type PageListener = Arc<dyn Fn(&PageTransitionEvent) + Send + Sync>;
type TaskListener = Arc<dyn Fn(&BackgroundTaskEvent) + Send + Sync>;

struct Inner {
    capabilities: LifecycleCapabilities,
    snapshot: LifecycleSnapshot,
    next_guard_id: u64,
    guards: BTreeMap<u64, String>,
    scheduled: BTreeMap<String, BackgroundTaskRequest>,
    next_execution_id: u64,
    active_executions: BTreeMap<u64, (String, crate::spec::BackgroundTaskKind)>,
    completed: Vec<(u64, String, BackgroundTaskOutcome)>,
    state_listeners: Arc<Vec<StateListener>>,
    page_listeners: Arc<Vec<PageListener>>,
    task_listeners: Arc<Vec<TaskListener>>,
    queued_states: VecDeque<LifecycleSnapshot>,
    dispatching_state: bool,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            capabilities: LifecycleCapabilities {
                supports_visibility: true,
                supports_page_transition: true,
                supports_before_unload: true,
                supports_background_tasks: true,
                supports_bfcache: true,
                reserved0: 0,
                reserved1: 0,
                reserved2: 0,
            },
            snapshot: LifecycleSnapshot {
                state: AppState::Active,
                visibility: VisibilityState::Visible,
                persisted: false,
                has_unload_guard: false,
                active_guard_count: 0,
            },
            next_guard_id: 1,
            guards: BTreeMap::new(),
            scheduled: BTreeMap::new(),
            next_execution_id: 1,
            active_executions: BTreeMap::new(),
            completed: Vec::new(),
            state_listeners: Arc::new(Vec::new()),
            page_listeners: Arc::new(Vec::new()),
            task_listeners: Arc::new(Vec::new()),
            queued_states: VecDeque::new(),
            dispatching_state: false,
        }
    }
}

/// Deterministic in-memory lifecycle host supporting re-entrant observers, RAII unload guards,
/// bfcache page transitions, and simulated OS background task execution/expiration.
#[derive(Default)]
pub struct MemoryAppLifecycle {
    inner: Mutex<Inner>,
}

impl MemoryAppLifecycle {
    /// Creates a new headless lifecycle host starting in [`AppState::Active`] /
    /// [`VisibilityState::Visible`] with all capabilities enabled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a headless lifecycle host with custom [`LifecycleCapabilities`] (for example to test
    /// desktop/Web capability-reported background-task no-ops).
    #[must_use]
    pub fn with_capabilities(capabilities: LifecycleCapabilities) -> Self {
        Self {
            inner: Mutex::new(Inner {
                capabilities,
                ..Default::default()
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Subscribes to retained [`LifecycleSnapshot`] updates. Delivers the current snapshot
    /// immediately and unsubscribes automatically when the returned [`StateObservation`] drops.
    pub fn subscribe_state(
        &self,
        listener: impl Fn(&LifecycleSnapshot) + Send + Sync + 'static,
    ) -> StateObservation<'_> {
        let listener: StateListener = Arc::new(listener);
        let mut guard = self.lock();
        Arc::make_mut(&mut guard.state_listeners).push(listener.clone());
        let current = guard.snapshot;
        drop(guard);
        let obs = StateObservation {
            owner: self,
            listener,
        };
        (obs.listener)(&current);
        obs
    }

    /// Subscribes to `pagehide`/`pageshow` transitions until the returned guard drops.
    pub fn subscribe_page_transition(
        &self,
        listener: impl Fn(&PageTransitionEvent) + Send + Sync + 'static,
    ) -> PageTransitionObservation<'_> {
        let listener: PageListener = Arc::new(listener);
        let mut guard = self.lock();
        Arc::make_mut(&mut guard.page_listeners).push(listener.clone());
        drop(guard);
        PageTransitionObservation {
            owner: self,
            listener,
        }
    }

    /// Subscribes to OS background task launch and expiration notifications.
    pub fn subscribe_background_task(
        &self,
        listener: impl Fn(&BackgroundTaskEvent) + Send + Sync + 'static,
    ) -> BackgroundTaskObservation<'_> {
        let listener: TaskListener = Arc::new(listener);
        let mut guard = self.lock();
        Arc::make_mut(&mut guard.task_listeners).push(listener.clone());
        drop(guard);
        BackgroundTaskObservation {
            owner: self,
            listener,
        }
    }

    fn publish_snapshot(&self, next: LifecycleSnapshot) {
        let mut inner = self.lock();
        let latest = inner.queued_states.back().copied().unwrap_or(inner.snapshot);
        if latest == next {
            return;
        }
        if inner.dispatching_state {
            inner.queued_states.push_back(next);
            return;
        }
        inner.dispatching_state = true;
        inner.snapshot = next;
        loop {
            let current = inner.snapshot;
            let listeners = inner.state_listeners.clone();
            drop(inner);
            for listener in listeners.iter() {
                listener(&current);
            }
            inner = self.lock();
            let Some(queued) = inner.queued_states.pop_front() else {
                inner.dispatching_state = false;
                break;
            };
            inner.snapshot = queued;
        }
    }

    /// Transitions the foreground/background state and visibility, notifying retained observers.
    /// Deduplicates repeated identical snapshots and allocates nothing after registration.
    pub fn set_state(&self, state: AppState, visibility: VisibilityState) {
        let next = {
            let inner = self.lock();
            let base = inner.queued_states.back().copied().unwrap_or(inner.snapshot);
            LifecycleSnapshot {
                state,
                visibility,
                ..base
            }
        };
        self.publish_snapshot(next);
    }

    /// Simulates a `pagehide` transition with the given bfcache `persisted` flag.
    pub fn emit_page_hide(&self, persisted: bool) {
        let ev = PageTransitionEvent {
            kind: PageTransitionKind::PageHide,
            persisted,
            reserved0: 0,
            reserved1: 0,
        };
        let (listeners, next_snap) = {
            let inner = self.lock();
            let base = inner.queued_states.back().copied().unwrap_or(inner.snapshot);
            let next = LifecycleSnapshot {
                state: if persisted {
                    AppState::Suspended
                } else {
                    AppState::Detached
                },
                visibility: VisibilityState::Hidden,
                persisted,
                ..base
            };
            (inner.page_listeners.clone(), next)
        };
        for listener in listeners.iter() {
            listener(&ev);
        }
        self.publish_snapshot(next_snap);
    }

    /// Simulates a `pageshow` transition with the given bfcache `persisted` flag.
    pub fn emit_page_show(&self, persisted: bool) {
        let ev = PageTransitionEvent {
            kind: PageTransitionKind::PageShow,
            persisted,
            reserved0: 0,
            reserved1: 0,
        };
        let (listeners, next_snap) = {
            let inner = self.lock();
            let base = inner.queued_states.back().copied().unwrap_or(inner.snapshot);
            let next = LifecycleSnapshot {
                state: AppState::Active,
                visibility: VisibilityState::Visible,
                persisted,
                ..base
            };
            (inner.page_listeners.clone(), next)
        };
        for listener in listeners.iter() {
            listener(&ev);
        }
        self.publish_snapshot(next_snap);
    }

    /// Simulates the OS launching a previously scheduled background task. Returns its
    /// `execution_id`, or `None` if `task_id` is not scheduled.
    pub fn trigger_background_task(&self, task_id: &str) -> Option<u64> {
        let (event, listeners) = {
            let mut inner = self.lock();
            let req = inner.scheduled.get(task_id)?.clone();
            if req.periodic_interval_secs == 0 {
                inner.scheduled.remove(task_id);
            }
            let execution_id = inner.next_execution_id;
            inner.next_execution_id = inner.next_execution_id.saturating_add(1);
            inner
                .active_executions
                .insert(execution_id, (req.task_id.clone(), req.kind));
            (
                BackgroundTaskEvent {
                    task_id: req.task_id,
                    execution_id,
                    kind: req.kind,
                    expiring: false,
                },
                inner.task_listeners.clone(),
            )
        };
        let exec_id = event.execution_id;
        for listener in listeners.iter() {
            listener(&event);
        }
        Some(exec_id)
    }

    /// Simulates the OS expiring an active background task execution.
    pub fn expire_background_task(&self, execution_id: u64) -> bool {
        let Some((event, listeners)) = ({
            let inner = self.lock();
            inner.active_executions.get(&execution_id).map(|(id, kind)| {
                (
                    BackgroundTaskEvent {
                        task_id: id.clone(),
                        execution_id,
                        kind: *kind,
                        expiring: true,
                    },
                    inner.task_listeners.clone(),
                )
            })
        }) else {
            return false;
        };
        for listener in listeners.iter() {
            listener(&event);
        }
        true
    }

    /// Returns a snapshot of currently registered unload guards (`guard_id -> reason`).
    #[must_use]
    pub fn active_guards(&self) -> Vec<(u64, String)> {
        self.lock()
            .guards
            .iter()
            .map(|(k, v)| (*k, v.clone()))
            .collect()
    }

    /// Returns all currently scheduled background task requests.
    #[must_use]
    pub fn scheduled_tasks(&self) -> Vec<BackgroundTaskRequest> {
        self.lock().scheduled.values().cloned().collect()
    }

    /// Returns recorded completions `(execution_id, task_id, outcome)`.
    #[must_use]
    pub fn completed_tasks(&self) -> Vec<(u64, String, BackgroundTaskOutcome)> {
        self.lock().completed.clone()
    }
}

impl AppLifecycleBackend for MemoryAppLifecycle {
    fn capabilities(&self) -> Result<LifecycleCapabilities, NvModStatus> {
        Ok(self.lock().capabilities)
    }

    fn state(&self) -> Result<LifecycleSnapshot, NvModStatus> {
        Ok(self.lock().snapshot)
    }

    fn register_unload_guard(&self, reason: &str) -> Result<u64, NvModStatus> {
        validate_unload_reason(reason)?;
        let (guard_id, next_snap) = {
            let mut inner = self.lock();
            let id = inner.next_guard_id;
            inner.next_guard_id = inner.next_guard_id.saturating_add(1).max(1);
            inner.guards.insert(id, reason.to_owned());
            let count = u32::try_from(inner.guards.len()).unwrap_or(u32::MAX);
            let base = inner.queued_states.back().copied().unwrap_or(inner.snapshot);
            let next = LifecycleSnapshot {
                has_unload_guard: count > 0,
                active_guard_count: count,
                ..base
            };
            (id, next)
        };
        self.publish_snapshot(next_snap);
        Ok(guard_id)
    }

    fn unregister_unload_guard(&self, guard_id: u64) -> Result<bool, NvModStatus> {
        if guard_id == 0 {
            return Err(NvModStatus::InvalidArg);
        }
        let (removed, next_snap) = {
            let mut inner = self.lock();
            let removed = inner.guards.remove(&guard_id).is_some();
            let count = u32::try_from(inner.guards.len()).unwrap_or(u32::MAX);
            let base = inner.queued_states.back().copied().unwrap_or(inner.snapshot);
            let next = LifecycleSnapshot {
                has_unload_guard: count > 0,
                active_guard_count: count,
                ..base
            };
            (removed, next)
        };
        if removed {
            self.publish_snapshot(next_snap);
        }
        Ok(removed)
    }

    fn schedule_background_task(
        &self,
        request: BackgroundTaskRequest,
    ) -> Result<bool, NvModStatus> {
        validate_background_task_request(&request)?;
        let mut inner = self.lock();
        if !inner.capabilities.supports_background_tasks {
            return Ok(false);
        }
        inner.scheduled.insert(request.task_id.clone(), request);
        Ok(true)
    }

    fn cancel_background_task(&self, task_id: &str) -> Result<bool, NvModStatus> {
        validate_task_id(task_id)?;
        let mut inner = self.lock();
        if !inner.capabilities.supports_background_tasks {
            return Ok(false);
        }
        Ok(inner.scheduled.remove(task_id).is_some())
    }

    fn cancel_all_background_tasks(&self) -> Result<(), NvModStatus> {
        let mut inner = self.lock();
        inner.scheduled.clear();
        Ok(())
    }

    fn complete_background_task(
        &self,
        execution_id: u64,
        outcome: BackgroundTaskOutcome,
    ) -> Result<(), NvModStatus> {
        if execution_id == 0 {
            return Err(NvModStatus::InvalidArg);
        }
        let mut inner = self.lock();
        if let Some((task_id, _kind)) = inner.active_executions.remove(&execution_id) {
            inner.completed.push((execution_id, task_id, outcome));
        }
        Ok(())
    }
}

/// Retained state subscription that unregisters automatically on drop.
#[must_use]
pub struct StateObservation<'a> {
    owner: &'a MemoryAppLifecycle,
    listener: StateListener,
}

impl Drop for StateObservation<'_> {
    fn drop(&mut self) {
        let mut inner = self.owner.lock();
        Arc::make_mut(&mut inner.state_listeners)
            .retain(|entry| !Arc::ptr_eq(entry, &self.listener));
    }
}

/// Page transition subscription that unregisters automatically on drop.
#[must_use]
pub struct PageTransitionObservation<'a> {
    owner: &'a MemoryAppLifecycle,
    listener: PageListener,
}

impl Drop for PageTransitionObservation<'_> {
    fn drop(&mut self) {
        let mut inner = self.owner.lock();
        Arc::make_mut(&mut inner.page_listeners)
            .retain(|entry| !Arc::ptr_eq(entry, &self.listener));
    }
}

/// Background task subscription that unregisters automatically on drop.
#[must_use]
pub struct BackgroundTaskObservation<'a> {
    owner: &'a MemoryAppLifecycle,
    listener: TaskListener,
}

impl Drop for BackgroundTaskObservation<'_> {
    fn drop(&mut self) {
        let mut inner = self.owner.lock();
        Arc::make_mut(&mut inner.task_listeners)
            .retain(|entry| !Arc::ptr_eq(entry, &self.listener));
    }
}
