/* Optional PipeWire (`libpipewire-0.3`) camera discovery & zero-copy `SPA_DATA_DmaBuf` capture
 * backend (`NVE_CAMERA_LINUX_HAS_PIPEWIRE`), with `SPA_DATA_MemFd` / `SPA_DATA_MemPtr` CPU
 * fallback and clean runtime fallback to V4L2 whenever PipeWire is absent or unreachable. */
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

static pthread_once_t g_pw_init_once = PTHREAD_ONCE_INIT;
static void pw_init_once_fn(void) { pw_init(NULL, NULL); }

/* ---------------- Atomic-refcounted DMA-BUF lease ---------------- */

typedef struct PwDmabufLease {
  atomic_uint refcount;
  int fd;
  size_t map_size;
  void* mapped_ptr;
  uint32_t width;
  uint32_t height;
  uint8_t pixel_format;
  uint8_t plane_count;
  uint32_t offsets[2];
  uint32_t strides[2];
} PwDmabufLease;

static void dmabuf_lease_retain(void* ctx) {
  if (ctx == NULL) return;
  PwDmabufLease* l = (PwDmabufLease*)ctx;
  atomic_fetch_add_explicit(&l->refcount, 1u, memory_order_relaxed);
}

static void dmabuf_lease_release(void* ctx) {
  if (ctx == NULL) return;
  PwDmabufLease* l = (PwDmabufLease*)ctx;
  if (atomic_fetch_sub_explicit(&l->refcount, 1u, memory_order_acq_rel) == 1u) {
    if (l->mapped_ptr != NULL && l->mapped_ptr != MAP_FAILED) {
      munmap(l->mapped_ptr, l->map_size);
    }
    if (l->fd >= 0) close(l->fd);
    free(l);
  }
}

static bool dmabuf_lease_map_cpu(
    void* ctx, NveMappedPlane* out_planes, uint32_t max_planes, uint32_t* out_plane_count) {
  if (ctx == NULL || out_planes == NULL || out_plane_count == NULL) return false;
  PwDmabufLease* l = (PwDmabufLease*)ctx;
  if (l->fd < 0 || l->map_size == 0u || l->plane_count == 0u || l->plane_count > max_planes) {
    return false;
  }
  if (l->mapped_ptr == NULL) {
    void* p = mmap(NULL, l->map_size, PROT_READ, MAP_SHARED, l->fd, 0);
    if (p == MAP_FAILED) return false;
    l->mapped_ptr = p;
  }
  struct dma_buf_sync sync_start = {DMA_BUF_SYNC_START | DMA_BUF_SYNC_READ};
  (void)ioctl(l->fd, DMA_BUF_IOCTL_SYNC, &sync_start);

  const uint8_t* base = (const uint8_t*)l->mapped_ptr;
  for (uint8_t i = 0u; i < l->plane_count; ++i) {
    const uint32_t rows = (i == 0u) ? l->height : (l->height + 1u) / 2u;
    const size_t plen = (size_t)l->strides[i] * (size_t)rows;
    if ((size_t)l->offsets[i] + plen > l->map_size) return false;
    const uint16_t ps =
        (l->pixel_format == NVE_FRAME_PIXEL_FORMAT_BGRA8 ||
         l->pixel_format == NVE_FRAME_PIXEL_FORMAT_RGBA8)
            ? 4u
            : (l->pixel_format == NVE_FRAME_PIXEL_FORMAT_P010 ? (i == 0u ? 2u : 4u)
                                                              : (i == 0u ? 1u : 2u));
    out_planes[i] = (NveMappedPlane){base + l->offsets[i], plen, l->strides[i], ps, 0u};
  }
  *out_plane_count = l->plane_count;
  return true;
}

static void dmabuf_lease_unmap_cpu(void* ctx) {
  if (ctx == NULL) return;
  PwDmabufLease* l = (PwDmabufLease*)ctx;
  if (l->fd >= 0) {
    struct dma_buf_sync sync_end = {DMA_BUF_SYNC_END | DMA_BUF_SYNC_READ};
    (void)ioctl(l->fd, DMA_BUF_IOCTL_SYNC, &sync_end);
  }
}

