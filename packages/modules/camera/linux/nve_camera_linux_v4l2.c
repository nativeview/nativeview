/* Kernel V4L2 (`<linux/videodev2.h>`) camera capture backend: `/dev/videoN` discovery filtering
 * `V4L2_CAP_VIDEO_CAPTURE | V4L2_CAP_STREAMING`, `VIDIOC_ENUM_*`, 6-buffer refcounted DMA-BUF
 * ring (`VIDIOC_EXPBUF`) with zero live tearing & drop-newest backpressure, `mmap` + shared
 * YUYV->RGBA CPU fallback, and `poll()` + `eventfd` instant-stop capture loop. */
#define _POSIX_C_SOURCE 200809L

#include "nve_camera_linux_internal.h"

#if defined(__linux__)

#include <errno.h>
#include <fcntl.h>
#include <linux/videodev2.h>
#include <math.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/eventfd.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <unistd.h>

#define v4l2_xioctl nve_cam_linux_v4l2_xioctl

static bool v4l2_is_video_capture_node(const struct v4l2_capability* cap) {
  const uint32_t caps = (cap->capabilities & V4L2_CAP_DEVICE_CAPS) != 0u
                            ? cap->device_caps : cap->capabilities;
  return (caps & V4L2_CAP_VIDEO_CAPTURE) != 0u && (caps & V4L2_CAP_STREAMING) != 0u;
}

static bool v4l2_backend_is_available(bool use_portal) { (void)use_portal; return true; }

static int32_t v4l2_backend_list_devices(bool use_portal, NveCamLinuxDeviceList* out_list) {
  (void)use_portal;
  if (out_list == NULL) return NVE_MOD_INVALID_ARG;
  out_list->count = 0u;

  for (unsigned idx = 0u; idx < 64u && out_list->count < NVE_CAM_LINUX_MAX_DEVICES; ++idx) {
    char path[32];
    (void)snprintf(path, sizeof(path), "/dev/video%u", idx);
    const int fd = open(path, O_RDWR | O_NONBLOCK | O_CLOEXEC);
    if (fd < 0) continue;

    struct v4l2_capability cap;
    memset(&cap, 0, sizeof(cap));
    if (v4l2_xioctl(fd, VIDIOC_QUERYCAP, &cap) == 0 && v4l2_is_video_capture_node(&cap)) {
      NveCamLinuxDeviceInfo* d = &out_list->items[out_list->count++];
      memset(d, 0, sizeof(*d));
      (void)snprintf(d->id, sizeof(d->id), "%s", path);
      (void)snprintf(d->dev_path, sizeof(d->dev_path), "%s", path);
      const size_t card_len = strnlen((const char*)cap.card, sizeof(cap.card));
      (void)snprintf(d->name, sizeof(d->name), "%.*s", (int)card_len, (const char*)cap.card);
      char bus_buf[sizeof(cap.bus_info) + 1u];
      const size_t bus_len = strnlen((const char*)cap.bus_info, sizeof(cap.bus_info));
      memcpy(bus_buf, cap.bus_info, bus_len);
      bus_buf[bus_len] = '\0';
      const bool is_usb = strstr(bus_buf, "usb") != NULL;
      d->position = is_usb ? NVE_HYBRID_CAMERA_POSITION_EXTERNAL : NVE_HYBRID_CAMERA_POSITION_FRONT;
      d->lens_kind = is_usb ? NVE_HYBRID_CAMERA_LENS_KIND_EXTERNAL : NVE_HYBRID_CAMERA_LENS_KIND_WIDE;
      d->min_zoom = 1.0f; d->max_zoom = 1.0f; d->neutral_zoom = 1.0f;
      nve_cam_linux_v4l2_probe_device_controls(fd, d);
    }
    close(fd);
  }
  return NVE_MOD_OK;
}

