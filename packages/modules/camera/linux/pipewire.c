/* Optional PipeWire (`libpipewire-0.3`) camera discovery & zero-copy `SPA_DATA_DmaBuf` capture
 * backend (`NV_CAMERA_LINUX_HAS_PIPEWIRE`), with refcounted buffer-return leasing (zero live
 * tearing), fresh per-connection portal sockets, multi-plane validation, thread-safe `map_cpu`,
 * on-demand DMA-BUF photo/recording snapshots, and `MemFd`/`MemPtr`/YUY2 CPU fallback. */
#define _POSIX_C_SOURCE 200809L

#include "internal.h"

#if defined(__linux__) && defined(NV_CAMERA_LINUX_HAS_PIPEWIRE)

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
  NV_PW_MAX_INFLIGHT_LEASES = 4u,
  NV_PW_RET_QUEUE_CAP = 16u,
};

static bool dmabuf_sync_ioctl(int fd, uint64_t flags) {
  struct dma_buf_sync s;
  s.flags = flags;
  int r;
  do { r = ioctl(fd, DMA_BUF_IOCTL_SYNC, &s); } while (r == -1 && errno == EINTR);
  return r == 0;
}

typedef struct PwStreamHandle PwStreamHandle;

/* Inline lease slot inside `PwStreamHandle`: handles both `SPA_DATA_DmaBuf` and
 * `SPA_DATA_MemFd`/`SPA_DATA_MemPtr` with 0 per-frame `calloc`/`malloc`/`memcpy`. */
typedef struct PwFrameLease {
  atomic_uint refcount;
  bool in_use, is_dmabuf, mapped_synced, cpu_mapped_now;
  pthread_mutex_t map_lock;
  PwStreamHandle* stream;
  struct pw_buffer* pw_buf;
  uint64_t buf_gen;
  int fd;
  size_t map_size, cpu_len;
  void* mapped_ptr;
  const uint8_t* cpu_ptr;
  uint32_t width, height;
  uint8_t pixel_format, plane_count;
  uint32_t offsets[2], strides[2];
} PwFrameLease;

struct PwStreamHandle {
  atomic_uint_fast32_t refs;
  NvCameraLinuxCore* core;
  NvCamLinuxSession* session;
  struct pw_thread_loop* loop;
  struct pw_context* ctx;
  struct pw_core* pw_core;
  struct pw_stream* stream;
  struct spa_hook stream_hook;
  struct spa_video_info_raw video_info;
  NvCamLinuxFourccInfo fmt_info;
  uint64_t drm_modifier, buf_gen;
  bool has_format, stream_alive;
  NvCamLinuxFramePool* yuyv_pool;
  pthread_mutex_t ret_lock;
  pthread_cond_t invoker_cond;
  PwFrameLease leases[NV_PW_MAX_INFLIGHT_LEASES];
  struct pw_buffer* ret_queue[NV_PW_RET_QUEUE_CAP];
  size_t ret_count;
  uint32_t in_flight_leases, active_invokers;
};

static void pw_stream_retain(PwStreamHandle* h) {
  if (h != NULL) atomic_fetch_add_explicit(&h->refs, 1u, memory_order_relaxed);
}

static void pw_stream_release(PwStreamHandle* h) {
  if (h == NULL) return;
  if (atomic_fetch_sub_explicit(&h->refs, 1u, memory_order_acq_rel) == 1u) {
    if (h->session != NULL) nv_cam_linux_session_release(h->session);
    nv_cam_linux_frame_pool_release(h->yuyv_pool);
    for (uint32_t i = 0u; i < NV_PW_MAX_INFLIGHT_LEASES; ++i) {
      pthread_mutex_destroy(&h->leases[i].map_lock);
    }
    pthread_cond_destroy(&h->invoker_cond);
    pthread_mutex_destroy(&h->ret_lock);
    free(h);
  }
}

