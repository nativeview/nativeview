//! Off-UI-thread QR code decoder worker for [`crate::NativeCamera`].
//!
//! Holds a drop-oldest single-frame slot so camera capture callbacks never stall and UI threads
//! never decode pixels. Lazily spawns its background thread only when a session enables barcode
//! scanning, drains in-flight event emissions on sink changes, and joins cleanly on drop.

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::Instant;

use nativeview_abi::{NvDirectEventSink, SurfaceToken};

use crate::barcode::{
    barcode_format_allowed, decode_frame_qr, BarcodeThrottle, DEFAULT_BARCODE_THROTTLE_MS,
};
use crate::frame::FrameLease;
use crate::spec::{emit_camera_barcode_detected, BarcodeFormat, BarcodeScanConfig};

struct SessionScanState {
    surface: SurfaceToken,
    config: BarcodeScanConfig,
    throttle: BarcodeThrottle,
    last_scan_ms: Option<u64>,
}

struct WorkerState {
    sink: Option<NvDirectEventSink>,
    sessions: BTreeMap<u32, SessionScanState>,
    pending: Option<(u32, FrameLease)>,
    shutdown: bool,
    thread_started: bool,
    inflight_emit: u32,
    worker_tid: Option<ThreadId>,
}

struct WorkerShared {
    state: Mutex<WorkerState>,
    work_cv: Condvar,
    emit_cv: Condvar,
}

pub(crate) struct BarcodeWorker {
    shared: Arc<WorkerShared>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

#[inline]
const fn scan_interval_ms(throttle: &BarcodeThrottle) -> u64 {
    let t = throttle.throttle_ms();
    let cap = DEFAULT_BARCODE_THROTTLE_MS as u64;
    if t < cap { t } else { cap }
}

impl BarcodeWorker {
    pub(crate) fn new() -> Self {
        Self {
            shared: Arc::new(WorkerShared {
                state: Mutex::new(WorkerState {
                    sink: None,
                    sessions: BTreeMap::new(),
                    pending: None,
                    shutdown: false,
                    thread_started: false,
                    inflight_emit: 0,
                    worker_tid: None,
                }),
                work_cv: Condvar::new(),
                emit_cv: Condvar::new(),
            }),
            handle: Mutex::new(None),
        }
    }

    pub(crate) fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        let cur_tid = thread::current().id();
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.sink = sink;
        // Drain any in-flight `emit_camera_barcode_detected` calls before returning so callers
        // can safely drop the previous sink's context without UAF. Skip waiting when invoked
        // reentrantly from the worker's own callback thread to avoid self-deadlock.
        if st.worker_tid != Some(cur_tid) {
            while st.inflight_emit > 0 {
                st = self
                    .shared
                    .emit_cv
                    .wait(st)
                    .unwrap_or_else(|e| e.into_inner());
            }
        }
    }

    /// Configures barcode scanning for `session_id`. Returns `true` if at least one session has
    /// QR-capable barcode scanning enabled after this update.
    pub(crate) fn configure_session(
        &self,
        session_id: u32,
        surface: SurfaceToken,
        config: BarcodeScanConfig,
    ) -> bool {
        let (has_any, should_spawn) = {
            let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            if session_id == 0 || !config.enabled {
                st.sessions.remove(&session_id);
                if st.pending.as_ref().is_some_and(|(sid, _)| *sid == session_id) {
                    st.pending = None;
                }
            } else {
                let throttle = BarcodeThrottle::from_config(&config);
                st.sessions.insert(
                    session_id,
                    SessionScanState {
                        surface: surface.canonicalize(),
                        config,
                        throttle,
                        last_scan_ms: None,
                    },
                );
            }
            let has_any = st
                .sessions
                .values()
                .any(|s| barcode_format_allowed(&s.config, BarcodeFormat::Qr));
            let should_spawn = has_any && !st.thread_started && !st.shutdown;
            if should_spawn {
                st.thread_started = true;
            }
            (has_any, should_spawn)
        };
        if should_spawn {
            self.spawn_worker();
        }
        has_any
    }

    /// Removes `session_id` from barcode scanning. Returns `true` if any other QR-capable session
    /// remains enabled.
    pub(crate) fn remove_session(&self, session_id: u32) -> bool {
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.sessions.remove(&session_id);
        if st.pending.as_ref().is_some_and(|(sid, _)| *sid == session_id) {
            st.pending = None;
        }
        st.sessions
            .values()
            .any(|s| barcode_format_allowed(&s.config, BarcodeFormat::Qr))
    }

    pub(crate) fn has_enabled_sessions(&self) -> bool {
        self.shared
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .values()
            .any(|s| barcode_format_allowed(&s.config, BarcodeFormat::Qr))
    }

    pub(crate) fn is_session_enabled(&self, session_id: u32) -> bool {
        self.shared
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .get(&session_id)
            .is_some_and(|s| barcode_format_allowed(&s.config, BarcodeFormat::Qr))
    }