static void v4l2_query_fps_range(
    int fd, uint32_t pixfmt, uint32_t w, uint32_t h, float* out_min, float* out_max) {
  float min_f = 0.0f, max_f = 0.0f;
  for (uint32_t idx = 0u; idx < 32u; ++idx) {
    struct v4l2_frmivalenum fi;
    memset(&fi, 0, sizeof(fi));
    fi.index = idx; fi.pixel_format = pixfmt; fi.width = w; fi.height = h;
    if (v4l2_xioctl(fd, VIDIOC_ENUM_FRAMEINTERVALS, &fi) != 0) break;
    if (fi.type == V4L2_FRMIVAL_TYPE_DISCRETE && fi.discrete.numerator > 0u) {
      const float fps = (float)fi.discrete.denominator / (float)fi.discrete.numerator;
      if (min_f == 0.0f || fps < min_f) min_f = fps;
      if (fps > max_f) max_f = fps;
    } else if (fi.type == V4L2_FRMIVAL_TYPE_STEPWISE || fi.type == V4L2_FRMIVAL_TYPE_CONTINUOUS) {
      if (fi.stepwise.max.numerator > 0u) min_f = (float)fi.stepwise.max.denominator / (float)fi.stepwise.max.numerator;
      if (fi.stepwise.min.numerator > 0u) max_f = (float)fi.stepwise.min.denominator / (float)fi.stepwise.min.numerator;
      break;
    }
  }
  if (min_f <= 0.0f) min_f = 30.0f;
  *out_min = min_f;
  *out_max = max_f < min_f ? min_f : max_f;
}

static int32_t v4l2_backend_list_formats(
    bool use_portal, const NveCamLinuxDeviceInfo* device, NveCamLinuxFormatList* out_list) {
  (void)use_portal;
  if (device == NULL || out_list == NULL || device->dev_path[0] == '\0') return NVE_MOD_INVALID_ARG;
  out_list->count = 0u;
  const int fd = open(device->dev_path, O_RDWR | O_NONBLOCK | O_CLOEXEC);
  if (fd < 0) return NVE_MOD_NOT_FOUND;

  uint32_t fid = 1u;
  for (uint32_t fidx = 0u; fidx < 64u && out_list->count < NVE_CAM_LINUX_MAX_FORMATS; ++fidx) {
    struct v4l2_fmtdesc fdsc;
    memset(&fdsc, 0, sizeof(fdsc));
    fdsc.index = fidx; fdsc.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
    if (v4l2_xioctl(fd, VIDIOC_ENUM_FMT, &fdsc) != 0) break;
    NveCamLinuxFourccInfo fi;
    if (!nve_cam_linux_v4l2_fourcc_info(fdsc.pixelformat, &fi)) continue;

    for (uint32_t sidx = 0u; sidx < 32u && out_list->count < NVE_CAM_LINUX_MAX_FORMATS; ++sidx) {
      struct v4l2_frmsizeenum fs;
      memset(&fs, 0, sizeof(fs));
      fs.index = sidx; fs.pixel_format = fdsc.pixelformat;
      if (v4l2_xioctl(fd, VIDIOC_ENUM_FRAMESIZES, &fs) != 0) break;
      uint32_t w = 0u, h = 0u;
      if (fs.type == V4L2_FRMSIZE_TYPE_DISCRETE) { w = fs.discrete.width; h = fs.discrete.height; }
      else if (fs.type == V4L2_FRMSIZE_TYPE_STEPWISE || fs.type == V4L2_FRMSIZE_TYPE_CONTINUOUS) {
        w = fs.stepwise.max_width; h = fs.stepwise.max_height;
      }
      if (w == 0u || h == 0u) break;
      float min_fps = 30.0f, max_fps = 30.0f;
      v4l2_query_fps_range(fd, fdsc.pixelformat, w, h, &min_fps, &max_fps);
      out_list->items[out_list->count++] = (NveCamLinuxFormatCandidate){
          fid++, fdsc.pixelformat, w, h, min_fps, max_fps,
          fi.hybrid_format, fi.zero_copy_tier, fi.is_hdr};
      if (fs.type != V4L2_FRMSIZE_TYPE_DISCRETE) break;
    }
  }
  close(fd);
  return NVE_MOD_OK;
}

/* ---------------- Refcounted V4L2 Streaming Ring ---------------- */

enum { NVE_V4L2_BUF_COUNT = 6u };

typedef struct V4l2BufSlot { void* mmap_ptr; size_t mmap_len; int dmabuf_fd; } V4l2BufSlot;

