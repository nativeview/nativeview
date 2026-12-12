/* `AVCaptureDevice` & `AVCaptureDeviceFormat` selection (constraint-ordered, HDR, target FPS,
 * native YUV420 preference, multi-cam filter), video pixel-format selection, and photo-output
 * prioritization / `maxPhotoDimensions` configuration. */
#import "internal.h"

#include <math.h>
#include <stdlib.h>
#include <string.h>

static uint64_t nv_abs_diff_u64(uint64_t a, uint64_t b) {
  return a >= b ? (a - b) : (b - a);
}

static uint32_t nv_abs_diff_u32(uint32_t a, uint32_t b) {
  return a >= b ? (a - b) : (b - a);
}

static bool nv_fourcc_is_10bit(uint32_t fourcc) {
  return fourcc == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange ||
         fourcc == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange;
}

static bool nv_fourcc_is_yuv420_8bit(uint32_t fourcc) {
  return fourcc == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange ||
         fourcc == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
}

static uint8_t nv_fourcc_native_tier(uint32_t fourcc, bool want_hdr) {
  if (want_hdr) {
    if (nv_fourcc_is_10bit(fourcc)) return 3u;
    if (nv_fourcc_is_yuv420_8bit(fourcc)) return 2u;
    if (fourcc == kCVPixelFormatType_32BGRA || fourcc == kCVPixelFormatType_32RGBA) return 1u;
    return 0u;
  }
  if (nv_fourcc_is_yuv420_8bit(fourcc)) return 3u;
  if (nv_fourcc_is_10bit(fourcc)) return 2u;
  if (fourcc == kCVPixelFormatType_32BGRA || fourcc == kCVPixelFormatType_32RGBA) return 1u;
  return 0u;
}

static bool nv_list_contains_u32(const uint32_t* list, size_t len, uint32_t needle) {
  for (size_t i = 0u; i < len; ++i) {
    if (list[i] == needle) return true;
  }
  return false;
}

uint32_t nv_camera_apple_pick_video_pixel_format(
    uint32_t active_fourcc,
    bool hdr_active,
    const uint32_t* available,
    size_t avail_len) {
  const uint32_t k420v = (uint32_t)kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
  const uint32_t k420f = (uint32_t)kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
  const uint32_t kx420 = (uint32_t)kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange;
  const uint32_t kxf20 = (uint32_t)kCVPixelFormatType_420YpCbCr10BiPlanarFullRange;
  const uint32_t kbgra = (uint32_t)kCVPixelFormatType_32BGRA;

  if (available == NULL || avail_len == 0u) {
    if (hdr_active) return active_fourcc == kxf20 ? kxf20 : kx420;
    if (active_fourcc == k420v || active_fourcc == k420f) return active_fourcc;
    return k420v;
  }
  if (hdr_active) {
    if (active_fourcc == kxf20 && nv_list_contains_u32(available, avail_len, kxf20)) {
      return kxf20;
    }
    if (nv_list_contains_u32(available, avail_len, kx420)) return kx420;
    if (nv_list_contains_u32(available, avail_len, kxf20)) return kxf20;
  }
  if (active_fourcc == k420v && nv_list_contains_u32(available, avail_len, k420v)) return k420v;
  if (active_fourcc == k420f && nv_list_contains_u32(available, avail_len, k420f)) return k420f;
  if (nv_list_contains_u32(available, avail_len, k420v)) return k420v;
  if (nv_list_contains_u32(available, avail_len, k420f)) return k420f;
  if (nv_list_contains_u32(available, avail_len, kbgra)) return kbgra;
  return available[0];
}

static int nv_compare_res_match(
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
  const uint64_t a_dist =
      nv_abs_diff_u64((uint64_t)aw * (uint64_t)ah, target_area) +
      (uint64_t)nv_abs_diff_u32(aw, tw) + (uint64_t)nv_abs_diff_u32(ah, th);
  const uint64_t b_dist =
      nv_abs_diff_u64((uint64_t)bw * (uint64_t)bh, target_area) +
      (uint64_t)nv_abs_diff_u32(bw, tw) + (uint64_t)nv_abs_diff_u32(bh, th);
  if (a_dist != b_dist) return a_dist < b_dist ? 1 : -1;
  return 0;
}

