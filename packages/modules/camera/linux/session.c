/* Linux camera session registry, refcounting, and session lifecycle ops (`open_session`,
 * `configure_session`, `set_active`, `close_session`, `on_surface_teardown`). */
#define _POSIX_C_SOURCE 200809L

#include "internal.h"

#include <math.h>
#include <stdlib.h>
#include <string.h>

static bool session_config_has_zero_max_photo_dims(
    const NvHybridCameraSessionConfigDecodeView* cfg) {
  return cfg->has_max_photo_dimensions &&
         (cfg->max_photo_dimensions.width == 0u || cfg->max_photo_dimensions.height == 0u);
}

void nv_cam_linux_session_retain(NvCamLinuxSession* s) {
  if (s != NULL) atomic_fetch_add_explicit(&s->refs, 1u, memory_order_relaxed);
}

void nv_cam_linux_session_release(NvCamLinuxSession* s) {
  if (s == NULL) return;
  if (atomic_fetch_sub_explicit(&s->refs, 1u, memory_order_acq_rel) == 1u) {
    if (s->latest.has_frame && s->latest.frame.release_fn != NULL) {
      s->latest.frame.release_fn(s->latest.frame.lease_ctx);
    }
    free(s->latest.mjpeg_data);
    nv_cam_linux_frame_pool_release(s->frame_pool);
    pthread_cond_destroy(&s->photo_cond);
    pthread_mutex_destroy(&s->state_lock);
    pthread_cond_destroy(&s->ramp_cond);
    pthread_mutex_destroy(&s->ramp_lock);
    free(s);
  }
}

void nv_cam_linux_session_begin_close(NvCamLinuxSession* s) {
  if (s == NULL) return;
  atomic_store_explicit(&s->closed, true, memory_order_release);
  atomic_store_explicit(&s->active, false, memory_order_release);
  nv_cam_linux_session_stop_zoom_ramp(s, true);

  bool had_prev = false;
  NvVideoFrame prev;
  memset(&prev, 0, sizeof(prev));
  pthread_mutex_lock(&s->state_lock);
  atomic_store_explicit(&s->recording_active, false, memory_order_release);
  nv_cam_linux_session_clear_latest_locked(s, &prev, &had_prev);
  NvCamLinuxRecorder* rec = s->recorder;
  s->recorder = NULL;
  const NvCamLinuxBackendVtable* backend = s->backend;
  void* handle = s->backend_handle;
  s->backend_handle = NULL;
  pthread_cond_broadcast(&s->photo_cond);
  pthread_mutex_unlock(&s->state_lock);

  if (had_prev && prev.release_fn != NULL) prev.release_fn(prev.lease_ctx);
  if (rec != NULL) {
    (void)nv_cam_linux_recorder_cancel(rec);
    nv_cam_linux_recorder_release(rec);
  }
  if (backend != NULL && backend->close_stream != NULL && handle != NULL) {
    backend->close_stream(handle);
  }
}

NvCamLinuxSession* nv_cam_linux_core_find_session(
    NvCameraLinuxCore* core, NvSurfaceToken surface, uint32_t session_id) {
  if (core == NULL || session_id == 0u) return NULL;
  pthread_mutex_lock(&core->lock);
  NvCamLinuxSession* found = NULL;
  if (!core->destroyed) {
    for (size_t i = 0u; i < core->session_count; ++i) {
      NvCamLinuxSession* s = core->sessions[i];
      if (s != NULL && s->session_id == session_id &&
          !atomic_load_explicit(&s->closed, memory_order_acquire) &&
          nv_cam_linux_surface_allows_session(surface, s->surface)) {
        nv_cam_linux_session_retain(s);
        found = s;
        break;
      }
    }
  }
  pthread_mutex_unlock(&core->lock);
  return found;
}