typedef struct V4l2StreamHandle {
  atomic_uint_fast32_t refs;
  NveCameraLinuxCore* core;
  NveCamLinuxSession* session;
  int fd;
  int wake_fd;
  uint32_t width;
  uint32_t height;
  uint32_t bytesperline;
  NveCamLinuxFourccInfo fmt_info;
  V4l2BufSlot bufs[NVE_V4L2_BUF_COUNT];
  uint32_t buf_count;
  uint8_t* rgba_scratch;
  size_t rgba_scratch_cap;
  pthread_mutex_t q_lock;
  uint32_t queued_count;
  bool streaming;
  pthread_t thread;
  bool thread_started;
  atomic_bool running;
  atomic_bool stop_requested;
} V4l2StreamHandle;

typedef struct V4l2DmabufLease {
  atomic_uint refcount;
  V4l2StreamHandle* stream;
  uint32_t buf_index;
  int fd;
} V4l2DmabufLease;

static void v4l2_stream_retain(V4l2StreamHandle* h) {
  if (h != NULL) atomic_fetch_add_explicit(&h->refs, 1u, memory_order_relaxed);
}

static void v4l2_release_device_resources(V4l2StreamHandle* h) {
  for (uint32_t i = 0u; i < h->buf_count; ++i) {
    if (h->bufs[i].dmabuf_fd >= 0) { close(h->bufs[i].dmabuf_fd); h->bufs[i].dmabuf_fd = -1; }
    if (h->bufs[i].mmap_ptr != NULL && h->bufs[i].mmap_ptr != MAP_FAILED) {
      munmap(h->bufs[i].mmap_ptr, h->bufs[i].mmap_len);
      h->bufs[i].mmap_ptr = NULL;
      h->bufs[i].mmap_len = 0u;
    }
  }
  if (h->wake_fd >= 0) { close(h->wake_fd); h->wake_fd = -1; }
  if (h->fd >= 0) { close(h->fd); h->fd = -1; }
  free(h->rgba_scratch);
  h->rgba_scratch = NULL;
  h->rgba_scratch_cap = 0u;
}

static void v4l2_stream_release(V4l2StreamHandle* h) {
  if (h == NULL) return;
  if (atomic_fetch_sub_explicit(&h->refs, 1u, memory_order_acq_rel) == 1u) {
    v4l2_release_device_resources(h);
    if (h->session != NULL) nve_cam_linux_session_release(h->session);
    pthread_mutex_destroy(&h->q_lock);
    free(h);
  }
}

static void v4l2_backend_retain_stream(void* handle) { v4l2_stream_retain((V4l2StreamHandle*)handle); }
static void v4l2_backend_release_stream(void* handle) { v4l2_stream_release((V4l2StreamHandle*)handle); }

static void v4l2_requeue_index_locked(V4l2StreamHandle* h, uint32_t index) {
  struct v4l2_buffer vb;
  memset(&vb, 0, sizeof(vb));
  vb.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
  vb.memory = V4L2_MEMORY_MMAP;
  vb.index = index;
  if (v4l2_xioctl(h->fd, VIDIOC_QBUF, &vb) == 0) {
    h->queued_count += 1u;
  }
}

static void v4l2_dmabuf_retain(void* ctx) {
  if (ctx != NULL) atomic_fetch_add_explicit(&((V4l2DmabufLease*)ctx)->refcount, 1u, memory_order_relaxed);
}

static void v4l2_dmabuf_release(void* ctx) {
  if (ctx == NULL) return;
  V4l2DmabufLease* l = (V4l2DmabufLease*)ctx;
  if (atomic_fetch_sub_explicit(&l->refcount, 1u, memory_order_acq_rel) == 1u) {
    if (l->fd >= 0) close(l->fd);
    V4l2StreamHandle* h = l->stream;
    if (h != NULL) {
      pthread_mutex_lock(&h->q_lock);
      if (h->streaming && !atomic_load_explicit(&h->stop_requested, memory_order_acquire)) {
        v4l2_requeue_index_locked(h, l->buf_index);
      }
      pthread_mutex_unlock(&h->q_lock);
      v4l2_stream_release(h);
    }
    free(l);
  }
}

