//! `wasm32` [`ReentrantSlotSlab`] lifecycle, permissions, sessions, and preview bridge.

use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};

use nve_abi::{NveModStatus, SurfaceToken};
use nve_camera::{
    emit_camera_device_list_changed, emit_camera_interrupted, emit_camera_session_state_changed,
    CameraCapabilities, CameraConstraintKind, CameraInterruptionReason, CameraPermissionState,
    CameraPosition, CameraSessionConfig, CameraSessionState,
};
use nve_host_services::ReentrantSlotSlab;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsValue;

use crate::types::{
    map_web_camera_error_name, parse_enumerated_devices, CameraSlabCounts, PendingCameraCallback,
    WebCameraShared, WebSessionMeta,
};
use crate::{wasm_capture, wasm_js};

pub(crate) type StrClosure = Closure<dyn FnMut(String)>;
pub(crate) type UnitClosure = Closure<dyn FnMut()>;
type TrackClosure = Closure<dyn FnMut(u32, u32)>;
type FrameClosure = Closure<dyn FnMut(u32, u32, u32, f64)>;
type SessionIdClosure = Closure<dyn FnMut(u32)>;

pub(crate) struct SessionListenerSlot {
    instance_id: u64,
    _on_track: TrackClosure,
    _on_frame: FrameClosure,
}

pub(crate) struct PendingOpSlot {
    pub(crate) instance_id: u64,
    pub(crate) owner_surface: SurfaceToken,
    pub(crate) session_id: u32,
    pub(crate) on_done: Arc<Mutex<Option<PendingCameraCallback>>>,
    pub(crate) staged_listeners: Option<SessionListenerSlot>,
    pub(crate) _on_ok: StrClosure,
    pub(crate) _on_err: StrClosure,
}

struct WatcherSlot {
    _on_device_change: UnitClosure,
    _on_devices: StrClosure,
    _on_interrupted: TrackClosure,
    _on_page_hide: SessionIdClosure,
}

pub(crate) enum CancelFilter {
    Instance(u64),
    InstanceToken(u64, u64),
    InstanceSession(u64, u32),
    InstanceSurface(u64, SurfaceToken),
}

thread_local! {
    pub(crate) static PENDING_OPS: RefCell<ReentrantSlotSlab<u64, PendingOpSlot>> =
        const { RefCell::new(ReentrantSlotSlab::new()) };
    static WATCHERS: RefCell<ReentrantSlotSlab<u64, WatcherSlot>> =
        const { RefCell::new(ReentrantSlotSlab::new()) };
    static SESSION_LISTENERS: RefCell<ReentrantSlotSlab<u32, SessionListenerSlot>> =
        const { RefCell::new(ReentrantSlotSlab::new()) };
    static REAP_SCHEDULED: Cell<bool> = const { Cell::new(false) };
    static REAP_CLOSURE: UnitClosure = Closure::new(|| {
        REAP_SCHEDULED.with(|f| f.set(false));
        reap_settled();
    });
}

pub(crate) fn schedule_deferred_reap() {
    if REAP_SCHEDULED.with(|f| f.replace(true)) {
        return;
    }
    REAP_CLOSURE.with(|cb| wasm_js::nve_web_cam_schedule_reap(cb.as_ref()));
}

pub(crate) struct ActiveOpGuard(pub(crate) u64);
impl Drop for ActiveOpGuard {
    fn drop(&mut self) {
        if PENDING_OPS.with(|s| s.borrow_mut().leave(self.0, true)) {
            schedule_deferred_reap();
        }
    }
}

struct ActiveWatcherGuard(u64);
impl Drop for ActiveWatcherGuard {
    fn drop(&mut self) {
        if WATCHERS.with(|s| s.borrow_mut().leave(self.0, false)) {
            schedule_deferred_reap();
        }
    }
}

struct ActiveSessionGuard(u32);
impl Drop for ActiveSessionGuard {
    fn drop(&mut self) {
        if SESSION_LISTENERS.with(|s| s.borrow_mut().leave(self.0, false)) {
            schedule_deferred_reap();
        }
    }
}

