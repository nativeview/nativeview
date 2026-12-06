//! `wasm32` photo capture, `MediaRecorder` video recording, and RGBA frame readback helpers.

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use nativeview_abi::codec::ByteReader;
use nativeview_abi::{NvModStatus, SurfaceToken};
use nativeview_camera::{
    emit_camera_error, emit_camera_recording_progress, CapturedPhoto, PhotoCaptureOptions,
    RecordedVideo, RecordingOptions,
};
use nativeview_host_services::ReentrantSlotSlab;
use wasm_bindgen::closure::Closure;

use crate::types::{map_web_camera_error_name, PendingCameraCallback, WebCameraShared};
use crate::wasm::{
    reap_settled, schedule_deferred_reap, ActiveOpGuard, PendingOpSlot, StrClosure, PENDING_OPS,
};
use super::js as wasm_js;
use super::js::capture as wasm_js_capture;

type ProgressClosure = Closure<dyn FnMut(u32, f64, f64)>;

struct RecordingSlot {
    _on_progress: ProgressClosure,
    _on_error: StrClosure,
}

thread_local! {
    static RECORDING_PROGRESS: RefCell<ReentrantSlotSlab<u32, RecordingSlot>> =
        const { RefCell::new(ReentrantSlotSlab::new()) };
}

struct ActiveProgressGuard(u32);
impl Drop for ActiveProgressGuard {
    fn drop(&mut self) {
        if RECORDING_PROGRESS.with(|s| s.borrow_mut().leave(self.0, false)) {
            schedule_deferred_reap();
        }
    }
}

pub(crate) fn reap_recording_closures() {
    drop(RECORDING_PROGRESS.with(|s| s.borrow_mut().reap_deferred()));
}

pub(crate) fn remove_recording_closure(session_id: u32) {
    drop(RECORDING_PROGRESS.with(|s| s.borrow_mut().remove_or_defer(session_id)));
}

pub(crate) fn recording_progress_count() -> usize {
    RECORDING_PROGRESS.with(|s| s.borrow().len())
}

fn start_capture_image(
    token: u64,
    instance_id: u64,
    owner_surface: SurfaceToken,
    session_id: u32,
    quality: u8,
    snapshot_only: bool,
    cb: PendingCameraCallback,
) -> Result<u64, PendingCameraCallback> {
    reap_settled();
    let shared_done = Arc::new(Mutex::new(Some(cb)));
    let done_ok = Arc::clone(&shared_done);
    let on_ok = Closure::<dyn FnMut(String)>::new(move |payload: String| {
        PENDING_OPS.with(|s| s.borrow_mut().enter(token));
        let _guard = ActiveOpGuard(token);
        let p: Vec<&str> = payload.split('\t').collect();
        let ts_ms: u64 = p.get(4).and_then(|s| s.parse().ok()).unwrap_or(1);
        let photo = CapturedPhoto {
            file_path: p.first().copied().unwrap_or("").to_owned(),
            width: p.get(1).and_then(|s| s.parse().ok()).unwrap_or(0),
            height: p.get(2).and_then(|s| s.parse().ok()).unwrap_or(0),
            orientation_deg: 0,
            is_mirrored: p.get(3).is_some_and(|s| *s == "1"),
            timestamp_ns: ts_ms.saturating_mul(1_000_000).max(1),
            raw_file_path: None,
            iso: 0.0,
            exposure_duration_ns: 0,
            aperture_f_number: 0.0,
            focal_length_mm: 0.0,
        };
        if let Some(PendingCameraCallback::TakePhoto(f)) =
            done_ok.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            f(Ok(photo));
        }
    });
    let done_err = Arc::clone(&shared_done);
    let on_err = Closure::<dyn FnMut(String)>::new(move |name: String| {
        PENDING_OPS.with(|s| s.borrow_mut().enter(token));
        let _guard = ActiveOpGuard(token);
        let status = map_web_camera_error_name(&name);
        if let Some(PendingCameraCallback::TakePhoto(f)) =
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
                session_id,
                on_done: Arc::clone(&shared_done),
                staged_listeners: None,
                _on_ok: on_ok,
                _on_err: on_err,
            },
        )
    });
    drop(evicted);
    let started = if snapshot_only {
        wasm_js::nv_web_cam_take_snapshot(
            token as f64,
            instance_id as f64,
            session_id,
            quality,
            &on_ok_js,
            &on_err_js,
        )
    } else {
        wasm_js::nv_web_cam_take_photo(
            token as f64,
            instance_id as f64,
            session_id,
            quality,
            &on_ok_js,
            &on_err_js,
        )
    };
    if started {
        Ok(token)
    } else {
        drop(PENDING_OPS.with(|s| s.borrow_mut().remove_or_defer(token)));
        Err(shared_done
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .expect("unstarted capture callback must exist"))
    }
}

