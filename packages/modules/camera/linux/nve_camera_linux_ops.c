/* Canonical Linux C11 `NveModCameraHostOps` core lifecycle, atomic-refcounted surface-scoped
 * session registry, event pushing, monotonic condvar helpers, and cancel tombstones. */
#define _POSIX_C_SOURCE 200809L

#include "nve_camera_linux_internal.h"

#include <math.h>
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

static void core_notify_session_closed(NveCameraLinuxCore* core, uint32_t session_id) {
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

void nve_cam_linux_session_retain(NveCamLinuxSession* s) {
  if (s != NULL) atomic_fetch_add_explicit(&s->refs, 1u, memory_order_relaxed);
}

void nve_cam_linux_session_release(NveCamLinuxSession* s) {
  if (s == NULL) return;
  if (atomic_fetch_sub_explicit(&s->refs, 1u, memory_order_acq_rel) == 1u) {
    free(s->latest.data);
    pthread_cond_destroy(&s->photo_cond);
    pthread_mutex_destroy(&s->state_lock);
    pthread_cond_destroy(&s->ramp_cond);
    pthread_mutex_destroy(&s->ramp_lock);
    free(s);
  }
}

static void session_begin_close(NveCamLinuxSession* s) {
  if (s == NULL) return;
  atomic_store_explicit(&s->closed, true, memory_order_release);
  nve_cam_linux_session_stop_zoom_ramp(s, true);

  pthread_mutex_lock(&s->state_lock);
  atomic_store_explicit(&s->recording_active, false, memory_order_release);
  NveCamLinuxRecorder* rec = s->recorder;
  s->recorder = NULL;
  const NveCamLinuxBackendVtable* backend = s->backend;
  void* handle = s->backend_handle;
  s->backend_handle = NULL;
  pthread_cond_broadcast(&s->photo_cond);
  pthread_mutex_unlock(&s->state_lock);

  if (rec != NULL) {
    (void)nve_cam_linux_recorder_cancel(rec);
    nve_cam_linux_recorder_release(rec);
  }
  if (backend != NULL && backend->close_stream != NULL && handle != NULL) {
    backend->close_stream(handle);
  }
}

NveCamLinuxSession* nve_cam_linux_core_find_session(
    NveCameraLinuxCore* core, NveSurfaceToken surface, uint32_t session_id) {
  if (core == NULL || session_id == 0u) return NULL;
  pthread_mutex_lock(&core->lock);
  NveCamLinuxSession* found = NULL;
  if (!core->destroyed) {
    for (size_t i = 0u; i < core->session_count; ++i) {
      NveCamLinuxSession* s = core->sessions[i];
      if (s != NULL && s->session_id == session_id &&
          !atomic_load_explicit(&s->closed, memory_order_acquire) &&
          nve_cam_linux_surface_allows_session(surface, s->surface)) {
        nve_cam_linux_session_retain(s);
        found = s;
        break;
      }
    }
  }
  pthread_mutex_unlock(&core->lock);
  return found;
}

static NveCamLinuxSession* core_remove_session(
    NveCameraLinuxCore* core, NveSurfaceToken surface, uint32_t session_id) {
  if (core == NULL || session_id == 0u) return NULL;
  pthread_mutex_lock(&core->lock);
  NveCamLinuxSession* removed = NULL;
  for (size_t i = 0u; i < core->session_count; ++i) {
    NveCamLinuxSession* s = core->sessions[i];
    if (s != NULL && s->session_id == session_id &&
        nve_cam_linux_surface_allows_session(surface, s->surface)) {
      removed = s;
      core->sessions[i] = core->sessions[core->session_count - 1u];
      core->sessions[core->session_count - 1u] = NULL;
      core->session_count -= 1u;
      break;
    }
  }
  pthread_mutex_unlock(&core->lock);
  return removed;
}

static NveCamLinuxSession* session_alloc(NveCameraLinuxCore* core, NveSurfaceToken surface) {
  NveCamLinuxSession* s = (NveCamLinuxSession*)calloc(1u, sizeof(*s));
  if (s == NULL) return NULL;
  atomic_init(&s->refs, 1u);
  s->core = core;
  s->surface = nve_cam_linux_canonicalize_surface(surface);
  atomic_init(&s->closed, false);
  atomic_init(&s->recording_active, false);
  atomic_init(&s->photo_waiters, 0u);
  s->current_zoom = 1.0f; s->target_fps = 30.0f;
  s->device.min_zoom = 1.0f; s->device.max_zoom = 1.0f; s->device.neutral_zoom = 1.0f;
  pthread_mutex_init(&s->state_lock, NULL);
  nve_cam_linux_cond_init_monotonic(&s->photo_cond, &s->photo_cond_monotonic);
  pthread_mutex_init(&s->ramp_lock, NULL);
  nve_cam_linux_cond_init_monotonic(&s->ramp_cond, &s->ramp_cond_monotonic);
  return s;
}

static void apply_initial_controls_locked(
    NveCamLinuxSession* s, const NveHybridCameraSessionConfigDecodeView* cfg) {
  const float lo = s->device.min_zoom > 0.0f ? s->device.min_zoom : 1.0f;
  const float hi = s->device.max_zoom >= lo ? s->device.max_zoom : lo;
  if (isfinite(cfg->zoom) && cfg->zoom > 0.0f) {
    const float clamped = cfg->zoom < lo ? lo : (cfg->zoom > hi ? hi : cfg->zoom);
    s->current_zoom = clamped;
    if (!s->headless && s->backend != NULL && s->backend->set_zoom != NULL &&
        s->backend_handle != NULL) {
      (void)s->backend->set_zoom(s->backend_handle, clamped);
    }
  }
  if (!s->headless && s->backend != NULL && s->backend->set_torch != NULL &&
      s->backend_handle != NULL && nve_hybrid_camera_is_valid_camera_torch_mode(cfg->torch)) {
    (void)s->backend->set_torch(s->backend_handle, cfg->torch);
  }
}

/* ---------------- Session Lifecycle Ops ---------------- */

static void op_on_surface_teardown(void* host_ctx, NveSurfaceToken surface) {
  surface = nve_cam_linux_canonicalize_surface(surface);
  NveCameraLinuxCore* core = (NveCameraLinuxCore*)host_ctx;
  if (core == NULL || nve_cam_linux_surface_is_null(surface)) return;

  NveCamLinuxSession* to_close[NVE_CAM_LINUX_MAX_SESSIONS];
  size_t close_count = 0u;
  pthread_mutex_lock(&core->lock);
  size_t i = 0u;
  while (i < core->session_count) {
    NveCamLinuxSession* s = core->sessions[i];
    if (s != NULL && nve_cam_linux_surface_eq(s->surface, surface)) {
      to_close[close_count++] = s;
      core->sessions[i] = core->sessions[core->session_count - 1u];
      core->sessions[core->session_count - 1u] = NULL;
      core->session_count -= 1u;
    } else {
      i += 1u;
    }
  }
  pthread_mutex_unlock(&core->lock);

  for (size_t k = 0u; k < close_count; ++k) {
    const uint32_t sid = to_close[k]->session_id;
    const NveSurfaceToken tok = to_close[k]->surface;
    session_begin_close(to_close[k]);
    nve_cam_linux_session_release(to_close[k]);
    core_notify_session_closed(core, sid);
    nve_cam_linux_core_emit_session_state(core, tok, sid, NVE_HYBRID_CAMERA_SESSION_STATE_CLOSED);
  }
}

static int32_t op_open_session(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx) {
  NveCameraLinuxCore* core = (NveCameraLinuxCore*)host_ctx;
  if (core == NULL || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveHybridCameraSessionConfigDecodeView cfg;
  if (!nve_hybrid_camera_decode_camera_session_config_exact(config_ptr, config_len, &cfg)) {
    return NVE_MOD_CODEC;
  }
  if (nve_cam_linux_core_cancel_is_recorded(core, request_id)) {
    nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  const NveCamLinuxBackendVtable* backend = nve_cam_linux_select_active_backend(core);
  NveCamLinuxDeviceInfo dev;
  NveCamLinuxFormatCandidate fmt;
  if (backend == NULL || !nve_cam_linux_select_device_and_format(core, backend, &cfg, &dev, &fmt)) {
    nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }
  NveCamLinuxSession* s = session_alloc(core, surface);
  if (s == NULL) {
    nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_INTERNAL_ERROR);
    return NVE_MOD_OK;
  }

  /* Reserve a session ID before opening the stream, but publish `s` ONLY once fully initialized. */
  pthread_mutex_lock(&core->lock);
  if (core->destroyed || core->session_count >= NVE_CAM_LINUX_MAX_SESSIONS) {
    pthread_mutex_unlock(&core->lock);
    nve_cam_linux_session_release(s);
    nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_IO_ERROR);
    return NVE_MOD_OK;
  }
  uint32_t sid = core->next_session_id++;
  if (sid == 0u) sid = core->next_session_id++;
  pthread_mutex_unlock(&core->lock);

  s->session_id = sid;
  s->device = dev;
  s->backend = backend;
  s->width = fmt.width;
  s->height = fmt.height;
  s->target_fps = (isfinite(cfg.target_fps) && cfg.target_fps > 0.0f) ? cfg.target_fps : fmt.max_fps;
  s->hdr_enabled = cfg.enable_hdr && fmt.supports_hdr;
  s->audio_enabled = cfg.enable_audio;

  void* handle = NULL;
  const bool use_portal = nve_cam_linux_portal_is_sandboxed();
  const int32_t rc = backend->open_stream(
      core, s, use_portal, &dev, &fmt, s->target_fps, cfg.active, &handle);
  if (rc != NVE_MOD_OK) {
    session_begin_close(s);
    nve_cam_linux_session_release(s);
    nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, rc);
    return NVE_MOD_OK;
  }

  pthread_mutex_lock(&s->state_lock);
  s->backend_handle = handle;
  s->active = cfg.active;
  apply_initial_controls_locked(s, &cfg);
  pthread_mutex_unlock(&s->state_lock);

  pthread_mutex_lock(&core->lock);
  if (core->destroyed || core->session_count >= NVE_CAM_LINUX_MAX_SESSIONS) {
    pthread_mutex_unlock(&core->lock);
    session_begin_close(s);
    nve_cam_linux_session_release(s);
    nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  core->sessions[core->session_count++] = s;
  const NveSurfaceToken tok = s->surface;
  pthread_mutex_unlock(&core->lock);

  nve_cam_linux_core_emit_session_state(
      core, tok, sid,
      cfg.active ? NVE_HYBRID_CAMERA_SESSION_STATE_ACTIVE : NVE_HYBRID_CAMERA_SESSION_STATE_READY);
  nve_mod_camera_open_session_complete_ok(on_done, done_ctx, request_id, sid);
  return NVE_MOD_OK;
}

static int32_t op_configure_session(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx) {
  NveCameraLinuxCore* core = (NveCameraLinuxCore*)host_ctx;
  if (core == NULL || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveHybridCameraSessionConfigDecodeView cfg;
  if (!nve_hybrid_camera_decode_camera_session_config_exact(config_ptr, config_len, &cfg)) {
    return NVE_MOD_CODEC;
  }
  if (nve_cam_linux_core_cancel_is_recorded(core, request_id)) {
    nve_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  NveCamLinuxSession* s = nve_cam_linux_core_find_session(core, surface, session_id);
  if (s == NULL) {
    nve_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }
  if (s->headless) {
    pthread_mutex_lock(&s->state_lock);
    s->active = cfg.active;
    s->hdr_enabled = cfg.enable_hdr;
    if (isfinite(cfg.target_fps) && cfg.target_fps > 0.0f) s->target_fps = cfg.target_fps;
    apply_initial_controls_locked(s, &cfg);
    const NveSurfaceToken tok = s->surface;
    pthread_mutex_unlock(&s->state_lock);
    nve_cam_linux_session_release(s);
    nve_cam_linux_core_emit_session_state(
        core, tok, session_id,
        cfg.active ? NVE_HYBRID_CAMERA_SESSION_STATE_ACTIVE : NVE_HYBRID_CAMERA_SESSION_STATE_READY);
    nve_mod_camera_configure_session_complete_ok(on_done, done_ctx, request_id);
    return NVE_MOD_OK;
  }

  NveCamLinuxDeviceInfo dev;
  NveCamLinuxFormatCandidate fmt;
  if (s->backend == NULL || !nve_cam_linux_select_device_and_format(core, s->backend, &cfg, &dev, &fmt)) {
    nve_cam_linux_session_release(s);
    nve_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }

  pthread_mutex_lock(&s->state_lock);
  void* old_handle = s->backend_handle;
  s->backend_handle = NULL;
  pthread_mutex_unlock(&s->state_lock);
  if (old_handle != NULL && s->backend->close_stream != NULL) s->backend->close_stream(old_handle);

  void* new_handle = NULL;
  const float fps = (isfinite(cfg.target_fps) && cfg.target_fps > 0.0f) ? cfg.target_fps : fmt.max_fps;
  const bool use_portal = nve_cam_linux_portal_is_sandboxed();
  const int32_t rc = s->backend->open_stream(
      core, s, use_portal, &dev, &fmt, fps, cfg.active, &new_handle);
  if (rc != NVE_MOD_OK) {
    nve_cam_linux_session_release(s);
    nve_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, rc);
    return NVE_MOD_OK;
  }

  pthread_mutex_lock(&s->state_lock);
  if (atomic_load_explicit(&s->closed, memory_order_acquire)) {
    pthread_mutex_unlock(&s->state_lock);
    if (s->backend->close_stream != NULL) s->backend->close_stream(new_handle);
    nve_cam_linux_session_release(s);
    nve_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  void* superseded = s->backend_handle;
  s->device = dev; s->width = fmt.width; s->height = fmt.height;
  s->target_fps = fps; s->hdr_enabled = cfg.enable_hdr && fmt.supports_hdr;
  s->backend_handle = new_handle; s->active = cfg.active;
  apply_initial_controls_locked(s, &cfg);
  const NveSurfaceToken tok = s->surface;
  pthread_mutex_unlock(&s->state_lock);
  if (superseded != NULL && s->backend->close_stream != NULL) s->backend->close_stream(superseded);
  nve_cam_linux_session_release(s);

  nve_cam_linux_core_emit_session_state(
      core, tok, session_id,
      cfg.active ? NVE_HYBRID_CAMERA_SESSION_STATE_ACTIVE : NVE_HYBRID_CAMERA_SESSION_STATE_READY);
  nve_mod_camera_configure_session_complete_ok(on_done, done_ctx, request_id);
  return NVE_MOD_OK;
}

static int32_t op_set_active(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, uint8_t active) {
  NveCameraLinuxCore* core = (NveCameraLinuxCore*)host_ctx;
  if (core == NULL || active > 1u) return NVE_MOD_INVALID_ARG;
  NveCamLinuxSession* s = nve_cam_linux_core_find_session(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  int32_t rc = NVE_MOD_OK;
  const NveCamLinuxBackendVtable* backend = NULL;
  void* handle = NULL;
  pthread_mutex_lock(&s->state_lock);
  if (atomic_load_explicit(&s->closed, memory_order_acquire)) {
    rc = NVE_MOD_NOT_FOUND;
  } else {
    s->active = (active != 0u);
    if (!s->headless && s->backend != NULL && s->backend->set_active != NULL &&
        s->backend_handle != NULL) {
      backend = s->backend; handle = s->backend_handle;
      if (backend->retain_stream != NULL) backend->retain_stream(handle);
    }
  }
  const NveSurfaceToken tok = s->surface;
  pthread_mutex_unlock(&s->state_lock);
  if (handle != NULL) {
    rc = backend->set_active(handle, active != 0u);
    if (backend->release_stream != NULL) backend->release_stream(handle);
  }
  nve_cam_linux_session_release(s);
  if (rc == NVE_MOD_OK) {
    nve_cam_linux_core_emit_session_state(
        core, tok, session_id,
        active != 0u ? NVE_HYBRID_CAMERA_SESSION_STATE_ACTIVE
                     : NVE_HYBRID_CAMERA_SESSION_STATE_READY);
  }
  return rc;
}

static int32_t op_close_session(void* host_ctx, NveSurfaceToken surface, uint32_t session_id) {
  NveCameraLinuxCore* core = (NveCameraLinuxCore*)host_ctx;
  if (core == NULL) return NVE_MOD_INVALID_ARG;
  NveCamLinuxSession* s = core_remove_session(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  const NveSurfaceToken tok = s->surface;
  session_begin_close(s);
  nve_cam_linux_session_release(s);
  core_notify_session_closed(core, session_id);
  nve_cam_linux_core_emit_session_state(core, tok, session_id, NVE_HYBRID_CAMERA_SESSION_STATE_CLOSED);
  return NVE_MOD_OK;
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
  core->ops.on_surface_teardown = &op_on_surface_teardown;
  core->ops.capabilities = &nve_cam_linux_op_capabilities;
  core->ops.check_permission = &nve_cam_linux_op_check_permission;
  core->ops.request_permission = &nve_cam_linux_op_request_permission;
  core->ops.list_devices = &nve_cam_linux_op_list_devices;
  core->ops.list_formats = &nve_cam_linux_op_list_formats;
  core->ops.open_session = &op_open_session;
  core->ops.configure_session = &op_configure_session;
  core->ops.set_active = &op_set_active;
  core->ops.close_session = &op_close_session;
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
  core->ops.start_recording = &nve_cam_linux_op_start_recording;
  core->ops.pause_recording = &nve_cam_linux_op_pause_recording;
  core->ops.resume_recording = &nve_cam_linux_op_resume_recording;
  core->ops.stop_recording = &nve_cam_linux_op_stop_recording;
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
    session_begin_close(active[i]);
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

uint32_t nve_camera_linux_core_insert_headless_session(
    NveCameraLinuxCore* core, NveSurfaceToken surface) {
  if (core == NULL) return 0u;
  NveCamLinuxSession* s = session_alloc(core, surface);
  if (s == NULL) return 0u;
  s->headless = true; s->width = 640u; s->height = 480u;
  s->device.min_zoom = 1.0f; s->device.max_zoom = 8.0f; s->device.neutral_zoom = 1.0f;
  s->device.min_iso = 50.0f; s->device.max_iso = 3200.0f;
  s->device.min_exposure_duration_ns = 100000u; s->device.max_exposure_duration_ns = 500000000u;
  s->device.supports_manual_3a = true; s->device.supports_wb_gains = true;

  pthread_mutex_lock(&core->lock);
  if (core->destroyed || core->session_count >= NVE_CAM_LINUX_MAX_SESSIONS) {
    pthread_mutex_unlock(&core->lock);
    nve_cam_linux_session_release(s);
    return 0u;
  }
  uint32_t sid = core->next_session_id++;
  if (sid == 0u) sid = core->next_session_id++;
  s->session_id = sid;
  core->sessions[core->session_count++] = s;
  const NveSurfaceToken tok = s->surface;
  pthread_mutex_unlock(&core->lock);

  nve_cam_linux_core_emit_session_state(core, tok, sid, NVE_HYBRID_CAMERA_SESSION_STATE_READY);
  return sid;
}
