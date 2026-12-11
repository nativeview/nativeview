/* Canonical Linux C11 `NvModCameraHostOps` core lifecycle, event pushing, monotonic condvar
 * helpers, and cancel tombstones. Session lifecycle lives in `session.c`. */
#define _POSIX_C_SOURCE 200809L

#include "internal.h"

#include <stdlib.h>
#include <string.h>
#include <time.h>

uint64_t nv_cam_linux_monotonic_ns(void) {
  struct timespec ts;
  if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) return 0u;
  return (uint64_t)ts.tv_sec * UINT64_C(1000000000) + (uint64_t)ts.tv_nsec;
}

void nv_cam_linux_cond_init_monotonic(pthread_cond_t* cond, bool* out_monotonic) {
  bool mono = false;
#if defined(__linux__)
  pthread_condattr_t attr;
  if (pthread_condattr_init(&attr) == 0) {
    if (pthread_condattr_setclock(&attr, CLOCK_MONOTONIC) == 0 &&
        pthread_cond_init(cond, &attr) == 0) {
      mono = true;
    }
    pthread_condattr_destroy(&attr);
  }
#endif
  if (!mono) pthread_cond_init(cond, NULL);
  if (out_monotonic != NULL) *out_monotonic = mono;
}

int nv_cam_linux_cond_timedwait_ms(
    pthread_cond_t* cond, pthread_mutex_t* lock, bool is_monotonic, uint32_t delay_ms) {
  struct timespec ts;
  const clockid_t clk = is_monotonic ? CLOCK_MONOTONIC : CLOCK_REALTIME;
  if (clock_gettime(clk, &ts) != 0) return -1;
  ts.tv_sec += (time_t)(delay_ms / 1000u);
  ts.tv_nsec += (long)(delay_ms % 1000u) * 1000000L;
  if (ts.tv_nsec >= 1000000000L) {
    ts.tv_sec += 1;
    ts.tv_nsec -= 1000000000L;
  }
  return pthread_cond_timedwait(cond, lock, &ts);
}

static NvDirectEventSink core_get_sink(NvCameraLinuxCore* core) {
  NvDirectEventSink out = {NULL, NULL};
  if (core == NULL) return out;
  pthread_mutex_lock(&core->lock);
  if (!core->destroyed) out = core->sink;
  pthread_mutex_unlock(&core->lock);
  return out;
}

uint64_t nv_cam_linux_core_next_frame_seq(NvCameraLinuxCore* core) {
  if (core == NULL) return 1u;
  return (uint64_t)atomic_fetch_add_explicit(&core->frame_seq, 1u, memory_order_relaxed) + 1u;
}

void nv_cam_linux_core_emit_frame(
    NvCameraLinuxCore* core, uint32_t session_id, const NvVideoFrame* frame) {
  if (core == NULL || frame == NULL || session_id == 0u) return;
  NvCameraLinuxFrameFn cb = NULL;
  void* ctx = NULL;
  pthread_mutex_lock(&core->lock);
  if (!core->destroyed) { cb = core->frame_cb; ctx = core->frame_ctx; }
  pthread_mutex_unlock(&core->lock);
  if (cb != NULL) cb(ctx, session_id, frame);
  else if (frame->release_fn != NULL) frame->release_fn(frame->lease_ctx);
}

void nv_cam_linux_core_emit_session_state(
    NvCameraLinuxCore* core, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraSessionState state) {
  const NvDirectEventSink sink = core_get_sink(core);
  if (sink.emit_fn != NULL) {
    (void)nv_mod_camera_push_session_state_changed(sink, surface, session_id, state);
  }
}

void nv_cam_linux_core_emit_interrupted(
    NvCameraLinuxCore* core, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraInterruptionReason reason) {
  const NvDirectEventSink sink = core_get_sink(core);
  if (sink.emit_fn != NULL) (void)nv_mod_camera_push_interrupted(sink, surface, session_id, reason);
}

void nv_cam_linux_core_emit_recording_progress(
    NvCameraLinuxCore* core, NvSurfaceToken surface, uint32_t session_id,
    uint64_t duration_ms, uint64_t bytes_written) {
  const NvDirectEventSink sink = core_get_sink(core);
  if (sink.emit_fn != NULL) {
    (void)nv_mod_camera_push_recording_progress(sink, surface, session_id, duration_ms,
                                                 bytes_written);
  }
}

