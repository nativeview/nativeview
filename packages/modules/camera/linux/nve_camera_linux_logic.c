/* 100% portable C11 format mapping, soft-constraint format negotiation, and Wave 1B Vulkan
 * DMA-BUF validation & `NveVideoFrame` population for the Linux camera core. */
#define _POSIX_C_SOURCE 200809L

#include "nve_camera_linux_logic.h"

#include <limits.h>
#include <math.h>
#include <string.h>

bool nve_cam_linux_v4l2_fourcc_info(uint32_t fourcc, NveCamLinuxFourccInfo* out_info) {
  if (out_info == NULL) return false;
  memset(out_info, 0, sizeof(*out_info));
  out_info->native_code = fourcc;
  switch (fourcc) {
    case NVE_CAM_FOURCC_P010:
      out_info->hybrid_format = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_P010;
      out_info->frame_pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_P010;
      out_info->plane_count = 2u;
      out_info->zero_copy_tier = 5u;
      out_info->is_hdr = true;
      out_info->supports_dmabuf = true;
      return true;
    case NVE_CAM_FOURCC_NV12:
      out_info->hybrid_format = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12;
      out_info->frame_pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_NV12;
      out_info->plane_count = 2u;
      out_info->zero_copy_tier = 4u;
      out_info->supports_dmabuf = true;
      return true;
    case NVE_CAM_FOURCC_BA24:
    case NVE_CAM_FOURCC_XR24:
      out_info->hybrid_format = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_BGRA8;
      out_info->frame_pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_BGRA8;
      out_info->plane_count = 1u;
      out_info->zero_copy_tier = 3u;
      out_info->supports_dmabuf = true;
      return true;
    case NVE_CAM_FOURCC_AB24:
    case NVE_CAM_FOURCC_XB24:
      out_info->hybrid_format = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_RGBA8;
      out_info->frame_pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8;
      out_info->plane_count = 1u;
      out_info->zero_copy_tier = 3u;
      out_info->supports_dmabuf = true;
      return true;
    case NVE_CAM_FOURCC_YU12:
      out_info->hybrid_format = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_YUV420_888;
      out_info->frame_pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_YUV420_888;
      out_info->plane_count = 3u;
      out_info->zero_copy_tier = 2u;
      return true;
    case NVE_CAM_FOURCC_YUYV:
      out_info->hybrid_format = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_RGBA8;
      out_info->frame_pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8;
      out_info->plane_count = 1u;
      out_info->zero_copy_tier = 1u;
      out_info->is_yuyv = true;
      return true;
    case NVE_CAM_FOURCC_MJPG:
      out_info->hybrid_format = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_RGBA8;
      out_info->frame_pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8;
      out_info->plane_count = 1u;
      /* Tier 0 so raw preview-capable formats (NV12/BGRA/RGBA/YU12/YUYV) always beat MJPG. */
      out_info->zero_copy_tier = 0u;
      out_info->is_mjpeg = true;
      return true;
    default:
      return false;
  }
}

bool nve_cam_linux_spa_format_info(uint32_t spa_video_format, NveCamLinuxFourccInfo* out_info) {
  if (out_info == NULL) return false;
  memset(out_info, 0, sizeof(*out_info));
  out_info->native_code = spa_video_format;
  switch (spa_video_format) {
    case NVE_CAM_SPA_VIDEO_FORMAT_P010_10LE:
      out_info->hybrid_format = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_P010;
      out_info->frame_pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_P010;
      out_info->plane_count = 2u;
      out_info->zero_copy_tier = 5u;
      out_info->is_hdr = true;
      out_info->supports_dmabuf = true;
      return true;
    case NVE_CAM_SPA_VIDEO_FORMAT_NV12:
      out_info->hybrid_format = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12;
      out_info->frame_pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_NV12;
      out_info->plane_count = 2u;
      out_info->zero_copy_tier = 4u;
      out_info->supports_dmabuf = true;
      return true;
    case NVE_CAM_SPA_VIDEO_FORMAT_BGRA:
    case NVE_CAM_SPA_VIDEO_FORMAT_BGRx:
      out_info->hybrid_format = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_BGRA8;
      out_info->frame_pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_BGRA8;
      out_info->plane_count = 1u;
      out_info->zero_copy_tier = 3u;
      out_info->supports_dmabuf = true;
      return true;
    case NVE_CAM_SPA_VIDEO_FORMAT_RGBA:
    case NVE_CAM_SPA_VIDEO_FORMAT_RGBx:
      out_info->hybrid_format = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_RGBA8;
      out_info->frame_pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8;
      out_info->plane_count = 1u;
      out_info->zero_copy_tier = 3u;
      out_info->supports_dmabuf = true;
      return true;
    case NVE_CAM_SPA_VIDEO_FORMAT_I420:
      out_info->hybrid_format = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_YUV420_888;
      out_info->frame_pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_YUV420_888;
      out_info->plane_count = 3u;
      out_info->zero_copy_tier = 2u;
      return true;
    case NVE_CAM_SPA_VIDEO_FORMAT_YUY2:
      out_info->hybrid_format = NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_RGBA8;
      out_info->frame_pixel_format = (uint8_t)NVE_FRAME_PIXEL_FORMAT_RGBA8;
      out_info->plane_count = 1u;
      out_info->zero_copy_tier = 1u;
      out_info->is_yuyv = true;
      return true;
    default:
      return false;
  }
}

