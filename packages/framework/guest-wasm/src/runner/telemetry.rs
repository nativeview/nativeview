//! Non-blocking, host-isolated telemetry handle ([`WasmGuestTelemetry`]) for inspecting a live
//! [`crate::WasmGuestApp`] from the Companion Dev Sheet without locking the guest VM.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::error::{GuestLogBuffer, GuestLogRecord, GuestTrapState};

/// Shared atomic telemetry state updated by `GuestVm` on boundary crossings and traps.
pub(crate) struct GuestTelemetryState {
    pub(crate) memory_bytes: AtomicUsize,
    pub(crate) max_memory_bytes: usize,
    pub(crate) fuel_remaining: AtomicU64,
    pub(crate) fuel_used_last_call: AtomicU64,
    pub(crate) call_fuel_budget: u64,
    pub(crate) trapped: Mutex<Option<GuestTrapState>>,
}

impl GuestTelemetryState {
    pub(crate) fn new(max_memory_bytes: usize, call_fuel_budget: u64) -> Self {
        Self {
            memory_bytes: AtomicUsize::new(0),
            max_memory_bytes,
            fuel_remaining: AtomicU64::new(call_fuel_budget),
            fuel_used_last_call: AtomicU64::new(0),
            call_fuel_budget,
            trapped: Mutex::new(None),
        }
    }

    #[inline]
    pub(crate) fn record_call(&self, memory_bytes: usize, budget: u64, fuel_remaining: u64) {
        self.memory_bytes.store(memory_bytes, Ordering::Release);
        self.fuel_remaining.store(fuel_remaining, Ordering::Release);
        self.fuel_used_last_call
            .store(budget.saturating_sub(fuel_remaining), Ordering::Release);
    }

    pub(crate) fn record_trap(&self, trap: GuestTrapState, budget: u64) {
        self.memory_bytes
            .store(trap.memory_bytes, Ordering::Release);
        self.fuel_remaining
            .store(trap.fuel_remaining, Ordering::Release);
        self.fuel_used_last_call
            .store(budget.saturating_sub(trap.fuel_remaining), Ordering::Release);
        *self.trapped.lock().unwrap_or_else(|e| e.into_inner()) = Some(trap);
    }
}

/// Thread-safe, VM-lock-free observer handle for a running [`crate::WasmGuestApp`].
///
/// The Companion host retains a clone of this handle after handing `Box<WasmGuestApp>` to
/// `SurfaceRuntime`, allowing the isolated Dev Sheet to inspect guest memory, fuel usage,
/// `nv_host_log` records, and trap state even while the guest is mid-call or trapped.
#[derive(Clone)]
pub struct WasmGuestTelemetry {
    pub(crate) state: Arc<GuestTelemetryState>,
    pub(crate) logs: Arc<Mutex<GuestLogBuffer>>,
}

impl WasmGuestTelemetry {
    /// Approximate linear memory footprint of the guest VM in bytes.
    #[inline]
    #[must_use]
    pub fn memory_bytes(&self) -> usize {
        self.state.memory_bytes.load(Ordering::Acquire)
    }

    /// Configured linear memory cap in bytes.
    #[inline]
    #[must_use]
    pub fn max_memory_bytes(&self) -> usize {
        self.state.max_memory_bytes
    }

    /// Remaining `wasmi` fuel from the most recent guest call.
    #[inline]
    #[must_use]
    pub fn fuel_remaining(&self) -> u64 {
        self.state.fuel_remaining.load(Ordering::Acquire)
    }

    /// Fuel consumed by the most recent guest call.
    #[inline]
    #[must_use]
    pub fn fuel_used_last_call(&self) -> u64 {
        self.state.fuel_used_last_call.load(Ordering::Acquire)
    }

    /// Configured per-call `wasmi` fuel budget.
    #[inline]
    #[must_use]
    pub fn call_fuel_budget(&self) -> u64 {
        self.state.call_fuel_budget
    }

    /// Structured trap state if the guest trapped and was torn down.
    #[must_use]
    pub fn trap_state(&self) -> Option<GuestTrapState> {
        self.state
            .trapped
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Snapshots all retained `nv_host_log` records from the guest's bounded ring buffer.
    #[must_use]
    pub fn log_records(&self) -> Vec<GuestLogRecord> {
        self.logs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot()
    }

    /// Clears retained guest console log records.
    pub fn clear_logs(&self) {
        self.logs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::GuestTrapKind;

    #[test]
    fn record_trap_updates_fuel_used_last_call() {
        let state = GuestTelemetryState::new(1024 * 1024, 50_000);
        state.record_trap(
            GuestTrapState {
                kind: GuestTrapKind::FuelExhausted,
                operation: "nv_guest_render",
                message: "out of fuel".into(),
                fuel_remaining: 0,
                memory_bytes: 65_536,
                origin_id: "abc".into(),
                reload_gen: 1,
            },
            50_000,
        );
        assert_eq!(state.fuel_remaining.load(Ordering::Acquire), 0);
        assert_eq!(state.fuel_used_last_call.load(Ordering::Acquire), 50_000);
        assert_eq!(state.memory_bytes.load(Ordering::Acquire), 65_536);
    }
}