NvHybridCameraDimensions nv_camera_apple_resolve_max_photo_dims(
    const NvHybridCameraDimensions* supported,
    size_t supported_len,
    bool has_requested,
    NvHybridCameraDimensions requested,
    uint32_t constraint_w,
    uint32_t constraint_h) {
  NvHybridCameraDimensions zero = {0u, 0u};
  if (supported == NULL || supported_len == 0u) return zero;

  if (has_requested) {
    if (requested.width == 0u || requested.height == 0u) return zero;
    const NvHybridCameraDimensions unbounded = {UINT32_MAX, UINT32_MAX};
    return nv_camera_apple_match_live_photo_dims(supported, supported_len, unbounded, requested);
  }

  if (constraint_w > 0u && constraint_h > 0u) {
    bool has_best = false;
    NvHybridCameraDimensions best = {0u, 0u};
    for (size_t i = 0u; i < supported_len; ++i) {
      const NvHybridCameraDimensions d = supported[i];
      if (d.width == 0u || d.height == 0u) continue;
      if (!has_best ||
          nv_compare_res_match(d.width, d.height, best.width, best.height, constraint_w, constraint_h) > 0) {
        best = d;
        has_best = true;
      }
    }
    if (has_best) return best;
  }

  NvHybridCameraDimensions largest = {0u, 0u};
  for (size_t i = 0u; i < supported_len; ++i) {
    const NvHybridCameraDimensions d = supported[i];
    if (d.width == 0u || d.height == 0u) continue;
    const uint64_t area = (uint64_t)d.width * (uint64_t)d.height;
    const uint64_t l_area = (uint64_t)largest.width * (uint64_t)largest.height;
    if (area > l_area || (area == l_area && d.width > largest.width)) {
      largest = d;
    }
  }
  return largest;
}

static void nv_best_photo_dim_for_cand(
    const NvCameraAppleFormatCandidate* c, uint32_t tw, uint32_t th, uint32_t* ow, uint32_t* oh) {
  uint32_t bw = c->photo_width > 0u ? c->photo_width : c->video_width;
  uint32_t bh = c->photo_height > 0u ? c->photo_height : c->video_height;
  for (size_t i = 0u; i < c->supported_photo_dims_len; ++i) {
    const NvHybridCameraDimensions d = c->supported_photo_dims[i];
    if (d.width == 0u || d.height == 0u) continue;
    if (nv_compare_res_match(d.width, d.height, bw, bh, tw, th) > 0) {
      bw = d.width;
      bh = d.height;
    }
  }
  *ow = bw;
  *oh = bh;
}

static int nv_compare_fps_match(
    const NvCameraAppleFormatCandidate* a, const NvCameraAppleFormatCandidate* b, float target) {
  if (!isfinite(target) || target <= 0.0f) return 0;
  const bool a_valid = isfinite(a->min_fps) && isfinite(a->max_fps) && a->min_fps > 0.0f && a->max_fps >= a->min_fps;
  const bool b_valid = isfinite(b->min_fps) && isfinite(b->max_fps) && b->min_fps > 0.0f && b->max_fps >= b->min_fps;
  const bool a_ok = a_valid && target >= a->min_fps - 0.5f && target <= a->max_fps + 0.5f;
  const bool b_ok = b_valid && target >= b->min_fps - 0.5f && target <= b->max_fps + 0.5f;
  if (a_ok != b_ok) return a_ok ? 1 : -1;
  if (!a_ok) {
    const float a_d = !a_valid ? HUGE_VALF : (target > a->max_fps ? target - a->max_fps : a->min_fps - target);
    const float b_d = !b_valid ? HUGE_VALF : (target > b->max_fps ? target - b->max_fps : b->min_fps - target);
    if (a_d != b_d) return a_d < b_d ? 1 : -1;
  }
  return 0;
}

