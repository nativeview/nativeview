/* Linux camera control ops (`set_zoom`, `ramp_zoom`, `cancel_zoom_ramp`, `set_torch`,
 * `focus_point`, `set_exposure_bias`, `set_manual_exposure`, `set_white_balance`, `set_3a_lock`),
 * photo/recording op dispatch, and monotonic exponential zoom ramp worker. */
#define _POSIX_C_SOURCE 200809L

#include "nve_camera_linux_internal.h"

#include <math.h>
#include <stdlib.h>
#include <string.h>

/* ---------------- Smooth Exponential Zoom Ramp Thread ---------------- */

static void* zoom_ramp_worker(void* arg) {
  NveCamLinuxSession* s = (NveCamLinuxSession*)arg;
  uint64_t last_tick_ns = 0u;
  pthread_mutex_lock(&s->ramp_lock);
  while (!s->ramp_stop_thread) {
    while (!s->ramp_active && !s->ramp_stop_thread) {
      last_tick_ns = 0u;
      pthread_cond_wait(&s->ramp_cond, &s->ramp_lock);
    }
    if (s->ramp_stop_thread) break;
    const double target = s->ramp_target_zoom;
    const double rate = s->ramp_rate;
    const uint64_t my_gen = s->ramp_gen;
    pthread_mutex_unlock(&s->ramp_lock);

    const uint64_t now_ns = nve_cam_linux_monotonic_ns();
    double dt = 1.0 / 60.0;
    if (last_tick_ns != 0u && now_ns > last_tick_ns) {
      dt = (double)(now_ns - last_tick_ns) * 1e-9;
      if (dt < 0.001) dt = 0.001;
      if (dt > 0.25) dt = 0.25;
    }
    last_tick_ns = now_ns;

    pthread_mutex_lock(&s->state_lock);
    bool ok = false;
    bool done = true;
    if (!atomic_load_explicit(&s->closed, memory_order_acquire)) {
      const double lo_z = (double)(s->device.min_zoom > 0.0f ? s->device.min_zoom : 1.0f);
      const double hi_z = (double)(s->device.max_zoom >= (float)lo_z ? s->device.max_zoom : (float)lo_z);
      double next = (double)s->current_zoom;
      ok = nve_cam_linux_zoom_ramp_step(
          (double)s->current_zoom, target, rate, dt, lo_z, hi_z, &next, &done);
      if (ok) {
        s->current_zoom = (float)next;
        if (!s->headless && s->backend != NULL && s->backend->set_zoom != NULL &&
            s->backend_handle != NULL) {
          (void)s->backend->set_zoom(s->backend_handle, s->current_zoom);
        }
      }
    }
    pthread_mutex_unlock(&s->state_lock);

    pthread_mutex_lock(&s->ramp_lock);
    if ((!ok || done) && s->ramp_gen == my_gen) {
      s->ramp_active = false;
      continue;
    }
    if (!s->ramp_stop_thread && s->ramp_active) {
      (void)nve_cam_linux_cond_timedwait_ms(&s->ramp_cond, &s->ramp_lock, s->ramp_cond_monotonic, 16u);
    }
  }
  pthread_mutex_unlock(&s->ramp_lock);
  return NULL;
}

void nve_cam_linux_session_stop_zoom_ramp(NveCamLinuxSession* s, bool join_thread) {
  if (s == NULL) return;
  pthread_mutex_lock(&s->ramp_lock);
  s->ramp_active = false;
  if (join_thread) s->ramp_stop_thread = true;
  pthread_cond_signal(&s->ramp_cond);
  const bool started = s->ramp_thread_started;
  if (join_thread) s->ramp_thread_started = false;
  pthread_mutex_unlock(&s->ramp_lock);
  if (join_thread && started) (void)pthread_join(s->ramp_thread, NULL);
}

/* ---------------- Controls, Photo, and Recording Ops ---------------- */

int32_t nve_cam_linux_op_set_zoom(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float zoom) {
  if (!isfinite(zoom) || zoom <= 0.0f) return NVE_MOD_INVALID_ARG;
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  nve_cam_linux_session_stop_zoom_ramp(s, false);
  pthread_mutex_lock(&s->state_lock);
  int32_t rc = NVE_MOD_NOT_FOUND;
  if (!atomic_load_explicit(&s->closed, memory_order_acquire)) {
    const float lo = s->device.min_zoom > 0.0f ? s->device.min_zoom : 1.0f;
    const float hi = s->device.max_zoom >= lo ? s->device.max_zoom : lo;
    const float clamped = zoom < lo ? lo : (zoom > hi ? hi : zoom);
    s->current_zoom = clamped;
    rc = NVE_MOD_OK;
    if (!s->headless && s->backend != NULL && s->backend->set_zoom != NULL &&
        s->backend_handle != NULL) {
      rc = s->backend->set_zoom(s->backend_handle, clamped);
    }
  }
  pthread_mutex_unlock(&s->state_lock);
  nve_cam_linux_session_release(s);
  return rc;
}

