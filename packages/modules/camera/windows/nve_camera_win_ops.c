/* `NveModCameraHostOps` vtable wiring, `NveCameraWinCore` public C11 lifecycle, callback-drain
 * setters, surface teardown, and preview attachment entrypoints. */
#include "nve_camera_win_internal.h"

#ifdef _WIN32

#include <stdlib.h>

static void win_op_on_surface_teardown(void* host_ctx, NveSurfaceToken surface) {
  surface = nve_camera_win_surface_canonical(surface);
  if (host_ctx == NULL || surface.surface_id == 0u) return;
  NveCameraWinCore* core = (NveCameraWinCore*)host_ctx;
  NveWinCameraSession* to_close[NVE_WIN_CAM_MAX_SESSIONS];
  uint32_t count = 0u;

  AcquireSRWLockExclusive(&core->lock);
  for (uint32_t i = 0u; i < NVE_WIN_CAM_MAX_SESSIONS; ++i) {
    NveWinCameraSession* s = core->sessions[i];
    if (s != NULL) {
      const NveSurfaceToken owner = nve_camera_win_surface_canonical(s->surface);
      if (owner.surface_id == surface.surface_id && owner.reload_gen == surface.reload_gen) {
        core->sessions[i] = NULL;
        to_close[count++] = s;
      }
    }
  }
  ReleaseSRWLockExclusive(&core->lock);

  for (uint32_t i = 0u; i < count; ++i) {
    nve_win_cam_session_close_sync(to_close[i]);
    nve_win_cam_session_release(to_close[i]);
  }
}

static int32_t win_op_open_session(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx) {
  return nve_win_cam_open_session_impl(
      (NveCameraWinCore*)host_ctx, surface, request_id, config_ptr, config_len, on_done, done_ctx);
}

static int32_t win_op_configure_session(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx) {
  return nve_win_cam_configure_session_impl(
      (NveCameraWinCore*)host_ctx, surface, request_id, session_id, config_ptr, config_len,
      on_done, done_ctx);
}

static int32_t win_op_set_active(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, uint8_t active) {
  return nve_win_cam_set_active_impl((NveCameraWinCore*)host_ctx, surface, session_id, active);
}

static int32_t win_op_close_session(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id) {
  return nve_win_cam_close_session_impl((NveCameraWinCore*)host_ctx, surface, session_id);
}

static int32_t win_op_set_zoom(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float zoom) {
  return nve_win_cam_set_zoom_impl((NveCameraWinCore*)host_ctx, surface, session_id, zoom);
}

static int32_t win_op_set_torch(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, NveHybridCameraTorchMode mode) {
  return nve_win_cam_set_torch_impl((NveCameraWinCore*)host_ctx, surface, session_id, mode);
}

static int32_t win_op_focus_point(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float x, float y) {
  return nve_win_cam_focus_point_impl((NveCameraWinCore*)host_ctx, surface, session_id, x, y);
}

static int32_t win_op_set_exposure_bias(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float ev) {
  return nve_win_cam_set_exposure_bias_impl((NveCameraWinCore*)host_ctx, surface, session_id, ev);
}

static int32_t win_op_ramp_zoom(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float zoom, float rate) {
  return nve_win_cam_ramp_zoom_impl((NveCameraWinCore*)host_ctx, surface, session_id, zoom, rate);
}

static int32_t win_op_cancel_zoom_ramp(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id) {
  return nve_win_cam_cancel_zoom_ramp_impl((NveCameraWinCore*)host_ctx, surface, session_id);
}

static int32_t win_op_set_manual_exposure(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float iso, uint64_t duration_ns) {
  return nve_win_cam_set_manual_exposure_impl(
      (NveCameraWinCore*)host_ctx, surface, session_id, iso, duration_ns);
}

static int32_t win_op_get_video_effects(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, NveBytesSink on_ok, void* ok_ctx) {
  if (on_ok == NULL) return NVE_MOD_INVALID_ARG;
  NveCameraWinCore* core = (NveCameraWinCore*)host_ctx;
  if (core == NULL) return NVE_MOD_NOT_FOUND;
  if (session_id != 0u) {
    NveWinCameraSession* s = nve_win_cam_session_lookup_for_surface(core, surface, session_id);
    if (s == NULL) return NVE_MOD_NOT_FOUND;
    nve_win_cam_session_release(s);
  }
  NveHybridCameraVideoEffectsStateEncodeView zero;
  memset(&zero, 0, sizeof(zero));
  return nve_mod_camera_get_video_effects_reply(on_ok, ok_ctx, &zero);
}

