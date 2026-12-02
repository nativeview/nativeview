/* Linux camera control ops (`set_zoom`, `ramp_zoom`, `cancel_zoom_ramp`, `set_torch`,
 * `focus_point`, `set_exposure_bias`, `set_manual_exposure`, `set_white_balance`, `set_3a_lock`),
 * photo/recording op dispatch, CPU frame refcounted builder, and smooth exponential zoom ramp. */
#define _POSIX_C_SOURCE 200809L

#include "nve_camera_linux_internal.h"

#include <math.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

/* ---------------- Atomic-refcounted CPU frame builder ---------------- */

typedef struct NveCamLinuxCpuBuffer {
  atomic_uint refcount;
  uint8_t* bytes;
  size_t len;
  uint32_t width;
  uint32_t height;
  uint32_t stride_bytes;
  uint8_t pixel_format;
  uint8_t plane_count;
} NveCamLinuxCpuBuffer;

static void cpu_buf_retain(void* ctx) {
  if (ctx != NULL) {
    atomic_fetch_add_explicit(&((NveCamLinuxCpuBuffer*)ctx)->refcount, 1u, memory_order_relaxed);
  }
}

static void cpu_buf_release(void* ctx) {
  if (ctx == NULL) return;
  NveCamLinuxCpuBuffer* b = (NveCamLinuxCpuBuffer*)ctx;
  if (atomic_fetch_sub_explicit(&b->refcount, 1u, memory_order_acq_rel) == 1u) {
    free(b->bytes);
    free(b);
  }
}

static bool cpu_buf_map(
    void* ctx, NveMappedPlane* out_planes, uint32_t max_planes, uint32_t* out_plane_count) {
  if (ctx == NULL || out_planes == NULL || out_plane_count == NULL) return false;
  const NveCamLinuxCpuBuffer* b = (const NveCamLinuxCpuBuffer*)ctx;
  if (b->bytes == NULL || b->plane_count == 0u || b->plane_count > max_planes) return false;

  if (b->pixel_format == NVE_FRAME_PIXEL_FORMAT_NV12 ||
      b->pixel_format == NVE_FRAME_PIXEL_FORMAT_P010) {
    const size_t y_len = (size_t)b->stride_bytes * (size_t)b->height;
    const size_t uv_len = (size_t)b->stride_bytes * (((size_t)b->height + 1u) / 2u);
    if (y_len + uv_len > b->len) return false;
    const uint16_t p0 = b->pixel_format == NVE_FRAME_PIXEL_FORMAT_P010 ? 2u : 1u;
    const uint16_t p1 = b->pixel_format == NVE_FRAME_PIXEL_FORMAT_P010 ? 4u : 2u;
    out_planes[0] = (NveMappedPlane){b->bytes, y_len, b->stride_bytes, p0, 0u};
    out_planes[1] = (NveMappedPlane){b->bytes + y_len, uv_len, b->stride_bytes, p1, 0u};
    *out_plane_count = 2u;
    return true;
  }
  if (b->pixel_format == NVE_FRAME_PIXEL_FORMAT_YUV420_888) {
    const size_t y_len = (size_t)b->stride_bytes * (size_t)b->height;
    const uint32_t uv_s = (b->stride_bytes + 1u) / 2u;
    const size_t uv_len = (size_t)uv_s * (((size_t)b->height + 1u) / 2u);
    if (y_len + uv_len * 2u > b->len) return false;
    out_planes[0] = (NveMappedPlane){b->bytes, y_len, b->stride_bytes, 1u, 0u};
    out_planes[1] = (NveMappedPlane){b->bytes + y_len, uv_len, uv_s, 1u, 0u};
    out_planes[2] = (NveMappedPlane){b->bytes + y_len + uv_len, uv_len, uv_s, 1u, 0u};
    *out_plane_count = 3u;
    return true;
  }
  const size_t need = (size_t)b->stride_bytes * (size_t)b->height;
  if (need > b->len) return false;
  out_planes[0] = (NveMappedPlane){b->bytes, need, b->stride_bytes, 4u, 0u};
  *out_plane_count = 1u;
  return true;
}

static void cpu_buf_unmap(void* ctx) { (void)ctx; }