static int compare_resolution_match(
    uint32_t aw, uint32_t ah, uint32_t bw, uint32_t bh, uint32_t tw, uint32_t th) {
  if (tw == 0u || th == 0u) return 0;
  const bool a_valid = (aw > 0u && ah > 0u);
  const bool b_valid = (bw > 0u && bh > 0u);
  if (a_valid != b_valid) return a_valid ? 1 : -1;
  if (!a_valid) return 0;
  const bool a_exact = (aw == tw && ah == th);
  const bool b_exact = (bw == tw && bh == th);
  if (a_exact != b_exact) return a_exact ? 1 : -1;

  const uint64_t target_area = (uint64_t)tw * (uint64_t)th;
  const uint64_t a_area = (uint64_t)aw * (uint64_t)ah;
  const uint64_t b_area = (uint64_t)bw * (uint64_t)bh;
  const uint64_t a_dist = (a_area >= target_area ? a_area - target_area : target_area - a_area) +
                          (uint64_t)(aw >= tw ? aw - tw : tw - aw) +
                          (uint64_t)(ah >= th ? ah - th : th - ah);
  const uint64_t b_dist = (b_area >= target_area ? b_area - target_area : target_area - b_area) +
                          (uint64_t)(bw >= tw ? bw - tw : tw - bw) +
                          (uint64_t)(bh >= th ? bh - th : th - bh);
  return a_dist == b_dist ? 0 : (a_dist < b_dist ? 1 : -1);
}

static bool fps_range_valid(const NveCamLinuxFormatCandidate* c) {
  return isfinite(c->min_fps) && isfinite(c->max_fps) &&
         c->min_fps > 0.0f && c->max_fps > 0.0f && c->min_fps <= c->max_fps;
}

static int compare_fps_match(
    const NveCamLinuxFormatCandidate* a, const NveCamLinuxFormatCandidate* b, float target_fps) {
  if (!isfinite(target_fps) || target_fps <= 0.0f) return 0;
  const bool a_ok = fps_range_valid(a) && target_fps >= a->min_fps && target_fps <= a->max_fps;
  const bool b_ok = fps_range_valid(b) && target_fps >= b->min_fps && target_fps <= b->max_fps;
  if (a_ok != b_ok) return a_ok ? 1 : -1;
  if (!a_ok) {
    const float a_d = !fps_range_valid(a)
                          ? HUGE_VALF
                          : (target_fps > a->max_fps ? target_fps - a->max_fps : a->min_fps - target_fps);
    const float b_d = !fps_range_valid(b)
                          ? HUGE_VALF
                          : (target_fps > b->max_fps ? target_fps - b->max_fps : b->min_fps - target_fps);
    if (a_d != b_d) return a_d < b_d ? 1 : -1;
  }
  const float a_max = fps_range_valid(a) ? a->max_fps : 0.0f;
  const float b_max = fps_range_valid(b) ? b->max_fps : 0.0f;
  return a_max == b_max ? 0 : (a_max > b_max ? 1 : -1);
}