static int32_t win_op_set_white_balance(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraWhiteBalanceMode mode, float temperature_k, float tint) {
  return nve_win_cam_set_white_balance_impl(
      (NveCameraWinCore*)host_ctx, surface, session_id, mode, temperature_k, tint);
}

static int32_t win_op_set_3a_lock(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    uint8_t lock_af, uint8_t lock_ae, uint8_t lock_awb) {
  return nve_win_cam_set_3a_lock_impl(
      (NveCameraWinCore*)host_ctx, surface, session_id, lock_af, lock_ae, lock_awb);
}

static int32_t win_op_take_photo(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx) {
  return nve_win_cam_take_photo_impl(
      (NveCameraWinCore*)host_ctx, surface, request_id, session_id, opts_ptr, opts_len,
      on_done, done_ctx);
}

static int32_t win_op_take_snapshot(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx) {
  return nve_win_cam_take_snapshot_impl(
      (NveCameraWinCore*)host_ctx, surface, request_id, session_id, opts_ptr, opts_len,
      on_done, done_ctx);
}

static int32_t win_op_start_recording(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx) {
  return nve_win_cam_start_recording_impl(
      (NveCameraWinCore*)host_ctx, surface, request_id, session_id, opts_ptr, opts_len,
      on_done, done_ctx);
}

static int32_t win_op_pause_recording(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id) {
  return nve_win_cam_pause_recording_impl((NveCameraWinCore*)host_ctx, surface, session_id);
}

static int32_t win_op_resume_recording(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id) {
  return nve_win_cam_resume_recording_impl((NveCameraWinCore*)host_ctx, surface, session_id);
}

static int32_t win_op_stop_recording(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NveAsyncBytesDone on_done, void* done_ctx) {
  return nve_win_cam_stop_recording_impl(
      (NveCameraWinCore*)host_ctx, surface, request_id, session_id, on_done, done_ctx);
}

static void win_op_cancel(void* host_ctx, NveSurfaceToken surface, uint64_t request_id) {
  (void)surface;
  if (host_ctx == NULL || request_id == 0u) return;
  nve_win_cam_cancel_record((NveCameraWinCore*)host_ctx, request_id);
}

NveCameraWinCore* nve_camera_win_core_create(void) {
  NveCameraWinCore* core = (NveCameraWinCore*)calloc(1u, sizeof(NveCameraWinCore));
  if (core == NULL) return NULL;
  core->ref_count = 1;
  InitializeSRWLock(&core->lock);
  InitializeSRWLock(&core->cb_lock);
  InitializeConditionVariable(&core->cb_cv);
  core->next_session_id = 1u;
  if (SUCCEEDED(MFStartup(MF_VERSION, MFSTARTUP_FULL))) {
    core->mf_started = true;
  }

  nve_mod_camera_init_host_ops(&core->ops, core);
  core->ops.on_surface_teardown = &win_op_on_surface_teardown;
  core->ops.capabilities = &nve_win_cam_capabilities_impl;
  core->ops.check_permission = &nve_win_cam_check_permission_impl;
  core->ops.request_permission = &nve_win_cam_request_permission_impl;
  core->ops.list_devices = &nve_win_cam_list_devices_impl;
  core->ops.list_formats = &nve_win_cam_list_formats_impl;
  core->ops.open_session = &win_op_open_session;
  core->ops.configure_session = &win_op_configure_session;
  core->ops.set_active = &win_op_set_active;
  core->ops.close_session = &win_op_close_session;
  core->ops.set_zoom = &win_op_set_zoom;
  core->ops.set_torch = &win_op_set_torch;
  core->ops.focus_point = &win_op_focus_point;
  core->ops.set_exposure_bias = &win_op_set_exposure_bias;
  core->ops.ramp_zoom = &win_op_ramp_zoom;
  core->ops.cancel_zoom_ramp = &win_op_cancel_zoom_ramp;
  core->ops.set_manual_exposure = &win_op_set_manual_exposure;
  core->ops.set_white_balance = &win_op_set_white_balance;
  core->ops.set_3a_lock = &win_op_set_3a_lock;
  core->ops.take_photo = &win_op_take_photo;
  core->ops.take_snapshot = &win_op_take_snapshot;
  core->ops.start_recording = &win_op_start_recording;
  core->ops.pause_recording = &win_op_pause_recording;
  core->ops.resume_recording = &win_op_resume_recording;
  core->ops.stop_recording = &win_op_stop_recording;
  core->ops.get_video_effects = &win_op_get_video_effects;
  core->ops.cancel = &win_op_cancel;
  return core;
}

