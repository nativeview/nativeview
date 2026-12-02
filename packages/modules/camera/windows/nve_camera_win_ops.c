/* Canonical `NveCameraWinCore` lifecycle, SRWLOCK-synchronized session table, surface-scoped
 * ownership & teardown, cancel tombstone ring, COM/MF helpers, and `NveModCameraHostOps` wiring. */
#include "nve_camera_win_internal.h"

#ifdef _WIN32

#include <stdlib.h>
#include <string.h>

bool nve_win_cam_utf8_to_wide(
    const char* utf8, size_t utf8_len, wchar_t* out_w, size_t out_cap) {
  if (out_w == NULL || out_cap == 0u) return false;
  out_w[0] = L'\0';
  if (utf8 == NULL || utf8_len == 0u) return true;
  if (utf8_len > (size_t)INT_MAX) return false;
  const int needed = MultiByteToWideChar(
      CP_UTF8, MB_ERR_INVALID_CHARS, utf8, (int)utf8_len, NULL, 0);
  if (needed <= 0 || (size_t)needed >= out_cap) return false;
  const int written = MultiByteToWideChar(
      CP_UTF8, MB_ERR_INVALID_CHARS, utf8, (int)utf8_len, out_w, (int)(out_cap - 1u));
  if (written <= 0) {
    out_w[0] = L'\0';
    return false;
  }
  out_w[written] = L'\0';
  return true;
}

size_t nve_win_cam_wide_to_utf8(
    const wchar_t* wide, char* out_utf8, size_t out_cap) {
  if (out_utf8 == NULL || out_cap == 0u) return 0u;
  out_utf8[0] = '\0';
  if (wide == NULL || wide[0] == L'\0') return 0u;
  const int needed = WideCharToMultiByte(
      CP_UTF8, 0, wide, -1, NULL, 0, NULL, NULL);
  if (needed <= 1 || (size_t)needed > out_cap) return 0u;
  const int written = WideCharToMultiByte(
      CP_UTF8, 0, wide, -1, out_utf8, (int)out_cap, NULL, NULL);
  if (written <= 1) {
    out_utf8[0] = '\0';
    return 0u;
  }
  out_utf8[written - 1] = '\0';
  return (size_t)(written - 1);
}

bool nve_win_cam_ensure_com_mf(bool* out_com_inited, bool* out_mf_started) {
  if (out_com_inited != NULL) *out_com_inited = false;
  if (out_mf_started != NULL) *out_mf_started = false;
  HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
  bool com_owned = false;
  if (SUCCEEDED(hr)) {
    com_owned = true;
  } else if (hr != RPC_E_CHANGED_MODE) {
    return false;
  }
  hr = MFStartup(MF_VERSION, MFSTARTUP_FULL);
  if (FAILED(hr)) {
    if (com_owned) CoUninitialize();
    return false;
  }
  if (out_com_inited != NULL) *out_com_inited = com_owned;
  if (out_mf_started != NULL) *out_mf_started = true;
  return true;
}

void nve_win_cam_release_com_mf(bool com_inited, bool mf_started) {
  if (mf_started) {
    (void)MFShutdown();
  }
  if (com_inited) {
    CoUninitialize();
  }
}

NveDirectEventSink nve_win_cam_get_sink(NveCameraWinCore* core) {
  NveDirectEventSink out = {NULL, NULL};
  if (core == NULL) return out;
  AcquireSRWLockShared(&core->lock);
  if (!core->destroyed) out = core->sink;
  ReleaseSRWLockShared(&core->lock);
  return out;
}

void nve_win_cam_get_frame_cb(
    NveCameraWinCore* core, NveCameraWinFrameFn* out_cb, void** out_ctx) {
  if (out_cb != NULL) *out_cb = NULL;
  if (out_ctx != NULL) *out_ctx = NULL;
  if (core == NULL) return;
  AcquireSRWLockShared(&core->lock);
  if (!core->destroyed) {
    if (out_cb != NULL) *out_cb = core->frame_cb;
    if (out_ctx != NULL) *out_ctx = core->frame_ctx;
  }
  ReleaseSRWLockShared(&core->lock);
}

void nve_win_cam_notify_session_closed(NveCameraWinCore* core, uint32_t session_id) {
  if (core == NULL || session_id == 0u) return;
  NveCameraWinSessionClosedFn cb = NULL;
  void* ctx = NULL;
  AcquireSRWLockShared(&core->lock);
  if (!core->destroyed) {
    cb = core->session_closed_cb;
    ctx = core->session_closed_ctx;
  }
  ReleaseSRWLockShared(&core->lock);
  if (cb != NULL) cb(ctx, session_id);
}

