/* Zero-copy leased `NvVideoFrame` builder, reusable 4-slot refcounted CPU pool (for YUYV->RGBA
 * and synthetic submission), refcounted `session->latest` (0 pixel copies, 0 allocs), and
 * lock-free recorder fan-out outside `state_lock`. */
#define _POSIX_C_SOURCE 200809L

#include "internal.h"

#include <stdlib.h>
#include <string.h>

static uint8_t plane_count_for_format(uint8_t pixel_format) {
  if (pixel_format == NV_FRAME_PIXEL_FORMAT_NV12 || pixel_format == NV_FRAME_PIXEL_FORMAT_P010) {
    return 2u;
  }
  return pixel_format == NV_FRAME_PIXEL_FORMAT_YUV420_888 ? 3u : 1u;
}

bool nv_cam_linux_cpu_frame_map_planes(
    const uint8_t* bytes, size_t len, uint32_t height, uint32_t stride_bytes,
    uint8_t pixel_format, uint8_t plane_count,
    NvMappedPlane* out_planes, uint32_t max_planes, uint32_t* out_plane_count) {
  if (bytes == NULL || out_planes == NULL || out_plane_count == NULL ||
      plane_count == 0u || plane_count > max_planes || height == 0u || stride_bytes == 0u) {
    return false;
  }
  if (pixel_format == NV_FRAME_PIXEL_FORMAT_NV12 || pixel_format == NV_FRAME_PIXEL_FORMAT_P010) {
    const size_t y_len = (size_t)stride_bytes * (size_t)height;
    const size_t uv_len = (size_t)stride_bytes * (((size_t)height + 1u) / 2u);
    if (plane_count < 2u || y_len + uv_len > len) return false;
    const uint16_t p0 = pixel_format == NV_FRAME_PIXEL_FORMAT_P010 ? 2u : 1u;
    const uint16_t p1 = pixel_format == NV_FRAME_PIXEL_FORMAT_P010 ? 4u : 2u;
    out_planes[0] = (NvMappedPlane){bytes, y_len, stride_bytes, p0, 0u};
    out_planes[1] = (NvMappedPlane){bytes + y_len, uv_len, stride_bytes, p1, 0u};
    *out_plane_count = 2u;
    return true;
  }
  if (pixel_format == NV_FRAME_PIXEL_FORMAT_YUV420_888) {
    const size_t y_len = (size_t)stride_bytes * (size_t)height;
    const uint32_t uv_s = (stride_bytes + 1u) / 2u;
    const size_t uv_len = (size_t)uv_s * (((size_t)height + 1u) / 2u);
    if (plane_count < 3u || y_len + uv_len * 2u > len) return false;
    out_planes[0] = (NvMappedPlane){bytes, y_len, stride_bytes, 1u, 0u};
    out_planes[1] = (NvMappedPlane){bytes + y_len, uv_len, uv_s, 1u, 0u};
    out_planes[2] = (NvMappedPlane){bytes + y_len + uv_len, uv_len, uv_s, 1u, 0u};
    *out_plane_count = 3u;
    return true;
  }
  const size_t need = (size_t)stride_bytes * (size_t)height;
  if (need > len) return false;
  out_planes[0] = (NvMappedPlane){bytes, need, stride_bytes, 4u, 0u};
  *out_plane_count = 1u;
  return true;
}