void nve_camera_win_core_destroy(NveCameraWinCore* core) {
  if (core == NULL) return;
  NveWinCameraSession* active[NVE_WIN_CAM_MAX_SESSIONS];
  uint32_t count = 0u;

  /* Publish destroyed under BOTH `cb_lock` and `lock` so neither callbacks nor
   * `session_register` can race teardown. */
  AcquireSRWLockExclusive(&core->cb_lock);
  InterlockedExchange(&core->destroyed, 1);
  core->sink.sink_ctx = NULL;
  core->sink.emit_fn = NULL;
  core->frame_cb = NULL;
  core->frame_ctx = NULL;
  core->session_closed_cb = NULL;
  core->session_closed_ctx = NULL;
  while (nve_win_cam_cb_other_inflight(core, 0u) > 0u) {
    SleepConditionVariableSRW(&core->cb_cv, &core->cb_lock, INFINITE, 0u);
  }
  ReleaseSRWLockExclusive(&core->cb_lock);

  AcquireSRWLockExclusive(&core->lock);
  InterlockedExchange(&core->destroyed, 1);
  for (uint32_t i = 0u; i < NVE_WIN_CAM_MAX_SESSIONS; ++i) {
    if (core->sessions[i] != NULL) {
      active[count++] = core->sessions[i];
      core->sessions[i] = NULL;
    }
  }
  const bool need_mf_shutdown = core->mf_started;
  core->mf_started = false;
  ReleaseSRWLockExclusive(&core->lock);

  for (uint32_t i = 0u; i < count; ++i) {
    nve_win_cam_session_close_sync(active[i]);
    nve_win_cam_session_release(active[i]);
  }
  /* Balance `MFStartup` on the caller thread after all sessions/engines/writers are closed. */
  if (need_mf_shutdown) {
    (void)MFShutdown();
  }
  nve_win_cam_core_release(core);
}

const NveModCameraHostOps* nve_camera_win_core_get_ops(const NveCameraWinCore* core) {
  return core != NULL ? &core->ops : NULL;
}

void nve_camera_win_core_set_event_sink(NveCameraWinCore* core, NveDirectEventSink sink) {
  if (core == NULL) return;
  AcquireSRWLockExclusive(&core->cb_lock);
  if (InterlockedCompareExchange(&core->destroyed, 0, 0) == 0) {
    core->sink = sink;
    while (nve_win_cam_cb_other_inflight(core, NVE_WIN_CAM_CB_KIND_SINK) > 0u) {
      SleepConditionVariableSRW(&core->cb_cv, &core->cb_lock, INFINITE, 0u);
    }
  }
  ReleaseSRWLockExclusive(&core->cb_lock);
}

void nve_camera_win_core_set_frame_callback(
    NveCameraWinCore* core, NveCameraWinFrameFn cb, void* ctx) {
  if (core == NULL) return;
  AcquireSRWLockExclusive(&core->cb_lock);
  if (InterlockedCompareExchange(&core->destroyed, 0, 0) == 0) {
    core->frame_cb = cb;
    core->frame_ctx = cb != NULL ? ctx : NULL;
    while (nve_win_cam_cb_other_inflight(core, NVE_WIN_CAM_CB_KIND_FRAME) > 0u) {
      SleepConditionVariableSRW(&core->cb_cv, &core->cb_lock, INFINITE, 0u);
    }
  }
  ReleaseSRWLockExclusive(&core->cb_lock);
}

void nve_camera_win_core_set_session_closed_callback(
    NveCameraWinCore* core, NveCameraWinSessionClosedFn cb, void* ctx) {
  if (core == NULL) return;
  AcquireSRWLockExclusive(&core->cb_lock);
  if (InterlockedCompareExchange(&core->destroyed, 0, 0) == 0) {
    core->session_closed_cb = cb;
    core->session_closed_ctx = cb != NULL ? ctx : NULL;
    while (nve_win_cam_cb_other_inflight(core, NVE_WIN_CAM_CB_KIND_CLOSED) > 0u) {
      SleepConditionVariableSRW(&core->cb_cv, &core->cb_lock, INFINITE, 0u);
    }
  }
  ReleaseSRWLockExclusive(&core->cb_lock);
}