static int nv_compare_apple_candidates(
    const NvCameraAppleFormatCandidate* a,
    const NvCameraAppleFormatCandidate* b,
    bool want_hdr,
    float eff_fps,
    const NvHybridCameraConstraint* constraints,
    size_t constraint_count) {
  for (size_t i = 0u; i < constraint_count; ++i) {
    const NvHybridCameraConstraint* c = &constraints[i];
    int cmp = 0;
    switch (c->kind) {
      case NV_HYBRID_CAMERA_CONSTRAINT_KIND_PHOTO_RESOLUTION: {
        uint32_t aw = 0u, ah = 0u, bw = 0u, bh = 0u;
        nv_best_photo_dim_for_cand(a, c->target_width, c->target_height, &aw, &ah);
        nv_best_photo_dim_for_cand(b, c->target_width, c->target_height, &bw, &bh);
        cmp = nv_compare_res_match(aw, ah, bw, bh, c->target_width, c->target_height);
        break;
      }
      case NV_HYBRID_CAMERA_CONSTRAINT_KIND_VIDEO_RESOLUTION:
        cmp = nv_compare_res_match(
            a->video_width, a->video_height, b->video_width, b->video_height,
            c->target_width, c->target_height);
        break;
      case NV_HYBRID_CAMERA_CONSTRAINT_KIND_FPS:
        cmp = nv_compare_fps_match(a, b, c->target_fps);
        if (cmp == 0 && a->max_fps != b->max_fps) cmp = a->max_fps > b->max_fps ? 1 : -1;
        break;
      case NV_HYBRID_CAMERA_CONSTRAINT_KIND_VIDEO_HDR:
      case NV_HYBRID_CAMERA_CONSTRAINT_KIND_PHOTO_HDR:
        if (c->target_bool) {
          const int a_h = nv_fourcc_is_10bit(a->fourcc) ? 2 : (a->is_video_hdr ? 1 : 0);
          const int b_h = nv_fourcc_is_10bit(b->fourcc) ? 2 : (b->is_video_hdr ? 1 : 0);
          if (a_h != b_h) cmp = a_h > b_h ? 1 : -1;
        }
        break;
      default:
        break;
    }
    if (cmp != 0) return cmp;
  }

  if (want_hdr) {
    const int a_h = nv_fourcc_is_10bit(a->fourcc) ? 2 : (a->is_video_hdr ? 1 : 0);
    const int b_h = nv_fourcc_is_10bit(b->fourcc) ? 2 : (b->is_video_hdr ? 1 : 0);
    if (a_h != b_h) return a_h > b_h ? 1 : -1;
  }
  const int fcmp = nv_compare_fps_match(a, b, eff_fps);
  if (fcmp != 0) return fcmp;

  const uint8_t a_tier = nv_fourcc_native_tier(a->fourcc, want_hdr);
  const uint8_t b_tier = nv_fourcc_native_tier(b->fourcc, want_hdr);
  if (a_tier != b_tier) return a_tier > b_tier ? 1 : -1;

  const uint64_t a_area = (uint64_t)a->video_width * (uint64_t)a->video_height;
  const uint64_t b_area = (uint64_t)b->video_width * (uint64_t)b->video_height;
  if (a_area != b_area) return a_area > b_area ? 1 : -1;

  if (a->max_fps != b->max_fps) return a->max_fps > b->max_fps ? 1 : -1;
  return 0;
}

size_t nv_camera_apple_select_format_candidate(
    const NvCameraAppleFormatCandidate* cands,
    size_t count,
    bool want_multi_cam,
    bool want_hdr,
    float target_fps,
    const NvHybridCameraConstraint* constraints,
    size_t constraint_count) {
  if (cands == NULL || count == 0u) return SIZE_MAX;
  const float eff_fps = (isfinite(target_fps) && target_fps > 0.0f) ? target_fps : 30.0f;
  size_t best = SIZE_MAX;
  for (size_t i = 0u; i < count; ++i) {
    if (want_multi_cam && !cands[i].is_multi_cam_supported) continue;
    if (best == SIZE_MAX ||
        nv_compare_apple_candidates(
            &cands[i], &cands[best], want_hdr, eff_fps, constraints, constraint_count) > 0) {
      best = i;
    }
  }
  return best;
}

