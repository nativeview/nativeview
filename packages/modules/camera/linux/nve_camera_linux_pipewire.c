/* Optional PipeWire (`libpipewire-0.3`) camera discovery & zero-copy `SPA_DATA_DmaBuf` capture
 * backend (`NVE_CAMERA_LINUX_HAS_PIPEWIRE`), with refcounted buffer-return leasing (zero live
 * tearing), fresh per-connection portal sockets, multi-plane validation, thread-safe `map_cpu`,
 * on-demand DMA-BUF photo/recording snapshots, and `MemFd`/`MemPtr`/YUY2 CPU fallback. */
#define _POSIX_C_SOURCE 200809L

#include "nve_camera_linux_internal.h"

#if defined(__linux__) && defined(NVE_CAMERA_LINUX_HAS_PIPEWIRE)

#include <errno.h>
#include <fcntl.h>
#include <linux/dma-buf.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <unistd.h>

#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wpedantic"
#pragma GCC diagnostic ignored "-Wconversion"
#pragma GCC diagnostic ignored "-Wsign-conversion"
#pragma GCC diagnostic ignored "-Wunused-parameter"
#pragma GCC diagnostic ignored "-Wshadow"
#endif
#include <pipewire/pipewire.h>
#include <spa/param/video/format-utils.h>
#include <spa/pod/builder.h>
#if defined(__GNUC__) || defined(__clang__)
#pragma GCC diagnostic pop
#endif

enum {
  NVE_PW_MAX_INFLIGHT_LEASES = 4u,
  NVE_PW_RET_QUEUE_CAP = 16u,
};

static bool dmabuf_sync_ioctl(int fd, uint64_t flags) {
  struct dma_buf_sync s;
  s.flags = flags;
  int r;
  do { r = ioctl(fd, DMA_BUF_IOCTL_SYNC, &s); } while (r == -1 && errno == EINTR);
  return r == 0;
}

typedef struct PwStreamHandle {
  atomic_uint_fast32_t refs;
  NveCameraLinuxCore* core;
  NveCamLinuxSession* session;
  struct pw_thread_loop* loop;
  struct pw_context* ctx;
  struct pw_core* pw_core;
  struct pw_stream* stream;
  struct spa_hook stream_hook;
  struct spa_video_info_raw video_info;
  NveCamLinuxFourccInfo fmt_info;
  uint64_t drm_modifier;
  bool has_format;
  uint8_t* yuyv_scratch;
  size_t yuyv_scratch_cap;

  pthread_mutex_t ret_lock;
  struct pw_buffer* ret_queue[NVE_PW_RET_QUEUE_CAP];
  size_t ret_count;
  uint32_t in_flight_leases;
  bool stream_alive;
} PwStreamHandle;

static void pw_stream_retain(PwStreamHandle* h) {
  if (h != NULL) atomic_fetch_add_explicit(&h->refs, 1u, memory_order_relaxed);
}

static void pw_stream_release(PwStreamHandle* h) {
  if (h == NULL) return;
  if (atomic_fetch_sub_explicit(&h->refs, 1u, memory_order_acq_rel) == 1u) {
    if (h->session != NULL) nve_cam_linux_session_release(h->session);
    free(h->yuyv_scratch);
    pthread_mutex_destroy(&h->ret_lock);
    free(h);
  }
}

static void pw_drain_return_queue_on_loop(PwStreamHandle* h) {
  struct pw_buffer* batch[NVE_PW_RET_QUEUE_CAP];
  size_t n = 0u;
  pthread_mutex_lock(&h->ret_lock);
  if (h->stream_alive && h->ret_count > 0u) {
    n = h->ret_count;
    memcpy(batch, h->ret_queue, n * sizeof(batch[0]));
    h->ret_count = 0u;
  }
  pthread_mutex_unlock(&h->ret_lock);
  for (size_t i = 0u; i < n; ++i) {
    pw_stream_queue_buffer(h->stream, batch[i]);
  }
}

static int on_pw_return_buffers(
    struct spa_loop* loop, bool async, uint32_t seq, const void* data, size_t size, void* user_data) {
  (void)loop; (void)async; (void)seq; (void)data; (void)size;
  PwStreamHandle* h = (PwStreamHandle*)user_data;
  if (h != NULL) pw_drain_return_queue_on_loop(h);
  return 0;
}