int32_t nve_camera_win_core_attach_preview(
    NveCameraWinCore* core, uint32_t session_id, void* hwnd,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  if (core == NULL || session_id == 0u || hwnd == NULL) return NVE_MOD_INVALID_ARG;
  const NveSurfaceToken any = {0u, 0u};
  NveWinCameraSession* session = nve_win_cam_session_lookup_for_surface(core, any, session_id);
  if (session == NULL) return NVE_MOD_NOT_FOUND;
  const int32_t rc = nve_win_cam_session_attach_preview(
      session, (HWND)hwnd, resize_mode, mirror_mode, orientation_lock);
  nve_win_cam_session_release(session);
  return rc;
}

void nve_camera_win_core_detach_preview(NveCameraWinCore* core, void* hwnd) {
  if (core == NULL || hwnd == NULL) return;
  NveWinCameraSession* snapshot[NVE_WIN_CAM_MAX_SESSIONS];
  uint32_t count = 0u;
  AcquireSRWLockShared(&core->lock);
  if (InterlockedCompareExchange(&core->destroyed, 0, 0) == 0) {
    for (uint32_t i = 0u; i < NVE_WIN_CAM_MAX_SESSIONS; ++i) {
      if (core->sessions[i] != NULL) {
        nve_win_cam_session_acquire(core->sessions[i]);
        snapshot[count++] = core->sessions[i];
      }
    }
  }
  ReleaseSRWLockShared(&core->lock);
  for (uint32_t i = 0u; i < count; ++i) {
    nve_win_cam_session_detach_preview(snapshot[i], (HWND)hwnd);
    nve_win_cam_session_release(snapshot[i]);
  }
}

void nve_camera_win_core_update_preview_layout(
    NveCameraWinCore* core, void* hwnd,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  if (core == NULL || hwnd == NULL) return;
  NveWinCameraSession* snapshot[NVE_WIN_CAM_MAX_SESSIONS];
  uint32_t count = 0u;
  AcquireSRWLockShared(&core->lock);
  if (InterlockedCompareExchange(&core->destroyed, 0, 0) == 0) {
    for (uint32_t i = 0u; i < NVE_WIN_CAM_MAX_SESSIONS; ++i) {
      if (core->sessions[i] != NULL) {
        nve_win_cam_session_acquire(core->sessions[i]);
        snapshot[count++] = core->sessions[i];
      }
    }
  }
  ReleaseSRWLockShared(&core->lock);
  for (uint32_t i = 0u; i < count; ++i) {
    nve_win_cam_session_update_preview(
        snapshot[i], (HWND)hwnd, resize_mode, mirror_mode, orientation_lock);
    nve_win_cam_session_release(snapshot[i]);
  }
}

uint32_t nve_camera_win_core_insert_headless_session(
    NveCameraWinCore* core, NveSurfaceToken surface) {
  if (core == NULL) return 0u;
  NveWinCameraSession* s = (NveWinCameraSession*)calloc(1u, sizeof(NveWinCameraSession));
  if (s == NULL) return 0u;
  const NveSurfaceToken canon = nve_camera_win_surface_canonical(surface);
  s->ref_count = 1;
  s->core = core;
  nve_win_cam_core_acquire(core);
  s->surface = canon;
  s->headless = true;
  s->width = 1280u;
  s->height = 720u;
  s->fps_num = 30u;
  s->fps_den = 1u;
  s->video_subtype = MFVideoFormat_NV12;
  s->sensor_orientation_exif = 1u;
  s->current_zoom = 1.0f;
  s->ranges.min_zoom = 1.0f;
  s->ranges.max_zoom = 1.0f;
  InitializeSRWLock(&s->state_lock);
  InitializeSRWLock(&s->zoom_ramp.op_lock);

  const uint32_t sid = nve_win_cam_session_register(core, s);
  nve_win_cam_session_release(s);
  if (sid != 0u) {
    NveDirectEventSink sink;
    if (nve_win_cam_begin_sink_cb(core, &sink)) {
      (void)nve_mod_camera_push_session_state_changed(
          sink, canon, sid, NVE_HYBRID_CAMERA_SESSION_STATE_READY);
      nve_win_cam_end_sink_cb(core);
    }
  }
  return sid;
}

#endif /* _WIN32 */