static void pw_backend_retain_stream(void* handle) { pw_stream_retain((PwStreamHandle*)handle); }
static void pw_backend_release_stream(void* handle) { pw_stream_release((PwStreamHandle*)handle); }

static void pw_drain_return_queue_on_loop(PwStreamHandle* h) {
  struct pw_buffer* batch[NV_PW_RET_QUEUE_CAP];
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

/* ---------------- Atomic-refcounted Inline PipeWire Buffer Lease ---------------- */

static void pw_invoker_end(PwStreamHandle* h) {
  pthread_mutex_lock(&h->ret_lock);
  if (h->active_invokers > 0u) h->active_invokers -= 1u;
  if (h->active_invokers == 0u) pthread_cond_broadcast(&h->invoker_cond);
  pthread_mutex_unlock(&h->ret_lock);
}

static void pw_lease_abort_slot(PwStreamHandle* h, PwFrameLease* lease) {
  pthread_mutex_lock(&h->ret_lock);
  lease->in_use = false;
  if (h->in_flight_leases > 0u) h->in_flight_leases -= 1u;
  pthread_mutex_unlock(&h->ret_lock);
}

static PwFrameLease* pw_lease_acquire_slot_locked(PwStreamHandle* h, uint64_t* out_gen) {
  if (h->in_flight_leases >= NV_PW_MAX_INFLIGHT_LEASES) return NULL;
  for (uint32_t i = 0u; i < NV_PW_MAX_INFLIGHT_LEASES; ++i) {
    if (!h->leases[i].in_use) {
      h->leases[i].in_use = true;
      h->in_flight_leases += 1u;
      *out_gen = h->buf_gen;
      return &h->leases[i];
    }
  }
  return NULL;
}

static void pw_lease_retain(void* ctx) {
  if (ctx != NULL) {
    atomic_fetch_add_explicit(&((PwFrameLease*)ctx)->refcount, 1u, memory_order_relaxed);
  }
}

static void pw_lease_release(void* ctx) {
  if (ctx == NULL) return;
  PwFrameLease* l = (PwFrameLease*)ctx;
  if (atomic_fetch_sub_explicit(&l->refcount, 1u, memory_order_acq_rel) == 1u) {
    if (l->is_dmabuf) {
      if (l->mapped_ptr != NULL && l->mapped_ptr != MAP_FAILED) {
        if (l->mapped_synced && l->fd >= 0) {
          (void)dmabuf_sync_ioctl(l->fd, DMA_BUF_SYNC_END | DMA_BUF_SYNC_READ);
        }
        munmap(l->mapped_ptr, l->map_size);
      }
      if (l->fd >= 0) close(l->fd);
    }
    PwStreamHandle* h = l->stream;
    struct pw_buffer* pw_buf = l->pw_buf;
    const uint64_t buf_gen = l->buf_gen;
    l->mapped_ptr = NULL; l->cpu_ptr = NULL; l->cpu_len = 0u;
    l->mapped_synced = false; l->cpu_mapped_now = false;
    l->fd = -1; l->pw_buf = NULL; l->stream = NULL;

    if (h != NULL) {
      bool on_loop = false;
      bool invoke_needed = false;
      struct pw_buffer* ret_buf = NULL;
      pthread_mutex_lock(&h->ret_lock);
      l->in_use = false;
      if (h->in_flight_leases > 0u) h->in_flight_leases -= 1u;
      if (h->stream_alive && pw_buf != NULL && buf_gen == h->buf_gen) {
        on_loop = (h->loop != NULL) && pw_thread_loop_in_thread(h->loop);
        if (on_loop) {
          h->active_invokers += 1u;
          ret_buf = pw_buf;
        } else if (h->ret_count < NV_PW_RET_QUEUE_CAP) {
          h->active_invokers += 1u;
          h->ret_queue[h->ret_count++] = pw_buf;
          invoke_needed = true;
        }
      }
      pthread_mutex_unlock(&h->ret_lock);

      /* Re-queue / invoke strictly OUTSIDE `h->ret_lock` to avoid loop-thread self-deadlock. */
      if (ret_buf != NULL) {
        pw_stream_queue_buffer(h->stream, ret_buf);
      } else if (invoke_needed) {
        (void)pw_loop_invoke(
            pw_thread_loop_get_loop(h->loop), &on_pw_return_buffers, 0u, NULL, 0u, false, h);
      }
      if (ret_buf != NULL || invoke_needed) pw_invoker_end(h);
      pw_stream_release(h);
    }
  }
}

static bool pw_lease_map_cpu(
    void* ctx, NvMappedPlane* out_planes, uint32_t max_planes, uint32_t* out_plane_count) {
  if (ctx == NULL || out_planes == NULL || out_plane_count == NULL) return false;
  PwFrameLease* l = (PwFrameLease*)ctx;
  pthread_mutex_lock(&l->map_lock);
  if (!l->is_dmabuf) {
    PwStreamHandle* h = l->stream;
    if (h == NULL || l->cpu_ptr == NULL || l->cpu_mapped_now) {
      pthread_mutex_unlock(&l->map_lock);
      return false;
    }
    pthread_mutex_lock(&h->ret_lock);
    const bool valid = h->stream_alive && l->buf_gen == h->buf_gen;
    if (valid) h->active_invokers += 1u;
    pthread_mutex_unlock(&h->ret_lock);
    if (!valid) {
      pthread_mutex_unlock(&l->map_lock);
      return false;
    }
    const bool ok = nv_cam_linux_cpu_frame_map_planes(
        l->cpu_ptr, l->cpu_len, l->height, l->strides[0], l->pixel_format, l->plane_count,
        out_planes, max_planes, out_plane_count);
    if (!ok) {
      pw_invoker_end(h);
    } else {
      l->cpu_mapped_now = true;
    }
    pthread_mutex_unlock(&l->map_lock);
    return ok;
  }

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
        (l->pixel_format == NV_FRAME_PIXEL_FORMAT_BGRA8 ||
         l->pixel_format == NV_FRAME_PIXEL_FORMAT_RGBA8)
            ? 4u
            : (l->pixel_format == NV_FRAME_PIXEL_FORMAT_P010 ? (i == 0u ? 2u : 4u)
                                                              : (i == 0u ? 1u : 2u));
    out_planes[i] = (NvMappedPlane){base + l->offsets[i], plen, l->strides[i], ps, 0u};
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

static void pw_lease_unmap_cpu(void* ctx) {
  if (ctx == NULL) return;
  PwFrameLease* l = (PwFrameLease*)ctx;
  pthread_mutex_lock(&l->map_lock);
  if (!l->is_dmabuf) {
    if (l->cpu_mapped_now) {
      l->cpu_mapped_now = false;
      if (l->stream != NULL) pw_invoker_end(l->stream);
    }
    pthread_mutex_unlock(&l->map_lock);
    return;
  }
  if (l->mapped_synced && l->fd >= 0) {
    (void)dmabuf_sync_ioctl(l->fd, DMA_BUF_SYNC_END | DMA_BUF_SYNC_READ);
    l->mapped_synced = false;
  }
  pthread_mutex_unlock(&l->map_lock);
}

/* ---------------- PipeWire `pw_stream` Capture ---------------- */

static void on_pw_param_changed(void* userdata, uint32_t id, const struct spa_pod* param) {
  PwStreamHandle* h = (PwStreamHandle*)userdata;
  if (h == NULL || param == NULL || id != SPA_PARAM_Format) return;
  struct spa_video_info_raw info;
  memset(&info, 0, sizeof(info));
  if (spa_format_video_raw_parse(param, &info) < 0) return;

  NvCamLinuxFourccInfo fi;
  if (!nv_cam_linux_spa_format_info(
          nv_cam_linux_pw_spa_format_to_portable((uint32_t)info.format), &fi)) {
    return;
  }
  h->video_info = info;
  h->fmt_info = fi;
  h->drm_modifier = (info.flags & SPA_VIDEO_FLAG_MODIFIER) != 0u
                        ? info.modifier : NV_CAM_LINUX_DRM_MOD_LINEAR;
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
    const uint64_t ts_ns = nv_cam_linux_monotonic_ns();
    const uint64_t seq = nv_cam_linux_core_next_frame_seq(h->core);
    const bool single_fd_ok =
        (h->fmt_info.plane_count == 1u || b->buffer->n_datas < 2u ||
         b->buffer->datas[1].fd == d0->fd || b->buffer->datas[1].fd < 0);

    if (d0->type == SPA_DATA_DmaBuf && d0->fd >= 0 && h->fmt_info.supports_dmabuf && single_fd_ok) {
      uint64_t lease_gen = 0u;
      pthread_mutex_lock(&h->ret_lock);
      PwFrameLease* lease = pw_lease_acquire_slot_locked(h, &lease_gen);
      pthread_mutex_unlock(&h->ret_lock);

      if (lease != NULL) {
        const int owned_fd = fcntl((int)d0->fd, F_DUPFD_CLOEXEC, 0);
        if (owned_fd >= 0) {
          NvCamLinuxDmabufDesc desc;
          memset(&desc, 0, sizeof(desc));
          desc.fd = owned_fd; desc.width = w; desc.height = hgt;
          desc.pixel_format = h->fmt_info.frame_pixel_format;
          desc.color_space = (uint8_t)NV_FRAME_COLOR_SPACE_REC709;
          desc.transfer = (uint8_t)NV_FRAME_TRANSFER_SRGB;
          desc.color_range = (uint8_t)NV_FRAME_COLOR_RANGE_VIDEO;
          desc.drm_modifier = h->drm_modifier;
          desc.plane_count = h->fmt_info.plane_count;
          desc.cpu_mappable = true;
          desc.offsets[0] = d0->chunk != NULL ? d0->chunk->offset : 0u;
          desc.strides[0] = d0->chunk != NULL && d0->chunk->stride > 0
                                ? (uint32_t)d0->chunk->stride
                                : nv_cam_linux_min_plane_stride(desc.pixel_format, 0u, w);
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
          NvVideoFrame frame;
          if (nv_cam_linux_populate_dmabuf_frame(
                  &desc, h->session->session_id, ts_ns, seq, lease,
                  &pw_lease_retain, &pw_lease_release,
                  &pw_lease_map_cpu, &pw_lease_unmap_cpu, &frame)) {
            atomic_store_explicit(&lease->refcount, 1u, memory_order_release);
            pw_stream_retain(h);
            lease->stream = h; lease->pw_buf = b; lease->buf_gen = lease_gen;
            lease->is_dmabuf = true; lease->fd = owned_fd; lease->map_size = d0->maxsize;
            lease->mapped_ptr = NULL; lease->mapped_synced = false;
            lease->width = w; lease->height = hgt;
            lease->pixel_format = desc.pixel_format; lease->plane_count = desc.plane_count;
            lease->offsets[0] = desc.offsets[0]; lease->offsets[1] = desc.offsets[1];
            lease->strides[0] = desc.strides[0]; lease->strides[1] = desc.strides[1];
            leased = true;
            nv_cam_linux_session_update_latest_video_frame(h->session, &frame, (int64_t)ts_ns);
            nv_cam_linux_core_emit_frame(h->core, h->session->session_id, &frame);
          } else {
            close(owned_fd);
          }
        }
        if (!leased) pw_lease_abort_slot(h, lease);
      }
    } else if (d0->data != NULL && d0->chunk != NULL && d0->chunk->size > 0u &&
               (uint64_t)d0->chunk->offset + (uint64_t)d0->chunk->size <= (uint64_t)d0->maxsize) {
      const uint8_t* ptr = (const uint8_t*)d0->data + d0->chunk->offset;
      const size_t len = (size_t)d0->chunk->size;
      const uint32_t raw_stride =
          d0->chunk->stride > 0
              ? (uint32_t)d0->chunk->stride
              : (h->fmt_info.is_yuyv ? w * 2u
                                     : nv_cam_linux_min_plane_stride(
                                           h->fmt_info.frame_pixel_format, 0u, w));
      if (!h->fmt_info.is_yuyv) {
        /* Zero-copy `MemFd`/`MemPtr` lease via inline `PwFrameLease` (0 calloc, 0 malloc, 0 memcpy). */
        uint64_t lease_gen = 0u;
        pthread_mutex_lock(&h->ret_lock);
        PwFrameLease* lease = pw_lease_acquire_slot_locked(h, &lease_gen);
        pthread_mutex_unlock(&h->ret_lock);
        if (lease != NULL) {
          const bool is_yuv = (h->fmt_info.frame_pixel_format == NV_FRAME_PIXEL_FORMAT_NV12 ||
                               h->fmt_info.frame_pixel_format == NV_FRAME_PIXEL_FORMAT_P010 ||
                               h->fmt_info.frame_pixel_format == NV_FRAME_PIXEL_FORMAT_YUV420_888);
          NvVideoFrame frame;
          if (nv_cam_linux_leased_cpu_frame_init(
                  h->session->session_id, w, hgt, h->fmt_info.frame_pixel_format,
                  (uint8_t)(is_yuv ? NV_FRAME_COLOR_SPACE_REC709 : NV_FRAME_COLOR_SPACE_SRGB),
                  (uint8_t)NV_FRAME_TRANSFER_SRGB,
                  (uint8_t)(is_yuv ? NV_FRAME_COLOR_RANGE_VIDEO : NV_FRAME_COLOR_RANGE_FULL),
                  0u, false, ts_ns, seq, raw_stride, lease,
                  &pw_lease_retain, &pw_lease_release,
                  &pw_lease_map_cpu, &pw_lease_unmap_cpu, &frame)) {
            atomic_store_explicit(&lease->refcount, 1u, memory_order_release);
            pw_stream_retain(h);
            lease->stream = h; lease->pw_buf = b; lease->buf_gen = lease_gen;
            lease->is_dmabuf = false; lease->fd = -1;
            lease->cpu_ptr = ptr; lease->cpu_len = len; lease->cpu_mapped_now = false;
            lease->width = w; lease->height = hgt;
            lease->pixel_format = h->fmt_info.frame_pixel_format;
            lease->plane_count = frame.plane_count;
            lease->strides[0] = frame.planes[0].stride_bytes;
            leased = true;
            nv_cam_linux_session_update_latest_video_frame(h->session, &frame, (int64_t)ts_ns);
            nv_cam_linux_core_emit_frame(h->core, h->session->session_id, &frame);
          }
          if (!leased) pw_lease_abort_slot(h, lease);
        }
      } else {
        /* YUY2 -> RGBA8 directly into reusable 4-slot pool (0 steady-state malloc, 0 extra copy). */
        if (h->yuyv_pool == NULL) h->yuyv_pool = nv_cam_linux_frame_pool_create();
        const size_t rgba_len = (size_t)w * (size_t)hgt * 4u;
        NvCamLinuxPoolSlot* pslot = NULL;
        uint8_t* dst = NULL;
        if (h->yuyv_pool != NULL &&
            nv_cam_linux_frame_pool_acquire(h->yuyv_pool, rgba_len, &pslot, &dst)) {
          if (nv_cam_linux_convert_yuyv_to_rgba(ptr, len, w, hgt, raw_stride, dst, rgba_len)) {
            NvVideoFrame frame;
            if (nv_cam_linux_frame_pool_commit(
                    pslot, h->session->session_id, w, hgt, h->fmt_info.frame_pixel_format,
                    (uint8_t)NV_FRAME_COLOR_SPACE_SRGB, (uint8_t)NV_FRAME_TRANSFER_SRGB,
                    (uint8_t)NV_FRAME_COLOR_RANGE_FULL, 0u, false, ts_ns, seq,
                    rgba_len, w * 4u, &frame)) {
              nv_cam_linux_session_update_latest_video_frame(h->session, &frame, (int64_t)ts_ns);
              nv_cam_linux_core_emit_frame(h->core, h->session->session_id, &frame);
            }
          } else {
            nv_cam_linux_frame_pool_abort(pslot);
          }
        }
      }
    }
  }
  if (!leased) pw_stream_queue_buffer(h->stream, b);
}

static void on_pw_remove_buffer(void* userdata, struct pw_buffer* b) {
  PwStreamHandle* h = (PwStreamHandle*)userdata;
  if (h == NULL) return;
  pthread_mutex_lock(&h->ret_lock);
  h->buf_gen += 1u;
  size_t dst = 0u;
  for (size_t i = 0u; i < h->ret_count; ++i) {
    if (h->ret_queue[i] != b) h->ret_queue[dst++] = h->ret_queue[i];
  }
  h->ret_count = dst;
  pthread_mutex_unlock(&h->ret_lock);
}

static const struct pw_stream_events kPwStreamEvents = {
    PW_VERSION_STREAM_EVENTS,
    .param_changed = &on_pw_param_changed,
    .remove_buffer = &on_pw_remove_buffer,
    .process = &on_pw_process,
};

static int32_t pw_backend_open_stream(
    NvCameraLinuxCore* core, NvCamLinuxSession* session, bool use_portal,
    const NvCamLinuxDeviceInfo* device, const NvCamLinuxFormatCandidate* format,
    float target_fps, bool start_active, void** out_handle) {
  if (core == NULL || session == NULL || device == NULL || format == NULL || out_handle == NULL) {
    return NV_MOD_INVALID_ARG;
  }
  nv_cam_linux_pw_init_once();
  PwStreamHandle* h = (PwStreamHandle*)calloc(1u, sizeof(*h));
  if (h == NULL) return NV_MOD_INTERNAL_ERROR;
  atomic_init(&h->refs, 1u);
  pthread_mutex_init(&h->ret_lock, NULL);
  pthread_cond_init(&h->invoker_cond, NULL);
  for (uint32_t i = 0u; i < NV_PW_MAX_INFLIGHT_LEASES; ++i) {
    atomic_init(&h->leases[i].refcount, 0u);
    pthread_mutex_init(&h->leases[i].map_lock, NULL);
    h->leases[i].fd = -1;
  }
  h->core = core;
  nv_cam_linux_session_retain(session);
  h->session = session;
  h->stream_alive = true;

  bool loop_started = false;
  bool loop_locked = false;
  bool listener_added = false;
  h->loop = pw_thread_loop_new("nv-cam-pw-stream", NULL);
  if (h->loop == NULL) goto fail;
  h->ctx = pw_context_new(pw_thread_loop_get_loop(h->loop), NULL, 0);
  if (h->ctx == NULL || pw_thread_loop_start(h->loop) != 0) goto fail;
  loop_started = true;

  pw_thread_loop_lock(h->loop);
  loop_locked = true;
  h->pw_core = (struct pw_core*)nv_cam_linux_pw_connect_core(h->ctx, use_portal);
  if (h->pw_core == NULL) goto fail;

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
  h->stream = pw_stream_new(h->pw_core, "nv-camera-stream", props);
  if (h->stream == NULL) goto fail;
  pw_stream_add_listener(h->stream, &h->stream_hook, &kPwStreamEvents, h);
  listener_added = true;

  uint8_t pod0_buf[1024], pod1_buf[1024];
  struct spa_pod_builder b0 = SPA_POD_BUILDER_INIT(pod0_buf, sizeof(pod0_buf));
  struct spa_pod_builder b1 = SPA_POD_BUILDER_INIT(pod1_buf, sizeof(pod1_buf));
  const struct spa_pod* params[2] = {
      (const struct spa_pod*)nv_cam_linux_pw_build_format_pod(&b0, format, target_fps, true),
      (const struct spa_pod*)nv_cam_linux_pw_build_format_pod(&b1, format, target_fps, false),
  };

  unsigned flags = (unsigned)PW_STREAM_FLAG_AUTOCONNECT | (unsigned)PW_STREAM_FLAG_MAP_BUFFERS;
  if (!start_active) flags |= (unsigned)PW_STREAM_FLAG_INACTIVE;
  const int rc = pw_stream_connect(
      h->stream, PW_DIRECTION_INPUT, PW_ID_ANY, (enum pw_stream_flags)flags, params, 2u);
  pw_thread_loop_unlock(h->loop);
  loop_locked = false;
  if (rc < 0) goto fail;
  *out_handle = h;
  return NV_MOD_OK;

fail:
  if (loop_locked) pw_thread_loop_unlock(h->loop);
  if (loop_started) pw_thread_loop_stop(h->loop);
  if (listener_added) spa_hook_remove(&h->stream_hook);
  if (h->stream != NULL) pw_stream_destroy(h->stream);
  if (h->pw_core != NULL) (void)pw_core_disconnect(h->pw_core);
  if (h->ctx != NULL) pw_context_destroy(h->ctx);
  if (h->loop != NULL) pw_thread_loop_destroy(h->loop);
  pw_stream_release(h);
  return NV_MOD_IO_ERROR;
}

static int32_t pw_backend_set_active(void* handle, bool active) {
  PwStreamHandle* h = (PwStreamHandle*)handle;
  if (h == NULL) return NV_MOD_INVALID_ARG;
  pthread_mutex_lock(&h->ret_lock);
  if (!h->stream_alive || h->stream == NULL || h->loop == NULL) {
    pthread_mutex_unlock(&h->ret_lock);
    return NV_MOD_NOT_FOUND;
  }
  h->active_invokers += 1u;
  pthread_mutex_unlock(&h->ret_lock);

  pw_thread_loop_lock(h->loop);
  const int rc = pw_stream_set_active(h->stream, active);
  pw_thread_loop_unlock(h->loop);
  pw_invoker_end(h);
  return rc == 0 ? NV_MOD_OK : NV_MOD_IO_ERROR;
}

static void pw_backend_close_stream(void* handle) {
  PwStreamHandle* h = (PwStreamHandle*)handle;
  if (h == NULL) return;
  pthread_mutex_lock(&h->ret_lock);
  h->stream_alive = false;
  h->buf_gen += 1u;
  h->ret_count = 0u;
  while (h->active_invokers > 0u) pthread_cond_wait(&h->invoker_cond, &h->ret_lock);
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

static const NvCamLinuxBackendVtable kPipeWireBackend = {
    .name = "pipewire", .is_available = &nv_cam_linux_pw_is_available,
    .list_devices = &nv_cam_linux_pw_list_devices, .list_formats = &nv_cam_linux_pw_list_formats,
    .open_stream = &pw_backend_open_stream, .retain_stream = &pw_backend_retain_stream,
    .release_stream = &pw_backend_release_stream, .set_active = &pw_backend_set_active,
    .close_stream = &pw_backend_close_stream,
};

const NvCamLinuxBackendVtable* nv_cam_linux_pw_backend(void) { return &kPipeWireBackend; }

#else
const NvCamLinuxBackendVtable* nv_cam_linux_pw_backend(void) { return NULL; }
#endif /* __linux__ && NV_CAMERA_LINUX_HAS_PIPEWIRE */
