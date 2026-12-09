//! Windows `DwmFlush` / `DwmGetCompositionTimingInfo` vsync pacer backed by a parkable
//! `Condvar`-gated worker thread.
//!
//! The worker state machine ([`VblankWorkerPacer`]) is factored over a portable `fn() -> bool`
//! vblank-wait hook so macOS and Linux CI test the exact idle-park, wake, coalescing, and clean
//! shutdown lifecycle without Windows APIs.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use nativeview_engine::VsyncPacer;

#[derive(Debug, Default)]
struct WorkerControl {
    active: bool,
    shutdown: bool,
}

struct SharedWorker {
    ctrl: Mutex<WorkerControl>,
    cvar: Condvar,
    active_fast: AtomicBool,
    shutdown_fast: AtomicBool,
    tick_pending: AtomicBool,
    nominal_us: AtomicU32,
}

/// Parkable `Condvar`-gated vblank worker thread implementing [`VsyncPacer`].
///
/// Sleeps at 0% CPU while `!active`, blocks in `wait_vblank` while `active`, coalesces ticks via
/// `AtomicBool` until [`VsyncPacer::on_tick_received`], and joins cleanly on [`Drop`].
pub(crate) struct VblankWorkerPacer {
    shared: Arc<SharedWorker>,
    handle: Option<JoinHandle<()>>,
    running: bool,
}

impl VblankWorkerPacer {
    /// Spawns a parkable vblank worker driven by `wait_vblank` (returns `true` when a vblank
    /// completed; `false` triggers a short fallback yield before re-checking `active`/`shutdown`)
    /// and `emit_tick` (returns `true` if delivery succeeded).
    #[cfg_attr(
        not(any(test, target_os = "windows")),
        expect(
            dead_code,
            reason = "called on Windows DWM targets and cross-platform worker unit tests"
        )
    )]
    pub(crate) fn spawn<W, E>(
        name: &str,
        mut wait_vblank: W,
        emit_tick: E,
        nominal_us: Option<u32>,
    ) -> Option<Self>
    where
        W: FnMut() -> bool + Send + 'static,
        E: Fn() -> bool + Send + 'static,
    {
        let shared = Arc::new(SharedWorker {
            ctrl: Mutex::new(WorkerControl::default()),
            cvar: Condvar::new(),
            active_fast: AtomicBool::new(false),
            shutdown_fast: AtomicBool::new(false),
            tick_pending: AtomicBool::new(false),
            nominal_us: AtomicU32::new(nominal_us.unwrap_or(0)),
        });
        let worker_shared = Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                loop {
                    {
                        let mut guard = worker_shared
                            .ctrl
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        while !guard.active && !guard.shutdown {
                            guard = worker_shared
                                .cvar
                                .wait(guard)
                                .unwrap_or_else(|e| e.into_inner());
                        }
                        if guard.shutdown {
                            break;
                        }
                    }

                    let vblank_ok = wait_vblank();
                    if worker_shared.shutdown_fast.load(Ordering::Acquire) {
                        break;
                    }
                    if !worker_shared.active_fast.load(Ordering::Acquire) {
                        continue;
                    }
                    if !vblank_ok {
                        let stored = worker_shared.nominal_us.load(Ordering::Acquire);
                        let sleep_us = if stored == 0 { 16_666 } else { stored };
                        thread::sleep(std::time::Duration::from_micros(u64::from(sleep_us)));
                        if worker_shared.shutdown_fast.load(Ordering::Acquire) {
                            break;
                        }
                        if !worker_shared.active_fast.load(Ordering::Acquire) {
                            continue;
                        }
                    }
                    if worker_shared
                        .tick_pending
                        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                        && !emit_tick()
                    {
                        worker_shared.tick_pending.store(false, Ordering::Release);
                    }
                }
            })
            .ok()?;

        Some(Self {
            shared,
            handle: Some(handle),
            running: false,
        })
    }

    /// Updates the reported / fallback nominal frame interval in microseconds (`None` or `0` clears).
    #[inline]
    pub(crate) fn set_nominal_interval_us(&self, interval_us: Option<u32>) {
        self.shared
            .nominal_us
            .store(interval_us.unwrap_or(0), Ordering::Release);
    }
}