static NvCamLinuxSession* core_remove_session(
    NvCameraLinuxCore* core, NvSurfaceToken surface, uint32_t session_id) {
  if (core == NULL || session_id == 0u) return NULL;
  pthread_mutex_lock(&core->lock);
  NvCamLinuxSession* removed = NULL;
  for (size_t i = 0u; i < core->session_count; ++i) {
    NvCamLinuxSession* s = core->sessions[i];
    if (s != NULL && s->session_id == session_id &&
        nv_cam_linux_surface_allows_session(surface, s->surface)) {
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

static NvCamLinuxSession* session_alloc(NvCameraLinuxCore* core, NvSurfaceToken surface) {
  NvCamLinuxSession* s = (NvCamLinuxSession*)calloc(1u, sizeof(*s));
  if (s == NULL) return NULL;
  atomic_init(&s->refs, 1u);
  s->core = core;
  s->surface = nv_cam_linux_canonicalize_surface(surface);
  atomic_init(&s->closed, false);
  atomic_init(&s->active, false);
  atomic_init(&s->recording_active, false);
  atomic_init(&s->photo_waiters, 0u);
  s->current_zoom = 1.0f;
  s->target_fps = 30.0f;
  s->device.min_zoom = 1.0f;
  s->device.max_zoom = 1.0f;
  s->device.neutral_zoom = 1.0f;
  pthread_mutex_init(&s->state_lock, NULL);
  nv_cam_linux_cond_init_monotonic(&s->photo_cond, &s->photo_cond_monotonic);
  pthread_mutex_init(&s->ramp_lock, NULL);
  nv_cam_linux_cond_init_monotonic(&s->ramp_cond, &s->ramp_cond_monotonic);
  return s;
}

static void apply_initial_controls_locked(
    NvCamLinuxSession* s, const NvHybridCameraSessionConfigDecodeView* cfg) {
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
      s->backend_handle != NULL && nv_hybrid_camera_is_valid_camera_torch_mode(cfg->torch)) {
    (void)s->backend->set_torch(s->backend_handle, cfg->torch);
  }
}

void nv_cam_linux_op_on_surface_teardown(void* host_ctx, NvSurfaceToken surface) {
  surface = nv_cam_linux_canonicalize_surface(surface);
  NvCameraLinuxCore* core = (NvCameraLinuxCore*)host_ctx;
  if (core == NULL || nv_cam_linux_surface_is_null(surface)) return;

  NvCamLinuxSession* to_close[NV_CAM_LINUX_MAX_SESSIONS];
  size_t close_count = 0u;
  pthread_mutex_lock(&core->lock);
  size_t i = 0u;
  while (i < core->session_count) {
    NvCamLinuxSession* s = core->sessions[i];
    if (s != NULL && nv_cam_linux_surface_eq(s->surface, surface)) {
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
    const NvSurfaceToken tok = to_close[k]->surface;
    nv_cam_linux_session_begin_close(to_close[k]);
    nv_cam_linux_session_release(to_close[k]);
    nv_cam_linux_core_notify_session_closed(core, sid);
    nv_cam_linux_core_emit_session_state(core, tok, sid, NV_HYBRID_CAMERA_SESSION_STATE_CLOSED);
  }
}

int32_t nv_cam_linux_op_open_session(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NvAsyncBytesDone on_done, void* done_ctx) {
  NvCameraLinuxCore* core = (NvCameraLinuxCore*)host_ctx;
  if (core == NULL || on_done == NULL) return NV_MOD_INVALID_ARG;
  NvHybridCameraSessionConfigDecodeView cfg;
  if (!nv_hybrid_camera_decode_camera_session_config_exact(config_ptr, config_len, &cfg)) {
    return NV_MOD_CODEC;
  }
  if (nv_cam_linux_core_cancel_is_recorded(core, request_id)) {
    nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
    return NV_MOD_OK;
  }
  if (session_config_has_zero_max_photo_dims(&cfg)) {
    nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_INVALID_ARG);
    return NV_MOD_OK;
  }
  const NvCamLinuxBackendVtable* backend = nv_cam_linux_select_active_backend(core);
  NvCamLinuxDeviceInfo dev;
  NvCamLinuxFormatCandidate fmt;
  if (backend == NULL || !nv_cam_linux_select_device_and_format(core, backend, &cfg, &dev, &fmt)) {
    nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_NOT_FOUND);
    return NV_MOD_OK;
  }
  NvCamLinuxSession* s = session_alloc(core, surface);
  if (s == NULL) {
    nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_INTERNAL_ERROR);
    return NV_MOD_OK;
  }

  pthread_mutex_lock(&core->lock);
  if (core->destroyed || core->session_count >= NV_CAM_LINUX_MAX_SESSIONS) {
    pthread_mutex_unlock(&core->lock);
    nv_cam_linux_session_release(s);
    nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_IO_ERROR);
    return NV_MOD_OK;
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
  const bool use_portal = nv_cam_linux_portal_is_sandboxed();
  const int32_t rc = backend->open_stream(
      core, s, use_portal, &dev, &fmt, s->target_fps, cfg.active, &handle);
  if (rc != NV_MOD_OK) {
    nv_cam_linux_session_begin_close(s);
    nv_cam_linux_session_release(s);
    nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, rc);
    return NV_MOD_OK;
  }

  pthread_mutex_lock(&s->state_lock);
  s->backend_handle = handle;
  atomic_store_explicit(&s->active, cfg.active, memory_order_release);
  apply_initial_controls_locked(s, &cfg);
  pthread_mutex_unlock(&s->state_lock);

  pthread_mutex_lock(&core->lock);
  if (core->destroyed || core->session_count >= NV_CAM_LINUX_MAX_SESSIONS) {
    pthread_mutex_unlock(&core->lock);
    nv_cam_linux_session_begin_close(s);
    nv_cam_linux_session_release(s);
    nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
    return NV_MOD_OK;
  }
  core->sessions[core->session_count++] = s;
  const NvSurfaceToken tok = s->surface;
  pthread_mutex_unlock(&core->lock);

  nv_cam_linux_core_notify_barcode_config(core, sid, tok, &cfg.barcode_scan);
  nv_cam_linux_core_emit_session_state(
      core, tok, sid,
      cfg.active ? NV_HYBRID_CAMERA_SESSION_STATE_ACTIVE : NV_HYBRID_CAMERA_SESSION_STATE_READY);
  nv_mod_camera_open_session_complete_ok(on_done, done_ctx, request_id, sid);
  return NV_MOD_OK;
}

