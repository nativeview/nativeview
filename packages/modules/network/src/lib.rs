//! Cached default-route status and retained change notifications.
pub mod spec;
pub use spec::*;

use nativeview_abi::NvModStatus;
use std::sync::Arc;

type Listener = Arc<dyn Fn(&NetworkStatus) + Send + Sync>;
use std::collections::VecDeque;
use std::sync::Mutex;

/// Headless network source. Writes are serialized, including writes from listeners.
#[derive(Default)]
pub struct MemoryNetwork {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    current: NetworkStatus,
    listeners: Arc<Vec<Listener>>,
    queued: VecDeque<NetworkStatus>,
    dispatching: bool,
}

impl MemoryNetwork {
    /// Deliver the current snapshot and subsequent changes until the guard drops.
    pub fn subscribe(
        &self,
        listener: impl Fn(&NetworkStatus) + Send + Sync + 'static,
    ) -> Observation<'_> {
        let listener: Listener = Arc::new(listener);
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::make_mut(&mut state.listeners).push(listener.clone());
        let snapshot = state.current;
        drop(state);
        let guard = Observation {
            owner: self,
            listener,
        };
        (guard.listener)(&snapshot);
        guard
    }

    /// Enqueue a transition. A repeated notification for the same path is a no-op.
    pub fn update(&self, next: NetworkStatus) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.queued.back().copied().unwrap_or(state.current) == next {
            return;
        }
        if state.dispatching {
            state.queued.push_back(next);
            return;
        }
        state.dispatching = true;
        state.current = next;
        loop {
            let current = state.current;
            // Subscription changes copy the listener list. A route change borrows it.
            let listeners = state.listeners.clone();
            drop(state);
            for listener in listeners.iter() {
                listener(&current);
            }
            state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(value) = state.queued.pop_front() else {
                state.dispatching = false;
                break;
            };
            state.current = value;
        }
    }
}

impl NetworkBackend for MemoryNetwork {
    fn status(&self) -> Result<NetworkStatus, NvModStatus> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .current)
    }
}

/// A retained listener owned by the caller.
#[must_use]
pub struct Observation<'a> {
    owner: &'a MemoryNetwork,
    listener: Listener,
}

impl Drop for Observation<'_> {
    fn drop(&mut self) {
        let mut state = self
            .owner
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::make_mut(&mut state.listeners).retain(|entry| !Arc::ptr_eq(entry, &self.listener));
    }
}