pub(crate) fn reap_settled() {
    drop(PENDING_OPS.with(|s| s.borrow_mut().reap_deferred()));
    drop(WATCHERS.with(|s| s.borrow_mut().reap_deferred()));
    drop(SESSION_LISTENERS.with(|s| s.borrow_mut().reap_deferred()));
    wasm_capture::reap_recording_closures();
}

pub(crate) fn query_capabilities(instance_id: u64, shared: &WebCameraShared) -> CameraCapabilities {
    let bits = wasm_js::nve_web_cam_capabilities(instance_id as f64);
    let dev_count = shared
        .devices
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .len();
    CameraCapabilities {
        has_camera: (bits & 1) != 0,
        supports_photo: (bits & 2) != 0,
        supports_video_recording: (bits & 4) != 0,
        supports_torch: (bits & 8) != 0,
        supports_multi_cam: dev_count > 1,
        supports_hdr: false,
        supports_raw: false,
        max_concurrent_sessions: if (bits & 1) != 0 { 4 } else { 0 },
    }
}

pub(crate) fn check_permission(include_audio: bool) -> CameraPermissionState {
    CameraPermissionState::from_u8(wasm_js::nve_web_cam_check_permission(include_audio))
        .unwrap_or(CameraPermissionState::NotDetermined)
}

pub(crate) fn attach_watcher(instance_id: u64, shared: Arc<WebCameraShared>) {
    reap_settled();
    let shared_dev_change = Arc::clone(&shared);
    let on_device_change = Closure::<dyn FnMut()>::new(move || {
        WATCHERS.with(|s| s.borrow_mut().enter(instance_id));
        let _guard = ActiveWatcherGuard(instance_id);
        if let Some(sink) = shared_dev_change.event_sink() {
            let _ = emit_camera_device_list_changed(sink, SurfaceToken::NULL);
        }
    });
    let shared_devices = Arc::clone(&shared);
    let on_devices = Closure::<dyn FnMut(String)>::new(move |encoded: String| {
        WATCHERS.with(|s| s.borrow_mut().enter(instance_id));
        let _guard = ActiveWatcherGuard(instance_id);
        shared_devices.update_devices(parse_enumerated_devices(&encoded));
    });
    let shared_int = Arc::clone(&shared);
    let on_interrupted = Closure::<dyn FnMut(u32, u32)>::new(move |session_id: u32, reason: u32| {
        WATCHERS.with(|s| s.borrow_mut().enter(instance_id));
        let _guard = ActiveWatcherGuard(instance_id);
        let owner = shared_int.session_owner(session_id);
        shared_int.mark_session_state(session_id, CameraSessionState::Interrupted);
        if let Some(sink) = shared_int.event_sink() {
            let r = u8::try_from(reason)
                .ok()
                .and_then(CameraInterruptionReason::from_u8)
                .unwrap_or(CameraInterruptionReason::Unknown);
            let _ = emit_camera_interrupted(sink, owner, session_id, r);
            let _ = emit_camera_session_state_changed(
                sink,
                owner,
                session_id,
                CameraSessionState::Interrupted,
            );
        }
    });
    let shared_hide = Arc::clone(&shared);
    let on_page_hide = Closure::<dyn FnMut(u32)>::new(move |session_id: u32| {
        WATCHERS.with(|s| s.borrow_mut().enter(instance_id));
        let _guard = ActiveWatcherGuard(instance_id);
        let removed = shared_hide.remove_session(session_id);
        let owner = removed.as_ref().map_or(SurfaceToken::NULL, |m| m.owner_surface);
        let removed_js = close_session(instance_id, session_id);
        if (removed.is_some() || removed_js)
            && let Some(sink) = shared_hide.event_sink()
        {
            let _ = emit_camera_session_state_changed(
                sink,
                owner,
                session_id,
                CameraSessionState::Closed,
            );
        }
    });
    let dc_js = on_device_change.as_ref().clone();
    let devs_js = on_devices.as_ref().clone();
    let int_js = on_interrupted.as_ref().clone();
    let hide_js = on_page_hide.as_ref().clone();
    let evicted = WATCHERS.with(|s| {
        s.borrow_mut().insert(
            instance_id,
            WatcherSlot {
                _on_device_change: on_device_change,
                _on_devices: on_devices,
                _on_interrupted: on_interrupted,
                _on_page_hide: on_page_hide,
            },
        )
    });
    drop(evicted);
    wasm_js::nve_web_cam_attach_watcher(instance_id as f64, &dc_js, &devs_js, &int_js, &hide_js);
}