int32_t nv_cam_linux_op_configure_session(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NvAsyncBytesDone on_done, void* done_ctx) {
  NvCameraLinuxCore* core = (NvCameraLinuxCore*)host_ctx;
  if (core == NULL || on_done == NULL) return NV_MOD_INVALID_ARG;
  NvHybridCameraSessionConfigDecodeView cfg;
  if (!nv_hybrid_camera_decode_camera_session_config_exact(config_ptr, config_len, &cfg)) {
    return NV_MOD_CODEC;
  }
  if (nv_cam_linux_core_cancel_is_recorded(core, request_id)) {
    nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
    return NV_MOD_OK;
  }
  if (session_config_has_zero_max_photo_dims(&cfg)) {
    nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NV_MOD_INVALID_ARG);
    return NV_MOD_OK;
  }
  NvCamLinuxSession* s = nv_cam_linux_core_find_session(core, surface, session_id);
  if (s == NULL) {
    nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NV_MOD_NOT_FOUND);
    return NV_MOD_OK;
  }
  if (s->headless) {
    bool had_prev = false;
    NvVideoFrame prev;
    memset(&prev, 0, sizeof(prev));
    pthread_mutex_lock(&s->state_lock);
    atomic_store_explicit(&s->active, cfg.active, memory_order_release);
    if (!cfg.active) nv_cam_linux_session_clear_latest_locked(s, &prev, &had_prev);
    s->hdr_enabled = cfg.enable_hdr;
    if (isfinite(cfg.target_fps) && cfg.target_fps > 0.0f) s->target_fps = cfg.target_fps;
    apply_initial_controls_locked(s, &cfg);
    const NvSurfaceToken tok = s->surface;
    pthread_mutex_unlock(&s->state_lock);
    if (had_prev && prev.release_fn != NULL) prev.release_fn(prev.lease_ctx);
    nv_cam_linux_session_release(s);
    nv_cam_linux_core_notify_barcode_config(core, session_id, tok, &cfg.barcode_scan);
    nv_cam_linux_core_emit_session_state(
        core, tok, session_id,
        cfg.active ? NV_HYBRID_CAMERA_SESSION_STATE_ACTIVE : NV_HYBRID_CAMERA_SESSION_STATE_READY);
    nv_mod_camera_configure_session_complete_ok(on_done, done_ctx, request_id);
    return NV_MOD_OK;
  }

  NvCamLinuxDeviceInfo dev;
  NvCamLinuxFormatCandidate fmt;
  if (s->backend == NULL || !nv_cam_linux_select_device_and_format(core, s->backend, &cfg, &dev, &fmt)) {
    nv_cam_linux_session_release(s);
    nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NV_MOD_NOT_FOUND);
    return NV_MOD_OK;
  }

  bool had_prev = false;
  NvVideoFrame prev;
  memset(&prev, 0, sizeof(prev));
  pthread_mutex_lock(&s->state_lock);
  void* old_handle = s->backend_handle;
  s->backend_handle = NULL;
  nv_cam_linux_session_clear_latest_locked(s, &prev, &had_prev);
  pthread_mutex_unlock(&s->state_lock);
  if (had_prev && prev.release_fn != NULL) prev.release_fn(prev.lease_ctx);
  if (old_handle != NULL && s->backend->close_stream != NULL) s->backend->close_stream(old_handle);

  void* new_handle = NULL;
  const float fps = (isfinite(cfg.target_fps) && cfg.target_fps > 0.0f) ? cfg.target_fps : fmt.max_fps;
  const bool use_portal = nv_cam_linux_portal_is_sandboxed();
  const int32_t rc = s->backend->open_stream(
      core, s, use_portal, &dev, &fmt, fps, cfg.active, &new_handle);
  if (rc != NV_MOD_OK) {
    nv_cam_linux_session_release(s);
    nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, rc);
    return NV_MOD_OK;
  }

  had_prev = false;
  memset(&prev, 0, sizeof(prev));
  pthread_mutex_lock(&s->state_lock);
  if (atomic_load_explicit(&s->closed, memory_order_acquire)) {
    pthread_mutex_unlock(&s->state_lock);
    if (s->backend->close_stream != NULL) s->backend->close_stream(new_handle);
    nv_cam_linux_session_release(s);
    nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
    return NV_MOD_OK;
  }
  void* superseded = s->backend_handle;
  s->device = dev;
  s->width = fmt.width;
  s->height = fmt.height;
  s->target_fps = fps;
  s->hdr_enabled = cfg.enable_hdr && fmt.supports_hdr;
  s->backend_handle = new_handle;
  atomic_store_explicit(&s->active, cfg.active, memory_order_release);
  if (!cfg.active) nv_cam_linux_session_clear_latest_locked(s, &prev, &had_prev);
  apply_initial_controls_locked(s, &cfg);
  const NvSurfaceToken tok = s->surface;
  pthread_mutex_unlock(&s->state_lock);
  if (had_prev && prev.release_fn != NULL) prev.release_fn(prev.lease_ctx);
  if (superseded != NULL && s->backend->close_stream != NULL) s->backend->close_stream(superseded);
  nv_cam_linux_session_release(s);
  nv_cam_linux_core_notify_barcode_config(core, session_id, tok, &cfg.barcode_scan);
  nv_cam_linux_core_emit_session_state(
      core, tok, session_id,
      cfg.active ? NV_HYBRID_CAMERA_SESSION_STATE_ACTIVE : NV_HYBRID_CAMERA_SESSION_STATE_READY);
  nv_mod_camera_configure_session_complete_ok(on_done, done_ctx, request_id);
  return NV_MOD_OK;
}

