/* macOS Continuity Camera lens-switch protocol (`Main` / `Wide` vs `Ultra-Wide`) via
 * `AVCaptureDevice` proprietary-defaults class methods (`settingEntity:@"ControlCenterModules"`
 * for live mid-stream switching without `AVCaptureSession` restart).
 *
 * Strictly gated to `TARGET_OS_OSX`: iOS builds compile zero private selectors. */
#import "nve_camera_apple_internal.h"

#include <math.h>
#include <string.h>

#if TARGET_OS_OSX
#import <objc/message.h>
#endif

static const char kNveLensSuffixWide[] = "#nve-lens=wide";
static const char kNveLensSuffixUltraWide[] = "#nve-lens=ultrawide";

static bool nve_mem_ends_with(const char* ptr, size_t len, const char* suffix, size_t suffix_len) {
  return len > suffix_len && memcmp(ptr + (len - suffix_len), suffix, suffix_len) == 0;
}

NveCameraAppleContinuityLens nve_camera_apple_parse_continuity_device_id(
    const char* device_id_ptr,
    size_t device_id_len,
    size_t* out_base_len) {
  if (out_base_len != NULL) *out_base_len = 0u;
  if (device_id_ptr == NULL || device_id_len == 0u) {
    return NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE;
  }
  const size_t wide_len = sizeof(kNveLensSuffixWide) - 1u;
  if (nve_mem_ends_with(device_id_ptr, device_id_len, kNveLensSuffixWide, wide_len)) {
    if (out_base_len != NULL) *out_base_len = device_id_len - wide_len;
    return NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE;
  }
  const size_t uw_len = sizeof(kNveLensSuffixUltraWide) - 1u;
  if (nve_mem_ends_with(device_id_ptr, device_id_len, kNveLensSuffixUltraWide, uw_len)) {
    if (out_base_len != NULL) *out_base_len = device_id_len - uw_len;
    return NVE_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE;
  }
  if (out_base_len != NULL) *out_base_len = device_id_len;
  return NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE;
}

NveCameraAppleContinuityLens nve_camera_apple_resolve_continuity_lens(
    NveCameraAppleContinuityLens id_lens,
    NveHybridCameraLensKind config_lens_kind) {
  if (id_lens == NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE ||
      id_lens == NVE_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE) {
    return id_lens;
  }
  if (config_lens_kind == NVE_HYBRID_CAMERA_LENS_KIND_WIDE) {
    return NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE;
  }
  if (config_lens_kind == NVE_HYBRID_CAMERA_LENS_KIND_ULTRA_WIDE) {
    return NVE_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE;
  }
  return NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE;
}

const char* nve_cam_apple_continuity_lens_suffix(NveCameraAppleContinuityLens lens) {
  if (lens == NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE) return kNveLensSuffixWide;
  if (lens == NVE_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE) return kNveLensSuffixUltraWide;
  return "";
}

#if TARGET_OS_OSX

static NSString* const kNveContinuitySettingEntity = @"ControlCenterModules";

static SEL nve_sel_set_cs_type(void) {
  return sel_registerName("setCenterStageDeviceType:settingEntity:deviceID:");
}

static SEL nve_sel_get_cs_type(void) {
  return sel_registerName("centerStageDeviceTypeForDeviceID:");
}

static SEL nve_sel_set_fov_wide(void) {
  return sel_registerName("setCenterStageFieldOfViewRestrictedToWide:settingEntity:deviceID:");
}

static SEL nve_sel_get_fov_wide(void) {
  return sel_registerName("centerStageFieldOfViewRestrictedToWideForDeviceID:");
}

bool nve_camera_apple_continuity_lens_supported(void) {
  Class cls = [AVCaptureDevice class];
  return ([cls respondsToSelector:nve_sel_set_cs_type()] ||
          [cls respondsToSelector:nve_sel_set_fov_wide()])
             ? true
             : false;
}