void nv_camera_apple_clamp_frame_duration(
    float target_fps, int64_t min_val, int32_t min_scale,
    int64_t max_val, int32_t max_scale, int64_t* out_val, int32_t* out_scale) {
  const int32_t fps_i =
      (isfinite(target_fps) && target_fps > 0.0f && target_fps <= 10000.0f)
          ? (int32_t)lroundf(target_fps)
          : 30;
  CMTime dur = CMTimeMake(1, fps_i > 0 ? fps_i : 30);
  if (min_scale > 0 && min_val > 0) {
    const CMTime min_dur = CMTimeMake(min_val, min_scale);
    if (CMTimeCompare(dur, min_dur) < 0) dur = min_dur;
  }
  if (max_scale > 0 && max_val > 0) {
    const CMTime max_dur = CMTimeMake(max_val, max_scale);
    if (CMTimeCompare(dur, max_dur) > 0) dur = max_dur;
  }
  if (out_val != NULL) *out_val = dur.value;
  if (out_scale != NULL) *out_scale = dur.timescale;
}

#if NV_CAMERA_APPLE_HAS_AVCAPTURE

AVCaptureDevice* nv_cam_apple_select_device(
    const NvHybridCameraSessionConfigDecodeView* cfg,
    NvCameraAppleContinuityLens* out_continuity_lens) {
  if (out_continuity_lens != NULL) *out_continuity_lens = NV_CAMERA_APPLE_CONTINUITY_LENS_NONE;
  if (cfg->device_id.len > 0u) {
    size_t base_len = 0u;
    const NvCameraAppleContinuityLens id_lens = nv_camera_apple_parse_continuity_device_id(
        (const char*)cfg->device_id.ptr, cfg->device_id.len, &base_len);
    NSString* uid = nv_cam_apple_nsstring_from_view(
        nv_c11_str_view_len((const char*)cfg->device_id.ptr, base_len));
    AVCaptureDevice* exact = uid.length > 0u ? [AVCaptureDevice deviceWithUniqueID:uid] : nil;
    if (exact != nil) {
      const bool supports_cc = nv_cam_apple_device_supports_continuity_lens_switch(exact);
      if (id_lens != NV_CAMERA_APPLE_CONTINUITY_LENS_NONE && !supports_cc) {
        return nil;
      }
      if (supports_cc && out_continuity_lens != NULL) {
        *out_continuity_lens = nv_camera_apple_resolve_continuity_lens(id_lens, cfg->lens_kind);
      }
      return exact;
    }
    if (id_lens != NV_CAMERA_APPLE_CONTINUITY_LENS_NONE) {
      return nil;
    }
  }
  NSArray<AVCaptureDevice*>* devices = nv_cam_apple_all_devices();
  for (AVCaptureDevice* dev in devices) {
    if (nv_cam_apple_device_position(dev) != cfg->position) continue;
    const bool supports_cc = nv_cam_apple_device_supports_continuity_lens_switch(dev);
    const bool lens_match =
        nv_cam_apple_device_lens_kind(dev) == cfg->lens_kind ||
        (supports_cc &&
         (cfg->lens_kind == NV_HYBRID_CAMERA_LENS_KIND_WIDE ||
          cfg->lens_kind == NV_HYBRID_CAMERA_LENS_KIND_ULTRA_WIDE));
    if (lens_match) {
      if (supports_cc && out_continuity_lens != NULL) {
        *out_continuity_lens = nv_camera_apple_resolve_continuity_lens(
            NV_CAMERA_APPLE_CONTINUITY_LENS_NONE, cfg->lens_kind);
      }
      return dev;
    }
  }
  for (AVCaptureDevice* dev in devices) {
    if (nv_cam_apple_device_position(dev) == cfg->position) {
      if (nv_cam_apple_device_supports_continuity_lens_switch(dev) && out_continuity_lens != NULL) {
        *out_continuity_lens = nv_camera_apple_resolve_continuity_lens(
            NV_CAMERA_APPLE_CONTINUITY_LENS_NONE, cfg->lens_kind);
      }
      return dev;
    }
  }
  AVCaptureDevice* fallback = devices.firstObject;
  if (fallback != nil && nv_cam_apple_device_supports_continuity_lens_switch(fallback) &&
      out_continuity_lens != NULL) {
    *out_continuity_lens = nv_camera_apple_resolve_continuity_lens(
        NV_CAMERA_APPLE_CONTINUITY_LENS_NONE, cfg->lens_kind);
  }
  return fallback;
}