int32_t nv_cam_linux_op_set_active(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id, uint8_t active) {
  NvCameraLinuxCore* core = (NvCameraLinuxCore*)host_ctx;
  if (core == NULL || active > 1u) return NV_MOD_INVALID_ARG;
  NvCamLinuxSession* s = nv_cam_linux_core_find_session(core, surface, session_id);
  if (s == NULL) return NV_MOD_NOT_FOUND;
  int32_t rc = NV_MOD_OK;
  const NvCamLinuxBackendVtable* backend = NULL;
  void* handle = NULL;
  bool had_prev = false;
  NvVideoFrame prev;
  memset(&prev, 0, sizeof(prev));
  pthread_mutex_lock(&s->state_lock);
  if (atomic_load_explicit(&s->closed, memory_order_acquire)) {
    rc = NV_MOD_NOT_FOUND;
  } else {
    atomic_store_explicit(&s->active, active != 0u, memory_order_release);
    if (active == 0u) nv_cam_linux_session_clear_latest_locked(s, &prev, &had_prev);
    if (!s->headless && s->backend != NULL && s->backend->set_active != NULL &&
        s->backend_handle != NULL) {
      backend = s->backend;
      handle = s->backend_handle;
      if (backend->retain_stream != NULL) backend->retain_stream(handle);
    }
  }
  const NvSurfaceToken tok = s->surface;
  pthread_mutex_unlock(&s->state_lock);
  if (had_prev && prev.release_fn != NULL) prev.release_fn(prev.lease_ctx);
  if (handle != NULL) {
    rc = backend->set_active(handle, active != 0u);
    if (active == 0u) {
      bool had_post = false;
      NvVideoFrame post;
      memset(&post, 0, sizeof(post));
      pthread_mutex_lock(&s->state_lock);
      if (!atomic_load_explicit(&s->active, memory_order_acquire)) {
        nv_cam_linux_session_clear_latest_locked(s, &post, &had_post);
      }
      pthread_mutex_unlock(&s->state_lock);
      if (had_post && post.release_fn != NULL) post.release_fn(post.lease_ctx);
    }
    if (backend->release_stream != NULL) backend->release_stream(handle);
  }
  nv_cam_linux_session_release(s);
  if (rc == NV_MOD_OK) {
    nv_cam_linux_core_emit_session_state(
        core, tok, session_id,
        active != 0u ? NV_HYBRID_CAMERA_SESSION_STATE_ACTIVE
                     : NV_HYBRID_CAMERA_SESSION_STATE_READY);
  }
  return rc;
}