bool nve_cam_linux_cpu_frame_create(
    uint32_t source_id, uint32_t width, uint32_t height, uint8_t pixel_format,
    uint8_t color_space, uint8_t transfer, uint8_t color_range, uint16_t rotation_deg,
    bool mirrored, uint64_t timestamp_ns, uint64_t frame_seq,
    const uint8_t* data, size_t data_len, uint32_t stride_bytes, NveVideoFrame* out_frame) {
  if (out_frame == NULL || data == NULL || data_len == 0u || width == 0u || height == 0u) {
    return false;
  }
  const uint8_t plane_count =
      (pixel_format == NVE_FRAME_PIXEL_FORMAT_NV12 || pixel_format == NVE_FRAME_PIXEL_FORMAT_P010)
          ? 2u
          : (pixel_format == NVE_FRAME_PIXEL_FORMAT_YUV420_888 ? 3u : 1u);
  const uint32_t min0 = nve_cam_linux_min_plane_stride(pixel_format, 0u, width);
  const uint32_t eff_stride = stride_bytes >= min0 ? stride_bytes : min0;
  if (eff_stride == 0u) return false;

  NveCamLinuxCpuBuffer* b = (NveCamLinuxCpuBuffer*)calloc(1u, sizeof(*b));
  if (b == NULL) return false;
  b->bytes = (uint8_t*)malloc(data_len);
  if (b->bytes == NULL) {
    free(b);
    return false;
  }
  memcpy(b->bytes, data, data_len);
  atomic_init(&b->refcount, 1u);
  b->len = data_len; b->width = width; b->height = height;
  b->stride_bytes = eff_stride; b->pixel_format = pixel_format; b->plane_count = plane_count;

  memset(out_frame, 0, sizeof(*out_frame));
  out_frame->version = (uint8_t)NVE_VIDEO_FRAME_VERSION;
  out_frame->plane_count = plane_count;
  out_frame->pixel_format = pixel_format;
  out_frame->color_space = color_space;
  out_frame->transfer = transfer;
  out_frame->color_range = color_range;
  out_frame->flags = (uint8_t)NVE_FRAME_FLAG_CPU_MAPPABLE |
                     (mirrored ? (uint8_t)NVE_FRAME_FLAG_MIRRORED : 0u);
  out_frame->width = width;
  out_frame->height = height;
  out_frame->rotation_deg = (uint16_t)(((rotation_deg / 90u) % 4u) * 90u);
  out_frame->source_id = source_id;
  out_frame->timestamp_ns = timestamp_ns;
  out_frame->frame_seq = frame_seq;
  const uint16_t p0 = (pixel_format == NVE_FRAME_PIXEL_FORMAT_BGRA8 ||
                       pixel_format == NVE_FRAME_PIXEL_FORMAT_RGBA8)
                          ? 4u
                          : (pixel_format == NVE_FRAME_PIXEL_FORMAT_P010 ? 2u : 1u);
  out_frame->planes[0] = (NveFramePlane){0u, eff_stride, p0, 0u};
  if (plane_count >= 2u) {
    const uint32_t y_bytes = eff_stride * height;
    const uint32_t uv_s =
        pixel_format == NVE_FRAME_PIXEL_FORMAT_YUV420_888 ? (eff_stride + 1u) / 2u : eff_stride;
    const uint16_t uv_ps =
        pixel_format == NVE_FRAME_PIXEL_FORMAT_P010
            ? 4u
            : (pixel_format == NVE_FRAME_PIXEL_FORMAT_NV12 ? 2u : 1u);
    out_frame->planes[1] = (NveFramePlane){y_bytes, uv_s, uv_ps, 0u};
    if (plane_count == 3u) {
      out_frame->planes[2] = (NveFramePlane){y_bytes + uv_s * ((height + 1u) / 2u), uv_s, 1u, 0u};
    }
  }
  out_frame->backing_kind = (uint8_t)NVE_FRAME_BACKING_CPU_BUFFER;
  out_frame->lease_ctx = b;
  out_frame->retain_fn = &cpu_buf_retain;
  out_frame->release_fn = &cpu_buf_release;
  out_frame->map_cpu_fn = &cpu_buf_map;
  out_frame->unmap_cpu_fn = &cpu_buf_unmap;
  return true;
}