int32_t nve_cam_linux_op_ramp_zoom(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float zoom, float rate) {
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  float cz = 1.0f, cr = 1.0f;
  pthread_mutex_lock(&s->state_lock);
  const float min_z = s->device.min_zoom;
  const float max_z = s->device.max_zoom;
  pthread_mutex_unlock(&s->state_lock);
  const int32_t vrc = nve_cam_linux_clamp_zoom_ramp_params(zoom, rate, min_z, max_z, &cz, &cr);
  if (vrc != NVE_MOD_OK) { nve_cam_linux_session_release(s); return vrc; }

  int32_t rc = NVE_MOD_OK;
  pthread_mutex_lock(&s->ramp_lock);
  if (s->ramp_stop_thread || atomic_load_explicit(&s->closed, memory_order_acquire)) {
    rc = NVE_MOD_NOT_FOUND;
  } else {
    s->ramp_target_zoom = (double)cz;
    s->ramp_rate = (double)cr;
    s->ramp_gen += 1u;
    s->ramp_active = true;
    if (!s->ramp_thread_started) {
      if (pthread_create(&s->ramp_thread, NULL, &zoom_ramp_worker, s) == 0) {
        s->ramp_thread_started = true;
      } else {
        s->ramp_active = false;
        rc = NVE_MOD_INTERNAL_ERROR;
      }
    }
    if (rc == NVE_MOD_OK) pthread_cond_signal(&s->ramp_cond);
  }
  pthread_mutex_unlock(&s->ramp_lock);
  nve_cam_linux_session_release(s);
  return rc;
}

int32_t nve_cam_linux_op_cancel_zoom_ramp(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id) {
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  nve_cam_linux_session_stop_zoom_ramp(s, false);
  nve_cam_linux_session_release(s);
  return NVE_MOD_OK;
}

int32_t nve_cam_linux_op_set_torch(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, NveHybridCameraTorchMode mode) {
  if (!nve_hybrid_camera_is_valid_camera_torch_mode(mode)) return NVE_MOD_INVALID_ARG;
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  int32_t rc = NVE_MOD_UNSUPPORTED;
  pthread_mutex_lock(&s->state_lock);
  if (atomic_load_explicit(&s->closed, memory_order_acquire)) rc = NVE_MOD_NOT_FOUND;
  else if (s->headless) rc = s->device.has_torch ? NVE_MOD_OK : NVE_MOD_UNSUPPORTED;
  else if (s->backend != NULL && s->backend->set_torch != NULL && s->backend_handle != NULL) {
    rc = s->backend->set_torch(s->backend_handle, mode);
  }
  pthread_mutex_unlock(&s->state_lock);
  nve_cam_linux_session_release(s);
  return rc;
}

int32_t nve_cam_linux_op_focus_point(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float x, float y) {
  if (!isfinite(x) || !isfinite(y) || x < 0.0f || x > 1.0f || y < 0.0f || y > 1.0f) {
    return NVE_MOD_INVALID_ARG;
  }
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  int32_t rc = NVE_MOD_UNSUPPORTED;
  pthread_mutex_lock(&s->state_lock);
  if (atomic_load_explicit(&s->closed, memory_order_acquire)) rc = NVE_MOD_NOT_FOUND;
  else if (s->headless) rc = NVE_MOD_OK;
  else if (s->backend != NULL && s->backend->focus_point != NULL && s->backend_handle != NULL) {
    rc = s->backend->focus_point(s->backend_handle, x, y);
  }
  pthread_mutex_unlock(&s->state_lock);
  nve_cam_linux_session_release(s);
  return rc;
}

int32_t nve_cam_linux_op_set_exposure_bias(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float ev) {
  if (!isfinite(ev)) return NVE_MOD_INVALID_ARG;
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  int32_t rc = NVE_MOD_UNSUPPORTED;
  pthread_mutex_lock(&s->state_lock);
  if (atomic_load_explicit(&s->closed, memory_order_acquire)) rc = NVE_MOD_NOT_FOUND;
  else if (s->headless) rc = NVE_MOD_OK;
  else if (s->backend != NULL && s->backend->set_exposure_bias != NULL &&
           s->backend_handle != NULL) {
    rc = s->backend->set_exposure_bias(s->backend_handle, ev);
  }
  pthread_mutex_unlock(&s->state_lock);
  nve_cam_linux_session_release(s);
  return rc;
}