/* ---------------- Atomic-refcounted DMA-BUF lease ---------------- */

typedef struct PwDmabufLease {
  atomic_uint refcount;
  pthread_mutex_t map_lock;
  PwStreamHandle* stream;
  struct pw_buffer* pw_buf;
  int fd;
  size_t map_size;
  void* mapped_ptr;
  bool mapped_synced;
  uint32_t width;
  uint32_t height;
  uint8_t pixel_format;
  uint8_t plane_count;
  uint32_t offsets[2];
  uint32_t strides[2];
} PwDmabufLease;

static void dmabuf_lease_retain(void* ctx) {
  if (ctx != NULL) {
    atomic_fetch_add_explicit(&((PwDmabufLease*)ctx)->refcount, 1u, memory_order_relaxed);
  }
}

static void dmabuf_lease_release(void* ctx) {
  if (ctx == NULL) return;
  PwDmabufLease* l = (PwDmabufLease*)ctx;
  if (atomic_fetch_sub_explicit(&l->refcount, 1u, memory_order_acq_rel) == 1u) {
    if (l->mapped_ptr != NULL && l->mapped_ptr != MAP_FAILED) {
      if (l->mapped_synced && l->fd >= 0) {
        (void)dmabuf_sync_ioctl(l->fd, DMA_BUF_SYNC_END | DMA_BUF_SYNC_READ);
      }
      munmap(l->mapped_ptr, l->map_size);
    }
    if (l->fd >= 0) close(l->fd);
    pthread_mutex_destroy(&l->map_lock);

    PwStreamHandle* h = l->stream;
    if (h != NULL) {
      pthread_mutex_lock(&h->ret_lock);
      if (h->in_flight_leases > 0u) h->in_flight_leases -= 1u;
      if (h->stream_alive && l->pw_buf != NULL && h->ret_count < NVE_PW_RET_QUEUE_CAP) {
        h->ret_queue[h->ret_count++] = l->pw_buf;
        (void)pw_loop_invoke(
            pw_thread_loop_get_loop(h->loop), &on_pw_return_buffers, 0u, NULL, 0u, false, h);
      }
      pthread_mutex_unlock(&h->ret_lock);
      pw_stream_release(h);
    }
    free(l);
  }
}

static bool dmabuf_lease_map_cpu(
    void* ctx, NveMappedPlane* out_planes, uint32_t max_planes, uint32_t* out_plane_count) {
  if (ctx == NULL || out_planes == NULL || out_plane_count == NULL) return false;
  PwDmabufLease* l = (PwDmabufLease*)ctx;
  pthread_mutex_lock(&l->map_lock);
  if (l->fd < 0 || l->map_size == 0u || l->plane_count == 0u || l->plane_count > max_planes) {
    pthread_mutex_unlock(&l->map_lock);
    return false;
  }
  if (l->mapped_ptr == NULL) {
    void* p = mmap(NULL, l->map_size, PROT_READ, MAP_SHARED, l->fd, 0);
    if (p == MAP_FAILED) { pthread_mutex_unlock(&l->map_lock); return false; }
    l->mapped_ptr = p;
  }
  if (!dmabuf_sync_ioctl(l->fd, DMA_BUF_SYNC_START | DMA_BUF_SYNC_READ)) {
    pthread_mutex_unlock(&l->map_lock);
    return false;
  }

  const uint8_t* base = (const uint8_t*)l->mapped_ptr;
  bool ok = true;
  for (uint8_t i = 0u; i < l->plane_count; ++i) {
    const uint32_t rows = (i == 0u) ? l->height : (l->height + 1u) / 2u;
    const size_t plen = (size_t)l->strides[i] * (size_t)rows;
    if ((size_t)l->offsets[i] > l->map_size || plen > l->map_size - (size_t)l->offsets[i]) {
      ok = false;
      break;
    }
    const uint16_t ps =
        (l->pixel_format == NVE_FRAME_PIXEL_FORMAT_BGRA8 ||
         l->pixel_format == NVE_FRAME_PIXEL_FORMAT_RGBA8)
            ? 4u
            : (l->pixel_format == NVE_FRAME_PIXEL_FORMAT_P010 ? (i == 0u ? 2u : 4u)
                                                              : (i == 0u ? 1u : 2u));
    out_planes[i] = (NveMappedPlane){base + l->offsets[i], plen, l->strides[i], ps, 0u};
  }
  if (!ok) {
    (void)dmabuf_sync_ioctl(l->fd, DMA_BUF_SYNC_END | DMA_BUF_SYNC_READ);
    pthread_mutex_unlock(&l->map_lock);
    return false;
  }
  l->mapped_synced = true;
  *out_plane_count = l->plane_count;
  pthread_mutex_unlock(&l->map_lock);
  return true;
}