pub(crate) fn start_take_photo(
    token: u64,
    instance_id: u64,
    owner_surface: SurfaceToken,
    session_id: u32,
    opts: &PhotoCaptureOptions,
    cb: PendingCameraCallback,
) -> Result<u64, PendingCameraCallback> {
    start_capture_image(token, instance_id, owner_surface, session_id, opts.quality, false, cb)
}

pub(crate) fn start_take_snapshot(
    token: u64,
    instance_id: u64,
    owner_surface: SurfaceToken,
    session_id: u32,
    quality: u8,
    cb: PendingCameraCallback,
) -> Result<u64, PendingCameraCallback> {
    start_capture_image(token, instance_id, owner_surface, session_id, quality, true, cb)
}

pub(crate) fn start_recording(
    instance_id: u64,
    session_id: u32,
    opts: &RecordingOptions,
    shared: Arc<WebCameraShared>,
) -> Result<(), NvModStatus> {
    reap_settled();
    let shared_prog = Arc::clone(&shared);
    let on_progress = Closure::<dyn FnMut(u32, f64, f64)>::new(
        move |sid: u32, dur_ms: f64, bytes: f64| {
            RECORDING_PROGRESS.with(|s| s.borrow_mut().enter(sid));
            let _guard = ActiveProgressGuard(sid);
            if let Some(owner) = shared_prog.session_owner(sid).filter(|t| !t.is_null())
                && let Some(sink) = shared_prog.event_sink()
            {
                let _ = emit_camera_recording_progress(
                    sink,
                    owner,
                    sid,
                    dur_ms.max(0.0) as u64,
                    bytes.max(0.0) as u64,
                );
            }
        },
    );
    let on_error = Closure::<dyn FnMut(String)>::new(move |name: String| {
        RECORDING_PROGRESS.with(|s| s.borrow_mut().enter(session_id));
        let _guard = ActiveProgressGuard(session_id);
        remove_recording_closure(session_id);
        let status = map_web_camera_error_name(&name);
        if let Some(owner) = shared.session_owner(session_id).filter(|t| !t.is_null())
            && let Some(sink) = shared.event_sink()
        {
            let _ = emit_camera_error(
                sink,
                owner,
                session_id,
                status.as_i32().unsigned_abs(),
                &name,
            );
        }
    });
    let prog_js = on_progress.as_ref().clone();
    let err_js = on_error.as_ref().clone();
    let evicted = RECORDING_PROGRESS.with(|s| {
        s.borrow_mut().insert(
            session_id,
            RecordingSlot {
                _on_progress: on_progress,
                _on_error: on_error,
            },
        )
    });
    drop(evicted);
    let entry = wasm_js::nv_web_cam_session_entry(instance_id as f64, session_id);
    if entry.is_null() || entry.is_undefined() {
        remove_recording_closure(session_id);
        return Err(NvModStatus::NotFound);
    }
    let rc = wasm_js_capture::nv_web_cam_start_recording_entry(
        &entry,
        session_id,
        opts.enable_audio,
        opts.video_bitrate_bps,
        &prog_js,
        &err_js,
    );
    if rc == 0 {
        Ok(())
    } else {
        remove_recording_closure(session_id);
        Err(NvModStatus::from_i32(rc))
    }
}

pub(crate) fn pause_recording(instance_id: u64, session_id: u32) -> Result<(), NvModStatus> {
    let entry = wasm_js::nv_web_cam_session_entry(instance_id as f64, session_id);
    if entry.is_null() || entry.is_undefined() {
        return Err(NvModStatus::NotFound);
    }
    let rc = wasm_js_capture::nv_web_cam_pause_recording_entry(&entry);
    if rc == 0 {
        Ok(())
    } else {
        Err(NvModStatus::from_i32(rc))
    }
}

