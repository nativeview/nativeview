/* Atomic-refcounted CPU `NveVideoFrame` builder, zero-copy preview gate
 * (`nve_cam_linux_session_wants_snapshot`), latest-frame/recorder fan-out outside `state_lock`,
 * and deterministic synthetic frame injection for tests. */
#define _POSIX_C_SOURCE 200809L

#include "nve_camera_linux_internal.h"

#include <stdlib.h>
#include <string.h>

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
  if (b->bytes == NULL) { free(b); return false; }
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
            ? 4u : (pixel_format == NVE_FRAME_PIXEL_FORMAT_NV12 ? 2u : 1u);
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

bool nve_cam_linux_session_wants_snapshot(const NveCamLinuxSession* session) {
  if (session == NULL || atomic_load_explicit(&session->closed, memory_order_acquire)) return false;
  return session->headless ||
         atomic_load_explicit(&session->active, memory_order_acquire) ||
         atomic_load_explicit(&session->recording_active, memory_order_acquire) ||
         atomic_load_explicit(&session->photo_waiters, memory_order_acquire) > 0u;
}

void nve_cam_linux_session_update_latest_frame(
    NveCamLinuxSession* session, uint32_t width, uint32_t height, uint8_t pixel_format,
    const uint8_t* data, size_t len, uint32_t stride_bytes, int64_t pts_ns,
    bool is_mjpeg, bool is_yuyv) {
  if (data == NULL || len == 0u || !nve_cam_linux_session_wants_snapshot(session)) return;

  NveCamLinuxRecorder* rec = NULL;
  pthread_mutex_lock(&session->state_lock);
  const bool need_latest =
      !atomic_load_explicit(&session->closed, memory_order_acquire) &&
      (session->headless ||
       atomic_load_explicit(&session->active, memory_order_acquire) ||
       atomic_load_explicit(&session->photo_waiters, memory_order_acquire) > 0u);
  if (need_latest) {
    if (len > session->latest.cap) {
      uint8_t* next = (uint8_t*)realloc(session->latest.data, len);
      if (next != NULL) { session->latest.data = next; session->latest.cap = len; }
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
      session->latest.generation += 1u;
      if (atomic_load_explicit(&session->photo_waiters, memory_order_acquire) > 0u) {
        pthread_cond_broadcast(&session->photo_cond);
      }
    }
  }
  if (session->recorder != NULL) {
    rec = session->recorder;
    nve_cam_linux_recorder_retain(rec);
  }
  pthread_mutex_unlock(&session->state_lock);

  /* Run JPEG encoding, disk I/O, and progress/error events strictly outside `state_lock`. */
  if (rec != NULL) {
    (void)nve_cam_linux_recorder_append_frame(
        rec, width, height, pixel_format, data, len, stride_bytes, pts_ns, is_mjpeg, is_yuyv);
    nve_cam_linux_recorder_release(rec);
  }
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
  s->width = width; s->height = height;
  pthread_mutex_unlock(&s->state_lock);
  nve_cam_linux_session_update_latest_frame(
      s, width, height, pixel_format, data_ptr, data_len, stride_bytes, pts_ns, is_mjpeg, false);
  if (!is_mjpeg) {
    NveVideoFrame frame;
    const uint64_t ts = pts_ns > 0 ? (uint64_t)pts_ns : nve_cam_linux_monotonic_ns();
    const bool is_yuv = (pixel_format == NVE_FRAME_PIXEL_FORMAT_NV12 ||
                         pixel_format == NVE_FRAME_PIXEL_FORMAT_P010 ||
                         pixel_format == NVE_FRAME_PIXEL_FORMAT_YUV420_888);
    const uint8_t cs = (uint8_t)(is_yuv ? NVE_FRAME_COLOR_SPACE_REC709 : NVE_FRAME_COLOR_SPACE_SRGB);
    const uint8_t cr = (uint8_t)(is_yuv ? NVE_FRAME_COLOR_RANGE_VIDEO : NVE_FRAME_COLOR_RANGE_FULL);
    if (nve_cam_linux_cpu_frame_create(
            session_id, width, height, pixel_format, cs, (uint8_t)NVE_FRAME_TRANSFER_SRGB, cr,
            0u, false, ts, nve_cam_linux_core_next_frame_seq(core), data_ptr, data_len,
            stride_bytes, &frame)) {
      nve_cam_linux_core_emit_frame(core, session_id, &frame);
    }
  }
  nve_cam_linux_session_release(s);
  return NVE_MOD_OK;
}