static void dmabuf_lease_unmap_cpu(void* ctx) {
  if (ctx == NULL) return;
  PwDmabufLease* l = (PwDmabufLease*)ctx;
  pthread_mutex_lock(&l->map_lock);
  if (l->mapped_synced && l->fd >= 0) {
    (void)dmabuf_sync_ioctl(l->fd, DMA_BUF_SYNC_END | DMA_BUF_SYNC_READ);
    l->mapped_synced = false;
  }
  pthread_mutex_unlock(&l->map_lock);
}

/* ---------------- PipeWire `pw_stream` Capture ---------------- */

static uint32_t pw_spa_format_to_portable(enum spa_video_format fmt) {
  switch (fmt) {
    case SPA_VIDEO_FORMAT_NV12: return NVE_CAM_SPA_VIDEO_FORMAT_NV12;
    case SPA_VIDEO_FORMAT_P010_10LE: return NVE_CAM_SPA_VIDEO_FORMAT_P010_10LE;
    case SPA_VIDEO_FORMAT_BGRA: return NVE_CAM_SPA_VIDEO_FORMAT_BGRA;
    case SPA_VIDEO_FORMAT_RGBA: return NVE_CAM_SPA_VIDEO_FORMAT_RGBA;
    case SPA_VIDEO_FORMAT_BGRx: return NVE_CAM_SPA_VIDEO_FORMAT_BGRx;
    case SPA_VIDEO_FORMAT_RGBx: return NVE_CAM_SPA_VIDEO_FORMAT_RGBx;
    case SPA_VIDEO_FORMAT_YUY2: return NVE_CAM_SPA_VIDEO_FORMAT_YUY2;
    case SPA_VIDEO_FORMAT_I420: return NVE_CAM_SPA_VIDEO_FORMAT_I420;
    default: return 0u;
  }
}

static enum spa_video_format pw_preferred_spa_format(uint32_t native_code) {
  switch (native_code) {
    case NVE_CAM_SPA_VIDEO_FORMAT_P010_10LE:
    case NVE_CAM_FOURCC_P010: return SPA_VIDEO_FORMAT_P010_10LE;
    case NVE_CAM_SPA_VIDEO_FORMAT_BGRA:
    case NVE_CAM_FOURCC_BA24:
    case NVE_CAM_FOURCC_XR24: return SPA_VIDEO_FORMAT_BGRA;
    case NVE_CAM_SPA_VIDEO_FORMAT_RGBA:
    case NVE_CAM_FOURCC_AB24:
    case NVE_CAM_FOURCC_XB24: return SPA_VIDEO_FORMAT_RGBA;
    case NVE_CAM_SPA_VIDEO_FORMAT_YUY2:
    case NVE_CAM_FOURCC_YUYV: return SPA_VIDEO_FORMAT_YUY2;
    case NVE_CAM_SPA_VIDEO_FORMAT_I420:
    case NVE_CAM_FOURCC_YU12: return SPA_VIDEO_FORMAT_I420;
    default: return SPA_VIDEO_FORMAT_NV12;
  }
}