uint64_t nve_win_cam_next_frame_seq(NveCameraWinCore* core) {
  if (core == NULL) return 1u;
  const LONGLONG next = InterlockedIncrement64(&core->frame_seq);
  return next > 0 ? (uint64_t)next : 1u;
}

void nve_win_cam_cancel_record(NveCameraWinCore* core, uint64_t request_id) {
  if (core == NULL || request_id == 0u) return;
  AcquireSRWLockExclusive(&core->lock);
  for (uint32_t i = 0u; i < core->cancel_count; ++i) {
    if (core->cancel_ring[i] == request_id) {
      ReleaseSRWLockExclusive(&core->lock);
      return;
    }
  }
  core->cancel_ring[core->cancel_head] = request_id;
  core->cancel_head = (core->cancel_head + 1u) % NVE_WIN_CAM_MAX_CANCEL_TOMBSTONES;
  if (core->cancel_count < NVE_WIN_CAM_MAX_CANCEL_TOMBSTONES) core->cancel_count += 1u;
  ReleaseSRWLockExclusive(&core->lock);
}

bool nve_win_cam_cancel_is_recorded(NveCameraWinCore* core, uint64_t request_id) {
  if (core == NULL || request_id == 0u) return false;
  bool found = false;
  AcquireSRWLockShared(&core->lock);
  for (uint32_t i = 0u; i < core->cancel_count; ++i) {
    if (core->cancel_ring[i] == request_id) {
      found = true;
      break;
    }
  }
  ReleaseSRWLockShared(&core->lock);
  return found;
}

void nve_win_cam_session_acquire(NveWinCameraSession* session) {
  if (session != NULL) {
    InterlockedIncrement(&session->ref_count);
  }
}

void nve_win_cam_session_release(NveWinCameraSession* session) {
  if (session == NULL) return;
  if (InterlockedDecrement(&session->ref_count) == 0) {
    if (session->ring.lock_init) {
      DeleteCriticalSection(&session->ring.lock);
      session->ring.lock_init = false;
    }
    if (session->init_event != NULL) {
      CloseHandle(session->init_event);
      session->init_event = NULL;
    }
    if (session->zoom_ramp.cancel_event != NULL) {
      CloseHandle(session->zoom_ramp.cancel_event);
      session->zoom_ramp.cancel_event = NULL;
    }
    free(session);
  }
}

uint32_t nve_win_cam_session_register(
    NveCameraWinCore* core, NveWinCameraSession* session) {
  if (core == NULL || session == NULL) return 0u;
  AcquireSRWLockExclusive(&core->lock);
  if (core->destroyed || InterlockedCompareExchange(&session->closed, 0, 0) != 0) {
    ReleaseSRWLockExclusive(&core->lock);
    return 0u;
  }
  uint32_t free_slot = NVE_WIN_CAM_MAX_SESSIONS;
  for (uint32_t i = 0u; i < NVE_WIN_CAM_MAX_SESSIONS; ++i) {
    if (core->sessions[i] == NULL) {
      free_slot = i;
      break;
    }
  }
  if (free_slot >= NVE_WIN_CAM_MAX_SESSIONS) {
    ReleaseSRWLockExclusive(&core->lock);
    return 0u;
  }
  uint32_t sid = core->next_session_id++;
  if (sid == 0u) sid = core->next_session_id++;
  session->session_id = sid;
  nve_win_cam_session_acquire(session);
  core->sessions[free_slot] = session;
  ReleaseSRWLockExclusive(&core->lock);
  return sid;
}

NveWinCameraSession* nve_win_cam_session_lookup_for_surface(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id) {
  if (core == NULL || session_id == 0u) return NULL;
  NveWinCameraSession* found = NULL;
  AcquireSRWLockShared(&core->lock);
  if (!core->destroyed) {
    for (uint32_t i = 0u; i < NVE_WIN_CAM_MAX_SESSIONS; ++i) {
      NveWinCameraSession* s = core->sessions[i];
      if (s != NULL && s->session_id == session_id &&
          nve_camera_win_surface_allows(surface, s->surface)) {
        nve_win_cam_session_acquire(s);
        found = s;
        break;
      }
    }
  }
  ReleaseSRWLockShared(&core->lock);
  return found;
}