NV_CAMERA_APPLE_AVCAPTURE_API
static AVCaptureDeviceFormat* nv_select_ranked_format(
    AVCaptureDevice* dev, const NvHybridCameraSessionConfigDecodeView* cfg) {
  NSArray<AVCaptureDeviceFormat*>* fmts = dev.formats;
  const NSUInteger n = fmts.count;
  if (n == 0u) return nil;

  NvHybridCameraConstraint constraints[16];
  const size_t c_len = nv_cam_apple_decode_constraints(cfg, constraints, 16u);

  /* Stack-only 1-pass tournament with 64-tier `supportedMaxPhotoDimensions` parity and 0 allocs. */
  NvHybridCameraDimensions best_dims[64];
  NvHybridCameraDimensions cur_dims[64];
  NvCameraAppleFormatCandidate best_cand;
  memset(&best_cand, 0, sizeof(best_cand));
  NSUInteger best_idx = NSNotFound;

  for (NSUInteger i = 0u; i < n; ++i) {
    AVCaptureDeviceFormat* fmt = fmts[i];
    const CMVideoDimensions vdim = CMVideoFormatDescriptionGetDimensions(fmt.formatDescription);
    const uint32_t vw = vdim.width > 0 ? (uint32_t)vdim.width : 0u;
    const uint32_t vh = vdim.height > 0 ? (uint32_t)vdim.height : 0u;
    uint32_t pw = vw, ph = vh;
    const size_t pcount = nv_cam_apple_collect_supported_photo_dims(fmt, cur_dims, 64u, &pw, &ph);
    float min_fps = 0.0f, max_fps = 0.0f;
    for (AVFrameRateRange* range in fmt.videoSupportedFrameRateRanges) {
      const float rmin = (float)range.minFrameRate, rmax = (float)range.maxFrameRate;
      if (min_fps == 0.0f || rmin < min_fps) min_fps = rmin;
      if (rmax > max_fps) max_fps = rmax;
    }
    const FourCharCode sub = CMFormatDescriptionGetMediaSubType(fmt.formatDescription);
    NvCameraAppleFormatCandidate cur;
    cur.video_width = vw;
    cur.video_height = vh;
    cur.photo_width = pw;
    cur.photo_height = ph;
    cur.min_fps = min_fps;
    cur.max_fps = max_fps;
    cur.fourcc = (uint32_t)sub;
#if TARGET_OS_IOS
    cur.is_video_hdr = fmt.isVideoHDRSupported || nv_fourcc_is_10bit((uint32_t)sub);
    cur.is_multi_cam_supported = fmt.isMultiCamSupported ? true : false;
#else
    cur.is_video_hdr = nv_fourcc_is_10bit((uint32_t)sub);
    cur.is_multi_cam_supported = true;
#endif
    cur.supported_photo_dims = pcount > 0u ? cur_dims : NULL;
    cur.supported_photo_dims_len = pcount;

    if (cfg->enable_multi_cam && !cur.is_multi_cam_supported) continue;
    bool take = (best_idx == NSNotFound);
    if (!take) {
      NvCameraAppleFormatCandidate pair[2] = {best_cand, cur};
      const size_t w = nv_camera_apple_select_format_candidate(
          pair, 2u, cfg->enable_multi_cam, cfg->enable_hdr, cfg->target_fps, constraints, c_len);
      take = (w == 1u);
    }
    if (take) {
      best_idx = i;
      best_cand = cur;
      if (pcount > 0u) {
        memcpy(best_dims, cur_dims, pcount * sizeof(NvHybridCameraDimensions));
        best_cand.supported_photo_dims = best_dims;
      } else {
        best_cand.supported_photo_dims = NULL;
      }
    }
  }
  return best_idx != NSNotFound ? fmts[best_idx] : nil;
}