bool nv_cam_linux_leased_cpu_frame_init(
    uint32_t source_id, uint32_t width, uint32_t height, uint8_t pixel_format,
    uint8_t color_space, uint8_t transfer, uint8_t color_range, uint16_t rotation_deg,
    bool mirrored, uint64_t timestamp_ns, uint64_t frame_seq, uint32_t stride_bytes,
    void* lease_ctx, NvFrameRetainFn retain_fn, NvFrameReleaseFn release_fn,
    NvFrameMapCpuFn map_cpu_fn, NvFrameUnmapCpuFn unmap_cpu_fn, NvVideoFrame* out_frame) {
  if (out_frame == NULL || width == 0u || height == 0u || map_cpu_fn == NULL) return false;
  if ((retain_fn != NULL) != (release_fn != NULL)) return false;
  const uint8_t plane_count = plane_count_for_format(pixel_format);
  const uint32_t min0 = nv_cam_linux_min_plane_stride(pixel_format, 0u, width);
  const uint32_t eff_stride = stride_bytes >= min0 ? stride_bytes : min0;
  if (eff_stride == 0u) return false;

  memset(out_frame, 0, sizeof(*out_frame));
  out_frame->version = (uint8_t)NV_VIDEO_FRAME_VERSION;
  out_frame->plane_count = plane_count;
  out_frame->pixel_format = pixel_format;
  out_frame->color_space = color_space;
  out_frame->transfer = transfer;
  out_frame->color_range = color_range;
  out_frame->flags = (uint8_t)NV_FRAME_FLAG_CPU_MAPPABLE |
                     (mirrored ? (uint8_t)NV_FRAME_FLAG_MIRRORED : 0u);
  out_frame->width = width;
  out_frame->height = height;
  out_frame->rotation_deg = (uint16_t)(((rotation_deg / 90u) % 4u) * 90u);
  out_frame->source_id = source_id;
  out_frame->timestamp_ns = timestamp_ns;
  out_frame->frame_seq = frame_seq;

  const uint16_t p0 = (pixel_format == NV_FRAME_PIXEL_FORMAT_BGRA8 ||
                       pixel_format == NV_FRAME_PIXEL_FORMAT_RGBA8)
                          ? 4u
                          : (pixel_format == NV_FRAME_PIXEL_FORMAT_P010 ? 2u : 1u);
  out_frame->planes[0] = (NvFramePlane){0u, eff_stride, p0, 0u};
  if (plane_count >= 2u) {
    const uint32_t y_bytes = eff_stride * height;
    const uint32_t uv_s =
        pixel_format == NV_FRAME_PIXEL_FORMAT_YUV420_888 ? (eff_stride + 1u) / 2u : eff_stride;
    const uint16_t uv_ps =
        pixel_format == NV_FRAME_PIXEL_FORMAT_P010
            ? 4u : (pixel_format == NV_FRAME_PIXEL_FORMAT_NV12 ? 2u : 1u);
    out_frame->planes[1] = (NvFramePlane){y_bytes, uv_s, uv_ps, 0u};
    if (plane_count == 3u) {
      out_frame->planes[2] = (NvFramePlane){y_bytes + uv_s * ((height + 1u) / 2u), uv_s, 1u, 0u};
    }
  }
  out_frame->backing_kind = (uint8_t)NV_FRAME_BACKING_CPU_BUFFER;
  out_frame->lease_ctx = lease_ctx;
  out_frame->retain_fn = retain_fn;
  out_frame->release_fn = release_fn;
  out_frame->map_cpu_fn = map_cpu_fn;
  out_frame->unmap_cpu_fn = unmap_cpu_fn;
  return true;
}

/* ---------------- Reusable 4-slot refcounted CPU frame pool ---------------- */

struct NvCamLinuxPoolSlot {
  atomic_uint refcount;
  atomic_bool in_use;
  NvCamLinuxFramePool* pool;
  uint8_t* bytes;
  size_t cap;
  size_t len;
  uint32_t height;
  uint32_t stride_bytes;
  uint8_t pixel_format;
  uint8_t plane_count;
};

struct NvCamLinuxFramePool {
  atomic_uint refs;
  NvCamLinuxPoolSlot slots[NV_CAM_LINUX_POOL_SLOTS];
};

static void pool_retain(NvCamLinuxFramePool* pool) {
  if (pool != NULL) atomic_fetch_add_explicit(&pool->refs, 1u, memory_order_relaxed);
}

void nv_cam_linux_frame_pool_release(NvCamLinuxFramePool* pool) {
  if (pool == NULL) return;
  if (atomic_fetch_sub_explicit(&pool->refs, 1u, memory_order_acq_rel) == 1u) {
    for (uint32_t i = 0u; i < NV_CAM_LINUX_POOL_SLOTS; ++i) {
      free(pool->slots[i].bytes);
      pool->slots[i].bytes = NULL;
    }
    free(pool);
  }
}