void nve_cam_linux_session_update_latest_frame(
    NveCamLinuxSession* session, uint32_t width, uint32_t height, uint8_t pixel_format,
    const uint8_t* data, size_t len, uint32_t stride_bytes, int64_t pts_ns,
    bool is_mjpeg, bool is_yuyv) {
  if (session == NULL || data == NULL || len == 0u ||
      atomic_load_explicit(&session->closed, memory_order_acquire)) {
    return;
  }
  pthread_mutex_lock(&session->state_lock);
  if (len > session->latest.cap) {
    uint8_t* next = (uint8_t*)realloc(session->latest.data, len);
    if (next != NULL) {
      session->latest.data = next;
      session->latest.cap = len;
    }
  }
  if (session->latest.data != NULL && len <= session->latest.cap) {
    memcpy(session->latest.data, data, len);
    session->latest.len = len;
    session->latest.width = width;
    session->latest.height = height;
    session->latest.stride_bytes = stride_bytes;
    session->latest.pixel_format = pixel_format;
    session->latest.is_mjpeg = is_mjpeg;
    session->latest.is_yuyv = is_yuyv;
    session->latest.timestamp_ns = pts_ns > 0 ? (uint64_t)pts_ns : nve_cam_linux_monotonic_ns();
  }
  if (session->recorder != NULL) {
    (void)nve_cam_linux_recorder_append_frame(
        session->recorder, width, height, pixel_format, data, len, stride_bytes, pts_ns,
        is_mjpeg, is_yuyv);
  }
  pthread_mutex_unlock(&session->state_lock);
}

/* ---------------- Smooth Exponential Zoom Ramp Thread ---------------- */