/* ---------------- PipeWire context connection & discovery ---------------- */

static struct pw_core* pw_connect_helper(struct pw_context* ctx, int portal_pw_fd) {
  if (portal_pw_fd >= 0) {
    const int dup_fd = fcntl(portal_pw_fd, F_DUPFD_CLOEXEC, 0);
    if (dup_fd >= 0) {
      struct pw_core* core = pw_context_connect_fd(ctx, dup_fd, NULL, 0);
      if (core != NULL) return core;
      close(dup_fd);
    }
  }
  return pw_context_connect(ctx, NULL, 0);
}

typedef struct PwDiscoveryState {
  struct pw_thread_loop* loop;
  NveCamLinuxDeviceList* out_list;
  int pending_sync;
  bool done;
} PwDiscoveryState;

static void on_discovery_global(
    void* data, uint32_t id, uint32_t permissions, const char* type, uint32_t version,
    const struct spa_dict* props) {
  (void)permissions;
  (void)version;
  PwDiscoveryState* st = (PwDiscoveryState*)data;
  if (st == NULL || st->out_list == NULL || type == NULL || props == NULL) return;
  if (strcmp(type, PW_TYPE_INTERFACE_Node) != 0) return;
  const char* mclass = spa_dict_lookup(props, PW_KEY_MEDIA_CLASS);
  if (mclass == NULL || strncmp(mclass, "Video/Source", 12u) != 0) return;
  if (st->out_list->count >= NVE_CAM_LINUX_MAX_DEVICES) return;

  NveCamLinuxDeviceInfo* d = &st->out_list->items[st->out_list->count++];
  memset(d, 0, sizeof(*d));
  d->pw_node_id = id;
  (void)snprintf(d->id, sizeof(d->id), "pw:%u", id);
  const char* desc = spa_dict_lookup(props, PW_KEY_NODE_DESCRIPTION);
  const char* nick = spa_dict_lookup(props, PW_KEY_NODE_NICK);
  const char* name = desc != NULL ? desc : (nick != NULL ? nick : "PipeWire Camera");
  (void)snprintf(d->name, sizeof(d->name), "%s", name);
  const char* v4l2_path = spa_dict_lookup(props, "api.v4l2.path");
  if (v4l2_path != NULL) {
    (void)snprintf(d->dev_path, sizeof(d->dev_path), "%s", v4l2_path);
  }
  const char* role = spa_dict_lookup(props, PW_KEY_DEVICE_BUS);
  d->position = (role != NULL && strcmp(role, "usb") == 0)
                    ? NVE_HYBRID_CAMERA_POSITION_EXTERNAL
                    : NVE_HYBRID_CAMERA_POSITION_FRONT;
  d->lens_kind = d->position == NVE_HYBRID_CAMERA_POSITION_EXTERNAL
                     ? NVE_HYBRID_CAMERA_LENS_KIND_EXTERNAL
                     : NVE_HYBRID_CAMERA_LENS_KIND_WIDE;
  d->min_zoom = 1.0f;
  d->max_zoom = 1.0f;
  d->neutral_zoom = 1.0f;
}

static void on_discovery_done(void* data, uint32_t id, int seq) {
  PwDiscoveryState* st = (PwDiscoveryState*)data;
  if (st != NULL && id == PW_ID_CORE && seq == st->pending_sync) {
    st->done = true;
    pw_thread_loop_signal(st->loop, false);
  }
}

static const struct pw_registry_events kDiscoveryRegistryEvents = {
    PW_VERSION_REGISTRY_EVENTS,
    .global = &on_discovery_global,
};

static const struct pw_core_events kDiscoveryCoreEvents = {
    PW_VERSION_CORE_EVENTS,
    .done = &on_discovery_done,
};