pub(crate) fn detach_watcher(instance_id: u64) {
    wasm_js::nve_web_cam_detach_watcher(instance_id as f64);
    wasm_js::nve_web_cam_revoke_urls_for_instance(instance_id as f64);
    drop(WATCHERS.with(|s| s.borrow_mut().remove_or_defer(instance_id)));
}

pub(crate) fn start_request_permission(
    token: u64,
    instance_id: u64,
    owner_surface: SurfaceToken,
    include_audio: bool,
    cb: PendingCameraCallback,
) -> Result<u64, PendingCameraCallback> {
    reap_settled();
    let shared_done = Arc::new(Mutex::new(Some(cb)));
    let done_ok = Arc::clone(&shared_done);
    let on_ok = Closure::<dyn FnMut(String)>::new(move |code: String| {
        PENDING_OPS.with(|s| s.borrow_mut().enter(token));
        let _guard = ActiveOpGuard(token);
        let state = code
            .trim()
            .parse::<u8>()
            .ok()
            .and_then(CameraPermissionState::from_u8)
            .unwrap_or(CameraPermissionState::NotDetermined);
        if let Some(PendingCameraCallback::Permission(f)) =
            done_ok.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            f(Ok(state));
        }
    });
    let done_err = Arc::clone(&shared_done);
    let on_err = Closure::<dyn FnMut(String)>::new(move |name: String| {
        PENDING_OPS.with(|s| s.borrow_mut().enter(token));
        let _guard = ActiveOpGuard(token);
        let status = map_web_camera_error_name(&name);
        if let Some(PendingCameraCallback::Permission(f)) =
            done_err.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            f(Err(status));
        }
    });
    let on_ok_js = on_ok.as_ref().clone();
    let on_err_js = on_err.as_ref().clone();
    let evicted = PENDING_OPS.with(|s| {
        s.borrow_mut().insert(
            token,
            PendingOpSlot {
                instance_id,
                owner_surface,
                session_id: 0,
                on_done: Arc::clone(&shared_done),
                staged_listeners: None,
                _on_ok: on_ok,
                _on_err: on_err,
            },
        )
    });
    drop(evicted);
    if wasm_js::nve_web_cam_request_permission(
        token as f64,
        instance_id as f64,
        include_audio,
        &on_ok_js,
        &on_err_js,
    ) {
        Ok(token)
    } else {
        drop(PENDING_OPS.with(|s| s.borrow_mut().remove_or_defer(token)));
        Err(shared_done
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .expect("unstarted permission callback must exist"))
    }
}