static void on_pw_param_changed(void* userdata, uint32_t id, const struct spa_pod* param) {
  PwStreamHandle* h = (PwStreamHandle*)userdata;
  if (h == NULL || param == NULL || id != SPA_PARAM_Format) return;
  struct spa_video_info_raw info;
  memset(&info, 0, sizeof(info));
  if (spa_format_video_raw_parse(param, &info) < 0) return;

  NveCamLinuxFourccInfo fi;
  if (!nve_cam_linux_spa_format_info(pw_spa_format_to_portable(info.format), &fi)) return;
  h->video_info = info;
  h->fmt_info = fi;
  h->drm_modifier = (info.flags & SPA_VIDEO_FLAG_MODIFIER) != 0u
                        ? info.modifier : NVE_CAM_LINUX_DRM_MOD_LINEAR;
  h->has_format = true;

  uint8_t buf[512];
  struct spa_pod_builder b = SPA_POD_BUILDER_INIT(buf, sizeof(buf));
  const struct spa_pod* params[1];
  const int data_types =
      (1 << SPA_DATA_DmaBuf) | (1 << SPA_DATA_MemFd) | (1 << SPA_DATA_MemPtr);
  params[0] = (const struct spa_pod*)spa_pod_builder_add_object(
      &b, SPA_TYPE_OBJECT_ParamBuffers, SPA_PARAM_Buffers,
      SPA_PARAM_BUFFERS_buffers, SPA_POD_CHOICE_RANGE_Int(6, 4, 8),
      SPA_PARAM_BUFFERS_dataType, SPA_POD_Int(data_types));
  (void)pw_stream_update_params(h->stream, params, 1u);
}

static void pw_snapshot_dmabuf_on_demand(
    PwStreamHandle* h, const struct spa_data* d0, int owned_fd,
    const NveCamLinuxDmabufDesc* desc, uint64_t ts_ns) {
  if (!nve_cam_linux_session_wants_snapshot(h->session)) return;
  if (d0->data != NULL && d0->chunk != NULL && d0->chunk->size > 0u &&
      (uint64_t)d0->chunk->offset + (uint64_t)d0->chunk->size <= (uint64_t)d0->maxsize) {
    nve_cam_linux_session_update_latest_frame(
        h->session, desc->width, desc->height, desc->pixel_format,
        (const uint8_t*)d0->data + d0->chunk->offset, (size_t)d0->chunk->size,
        desc->strides[0], (int64_t)ts_ns, false, h->fmt_info.is_yuyv);
    return;
  }
  if (owned_fd < 0 || d0->maxsize == 0u) return;
  void* mapped = mmap(NULL, d0->maxsize, PROT_READ, MAP_SHARED, owned_fd, 0);
  if (mapped == MAP_FAILED) return;
  if (dmabuf_sync_ioctl(owned_fd, DMA_BUF_SYNC_START | DMA_BUF_SYNC_READ)) {
    const uint32_t off = d0->chunk != NULL ? d0->chunk->offset : 0u;
    const size_t avail = off < d0->maxsize ? (size_t)(d0->maxsize - off) : 0u;
    if (avail > 0u) {
      nve_cam_linux_session_update_latest_frame(
          h->session, desc->width, desc->height, desc->pixel_format,
          (const uint8_t*)mapped + off, avail, desc->strides[0], (int64_t)ts_ns,
          false, h->fmt_info.is_yuyv);
    }
    (void)dmabuf_sync_ioctl(owned_fd, DMA_BUF_SYNC_END | DMA_BUF_SYNC_READ);
  }
  munmap(mapped, d0->maxsize);
}