#if TARGET_OS_OSX
static void nv_reapply_desired_format_locked(
    AVCaptureDevice* dev,
    AVCaptureDeviceFormat* desired_format,
    bool has_frame_dur,
    CMTime frame_dur) {
  if (desired_format != nil && dev.activeFormat != desired_format &&
      [dev.formats containsObject:desired_format]) {
    dev.activeFormat = desired_format;
  }
  AVCaptureDeviceFormat* liveFmt = dev.activeFormat;
  if (has_frame_dur && CMTIME_IS_VALID(frame_dur) && liveFmt != nil &&
      (desired_format == nil || [liveFmt isEqual:desired_format])) {
    for (AVFrameRateRange* range in liveFmt.videoSupportedFrameRateRanges) {
      if (CMTimeCompare(frame_dur, range.minFrameDuration) >= 0 &&
          CMTimeCompare(frame_dur, range.maxFrameDuration) <= 0) {
        dev.activeVideoMinFrameDuration = frame_dur;
        dev.activeVideoMaxFrameDuration = frame_dur;
        break;
      }
    }
  }
}
#endif

void nv_cam_apple_commit_config_preserving_format(
    AVCaptureSession* cs,
    AVCaptureDevice* dev,
    AVCaptureDeviceFormat* desired_format,
    bool has_frame_dur,
    CMTime frame_dur) {
#if TARGET_OS_OSX
  /* macOS lacks `AVCaptureSessionPresetInputPriority`: holding `[dev lockForConfiguration:]` across
   * `commitConfiguration` prevents `AVCaptureSession` from resetting `activeFormat` to the preset. */
  const bool locked = (dev != nil && [dev lockForConfiguration:nil]);
  if (locked) {
    nv_reapply_desired_format_locked(dev, desired_format, has_frame_dur, frame_dur);
  }
  [cs commitConfiguration];
  if (locked) {
    [dev unlockForConfiguration];
  }
#else
  (void)dev;
  (void)desired_format;
  (void)has_frame_dur;
  (void)frame_dur;
  [cs commitConfiguration];
#endif
}

void nv_cam_apple_commit_and_reconcile_config(
    AVCaptureSession* cs,
    AVCaptureDevice* dev,
    AVCaptureDeviceFormat* desired_format,
    bool has_frame_dur,
    CMTime frame_dur,
    AVCapturePhotoOutput* photoOutput,
    uint32_t desired_max_w,
    uint32_t desired_max_h,
    uint32_t* out_w,
    uint32_t* out_h) {
  nv_cam_apple_commit_config_preserving_format(cs, dev, desired_format, has_frame_dur, frame_dur);
  AVCaptureDeviceFormat* liveFmt = (dev != nil) ? dev.activeFormat : nil;
  if (liveFmt != nil) {
    const CMVideoDimensions adim = CMVideoFormatDescriptionGetDimensions(liveFmt.formatDescription);
    if (adim.width > 0 && adim.height > 0) {
      if (out_w != NULL) *out_w = (uint32_t)adim.width;
      if (out_h != NULL) *out_h = (uint32_t)adim.height;
    }
  }
  if (cs != nil && cs.isRunning && photoOutput != nil) {
    nv_cam_apple_reconcile_photo_output_dims(cs, dev, photoOutput, desired_max_w, desired_max_h);
  }
}