int32_t nv_cam_linux_op_close_session(void* host_ctx, NvSurfaceToken surface, uint32_t session_id) {
  NvCameraLinuxCore* core = (NvCameraLinuxCore*)host_ctx;
  if (core == NULL) return NV_MOD_INVALID_ARG;
  NvCamLinuxSession* s = core_remove_session(core, surface, session_id);
  if (s == NULL) return NV_MOD_NOT_FOUND;
  const NvSurfaceToken tok = s->surface;
  nv_cam_linux_session_begin_close(s);
  nv_cam_linux_session_release(s);
  nv_cam_linux_core_notify_session_closed(core, session_id);
  nv_cam_linux_core_emit_session_state(core, tok, session_id, NV_HYBRID_CAMERA_SESSION_STATE_CLOSED);
  return NV_MOD_OK;
}

uint32_t nv_camera_linux_core_insert_headless_session(
    NvCameraLinuxCore* core, NvSurfaceToken surface) {
  if (core == NULL) return 0u;
  NvCamLinuxSession* s = session_alloc(core, surface);
  if (s == NULL) return 0u;
  s->headless = true;
  atomic_store_explicit(&s->active, true, memory_order_release);
  s->width = 640u;
  s->height = 480u;
  s->device.min_zoom = 1.0f;
  s->device.max_zoom = 8.0f;
  s->device.neutral_zoom = 1.0f;
  s->device.min_iso = 50.0f;
  s->device.max_iso = 3200.0f;
  s->device.min_exposure_duration_ns = 100000u;
  s->device.max_exposure_duration_ns = 500000000u;
  s->device.supports_manual_3a = true;
  s->device.supports_wb_gains = true;

  pthread_mutex_lock(&core->lock);
  if (core->destroyed || core->session_count >= NV_CAM_LINUX_MAX_SESSIONS) {
    pthread_mutex_unlock(&core->lock);
    nv_cam_linux_session_release(s);
    return 0u;
  }
  uint32_t sid = core->next_session_id++;
  if (sid == 0u) sid = core->next_session_id++;
  s->session_id = sid;
  core->sessions[core->session_count++] = s;
  const NvSurfaceToken tok = s->surface;
  pthread_mutex_unlock(&core->lock);

  nv_cam_linux_core_emit_session_state(core, tok, sid, NV_HYBRID_CAMERA_SESSION_STATE_READY);
  return sid;
}