NvCamLinuxFramePool* nv_cam_linux_frame_pool_create(void) {
  NvCamLinuxFramePool* pool = (NvCamLinuxFramePool*)calloc(1u, sizeof(*pool));
  if (pool == NULL) return NULL;
  atomic_init(&pool->refs, 1u);
  for (uint32_t i = 0u; i < NV_CAM_LINUX_POOL_SLOTS; ++i) {
    atomic_init(&pool->slots[i].refcount, 0u);
    atomic_init(&pool->slots[i].in_use, false);
    pool->slots[i].pool = pool;
  }
  return pool;
}

static void pool_slot_retain(void* ctx) {
  if (ctx != NULL) {
    atomic_fetch_add_explicit(&((NvCamLinuxPoolSlot*)ctx)->refcount, 1u, memory_order_relaxed);
  }
}

static void pool_slot_release(void* ctx) {
  if (ctx == NULL) return;
  NvCamLinuxPoolSlot* slot = (NvCamLinuxPoolSlot*)ctx;
  if (atomic_fetch_sub_explicit(&slot->refcount, 1u, memory_order_acq_rel) == 1u) {
    NvCamLinuxFramePool* pool = slot->pool;
    /* Once `in_use` becomes false, another thread may immediately reuse `slot`. */
    atomic_store_explicit(&slot->in_use, false, memory_order_release);
    nv_cam_linux_frame_pool_release(pool);
  }
}

static bool pool_slot_map(
    void* ctx, NvMappedPlane* out_planes, uint32_t max_planes, uint32_t* out_plane_count) {
  if (ctx == NULL) return false;
  const NvCamLinuxPoolSlot* s = (const NvCamLinuxPoolSlot*)ctx;
  return nv_cam_linux_cpu_frame_map_planes(
      s->bytes, s->len, s->height, s->stride_bytes, s->pixel_format, s->plane_count,
      out_planes, max_planes, out_plane_count);
}

static void pool_slot_unmap(void* ctx) { (void)ctx; }

bool nv_cam_linux_frame_pool_acquire(
    NvCamLinuxFramePool* pool, size_t need_bytes,
    NvCamLinuxPoolSlot** out_slot, uint8_t** out_bytes) {
  if (pool == NULL || need_bytes == 0u || out_slot == NULL || out_bytes == NULL) return false;
  for (uint32_t i = 0u; i < NV_CAM_LINUX_POOL_SLOTS; ++i) {
    bool expected = false;
    if (atomic_compare_exchange_strong_explicit(
            &pool->slots[i].in_use, &expected, true, memory_order_acq_rel, memory_order_relaxed)) {
      NvCamLinuxPoolSlot* slot = &pool->slots[i];
      if (need_bytes > slot->cap) {
        uint8_t* next = (uint8_t*)realloc(slot->bytes, need_bytes);
        if (next == NULL) {
          atomic_store_explicit(&slot->in_use, false, memory_order_release);
          return false;
        }
        slot->bytes = next;
        slot->cap = need_bytes;
      }
      *out_slot = slot;
      *out_bytes = slot->bytes;
      return true;
    }
  }
  return false;
}

void nv_cam_linux_frame_pool_abort(NvCamLinuxPoolSlot* slot) {
  if (slot != NULL) atomic_store_explicit(&slot->in_use, false, memory_order_release);
}