void nv_cam_linux_core_emit_error(
    NvCameraLinuxCore* core, NvSurfaceToken surface, uint32_t session_id,
    uint32_t code, const char* message) {
  const NvDirectEventSink sink = core_get_sink(core);
  if (sink.emit_fn != NULL) {
    (void)nv_mod_camera_push_error(sink, surface, session_id, code,
                                    nv_c11_str_view(message != NULL ? message : ""));
  }
}

void nv_cam_linux_core_notify_session_closed(NvCameraLinuxCore* core, uint32_t session_id) {
  if (core == NULL || session_id == 0u) return;
  NvCameraLinuxSessionClosedFn cb = NULL;
  void* ctx = NULL;
  pthread_mutex_lock(&core->lock);
  if (!core->destroyed) { cb = core->session_closed_cb; ctx = core->session_closed_ctx; }
  pthread_mutex_unlock(&core->lock);
  if (cb != NULL) cb(ctx, session_id);
}

static void barcode_tid_push_locked(NvCameraLinuxCore* core) {
  const pthread_t self = pthread_self();
  for (uint32_t i = 0u; i < NV_CAM_LINUX_MAX_INFLIGHT_TIDS; ++i) {
    if (!core->inflight_barcode_used[i]) {
      core->inflight_barcode_tids[i] = self;
      core->inflight_barcode_used[i] = true;
      return;
    }
  }
}

static void barcode_tid_pop_locked(NvCameraLinuxCore* core) {
  const pthread_t self = pthread_self();
  for (uint32_t i = 0u; i < NV_CAM_LINUX_MAX_INFLIGHT_TIDS; ++i) {
    if (core->inflight_barcode_used[i] && pthread_equal(core->inflight_barcode_tids[i], self)) {
      core->inflight_barcode_used[i] = false;
      return;
    }
  }
}

static uint32_t barcode_other_inflight_locked(const NvCameraLinuxCore* core) {
  if (core->inflight_barcode_cb == 0u) return 0u;
  const pthread_t self = pthread_self();
  uint32_t self_count = 0u;
  for (uint32_t i = 0u; i < NV_CAM_LINUX_MAX_INFLIGHT_TIDS; ++i) {
    if (core->inflight_barcode_used[i] && pthread_equal(core->inflight_barcode_tids[i], self)) {
      self_count += 1u;
    }
  }
  return core->inflight_barcode_cb > self_count ? (core->inflight_barcode_cb - self_count) : 0u;
}

void nv_cam_linux_core_notify_barcode_config(
    NvCameraLinuxCore* core,
    uint32_t session_id,
    NvSurfaceToken surface,
    const NvHybridBarcodeScanConfigDecodeView* scan) {
  if (core == NULL || session_id == 0u || scan == NULL) return;
  uint32_t mask = 0u;
  NvC11WireReader r;
  uint32_t count = 0u;
  if (nv_hybrid_camera_barcode_scan_config_formats_iter_init(scan, &r, &count)) {
    for (uint32_t i = 0u; i < count; ++i) {
      NvHybridBarcodeFormat fmt = NV_HYBRID_BARCODE_FORMAT_QR;
      if (nv_hybrid_camera_barcode_scan_config_formats_iter_next(&r, &fmt) && fmt < 32u) {
        mask |= (1u << (uint32_t)fmt);
      }
    }
  }
  NvCameraLinuxBarcodeConfigFn cb = NULL;
  void* ctx = NULL;
  pthread_mutex_lock(&core->lock);
  if (!core->destroyed && core->barcode_config_cb != NULL) {
    cb = core->barcode_config_cb;
    ctx = core->barcode_config_ctx;
    core->inflight_barcode_cb += 1u;
    barcode_tid_push_locked(core);
  }
  pthread_mutex_unlock(&core->lock);
  if (cb != NULL) {
    cb(ctx, session_id, surface, scan->enabled, mask, scan->throttle_ms);
    pthread_mutex_lock(&core->lock);
    if (core->inflight_barcode_cb > 0u) core->inflight_barcode_cb -= 1u;
    barcode_tid_pop_locked(core);
    pthread_cond_broadcast(&core->cb_cond);
    pthread_mutex_unlock(&core->lock);
  }
}