static int compare_format_candidates(
    const NveCamLinuxFormatCandidate* a,
    const NveCamLinuxFormatCandidate* b,
    const NveHybridCameraConstraintView* constraints,
    size_t constraint_count,
    float target_fps,
    bool want_hdr,
    uint32_t max_photo_width,
    uint32_t max_photo_height) {
  bool has_res_constraint = false;
  for (size_t i = 0u; i < constraint_count; ++i) {
    const NveHybridCameraConstraintView* c = &constraints[i];
    int cmp = 0;
    switch (c->kind) {
      case NVE_HYBRID_CAMERA_CONSTRAINT_KIND_PHOTO_RESOLUTION:
      case NVE_HYBRID_CAMERA_CONSTRAINT_KIND_VIDEO_RESOLUTION:
        has_res_constraint = true;
        cmp = compare_resolution_match(a->width, a->height, b->width, b->height,
                                       c->target_width, c->target_height);
        break;
      case NVE_HYBRID_CAMERA_CONSTRAINT_KIND_FPS:
        cmp = compare_fps_match(a, b, c->target_fps);
        break;
      case NVE_HYBRID_CAMERA_CONSTRAINT_KIND_VIDEO_HDR:
      case NVE_HYBRID_CAMERA_CONSTRAINT_KIND_PHOTO_HDR: {
        const bool a_hdr = !c->target_bool || a->supports_hdr;
        const bool b_hdr = !c->target_bool || b->supports_hdr;
        if (a_hdr != b_hdr) cmp = a_hdr ? 1 : -1;
        break;
      }
      default:
        break;
    }
    if (cmp != 0) return cmp;
  }

  if (want_hdr && a->supports_hdr != b->supports_hdr) return a->supports_hdr ? 1 : -1;
  if (isfinite(target_fps) && target_fps > 0.0f) {
    const int fcmp = compare_fps_match(a, b, target_fps);
    if (fcmp != 0) return fcmp;
  }
  if (!has_res_constraint && max_photo_width > 0u && max_photo_height > 0u) {
    const bool a_fits = a->width <= max_photo_width && a->height <= max_photo_height;
    const bool b_fits = b->width <= max_photo_width && b->height <= max_photo_height;
    if (a_fits != b_fits) return a_fits ? 1 : -1;
  }
  if (a->zero_copy_tier != b->zero_copy_tier) return a->zero_copy_tier > b->zero_copy_tier ? 1 : -1;
  const uint64_t a_area = (uint64_t)a->width * (uint64_t)a->height;
  const uint64_t b_area = (uint64_t)b->width * (uint64_t)b->height;
  if (a_area != b_area) return a_area > b_area ? 1 : -1;
  const float a_max = fps_range_valid(a) ? a->max_fps : 0.0f;
  const float b_max = fps_range_valid(b) ? b->max_fps : 0.0f;
  return a_max == b_max ? 0 : (a_max > b_max ? 1 : -1);
}

size_t nve_cam_linux_select_best_format_ex(
    const NveCamLinuxFormatCandidate* candidates,
    size_t count,
    const NveHybridCameraConstraintView* constraints,
    size_t constraint_count,
    float target_fps,
    bool want_hdr,
    uint32_t max_photo_width,
    uint32_t max_photo_height) {
  if (candidates == NULL || count == 0u) return SIZE_MAX;
  size_t best = 0u;
  for (size_t i = 1u; i < count; ++i) {
    if (compare_format_candidates(&candidates[i], &candidates[best], constraints, constraint_count,
                                  target_fps, want_hdr, max_photo_width, max_photo_height) > 0) {
      best = i;
    }
  }
  return best;
}

size_t nve_cam_linux_select_best_format(
    const NveCamLinuxFormatCandidate* candidates,
    size_t count,
    const NveHybridCameraConstraintView* constraints,
    size_t constraint_count,
    float target_fps,
    bool want_hdr) {
  return nve_cam_linux_select_best_format_ex(
      candidates, count, constraints, constraint_count, target_fps, want_hdr, 0u, 0u);
}