/* Returns `true` if DMA-BUF lease took ownership of `buf_index` (caller must NOT re-queue). */
static bool v4l2_emit_slot(
    V4l2StreamHandle* h, uint32_t buf_index, const V4l2BufSlot* slot, size_t used, bool can_lease) {
  const uint64_t ts_ns = nve_cam_linux_monotonic_ns();
  const uint64_t seq = nve_cam_linux_core_next_frame_seq(h->core);
  const uint8_t* ptr = (const uint8_t*)slot->mmap_ptr;
  if (ptr != NULL && used > 0u) {
    nve_cam_linux_session_update_latest_frame(
        h->session, h->width, h->height, h->fmt_info.frame_pixel_format, ptr, used,
        h->bytesperline, (int64_t)ts_ns, h->fmt_info.is_mjpeg, h->fmt_info.is_yuyv);
  }
  if (can_lease && slot->dmabuf_fd >= 0 && h->fmt_info.supports_dmabuf) {
    const int dup_fd = fcntl(slot->dmabuf_fd, F_DUPFD_CLOEXEC, 0);
    if (dup_fd >= 0) {
      NveCamLinuxDmabufDesc desc;
      memset(&desc, 0, sizeof(desc));
      desc.fd = dup_fd; desc.width = h->width; desc.height = h->height;
      desc.pixel_format = h->fmt_info.frame_pixel_format;
      desc.color_space = (uint8_t)NVE_FRAME_COLOR_SPACE_REC709;
      desc.transfer = (uint8_t)NVE_FRAME_TRANSFER_SRGB;
      desc.color_range = (uint8_t)NVE_FRAME_COLOR_RANGE_VIDEO;
      desc.drm_modifier = NVE_CAM_LINUX_DRM_MOD_LINEAR;
      desc.plane_count = h->fmt_info.plane_count;
      desc.strides[0] = h->bytesperline;
      if (desc.plane_count == 2u) {
        desc.offsets[1] = h->bytesperline * h->height;
        desc.strides[1] = h->bytesperline;
      }
      V4l2DmabufLease* lease = (V4l2DmabufLease*)calloc(1u, sizeof(*lease));
      NveVideoFrame frame;
      if (lease != NULL && nve_cam_linux_populate_dmabuf_frame(
                               &desc, h->session->session_id, ts_ns, seq, lease,
                               &v4l2_dmabuf_retain, &v4l2_dmabuf_release, NULL, NULL, &frame)) {
        atomic_init(&lease->refcount, 1u);
        v4l2_stream_retain(h);
        lease->stream = h;
        lease->buf_index = buf_index;
        lease->fd = dup_fd;
        nve_cam_linux_core_emit_frame(h->core, h->session->session_id, &frame);
        return true;
      }
      free(lease);
      close(dup_fd);
    }
  }
  if (ptr == NULL || used == 0u || h->fmt_info.is_mjpeg) return false;

  const uint8_t* emit_ptr = ptr;
  size_t emit_len = used;
  uint32_t emit_stride = h->bytesperline;
  if (h->fmt_info.is_yuyv) {
    const size_t rgba_len = (size_t)h->width * (size_t)h->height * 4u;
    if (rgba_len > h->rgba_scratch_cap) {
      uint8_t* next = (uint8_t*)realloc(h->rgba_scratch, rgba_len);
      if (next != NULL) { h->rgba_scratch = next; h->rgba_scratch_cap = rgba_len; }
    }
    if (h->rgba_scratch == NULL || rgba_len > h->rgba_scratch_cap ||
        !nve_cam_linux_convert_yuyv_to_rgba(
            ptr, used, h->width, h->height, h->bytesperline, h->rgba_scratch, rgba_len)) {
      return false;
    }
    emit_ptr = h->rgba_scratch; emit_len = rgba_len; emit_stride = h->width * 4u;
  }
  const bool is_yuv = !h->fmt_info.is_yuyv &&
                      (h->fmt_info.frame_pixel_format == NVE_FRAME_PIXEL_FORMAT_NV12 ||
                       h->fmt_info.frame_pixel_format == NVE_FRAME_PIXEL_FORMAT_P010 ||
                       h->fmt_info.frame_pixel_format == NVE_FRAME_PIXEL_FORMAT_YUV420_888);
  NveVideoFrame frame;
  if (nve_cam_linux_cpu_frame_create(
          h->session->session_id, h->width, h->height, h->fmt_info.frame_pixel_format,
          (uint8_t)(is_yuv ? NVE_FRAME_COLOR_SPACE_REC709 : NVE_FRAME_COLOR_SPACE_SRGB),
          (uint8_t)NVE_FRAME_TRANSFER_SRGB,
          (uint8_t)(is_yuv ? NVE_FRAME_COLOR_RANGE_VIDEO : NVE_FRAME_COLOR_RANGE_FULL),
          0u, false, ts_ns, seq, emit_ptr, emit_len, emit_stride, &frame)) {
    nve_cam_linux_core_emit_frame(h->core, h->session->session_id, &frame);
  }
  return false;
}