int32_t nve_cam_linux_op_set_manual_exposure(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float iso, uint64_t duration_ns) {
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  int32_t rc = NVE_MOD_UNSUPPORTED;
  pthread_mutex_lock(&s->state_lock);
  if (atomic_load_explicit(&s->closed, memory_order_acquire)) {
    rc = NVE_MOD_NOT_FOUND;
  } else {
    float c_iso = 0.0f;
    uint64_t c_dur = 0u;
    rc = nve_cam_linux_validate_manual_exposure(
        iso, duration_ns, s->device.supports_manual_3a, s->device.min_iso, s->device.max_iso,
        s->device.min_exposure_duration_ns, s->device.max_exposure_duration_ns, &c_iso, &c_dur);
    if (rc == NVE_MOD_OK && !s->headless) {
      rc = (s->backend != NULL && s->backend->set_manual_exposure != NULL &&
            s->backend_handle != NULL)
               ? s->backend->set_manual_exposure(s->backend_handle, c_iso, c_dur)
               : NVE_MOD_UNSUPPORTED;
    }
  }
  pthread_mutex_unlock(&s->state_lock);
  nve_cam_linux_session_release(s);
  return rc;
}

int32_t nve_cam_linux_op_set_white_balance(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraWhiteBalanceMode mode, float temperature_k, float tint) {
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  int32_t rc = NVE_MOD_UNSUPPORTED;
  pthread_mutex_lock(&s->state_lock);
  if (atomic_load_explicit(&s->closed, memory_order_acquire)) {
    rc = NVE_MOD_NOT_FOUND;
  } else {
    float ck = 0.0f, ct = 0.0f;
    rc = nve_cam_linux_validate_white_balance(
        mode, temperature_k, tint, s->device.supports_wb_gains, &ck, &ct);
    if (rc == NVE_MOD_OK && !s->headless) {
      rc = (s->backend != NULL && s->backend->set_white_balance != NULL &&
            s->backend_handle != NULL)
               ? s->backend->set_white_balance(s->backend_handle, mode, ck, ct)
               : NVE_MOD_UNSUPPORTED;
    }
  }
  pthread_mutex_unlock(&s->state_lock);
  nve_cam_linux_session_release(s);
  return rc;
}

int32_t nve_cam_linux_op_set_3a_lock(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    uint8_t lock_af, uint8_t lock_ae, uint8_t lock_awb) {
  if (lock_af > 1u || lock_ae > 1u || lock_awb > 1u) return NVE_MOD_INVALID_ARG;
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  int32_t rc = NVE_MOD_UNSUPPORTED;
  pthread_mutex_lock(&s->state_lock);
  if (atomic_load_explicit(&s->closed, memory_order_acquire)) rc = NVE_MOD_NOT_FOUND;
  else if (s->headless) rc = NVE_MOD_OK;
  else if (s->backend != NULL && s->backend->set_3a_lock != NULL && s->backend_handle != NULL) {
    rc = s->backend->set_3a_lock(s->backend_handle, lock_af != 0u, lock_ae != 0u, lock_awb != 0u);
  }
  pthread_mutex_unlock(&s->state_lock);
  nve_cam_linux_session_release(s);
  return rc;
}