static bool pw_backend_is_available(int portal_pw_fd) {
  pthread_once(&g_pw_init_once, &pw_init_once_fn);
  struct pw_main_loop* loop = pw_main_loop_new(NULL);
  if (loop == NULL) return false;
  struct pw_context* ctx = pw_context_new(pw_main_loop_get_loop(loop), NULL, 0);
  if (ctx == NULL) {
    pw_main_loop_destroy(loop);
    return false;
  }
  struct pw_core* core = pw_connect_helper(ctx, portal_pw_fd);
  const bool ok = (core != NULL);
  if (core != NULL) (void)pw_core_disconnect(core);
  pw_context_destroy(ctx);
  pw_main_loop_destroy(loop);
  return ok;
}

static int32_t pw_backend_list_devices(int portal_pw_fd, NveCamLinuxDeviceList* out_list) {
  if (out_list == NULL) return NVE_MOD_INVALID_ARG;
  out_list->count = 0u;
  pthread_once(&g_pw_init_once, &pw_init_once_fn);

  struct pw_thread_loop* loop = pw_thread_loop_new("nve-cam-pw-disc", NULL);
  if (loop == NULL) return NVE_MOD_IO_ERROR;
  struct pw_context* ctx = pw_context_new(pw_thread_loop_get_loop(loop), NULL, 0);
  if (ctx == NULL) {
    pw_thread_loop_destroy(loop);
    return NVE_MOD_IO_ERROR;
  }
  if (pw_thread_loop_start(loop) != 0) {
    pw_context_destroy(ctx);
    pw_thread_loop_destroy(loop);
    return NVE_MOD_IO_ERROR;
  }

  pw_thread_loop_lock(loop);
  struct pw_core* core = pw_connect_helper(ctx, portal_pw_fd);
  if (core != NULL) {
    PwDiscoveryState st = {loop, out_list, 0, false};
    struct spa_hook core_hook;
    struct spa_hook reg_hook;
    memset(&core_hook, 0, sizeof(core_hook));
    memset(&reg_hook, 0, sizeof(reg_hook));
    pw_core_add_listener(core, &core_hook, &kDiscoveryCoreEvents, &st);
    struct pw_registry* reg = pw_core_get_registry(core, PW_VERSION_REGISTRY, 0);
    if (reg != NULL) {
      pw_registry_add_listener(reg, &reg_hook, &kDiscoveryRegistryEvents, &st);
      st.pending_sync = pw_core_sync(core, PW_ID_CORE, 0);
      while (!st.done) {
        if (pw_thread_loop_timed_wait(loop, 2) != 0) break;
      }
      spa_hook_remove(&reg_hook);
      pw_proxy_destroy((struct pw_proxy*)reg);
    }
    spa_hook_remove(&core_hook);
    (void)pw_core_disconnect(core);
  }
  pw_thread_loop_unlock(loop);

  pw_thread_loop_stop(loop);
  pw_context_destroy(ctx);
  pw_thread_loop_destroy(loop);
  return NVE_MOD_OK;
}

static int32_t pw_backend_list_formats(
    int portal_pw_fd, const NveCamLinuxDeviceInfo* device, NveCamLinuxFormatList* out_list) {
  if (device == NULL || out_list == NULL) return NVE_MOD_INVALID_ARG;
  if (device->dev_path[0] != '\0') {
    const NveCamLinuxBackendVtable* v4l2 = nve_cam_linux_v4l2_backend();
    if (v4l2 != NULL && v4l2->list_formats != NULL &&
        v4l2->list_formats(portal_pw_fd, device, out_list) == NVE_MOD_OK &&
        out_list->count > 0u) {
      return NVE_MOD_OK;
    }
  }
  /* Standard negotiated PipeWire Video/Source formats when V4L2 syspath is sandbox-hidden. */
  static const uint32_t kRes[3][2] = {{1920u, 1080u}, {1280u, 720u}, {640u, 480u}};
  static const uint32_t kFmts[3] = {
      NVE_CAM_SPA_VIDEO_FORMAT_NV12,
      NVE_CAM_SPA_VIDEO_FORMAT_BGRA,
      NVE_CAM_SPA_VIDEO_FORMAT_RGBA,
  };
  out_list->count = 0u;
  uint32_t fid = 1u;
  for (size_t r = 0u; r < 3u; ++r) {
    for (size_t f = 0u; f < 3u && out_list->count < NVE_CAM_LINUX_MAX_FORMATS; ++f) {
      NveCamLinuxFourccInfo fi;
      if (!nve_cam_linux_spa_format_info(kFmts[f], &fi)) continue;
      NveCamLinuxFormatCandidate* c = &out_list->items[out_list->count++];
      memset(c, 0, sizeof(*c));
      c->format_id = fid++;
      c->native_code = kFmts[f];
      c->width = kRes[r][0];
      c->height = kRes[r][1];
      c->min_fps = 15.0f;
      c->max_fps = 60.0f;
      c->pixel_format = fi.hybrid_format;
      c->zero_copy_tier = fi.zero_copy_tier;
      c->supports_hdr = fi.is_hdr;
    }
  }
  return NVE_MOD_OK;
}