static void on_pw_process(void* userdata) {
  PwStreamHandle* h = (PwStreamHandle*)userdata;
  if (h == NULL || h->stream == NULL) return;
  pw_drain_return_queue_on_loop(h);
  struct pw_buffer* b = pw_stream_dequeue_buffer(h->stream);
  if (b == NULL) return;

  bool leased = false;
  if (h->has_format && b->buffer != NULL && b->buffer->n_datas > 0u) {
    struct spa_data* d0 = &b->buffer->datas[0];
    const uint32_t w = h->video_info.size.width;
    const uint32_t hgt = h->video_info.size.height;
    const uint64_t ts_ns = nve_cam_linux_monotonic_ns();
    const uint64_t seq = nve_cam_linux_core_next_frame_seq(h->core);
    const bool single_fd_ok =
        (h->fmt_info.plane_count == 1u || b->buffer->n_datas < 2u ||
         b->buffer->datas[1].fd == d0->fd || b->buffer->datas[1].fd < 0);

    if (d0->type == SPA_DATA_DmaBuf && d0->fd >= 0 && h->fmt_info.supports_dmabuf && single_fd_ok) {
      bool can_lease = false;
      pthread_mutex_lock(&h->ret_lock);
      if (h->in_flight_leases < NVE_PW_MAX_INFLIGHT_LEASES) {
        h->in_flight_leases += 1u;
        can_lease = true;
      }
      pthread_mutex_unlock(&h->ret_lock);

      if (can_lease) {
        const int owned_fd = fcntl((int)d0->fd, F_DUPFD_CLOEXEC, 0);
        if (owned_fd >= 0) {
          NveCamLinuxDmabufDesc desc;
          memset(&desc, 0, sizeof(desc));
          desc.fd = owned_fd; desc.width = w; desc.height = hgt;
          desc.pixel_format = h->fmt_info.frame_pixel_format;
          desc.color_space = (uint8_t)NVE_FRAME_COLOR_SPACE_REC709;
          desc.transfer = (uint8_t)NVE_FRAME_TRANSFER_SRGB;
          desc.color_range = (uint8_t)NVE_FRAME_COLOR_RANGE_VIDEO;
          desc.drm_modifier = h->drm_modifier;
          desc.plane_count = h->fmt_info.plane_count;
          desc.cpu_mappable = true;
          desc.offsets[0] = d0->chunk != NULL ? d0->chunk->offset : 0u;
          desc.strides[0] = d0->chunk != NULL && d0->chunk->stride > 0
                                ? (uint32_t)d0->chunk->stride
                                : nve_cam_linux_min_plane_stride(desc.pixel_format, 0u, w);
          if (desc.plane_count == 2u) {
            if (b->buffer->n_datas >= 2u && b->buffer->datas[1].chunk != NULL) {
              desc.offsets[1] = b->buffer->datas[1].chunk->offset;
              desc.strides[1] = b->buffer->datas[1].chunk->stride > 0
                                    ? (uint32_t)b->buffer->datas[1].chunk->stride : desc.strides[0];
            } else {
              desc.offsets[1] = desc.offsets[0] + desc.strides[0] * hgt;
              desc.strides[1] = desc.strides[0];
            }
          }
          PwDmabufLease* lease = (PwDmabufLease*)calloc(1u, sizeof(*lease));
          NveVideoFrame frame;
          if (lease != NULL && nve_cam_linux_populate_dmabuf_frame(
                                   &desc, h->session->session_id, ts_ns, seq, lease,
                                   &dmabuf_lease_retain, &dmabuf_lease_release,
                                   &dmabuf_lease_map_cpu, &dmabuf_lease_unmap_cpu, &frame)) {
            atomic_init(&lease->refcount, 1u);
            pthread_mutex_init(&lease->map_lock, NULL);
            pw_stream_retain(h);
            lease->stream = h;
            lease->pw_buf = b;
            lease->fd = owned_fd;
            lease->map_size = d0->maxsize;
            lease->width = w; lease->height = hgt;
            lease->pixel_format = desc.pixel_format;
            lease->plane_count = desc.plane_count;
            lease->offsets[0] = desc.offsets[0]; lease->offsets[1] = desc.offsets[1];
            lease->strides[0] = desc.strides[0]; lease->strides[1] = desc.strides[1];
            pw_snapshot_dmabuf_on_demand(h, d0, owned_fd, &desc, ts_ns);
            leased = true;
            nve_cam_linux_core_emit_frame(h->core, h->session->session_id, &frame);
          } else {
            free(lease);
            close(owned_fd);
          }
        }
        if (!leased) {
          pthread_mutex_lock(&h->ret_lock);
          if (h->in_flight_leases > 0u) h->in_flight_leases -= 1u;
          pthread_mutex_unlock(&h->ret_lock);
        }
      }
    } else if (d0->data != NULL && d0->chunk != NULL && d0->chunk->size > 0u &&
               (uint64_t)d0->chunk->offset + (uint64_t)d0->chunk->size <= (uint64_t)d0->maxsize) {
      const uint8_t* ptr = (const uint8_t*)d0->data + d0->chunk->offset;
      const size_t len = (size_t)d0->chunk->size;
      const uint32_t raw_stride =
          d0->chunk->stride > 0
              ? (uint32_t)d0->chunk->stride
              : (h->fmt_info.is_yuyv ? w * 2u
                                     : nve_cam_linux_min_plane_stride(
                                           h->fmt_info.frame_pixel_format, 0u, w));
      nve_cam_linux_session_update_latest_frame(
          h->session, w, hgt, h->fmt_info.frame_pixel_format, ptr, len, raw_stride,
          (int64_t)ts_ns, false, h->fmt_info.is_yuyv);

      const uint8_t* emit_ptr = ptr;
      size_t emit_len = len;
      uint32_t emit_stride = raw_stride;
      bool emit_ok = true;
      if (h->fmt_info.is_yuyv) {
        const size_t rgba_len = (size_t)w * (size_t)hgt * 4u;
        if (rgba_len > h->yuyv_scratch_cap) {
          uint8_t* next = (uint8_t*)realloc(h->yuyv_scratch, rgba_len);
          if (next != NULL) { h->yuyv_scratch = next; h->yuyv_scratch_cap = rgba_len; }
        }
        emit_ok = h->yuyv_scratch != NULL && rgba_len <= h->yuyv_scratch_cap &&
                  nve_cam_linux_convert_yuyv_to_rgba(
                      ptr, len, w, hgt, raw_stride, h->yuyv_scratch, rgba_len);
        emit_ptr = h->yuyv_scratch; emit_len = rgba_len; emit_stride = w * 4u;
      }
      if (emit_ok) {
        const bool is_yuv = !h->fmt_info.is_yuyv &&
                            (h->fmt_info.frame_pixel_format == NVE_FRAME_PIXEL_FORMAT_NV12 ||
                             h->fmt_info.frame_pixel_format == NVE_FRAME_PIXEL_FORMAT_P010 ||
                             h->fmt_info.frame_pixel_format == NVE_FRAME_PIXEL_FORMAT_YUV420_888);
        NveVideoFrame frame;
        if (nve_cam_linux_cpu_frame_create(
                h->session->session_id, w, hgt, h->fmt_info.frame_pixel_format,
                (uint8_t)(is_yuv ? NVE_FRAME_COLOR_SPACE_REC709 : NVE_FRAME_COLOR_SPACE_SRGB),
                (uint8_t)NVE_FRAME_TRANSFER_SRGB,
                (uint8_t)(is_yuv ? NVE_FRAME_COLOR_RANGE_VIDEO : NVE_FRAME_COLOR_RANGE_FULL),
                0u, false, ts_ns, seq, emit_ptr, emit_len, emit_stride, &frame)) {
          nve_cam_linux_core_emit_frame(h->core, h->session->session_id, &frame);
        }
      }
    }
  }
  if (!leased) pw_stream_queue_buffer(h->stream, b);
}