void nv_cam_apple_reconcile_photo_output_dims(
    AVCaptureSession* cs,
    AVCaptureDevice* dev,
    AVCapturePhotoOutput* photoOutput,
    uint32_t desired_max_w,
    uint32_t desired_max_h) {
  if (cs == nil || dev == nil || photoOutput == nil) return;
  AVCaptureDeviceFormat* liveFmt = dev.activeFormat;
  if (liveFmt == nil) return;
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvHybridCameraDimensions live[64];
    const size_t n = nv_cam_apple_collect_supported_photo_dims(liveFmt, live, 64u, NULL, NULL);
    if (n == 0u) return;
    const CMVideoDimensions curOut = photoOutput.maxPhotoDimensions;
    for (size_t i = 0u; i < n; ++i) {
      if ((int32_t)live[i].width == curOut.width && (int32_t)live[i].height == curOut.height) {
        return;
      }
    }
    const NvHybridCameraDimensions req = {desired_max_w, desired_max_h};
    const NvHybridCameraDimensions resolved = nv_camera_apple_resolve_max_photo_dims(
        live, n, desired_max_w > 0u && desired_max_h > 0u, req, 0u, 0u);
    if (resolved.width > 0u && resolved.height > 0u) {
      [cs beginConfiguration];
      CMVideoDimensions cmDim = {(int32_t)resolved.width, (int32_t)resolved.height};
      photoOutput.maxPhotoDimensions = cmDim;
      nv_cam_apple_commit_config_preserving_format(cs, dev, liveFmt, false, kCMTimeInvalid);
    }
  }
}

void nv_cam_apple_start_running_preserving_format(NvCameraAppleSessionObj* session) {
  if (session == nil) return;
  os_unfair_lock_lock(&session->_stateLock);
  AVCaptureSession* cs = session.captureSession;
  AVCaptureDevice* dev = session.videoDevice;
  AVCaptureDeviceFormat* desiredFmt = session.desiredFormat;
  const bool hasDur = session.hasDesiredFrameDuration;
  const CMTime dur = session.desiredFrameDuration;
  AVCapturePhotoOutput* photoOut = session.photoOutput;
  const uint32_t desiredMaxW = session.maxPhotoWidth;
  const uint32_t desiredMaxH = session.maxPhotoHeight;
  os_unfair_lock_unlock(&session->_stateLock);
  if (cs == nil || cs.isRunning) return;

#if TARGET_OS_OSX
  const bool locked = (dev != nil && [dev lockForConfiguration:nil]);
  if (locked) {
    nv_reapply_desired_format_locked(dev, desiredFmt, hasDur, dur);
  }
  [cs startRunning];
  if (locked) {
    [dev unlockForConfiguration];
  }
#else
  (void)desiredFmt;
  (void)hasDur;
  (void)dur;
  [cs startRunning];
#endif

  AVCaptureDeviceFormat* liveFmt = (dev != nil) ? dev.activeFormat : nil;
  if (liveFmt == nil) return;
  const CMVideoDimensions adim = CMVideoFormatDescriptionGetDimensions(liveFmt.formatDescription);
  if (adim.width > 0 && adim.height > 0) {
    os_unfair_lock_lock(&session->_stateLock);
    session.activeWidth = (uint32_t)adim.width;
    session.activeHeight = (uint32_t)adim.height;
    os_unfair_lock_unlock(&session->_stateLock);
  }
  nv_cam_apple_reconcile_photo_output_dims(cs, dev, photoOut, desiredMaxW, desiredMaxH);
}

