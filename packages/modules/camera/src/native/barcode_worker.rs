//! Off-UI-thread QR code decoder worker for [`crate::NativeCamera`].
//!
//! Holds a drop-oldest single-frame slot so camera capture callbacks never stall and UI threads
//! never decode pixels. Lazily spawns its background thread only when a session enables barcode
//! scanning, and joins cleanly on drop.

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use nativeview_abi::{NvDirectEventSink, SurfaceToken};

use crate::barcode::{barcode_format_allowed, decode_frame_qr, BarcodeThrottle};
use crate::frame::FrameLease;
#[cfg(any(target_os = "windows", target_os = "linux"))]
use crate::spec::BarcodeFormat;
use crate::spec::{emit_camera_barcode_detected, BarcodeScanConfig};

struct SessionScanState {
    surface: SurfaceToken,
    config: BarcodeScanConfig,
    throttle: BarcodeThrottle,
}

struct WorkerState {
    sink: Option<NvDirectEventSink>,
    sessions: BTreeMap<u32, SessionScanState>,
    pending: Option<(u32, FrameLease)>,
    shutdown: bool,
    thread_started: bool,
}

pub(crate) struct BarcodeWorker {
    inner: Arc<(Mutex<WorkerState>, Condvar)>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl BarcodeWorker {
    pub(crate) fn new() -> Self {
        Self {
            inner: Arc::new((
                Mutex::new(WorkerState {
                    sink: None,
                    sessions: BTreeMap::new(),
                    pending: None,
                    shutdown: false,
                    thread_started: false,
                }),
                Condvar::new(),
            )),
            handle: Mutex::new(None),
        }
    }

    pub(crate) fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        let mut st = self.inner.0.lock().unwrap_or_else(|e| e.into_inner());
        st.sink = sink;
    }

    /// Configures barcode scanning for `session_id`. Returns `true` if at least one session has
    /// barcode scanning enabled after this update.
    pub(crate) fn configure_session(
        &self,
        session_id: u32,
        surface: SurfaceToken,
        config: BarcodeScanConfig,
    ) -> bool {
        let (has_any, should_spawn) = {
            let mut st = self.inner.0.lock().unwrap_or_else(|e| e.into_inner());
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
                    },
                );
            }
            let has_any = !st.sessions.is_empty();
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

    /// Removes `session_id` from barcode scanning. Returns `true` if any other session remains enabled.
    pub(crate) fn remove_session(&self, session_id: u32) -> bool {
        let mut st = self.inner.0.lock().unwrap_or_else(|e| e.into_inner());
        st.sessions.remove(&session_id);
        if st.pending.as_ref().is_some_and(|(sid, _)| *sid == session_id) {
            st.pending = None;
        }
        !st.sessions.is_empty()
    }

    pub(crate) fn has_enabled_sessions(&self) -> bool {
        !self
            .inner
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .is_empty()
    }

    pub(crate) fn is_session_enabled(&self, session_id: u32) -> bool {
        self.inner
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .contains_key(&session_id)
    }

    /// Submits `lease` to the drop-oldest worker slot if `session_id` has barcode scanning enabled.
    pub(crate) fn submit_frame(&self, session_id: u32, lease: FrameLease) {
        let mut st = self.inner.0.lock().unwrap_or_else(|e| e.into_inner());
        if st.shutdown || !st.sessions.contains_key(&session_id) {
            return;
        }
        st.pending = Some((session_id, lease));
        self.inner.1.notify_one();
    }

    fn spawn_worker(&self) {
        let shared = Arc::clone(&self.inner);
        let builder = thread::Builder::new().name("nv-camera-barcode".into());
        if let Ok(jh) = builder.spawn(move || worker_loop(shared)) {
            let mut slot = self.handle.lock().unwrap_or_else(|e| e.into_inner());
            *slot = Some(jh);
        }
    }
}

impl Drop for BarcodeWorker {
    fn drop(&mut self) {
        {
            let mut st = self.inner.0.lock().unwrap_or_else(|e| e.into_inner());
            st.shutdown = true;
            st.pending = None;
            self.inner.1.notify_all();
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

fn worker_loop(shared: Arc<(Mutex<WorkerState>, Condvar)>) {
    let start = Instant::now();
    let mut scratch: Vec<u8> = Vec::new();

    loop {
        let (session_id, lease) = {
            let mut st = shared.0.lock().unwrap_or_else(|e| e.into_inner());
            while st.pending.is_none() && !st.shutdown {
                st = shared.1.wait(st).unwrap_or_else(|e| e.into_inner());
            }
            if st.shutdown {
                return;
            }
            match st.pending.take() {
                Some(item) => item,
                None => continue,
            }
        };

        let decoded = decode_frame_qr(&lease, &mut scratch);
        drop(lease);
        if decoded.is_empty() {
            continue;
        }

        let now_ms = start.elapsed().as_millis() as u64;
        let to_emit = {
            let mut st = shared.0.lock().unwrap_or_else(|e| e.into_inner());
            let Some(sink) = st.sink else {
                continue;
            };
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
            (sink, surface, batch)
        };

        for ev in to_emit.2 {
            let _ = emit_camera_barcode_detected(to_emit.0, to_emit.1, ev);
        }
    }
}