static void* v4l2_capture_thread(void* arg) {
  V4l2StreamHandle* h = (V4l2StreamHandle*)arg;
  while (!atomic_load_explicit(&h->stop_requested, memory_order_acquire)) {
    struct pollfd pfds[2] = {
        {.fd = h->fd, .events = POLLIN, .revents = 0},
        {.fd = h->wake_fd, .events = POLLIN, .revents = 0},
    };
    const int pr = poll(pfds, 2u, 200);
    if (pr < 0) { if (errno == EINTR) continue; break; }
    if ((pfds[1].revents & POLLIN) != 0) {
      uint64_t drained = 0u;
      const ssize_t nread = read(h->wake_fd, &drained, sizeof(drained));
      (void)nread;
      if (atomic_load_explicit(&h->stop_requested, memory_order_acquire)) break;
    }
    if ((pfds[0].revents & (POLLERR | POLLHUP)) != 0) {
      nve_cam_linux_core_emit_interrupted(
          h->core, h->session->surface, h->session->session_id,
          NVE_HYBRID_CAMERA_INTERRUPTION_REASON_DEVICE_DISCONNECTED);
      nve_cam_linux_core_emit_error(
          h->core, h->session->surface, h->session->session_id,
          NVE_HYBRID_CAMERA_ERROR_CODE_HARDWARE_DISCONNECTED, "V4L2 camera device disconnected");
      break;
    }
    if ((pfds[0].revents & POLLIN) == 0) continue;
    struct v4l2_buffer vb;
    memset(&vb, 0, sizeof(vb));
    vb.type = V4L2_BUF_TYPE_VIDEO_CAPTURE; vb.memory = V4L2_MEMORY_MMAP;
    if (v4l2_xioctl(h->fd, VIDIOC_DQBUF, &vb) != 0) { if (errno == EAGAIN) continue; break; }

    pthread_mutex_lock(&h->q_lock);
    if (h->queued_count > 0u) h->queued_count -= 1u;
    const bool can_lease = (h->queued_count >= 2u);
    pthread_mutex_unlock(&h->q_lock);

    bool leased = false;
    if (atomic_load_explicit(&h->running, memory_order_acquire) && vb.index < h->buf_count) {
      leased = v4l2_emit_slot(h, vb.index, &h->bufs[vb.index], (size_t)vb.bytesused, can_lease);
    }
    if (!leased) {
      pthread_mutex_lock(&h->q_lock);
      if (h->streaming) v4l2_requeue_index_locked(h, vb.index);
      pthread_mutex_unlock(&h->q_lock);
    }
  }
  return NULL;
}

static void v4l2_backend_close_stream(void* handle) {
  V4l2StreamHandle* h = (V4l2StreamHandle*)handle;
  if (h == NULL) return;
  atomic_store_explicit(&h->stop_requested, true, memory_order_release);
  atomic_store_explicit(&h->running, false, memory_order_release);
  if (h->wake_fd >= 0) {
    const uint64_t one = 1u;
    const ssize_t nwritten = write(h->wake_fd, &one, sizeof(one));
    (void)nwritten;
  }
  if (h->thread_started) { (void)pthread_join(h->thread, NULL); h->thread_started = false; }
  pthread_mutex_lock(&h->q_lock);
  if (h->streaming && h->fd >= 0) {
    enum v4l2_buf_type type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
    (void)v4l2_xioctl(h->fd, VIDIOC_STREAMOFF, &type);
  }
  h->streaming = false;
  /* Immediately unmap/close `/dev/videoN` under `q_lock` so reconfigure never hits `-EBUSY`. */
  v4l2_release_device_resources(h);
  pthread_mutex_unlock(&h->q_lock);
  v4l2_stream_release(h);
}