static void core_cancel_record(NvCameraLinuxCore* core, uint64_t request_id) {
  if (core == NULL || request_id == 0u) return;
  pthread_mutex_lock(&core->lock);
  for (uint32_t i = 0u; i < core->cancel_count; ++i) {
    if (core->cancel_ring[i] == request_id) { pthread_mutex_unlock(&core->lock); return; }
  }
  core->cancel_ring[core->cancel_head] = request_id;
  core->cancel_head = (core->cancel_head + 1u) % NV_CAM_LINUX_MAX_CANCEL_TOMBSTONES;
  if (core->cancel_count < NV_CAM_LINUX_MAX_CANCEL_TOMBSTONES) core->cancel_count += 1u;
  pthread_mutex_unlock(&core->lock);
}

bool nv_cam_linux_core_cancel_is_recorded(NvCameraLinuxCore* core, uint64_t request_id) {
  if (core == NULL || request_id == 0u) return false;
  bool found = false;
  pthread_mutex_lock(&core->lock);
  for (uint32_t i = 0u; i < core->cancel_count; ++i) {
    if (core->cancel_ring[i] == request_id) { found = true; break; }
  }
  pthread_mutex_unlock(&core->lock);
  return found;
}

static int32_t op_get_video_effects(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id, NvBytesSink on_ok, void* ok_ctx) {
  if (on_ok == NULL) return NV_MOD_INVALID_ARG;
  NvCameraLinuxCore* core = (NvCameraLinuxCore*)host_ctx;
  if (core == NULL) return NV_MOD_NOT_FOUND;
  if (session_id != 0u) {
    NvCamLinuxSession* s = nv_cam_linux_core_find_session(core, surface, session_id);
    if (s == NULL) return NV_MOD_NOT_FOUND;
    nv_cam_linux_session_release(s);
  }
  NvHybridCameraVideoEffectsStateEncodeView zero;
  memset(&zero, 0, sizeof(zero));
  return nv_mod_camera_get_video_effects_reply(on_ok, ok_ctx, &zero);
}

static void op_cancel(void* host_ctx, NvSurfaceToken surface, uint64_t request_id) {
  (void)surface;
  core_cancel_record((NvCameraLinuxCore*)host_ctx, request_id);
}

/* ---------------- Public `NvCameraLinuxCore` API ---------------- */

NvCameraLinuxCore* nv_camera_linux_core_create(void) {
  NvCameraLinuxCore* core = (NvCameraLinuxCore*)calloc(1u, sizeof(*core));
  if (core == NULL) return NULL;
  pthread_mutex_init(&core->lock, NULL);
  pthread_cond_init(&core->cb_cond, NULL);
  atomic_init(&core->frame_seq, 0u);
  atomic_init(&core->portal_granted, false);
  core->next_session_id = 1u;
  core->cached_permission = NV_HYBRID_CAMERA_PERMISSION_STATE_NOT_DETERMINED;

  nv_mod_camera_init_host_ops(&core->ops, core);
  core->ops.on_surface_teardown = &nv_cam_linux_op_on_surface_teardown;
  core->ops.capabilities = &nv_cam_linux_op_capabilities;
  core->ops.check_permission = &nv_cam_linux_op_check_permission;
  core->ops.request_permission = &nv_cam_linux_op_request_permission;
  core->ops.list_devices = &nv_cam_linux_op_list_devices;
  core->ops.list_formats = &nv_cam_linux_op_list_formats;
  core->ops.open_session = &nv_cam_linux_op_open_session;
  core->ops.configure_session = &nv_cam_linux_op_configure_session;
  core->ops.set_active = &nv_cam_linux_op_set_active;
  core->ops.close_session = &nv_cam_linux_op_close_session;
  core->ops.set_zoom = &nv_cam_linux_op_set_zoom;
  core->ops.set_torch = &nv_cam_linux_op_set_torch;
  core->ops.focus_point = &nv_cam_linux_op_focus_point;
  core->ops.set_exposure_bias = &nv_cam_linux_op_set_exposure_bias;
  core->ops.ramp_zoom = &nv_cam_linux_op_ramp_zoom;
  core->ops.cancel_zoom_ramp = &nv_cam_linux_op_cancel_zoom_ramp;
  core->ops.set_manual_exposure = &nv_cam_linux_op_set_manual_exposure;
  core->ops.set_white_balance = &nv_cam_linux_op_set_white_balance;
  core->ops.set_3a_lock = &nv_cam_linux_op_set_3a_lock;
  core->ops.take_photo = &nv_cam_linux_op_take_photo;
  core->ops.take_snapshot = &nv_cam_linux_op_take_snapshot;
  core->ops.start_recording = &nv_cam_linux_op_start_recording;
  core->ops.pause_recording = &nv_cam_linux_op_pause_recording;
  core->ops.resume_recording = &nv_cam_linux_op_resume_recording;
  core->ops.stop_recording = &nv_cam_linux_op_stop_recording;
  core->ops.get_video_effects = &op_get_video_effects;
  core->ops.cancel = &op_cancel;
  return core;
}