NveWinCameraSession* nve_win_cam_session_remove_for_surface(
    NveCameraWinCore* core, NveSurfaceToken surface, uint32_t session_id) {
  if (core == NULL || session_id == 0u) return NULL;
  NveWinCameraSession* removed = NULL;
  AcquireSRWLockExclusive(&core->lock);
  for (uint32_t i = 0u; i < NVE_WIN_CAM_MAX_SESSIONS; ++i) {
    NveWinCameraSession* s = core->sessions[i];
    if (s != NULL && s->session_id == session_id &&
        nve_camera_win_surface_allows(surface, s->surface)) {
      core->sessions[i] = NULL;
      removed = s; /* Transfers table reference to caller. */
      break;
    }
  }
  ReleaseSRWLockExclusive(&core->lock);
  return removed;
}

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
  InitializeSRWLock(&core->lock);
  core->next_session_id = 1u;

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
  core->ops.start_recording = &win_op_start_recording;
  core->ops.pause_recording = &win_op_pause_recording;
  core->ops.resume_recording = &win_op_resume_recording;
  core->ops.stop_recording = &win_op_stop_recording;
  core->ops.cancel = &win_op_cancel;
  return core;
}

void nve_camera_win_core_destroy(NveCameraWinCore* core) {
  if (core == NULL) return;
  NveWinCameraSession* active[NVE_WIN_CAM_MAX_SESSIONS];
  uint32_t count = 0u;

  AcquireSRWLockExclusive(&core->lock);
  core->destroyed = true;
  core->sink.sink_ctx = NULL;
  core->sink.emit_fn = NULL;
  core->frame_cb = NULL;
  core->frame_ctx = NULL;
  core->session_closed_cb = NULL;
  core->session_closed_ctx = NULL;
  for (uint32_t i = 0u; i < NVE_WIN_CAM_MAX_SESSIONS; ++i) {
    if (core->sessions[i] != NULL) {
      active[count++] = core->sessions[i];
      core->sessions[i] = NULL;
    }
  }
  ReleaseSRWLockExclusive(&core->lock);

  for (uint32_t i = 0u; i < count; ++i) {
    nve_win_cam_session_close_sync(active[i]);
    nve_win_cam_session_release(active[i]);
  }
  free(core);
}

const NveModCameraHostOps* nve_camera_win_core_get_ops(const NveCameraWinCore* core) {
  return core != NULL ? &core->ops : NULL;
}

void nve_camera_win_core_set_event_sink(NveCameraWinCore* core, NveDirectEventSink sink) {
  if (core == NULL) return;
  AcquireSRWLockExclusive(&core->lock);
  if (!core->destroyed) core->sink = sink;
  ReleaseSRWLockExclusive(&core->lock);
}

void nve_camera_win_core_set_frame_callback(
    NveCameraWinCore* core, NveCameraWinFrameFn cb, void* ctx) {
  if (core == NULL) return;
  AcquireSRWLockExclusive(&core->lock);
  if (!core->destroyed) {
    core->frame_cb = cb;
    core->frame_ctx = cb != NULL ? ctx : NULL;
  }
  ReleaseSRWLockExclusive(&core->lock);
}

void nve_camera_win_core_set_session_closed_callback(
    NveCameraWinCore* core, NveCameraWinSessionClosedFn cb, void* ctx) {
  if (core == NULL) return;
  AcquireSRWLockExclusive(&core->lock);
  if (!core->destroyed) {
    core->session_closed_cb = cb;
    core->session_closed_ctx = cb != NULL ? ctx : NULL;
  }
  ReleaseSRWLockExclusive(&core->lock);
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
  if (!core->destroyed) {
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
  if (!core->destroyed) {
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
  s->ref_count = 1;
  s->core = core;
  s->surface = nve_camera_win_surface_canonical(surface);
  s->headless = true;
  s->width = 1280u;
  s->height = 720u;
  s->current_zoom = 1.0f;
  s->ranges.min_zoom = 1.0f;
  s->ranges.max_zoom = 1.0f;
  InitializeSRWLock(&s->state_lock);

  const uint32_t sid = nve_win_cam_session_register(core, s);
  nve_win_cam_session_release(s);
  if (sid != 0u) {
    const NveDirectEventSink sink = nve_win_cam_get_sink(core);
    if (sink.emit_fn != NULL) {
      (void)nve_mod_camera_push_session_state_changed(
          sink, s->surface, sid, NVE_HYBRID_CAMERA_SESSION_STATE_READY);
    }
  }
  return sid;
}

#endif /* _WIN32 */