uint32_t nve_cam_linux_min_plane_stride(uint8_t pixel_format, uint8_t plane_idx, uint32_t width) {
  if (width == 0u) return 0u;
  const uint64_t w = (uint64_t)width;
  const uint64_t chroma_w = (w + 1u) / 2u;
  uint64_t min_stride = 0u;
  switch (pixel_format) {
    case NVE_FRAME_PIXEL_FORMAT_BGRA8:
    case NVE_FRAME_PIXEL_FORMAT_RGBA8:
      if (plane_idx != 0u) return 0u;
      min_stride = w * 4u;
      break;
    case NVE_FRAME_PIXEL_FORMAT_NV12:
      if (plane_idx == 0u) min_stride = w;
      else if (plane_idx == 1u) min_stride = chroma_w * 2u;
      else return 0u;
      break;
    case NVE_FRAME_PIXEL_FORMAT_P010:
      if (plane_idx == 0u) min_stride = w * 2u;
      else if (plane_idx == 1u) min_stride = chroma_w * 4u;
      else return 0u;
      break;
    case NVE_FRAME_PIXEL_FORMAT_YUV420_888:
      if (plane_idx == 0u) min_stride = w;
      else if (plane_idx <= 2u) min_stride = chroma_w;
      else return 0u;
      break;
    default:
      return 0u;
  }
  return min_stride <= (uint64_t)UINT32_MAX ? (uint32_t)min_stride : 0u;
}

bool nve_cam_linux_validate_dmabuf(const NveCamLinuxDmabufDesc* desc) {
  if (desc == NULL || desc->fd < 0 || desc->width == 0u || desc->height == 0u) return false;
  if (desc->rotation_deg != 0u && desc->rotation_deg != 90u &&
      desc->rotation_deg != 180u && desc->rotation_deg != 270u) {
    return false;
  }
  uint8_t expected_planes = 0u;
  bool is_yuv = false;
  switch (desc->pixel_format) {
    case NVE_FRAME_PIXEL_FORMAT_BGRA8:
    case NVE_FRAME_PIXEL_FORMAT_RGBA8:
      expected_planes = 1u;
      break;
    case NVE_FRAME_PIXEL_FORMAT_NV12:
    case NVE_FRAME_PIXEL_FORMAT_P010:
      expected_planes = 2u;
      is_yuv = true;
      break;
    default:
      return false;
  }
  if (desc->plane_count != expected_planes || desc->plane_count == 0u || desc->plane_count > 2u) {
    return false;
  }
  for (uint8_t i = 0u; i < desc->plane_count; ++i) {
    const uint32_t min_stride = nve_cam_linux_min_plane_stride(desc->pixel_format, i, desc->width);
    if (min_stride == 0u || desc->strides[i] == 0u || desc->strides[i] < min_stride) return false;
  }
  if (desc->drm_modifier == NVE_CAM_LINUX_DRM_MOD_INVALID) {
    if (is_yuv || desc->offsets[0] != 0u) return false;
    if ((uint64_t)desc->strides[0] != (uint64_t)desc->width * 4u) return false;
  }
  return true;
}

static uint16_t pixel_stride_for_plane(uint8_t pixel_format, uint8_t plane_idx) {
  switch (pixel_format) {
    case NVE_FRAME_PIXEL_FORMAT_BGRA8:
    case NVE_FRAME_PIXEL_FORMAT_RGBA8:
      return 4u;
    case NVE_FRAME_PIXEL_FORMAT_NV12:
      return plane_idx == 0u ? 1u : 2u;
    case NVE_FRAME_PIXEL_FORMAT_P010:
      return plane_idx == 0u ? 2u : 4u;
    default:
      return 1u;
  }
}

bool nve_cam_linux_populate_dmabuf_frame(
    const NveCamLinuxDmabufDesc* desc,
    uint32_t source_id,
    uint64_t timestamp_ns,
    uint64_t frame_seq,
    void* lease_ctx,
    NveFrameRetainFn retain_fn,
    NveFrameReleaseFn release_fn,
    NveFrameMapCpuFn map_cpu_fn,
    NveFrameUnmapCpuFn unmap_cpu_fn,
    NveVideoFrame* out_frame) {
  if (out_frame == NULL || !nve_cam_linux_validate_dmabuf(desc)) return false;
  if ((retain_fn != NULL) != (release_fn != NULL)) return false;
  if (desc->cpu_mappable && map_cpu_fn == NULL) return false;

  memset(out_frame, 0, sizeof(*out_frame));
  out_frame->version = (uint8_t)NVE_VIDEO_FRAME_VERSION;
  out_frame->plane_count = desc->plane_count;
  out_frame->pixel_format = desc->pixel_format;
  out_frame->color_space = desc->color_space;
  out_frame->transfer = desc->transfer;
  out_frame->color_range = desc->color_range;
  out_frame->flags = (uint8_t)NVE_FRAME_FLAG_GPU_BACKED;
  if (desc->mirrored) out_frame->flags |= (uint8_t)NVE_FRAME_FLAG_MIRRORED;
  if (desc->cpu_mappable) out_frame->flags |= (uint8_t)NVE_FRAME_FLAG_CPU_MAPPABLE;
  out_frame->width = desc->width;
  out_frame->height = desc->height;
  out_frame->rotation_deg = desc->rotation_deg;
  out_frame->source_id = source_id;
  out_frame->timestamp_ns = timestamp_ns;
  out_frame->frame_seq = frame_seq;
  for (uint8_t i = 0u; i < desc->plane_count; ++i) {
    out_frame->planes[i] = (NveFramePlane){
        desc->offsets[i], desc->strides[i], pixel_stride_for_plane(desc->pixel_format, i), 0u};
  }
  out_frame->backing_kind = (uint8_t)NVE_FRAME_BACKING_DMA_BUF;
  out_frame->raw_handle = (uint64_t)(uint32_t)desc->fd;
  out_frame->aux_handle = desc->drm_modifier;
  out_frame->lease_ctx = lease_ctx;
  out_frame->retain_fn = retain_fn;
  out_frame->release_fn = release_fn;
  out_frame->map_cpu_fn = map_cpu_fn;
  out_frame->unmap_cpu_fn = unmap_cpu_fn;
  return true;
}