static int32_t nve_cam_linux_op_capture_common(
    NveCameraLinuxCore* core,
    NveSurfaceToken surface,
    uint64_t request_id,
    uint32_t session_id,
    const NveHybridPhotoCaptureOptionsView* photo_opts,
    const NveHybridSnapshotOptionsView* snap_opts,
    NveAsyncBytesDone on_done,
    void* done_ctx) {
  const bool is_snap = snap_opts != NULL;
  if (nve_cam_linux_core_cancel_is_recorded(core, request_id)) {
    if (is_snap) nve_mod_camera_take_snapshot_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    else nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  NveCamLinuxSession* s = nve_cam_linux_core_find_session(core, surface, session_id);
  if (s == NULL) {
    if (is_snap) nve_mod_camera_take_snapshot_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    else nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }
  char path[NVE_CAM_LINUX_PATH_CAP];
  uint32_t w = 0u, h = 0u;
  uint64_t ts_ns = 0u;
  const int32_t rc = is_snap
      ? nve_cam_linux_session_take_snapshot(core, s, snap_opts, path, sizeof(path), &w, &h, &ts_ns)
      : nve_cam_linux_session_take_photo(core, s, photo_opts, path, sizeof(path), &w, &h, &ts_ns);
  pthread_mutex_lock(&s->state_lock);
  const uint16_t orient = s->device.sensor_orientation_deg;
  const bool mirrored = (s->device.position == NVE_HYBRID_CAMERA_POSITION_FRONT);
  pthread_mutex_unlock(&s->state_lock);
  nve_cam_linux_session_release(s);
  if (rc != NVE_MOD_OK) {
    if (is_snap) nve_mod_camera_take_snapshot_complete_err(on_done, done_ctx, request_id, rc);
    else nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, rc);
    return NVE_MOD_OK;
  }
  NveHybridCapturedPhotoView out;
  memset(&out, 0, sizeof(out));
  out.file_path = nve_c11_str_view(path);
  out.width = w; out.height = h;
  out.orientation_deg = orient; out.is_mirrored = mirrored; out.timestamp_ns = ts_ns;
  if (is_snap) nve_mod_camera_take_snapshot_complete_ok(on_done, done_ctx, request_id, &out);
  else nve_mod_camera_take_photo_complete_ok(on_done, done_ctx, request_id, &out);
  return NVE_MOD_OK;
}