bool nv_cam_linux_frame_pool_commit(
    NvCamLinuxPoolSlot* slot, uint32_t source_id, uint32_t width, uint32_t height,
    uint8_t pixel_format, uint8_t color_space, uint8_t transfer, uint8_t color_range,
    uint16_t rotation_deg, bool mirrored, uint64_t timestamp_ns, uint64_t frame_seq,
    size_t len, uint32_t stride_bytes, NvVideoFrame* out_frame) {
  if (slot == NULL || len == 0u || len > slot->cap || out_frame == NULL) {
    nv_cam_linux_frame_pool_abort(slot);
    return false;
  }
  const uint32_t min0 = nv_cam_linux_min_plane_stride(pixel_format, 0u, width);
  const uint32_t eff_stride = stride_bytes >= min0 ? stride_bytes : min0;
  slot->len = len;
  slot->height = height;
  slot->stride_bytes = eff_stride;
  slot->pixel_format = pixel_format;
  slot->plane_count = plane_count_for_format(pixel_format);
  if (!nv_cam_linux_leased_cpu_frame_init(
          source_id, width, height, pixel_format, color_space, transfer, color_range,
          rotation_deg, mirrored, timestamp_ns, frame_seq, eff_stride,
          slot, &pool_slot_retain, &pool_slot_release, &pool_slot_map, &pool_slot_unmap,
          out_frame)) {
    nv_cam_linux_frame_pool_abort(slot);
    return false;
  }
  atomic_store_explicit(&slot->refcount, 1u, memory_order_release);
  pool_retain(slot->pool);
  return true;
}

/* ---------------- Zero-copy refcounted `session->latest` & recorder fan-out ---------------- */

bool nv_cam_linux_session_wants_snapshot(const NvCamLinuxSession* session) {
  if (session == NULL || atomic_load_explicit(&session->closed, memory_order_acquire)) return false;
  return session->headless ||
         atomic_load_explicit(&session->active, memory_order_acquire) ||
         atomic_load_explicit(&session->recording_active, memory_order_acquire) ||
         atomic_load_explicit(&session->photo_waiters, memory_order_acquire) > 0u;
}

void nv_cam_linux_session_clear_latest_locked(
    NvCamLinuxSession* s, NvVideoFrame* out_prev, bool* out_had_prev) {
  if (out_had_prev != NULL) *out_had_prev = false;
  if (s == NULL) return;
  if (s->latest.has_frame) {
    if (out_prev != NULL && out_had_prev != NULL) {
      *out_prev = s->latest.frame;
      *out_had_prev = true;
    }
    memset(&s->latest.frame, 0, sizeof(s->latest.frame));
    s->latest.has_frame = false;
  }
  s->latest.mjpeg_len = 0u;
  s->latest.width = 0u;
  s->latest.height = 0u;
  s->latest.is_mjpeg = false;
}

void nv_cam_linux_session_update_latest_video_frame(
    NvCamLinuxSession* session, const NvVideoFrame* frame, int64_t pts_ns) {
  if (frame == NULL || frame->width == 0u || frame->height == 0u ||
      !nv_cam_linux_session_wants_snapshot(session)) {
    return;
  }

  /* Retain BEFORE locking so release/retain callbacks never run under `state_lock`. */
  if (frame->retain_fn != NULL) frame->retain_fn(frame->lease_ctx);

  bool stored = false;
  bool had_prev = false;
  NvVideoFrame prev;
  memset(&prev, 0, sizeof(prev));
  NvCamLinuxRecorder* rec = NULL;

  pthread_mutex_lock(&session->state_lock);
  const bool need_latest =
      !atomic_load_explicit(&session->closed, memory_order_acquire) &&
      (session->headless ||
       atomic_load_explicit(&session->active, memory_order_acquire) ||
       atomic_load_explicit(&session->photo_waiters, memory_order_acquire) > 0u);
  if (need_latest) {
    nv_cam_linux_session_clear_latest_locked(session, &prev, &had_prev);
    session->latest.frame = *frame;
    session->latest.has_frame = true;
    session->latest.width = frame->width;
    session->latest.height = frame->height;
    session->latest.stride_bytes = frame->planes[0].stride_bytes;
    session->latest.pixel_format = frame->pixel_format;
    session->latest.is_mjpeg = false;
    session->latest.timestamp_ns = pts_ns > 0 ? (uint64_t)pts_ns : frame->timestamp_ns;
    session->latest.generation += 1u;
    stored = true;
    if (atomic_load_explicit(&session->photo_waiters, memory_order_acquire) > 0u) {
      pthread_cond_broadcast(&session->photo_cond);
    }
  }
  if (session->recorder != NULL) {
    rec = session->recorder;
    nv_cam_linux_recorder_retain(rec);
  }
  pthread_mutex_unlock(&session->state_lock);

  if (had_prev && prev.release_fn != NULL) prev.release_fn(prev.lease_ctx);

  /* Run JPEG encoding, disk I/O, and progress/error events strictly outside `state_lock`. */
  if (rec != NULL) {
    if (frame->map_cpu_fn != NULL) {
      NvMappedPlane planes[NV_VIDEO_FRAME_MAX_PLANES];
      uint32_t plane_count = 0u;
      if (frame->map_cpu_fn(frame->lease_ctx, planes, NV_VIDEO_FRAME_MAX_PLANES, &plane_count) &&
          plane_count > 0u) {
        (void)nv_cam_linux_recorder_append_planes(
            rec, frame->width, frame->height, frame->pixel_format, planes, plane_count, pts_ns);
        if (frame->unmap_cpu_fn != NULL) frame->unmap_cpu_fn(frame->lease_ctx);
      }
    }
    nv_cam_linux_recorder_release(rec);
  }

  if (!stored && frame->release_fn != NULL) frame->release_fn(frame->lease_ctx);
}

