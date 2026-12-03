/* Canonical Linux C11 `NveModCameraHostOps` core lifecycle, event pushing, monotonic condvar
 * helpers, and cancel tombstones. Session lifecycle lives in `nve_camera_linux_session.c`. */
#define _POSIX_C_SOURCE 200809L

#include "nve_camera_linux_internal.h"

#include <stdlib.h>
#include <string.h>
#include <time.h>

uint64_t nve_cam_linux_monotonic_ns(void) {
  struct timespec ts;
  if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) return 0u;
  return (uint64_t)ts.tv_sec * UINT64_C(1000000000) + (uint64_t)ts.tv_nsec;
}

void nve_cam_linux_cond_init_monotonic(pthread_cond_t* cond, bool* out_monotonic) {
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

int nve_cam_linux_cond_timedwait_ms(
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

static NveDirectEventSink core_get_sink(NveCameraLinuxCore* core) {
  NveDirectEventSink out = {NULL, NULL};
  if (core == NULL) return out;
  pthread_mutex_lock(&core->lock);
  if (!core->destroyed) out = core->sink;
  pthread_mutex_unlock(&core->lock);
  return out;
}

uint64_t nve_cam_linux_core_next_frame_seq(NveCameraLinuxCore* core) {
  if (core == NULL) return 1u;
  return (uint64_t)atomic_fetch_add_explicit(&core->frame_seq, 1u, memory_order_relaxed) + 1u;
}

void nve_cam_linux_core_emit_frame(
    NveCameraLinuxCore* core, uint32_t session_id, const NveVideoFrame* frame) {
  if (core == NULL || frame == NULL || session_id == 0u) return;
  NveCameraLinuxFrameFn cb = NULL;
  void* ctx = NULL;
  pthread_mutex_lock(&core->lock);
  if (!core->destroyed) { cb = core->frame_cb; ctx = core->frame_ctx; }
  pthread_mutex_unlock(&core->lock);
  if (cb != NULL) cb(ctx, session_id, frame);
  else if (frame->release_fn != NULL) frame->release_fn(frame->lease_ctx);
}

void nve_cam_linux_core_emit_session_state(
    NveCameraLinuxCore* core, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraSessionState state) {
  const NveDirectEventSink sink = core_get_sink(core);
  if (sink.emit_fn != NULL) {
    (void)nve_mod_camera_push_session_state_changed(sink, surface, session_id, state);
  }
}

void nve_cam_linux_core_emit_interrupted(
    NveCameraLinuxCore* core, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraInterruptionReason reason) {
  const NveDirectEventSink sink = core_get_sink(core);
  if (sink.emit_fn != NULL) (void)nve_mod_camera_push_interrupted(sink, surface, session_id, reason);
}

void nve_cam_linux_core_emit_recording_progress(
    NveCameraLinuxCore* core, NveSurfaceToken surface, uint32_t session_id,
    uint64_t duration_ms, uint64_t bytes_written) {
  const NveDirectEventSink sink = core_get_sink(core);
  if (sink.emit_fn != NULL) {
    (void)nve_mod_camera_push_recording_progress(sink, surface, session_id, duration_ms,
                                                 bytes_written);
  }
}

void nve_cam_linux_core_emit_error(
    NveCameraLinuxCore* core, NveSurfaceToken surface, uint32_t session_id,
    uint32_t code, const char* message) {
  const NveDirectEventSink sink = core_get_sink(core);
  if (sink.emit_fn != NULL) {
    (void)nve_mod_camera_push_error(sink, surface, session_id, code,
                                    nve_c11_str_view(message != NULL ? message : ""));
  }
}

void nve_cam_linux_core_notify_session_closed(NveCameraLinuxCore* core, uint32_t session_id) {
  if (core == NULL || session_id == 0u) return;
  NveCameraLinuxSessionClosedFn cb = NULL;
  void* ctx = NULL;
  pthread_mutex_lock(&core->lock);
  if (!core->destroyed) { cb = core->session_closed_cb; ctx = core->session_closed_ctx; }
  pthread_mutex_unlock(&core->lock);
  if (cb != NULL) cb(ctx, session_id);
}

static void core_cancel_record(NveCameraLinuxCore* core, uint64_t request_id) {
  if (core == NULL || request_id == 0u) return;
  pthread_mutex_lock(&core->lock);
  for (uint32_t i = 0u; i < core->cancel_count; ++i) {
    if (core->cancel_ring[i] == request_id) { pthread_mutex_unlock(&core->lock); return; }
  }
  core->cancel_ring[core->cancel_head] = request_id;
  core->cancel_head = (core->cancel_head + 1u) % NVE_CAM_LINUX_MAX_CANCEL_TOMBSTONES;
  if (core->cancel_count < NVE_CAM_LINUX_MAX_CANCEL_TOMBSTONES) core->cancel_count += 1u;
  pthread_mutex_unlock(&core->lock);
}

bool nve_cam_linux_core_cancel_is_recorded(NveCameraLinuxCore* core, uint64_t request_id) {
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
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, NveBytesSink on_ok, void* ok_ctx) {
  if (on_ok == NULL) return NVE_MOD_INVALID_ARG;
  NveCameraLinuxCore* core = (NveCameraLinuxCore*)host_ctx;
  if (core == NULL) return NVE_MOD_NOT_FOUND;
  if (session_id != 0u) {
    NveCamLinuxSession* s = nve_cam_linux_core_find_session(core, surface, session_id);
    if (s == NULL) return NVE_MOD_NOT_FOUND;
    nve_cam_linux_session_release(s);
  }
  NveHybridCameraVideoEffectsStateEncodeView zero;
  memset(&zero, 0, sizeof(zero));
  return nve_mod_camera_get_video_effects_reply(on_ok, ok_ctx, &zero);
}

static void op_cancel(void* host_ctx, NveSurfaceToken surface, uint64_t request_id) {
  (void)surface;
  core_cancel_record((NveCameraLinuxCore*)host_ctx, request_id);
}

/* ---------------- Public `NveCameraLinuxCore` API ---------------- */

NveCameraLinuxCore* nve_camera_linux_core_create(void) {
  NveCameraLinuxCore* core = (NveCameraLinuxCore*)calloc(1u, sizeof(*core));
  if (core == NULL) return NULL;
  pthread_mutex_init(&core->lock, NULL);
  atomic_init(&core->frame_seq, 0u);
  atomic_init(&core->portal_granted, false);
  core->next_session_id = 1u;
  core->cached_permission = NVE_HYBRID_CAMERA_PERMISSION_STATE_NOT_DETERMINED;

  nve_mod_camera_init_host_ops(&core->ops, core);
  core->ops.on_surface_teardown = &nve_cam_linux_op_on_surface_teardown;
  core->ops.capabilities = &nve_cam_linux_op_capabilities;
  core->ops.check_permission = &nve_cam_linux_op_check_permission;
  core->ops.request_permission = &nve_cam_linux_op_request_permission;
  core->ops.list_devices = &nve_cam_linux_op_list_devices;
  core->ops.list_formats = &nve_cam_linux_op_list_formats;
  core->ops.open_session = &nve_cam_linux_op_open_session;
  core->ops.configure_session = &nve_cam_linux_op_configure_session;
  core->ops.set_active = &nve_cam_linux_op_set_active;
  core->ops.close_session = &nve_cam_linux_op_close_session;
  core->ops.set_zoom = &nve_cam_linux_op_set_zoom;
  core->ops.set_torch = &nve_cam_linux_op_set_torch;
  core->ops.focus_point = &nve_cam_linux_op_focus_point;
  core->ops.set_exposure_bias = &nve_cam_linux_op_set_exposure_bias;
  core->ops.ramp_zoom = &nve_cam_linux_op_ramp_zoom;
  core->ops.cancel_zoom_ramp = &nve_cam_linux_op_cancel_zoom_ramp;
  core->ops.set_manual_exposure = &nve_cam_linux_op_set_manual_exposure;
  core->ops.set_white_balance = &nve_cam_linux_op_set_white_balance;
  core->ops.set_3a_lock = &nve_cam_linux_op_set_3a_lock;
  core->ops.take_photo = &nve_cam_linux_op_take_photo;
  core->ops.take_snapshot = &nve_cam_linux_op_take_snapshot;
  core->ops.start_recording = &nve_cam_linux_op_start_recording;
  core->ops.pause_recording = &nve_cam_linux_op_pause_recording;
  core->ops.resume_recording = &nve_cam_linux_op_resume_recording;
  core->ops.stop_recording = &nve_cam_linux_op_stop_recording;
  core->ops.get_video_effects = &op_get_video_effects;
  core->ops.cancel = &op_cancel;
  return core;
}

void nve_camera_linux_core_destroy(NveCameraLinuxCore* core) {
  if (core == NULL) return;
  NveCamLinuxSession* active[NVE_CAM_LINUX_MAX_SESSIONS];
  pthread_mutex_lock(&core->lock);
  core->destroyed = true;
  core->sink = (NveDirectEventSink){NULL, NULL};
  core->frame_cb = NULL; core->frame_ctx = NULL;
  core->session_closed_cb = NULL; core->session_closed_ctx = NULL;
  const size_t count = core->session_count;
  for (size_t i = 0u; i < count; ++i) {
    active[i] = core->sessions[i];
    core->sessions[i] = NULL;
  }
  core->session_count = 0u;
  NveCamLinuxPortalGate* gate = core->portal_gate;
  core->portal_gate = NULL;
  pthread_mutex_unlock(&core->lock);

  nve_cam_linux_portal_gate_destroy(gate);
  for (size_t i = 0u; i < count; ++i) {
    nve_cam_linux_session_begin_close(active[i]);
    nve_cam_linux_session_release(active[i]);
  }
  pthread_mutex_destroy(&core->lock);
  free(core);
}

const NveModCameraHostOps* nve_camera_linux_core_get_ops(const NveCameraLinuxCore* core) {
  return core != NULL ? &core->ops : NULL;
}

void nve_camera_linux_core_set_event_sink(NveCameraLinuxCore* core, NveDirectEventSink sink) {
  if (core == NULL) return;
  pthread_mutex_lock(&core->lock);
  if (!core->destroyed) core->sink = sink;
  pthread_mutex_unlock(&core->lock);
}

void nve_camera_linux_core_set_frame_callback(
    NveCameraLinuxCore* core, NveCameraLinuxFrameFn cb, void* ctx) {
  if (core == NULL) return;
  pthread_mutex_lock(&core->lock);
  if (!core->destroyed) { core->frame_cb = cb; core->frame_ctx = cb != NULL ? ctx : NULL; }
  pthread_mutex_unlock(&core->lock);
}

void nve_camera_linux_core_set_session_closed_callback(
    NveCameraLinuxCore* core, NveCameraLinuxSessionClosedFn cb, void* ctx) {
  if (core == NULL) return;
  pthread_mutex_lock(&core->lock);
  if (!core->destroyed) {
    core->session_closed_cb = cb;
    core->session_closed_ctx = cb != NULL ? ctx : NULL;
  }
  pthread_mutex_unlock(&core->lock);
}

void nve_camera_linux_core_set_min_disk_bytes(
    NveCameraLinuxCore* core, uint64_t min_start_bytes, uint64_t min_stop_bytes) {
  if (core == NULL) return;
  pthread_mutex_lock(&core->lock);
  core->min_start_disk_bytes = min_start_bytes;
  core->min_stop_disk_bytes = min_stop_bytes;
  pthread_mutex_unlock(&core->lock);
}