/* ---------------- PipeWire `pw_stream` Capture ---------------- */

typedef struct PwStreamHandle {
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
} PwStreamHandle;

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
  h->drm_modifier = info.modifier != 0u ? info.modifier : NVE_CAM_LINUX_DRM_MOD_LINEAR;
  h->has_format = true;

  uint8_t buf[512];
  struct spa_pod_builder b = SPA_POD_BUILDER_INIT(buf, sizeof(buf));
  const struct spa_pod* params[1];
  const int data_types =
      (1 << SPA_DATA_DmaBuf) | (1 << SPA_DATA_MemFd) | (1 << SPA_DATA_MemPtr);
  params[0] = (const struct spa_pod*)spa_pod_builder_add_object(
      &b, SPA_TYPE_OBJECT_ParamBuffers, SPA_PARAM_Buffers,
      SPA_PARAM_BUFFERS_buffers, SPA_POD_CHOICE_RANGE_Int(4, 2, 8),
      SPA_PARAM_BUFFERS_dataType, SPA_POD_Int(data_types));
  (void)pw_stream_update_params(h->stream, params, 1u);
}

static void on_pw_process(void* userdata) {
  PwStreamHandle* h = (PwStreamHandle*)userdata;
  if (h == NULL || h->stream == NULL) return;
  struct pw_buffer* b = pw_stream_dequeue_buffer(h->stream);
  if (b == NULL) return;

  if (h->has_format && b->buffer != NULL && b->buffer->n_datas > 0u) {
    struct spa_data* d0 = &b->buffer->datas[0];
    const uint32_t w = h->video_info.size.width;
    const uint32_t hgt = h->video_info.size.height;
    const uint64_t ts_ns = nve_cam_linux_monotonic_ns();
    const uint64_t seq = nve_cam_linux_core_next_frame_seq(h->core);

    if (d0->type == SPA_DATA_DmaBuf && d0->fd >= 0 && h->fmt_info.supports_dmabuf) {
      const int owned_fd = fcntl((int)d0->fd, F_DUPFD_CLOEXEC, 0);
      if (owned_fd >= 0) {
        NveCamLinuxDmabufDesc desc;
        memset(&desc, 0, sizeof(desc));
        desc.fd = owned_fd;
        desc.width = w;
        desc.height = hgt;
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
                                  ? (uint32_t)b->buffer->datas[1].chunk->stride
                                  : desc.strides[0];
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
          lease->fd = owned_fd;
          lease->map_size = d0->maxsize;
          lease->width = w;
          lease->height = hgt;
          lease->pixel_format = desc.pixel_format;
          lease->plane_count = desc.plane_count;
          lease->offsets[0] = desc.offsets[0];
          lease->offsets[1] = desc.offsets[1];
          lease->strides[0] = desc.strides[0];
          lease->strides[1] = desc.strides[1];
          if (d0->data != NULL && d0->chunk != NULL && d0->chunk->size > 0u) {
            nve_cam_linux_session_update_latest_frame(
                h->session, w, hgt, desc.pixel_format,
                (const uint8_t*)d0->data + d0->chunk->offset, (size_t)d0->chunk->size,
                desc.strides[0], (int64_t)ts_ns, false, h->fmt_info.is_yuyv);
          }
          nve_cam_linux_core_emit_frame(h->core, h->session->session_id, &frame);
        } else {
          free(lease);
          close(owned_fd);
        }
      }
    } else if (d0->data != NULL && d0->chunk != NULL && d0->chunk->size > 0u) {
      const uint8_t* ptr = (const uint8_t*)d0->data + d0->chunk->offset;
      const size_t len = (size_t)d0->chunk->size;
      const uint32_t stride = d0->chunk->stride > 0
                                  ? (uint32_t)d0->chunk->stride
                                  : nve_cam_linux_min_plane_stride(
                                        h->fmt_info.frame_pixel_format, 0u, w);
      nve_cam_linux_session_update_latest_frame(
          h->session, w, hgt, h->fmt_info.frame_pixel_format, ptr, len, stride,
          (int64_t)ts_ns, false, h->fmt_info.is_yuyv);
      NveVideoFrame frame;
      if (nve_cam_linux_cpu_frame_create(
              h->session->session_id, w, hgt, h->fmt_info.frame_pixel_format,
              (uint8_t)NVE_FRAME_COLOR_SPACE_REC709, (uint8_t)NVE_FRAME_TRANSFER_SRGB,
              (uint8_t)NVE_FRAME_COLOR_RANGE_VIDEO, 0u, false, ts_ns, seq, ptr, len, stride,
              &frame)) {
        nve_cam_linux_core_emit_frame(h->core, h->session->session_id, &frame);
      }
    }
  }
  pw_stream_queue_buffer(h->stream, b);
}