void nv_cam_linux_session_update_latest_mjpeg(
    NvCamLinuxSession* session, uint32_t width, uint32_t height,
    const uint8_t* data, size_t len, int64_t pts_ns) {
  if (data == NULL || len == 0u || !nv_cam_linux_session_wants_snapshot(session)) return;

  bool had_prev = false;
  NvVideoFrame prev;
  memset(&prev, 0, sizeof(prev));
  NvCamLinuxRecorder* rec = NULL;

  pthread_mutex_lock(&session->state_lock);
  const bool need_latest =
      !atomic_load_explicit(&session->closed, memory_order_acquire) &&
      (session->headless ||
       atomic_load_explicit(&session->active, memory_order_acquire) ||
       atomic_load_explicit(&session->photo_waiters, memory_order_acquire) > 0u);
  if (need_latest) {
    nv_cam_linux_session_clear_latest_locked(session, &prev, &had_prev);
    if (len > session->latest.mjpeg_cap) {
      uint8_t* next = (uint8_t*)realloc(session->latest.mjpeg_data, len);
      if (next != NULL) { session->latest.mjpeg_data = next; session->latest.mjpeg_cap = len; }
    }
    if (session->latest.mjpeg_data != NULL && len <= session->latest.mjpeg_cap) {
      memcpy(session->latest.mjpeg_data, data, len);
      session->latest.mjpeg_len = len;
      session->latest.width = width;
      session->latest.height = height;
      session->latest.stride_bytes = width * 4u;
      session->latest.pixel_format = (uint8_t)NV_FRAME_PIXEL_FORMAT_RGBA8;
      session->latest.is_mjpeg = true;
      session->latest.timestamp_ns = pts_ns > 0 ? (uint64_t)pts_ns : nv_cam_linux_monotonic_ns();
      session->latest.generation += 1u;
      if (atomic_load_explicit(&session->photo_waiters, memory_order_acquire) > 0u) {
        pthread_cond_broadcast(&session->photo_cond);
      }
    }
  }
  if (session->recorder != NULL) {
    rec = session->recorder;
    nv_cam_linux_recorder_retain(rec);
  }
  pthread_mutex_unlock(&session->state_lock);

  if (had_prev && prev.release_fn != NULL) prev.release_fn(prev.lease_ctx);

  if (rec != NULL) {
    (void)nv_cam_linux_recorder_append_frame(
        rec, width, height, (uint8_t)NV_FRAME_PIXEL_FORMAT_RGBA8, data, len,
        width * 4u, pts_ns, true, false);
    nv_cam_linux_recorder_release(rec);
  }
}

