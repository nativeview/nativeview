/* macOS Continuity Camera lens-switch protocol (`Main` / `Wide` vs `Ultra-Wide`) via
 * `AVCaptureDevice` proprietary-defaults class methods (`settingEntity:@"ControlCenterModules"`
 * for live mid-stream switching without `AVCaptureSession` restart).
 *
 * Strictly gated to `TARGET_OS_OSX`: iOS builds compile zero private selectors. */
#import "internal.h"

#include <math.h>
#include <string.h>

#if TARGET_OS_OSX
#import <objc/message.h>
#endif

static const char kNvLensSuffixWide[] = "#nv-lens=wide";
static const char kNvLensSuffixUltraWide[] = "#nv-lens=ultrawide";

static bool nv_mem_ends_with(const char* ptr, size_t len, const char* suffix, size_t suffix_len) {
  return len > suffix_len && memcmp(ptr + (len - suffix_len), suffix, suffix_len) == 0;
}

NvCameraAppleContinuityLens nv_camera_apple_parse_continuity_device_id(
    const char* device_id_ptr,
    size_t device_id_len,
    size_t* out_base_len) {
  if (out_base_len != NULL) *out_base_len = 0u;
  if (device_id_ptr == NULL || device_id_len == 0u) {
    return NV_CAMERA_APPLE_CONTINUITY_LENS_NONE;
  }
  const size_t wide_len = sizeof(kNvLensSuffixWide) - 1u;
  if (nv_mem_ends_with(device_id_ptr, device_id_len, kNvLensSuffixWide, wide_len)) {
    if (out_base_len != NULL) *out_base_len = device_id_len - wide_len;
    return NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE;
  }
  const size_t uw_len = sizeof(kNvLensSuffixUltraWide) - 1u;
  if (nv_mem_ends_with(device_id_ptr, device_id_len, kNvLensSuffixUltraWide, uw_len)) {
    if (out_base_len != NULL) *out_base_len = device_id_len - uw_len;
    return NV_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE;
  }
  if (out_base_len != NULL) *out_base_len = device_id_len;
  return NV_CAMERA_APPLE_CONTINUITY_LENS_NONE;
}

NvCameraAppleContinuityLens nv_camera_apple_resolve_continuity_lens(
    NvCameraAppleContinuityLens id_lens,
    NvHybridCameraLensKind config_lens_kind) {
  if (id_lens == NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE ||
      id_lens == NV_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE) {
    return id_lens;
  }
  if (config_lens_kind == NV_HYBRID_CAMERA_LENS_KIND_WIDE) {
    return NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE;
  }
  if (config_lens_kind == NV_HYBRID_CAMERA_LENS_KIND_ULTRA_WIDE) {
    return NV_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE;
  }
  return NV_CAMERA_APPLE_CONTINUITY_LENS_NONE;
}

const char* nv_cam_apple_continuity_lens_suffix(NvCameraAppleContinuityLens lens) {
  if (lens == NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE) return kNvLensSuffixWide;
  if (lens == NV_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE) return kNvLensSuffixUltraWide;
  return "";
}

#if TARGET_OS_OSX && NV_ALLOW_PRIVATE_APIS

static NSString* const kNvContinuitySettingEntity = @"ControlCenterModules";

static SEL nv_sel_set_cs_type(void) {
  return sel_registerName("setCenterStageDeviceType:settingEntity:deviceID:");
}

static SEL nv_sel_get_cs_type(void) {
  return sel_registerName("centerStageDeviceTypeForDeviceID:");
}

static SEL nv_sel_set_fov_wide(void) {
  return sel_registerName("setCenterStageFieldOfViewRestrictedToWide:settingEntity:deviceID:");
}

static SEL nv_sel_get_fov_wide(void) {
  return sel_registerName("centerStageFieldOfViewRestrictedToWideForDeviceID:");
}

bool nv_camera_apple_continuity_lens_supported(void) {
  if (!nv_private_apis_allowed()) return false;
  Class cls = [AVCaptureDevice class];
  return ([cls respondsToSelector:nv_sel_set_cs_type()] ||
          [cls respondsToSelector:nv_sel_set_fov_wide()])
             ? true
             : false;
}

