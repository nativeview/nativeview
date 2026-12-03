/* Capabilities, permissions, device discovery, and streaming format enumeration
 * (writing directly into `NveC11WireWriter` with zero temporary device/format arrays). */
#import "nve_camera_apple_internal.h"

#include <string.h>

NSString* nve_cam_apple_nsstring_from_view(NveC11StrView view) {
  if (view.ptr == NULL || view.len == 0u) return @"";
  NSString* s = [[NSString alloc] initWithBytes:view.ptr
                                         length:(NSUInteger)view.len
                                       encoding:NSUTF8StringEncoding];
  return s != nil ? s : @"";
}

NveHybridCameraThermalState nve_cam_apple_thermal_state_now(void) {
  switch ([NSProcessInfo processInfo].thermalState) {
    case NSProcessInfoThermalStateNominal:
      return NVE_HYBRID_CAMERA_THERMAL_STATE_NOMINAL;
    case NSProcessInfoThermalStateFair:
      return NVE_HYBRID_CAMERA_THERMAL_STATE_FAIR;
    case NSProcessInfoThermalStateSerious:
      return NVE_HYBRID_CAMERA_THERMAL_STATE_SERIOUS;
    case NSProcessInfoThermalStateCritical:
      return NVE_HYBRID_CAMERA_THERMAL_STATE_CRITICAL;
  }
  return NVE_HYBRID_CAMERA_THERMAL_STATE_NOMINAL;
}

NSArray<AVCaptureDevice*>* nve_cam_apple_all_devices(void) {
  NSMutableArray<AVCaptureDeviceType>* types = [NSMutableArray array];
  [types addObject:AVCaptureDeviceTypeBuiltInWideAngleCamera];
#if TARGET_OS_IOS
  [types addObject:AVCaptureDeviceTypeBuiltInUltraWideCamera];
  [types addObject:AVCaptureDeviceTypeBuiltInTelephotoCamera];
  [types addObject:AVCaptureDeviceTypeBuiltInDualCamera];
  [types addObject:AVCaptureDeviceTypeBuiltInDualWideCamera];
  [types addObject:AVCaptureDeviceTypeBuiltInTripleCamera];
  [types addObject:AVCaptureDeviceTypeBuiltInTrueDepthCamera];
  if (@available(iOS 17.0, *)) {
    [types addObject:AVCaptureDeviceTypeExternal];
  }
#elif TARGET_OS_OSX
  if (@available(macOS 14.0, *)) {
    [types addObject:AVCaptureDeviceTypeExternal];
    [types addObject:AVCaptureDeviceTypeContinuityCamera];
  } else {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    [types addObject:AVCaptureDeviceTypeExternalUnknown];
#pragma clang diagnostic pop
  }
  [types addObject:AVCaptureDeviceTypeDeskViewCamera];
#endif
  AVCaptureDeviceDiscoverySession* ds = [AVCaptureDeviceDiscoverySession
      discoverySessionWithDeviceTypes:types
                            mediaType:AVMediaTypeVideo
                             position:AVCaptureDevicePositionUnspecified];
  return ds.devices ?: @[];
}

NveHybridCameraPosition nve_cam_apple_device_position(AVCaptureDevice* dev) {
  if (dev == nil) return NVE_HYBRID_CAMERA_POSITION_UNKNOWN;
#if TARGET_OS_OSX
  if (@available(macOS 14.0, *)) {
    if ([dev.deviceType isEqualToString:AVCaptureDeviceTypeExternal] ||
        [dev.deviceType isEqualToString:AVCaptureDeviceTypeContinuityCamera]) {
      return NVE_HYBRID_CAMERA_POSITION_EXTERNAL;
    }
  }
#elif TARGET_OS_IOS
  if (@available(iOS 17.0, *)) {
    if ([dev.deviceType isEqualToString:AVCaptureDeviceTypeExternal]) {
      return NVE_HYBRID_CAMERA_POSITION_EXTERNAL;
    }
  }
#endif
  switch (dev.position) {
    case AVCaptureDevicePositionBack:
      return NVE_HYBRID_CAMERA_POSITION_BACK;
    case AVCaptureDevicePositionFront:
      return NVE_HYBRID_CAMERA_POSITION_FRONT;
    case AVCaptureDevicePositionUnspecified:
#if TARGET_OS_OSX
      return NVE_HYBRID_CAMERA_POSITION_FRONT;
#else
      return NVE_HYBRID_CAMERA_POSITION_UNKNOWN;
#endif
  }
  return NVE_HYBRID_CAMERA_POSITION_UNKNOWN;
}