bool nve_cam_apple_device_supports_continuity_lens_switch(AVCaptureDevice* dev) {
  if (dev == nil || !nve_camera_apple_continuity_lens_supported()) return false;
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

bool nve_cam_apple_continuity_set_lens_ns(NSString* unique_id, NveCameraAppleContinuityLens lens) {
  if (unique_id.length == 0u) return false;
  if (lens != NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE &&
      lens != NVE_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE) {
    return false;
  }
  Class cls = [AVCaptureDevice class];
  SEL setType = nve_sel_set_cs_type();
  if ([cls respondsToSelector:setType]) {
    ((void (*)(id, SEL, NSInteger, id, id))objc_msgSend)(
        (id)cls, setType, (NSInteger)lens, kNveContinuitySettingEntity, unique_id);
    return true;
  }
  SEL setWide = nve_sel_set_fov_wide();
  if ([cls respondsToSelector:setWide]) {
    const BOOL restricted = (lens == NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE) ? YES : NO;
    ((void (*)(id, SEL, BOOL, id, id))objc_msgSend)(
        (id)cls, setWide, restricted, kNveContinuitySettingEntity, unique_id);
    return true;
  }
  return false;
}

NveCameraAppleContinuityLens nve_cam_apple_continuity_get_lens_ns(NSString* unique_id) {
  if (unique_id.length == 0u) return NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE;
  Class cls = [AVCaptureDevice class];
  SEL getType = nve_sel_get_cs_type();
  if ([cls respondsToSelector:getType]) {
    const NSInteger v = ((NSInteger(*)(id, SEL, id))objc_msgSend)((id)cls, getType, unique_id);
    if (v == 1) return NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE;
    if (v == 2) return NVE_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE;
    return NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE;
  }
  SEL getWide = nve_sel_get_fov_wide();
  if ([cls respondsToSelector:getWide]) {
    const BOOL w = ((BOOL(*)(id, SEL, id))objc_msgSend)((id)cls, getWide, unique_id);
    return w ? NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE : NVE_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE;
  }
  return NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE;
}

#else

bool nve_camera_apple_continuity_lens_supported(void) {
  return false;
}

bool nve_cam_apple_device_supports_continuity_lens_switch(AVCaptureDevice* dev) {
  (void)dev;
  return false;
}

bool nve_cam_apple_continuity_set_lens_ns(NSString* unique_id, NveCameraAppleContinuityLens lens) {
  (void)unique_id;
  (void)lens;
  return false;
}

NveCameraAppleContinuityLens nve_cam_apple_continuity_get_lens_ns(NSString* unique_id) {
  (void)unique_id;
  return NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE;
}

#endif

static NSString* nve_base_uid_from_cstr(const char* device_id_utf8) {
  if (device_id_utf8 == NULL || device_id_utf8[0] == '\0') return nil;
  const size_t len = strlen(device_id_utf8);
  size_t base_len = 0u;
  (void)nve_camera_apple_parse_continuity_device_id(device_id_utf8, len, &base_len);
  if (base_len == 0u) return nil;
  return [[NSString alloc] initWithBytes:device_id_utf8
                                  length:(NSUInteger)base_len
                                encoding:NSUTF8StringEncoding];
}

NveCameraAppleContinuityLens nve_camera_apple_continuity_get_lens(const char* device_id_utf8) {
  @autoreleasepool {
    NSString* baseUid = nve_base_uid_from_cstr(device_id_utf8);
    if (baseUid == nil) return NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE;
    return nve_cam_apple_continuity_get_lens_ns(baseUid);
  }
}

int32_t nve_camera_apple_continuity_set_lens(
    const char* device_id_utf8,
    NveCameraAppleContinuityLens lens) {
  if (device_id_utf8 == NULL || device_id_utf8[0] == '\0' ||
      (lens != NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE &&
       lens != NVE_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE)) {
    return NVE_MOD_INVALID_ARG;
  }
  @autoreleasepool {
    NSString* baseUid = nve_base_uid_from_cstr(device_id_utf8);
    if (baseUid == nil) return NVE_MOD_INVALID_ARG;
    return nve_cam_apple_continuity_set_lens_ns(baseUid, lens) ? NVE_MOD_OK : NVE_MOD_UNSUPPORTED;
  }
}

#if TARGET_OS_OSX
static bool nve_fps_matches(float a, float b) {
  const bool a_valid = isfinite(a) && a > 0.0f;
  const bool b_valid = isfinite(b) && b > 0.0f;
  if (!a_valid && !b_valid) return true;
  if (a_valid != b_valid) return false;
  return fabsf(a - b) < 0.01f;
}
#endif

static uint32_t nve_count_constraints(const NveHybridCameraSessionConfigDecodeView* cfg) {
  NveC11WireReader r;
  uint32_t total = 0u;
  return nve_hybrid_camera_camera_session_config_constraints_iter_init(cfg, &r, &total)
             ? total
             : UINT32_MAX;
}

void nve_cam_apple_record_session_topology_locked(
    NveCameraAppleSessionObj* session,
    const NveHybridCameraSessionConfigDecodeView* cfg) {
  session.configuredEnablePhoto = cfg->enable_photo;
  session.configuredEnableVideo = cfg->enable_video;
  session.configuredEnableAudio = cfg->enable_audio;
  session.configuredEnableFrameProcessor = cfg->enable_frame_processor;
  session.configuredEnableHdr = cfg->enable_hdr;
  session.configuredHasFormatId = cfg->has_format_id;
  session.configuredFormatId = cfg->has_format_id ? cfg->format_id : 0u;
  session.configuredConstraintCount = nve_count_constraints(cfg);
  session.configuredPhotoQualityPrioritization = cfg->photo_quality_prioritization;
  session.configuredHasMaxPhotoDims = cfg->has_max_photo_dimensions;
  session.configuredMaxPhotoW = cfg->has_max_photo_dimensions ? cfg->max_photo_dimensions.width : 0u;
  session.configuredMaxPhotoH = cfg->has_max_photo_dimensions ? cfg->max_photo_dimensions.height : 0u;
  session.configuredTargetFps = cfg->target_fps;
}

bool nve_cam_apple_try_fast_continuity_lens_switch(
    NveCameraAppleSessionObj* session,
    AVCaptureDevice* dev,
    const NveHybridCameraSessionConfigDecodeView* cfg,
    NveCameraAppleContinuityLens target_lens,
    bool start_if_active) {
#if TARGET_OS_OSX
  if (!start_if_active || session == nil || dev == nil ||
      target_lens == NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE ||
      !nve_cam_apple_device_supports_continuity_lens_switch(dev)) {
    return false;
  }
  const uint32_t req_constraints = nve_count_constraints(cfg);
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
      nve_fps_matches(session.configuredTargetFps, cfg->target_fps);
  AVCaptureSession* cs = session.captureSession;
  os_unfair_lock_unlock(&session->_stateLock);
  if (!same_topology || cs == nil) return false;

  if (!nve_cam_apple_continuity_set_lens_ns(dev.uniqueID, target_lens)) {
    return false;
  }
  if (dev.hasTorch && [dev lockForConfiguration:nil]) {
    AVCaptureTorchMode tm = AVCaptureTorchModeOff;
    if (cfg->torch == NVE_HYBRID_CAMERA_TORCH_MODE_ON) tm = AVCaptureTorchModeOn;
    else if (cfg->torch == NVE_HYBRID_CAMERA_TORCH_MODE_AUTO) tm = AVCaptureTorchModeAuto;
    if ([dev isTorchModeSupported:tm]) dev.torchMode = tm;
    [dev unlockForConfiguration];
  }
  os_unfair_lock_lock(&session->_stateLock);
  session->_active = cfg->active;
  os_unfair_lock_unlock(&session->_stateLock);

  if (cfg->active && !cs.isRunning) {
    nve_cam_apple_start_running_preserving_format(session);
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