bool nv_cam_apple_device_supports_continuity_lens_switch(AVCaptureDevice* dev) {
  if (dev == nil || !nv_camera_apple_continuity_lens_supported()) return false;
  bool is_cc = false;
  if (@available(macOS 13.0, *)) {
    if ([dev.deviceType isEqualToString:AVCaptureDeviceTypeDeskViewCamera]) return false;
    is_cc = dev.isContinuityCamera ? true : false;
  }
  if (!is_cc) return false;

  SEL zoomConstantsSel = sel_registerName("zoomFactorConstantsByManualFramingDeviceType");
  if ([dev respondsToSelector:zoomConstantsSel]) {
    id raw = ((id(*)(id, SEL))objc_msgSend)(dev, zoomConstantsSel);
    if ([raw isKindOfClass:[NSDictionary class]]) {
      NSDictionary* dict = (NSDictionary*)raw;
      if (dict.count > 0u) {
        const bool has_wide = (dict[@"1"] != nil || dict[@(1)] != nil);
        const bool has_uw = (dict[@"2"] != nil || dict[@(2)] != nil);
        return has_wide && has_uw;
      }
    }
  }
  if (@available(macOS 12.3, *)) {
    for (AVCaptureDeviceFormat* fmt in dev.formats) {
      if (fmt.isCenterStageSupported) return true;
    }
  }
  return false;
}

bool nv_cam_apple_continuity_set_lens_ns(NSString* unique_id, NvCameraAppleContinuityLens lens) {
  if (!nv_private_apis_allowed() || unique_id.length == 0u) return false;
  if (lens != NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE &&
      lens != NV_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE) {
    return false;
  }
  Class cls = [AVCaptureDevice class];
  SEL setType = nv_sel_set_cs_type();
  if ([cls respondsToSelector:setType]) {
    ((void (*)(id, SEL, NSInteger, id, id))objc_msgSend)(
        (id)cls, setType, (NSInteger)lens, kNvContinuitySettingEntity, unique_id);
    return true;
  }
  SEL setWide = nv_sel_set_fov_wide();
  if ([cls respondsToSelector:setWide]) {
    const BOOL restricted = (lens == NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE) ? YES : NO;
    ((void (*)(id, SEL, BOOL, id, id))objc_msgSend)(
        (id)cls, setWide, restricted, kNvContinuitySettingEntity, unique_id);
    return true;
  }
  return false;
}

NvCameraAppleContinuityLens nv_cam_apple_continuity_get_lens_ns(NSString* unique_id) {
  if (!nv_private_apis_allowed() || unique_id.length == 0u) return NV_CAMERA_APPLE_CONTINUITY_LENS_NONE;
  Class cls = [AVCaptureDevice class];
  SEL getType = nv_sel_get_cs_type();
  if ([cls respondsToSelector:getType]) {
    const NSInteger v = ((NSInteger(*)(id, SEL, id))objc_msgSend)((id)cls, getType, unique_id);
    if (v == 1) return NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE;
    if (v == 2) return NV_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE;
    return NV_CAMERA_APPLE_CONTINUITY_LENS_NONE;
  }
  SEL getWide = nv_sel_get_fov_wide();
  if ([cls respondsToSelector:getWide]) {
    const BOOL w = ((BOOL(*)(id, SEL, id))objc_msgSend)((id)cls, getWide, unique_id);
    return w ? NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE : NV_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE;
  }
  return NV_CAMERA_APPLE_CONTINUITY_LENS_NONE;
}

#else

bool nv_camera_apple_continuity_lens_supported(void) {
  return false;
}

#if NV_CAMERA_APPLE_HAS_AVCAPTURE
bool nv_cam_apple_device_supports_continuity_lens_switch(AVCaptureDevice* dev) {
  (void)dev;
  return false;
}
#endif

bool nv_cam_apple_continuity_set_lens_ns(NSString* unique_id, NvCameraAppleContinuityLens lens) {
  (void)unique_id;
  (void)lens;
  return false;
}