static uint8_t clamp_u8_pixel(int v) {
  return v < 0 ? 0u : (v > 255 ? 255u : (uint8_t)v);
}

bool nve_cam_linux_convert_yuyv_to_rgba(
    const uint8_t* src,
    size_t src_len,
    uint32_t width,
    uint32_t height,
    uint32_t src_stride,
    uint8_t* dst,
    size_t dst_len) {
  if (src == NULL || dst == NULL || width == 0u || height == 0u) return false;
  const uint64_t min_src_stride = (uint64_t)width * 2u;
  if ((uint64_t)src_stride < min_src_stride) return false;
  const uint64_t need_src = (uint64_t)height * (uint64_t)src_stride;
  const uint64_t need_dst = (uint64_t)width * (uint64_t)height * 4u;
  if (need_src > (uint64_t)src_len || need_dst > (uint64_t)dst_len) return false;

  for (uint32_t y = 0u; y < height; ++y) {
    const uint8_t* row = src + (size_t)y * (size_t)src_stride;
    uint8_t* out = dst + (size_t)y * (size_t)width * 4u;
    uint32_t x = 0u;
    int last_u = 0;
    int last_v = 0;
    for (; x + 1u < width; x += 2u) {
      const int u = (int)row[x * 2u + 1u] - 128;
      const int v = (int)row[x * 2u + 3u] - 128;
      last_u = u;
      last_v = v;
      const int ro = (359 * v) >> 8;
      const int go = (-88 * u - 183 * v) >> 8;
      const int bo = (454 * u) >> 8;
      const int y0 = (int)row[x * 2u + 0u];
      const int y1 = (int)row[x * 2u + 2u];
      out[x * 4u + 0u] = clamp_u8_pixel(y0 + ro);
      out[x * 4u + 1u] = clamp_u8_pixel(y0 + go);
      out[x * 4u + 2u] = clamp_u8_pixel(y0 + bo);
      out[x * 4u + 3u] = 255u;
      out[(x + 1u) * 4u + 0u] = clamp_u8_pixel(y1 + ro);
      out[(x + 1u) * 4u + 1u] = clamp_u8_pixel(y1 + go);
      out[(x + 1u) * 4u + 2u] = clamp_u8_pixel(y1 + bo);
      out[(x + 1u) * 4u + 3u] = 255u;
    }
    if (x < width) {
      const int y0 = (int)row[x * 2u + 0u];
      const int u = (x * 2u + 1u < src_stride) ? ((int)row[x * 2u + 1u] - 128) : last_u;
      const int v = (x * 2u + 3u < src_stride) ? ((int)row[x * 2u + 3u] - 128) : last_v;
      const int ro = (359 * v) >> 8;
      const int go = (-88 * u - 183 * v) >> 8;
      const int bo = (454 * u) >> 8;
      out[x * 4u + 0u] = clamp_u8_pixel(y0 + ro);
      out[x * 4u + 1u] = clamp_u8_pixel(y0 + go);
      out[x * 4u + 2u] = clamp_u8_pixel(y0 + bo);
      out[x * 4u + 3u] = 255u;
    }
  }
  return true;
}