NveHybridCameraLensKind nve_cam_apple_device_lens_kind(AVCaptureDevice* dev) {
  if (dev == nil) return NVE_HYBRID_CAMERA_LENS_KIND_UNKNOWN;
  AVCaptureDeviceType dt = dev.deviceType;
  if ([dt isEqualToString:AVCaptureDeviceTypeBuiltInWideAngleCamera]) {
    return NVE_HYBRID_CAMERA_LENS_KIND_WIDE;
  }
#if TARGET_OS_IOS
  if ([dt isEqualToString:AVCaptureDeviceTypeBuiltInUltraWideCamera]) return NVE_HYBRID_CAMERA_LENS_KIND_ULTRA_WIDE;
  if ([dt isEqualToString:AVCaptureDeviceTypeBuiltInTelephotoCamera]) return NVE_HYBRID_CAMERA_LENS_KIND_TELEPHOTO;
  if ([dt isEqualToString:AVCaptureDeviceTypeBuiltInDualCamera]) return NVE_HYBRID_CAMERA_LENS_KIND_DUAL;
  if ([dt isEqualToString:AVCaptureDeviceTypeBuiltInDualWideCamera]) return NVE_HYBRID_CAMERA_LENS_KIND_DUAL_WIDE;
  if ([dt isEqualToString:AVCaptureDeviceTypeBuiltInTripleCamera]) return NVE_HYBRID_CAMERA_LENS_KIND_TRIPLE;
  if ([dt isEqualToString:AVCaptureDeviceTypeBuiltInTrueDepthCamera]) return NVE_HYBRID_CAMERA_LENS_KIND_TRUE_DEPTH;
  if (@available(iOS 17.0, *)) {
    if ([dt isEqualToString:AVCaptureDeviceTypeExternal]) return NVE_HYBRID_CAMERA_LENS_KIND_EXTERNAL;
  }
#elif TARGET_OS_OSX
  if (@available(macOS 14.0, *)) {
    if ([dt isEqualToString:AVCaptureDeviceTypeExternal] ||
        [dt isEqualToString:AVCaptureDeviceTypeContinuityCamera]) {
      return NVE_HYBRID_CAMERA_LENS_KIND_EXTERNAL;
    }
  }
#endif
  return NVE_HYBRID_CAMERA_LENS_KIND_UNKNOWN;
}

NveHybridCameraPixelFormatKind nve_cam_apple_pixel_format_from_fourcc(FourCharCode fourcc) {
  switch (fourcc) {
    case kCVPixelFormatType_32BGRA:
      return NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_BGRA8;
    case kCVPixelFormatType_32RGBA:
      return NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_RGBA8;
    case kCVPixelFormatType_420YpCbCr10BiPlanarFullRange:
    case kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange:
      return NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_P010;
    case kCVPixelFormatType_420YpCbCr8Planar:
    case kCVPixelFormatType_420YpCbCr8PlanarFullRange:
      return NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_YUV420_888;
    case kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange:
    case kCVPixelFormatType_420YpCbCr8BiPlanarFullRange:
    default:
      return NVE_HYBRID_CAMERA_PIXEL_FORMAT_KIND_NV12;
  }
}

static NveHybridCameraPermissionState nve_map_auth_status(AVAuthorizationStatus st) {
  switch (st) {
    case AVAuthorizationStatusNotDetermined:
      return NVE_HYBRID_CAMERA_PERMISSION_STATE_NOT_DETERMINED;
    case AVAuthorizationStatusRestricted:
      return NVE_HYBRID_CAMERA_PERMISSION_STATE_RESTRICTED;
    case AVAuthorizationStatusDenied:
      return NVE_HYBRID_CAMERA_PERMISSION_STATE_DENIED;
    case AVAuthorizationStatusAuthorized:
      return NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED;
  }
  return NVE_HYBRID_CAMERA_PERMISSION_STATE_DENIED;
}