NvCameraAppleContinuityLens nv_cam_apple_continuity_get_lens_ns(NSString* unique_id) {
  (void)unique_id;
  return NV_CAMERA_APPLE_CONTINUITY_LENS_NONE;
}

#endif

static NSString* nv_base_uid_from_cstr(const char* device_id_utf8) {
  if (device_id_utf8 == NULL || device_id_utf8[0] == '\0') return nil;
  const size_t len = strlen(device_id_utf8);
  size_t base_len = 0u;
  (void)nv_camera_apple_parse_continuity_device_id(device_id_utf8, len, &base_len);
  if (base_len == 0u) return nil;
  return [[NSString alloc] initWithBytes:device_id_utf8
                                  length:(NSUInteger)base_len
                                encoding:NSUTF8StringEncoding];
}

NvCameraAppleContinuityLens nv_camera_apple_continuity_get_lens(const char* device_id_utf8) {
  @autoreleasepool {
    NSString* baseUid = nv_base_uid_from_cstr(device_id_utf8);
    if (baseUid == nil) return NV_CAMERA_APPLE_CONTINUITY_LENS_NONE;
    return nv_cam_apple_continuity_get_lens_ns(baseUid);
  }
}

int32_t nv_camera_apple_continuity_set_lens(
    const char* device_id_utf8,
    NvCameraAppleContinuityLens lens) {
  if (device_id_utf8 == NULL || device_id_utf8[0] == '\0' ||
      (lens != NV_CAMERA_APPLE_CONTINUITY_LENS_WIDE &&
       lens != NV_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE)) {
    return NV_MOD_INVALID_ARG;
  }
  @autoreleasepool {
    NSString* baseUid = nv_base_uid_from_cstr(device_id_utf8);
    if (baseUid == nil) return NV_MOD_INVALID_ARG;
    return nv_cam_apple_continuity_set_lens_ns(baseUid, lens) ? NV_MOD_OK : NV_MOD_UNSUPPORTED;
  }
}

#if NV_CAMERA_APPLE_HAS_AVCAPTURE
#if TARGET_OS_OSX
static bool nv_fps_matches(float a, float b) {
  const bool a_valid = isfinite(a) && a > 0.0f;
  const bool b_valid = isfinite(b) && b > 0.0f;
  if (!a_valid && !b_valid) return true;
  if (a_valid != b_valid) return false;
  return fabsf(a - b) < 0.01f;
}
#endif

static uint32_t nv_count_constraints(const NvHybridCameraSessionConfigDecodeView* cfg) {
  NvC11WireReader r;
  uint32_t total = 0u;
  return nv_hybrid_camera_camera_session_config_constraints_iter_init(cfg, &r, &total)
             ? total
             : UINT32_MAX;
}

void nv_cam_apple_record_session_topology_locked(
    NvCameraAppleSessionObj* session,
    const NvHybridCameraSessionConfigDecodeView* cfg) {
  session.configuredEnablePhoto = cfg->enable_photo;
  session.configuredEnableVideo = cfg->enable_video;
  session.configuredEnableAudio = cfg->enable_audio;
  session.configuredEnableFrameProcessor = cfg->enable_frame_processor;
  session.configuredEnableHdr = cfg->enable_hdr;
  session.configuredHasFormatId = cfg->has_format_id;
  session.configuredFormatId = cfg->has_format_id ? cfg->format_id : 0u;
  session.configuredConstraintCount = nv_count_constraints(cfg);
  session.configuredPhotoQualityPrioritization = cfg->photo_quality_prioritization;
  session.configuredHasMaxPhotoDims = cfg->has_max_photo_dimensions;
  session.configuredMaxPhotoW = cfg->has_max_photo_dimensions ? cfg->max_photo_dimensions.width : 0u;
  session.configuredMaxPhotoH = cfg->has_max_photo_dimensions ? cfg->max_photo_dimensions.height : 0u;
  session.configuredTargetFps = cfg->target_fps;
  session.configuredBarcodeEnabled = cfg->barcode_scan.enabled;
  session.configuredBarcodeFormatsMask = nv_cam_apple_barcode_formats_mask(&cfg->barcode_scan);
  session.configuredBarcodeThrottleMs = cfg->barcode_scan.throttle_ms;
}