    /// Submits `lease` to the drop-oldest worker slot if `session_id` has QR barcode scanning
    /// enabled.
    pub(crate) fn submit_frame(&self, session_id: u32, lease: FrameLease) {
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.shutdown
            || !st
                .sessions
                .get(&session_id)
                .is_some_and(|s| barcode_format_allowed(&s.config, BarcodeFormat::Qr))
        {
            return;
        }
        st.pending = Some((session_id, lease));
        self.shared.work_cv.notify_one();
    }

    fn spawn_worker(&self) {
        let shared = Arc::clone(&self.shared);
        let builder = thread::Builder::new().name("nv-camera-barcode".into());
        match builder.spawn(move || worker_loop(shared)) {
            Ok(jh) => {
                let mut slot = self.handle.lock().unwrap_or_else(|e| e.into_inner());
                *slot = Some(jh);
            }
            Err(_) => {
                let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
                st.thread_started = false;
            }
        }
    }
}

impl Drop for BarcodeWorker {
    fn drop(&mut self) {
        {
            let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            st.shutdown = true;
            st.pending = None;
            self.shared.work_cv.notify_all();
        }
        if let Some(jh) = self.handle.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = jh.join();
        }
    }
}

/// Converts a C11 format bitmask (`0` = all formats, bit `i` = `BarcodeFormat` discriminant `i`)
/// into a [`Vec<BarcodeFormat>`].
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(crate) fn formats_from_bitmask(mask: u32) -> Vec<BarcodeFormat> {
    if mask == 0 {
        return Vec::new();
    }
    const ALL: [BarcodeFormat; 10] = [
        BarcodeFormat::Qr,
        BarcodeFormat::Aztec,
        BarcodeFormat::DataMatrix,
        BarcodeFormat::Ean13,
        BarcodeFormat::Ean8,
        BarcodeFormat::UpcA,
        BarcodeFormat::UpcE,
        BarcodeFormat::Code128,
        BarcodeFormat::Code39,
        BarcodeFormat::Pdf417,
    ];
    let mut out = Vec::new();
    for fmt in ALL {
        if (mask & (1u32 << (fmt as u8))) != 0 {
            out.push(fmt);
        }
    }
    out
}

struct WorkerTidGuard<'a>(&'a WorkerShared);

impl Drop for WorkerTidGuard<'_> {
    fn drop(&mut self) {
        let mut st = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        st.worker_tid = None;
    }
}

struct EmitGuard<'a>(&'a WorkerShared);

impl Drop for EmitGuard<'_> {
    fn drop(&mut self) {
        let mut st = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        st.inflight_emit = st.inflight_emit.saturating_sub(1);
        if st.inflight_emit == 0 {
            self.0.emit_cv.notify_all();
        }
    }
}

fn worker_loop(shared: Arc<WorkerShared>) {
    {
        let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.worker_tid = Some(thread::current().id());
    }
    let _tid_guard = WorkerTidGuard(&shared);

    let start = Instant::now();
    let mut scratch: Vec<u8> = Vec::new();

    loop {
        let (session_id, lease) = {
            let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            while st.pending.is_none() && !st.shutdown {
                st = shared.work_cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
            if st.shutdown {
                return;
            }
            match st.pending.take() {
                Some(item) => item,
                None => continue,
            }
        };

        // Pre-decode check: skip luma extraction and QR decoding when QR is excluded or the
        // per-session scan throttle window has not elapsed.
        let pre_ms = start.elapsed().as_millis() as u64;
        let should_decode = {
            let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            match st.sessions.get_mut(&session_id) {
                Some(sess)
                    if barcode_format_allowed(&sess.config, BarcodeFormat::Qr)
                        && sess.last_scan_ms.is_none_or(|prev| {
                            pre_ms.saturating_sub(prev) >= scan_interval_ms(&sess.throttle)
                        }) =>
                {
                    sess.last_scan_ms = Some(pre_ms);
                    true
                }
                _ => false,
            }
        };
        if !should_decode {
            drop(lease);
            continue;
        }

        let decoded = decode_frame_qr(&lease, &mut scratch);
        drop(lease);
        if decoded.is_empty() {
            continue;
        }

        let now_ms = start.elapsed().as_millis() as u64;
        let (surface, batch) = {
            let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.sink.is_none() {
                continue;
            }
            let Some(sess) = st.sessions.get_mut(&session_id) else {
                continue;
            };
            let surface = sess.surface;
            let mut batch = Vec::with_capacity(decoded.len());
            for item in decoded {
                if !barcode_format_allowed(&sess.config, item.format) {
                    continue;
                }
                if !sess.throttle.should_emit(item.format, &item.value, now_ms) {
                    continue;
                }
                batch.push(item.into_detected(session_id));
            }
            (surface, batch)
        };

        for ev in batch {
            let sink = {
                let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                let Some(sink) = st.sink else {
                    break;
                };
                st.inflight_emit += 1;
                sink
            };
            let _emit_guard = EmitGuard(&shared);
            let _ = emit_camera_barcode_detected(sink, surface, ev);
        }
    }
}