static const struct pw_stream_events kPwStreamEvents = {
    PW_VERSION_STREAM_EVENTS, .param_changed = &on_pw_param_changed, .process = &on_pw_process,
};

static int32_t pw_backend_open_stream(
    NveCameraLinuxCore* core, NveCamLinuxSession* session, bool use_portal,
    const NveCamLinuxDeviceInfo* device, const NveCamLinuxFormatCandidate* format,
    float target_fps, bool start_active, void** out_handle) {
  if (core == NULL || session == NULL || device == NULL || format == NULL || out_handle == NULL) {
    return NVE_MOD_INVALID_ARG;
  }
  nve_cam_linux_pw_init_once();
  PwStreamHandle* h = (PwStreamHandle*)calloc(1u, sizeof(*h));
  if (h == NULL) return NVE_MOD_INTERNAL_ERROR;
  atomic_init(&h->refs, 1u);
  pthread_mutex_init(&h->ret_lock, NULL);
  h->core = core;
  nve_cam_linux_session_retain(session);
  h->session = session;
  h->stream_alive = true;

  h->loop = pw_thread_loop_new("nve-cam-pw-stream", NULL);
  if (h->loop == NULL) { pw_stream_release(h); return NVE_MOD_IO_ERROR; }
  h->ctx = pw_context_new(pw_thread_loop_get_loop(h->loop), NULL, 0);
  if (h->ctx == NULL || pw_thread_loop_start(h->loop) != 0) {
    if (h->ctx != NULL) pw_context_destroy(h->ctx);
    pw_thread_loop_destroy(h->loop);
    pw_stream_release(h);
    return NVE_MOD_IO_ERROR;
  }

  pw_thread_loop_lock(h->loop);
  h->pw_core = (struct pw_core*)nve_cam_linux_pw_connect_core(h->ctx, use_portal);
  if (h->pw_core == NULL) {
    pw_thread_loop_unlock(h->loop);
    pw_thread_loop_stop(h->loop);
    pw_context_destroy(h->ctx);
    pw_thread_loop_destroy(h->loop);
    pw_stream_release(h);
    return NVE_MOD_IO_ERROR;
  }

  char target_buf[32];
  (void)snprintf(target_buf, sizeof(target_buf), "%u", device->pw_node_id);
#ifdef PW_KEY_TARGET_OBJECT
  const char* target_key = PW_KEY_TARGET_OBJECT;
#else
  const char* target_key = "target.object";
#endif
  struct pw_properties* props = pw_properties_new(
      PW_KEY_MEDIA_TYPE, "Video", PW_KEY_MEDIA_CATEGORY, "Capture",
      PW_KEY_MEDIA_ROLE, "Camera", target_key, target_buf, NULL);
  h->stream = pw_stream_new(h->pw_core, "nve-camera-stream", props);
  if (h->stream == NULL) {
    (void)pw_core_disconnect(h->pw_core);
    pw_thread_loop_unlock(h->loop);
    pw_thread_loop_stop(h->loop);
    pw_context_destroy(h->ctx);
    pw_thread_loop_destroy(h->loop);
    pw_stream_release(h);
    return NVE_MOD_IO_ERROR;
  }
  pw_stream_add_listener(h->stream, &h->stream_hook, &kPwStreamEvents, h);

  uint8_t pod_buf[1024];
  struct spa_pod_builder b = SPA_POD_BUILDER_INIT(pod_buf, sizeof(pod_buf));
  struct spa_rectangle def_rect = SPA_RECTANGLE(format->width, format->height);
  struct spa_rectangle min_rect = SPA_RECTANGLE(160u, 120u);
  struct spa_rectangle max_rect = SPA_RECTANGLE(7680u, 4320u);
  const float cfps = target_fps < 1.0f ? 30.0f : (target_fps > 240.0f ? 240.0f : target_fps);
  struct spa_fraction def_fps = SPA_FRACTION((uint32_t)cfps, 1u);
  struct spa_fraction min_fps = SPA_FRACTION(1u, 1u);
  struct spa_fraction max_fps = SPA_FRACTION(240u, 1u);
  const enum spa_video_format pref = pw_preferred_spa_format(format->native_code);

  struct spa_pod_frame obj_f, mod_f;
  spa_pod_builder_push_object(&b, &obj_f, SPA_TYPE_OBJECT_Format, SPA_PARAM_EnumFormat);
  spa_pod_builder_add(
      &b,
      SPA_FORMAT_mediaType, SPA_POD_Id(SPA_MEDIA_TYPE_video),
      SPA_FORMAT_mediaSubtype, SPA_POD_Id(SPA_MEDIA_SUBTYPE_raw),
      SPA_FORMAT_VIDEO_format,
      SPA_POD_CHOICE_ENUM_Id(7, pref, SPA_VIDEO_FORMAT_NV12, SPA_VIDEO_FORMAT_P010_10LE,
                             SPA_VIDEO_FORMAT_BGRA, SPA_VIDEO_FORMAT_RGBA,
                             SPA_VIDEO_FORMAT_YUY2, SPA_VIDEO_FORMAT_I420),
      SPA_FORMAT_VIDEO_size, SPA_POD_CHOICE_RANGE_Rectangle(&def_rect, &min_rect, &max_rect),
      SPA_FORMAT_VIDEO_framerate, SPA_POD_CHOICE_RANGE_Fraction(&def_fps, &min_fps, &max_fps),
      0);
  spa_pod_builder_prop(&b, SPA_FORMAT_VIDEO_modifier, SPA_POD_PROP_FLAG_MANDATORY | SPA_POD_PROP_FLAG_DONT_FIXATE);
  spa_pod_builder_push_choice(&b, &mod_f, SPA_CHOICE_Enum, 0);
  spa_pod_builder_long(&b, (int64_t)NVE_CAM_LINUX_DRM_MOD_LINEAR);
  spa_pod_builder_long(&b, (int64_t)NVE_CAM_LINUX_DRM_MOD_LINEAR);
  spa_pod_builder_long(&b, (int64_t)NVE_CAM_LINUX_DRM_MOD_INVALID);
  spa_pod_builder_pop(&b, &mod_f);
  const struct spa_pod* params[1];
  params[0] = (const struct spa_pod*)spa_pod_builder_pop(&b, &obj_f);

  unsigned flags = (unsigned)PW_STREAM_FLAG_AUTOCONNECT | (unsigned)PW_STREAM_FLAG_MAP_BUFFERS;
  if (!start_active) flags |= (unsigned)PW_STREAM_FLAG_INACTIVE;
  const int rc = pw_stream_connect(
      h->stream, PW_DIRECTION_INPUT, PW_ID_ANY, (enum pw_stream_flags)flags, params, 1u);
  pw_thread_loop_unlock(h->loop);
  if (rc < 0) {
    pw_thread_loop_stop(h->loop);
    spa_hook_remove(&h->stream_hook);
    pw_stream_destroy(h->stream);
    (void)pw_core_disconnect(h->pw_core);
    pw_context_destroy(h->ctx);
    pw_thread_loop_destroy(h->loop);
    pw_stream_release(h);
    return NVE_MOD_IO_ERROR;
  }
  *out_handle = h;
  return NVE_MOD_OK;
}