static int32_t v4l2_backend_open_stream(
    NveCameraLinuxCore* core, NveCamLinuxSession* session, bool use_portal,
    const NveCamLinuxDeviceInfo* device, const NveCamLinuxFormatCandidate* format,
    float target_fps, bool start_active, void** out_handle) {
  (void)use_portal;
  if (core == NULL || session == NULL || device == NULL || format == NULL || out_handle == NULL) {
    return NVE_MOD_INVALID_ARG;
  }
  V4l2StreamHandle* h = (V4l2StreamHandle*)calloc(1u, sizeof(*h));
  if (h == NULL) return NVE_MOD_INTERNAL_ERROR;
  atomic_init(&h->refs, 1u);
  pthread_mutex_init(&h->q_lock, NULL);
  h->core = core;
  nve_cam_linux_session_retain(session);
  h->session = session;
  h->fd = -1; h->wake_fd = -1;
  for (uint32_t i = 0u; i < NVE_V4L2_BUF_COUNT; ++i) h->bufs[i].dmabuf_fd = -1;

  h->fd = open(device->dev_path, O_RDWR | O_NONBLOCK | O_CLOEXEC);
  h->wake_fd = eventfd(0u, EFD_NONBLOCK | EFD_CLOEXEC);
  if (h->fd < 0 || h->wake_fd < 0) { v4l2_backend_close_stream(h); return NVE_MOD_IO_ERROR; }

  struct v4l2_format vfmt;
  memset(&vfmt, 0, sizeof(vfmt));
  vfmt.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
  vfmt.fmt.pix.width = format->width; vfmt.fmt.pix.height = format->height;
  vfmt.fmt.pix.pixelformat = format->native_code; vfmt.fmt.pix.field = V4L2_FIELD_NONE;
  if (v4l2_xioctl(h->fd, VIDIOC_S_FMT, &vfmt) != 0 ||
      !nve_cam_linux_v4l2_fourcc_info(vfmt.fmt.pix.pixelformat, &h->fmt_info)) {
    v4l2_backend_close_stream(h); return NVE_MOD_IO_ERROR;
  }
  h->width = vfmt.fmt.pix.width; h->height = vfmt.fmt.pix.height;
  h->bytesperline = vfmt.fmt.pix.bytesperline;

  if (isfinite(target_fps) && target_fps >= 1.0f) {
    const float cfps = target_fps > 240.0f ? 240.0f : target_fps;
    struct v4l2_streamparm sp;
    memset(&sp, 0, sizeof(sp));
    sp.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
    sp.parm.capture.timeperframe.numerator = 1u;
    sp.parm.capture.timeperframe.denominator = (uint32_t)lroundf(cfps);
    (void)v4l2_xioctl(h->fd, VIDIOC_S_PARM, &sp);
  }

  struct v4l2_requestbuffers req;
  memset(&req, 0, sizeof(req));
  req.count = NVE_V4L2_BUF_COUNT; req.type = V4L2_BUF_TYPE_VIDEO_CAPTURE; req.memory = V4L2_MEMORY_MMAP;
  if (v4l2_xioctl(h->fd, VIDIOC_REQBUFS, &req) != 0 || req.count == 0u) {
    v4l2_backend_close_stream(h); return NVE_MOD_IO_ERROR;
  }
  h->buf_count = req.count < NVE_V4L2_BUF_COUNT ? req.count : NVE_V4L2_BUF_COUNT;
  for (uint32_t i = 0u; i < h->buf_count; ++i) {
    struct v4l2_buffer vb;
    memset(&vb, 0, sizeof(vb));
    vb.type = V4L2_BUF_TYPE_VIDEO_CAPTURE; vb.memory = V4L2_MEMORY_MMAP; vb.index = i;
    if (v4l2_xioctl(h->fd, VIDIOC_QUERYBUF, &vb) != 0) { v4l2_backend_close_stream(h); return NVE_MOD_IO_ERROR; }
    void* p = mmap(NULL, vb.length, PROT_READ | PROT_WRITE, MAP_SHARED, h->fd, (off_t)vb.m.offset);
    if (p == MAP_FAILED) { v4l2_backend_close_stream(h); return NVE_MOD_IO_ERROR; }
    h->bufs[i].mmap_ptr = p; h->bufs[i].mmap_len = vb.length;
    if (h->fmt_info.supports_dmabuf) {
      struct v4l2_exportbuffer exp;
      memset(&exp, 0, sizeof(exp));
      exp.type = V4L2_BUF_TYPE_VIDEO_CAPTURE; exp.index = i;
      exp.flags = (__u32)(O_RDONLY | O_CLOEXEC);
      if (v4l2_xioctl(h->fd, VIDIOC_EXPBUF, &exp) == 0 && exp.fd >= 0) h->bufs[i].dmabuf_fd = exp.fd;
    }
    if (v4l2_xioctl(h->fd, VIDIOC_QBUF, &vb) != 0) { v4l2_backend_close_stream(h); return NVE_MOD_IO_ERROR; }
    h->queued_count += 1u;
  }

  enum v4l2_buf_type type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
  if (v4l2_xioctl(h->fd, VIDIOC_STREAMON, &type) != 0) { v4l2_backend_close_stream(h); return NVE_MOD_IO_ERROR; }
  h->streaming = true;
  atomic_init(&h->running, start_active); atomic_init(&h->stop_requested, false);
  if (pthread_create(&h->thread, NULL, &v4l2_capture_thread, h) != 0) {
    v4l2_backend_close_stream(h); return NVE_MOD_INTERNAL_ERROR;
  }
  h->thread_started = true;
  *out_handle = h;
  return NVE_MOD_OK;
}