static const struct pw_stream_events kPwStreamEvents = {
    PW_VERSION_STREAM_EVENTS,
    .param_changed = &on_pw_param_changed,
    .process = &on_pw_process,
};

static int32_t pw_backend_open_stream(
    NveCameraLinuxCore* core,
    NveCamLinuxSession* session,
    int portal_pw_fd,
    const NveCamLinuxDeviceInfo* device,
    const NveCamLinuxFormatCandidate* format,
    float target_fps,
    void** out_handle) {
  if (core == NULL || session == NULL || device == NULL || format == NULL || out_handle == NULL) {
    return NVE_MOD_INVALID_ARG;
  }
  pthread_once(&g_pw_init_once, &pw_init_once_fn);
  PwStreamHandle* h = (PwStreamHandle*)calloc(1u, sizeof(*h));
  if (h == NULL) return NVE_MOD_INTERNAL_ERROR;
  h->core = core;
  h->session = session;
  h->loop = pw_thread_loop_new("nve-cam-pw-stream", NULL);
  if (h->loop == NULL) {
    free(h);
    return NVE_MOD_IO_ERROR;
  }
  h->ctx = pw_context_new(pw_thread_loop_get_loop(h->loop), NULL, 0);
  if (h->ctx == NULL || pw_thread_loop_start(h->loop) != 0) {
    if (h->ctx != NULL) pw_context_destroy(h->ctx);
    pw_thread_loop_destroy(h->loop);
    free(h);
    return NVE_MOD_IO_ERROR;
  }

  pw_thread_loop_lock(h->loop);
  h->pw_core = pw_connect_helper(h->ctx, portal_pw_fd);
  if (h->pw_core == NULL) {
    pw_thread_loop_unlock(h->loop);
    pw_thread_loop_stop(h->loop);
    pw_context_destroy(h->ctx);
    pw_thread_loop_destroy(h->loop);
    free(h);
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
      PW_KEY_MEDIA_TYPE, "Video",
      PW_KEY_MEDIA_CATEGORY, "Capture",
      PW_KEY_MEDIA_ROLE, "Camera",
      target_key, target_buf,
      NULL);
  h->stream = pw_stream_new(h->pw_core, "nve-camera-stream", props);
  if (h->stream == NULL) {
    (void)pw_core_disconnect(h->pw_core);
    pw_thread_loop_unlock(h->loop);
    pw_thread_loop_stop(h->loop);
    pw_context_destroy(h->ctx);
    pw_thread_loop_destroy(h->loop);
    free(h);
    return NVE_MOD_IO_ERROR;
  }
  pw_stream_add_listener(h->stream, &h->stream_hook, &kPwStreamEvents, h);

  uint8_t pod_buf[1024];
  struct spa_pod_builder b = SPA_POD_BUILDER_INIT(pod_buf, sizeof(pod_buf));
  struct spa_rectangle def_rect = SPA_RECTANGLE(format->width, format->height);
  struct spa_rectangle min_rect = SPA_RECTANGLE(160u, 120u);
  struct spa_rectangle max_rect = SPA_RECTANGLE(7680u, 4320u);
  const uint32_t fps_num = target_fps >= 1.0f ? (uint32_t)target_fps : 30u;
  struct spa_fraction def_fps = SPA_FRACTION(fps_num, 1u);
  struct spa_fraction min_fps = SPA_FRACTION(1u, 1u);
  struct spa_fraction max_fps = SPA_FRACTION(240u, 1u);
  const struct spa_pod* params[1];
  params[0] = (const struct spa_pod*)spa_pod_builder_add_object(
      &b, SPA_TYPE_OBJECT_Format, SPA_PARAM_EnumFormat,
      SPA_FORMAT_mediaType, SPA_POD_Id(SPA_MEDIA_TYPE_video),
      SPA_FORMAT_mediaSubtype, SPA_POD_Id(SPA_MEDIA_SUBTYPE_raw),
      SPA_FORMAT_VIDEO_format,
      SPA_POD_CHOICE_ENUM_Id(7, SPA_VIDEO_FORMAT_NV12, SPA_VIDEO_FORMAT_NV12,
                             SPA_VIDEO_FORMAT_P010_10LE, SPA_VIDEO_FORMAT_BGRA,
                             SPA_VIDEO_FORMAT_RGBA, SPA_VIDEO_FORMAT_YUY2, SPA_VIDEO_FORMAT_I420),
      SPA_FORMAT_VIDEO_size, SPA_POD_CHOICE_RANGE_Rectangle(&def_rect, &min_rect, &max_rect),
      SPA_FORMAT_VIDEO_framerate, SPA_POD_CHOICE_RANGE_Fraction(&def_fps, &min_fps, &max_fps));

  const int rc = pw_stream_connect(
      h->stream, PW_DIRECTION_INPUT, PW_ID_ANY,
      (enum pw_stream_flags)(PW_STREAM_FLAG_AUTOCONNECT | PW_STREAM_FLAG_MAP_BUFFERS),
      params, 1u);
  pw_thread_loop_unlock(h->loop);
  if (rc < 0) {
    pw_thread_loop_stop(h->loop);
    pw_stream_destroy(h->stream);
    (void)pw_core_disconnect(h->pw_core);
    pw_context_destroy(h->ctx);
    pw_thread_loop_destroy(h->loop);
    free(h);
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
  pw_thread_loop_stop(h->loop);
  if (h->stream != NULL) {
    spa_hook_remove(&h->stream_hook);
    pw_stream_destroy(h->stream);
  }
  if (h->pw_core != NULL) (void)pw_core_disconnect(h->pw_core);
  if (h->ctx != NULL) pw_context_destroy(h->ctx);
  if (h->loop != NULL) pw_thread_loop_destroy(h->loop);
  free(h);
}

static const NveCamLinuxBackendVtable kPipeWireBackend = {
    .name = "pipewire",
    .is_available = &pw_backend_is_available,
    .list_devices = &pw_backend_list_devices,
    .list_formats = &pw_backend_list_formats,
    .open_stream = &pw_backend_open_stream,
    .set_active = &pw_backend_set_active,
    .close_stream = &pw_backend_close_stream,
};

const NveCamLinuxBackendVtable* nve_cam_linux_pw_backend(void) { return &kPipeWireBackend; }

#else

const NveCamLinuxBackendVtable* nve_cam_linux_pw_backend(void) { return NULL; }

#endif /* __linux__ && NVE_CAMERA_LINUX_HAS_PIPEWIRE */