int32_t nv_camera_linux_core_submit_leased_frame(
    NvCameraLinuxCore* core, uint32_t session_id, const NvVideoFrame* frame) {
  if (core == NULL || frame == NULL || frame->width == 0u || frame->height == 0u) {
    if (frame != NULL && frame->release_fn != NULL) frame->release_fn(frame->lease_ctx);
    return NV_MOD_INVALID_ARG;
  }
  const NvSurfaceToken any = {0u, 0u};
  NvCamLinuxSession* s = nv_cam_linux_core_find_session(core, any, session_id);
  if (s == NULL) {
    if (frame->release_fn != NULL) frame->release_fn(frame->lease_ctx);
    return NV_MOD_NOT_FOUND;
  }
  pthread_mutex_lock(&s->state_lock);
  s->width = frame->width;
  s->height = frame->height;
  pthread_mutex_unlock(&s->state_lock);
  nv_cam_linux_session_update_latest_video_frame(s, frame, (int64_t)frame->timestamp_ns);
  nv_cam_linux_core_emit_frame(core, session_id, frame);
  nv_cam_linux_session_release(s);
  return NV_MOD_OK;
}

int32_t nv_camera_linux_core_submit_synthetic_frame(
    NvCameraLinuxCore* core, uint32_t session_id, uint32_t width, uint32_t height,
    uint8_t pixel_format, const uint8_t* data_ptr, size_t data_len, uint32_t stride_bytes,
    int64_t pts_ns, bool is_mjpeg) {
  if (core == NULL || data_ptr == NULL || data_len == 0u || width == 0u || height == 0u) {
    return NV_MOD_INVALID_ARG;
  }
  const NvSurfaceToken any = {0u, 0u};
  NvCamLinuxSession* s = nv_cam_linux_core_find_session(core, any, session_id);
  if (s == NULL) return NV_MOD_NOT_FOUND;
  pthread_mutex_lock(&s->state_lock);
  s->width = width;
  s->height = height;
  if (s->frame_pool == NULL && !is_mjpeg) s->frame_pool = nv_cam_linux_frame_pool_create();
  NvCamLinuxFramePool* pool = s->frame_pool;
  if (pool != NULL) pool_retain(pool);
  pthread_mutex_unlock(&s->state_lock);

  if (is_mjpeg) {
    nv_cam_linux_session_update_latest_mjpeg(s, width, height, data_ptr, data_len, pts_ns);
    nv_cam_linux_frame_pool_release(pool);
    nv_cam_linux_session_release(s);
    return NV_MOD_OK;
  }

  int32_t rc = NV_MOD_INTERNAL_ERROR;
  NvCamLinuxPoolSlot* slot = NULL;
  uint8_t* dst = NULL;
  if (pool != NULL && nv_cam_linux_frame_pool_acquire(pool, data_len, &slot, &dst)) {
    memcpy(dst, data_ptr, data_len);
    const uint64_t ts = pts_ns > 0 ? (uint64_t)pts_ns : nv_cam_linux_monotonic_ns();
    const bool is_yuv = (pixel_format == NV_FRAME_PIXEL_FORMAT_NV12 ||
                         pixel_format == NV_FRAME_PIXEL_FORMAT_P010 ||
                         pixel_format == NV_FRAME_PIXEL_FORMAT_YUV420_888);
    const uint8_t cs = (uint8_t)(is_yuv ? NV_FRAME_COLOR_SPACE_REC709 : NV_FRAME_COLOR_SPACE_SRGB);
    const uint8_t cr = (uint8_t)(is_yuv ? NV_FRAME_COLOR_RANGE_VIDEO : NV_FRAME_COLOR_RANGE_FULL);
    NvVideoFrame frame;
    if (nv_cam_linux_frame_pool_commit(
            slot, session_id, width, height, pixel_format, cs, (uint8_t)NV_FRAME_TRANSFER_SRGB, cr,
            0u, false, ts, nv_cam_linux_core_next_frame_seq(core), data_len, stride_bytes,
            &frame)) {
      nv_cam_linux_session_update_latest_video_frame(s, &frame, pts_ns);
      nv_cam_linux_core_emit_frame(core, session_id, &frame);
      rc = NV_MOD_OK;
    }
  }
  nv_cam_linux_frame_pool_release(pool);
  nv_cam_linux_session_release(s);
  return rc;
}