static NveHybridCameraPermissionState nve_combine_perm(
    NveHybridCameraPermissionState a, NveHybridCameraPermissionState b) {
  if (a == NVE_HYBRID_CAMERA_PERMISSION_STATE_DENIED ||
      b == NVE_HYBRID_CAMERA_PERMISSION_STATE_DENIED) {
    return NVE_HYBRID_CAMERA_PERMISSION_STATE_DENIED;
  }
  if (a == NVE_HYBRID_CAMERA_PERMISSION_STATE_RESTRICTED ||
      b == NVE_HYBRID_CAMERA_PERMISSION_STATE_RESTRICTED) {
    return NVE_HYBRID_CAMERA_PERMISSION_STATE_RESTRICTED;
  }
  if (a == NVE_HYBRID_CAMERA_PERMISSION_STATE_NOT_DETERMINED ||
      b == NVE_HYBRID_CAMERA_PERMISSION_STATE_NOT_DETERMINED) {
    return NVE_HYBRID_CAMERA_PERMISSION_STATE_NOT_DETERMINED;
  }
  return NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED;
}

int32_t nve_cam_apple_capabilities_impl(
    void* host_ctx, NveSurfaceToken surface, NveHybridCameraCapabilities* out_ok) {
  (void)surface;
  if (host_ctx == NULL || out_ok == NULL) return NVE_MOD_INVALID_ARG;
  @autoreleasepool {
    NSArray<AVCaptureDevice*>* devices = nve_cam_apple_all_devices();
    bool has_cam = devices.count > 0u;
    bool has_torch = false;
    bool has_hdr = false;
    for (AVCaptureDevice* dev in devices) {
      if (dev.hasTorch) has_torch = true;
      for (AVCaptureDeviceFormat* fmt in dev.formats) {
#if TARGET_OS_IOS
        if (fmt.isVideoHDRSupported) {
          has_hdr = true;
          break;
        }
#endif
        const FourCharCode sub = CMFormatDescriptionGetMediaSubType(fmt.formatDescription);
        if (sub == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange ||
            sub == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange) {
          has_hdr = true;
          break;
        }
      }
    }
    bool multi_cam = false;
    bool supports_raw = false;
    uint8_t max_sessions = has_cam ? 1u : 0u;
#if TARGET_OS_IOS
    multi_cam = AVCaptureMultiCamSession.isMultiCamSupported;
    if (multi_cam && max_sessions > 0u) max_sessions = 2u;
    supports_raw = has_cam;
#endif
    out_ok->has_camera = has_cam;
    out_ok->supports_photo = has_cam;
    out_ok->supports_video_recording = has_cam;
    out_ok->supports_torch = has_torch;
    out_ok->supports_multi_cam = multi_cam;
    out_ok->supports_hdr = has_hdr;
    out_ok->supports_raw = supports_raw;
    out_ok->max_concurrent_sessions = max_sessions;
    return NVE_MOD_OK;
  }
}

int32_t nve_cam_apple_check_permission_impl(
    void* host_ctx, NveSurfaceToken surface, uint8_t include_audio,
    NveHybridCameraPermissionState* out_ok) {
  (void)surface;
  if (host_ctx == NULL || out_ok == NULL) return NVE_MOD_INVALID_ARG;
  @autoreleasepool {
    NveHybridCameraPermissionState video =
        nve_map_auth_status([AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo]);
    if (include_audio != 0u) {
      NveHybridCameraPermissionState audio =
          nve_map_auth_status([AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio]);
      video = nve_combine_perm(video, audio);
    }
    *out_ok = video;
    return NVE_MOD_OK;
  }
}