int32_t nv_cam_apple_apply_device_format_and_controls(
    AVCaptureDevice* dev,
    const NvHybridCameraSessionConfigDecodeView* cfg,
    uint32_t* out_w,
    uint32_t* out_h,
    bool* out_hdr_active,
    AVCaptureDeviceFormat* __strong* out_desired_format,
    bool* out_has_frame_dur,
    CMTime* out_frame_dur) {
  if (out_hdr_active != NULL) *out_hdr_active = false;
  if (out_desired_format != NULL) *out_desired_format = nil;
  if (out_has_frame_dur != NULL) *out_has_frame_dur = false;
  if (out_frame_dur != NULL) *out_frame_dur = kCMTimeInvalid;
  NSError* lockErr = nil;
  if (![dev lockForConfiguration:&lockErr]) {
    return NV_MOD_IO_ERROR;
  }
  if (cfg->has_format_id) {
    NSArray<AVCaptureDeviceFormat*>* fmts = dev.formats;
    if (cfg->format_id == 0u || (NSUInteger)(cfg->format_id - 1u) >= fmts.count) {
      [dev unlockForConfiguration];
      return NV_MOD_NOT_FOUND;
    }
    dev.activeFormat = fmts[(NSUInteger)(cfg->format_id - 1u)];
  } else {
    AVCaptureDeviceFormat* ranked = nv_select_ranked_format(dev, cfg);
    if (ranked != nil) {
      dev.activeFormat = ranked;
    }
  }
  if (out_desired_format != NULL) *out_desired_format = dev.activeFormat;
#if TARGET_OS_IOS
  if (dev.activeFormat.isVideoHDRSupported) {
    dev.automaticallyAdjustsVideoHDREnabled = NO;
    dev.videoHDREnabled = cfg->enable_hdr ? YES : NO;
    if (out_hdr_active != NULL) *out_hdr_active = cfg->enable_hdr;
  }
#else
  if (cfg->enable_hdr) {
    const FourCharCode sub = CMFormatDescriptionGetMediaSubType(dev.activeFormat.formatDescription);
    if (out_hdr_active != NULL && nv_fourcc_is_10bit((uint32_t)sub)) {
      *out_hdr_active = true;
    }
  }
#endif
  if (isfinite(cfg->target_fps) && cfg->target_fps > 0.0f && cfg->target_fps <= 10000.0f) {
    for (AVFrameRateRange* range in dev.activeFormat.videoSupportedFrameRateRanges) {
      if ((double)cfg->target_fps >= range.minFrameRate - 0.5 &&
          (double)cfg->target_fps <= range.maxFrameRate + 0.5) {
        int64_t dv = 0;
        int32_t ds = 0;
        nv_camera_apple_clamp_frame_duration(
            cfg->target_fps,
            range.minFrameDuration.value, range.minFrameDuration.timescale,
            range.maxFrameDuration.value, range.maxFrameDuration.timescale,
            &dv, &ds);
        const CMTime dur = CMTimeMake(dv, ds);
        dev.activeVideoMinFrameDuration = dur;
        dev.activeVideoMaxFrameDuration = dur;
        if (out_has_frame_dur != NULL) *out_has_frame_dur = true;
        if (out_frame_dur != NULL) *out_frame_dur = dur;
        break;
      }
    }
  }
#if TARGET_OS_IOS
  if (isfinite(cfg->zoom) && cfg->zoom > 0.0f) {
    if (dev.isRampingVideoZoom) [dev cancelVideoZoomRamp];
    dev.videoZoomFactor = nv_cam_apple_clamp_zoom_for_device(dev, cfg->zoom);
  }
#endif
  if (dev.hasTorch) {
    AVCaptureTorchMode tm = AVCaptureTorchModeOff;
    if (cfg->torch == NV_HYBRID_CAMERA_TORCH_MODE_ON) tm = AVCaptureTorchModeOn;
    else if (cfg->torch == NV_HYBRID_CAMERA_TORCH_MODE_AUTO) tm = AVCaptureTorchModeAuto;
    if ([dev isTorchModeSupported:tm]) dev.torchMode = tm;
  }
  [dev unlockForConfiguration];

  CMVideoDimensions dim = CMVideoFormatDescriptionGetDimensions(dev.activeFormat.formatDescription);
  *out_w = dim.width > 0 ? (uint32_t)dim.width : 1280u;
  *out_h = dim.height > 0 ? (uint32_t)dim.height : 720u;
  return NV_MOD_OK;
}

#endif /* NV_CAMERA_APPLE_HAS_AVCAPTURE */