bool nv_cam_apple_try_fast_continuity_lens_switch(
    NvCameraAppleSessionObj* session,
    AVCaptureDevice* dev,
    const NvHybridCameraSessionConfigDecodeView* cfg,
    NvCameraAppleContinuityLens target_lens,
    bool start_if_active) {
#if TARGET_OS_OSX
  if (!start_if_active || session == nil || dev == nil ||
      target_lens == NV_CAMERA_APPLE_CONTINUITY_LENS_NONE ||
      !nv_cam_apple_device_supports_continuity_lens_switch(dev)) {
    return false;
  }
  const uint32_t req_constraints = nv_count_constraints(cfg);
  os_unfair_lock_lock(&session->_stateLock);
  const bool same_topology =
      session.videoDevice == dev &&
      session.videoInput != nil &&
      session.configuredEnablePhoto == cfg->enable_photo &&
      session.configuredEnableVideo == cfg->enable_video &&
      session.configuredEnableAudio == cfg->enable_audio &&
      session.configuredEnableFrameProcessor == cfg->enable_frame_processor &&
      session.configuredEnableHdr == cfg->enable_hdr &&
      session.multiCamEnabled == cfg->enable_multi_cam &&
      session.configuredHasFormatId == cfg->has_format_id &&
      (!cfg->has_format_id || session.configuredFormatId == cfg->format_id) &&
      session.configuredConstraintCount == 0u && req_constraints == 0u &&
      session.configuredPhotoQualityPrioritization == cfg->photo_quality_prioritization &&
      session.configuredHasMaxPhotoDims == cfg->has_max_photo_dimensions &&
      (!cfg->has_max_photo_dimensions ||
       (session.configuredMaxPhotoW == cfg->max_photo_dimensions.width &&
        session.configuredMaxPhotoH == cfg->max_photo_dimensions.height)) &&
      nv_fps_matches(session.configuredTargetFps, cfg->target_fps) &&
      session.configuredBarcodeEnabled == cfg->barcode_scan.enabled &&
      (!cfg->barcode_scan.enabled ||
       (session.configuredBarcodeFormatsMask == nv_cam_apple_barcode_formats_mask(&cfg->barcode_scan) &&
        session.configuredBarcodeThrottleMs == cfg->barcode_scan.throttle_ms));
  AVCaptureSession* cs = session.captureSession;
  os_unfair_lock_unlock(&session->_stateLock);
  if (!same_topology || cs == nil) return false;

  if (!nv_cam_apple_continuity_set_lens_ns(dev.uniqueID, target_lens)) {
    return false;
  }
  if (dev.hasTorch && [dev lockForConfiguration:nil]) {
    AVCaptureTorchMode tm = AVCaptureTorchModeOff;
    if (cfg->torch == NV_HYBRID_CAMERA_TORCH_MODE_ON) tm = AVCaptureTorchModeOn;
    else if (cfg->torch == NV_HYBRID_CAMERA_TORCH_MODE_AUTO) tm = AVCaptureTorchModeAuto;
    if ([dev isTorchModeSupported:tm]) dev.torchMode = tm;
    [dev unlockForConfiguration];
  }
  os_unfair_lock_lock(&session->_stateLock);
  session->_active = cfg->active;
  os_unfair_lock_unlock(&session->_stateLock);

  if (cfg->active && !cs.isRunning) {
    nv_cam_apple_start_running_preserving_format(session);
  } else if (!cfg->active && cs.isRunning) {
    [cs stopRunning];
  }
  return true;
#else
  (void)session;
  (void)dev;
  (void)cfg;
  (void)target_lens;
  (void)start_if_active;
  return false;
#endif
}
#endif /* NV_CAMERA_APPLE_HAS_AVCAPTURE */