static int32_t pw_backend_set_active(void* handle, bool active) {
  PwStreamHandle* h = (PwStreamHandle*)handle;
  if (h == NULL || h->stream == NULL) return NVE_MOD_INVALID_ARG;
  pw_thread_loop_lock(h->loop);
  const int rc = pw_stream_set_active(h->stream, active);
  pw_thread_loop_unlock(h->loop);
  return rc == 0 ? NVE_MOD_OK : NVE_MOD_IO_ERROR;
}

static void pw_backend_close_stream(void* handle) {
  PwStreamHandle* h = (PwStreamHandle*)handle;
  if (h == NULL) return;
  pthread_mutex_lock(&h->ret_lock);
  h->stream_alive = false;
  h->ret_count = 0u;
  pthread_mutex_unlock(&h->ret_lock);

  pw_thread_loop_stop(h->loop);
  if (h->stream != NULL) {
    spa_hook_remove(&h->stream_hook);
    pw_stream_destroy(h->stream);
    h->stream = NULL;
  }
  if (h->pw_core != NULL) { (void)pw_core_disconnect(h->pw_core); h->pw_core = NULL; }
  if (h->ctx != NULL) { pw_context_destroy(h->ctx); h->ctx = NULL; }
  if (h->loop != NULL) { pw_thread_loop_destroy(h->loop); h->loop = NULL; }
  pw_stream_release(h);
}

static const NveCamLinuxBackendVtable kPipeWireBackend = {
    .name = "pipewire", .is_available = &nve_cam_linux_pw_is_available,
    .list_devices = &nve_cam_linux_pw_list_devices, .list_formats = &nve_cam_linux_pw_list_formats,
    .open_stream = &pw_backend_open_stream, .set_active = &pw_backend_set_active,
    .close_stream = &pw_backend_close_stream,
};

const NveCamLinuxBackendVtable* nve_cam_linux_pw_backend(void) { return &kPipeWireBackend; }

#else
const NveCamLinuxBackendVtable* nve_cam_linux_pw_backend(void) { return NULL; }
#endif /* __linux__ && NVE_CAMERA_LINUX_HAS_PIPEWIRE */