int32_t nve_cam_apple_request_permission_impl(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint8_t include_audio,
    NveAsyncBytesDone on_done, void* done_ctx) {
  (void)surface;
  if (host_ctx == NULL || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveCameraAppleCoreObj* coreObj = nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx);
  if (coreObj == nil || nve_cam_apple_core_is_destroyed(coreObj) ||
      nve_cam_apple_cancel_is_recorded(coreObj, request_id)) {
    nve_mod_camera_request_permission_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  @autoreleasepool {
    const AVAuthorizationStatus vidSt =
        [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
    if (vidSt != AVAuthorizationStatusNotDetermined &&
        (include_audio == 0u ||
         [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio] !=
             AVAuthorizationStatusNotDetermined)) {
      NveHybridCameraPermissionState st = nve_map_auth_status(vidSt);
      if (include_audio != 0u) {
        st = nve_combine_perm(
            st, nve_map_auth_status([AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio]));
      }
      nve_mod_camera_request_permission_complete_ok(on_done, done_ctx, request_id, st);
      return NVE_MOD_OK;
    }

    __weak NveCameraAppleCoreObj* weakCore = coreObj;
    [AVCaptureDevice requestAccessForMediaType:AVMediaTypeVideo
                             completionHandler:^(BOOL videoGranted) {
      NveCameraAppleCoreObj* strongCore = weakCore;
      if (strongCore == nil || nve_cam_apple_core_is_destroyed(strongCore) ||
          nve_cam_apple_cancel_is_recorded(strongCore, request_id)) {
        nve_mod_camera_request_permission_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
        return;
      }
      NveHybridCameraPermissionState vidState =
          videoGranted ? NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED
                       : nve_map_auth_status(
                             [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo]);
      if (include_audio == 0u || !videoGranted) {
        nve_mod_camera_request_permission_complete_ok(on_done, done_ctx, request_id, vidState);
        return;
      }
      [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio
                               completionHandler:^(BOOL audioGranted) {
        NveCameraAppleCoreObj* strongCore2 = weakCore;
        if (strongCore2 == nil || nve_cam_apple_core_is_destroyed(strongCore2) ||
            nve_cam_apple_cancel_is_recorded(strongCore2, request_id)) {
          nve_mod_camera_request_permission_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
          return;
        }
        NveHybridCameraPermissionState audState =
            audioGranted ? NVE_HYBRID_CAMERA_PERMISSION_STATE_GRANTED
                         : nve_map_auth_status(
                               [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio]);
        nve_mod_camera_request_permission_complete_ok(
            on_done, done_ctx, request_id, nve_combine_perm(vidState, audState));
      }];
    }];
    return NVE_MOD_OK;
  }
}

static bool nve_encode_device_entry(
    NveC11WireWriter* w,
    AVCaptureDevice* dev,
    const char* id_utf8,
    const char* name_utf8,
    NveHybridCameraLensKind lens_kind) {
  NveHybridCameraDeviceInfoEncodeView v;
  memset(&v, 0, sizeof(v));
  v.id = nve_c11_str_view(id_utf8 ?: "");
  v.name = nve_c11_str_view(name_utf8 ?: "");
  v.position = nve_cam_apple_device_position(dev);
  v.lens_kind = lens_kind;
  v.has_flash = dev.hasFlash ? true : false;
  v.has_torch = dev.hasTorch ? true : false;
  float switch_factors[16];
  size_t switch_count = 0u;
#if TARGET_OS_IOS
  v.is_multi_cam = dev.isVirtualDevice ? true : false;
  v.min_zoom = (float)dev.minAvailableVideoZoomFactor;
  v.max_zoom = (float)dev.maxAvailableVideoZoomFactor;
  v.neutral_zoom = 1.0f;
  v.min_exposure_bias = dev.minExposureTargetBias;
  v.max_exposure_bias = dev.maxExposureTargetBias;
  v.sensor_orientation_deg = (dev.position == AVCaptureDevicePositionFront) ? 270u : 90u;
  AVCaptureDeviceFormat* activeFmt = dev.activeFormat ?: dev.formats.firstObject;
  if (activeFmt != nil) {
    v.min_iso = activeFmt.minISO;
    v.max_iso = activeFmt.maxISO;
    v.min_exposure_duration_ns = nve_cam_cmtime_to_ns_u64(activeFmt.minExposureDuration);
    v.max_exposure_duration_ns = nve_cam_cmtime_to_ns_u64(activeFmt.maxExposureDuration);
  }
  v.supports_manual_3a =
      [dev isExposureModeSupported:AVCaptureExposureModeCustom] ? true : false;
  v.supports_wb_gains =
      (dev.maxWhiteBalanceGain > 1.0f &&
       dev.isLockingWhiteBalanceWithCustomDeviceGainsSupported)
          ? true
          : false;
  v.supports_raw =
      (dev.position == AVCaptureDevicePositionBack &&
       v.lens_kind != NVE_HYBRID_CAMERA_LENS_KIND_EXTERNAL)
          ? true
          : false;
  NSArray<NSNumber*>* sw = dev.virtualDeviceSwitchOverVideoZoomFactors;
  for (NSNumber* factor in sw) {
    if (switch_count >= 16u) break;
    switch_factors[switch_count++] = factor.floatValue;
  }
  v.virtual_switch_over_zoom_factors_ptr = switch_count > 0u ? switch_factors : NULL;
  v.virtual_switch_over_zoom_factors_len = switch_count;
#else
  (void)switch_factors;
  (void)switch_count;
  v.is_multi_cam = false;
  v.min_zoom = 1.0f;
  v.max_zoom = 1.0f;
  v.neutral_zoom = 1.0f;
  v.min_exposure_bias = 0.0f;
  v.max_exposure_bias = 0.0f;
  v.sensor_orientation_deg = 0u;
  v.min_iso = 0.0f;
  v.max_iso = 0.0f;
  v.min_exposure_duration_ns = 0u;
  v.max_exposure_duration_ns = 0u;
  v.supports_manual_3a = false;
  v.supports_wb_gains = false;
  v.supports_raw = false;
  v.virtual_switch_over_zoom_factors_ptr = NULL;
  v.virtual_switch_over_zoom_factors_len = 0u;
#endif
  return nve_hybrid_camera_encode_camera_device_info(w, &v);
}

int32_t nve_cam_apple_list_devices_impl(
    void* host_ctx, NveSurfaceToken surface, NveBytesSink on_ok, void* ok_ctx) {
  (void)surface;
  if (host_ctx == NULL || on_ok == NULL) return NVE_MOD_INVALID_ARG;
  @autoreleasepool {
    NSArray<AVCaptureDevice*>* devices = nve_cam_apple_all_devices();
    const size_t dev_count =
        devices.count < (NSUInteger)NVE_C11_WIRE_MAX_ITEMS
            ? (size_t)devices.count
            : (size_t)NVE_C11_WIRE_MAX_ITEMS;
    /* Evaluate Continuity lens capability once per device so header count & entries never drift. */
    bool stack_cc[64];
    bool* cc_flags = stack_cc;
    if (dev_count > 64u) {
      cc_flags = (bool*)calloc(dev_count, sizeof(bool));
      if (cc_flags == NULL) return NVE_MOD_INTERNAL_ERROR;
    }
    size_t total_count = 0u;
    size_t scan_count = 0u;
    for (size_t i = 0u; i < dev_count; ++i) {
      const bool supports_cc = nve_cam_apple_device_supports_continuity_lens_switch(devices[i]);
      cc_flags[i] = supports_cc;
      const size_t entries = supports_cc ? 2u : 1u;
      scan_count = i + 1u;
      if (total_count + entries >= (size_t)NVE_C11_WIRE_MAX_ITEMS) {
        total_count = (size_t)NVE_C11_WIRE_MAX_ITEMS;
        break;
      }
      total_count += entries;
    }

    NveC11WireWriter w;
    nve_c11_writer_init(&w);
    bool ok = nve_c11_writer_write_len_max(&w, total_count, (size_t)NVE_C11_WIRE_MAX_ITEMS);
    size_t written = 0u;
    for (size_t i = 0u; ok && i < scan_count && written < total_count; ++i) {
      AVCaptureDevice* dev = devices[i];
      if (cc_flags[i]) {
        NSString* baseUid = dev.uniqueID ?: @"";
        NSString* baseName = dev.localizedName ?: @"";
        NSString* wideId = [NSString stringWithFormat:@"%@%s", baseUid,
            nve_cam_apple_continuity_lens_suffix(NVE_CAMERA_APPLE_CONTINUITY_LENS_WIDE)];
        NSString* wideName = [NSString stringWithFormat:@"%@ (Main)", baseName];
        ok = nve_encode_device_entry(
            &w, dev, wideId.UTF8String, wideName.UTF8String, NVE_HYBRID_CAMERA_LENS_KIND_WIDE);
        written += 1u;
        if (ok && written < total_count) {
          NSString* uwId = [NSString stringWithFormat:@"%@%s", baseUid,
              nve_cam_apple_continuity_lens_suffix(NVE_CAMERA_APPLE_CONTINUITY_LENS_ULTRA_WIDE)];
          NSString* uwName = [NSString stringWithFormat:@"%@ (Ultra-Wide)", baseName];
          ok = nve_encode_device_entry(
              &w, dev, uwId.UTF8String, uwName.UTF8String, NVE_HYBRID_CAMERA_LENS_KIND_ULTRA_WIDE);
          written += 1u;
        }
      } else {
        ok = nve_encode_device_entry(
            &w, dev, dev.uniqueID.UTF8String, dev.localizedName.UTF8String,
            nve_cam_apple_device_lens_kind(dev));
        written += 1u;
      }
    }
    if (cc_flags != stack_cc) free(cc_flags);
    const int32_t rc = ok ? nve_mod_camera_list_devices_reply_writer(on_ok, ok_ctx, &w)
                          : NVE_MOD_CODEC;
    nve_c11_writer_free(&w);
    return rc;
  }
}

int32_t nve_cam_apple_list_formats_impl(
    void* host_ctx, NveSurfaceToken surface, const uint8_t* device_id_ptr, size_t device_id_len,
    NveBytesSink on_ok, void* ok_ctx) {
  (void)surface;
  if (host_ctx == NULL || on_ok == NULL || (device_id_len > 0u && device_id_ptr == NULL)) {
    return NVE_MOD_INVALID_ARG;
  }
  @autoreleasepool {
    if (!nve_c11_utf8_valid(device_id_ptr, device_id_len)) return NVE_MOD_INVALID_ARG;
    size_t base_len = 0u;
    const NveCameraAppleContinuityLens id_lens = nve_camera_apple_parse_continuity_device_id(
        (const char*)device_id_ptr, device_id_len, &base_len);
    NSString* targetId = nve_cam_apple_nsstring_from_view(
        nve_c11_str_view_len((const char*)device_id_ptr, base_len));
    if (targetId.length == 0u) return NVE_MOD_INVALID_ARG;
    AVCaptureDevice* device = [AVCaptureDevice deviceWithUniqueID:targetId];
    if (device == nil) return NVE_MOD_NOT_FOUND;
    if (id_lens != NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE &&
        !nve_cam_apple_device_supports_continuity_lens_switch(device)) {
      return NVE_MOD_NOT_FOUND;
    }

    NSArray<AVCaptureDeviceFormat*>* formats = device.formats ?: @[];
    const NSUInteger count =
        formats.count < (NSUInteger)NVE_C11_WIRE_MAX_ITEMS ? formats.count : NVE_C11_WIRE_MAX_ITEMS;

    NveC11WireWriter w;
    nve_c11_writer_init(&w);
    bool ok = nve_c11_writer_write_len_max(&w, (size_t)count, (size_t)NVE_C11_WIRE_MAX_ITEMS);
    for (NSUInteger i = 0u; ok && i < count; ++i) {
      AVCaptureDeviceFormat* fmt = formats[i];
      CMVideoDimensions vdim = CMVideoFormatDescriptionGetDimensions(fmt.formatDescription);
      uint32_t vw = vdim.width > 0 ? (uint32_t)vdim.width : 0u;
      uint32_t vh = vdim.height > 0 ? (uint32_t)vdim.height : 0u;
      uint32_t pw = vw;
      uint32_t ph = vh;
      NveHybridCameraDimensionsView photo_dims[64];
      uint32_t photo_dim_count = (uint32_t)nve_cam_apple_collect_supported_photo_dims(
          fmt, photo_dims, 64u, &pw, &ph);
      if (photo_dim_count == 0u && vw > 0u && vh > 0u) {
        photo_dims[0].width = vw;
        photo_dims[0].height = vh;
        photo_dim_count = 1u;
      }
      /* Sort ascending by (area, width, height) for deterministic tier ordering. */
      for (uint32_t a = 1u; a < photo_dim_count; ++a) {
        const NveHybridCameraDimensionsView key = photo_dims[a];
        const uint64_t key_area = (uint64_t)key.width * (uint64_t)key.height;
        uint32_t b = a;
        while (b > 0u) {
          const uint64_t prev_area =
              (uint64_t)photo_dims[b - 1u].width * (uint64_t)photo_dims[b - 1u].height;
          const bool prev_gt =
              (prev_area > key_area) ||
              (prev_area == key_area &&
               (photo_dims[b - 1u].width > key.width ||
                (photo_dims[b - 1u].width == key.width && photo_dims[b - 1u].height > key.height)));
          if (!prev_gt) break;
          photo_dims[b] = photo_dims[b - 1u];
          b -= 1u;
        }
        photo_dims[b] = key;
      }
      if (photo_dim_count > 0u) {
        pw = photo_dims[photo_dim_count - 1u].width;
        ph = photo_dims[photo_dim_count - 1u].height;
      }
      float min_fps = 0.0f;
      float max_fps = 0.0f;
      for (AVFrameRateRange* range in fmt.videoSupportedFrameRateRanges) {
        const float rmin = (float)range.minFrameRate;
        const float rmax = (float)range.maxFrameRate;
        if (min_fps == 0.0f || rmin < min_fps) min_fps = rmin;
        if (rmax > max_fps) max_fps = rmax;
      }
      NveHybridCameraStabilizationMode stabs[4];
      uint32_t stab_count = 0u;
      stabs[stab_count++] = NVE_HYBRID_CAMERA_STABILIZATION_MODE_OFF;
#if TARGET_OS_IOS
      if ([fmt isVideoStabilizationModeSupported:AVCaptureVideoStabilizationModeStandard]) {
        stabs[stab_count++] = NVE_HYBRID_CAMERA_STABILIZATION_MODE_STANDARD;
      }
      if ([fmt isVideoStabilizationModeSupported:AVCaptureVideoStabilizationModeCinematic]) {
        stabs[stab_count++] = NVE_HYBRID_CAMERA_STABILIZATION_MODE_CINEMATIC;
      }
      if ([fmt isVideoStabilizationModeSupported:AVCaptureVideoStabilizationModeAuto]) {
        stabs[stab_count++] = NVE_HYBRID_CAMERA_STABILIZATION_MODE_AUTO;
      }
#endif
      const FourCharCode sub = CMFormatDescriptionGetMediaSubType(fmt.formatDescription);
      const bool is_10bit = (sub == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange ||
                             sub == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange);
      NveHybridCameraFormatInfoEncodeView fv;
      memset(&fv, 0, sizeof(fv));
      fv.format_id = (uint32_t)(i + 1u);
      fv.photo_width = pw;
      fv.photo_height = ph;
      fv.video_width = vw;
      fv.video_height = vh;
      fv.min_fps = min_fps;
      fv.max_fps = max_fps;
#if TARGET_OS_IOS
      fv.supports_video_hdr = (fmt.isVideoHDRSupported || is_10bit) ? true : false;
      fv.supports_photo_hdr = fmt.isVideoHDRSupported ? true : false;
#else
      fv.supports_video_hdr = is_10bit;
      fv.supports_photo_hdr = false;
#endif
      fv.supports_low_light_boost = false;
      fv.pixel_format = nve_cam_apple_pixel_format_from_fourcc(sub);
      fv.supported_stabilization_ptr = stabs;
      fv.supported_stabilization_len = stab_count;
      fv.supported_photo_dimensions_ptr = photo_dim_count > 0u ? photo_dims : NULL;
      fv.supported_photo_dimensions_len = photo_dim_count;
      ok = nve_hybrid_camera_encode_camera_format_info(&w, &fv);
    }
    const int32_t rc = ok ? nve_mod_camera_list_formats_reply_writer(on_ok, ok_ctx, &w)
                          : NVE_MOD_CODEC;
    nve_c11_writer_free(&w);
    return rc;
  }
}
