//! Camera lifecycle wiring: mount hydration, Direct-FFI OS event subscriptions, unmount release.

use nativeview_app::{DirectHostHandle, use_direct_event, use_direct_session_event};
use nativeview_camera::{
    CameraSessionState, EVENT_DEVICE_LIST_CHANGED, EVENT_ERROR, EVENT_INTERRUPTED,
    EVENT_RECORDING_PROGRESS, EVENT_SESSION_STATE_CHANGED, EVENT_THERMAL_STATE_CHANGED,
    EVENT_VIDEO_EFFECTS_CHANGED, NV_MOD_CAMERA_SERVICE_ID, decode_camera_error,
    decode_camera_interrupted, decode_camera_recording_progress,
    decode_camera_session_state_changed, decode_camera_thermal_state_changed,
    decode_camera_video_effects_changed,
};
use nativeview_reactive::{create_effect, on_cleanup, untrack};

use crate::actions::refresh_host_inventory;
use crate::format::{format_camera_error, interruption_label, session_state_label, thermal_label};
use crate::state::{CameraDemoSignals, CameraLifetime, invoke_camera};

/// Hydrates inventory on mount / host rebind, subscribes to every camera OS event for the active
/// session, and releases pending requests, the session, and Web blob URLs on unmount.
pub fn use_camera_lifecycle(
    host: &DirectHostHandle,
    signals: &CameraDemoSignals,
    life: &CameraLifetime,
) {
    // Hydrate capabilities, permissions, and devices on mount / host rebind.
    let h_hydrate = host.clone();
    let s_hydrate = signals.clone();
    let l_hydrate = life.clone();
    create_effect(move || {
        let _rev = h_hydrate.binding_revision();
        untrack(|| {
            if refresh_host_inventory(&h_hydrate, &s_hydrate) {
                l_hydrate.remember_host(&h_hydrate);
            }
        });
    });

    let active_sid_filter = {
        let s = signals.clone();
        move || {
            let sid = s.session_id.get();
            (sid != 0).then_some(sid)
        }
    };

    // Subscribe to live per-session recording progress telemetry.
    let rec_prog_sig = signals.clone();
    use_direct_session_event(
        NV_MOD_CAMERA_SERVICE_ID,
        EVENT_RECORDING_PROGRESS,
        active_sid_filter.clone(),
        move |payload| {
            if let Ok(ev) = decode_camera_recording_progress(payload) {
                rec_prog_sig.recording_summary.set(format!(
                    "Recording live · session #{} · {}ms · {} B",
                    ev.session_id, ev.duration_ms, ev.bytes_written
                ));
            }
        },
    );

    // Subscribe to session lifecycle transitions.
    let state_sig = signals.clone();
    let state_life = life.clone();
    let state_host = host.clone();
    use_direct_session_event(
        NV_MOD_CAMERA_SERVICE_ID,
        EVENT_SESSION_STATE_CHANGED,
        active_sid_filter.clone(),
        move |payload| {
            if let Ok(ev) = decode_camera_session_state_changed(payload) {
                state_sig.session_state.set(ev.state);
                state_sig
                    .stream_paused
                    .set(ev.state == CameraSessionState::Ready);
                if ev.state == CameraSessionState::Closed {
                    state_life.set_active_session(0);
                    state_sig.session_id.set(0);
                    state_sig.reset_transient_session_flags();
                    let _ = invoke_camera(&state_host, |c| {
                        if let Ok(fx) = c.get_video_effects(0) {
                            state_sig.video_effects.set(fx);
                        }
                    });
                }
                state_sig.set_event(format!(
                    "Session #{} state → {}",
                    ev.session_id,
                    session_state_label(ev.state)
                ));
            }
        },
    );

    // Subscribe to OS interruptions (backgrounded, hardware in use, system pressure).
    let int_sig = signals.clone();
    use_direct_session_event(
        NV_MOD_CAMERA_SERVICE_ID,
        EVENT_INTERRUPTED,
        active_sid_filter,
        move |payload| {
            if let Ok(ev) = decode_camera_interrupted(payload) {
                int_sig.session_state.set(CameraSessionState::Interrupted);
                int_sig.set_event(format!(
                    "Interrupted [session #{}]: {}",
                    ev.session_id,
                    interruption_label(ev.reason)
                ));
            }
        },
    );

    // Subscribe to device thermal state changes.
    let therm_sig = signals.clone();
    use_direct_event(
        NV_MOD_CAMERA_SERVICE_ID,
        EVENT_THERMAL_STATE_CHANGED,
        move |payload| {
            if let Ok(ev) = decode_camera_thermal_state_changed(payload) {
                therm_sig.thermal_state.set(ev.state);
                therm_sig.set_event(format!("Thermal pressure → {}", thermal_label(ev.state)));
            }
        },
    );

    // Subscribe to structured pipeline errors (`CameraErrorCode::DiskFull = 1001`, etc.).
    let err_sig = signals.clone();
    use_direct_event(NV_MOD_CAMERA_SERVICE_ID, EVENT_ERROR, move |payload| {
        if let Ok(ev) = decode_camera_error(payload) {
            let formatted = format_camera_error(ev.session_id, ev.code, &ev.message);
            err_sig.set_event(formatted.clone());
            err_sig.set_status(formatted);
        }
    });

    // Subscribe to live OS / Control Center Video Effects state changes.
    let fx_sig = signals.clone();
    use_direct_event(
        NV_MOD_CAMERA_SERVICE_ID,
        EVENT_VIDEO_EFFECTS_CHANGED,
        move |payload| {
            if let Ok(ev) = decode_camera_video_effects_changed(payload) {
                let active_sid = fx_sig.session_id.peek();
                if (active_sid == 0 && ev.session_id == 0)
                    || (active_sid != 0 && ev.session_id == active_sid)
                {
                    fx_sig.video_effects.set(ev.state);
                }
            }
        },
    );

    // Refresh hardware list when external cameras attach/detach.
    let dev_host = host.clone();
    let dev_sig = signals.clone();
    use_direct_event(
        NV_MOD_CAMERA_SERVICE_ID,
        EVENT_DEVICE_LIST_CHANGED,
        move |_| {
            if refresh_host_inventory(&dev_host, &dev_sig) {
                dev_sig.set_event("Device list updated from OS");
            }
        },
    );

    // Release pending requests, active session, and Web blob URLs on unmount.
    let drop_host = host.clone();
    let drop_life = life.clone();
    let drop_sid = signals.session_id.raw();
    on_cleanup(move || {
        let sid = drop_sid.get();
        drop_life.cancel_all_and_release(&drop_host, sid);
    });
}