fn extract_requested_dims(config: &CameraSessionConfig) -> (u32, u32, f32) {
    let mut w = 0u32;
    let mut h = 0u32;
    let mut fps = if config.target_fps.is_finite() && config.target_fps > 0.0 {
        config.target_fps
    } else {
        0.0
    };
    for c in &config.constraints {
        match c.kind {
            CameraConstraintKind::VideoResolution if w == 0 && c.target_width > 0 => {
                w = c.target_width;
                h = c.target_height;
            }
            CameraConstraintKind::Fps if fps == 0.0 && c.target_fps > 0.0 => fps = c.target_fps,
            _ => {}
        }
    }
    (w, h, fps)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn start_open_or_configure_session(
    token: u64,
    instance_id: u64,
    owner_surface: SurfaceToken,
    session_id: u32,
    is_configure: bool,
    config: &CameraSessionConfig,
    shared: Arc<WebCameraShared>,
    cb: PendingCameraCallback,
) -> Result<u64, PendingCameraCallback> {
    reap_settled();
    let shared_done = Arc::new(Mutex::new(Some(cb)));
    let (req_w, req_h, req_fps) = extract_requested_dims(config);
    let active = config.active;
    let enable_frame_proc = config.enable_frame_processor;
    let requested_pos = config.position;

    let shared_ok = Arc::clone(&shared);
    let done_ok = Arc::clone(&shared_done);
    let on_ok = Closure::<dyn FnMut(String)>::new(move |meta_str: String| {
        PENDING_OPS.with(|s| s.borrow_mut().enter(token));
        let _guard = ActiveOpGuard(token);
        // Move staged track/frame listeners into SESSION_LISTENERS only after getUserMedia resolves
        // and JS has installed the replacement session (never overwrite live listeners pre-resolve).
        let staged = PENDING_OPS.with(|s| {
            s.borrow_mut()
                .get_mut(token)
                .and_then(|slot| slot.staged_listeners.take())
        });
        if let Some(listeners) = staged {
            let evicted = SESSION_LISTENERS.with(|s| s.borrow_mut().insert(session_id, listeners));
            drop(evicted);
        }
        let p: Vec<&str> = meta_str.split('\t').collect();
        let is_front = p.get(3).is_some_and(|s| *s == "1");
        let state = if active {
            CameraSessionState::Active
        } else {
            CameraSessionState::Ready
        };
        shared_ok.upsert_session(WebSessionMeta {
            session_id,
            owner_surface,
            device_id: p.get(9).copied().unwrap_or("").to_owned(),
            position: if is_front {
                CameraPosition::Front
            } else {
                requested_pos
            },
            width: p.first().and_then(|s| s.parse().ok()).unwrap_or(640),
            height: p.get(1).and_then(|s| s.parse().ok()).unwrap_or(480),
            fps: p.get(2).and_then(|s| s.parse().ok()).unwrap_or(30.0),
            is_front,
            has_torch: p.get(4).is_some_and(|s| *s == "1"),
            min_zoom: p.get(5).and_then(|s| s.parse().ok()).unwrap_or(1.0),
            max_zoom: p.get(6).and_then(|s| s.parse().ok()).unwrap_or(1.0),
            min_ev: p.get(7).and_then(|s| s.parse().ok()).unwrap_or(0.0),
            max_ev: p.get(8).and_then(|s| s.parse().ok()).unwrap_or(0.0),
            active,
            state,
            enable_frame_processor: enable_frame_proc,
        });
        if let Some(sink) = shared_ok.event_sink() {
            let _ = emit_camera_session_state_changed(sink, owner_surface, session_id, state);
        }
        match done_ok.lock().unwrap_or_else(|e| e.into_inner()).take() {
            Some(PendingCameraCallback::OpenSession(f)) => f(Ok(session_id)),
            Some(PendingCameraCallback::ConfigureSession(f)) => f(Ok(())),
            _ => {}
        }
    });

    let done_err = Arc::clone(&shared_done);
    let on_err = Closure::<dyn FnMut(String)>::new(move |name: String| {
        PENDING_OPS.with(|s| s.borrow_mut().enter(token));
        let _guard = ActiveOpGuard(token);
        let status = map_web_camera_error_name(&name);
        match done_err.lock().unwrap_or_else(|e| e.into_inner()).take() {
            Some(PendingCameraCallback::OpenSession(f)) => f(Err(status)),
            Some(PendingCameraCallback::ConfigureSession(f)) => f(Err(status)),
            _ => {}
        }
    });

    let shared_track = Arc::clone(&shared);
    let on_track = Closure::<dyn FnMut(u32, u32)>::new(move |sid: u32, kind: u32| {
        SESSION_LISTENERS.with(|s| s.borrow_mut().enter(sid));
        let _guard = ActiveSessionGuard(sid);
        let Some(sink) = shared_track.event_sink() else {
            return;
        };
        let owner = shared_track.session_owner(sid);
        match kind {
            1 => {
                shared_track.mark_session_state(sid, CameraSessionState::Interrupted);
                let _ = emit_camera_interrupted(
                    sink,
                    owner,
                    sid,
                    CameraInterruptionReason::DeviceDisconnected,
                );
                let _ = emit_camera_session_state_changed(
                    sink,
                    owner,
                    sid,
                    CameraSessionState::Interrupted,
                );
            }
            2 => {
                shared_track.mark_session_state(sid, CameraSessionState::Interrupted);
                let _ = emit_camera_interrupted(
                    sink,
                    owner,
                    sid,
                    CameraInterruptionReason::InUseByAnotherClient,
                );
            }
            3 => {
                shared_track.mark_session_state(sid, CameraSessionState::Active);
                let _ = emit_camera_session_state_changed(
                    sink,
                    owner,
                    sid,
                    CameraSessionState::Active,
                );
            }
            _ => {}
        }
    });

    let shared_frame = Arc::clone(&shared);
    let on_frame = Closure::<dyn FnMut(u32, u32, u32, f64)>::new(
        move |sid: u32, w: u32, h: u32, ts_us: f64| {
            SESSION_LISTENERS.with(|s| s.borrow_mut().enter(sid));
            let _guard = ActiveSessionGuard(sid);
            shared_frame.on_live_frame_tick(sid, w, h, (ts_us.max(0.0) as u64).saturating_mul(1000));
        },
    );

    let on_ok_js = on_ok.as_ref().clone();
    let on_err_js = on_err.as_ref().clone();
    let on_track_js = on_track.as_ref().clone();
    let on_frame_js = on_frame.as_ref().clone();
    let evicted = PENDING_OPS.with(|s| {
        s.borrow_mut().insert(
            token,
            PendingOpSlot {
                instance_id,
                owner_surface,
                session_id,
                on_done: Arc::clone(&shared_done),
                staged_listeners: Some(SessionListenerSlot {
                    instance_id,
                    _on_track: on_track,
                    _on_frame: on_frame,
                }),
                _on_ok: on_ok,
                _on_err: on_err,
            },
        )
    });
    drop(evicted);

    if wasm_js::nve_web_cam_open_session(
        token as f64,
        instance_id as f64,
        session_id,
        is_configure,
        &config.device_id,
        config.position as u8,
        req_w,
        req_h,
        req_fps,
        config.enable_audio,
        enable_frame_proc,
        active,
        &on_ok_js,
        &on_err_js,
        &on_track_js,
        &on_frame_js,
    ) {
        Ok(token)
    } else {
        drop(PENDING_OPS.with(|s| s.borrow_mut().remove_or_defer(token)));
        Err(shared_done
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .expect("unstarted open_session callback must exist"))
    }
}

pub(crate) fn set_active(instance_id: u64, session_id: u32, active: bool) -> bool {
    wasm_js::nve_web_cam_set_active(instance_id as f64, session_id, active)
}

pub(crate) fn close_session(instance_id: u64, session_id: u32) -> bool {
    wasm_capture::remove_recording_closure(session_id);
    let ok = wasm_js::nve_web_cam_close_session(instance_id as f64, session_id);
    drop(SESSION_LISTENERS.with(|s| s.borrow_mut().remove_or_defer(session_id)));
    cancel_ops(CancelFilter::InstanceSession(instance_id, session_id));
    ok
}

pub(crate) fn apply_control(
    instance_id: u64,
    session_id: u32,
    kind: u32,
    v1: f32,
    v2: f32,
) -> Result<(), NveModStatus> {
    let rc = wasm_js::nve_web_cam_apply_control(instance_id as f64, session_id, kind, v1, v2);
    if rc == 0 {
        Ok(())
    } else {
        Err(NveModStatus::from_i32(rc))
    }
}

pub(crate) fn cancel_ops(filter: CancelFilter) {
    let mut targets: Vec<(u64, Arc<Mutex<Option<PendingCameraCallback>>>)> = Vec::new();
    let (_keys, evicted) = PENDING_OPS.with(|s| {
        s.borrow_mut().remove_where(
            |tok, slot| match filter {
                CancelFilter::Instance(inst) => slot.instance_id == inst,
                CancelFilter::InstanceToken(inst, wanted) => {
                    slot.instance_id == inst && tok == wanted
                }
                CancelFilter::InstanceSession(inst, sid) => {
                    slot.instance_id == inst && slot.session_id == sid
                }
                CancelFilter::InstanceSurface(inst, surf) => {
                    slot.instance_id == inst && slot.owner_surface == surf
                }
            },
            |tok, slot| targets.push((tok, Arc::clone(&slot.on_done))),
        )
    });
    let mut to_cancel = Vec::with_capacity(targets.len());
    for (tok, on_done) in targets {
        wasm_js::nve_web_cam_cancel(tok as f64);
        if let Some(cb) = on_done.lock().unwrap_or_else(|e| e.into_inner()).take() {
            to_cancel.push(cb);
        }
    }
    drop(evicted);
    for cb in to_cancel {
        cb.cancel();
    }
}

pub(crate) fn close_sessions_for_instance(instance_id: u64) {
    let ids: Vec<u32> = SESSION_LISTENERS.with(|s| {
        s.borrow()
            .iter()
            .filter_map(|(sid, slot)| (slot.instance_id == instance_id).then_some(*sid))
            .collect()
    });
    for sid in ids {
        close_session(instance_id, sid);
    }
}

pub(crate) fn sync_preview(key: &str, el: &JsValue, session_id: u32, fit: &str, mirror_mode: u8) {
    wasm_js::nve_web_cam_sync_preview(key, el, session_id, fit, mirror_mode);
}

pub(crate) fn detach_preview(key: &str) {
    wasm_js::nve_web_cam_detach_preview(key);
}

pub(crate) fn detach_previews_for_prefix(prefix: &str) {
    wasm_js::nve_web_cam_detach_previews_for_prefix(prefix);
}

pub(crate) fn is_session_front(session_id: u32) -> bool {
    session_id != 0 && wasm_js::nve_web_cam_is_session_front(session_id)
}

pub(crate) fn revoke_url(url: &str) {
    wasm_js::nve_web_cam_revoke_url(url);
}

pub(crate) fn debug_slab_counts() -> CameraSlabCounts {
    let js = wasm_js::nve_web_cam_counts();
    CameraSlabCounts {
        pending_ops: PENDING_OPS.with(|s| s.borrow().len()),
        session_listeners: SESSION_LISTENERS.with(|s| s.borrow().len()),
        recording_progress: wasm_capture::recording_progress_count(),
        watchers: WATCHERS.with(|s| s.borrow().len()),
        js_pending_ops: js.get_index(0) as usize,
        js_sessions: js.get_index(1) as usize,
        js_previews: js.get_index(2) as usize,
        js_watchers: js.get_index(3) as usize,
        js_blob_urls: js.get_index(4) as usize,
    }
}

/// Dev-only E2E probe returning live Rust & JS camera slab counts after reaping settled closures:
/// `[pending_ops, session_listeners, recording_progress, watchers, js_pending_ops, js_sessions,
///   js_previews, js_watchers, js_blob_urls]`.
#[cfg(debug_assertions)]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn nve_camera_debug_slab_counts() -> Vec<u32> {
    reap_settled();
    let c = debug_slab_counts();
    vec![
        c.pending_ops as u32,
        c.session_listeners as u32,
        c.recording_progress as u32,
        c.watchers as u32,
        c.js_pending_ops as u32,
        c.js_sessions as u32,
        c.js_previews as u32,
        c.js_watchers as u32,
        c.js_blob_urls as u32,
    ]
}