int32_t nve_cam_linux_op_take_photo(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx) {
  NveCameraLinuxCore* core = (NveCameraLinuxCore*)host_ctx;
  if (core == NULL || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveHybridPhotoCaptureOptionsView opts;
  if (!nve_hybrid_camera_decode_photo_capture_options_exact(opts_ptr, opts_len, &opts)) {
    return NVE_MOD_CODEC;
  }
  return nve_cam_linux_op_capture_common(core, surface, request_id, session_id, &opts, NULL, on_done, done_ctx);
}

int32_t nve_cam_linux_op_take_snapshot(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx) {
  NveCameraLinuxCore* core = (NveCameraLinuxCore*)host_ctx;
  if (core == NULL || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveHybridSnapshotOptionsView opts;
  if (!nve_hybrid_camera_decode_snapshot_options_exact(opts_ptr, opts_len, &opts)) {
    return NVE_MOD_CODEC;
  }
  return nve_cam_linux_op_capture_common(core, surface, request_id, session_id, NULL, &opts, on_done, done_ctx);
}

int32_t nve_cam_linux_op_start_recording(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx) {
  NveCameraLinuxCore* core = (NveCameraLinuxCore*)host_ctx;
  if (core == NULL || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveHybridRecordingOptionsView opts;
  if (!nve_hybrid_camera_decode_recording_options_exact(opts_ptr, opts_len, &opts)) {
    return NVE_MOD_CODEC;
  }
  if (nve_cam_linux_core_cancel_is_recorded(core, request_id)) {
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  NveCamLinuxSession* s = nve_cam_linux_core_find_session(core, surface, session_id);
  if (s == NULL) {
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }
  char path_buf[NVE_CAM_LINUX_PATH_CAP];
  if (opts.output_path.len == 0u || opts.output_path.len >= sizeof(path_buf)) {
    nve_cam_linux_session_release(s);
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_INVALID_ARG);
    return NVE_MOD_OK;
  }
  memcpy(path_buf, opts.output_path.ptr, opts.output_path.len);
  path_buf[opts.output_path.len] = '\0';

  pthread_mutex_lock(&core->lock);
  const uint64_t min_start = core->min_start_disk_bytes;
  const uint64_t min_stop = core->min_stop_disk_bytes;
  pthread_mutex_unlock(&core->lock);

  pthread_mutex_lock(&s->state_lock);
  if (s->recorder != NULL) {
    pthread_mutex_unlock(&s->state_lock);
    nve_cam_linux_session_release(s);
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_INVALID_ARG);
    return NVE_MOD_OK;
  }
  const uint32_t w = s->width > 0u ? s->width : 640u;
  const uint32_t h = s->height > 0u ? s->height : 480u;
  const float fps = s->target_fps > 0.0f ? s->target_fps : 30.0f;
  const NveSurfaceToken tok = s->surface;
  pthread_mutex_unlock(&s->state_lock);

  int32_t st = NVE_MOD_INTERNAL_ERROR;
  bool disk_full = false;
  NveCamLinuxRecorder* rec = nve_cam_linux_recorder_start(
      core, tok, session_id, path_buf, w, h, fps,
      opts.max_duration_ms, opts.max_file_size_bytes, min_start, min_stop, &st, &disk_full);
  if (rec == NULL) {
    nve_cam_linux_session_release(s);
    if (disk_full) {
      nve_cam_linux_core_emit_error(
          core, tok, session_id, NVE_HYBRID_CAMERA_ERROR_CODE_DISK_FULL,
          "disk full: insufficient free space to start recording");
    }
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, st);
    return NVE_MOD_OK;
  }
  pthread_mutex_lock(&s->state_lock);
  if (atomic_load_explicit(&s->closed, memory_order_acquire) || s->recorder != NULL) {
    pthread_mutex_unlock(&s->state_lock);
    nve_cam_linux_session_release(s);
    (void)nve_cam_linux_recorder_cancel(rec);
    nve_cam_linux_recorder_release(rec);
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  s->recorder = rec;
  atomic_store_explicit(&s->recording_active, true, memory_order_release);
  pthread_mutex_unlock(&s->state_lock);
  nve_cam_linux_session_release(s);
  nve_mod_camera_start_recording_complete_ok(on_done, done_ctx, request_id);
  return NVE_MOD_OK;
}

int32_t nve_cam_linux_op_pause_recording(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id) {
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  pthread_mutex_lock(&s->state_lock);
  NveCamLinuxRecorder* rec = s->recorder;
  if (rec != NULL) nve_cam_linux_recorder_retain(rec);
  pthread_mutex_unlock(&s->state_lock);
  const int32_t rc = rec != NULL ? nve_cam_linux_recorder_pause(rec) : NVE_MOD_NOT_FOUND;
  if (rec != NULL) nve_cam_linux_recorder_release(rec);
  nve_cam_linux_session_release(s);
  return rc;
}

int32_t nve_cam_linux_op_resume_recording(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id) {
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  pthread_mutex_lock(&s->state_lock);
  NveCamLinuxRecorder* rec = s->recorder;
  if (rec != NULL) nve_cam_linux_recorder_retain(rec);
  pthread_mutex_unlock(&s->state_lock);
  const int32_t rc = rec != NULL ? nve_cam_linux_recorder_resume(rec) : NVE_MOD_NOT_FOUND;
  if (rec != NULL) nve_cam_linux_recorder_release(rec);
  nve_cam_linux_session_release(s);
  return rc;
}

int32_t nve_cam_linux_op_stop_recording(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NveAsyncBytesDone on_done, void* done_ctx) {
  NveCameraLinuxCore* core = (NveCameraLinuxCore*)host_ctx;
  if (core == NULL || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveCamLinuxSession* s = nve_cam_linux_core_find_session(core, surface, session_id);
  if (s == NULL) {
    nve_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }
  pthread_mutex_lock(&s->state_lock);
  NveCamLinuxRecorder* rec = s->recorder;
  s->recorder = NULL;
  atomic_store_explicit(&s->recording_active, false, memory_order_release);
  pthread_mutex_unlock(&s->state_lock);
  nve_cam_linux_session_release(s);
  if (rec == NULL) {
    nve_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }
  char path[NVE_CAM_LINUX_PATH_CAP];
  uint64_t dur_ms = 0u, bytes = 0u;
  uint32_t w = 0u, h = 0u;
  const int32_t rc =
      nve_cam_linux_recorder_stop(rec, path, sizeof(path), &dur_ms, &bytes, &w, &h);
  nve_cam_linux_recorder_release(rec);
  if (rc != NVE_MOD_OK) {
    nve_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, rc);
    return NVE_MOD_OK;
  }
  NveHybridRecordedVideoView vid = {nve_c11_str_view(path), dur_ms, bytes, w, h, false};
  nve_mod_camera_stop_recording_complete_ok(on_done, done_ctx, request_id, &vid);
  return NVE_MOD_OK;
}

int32_t nve_camera_linux_core_cancel_recording(
    NveCameraLinuxCore* core, NveSurfaceToken surface, uint32_t session_id) {
  NveCamLinuxSession* s = nve_cam_linux_core_find_session(core, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  pthread_mutex_lock(&s->state_lock);
  NveCamLinuxRecorder* rec = s->recorder;
  s->recorder = NULL;
  atomic_store_explicit(&s->recording_active, false, memory_order_release);
  pthread_mutex_unlock(&s->state_lock);
  nve_cam_linux_session_release(s);
  if (rec == NULL) return NVE_MOD_NOT_FOUND;
  const int32_t rc = nve_cam_linux_recorder_cancel(rec);
  nve_cam_linux_recorder_release(rec);
  return rc;
}
