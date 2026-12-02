/* `AVCaptureDevice` & `AVCaptureDeviceFormat` selection (HDR, high-FPS, multi-cam filtering)
 * and initial device configuration controls (FPS, zoom, torch). */
#import "nve_camera_apple_internal.h"

#include <math.h>

AVCaptureDevice* nve_cam_apple_select_device(const NveHybridCameraSessionConfigDecodeView* cfg) {
  if (cfg->device_id.len > 0u) {
    NSString* uid = nve_cam_apple_nsstring_from_view(cfg->device_id);
    AVCaptureDevice* exact = [AVCaptureDevice deviceWithUniqueID:uid];
    if (exact != nil) return exact;
  }
  NSArray<AVCaptureDevice*>* devices = nve_cam_apple_all_devices();
  for (AVCaptureDevice* dev in devices) {
    if (nve_cam_apple_device_position(dev) == cfg->position &&
        nve_cam_apple_device_lens_kind(dev) == cfg->lens_kind) {
      return dev;
    }
  }
  for (AVCaptureDevice* dev in devices) {
    if (nve_cam_apple_device_position(dev) == cfg->position) {
      return dev;
    }
  }
  return devices.firstObject;
}

static AVCaptureDeviceFormat* nve_select_auto_format(
    AVCaptureDevice* dev, const NveHybridCameraSessionConfigDecodeView* cfg) {
  const bool want_hdr = cfg->enable_hdr;
  const bool want_high_fps = isfinite(cfg->target_fps) && cfg->target_fps > 60.0f;
  const bool want_multi_cam = cfg->enable_multi_cam;
  if (!want_hdr && !want_high_fps && !want_multi_cam) return nil;

  AVCaptureDeviceFormat* best = nil;
  bool best_is_10bit = false;
  uint64_t best_area = 0u;
  double best_max_fps = 0.0;
  for (AVCaptureDeviceFormat* fmt in dev.formats) {
#if TARGET_OS_IOS
    if (want_multi_cam && !fmt.isMultiCamSupported) {
      continue;
    }
#endif
    const FourCharCode sub = CMFormatDescriptionGetMediaSubType(fmt.formatDescription);
    const bool is_10bit = (sub == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange ||
                           sub == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange);
    if (want_hdr) {
      bool hdr_ok = is_10bit;
#if TARGET_OS_IOS
      if (fmt.isVideoHDRSupported) hdr_ok = true;
#endif
      if (!hdr_ok) continue;
    }
    double max_fps = 0.0;
    bool fps_ok = !want_high_fps;
    for (AVFrameRateRange* range in fmt.videoSupportedFrameRateRanges) {
      if (range.maxFrameRate > max_fps) max_fps = range.maxFrameRate;
      if (want_high_fps && (double)cfg->target_fps >= range.minFrameRate &&
          (double)cfg->target_fps <= range.maxFrameRate) {
        fps_ok = true;
      }
    }
    if (!fps_ok) continue;
    const CMVideoDimensions dim = CMVideoFormatDescriptionGetDimensions(fmt.formatDescription);
    const uint64_t area = (dim.width > 0 && dim.height > 0)
                              ? (uint64_t)dim.width * (uint64_t)dim.height
                              : 0u;
    const bool better_hdr_tier = (want_hdr && is_10bit && !best_is_10bit);
    const bool same_hdr_tier = (!want_hdr || is_10bit == best_is_10bit);
    if (best == nil || better_hdr_tier ||
        (same_hdr_tier && (area > best_area || (area == best_area && max_fps > best_max_fps)))) {
      best = fmt;
      best_is_10bit = is_10bit;
      best_area = area;
      best_max_fps = max_fps;
    }
  }
  return best;
}

int32_t nve_cam_apple_apply_device_format_and_controls(
    AVCaptureDevice* dev,
    const NveHybridCameraSessionConfigDecodeView* cfg,
    uint32_t* out_w,
    uint32_t* out_h,
    bool* out_hdr_active) {
  if (out_hdr_active != NULL) *out_hdr_active = false;
  NSError* lockErr = nil;
  if (![dev lockForConfiguration:&lockErr]) {
    return NVE_MOD_IO_ERROR;
  }
  if (cfg->has_format_id && cfg->format_id > 0u) {
    NSArray<AVCaptureDeviceFormat*>* fmts = dev.formats;
    const NSUInteger idx = (NSUInteger)(cfg->format_id - 1u);
    if (idx < fmts.count) {
      dev.activeFormat = fmts[idx];
    }
  } else {
    AVCaptureDeviceFormat* autoFmt = nve_select_auto_format(dev, cfg);
    if (autoFmt != nil) {
      dev.activeFormat = autoFmt;
    }
  }
#if TARGET_OS_IOS
  if (dev.activeFormat.isVideoHDRSupported) {
    dev.automaticallyAdjustsVideoHDREnabled = NO;
    dev.videoHDREnabled = cfg->enable_hdr ? YES : NO;
    if (out_hdr_active != NULL) *out_hdr_active = cfg->enable_hdr;
  }
#else
  if (cfg->enable_hdr) {
    const FourCharCode sub = CMFormatDescriptionGetMediaSubType(dev.activeFormat.formatDescription);
    if (out_hdr_active != NULL &&
        (sub == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange ||
         sub == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange)) {
      *out_hdr_active = true;
    }
  }
#endif
  if (isfinite(cfg->target_fps) && cfg->target_fps > 0.0f && cfg->target_fps <= 10000.0f) {
    const int32_t fps_i = (int32_t)lroundf(cfg->target_fps);
    if (fps_i > 0) {
      for (AVFrameRateRange* range in dev.activeFormat.videoSupportedFrameRateRanges) {
        if ((double)cfg->target_fps >= range.minFrameRate &&
            (double)cfg->target_fps <= range.maxFrameRate) {
          const CMTime dur = CMTimeMake(1, fps_i);
          dev.activeVideoMinFrameDuration = dur;
          dev.activeVideoMaxFrameDuration = dur;
          break;
        }
      }
    }
  }
#if TARGET_OS_IOS
  if (isfinite(cfg->zoom) && cfg->zoom > 0.0f) {
    if (dev.isRampingVideoZoom) {
      [dev cancelVideoZoomRamp];
    }
    dev.videoZoomFactor = nve_cam_apple_clamp_zoom_for_device(dev, cfg->zoom);
  }
#endif
  if (dev.hasTorch) {
    AVCaptureTorchMode tm = AVCaptureTorchModeOff;
    if (cfg->torch == NVE_HYBRID_CAMERA_TORCH_MODE_ON) tm = AVCaptureTorchModeOn;
    else if (cfg->torch == NVE_HYBRID_CAMERA_TORCH_MODE_AUTO) tm = AVCaptureTorchModeAuto;
    if ([dev isTorchModeSupported:tm]) {
      dev.torchMode = tm;
    }
  }
  [dev unlockForConfiguration];

  CMVideoDimensions dim = CMVideoFormatDescriptionGetDimensions(dev.activeFormat.formatDescription);
  *out_w = dim.width > 0 ? (uint32_t)dim.width : 1280u;
  *out_h = dim.height > 0 ? (uint32_t)dim.height : 720u;
  return NVE_MOD_OK;
}