impl VsyncPacer for VblankWorkerPacer {
    fn set_active(&mut self, active: bool) {
        if active == self.running {
            return;
        }
        self.running = active;
        self.shared.active_fast.store(active, Ordering::Release);
        self.shared.tick_pending.store(false, Ordering::Release);
        let mut guard = self.shared.ctrl.lock().unwrap_or_else(|e| e.into_inner());
        guard.active = active;
        if active {
            self.shared.cvar.notify_one();
        }
    }

    #[inline]
    fn is_active(&self) -> bool {
        self.running
    }

    #[inline]
    fn on_tick_received(&self) {
        self.shared.tick_pending.store(false, Ordering::Release);
    }

    #[inline]
    fn nominal_interval_us(&self) -> Option<u32> {
        let v = self.shared.nominal_us.load(Ordering::Acquire);
        (v != 0).then_some(v)
    }
}

impl Drop for VblankWorkerPacer {
    fn drop(&mut self) {
        self.running = false;
        self.shared.active_fast.store(false, Ordering::Release);
        self.shared.shutdown_fast.store(true, Ordering::Release);
        {
            let mut guard = self.shared.ctrl.lock().unwrap_or_else(|e| e.into_inner());
            guard.active = false;
            guard.shutdown = true;
            self.shared.cvar.notify_all();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(target_os = "windows")]
mod dwm {
    use std::ffi::c_void;
    use std::mem::size_of;

    use winit::event_loop::EventLoopProxy;
    use winit::window::WindowId;

    use crate::multi_window::HostWakeEvent;

    use super::VblankWorkerPacer;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct UnsignedRatio {
        numerator: u32,
        denominator: u32,
    }

    /// Subset layout of Win32 `DWM_TIMING_INFO` (`dwmapi.h`, 292 bytes on x86_64/x86 with pack(1)).
    #[repr(C, packed(1))]
    struct DwmTimingInfo {
        cb_size: u32,
        rate_refresh: UnsignedRatio,
        qpc_refresh_period: u64,
        rate_compose: UnsignedRatio,
        _rest: [u8; 264],
    }

    const _: () = {
        assert!(size_of::<DwmTimingInfo>() == 292);
    };

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmFlush() -> i32;
        fn DwmGetCompositionTimingInfo(hwnd: *mut c_void, info: *mut DwmTimingInfo) -> i32;
    }

    /// `None` when DWM composition is unavailable (headless/non-DWM session); otherwise the
    /// nominal vblank interval, `Some(None)` when DWM reports no usable `rateRefresh`.
    pub(crate) fn query_nominal_interval_us() -> Option<Option<u32>> {
        // SAFETY: `DwmTimingInfo` is zero-initialized with exact `cbSize = sizeof(DWM_TIMING_INFO)`.
        unsafe {
            let mut info: DwmTimingInfo = std::mem::zeroed();
            info.cb_size = size_of::<DwmTimingInfo>() as u32;
            if DwmGetCompositionTimingInfo(std::ptr::null_mut(), &mut info) != 0 {
                return None;
            }
            let num = info.rate_refresh.numerator;
            let den = info.rate_refresh.denominator;
            if num == 0 || den == 0 {
                return Some(None);
            }
            let us = (u64::from(den) * 1_000_000u64) / u64::from(num);
            Some((us > 0 && us <= u64::from(u32::MAX)).then_some(us as u32))
        }
    }

    pub(crate) fn new_dwm(
        window_id: WindowId,
        proxy: EventLoopProxy<HostWakeEvent>,
        fallback_nominal_us: Option<u32>,
    ) -> Option<VblankWorkerPacer> {
        // Non-blocking DWM availability probe via `DwmGetCompositionTimingInfo` so window spawn
        // never stalls the UI thread for up to one full vblank; only headless/non-DWM sessions fall
        // back to `TimerVsyncPacer`. A DWM that reports no `rateRefresh` still paces: the interval
        // is then the caller's fallback, or unknown.
        let nominal_us = query_nominal_interval_us()?.or(fallback_nominal_us);
        VblankWorkerPacer::spawn(
            "nv-dwm-vsync",
            || {
                // SAFETY: `DwmFlush` blocks until the next DWM composition vblank.
                unsafe { DwmFlush() == 0 }
            },
            move || proxy.send_event(HostWakeEvent::VsyncTick(window_id)).is_ok(),
            nominal_us,
        )
    }
}

#[cfg(target_os = "windows")]
pub(crate) use dwm::new_dwm;

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    #[test]
    fn vblank_worker_parks_when_idle_coalesces_ticks_and_joins_on_drop() {
        let vblank_calls = Arc::new(AtomicUsize::new(0));
        let delivered = Arc::new(AtomicUsize::new(0));
        let (gate_tx, gate_rx) = mpsc::channel::<bool>();
        let (tick_tx, tick_rx) = mpsc::channel::<usize>();

        let vb_calls = Arc::clone(&vblank_calls);
        let del = Arc::clone(&delivered);
        let mut pacer = VblankWorkerPacer::spawn(
            "nv-test-vblank",
            move || {
                vb_calls.fetch_add(1, Ordering::AcqRel);
                gate_rx.recv().unwrap_or(false)
            },
            move || {
                let n = del.fetch_add(1, Ordering::AcqRel) + 1;
                let _ = tick_tx.send(n);
                true
            },
            Some(8_333),
        )
        .expect("worker spawns");

        assert!(!pacer.is_active());
        assert_eq!(pacer.nominal_interval_us(), Some(8_333));
        assert_eq!(pacer.next_deadline_us(None, 0), None);
        // Idle worker must NOT call `wait_vblank`.
        thread::sleep(Duration::from_millis(10));
        assert_eq!(vblank_calls.load(Ordering::Acquire), 0);

        // Activate and release two vblanks without acknowledging the first -> coalesced to 1 tick.
        pacer.set_active(true);
        assert!(pacer.is_active());
        gate_tx.send(true).unwrap();
        assert_eq!(tick_rx.recv_timeout(Duration::from_secs(1)), Ok(1));

        gate_tx.send(true).unwrap();
        // Wait until second vblank has been consumed, verify no duplicate tick emitted.
        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        while vblank_calls.load(Ordering::Acquire) < 2 && std::time::Instant::now() < deadline {
            thread::yield_now();
        }
        assert!(tick_rx.try_recv().is_err(), "unacknowledged tick must coalesce");
        assert_eq!(delivered.load(Ordering::Acquire), 1);

        // Acknowledge receipt -> next vblank emits tick #2.
        pacer.on_tick_received();
        gate_tx.send(true).unwrap();
        assert_eq!(tick_rx.recv_timeout(Duration::from_secs(1)), Ok(2));

        // Deactivate and release any in-flight wait -> worker parks cleanly.
        pacer.set_active(false);
        assert!(!pacer.is_active());
        let _ = gate_tx.send(true);
        drop(gate_tx);
        drop(pacer); // Must join cleanly without hanging.
    }

    #[test]
    fn vblank_worker_degrades_to_fallback_timer_when_wait_vblank_fails() {
        let (tick_tx, tick_rx) = mpsc::channel::<()>();
        let mut pacer = VblankWorkerPacer::spawn(
            "nv-test-vblank-fallback",
            || false,
            move || {
                let _ = tick_tx.send(());
                true
            },
            Some(2_000),
        )
        .expect("worker spawns");
        pacer.set_active(true);
        assert_eq!(
            tick_rx.recv_timeout(Duration::from_secs(1)),
            Ok(()),
            "failing wait_vblank must fall back to timer-paced tick emission"
        );
        pacer.on_tick_received();
        pacer.set_nominal_interval_us(Some(1_500));
        assert_eq!(pacer.nominal_interval_us(), Some(1_500));
        assert_eq!(tick_rx.recv_timeout(Duration::from_secs(1)), Ok(()));
        pacer.set_active(false);
        drop(pacer);
    }
}