static void* zoom_ramp_worker(void* arg) {
  NveCamLinuxSession* s = (NveCamLinuxSession*)arg;
  const long step_ns = 16666667L;
  pthread_mutex_lock(&s->ramp_lock);
  while (!s->ramp_stop_thread) {
    while (!s->ramp_active && !s->ramp_stop_thread) {
      pthread_cond_wait(&s->ramp_cond, &s->ramp_lock);
    }
    if (s->ramp_stop_thread) break;
    const double target = s->ramp_target_zoom;
    const double rate = s->ramp_rate;
    pthread_mutex_unlock(&s->ramp_lock);

    pthread_mutex_lock(&s->state_lock);
    const double lo_z = (double)(s->device.min_zoom > 0.0f ? s->device.min_zoom : 1.0f);
    const double hi_z = (double)(s->device.max_zoom >= (float)lo_z ? s->device.max_zoom : (float)lo_z);
    double next = (double)s->current_zoom;
    bool done = true;
    const bool ok = nve_cam_linux_zoom_ramp_step(
        (double)s->current_zoom, target, rate, 1.0 / 60.0, lo_z, hi_z, &next, &done);
    if (ok) {
      s->current_zoom = (float)next;
      if (!s->headless && s->backend != NULL && s->backend->set_zoom != NULL &&
          s->backend_handle != NULL) {
        (void)s->backend->set_zoom(s->backend_handle, s->current_zoom);
      }
    }
    pthread_mutex_unlock(&s->state_lock);

    pthread_mutex_lock(&s->ramp_lock);
    if (!ok || done) {
      s->ramp_active = false;
      continue;
    }
    if (!s->ramp_stop_thread && s->ramp_active) {
      struct timespec ts;
      if (clock_gettime(CLOCK_REALTIME, &ts) == 0) {
        ts.tv_nsec += step_ns;
        if (ts.tv_nsec >= 1000000000L) {
          ts.tv_sec += 1;
          ts.tv_nsec -= 1000000000L;
        }
        (void)pthread_cond_timedwait(&s->ramp_cond, &s->ramp_lock, &ts);
      }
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
  const float lo = s->device.min_zoom > 0.0f ? s->device.min_zoom : 1.0f;
  const float hi = s->device.max_zoom >= lo ? s->device.max_zoom : lo;
  const float clamped = zoom < lo ? lo : (zoom > hi ? hi : zoom);
  s->current_zoom = clamped;
  int32_t rc = NVE_MOD_OK;
  if (!s->headless && s->backend != NULL && s->backend->set_zoom != NULL &&
      s->backend_handle != NULL) {
    rc = s->backend->set_zoom(s->backend_handle, clamped);
  }
  pthread_mutex_unlock(&s->state_lock);
  return rc;
}

int32_t nve_cam_linux_op_ramp_zoom(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float zoom, float rate) {
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  float cz = 1.0f, cr = 1.0f;
  const int32_t vrc = nve_cam_linux_clamp_zoom_ramp_params(
      zoom, rate, s->device.min_zoom, s->device.max_zoom, &cz, &cr);
  if (vrc != NVE_MOD_OK) return vrc;
  pthread_mutex_lock(&s->ramp_lock);
  s->ramp_target_zoom = (double)cz;
  s->ramp_rate = (double)cr;
  s->ramp_active = true;
  if (!s->ramp_thread_started) {
    if (pthread_create(&s->ramp_thread, NULL, &zoom_ramp_worker, s) == 0) {
      s->ramp_thread_started = true;
    } else {
      s->ramp_active = false;
      pthread_mutex_unlock(&s->ramp_lock);
      return NVE_MOD_INTERNAL_ERROR;
    }
  }
  pthread_cond_signal(&s->ramp_cond);
  pthread_mutex_unlock(&s->ramp_lock);
  return NVE_MOD_OK;
}

int32_t nve_cam_linux_op_cancel_zoom_ramp(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id) {
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  nve_cam_linux_session_stop_zoom_ramp(s, false);
  return NVE_MOD_OK;
}

int32_t nve_cam_linux_op_set_torch(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, NveHybridCameraTorchMode mode) {
  if (!nve_hybrid_camera_is_valid_camera_torch_mode(mode)) return NVE_MOD_INVALID_ARG;
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  if (s->headless) return s->device.has_torch ? NVE_MOD_OK : NVE_MOD_UNSUPPORTED;
  if (s->backend == NULL || s->backend->set_torch == NULL || s->backend_handle == NULL) {
    return NVE_MOD_UNSUPPORTED;
  }
  return s->backend->set_torch(s->backend_handle, mode);
}

int32_t nve_cam_linux_op_focus_point(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float x, float y) {
  if (!isfinite(x) || !isfinite(y) || x < 0.0f || x > 1.0f || y < 0.0f || y > 1.0f) {
    return NVE_MOD_INVALID_ARG;
  }
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  if (s->headless) return NVE_MOD_OK;
  if (s->backend == NULL || s->backend->focus_point == NULL || s->backend_handle == NULL) {
    return NVE_MOD_UNSUPPORTED;
  }
  return s->backend->focus_point(s->backend_handle, x, y);
}

int32_t nve_cam_linux_op_set_exposure_bias(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float ev) {
  if (!isfinite(ev)) return NVE_MOD_INVALID_ARG;
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  if (s->headless) return NVE_MOD_OK;
  if (s->backend == NULL || s->backend->set_exposure_bias == NULL || s->backend_handle == NULL) {
    return NVE_MOD_UNSUPPORTED;
  }
  return s->backend->set_exposure_bias(s->backend_handle, ev);
}

int32_t nve_cam_linux_op_set_manual_exposure(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float iso, uint64_t duration_ns) {
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  float c_iso = 0.0f;
  uint64_t c_dur = 0u;
  const int32_t vrc = nve_cam_linux_validate_manual_exposure(
      iso, duration_ns, s->device.supports_manual_3a, s->device.min_iso, s->device.max_iso,
      s->device.min_exposure_duration_ns, s->device.max_exposure_duration_ns, &c_iso, &c_dur);
  if (vrc != NVE_MOD_OK) return vrc;
  if (s->headless) return NVE_MOD_OK;
  if (s->backend == NULL || s->backend->set_manual_exposure == NULL || s->backend_handle == NULL) {
    return NVE_MOD_UNSUPPORTED;
  }
  return s->backend->set_manual_exposure(s->backend_handle, c_iso, c_dur);
}

int32_t nve_cam_linux_op_set_white_balance(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraWhiteBalanceMode mode, float temperature_k, float tint) {
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  float ck = 0.0f, ct = 0.0f;
  const int32_t vrc = nve_cam_linux_validate_white_balance(
      mode, temperature_k, tint, s->device.supports_wb_gains, &ck, &ct);
  if (vrc != NVE_MOD_OK) return vrc;
  if (s->headless) return NVE_MOD_OK;
  if (s->backend == NULL || s->backend->set_white_balance == NULL || s->backend_handle == NULL) {
    return NVE_MOD_UNSUPPORTED;
  }
  return s->backend->set_white_balance(s->backend_handle, mode, ck, ct);
}

int32_t nve_cam_linux_op_set_3a_lock(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    uint8_t lock_af, uint8_t lock_ae, uint8_t lock_awb) {
  if (lock_af > 1u || lock_ae > 1u || lock_awb > 1u) return NVE_MOD_INVALID_ARG;
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  if (s->headless) return NVE_MOD_OK;
  if (s->backend == NULL || s->backend->set_3a_lock == NULL || s->backend_handle == NULL) {
    return NVE_MOD_UNSUPPORTED;
  }
  return s->backend->set_3a_lock(s->backend_handle, lock_af != 0u, lock_ae != 0u, lock_awb != 0u);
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
  if (nve_cam_linux_core_cancel_is_recorded(core, request_id)) {
    nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  NveCamLinuxSession* s = nve_cam_linux_core_find_session(core, surface, session_id);
  if (s == NULL) {
    nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }
  char path[NVE_CAM_LINUX_PATH_CAP];
  uint32_t w = 0u, h = 0u;
  uint64_t ts_ns = 0u;
  const int32_t rc = nve_cam_linux_session_take_photo(
      core, s, &opts, path, sizeof(path), &w, &h, &ts_ns);
  if (rc != NVE_MOD_OK) {
    nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, rc);
    return NVE_MOD_OK;
  }
  NveHybridCapturedPhotoView out;
  memset(&out, 0, sizeof(out));
  out.file_path = nve_c11_str_view(path);
  out.width = w; out.height = h;
  out.orientation_deg = s->device.sensor_orientation_deg;
  out.is_mirrored = (s->device.position == NVE_HYBRID_CAMERA_POSITION_FRONT);
  out.timestamp_ns = ts_ns;
  nve_mod_camera_take_photo_complete_ok(on_done, done_ctx, request_id, &out);
  return NVE_MOD_OK;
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
    (void)nve_cam_linux_recorder_cancel(rec);
    nve_cam_linux_recorder_destroy(rec);
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  s->recorder = rec;
  pthread_mutex_unlock(&s->state_lock);
  nve_mod_camera_start_recording_complete_ok(on_done, done_ctx, request_id);
  return NVE_MOD_OK;
}

int32_t nve_cam_linux_op_pause_recording(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id) {
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  pthread_mutex_lock(&s->state_lock);
  const int32_t rc =
      s->recorder != NULL ? nve_cam_linux_recorder_pause(s->recorder) : NVE_MOD_NOT_FOUND;
  pthread_mutex_unlock(&s->state_lock);
  return rc;
}

int32_t nve_cam_linux_op_resume_recording(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id) {
  NveCamLinuxSession* s =
      nve_cam_linux_core_find_session((NveCameraLinuxCore*)host_ctx, surface, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  pthread_mutex_lock(&s->state_lock);
  const int32_t rc =
      s->recorder != NULL ? nve_cam_linux_recorder_resume(s->recorder) : NVE_MOD_NOT_FOUND;
  pthread_mutex_unlock(&s->state_lock);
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
  pthread_mutex_unlock(&s->state_lock);
  if (rec == NULL) {
    nve_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }
  char path[NVE_CAM_LINUX_PATH_CAP];
  uint64_t dur_ms = 0u, bytes = 0u;
  uint32_t w = 0u, h = 0u;
  const int32_t rc =
      nve_cam_linux_recorder_stop(rec, path, sizeof(path), &dur_ms, &bytes, &w, &h);
  nve_cam_linux_recorder_destroy(rec);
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
  pthread_mutex_unlock(&s->state_lock);
  if (rec == NULL) return NVE_MOD_NOT_FOUND;
  const int32_t rc = nve_cam_linux_recorder_cancel(rec);
  nve_cam_linux_recorder_destroy(rec);
  return rc;
}

int32_t nve_camera_linux_core_submit_synthetic_frame(
    NveCameraLinuxCore* core, uint32_t session_id, uint32_t width, uint32_t height,
    uint8_t pixel_format, const uint8_t* data_ptr, size_t data_len, uint32_t stride_bytes,
    int64_t pts_ns, bool is_mjpeg) {
  if (core == NULL || data_ptr == NULL || data_len == 0u || width == 0u || height == 0u) {
    return NVE_MOD_INVALID_ARG;
  }
  const NveSurfaceToken any = {0u, 0u};
  NveCamLinuxSession* s = nve_cam_linux_core_find_session(core, any, session_id);
  if (s == NULL) return NVE_MOD_NOT_FOUND;
  pthread_mutex_lock(&s->state_lock);
  s->width = width;
  s->height = height;
  pthread_mutex_unlock(&s->state_lock);
  nve_cam_linux_session_update_latest_frame(
      s, width, height, pixel_format, data_ptr, data_len, stride_bytes, pts_ns, is_mjpeg, false);
  if (!is_mjpeg) {
    NveVideoFrame frame;
    const uint64_t ts = pts_ns > 0 ? (uint64_t)pts_ns : nve_cam_linux_monotonic_ns();
    if (nve_cam_linux_cpu_frame_create(
            session_id, width, height, pixel_format, (uint8_t)NVE_FRAME_COLOR_SPACE_SRGB,
            (uint8_t)NVE_FRAME_TRANSFER_SRGB, (uint8_t)NVE_FRAME_COLOR_RANGE_FULL, 0u, false, ts,
            nve_cam_linux_core_next_frame_seq(core), data_ptr, data_len, stride_bytes, &frame)) {
      nve_cam_linux_core_emit_frame(core, session_id, &frame);
    }
  }
  return NVE_MOD_OK;
}