static int32_t v4l2_backend_set_active(void* handle, bool active) {
  V4l2StreamHandle* h = (V4l2StreamHandle*)handle;
  if (h == NULL) return NVE_MOD_INVALID_ARG;
  atomic_store_explicit(&h->running, active, memory_order_release);
  return NVE_MOD_OK;
}

static int32_t v4l2_wrap_zoom(void* h, float z) { return h ? nve_cam_linux_v4l2_set_zoom(((V4l2StreamHandle*)h)->fd, z) : NVE_MOD_INVALID_ARG; }
static int32_t v4l2_wrap_torch(void* h, NveHybridCameraTorchMode m) { return h ? nve_cam_linux_v4l2_set_torch(((V4l2StreamHandle*)h)->fd, m) : NVE_MOD_INVALID_ARG; }
static int32_t v4l2_wrap_focus(void* h, float x, float y) { return h ? nve_cam_linux_v4l2_focus_point(((V4l2StreamHandle*)h)->fd, x, y) : NVE_MOD_INVALID_ARG; }
static int32_t v4l2_wrap_ev(void* h, float e) { return h ? nve_cam_linux_v4l2_set_exposure_bias(((V4l2StreamHandle*)h)->fd, e) : NVE_MOD_INVALID_ARG; }
static int32_t v4l2_wrap_man_exp(void* h, float i, uint64_t d) { return h ? nve_cam_linux_v4l2_set_manual_exposure(((V4l2StreamHandle*)h)->fd, i, d) : NVE_MOD_INVALID_ARG; }
static int32_t v4l2_wrap_wb(void* h, NveHybridCameraWhiteBalanceMode m, float k, float t) { return h ? nve_cam_linux_v4l2_set_white_balance(((V4l2StreamHandle*)h)->fd, m, k, t) : NVE_MOD_INVALID_ARG; }
static int32_t v4l2_wrap_3a(void* h, bool af, bool ae, bool awb) { return h ? nve_cam_linux_v4l2_set_3a_lock(((V4l2StreamHandle*)h)->fd, af, ae, awb) : NVE_MOD_INVALID_ARG; }

static const NveCamLinuxBackendVtable kV4l2Backend = {
    .name = "v4l2", .is_available = &v4l2_backend_is_available,
    .list_devices = &v4l2_backend_list_devices, .list_formats = &v4l2_backend_list_formats,
    .open_stream = &v4l2_backend_open_stream, .retain_stream = &v4l2_backend_retain_stream,
    .release_stream = &v4l2_backend_release_stream, .set_active = &v4l2_backend_set_active,
    .close_stream = &v4l2_backend_close_stream, .set_zoom = &v4l2_wrap_zoom,
    .set_torch = &v4l2_wrap_torch, .focus_point = &v4l2_wrap_focus,
    .set_exposure_bias = &v4l2_wrap_ev, .set_manual_exposure = &v4l2_wrap_man_exp,
    .set_white_balance = &v4l2_wrap_wb, .set_3a_lock = &v4l2_wrap_3a,
};

const NveCamLinuxBackendVtable* nve_cam_linux_v4l2_backend(void) { return &kV4l2Backend; }

#else
const NveCamLinuxBackendVtable* nve_cam_linux_v4l2_backend(void) { return NULL; }
#endif /* __linux__ */