void nv_camera_linux_core_destroy(NvCameraLinuxCore* core) {
  if (core == NULL) return;
  NvCamLinuxSession* active[NV_CAM_LINUX_MAX_SESSIONS];
  pthread_mutex_lock(&core->lock);
  core->destroyed = true;
  core->sink = (NvDirectEventSink){NULL, NULL};
  core->frame_cb = NULL; core->frame_ctx = NULL;
  core->session_closed_cb = NULL; core->session_closed_ctx = NULL;
  core->barcode_config_cb = NULL; core->barcode_config_ctx = NULL;
  while (barcode_other_inflight_locked(core) > 0u) {
    pthread_cond_wait(&core->cb_cond, &core->lock);
  }
  const size_t count = core->session_count;
  for (size_t i = 0u; i < count; ++i) {
    active[i] = core->sessions[i];
    core->sessions[i] = NULL;
  }
  core->session_count = 0u;
  NvCamLinuxPortalGate* gate = core->portal_gate;
  core->portal_gate = NULL;
  pthread_mutex_unlock(&core->lock);

  nv_cam_linux_portal_gate_destroy(gate);
  for (size_t i = 0u; i < count; ++i) {
    nv_cam_linux_session_begin_close(active[i]);
    nv_cam_linux_session_release(active[i]);
  }
  pthread_cond_destroy(&core->cb_cond);
  pthread_mutex_destroy(&core->lock);
  free(core);
}

const NvModCameraHostOps* nv_camera_linux_core_get_ops(const NvCameraLinuxCore* core) {
  return core != NULL ? &core->ops : NULL;
}

void nv_camera_linux_core_set_event_sink(NvCameraLinuxCore* core, NvDirectEventSink sink) {
  if (core == NULL) return;
  pthread_mutex_lock(&core->lock);
  if (!core->destroyed) core->sink = sink;
  pthread_mutex_unlock(&core->lock);
}

void nv_camera_linux_core_set_frame_callback(
    NvCameraLinuxCore* core, NvCameraLinuxFrameFn cb, void* ctx) {
  if (core == NULL) return;
  pthread_mutex_lock(&core->lock);
  if (!core->destroyed) { core->frame_cb = cb; core->frame_ctx = cb != NULL ? ctx : NULL; }
  pthread_mutex_unlock(&core->lock);
}

void nv_camera_linux_core_set_session_closed_callback(
    NvCameraLinuxCore* core, NvCameraLinuxSessionClosedFn cb, void* ctx) {
  if (core == NULL) return;
  pthread_mutex_lock(&core->lock);
  if (!core->destroyed) {
    core->session_closed_cb = cb;
    core->session_closed_ctx = cb != NULL ? ctx : NULL;
  }
  pthread_mutex_unlock(&core->lock);
}

void nv_camera_linux_core_set_barcode_config_callback(
    NvCameraLinuxCore* core, NvCameraLinuxBarcodeConfigFn cb, void* ctx) {
  if (core == NULL) return;
  pthread_mutex_lock(&core->lock);
  if (!core->destroyed) {
    core->barcode_config_cb = cb;
    core->barcode_config_ctx = cb != NULL ? ctx : NULL;
    while (barcode_other_inflight_locked(core) > 0u) {
      pthread_cond_wait(&core->cb_cond, &core->lock);
    }
  }
  pthread_mutex_unlock(&core->lock);
}

void nv_camera_linux_core_set_min_disk_bytes(
    NvCameraLinuxCore* core, uint64_t min_start_bytes, uint64_t min_stop_bytes) {
  if (core == NULL) return;
  pthread_mutex_lock(&core->lock);
  core->min_start_disk_bytes = min_start_bytes;
  core->min_stop_disk_bytes = min_stop_bytes;
  pthread_mutex_unlock(&core->lock);
}