pub(crate) fn resume_recording(instance_id: u64, session_id: u32) -> Result<(), NvModStatus> {
    let entry = wasm_js::nv_web_cam_session_entry(instance_id as f64, session_id);
    if entry.is_null() || entry.is_undefined() {
        return Err(NvModStatus::NotFound);
    }
    let rc = wasm_js_capture::nv_web_cam_resume_recording_entry(&entry);
    if rc == 0 {
        Ok(())
    } else {
        Err(NvModStatus::from_i32(rc))
    }
}

pub(crate) fn stop_recording(
    token: u64,
    instance_id: u64,
    owner_surface: SurfaceToken,
    session_id: u32,
    cb: PendingCameraCallback,
) -> Result<u64, (NvModStatus, PendingCameraCallback)> {
    reap_settled();
    let shared_done = Arc::new(Mutex::new(Some(cb)));
    let done_ok = Arc::clone(&shared_done);
    let on_ok = Closure::<dyn FnMut(String)>::new(move |payload: String| {
        PENDING_OPS.with(|s| s.borrow_mut().enter(token));
        let _guard = ActiveOpGuard(token);
        remove_recording_closure(session_id);
        let p: Vec<&str> = payload.split('\t').collect();
        let video = RecordedVideo {
            file_path: p.first().copied().unwrap_or("").to_owned(),
            duration_ms: p.get(1).and_then(|s| s.parse().ok()).unwrap_or(0),
            bytes_written: p.get(2).and_then(|s| s.parse().ok()).unwrap_or(0),
            width: p.get(3).and_then(|s| s.parse().ok()).unwrap_or(0),
            height: p.get(4).and_then(|s| s.parse().ok()).unwrap_or(0),
            has_audio: p.get(5).is_some_and(|s| *s == "1"),
        };
        if let Some(PendingCameraCallback::StopRecording(f)) =
            done_ok.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            f(Ok(video));
        }
    });
    let done_err = Arc::clone(&shared_done);
    let on_err = Closure::<dyn FnMut(String)>::new(move |name: String| {
        PENDING_OPS.with(|s| s.borrow_mut().enter(token));
        let _guard = ActiveOpGuard(token);
        remove_recording_closure(session_id);
        let status = map_web_camera_error_name(&name);
        if let Some(PendingCameraCallback::StopRecording(f)) =
            done_err.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            f(Err(status));
        }
    });
    let on_ok_js = on_ok.as_ref().clone();
    let on_err_js = on_err.as_ref().clone();
    // Insert PendingOpSlot BEFORE invoking JS so even an immediate settlement can never leak it.
    let evicted = PENDING_OPS.with(|s| {
        s.borrow_mut().insert(
            token,
            PendingOpSlot {
                instance_id,
                owner_surface,
                session_id,
                on_done: Arc::clone(&shared_done),
                staged_listeners: None,
                _on_ok: on_ok,
                _on_err: on_err,
            },
        )
    });
    drop(evicted);
    let rc = wasm_js::nv_web_cam_stop_recording(
        token as f64,
        instance_id as f64,
        session_id,
        &on_ok_js,
        &on_err_js,
    );
    if rc == 0 {
        Ok(token)
    } else {
        drop(PENDING_OPS.with(|s| s.borrow_mut().remove_or_defer(token)));
        let cb = shared_done
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .expect("unstarted stop_recording callback must exist");
        Err((NvModStatus::from_i32(rc), cb))
    }
}

pub(crate) fn read_frame_rgba(instance_id: u64, session_id: u32) -> Option<(u32, u32, Vec<u8>)> {
    let entry = wasm_js::nv_web_cam_session_entry(instance_id as f64, session_id);
    if entry.is_null() || entry.is_undefined() {
        return None;
    }
    let video = wasm_js::nv_web_cam_ready_video(session_id);
    if video.is_null() || video.is_undefined() {
        return None;
    }
    let arr = wasm_js_capture::nv_web_cam_read_frame_rgba_entry(&entry, &video);
    let len = arr.length() as usize;
    if len <= 8 {
        return None;
    }
    let mut raw = vec![0u8; len];
    arr.copy_to(&mut raw);
    // `[width: u32 LE, height: u32 LE, rgba8...]`.
    let mut r = ByteReader::new(&raw);
    let (w, h) = (r.read_u32().ok()?, r.read_u32().ok()?);
    let px_len = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    if px_len == 0 || r.remaining() != px_len {
        return None;
    }
    Some((w, h, raw.split_off(8)))
}
