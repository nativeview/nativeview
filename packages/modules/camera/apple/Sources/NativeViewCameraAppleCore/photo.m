/* Still-photo capture delegate (`AVCapturePhotoOutput`) supporting JPEG/HEIF/RAW/ProRAW/RAW+JPEG,
 * `AVVideoQualityKey` compression quality, session-level `photoQualityPrioritization` &
 * `maxPhotoDimensions`, partial-file cleanup, and guaranteed single-shot completion. */
#import "internal.h"

#include <string.h>
#include <time.h>

NvHybridCameraDimensions nv_camera_apple_match_live_photo_dims(
    const NvHybridCameraDimensions* live_supported,
    size_t live_supported_len,
    NvHybridCameraDimensions output_max,
    NvHybridCameraDimensions desired_max) {
  NvHybridCameraDimensions zero = {0u, 0u};
  if (live_supported == NULL || live_supported_len == 0u ||
      output_max.width == 0u || output_max.height == 0u) {
    return zero;
  }
  uint32_t cap_w = output_max.width;
  uint32_t cap_h = output_max.height;
  if (desired_max.width > 0u && desired_max.height > 0u) {
    if (desired_max.width < cap_w) cap_w = desired_max.width;
    if (desired_max.height < cap_h) cap_h = desired_max.height;
  }
  bool has_cap_fit = false;
  NvHybridCameraDimensions best_cap = {0u, 0u};
  bool has_out_fit = false;
  NvHybridCameraDimensions smallest_out = {0u, 0u};
  for (size_t i = 0u; i < live_supported_len; ++i) {
    const NvHybridCameraDimensions d = live_supported[i];
    if (d.width == 0u || d.height == 0u) continue;
    if (d.width > output_max.width || d.height > output_max.height) continue;
    const uint64_t area = (uint64_t)d.width * (uint64_t)d.height;
    if (d.width <= cap_w && d.height <= cap_h) {
      const uint64_t b_area = (uint64_t)best_cap.width * (uint64_t)best_cap.height;
      if (!has_cap_fit || area > b_area || (area == b_area && d.width > best_cap.width)) {
        best_cap = d;
        has_cap_fit = true;
      }
    }
    const uint64_t s_area = (uint64_t)smallest_out.width * (uint64_t)smallest_out.height;
    if (!has_out_fit || area < s_area || (area == s_area && d.width < smallest_out.width)) {
      smallest_out = d;
      has_out_fit = true;
    }
  }
  return has_cap_fit ? best_cap : (has_out_fit ? smallest_out : zero);
}

#if NV_CAMERA_APPLE_HAS_AVCAPTURE

#ifdef NV_CAMERA_APPLE_RUST_BUILD
#define NvCameraApplePhotoOp NvCameraAppleRustPhotoOp
#endif

NV_CAMERA_APPLE_AVCAPTURE_API
@interface NvCameraApplePhotoOp : NSObject <AVCapturePhotoCaptureDelegate> {
 @public
  os_unfair_lock _stateLock;
  bool _completed;
}
@property(nonatomic, assign) uint64_t requestId;
@property(nonatomic, assign) NvAsyncBytesDone onDone;
@property(nonatomic, assign) void* doneCtx;
@property(nonatomic, copy) NSString* targetMainPath;
@property(nonatomic, copy) NSString* targetRawPath;
@property(nonatomic, assign) NvHybridPhotoCaptureFormat format;
@property(nonatomic, assign) bool preserveExif;
@property(nonatomic, assign) bool stripHdrGainMap;
@property(nonatomic, assign) uint8_t captureQuality;
@property(nonatomic, assign) bool isMirrored;
@property(nonatomic, assign) uint16_t orientationDeg;
@property(nonatomic, copy) NSString* savedMainPath;
@property(nonatomic, copy) NSString* savedRawPath;
@property(nonatomic, assign) uint32_t capturedWidth;
@property(nonatomic, assign) uint32_t capturedHeight;
@property(nonatomic, assign) uint64_t capturedTimestampNs;
@property(nonatomic, assign) float capturedIso;
@property(nonatomic, assign) uint64_t capturedExposureNs;
@property(nonatomic, assign) float capturedAperture;
@property(nonatomic, assign) float capturedFocalLength;
@property(nonatomic, copy) void (^onRelease)(NvCameraApplePhotoOp* op);
@end

@implementation NvCameraApplePhotoOp

- (instancetype)init {
  self = [super init];
  if (self != nil) {
    _stateLock = OS_UNFAIR_LOCK_INIT;
    _completed = false;
  }
  return self;
}

- (void)completeWithError:(int32_t)errCode {
  os_unfair_lock_lock(&_stateLock);
  if (_completed) {
    os_unfair_lock_unlock(&_stateLock);
    return;
  }
  _completed = true;
  NSString* mainToRemove = self.savedMainPath;
  NSString* rawToRemove = self.savedRawPath;
  self.savedMainPath = nil;
  self.savedRawPath = nil;
  void (^rel)(NvCameraApplePhotoOp*) = self.onRelease;
  self.onRelease = nil;
  os_unfair_lock_unlock(&_stateLock);

  NSFileManager* fm = [NSFileManager defaultManager];
  if (mainToRemove.length > 0u) [fm removeItemAtPath:mainToRemove error:nil];
  if (rawToRemove.length > 0u) [fm removeItemAtPath:rawToRemove error:nil];
  if (rel != nil) rel(self);
  nv_mod_camera_take_photo_complete_err(self.onDone, self.doneCtx, self.requestId, errCode);
}

- (void)completeSuccess {
  os_unfair_lock_lock(&_stateLock);
  if (_completed) {
    os_unfair_lock_unlock(&_stateLock);
    return;
  }
  _completed = true;
  NSString* savedMain = self.savedMainPath;
  NSString* savedRaw = self.savedRawPath;
  const uint32_t width = self.capturedWidth;
  const uint32_t height = self.capturedHeight;
  const uint16_t orientationDeg = self.orientationDeg;
  const uint64_t timestampNs = self.capturedTimestampNs;
  const float iso = self.capturedIso;
  const uint64_t exposureNs = self.capturedExposureNs;
  const float aperture = self.capturedAperture;
  const float focalLength = self.capturedFocalLength;
  void (^rel)(NvCameraApplePhotoOp*) = self.onRelease;
  self.onRelease = nil;
  os_unfair_lock_unlock(&_stateLock);

  if (rel != nil) rel(self);

  NSString* mainPath = savedMain.length > 0u ? savedMain : (savedRaw ?: @"");
  NvHybridCapturedPhotoView view;
  memset(&view, 0, sizeof(view));
  view.file_path = nv_c11_str_view(mainPath.UTF8String ?: "");
  view.width = width;
  view.height = height;
  view.orientation_deg = orientationDeg;
  view.is_mirrored = self.isMirrored;
  view.timestamp_ns = timestampNs;
  view.has_raw_file_path = savedRaw.length > 0u;
  view.raw_file_path =
      view.has_raw_file_path ? nv_c11_str_view(savedRaw.UTF8String ?: "") : nv_c11_str_view("");
  view.iso = iso;
  view.exposure_duration_ns = exposureNs;
  view.aperture_f_number = aperture;
  view.focal_length_mm = focalLength;
  nv_mod_camera_take_photo_complete_ok(self.onDone, self.doneCtx, self.requestId, &view);
}

- (void)captureOutput:(AVCapturePhotoOutput*)output
    didFinishProcessingPhoto:(AVCapturePhoto*)photo
                       error:(NSError*)error {
  (void)output;
  @autoreleasepool {
    os_unfair_lock_lock(&_stateLock);
    const bool alreadyDone = _completed;
    os_unfair_lock_unlock(&_stateLock);
    if (alreadyDone) return;
    if (error != nil || photo == nil) {
      [self completeWithError:NV_MOD_IO_ERROR];
      return;
    }
    NSData* rawData = [photo fileDataRepresentation];
    if (rawData == nil || rawData.length == 0u) {
      [self completeWithError:NV_MOD_IO_ERROR];
      return;
    }
#if TARGET_OS_IOS
    const bool isRaw = photo.isRawPhoto ? true : false;
#else
    const bool isRaw = false;
#endif
    NvCameraApplePhotoExif exif;
    nv_cam_apple_extract_photo_exif_ns(rawData, &exif);
    NSData* writeData = isRaw ? rawData
                              : nv_cam_apple_sanitize_photo_data_ns(
                                    rawData, self.preserveExif, self.stripHdrGainMap, self.captureQuality);

    NSString* outPath = isRaw ? self.targetRawPath : self.targetMainPath;
    if (outPath.length == 0u) {
      [self completeWithError:NV_MOD_INTERNAL_ERROR];
      return;
    }
    NSString* parent = outPath.stringByDeletingLastPathComponent;
    if (parent.length > 0u) {
      [[NSFileManager defaultManager] createDirectoryAtPath:parent
                                withIntermediateDirectories:YES
                                                 attributes:nil
                                                      error:nil];
    }
    NSError* writeErr = nil;
    if (![writeData writeToFile:outPath options:NSDataWritingAtomic error:&writeErr]) {
      [self completeWithError:NV_MOD_IO_ERROR];
      return;
    }

    CMVideoDimensions dims = photo.resolvedSettings.photoDimensions;
    uint64_t ts_ns = nv_cam_cmtime_to_ns_u64(photo.timestamp);
    if (ts_ns == 0u) ts_ns = (uint64_t)clock_gettime_nsec_np(CLOCK_UPTIME_RAW);

    bool shouldComplete = false;
    os_unfair_lock_lock(&_stateLock);
    if (_completed) {
      os_unfair_lock_unlock(&_stateLock);
      [[NSFileManager defaultManager] removeItemAtPath:outPath error:nil];
      return;
    }
    if (isRaw) {
      self.savedRawPath = outPath;
    } else {
      self.savedMainPath = outPath;
    }
    if (exif.has_orientation && (!isRaw || self.savedMainPath.length == 0u)) {
      self.orientationDeg = exif.orientation_deg;
    }
    if (self.capturedWidth == 0u || !isRaw) {
      if (dims.width > 0 && dims.height > 0) {
        self.capturedWidth = (uint32_t)dims.width;
        self.capturedHeight = (uint32_t)dims.height;
      } else if (exif.width > 0u && exif.height > 0u) {
        self.capturedWidth = exif.width;
        self.capturedHeight = exif.height;
      }
    }
    if (self.preserveExif && (self.capturedIso == 0.0f || !isRaw)) {
      if (exif.iso > 0.0f) self.capturedIso = exif.iso;
      if (exif.exposure_duration_ns > 0u) self.capturedExposureNs = exif.exposure_duration_ns;
      if (exif.aperture_f_number > 0.0f) self.capturedAperture = exif.aperture_f_number;
      if (exif.focal_length_mm > 0.0f) self.capturedFocalLength = exif.focal_length_mm;
    }
    if (self.capturedTimestampNs == 0u) {
      self.capturedTimestampNs = ts_ns;
    }
    shouldComplete = (self.format != NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG ||
                      (self.savedMainPath.length > 0u && self.savedRawPath.length > 0u));
    os_unfair_lock_unlock(&_stateLock);

    if (shouldComplete) {
      [self completeSuccess];
    }
  }
}

- (void)captureOutput:(AVCapturePhotoOutput*)output
    didFinishCaptureForResolvedSettings:(AVCaptureResolvedPhotoSettings*)resolvedSettings
                                  error:(NSError*)error {
  (void)output;
  (void)resolvedSettings;
  os_unfair_lock_lock(&_stateLock);
  const bool done = _completed;
  const bool complete =
      (self.format == NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG)
          ? (self.savedMainPath.length > 0u && self.savedRawPath.length > 0u)
          : (self.savedMainPath.length > 0u || self.savedRawPath.length > 0u);
  os_unfair_lock_unlock(&_stateLock);
  if (!done) {
    if (error == nil && complete) {
      [self completeSuccess];
    } else {
      [self completeWithError:(error != nil ? NV_MOD_IO_ERROR : NV_MOD_INTERNAL_ERROR)];
    }
  }
}

@end

NV_CAMERA_APPLE_AVCAPTURE_API
static AVCaptureFlashMode nv_map_flash_mode(NvHybridCameraFlashMode mode) {
  switch (mode) {
    case NV_HYBRID_CAMERA_FLASH_MODE_ON:
      return AVCaptureFlashModeOn;
    case NV_HYBRID_CAMERA_FLASH_MODE_AUTO:
      return AVCaptureFlashModeAuto;
    default:
      return AVCaptureFlashModeOff;
  }
}

static NSDictionary<NSString*, id>* nv_processed_format_dict(
    AVVideoCodecType codec, uint8_t quality) {
  if (quality >= 1u && quality <= 100u) {
    return @{
      AVVideoCodecKey : codec,
      AVVideoCompressionPropertiesKey : @{
        AVVideoQualityKey : @((double)quality / 100.0),
      },
    };
  }
  return @{AVVideoCodecKey : codec};
}

NV_CAMERA_APPLE_AVCAPTURE_API
static AVCapturePhotoSettings* nv_build_photo_settings(
    AVCapturePhotoOutput* photoOutput,
    const NvHybridPhotoCaptureOptionsView* opts,
    NSString* reqPath,
    bool* out_actual_heif,
    int32_t* out_err) {
  if (out_err != NULL) *out_err = NV_MOD_OK;
  if (out_actual_heif != NULL) *out_actual_heif = false;
  const NvHybridPhotoCaptureFormat fmt = opts->format;

  if (fmt == NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_DNG ||
      fmt == NV_HYBRID_PHOTO_CAPTURE_FORMAT_APPLE_PRO_RAW ||
      fmt == NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG) {
#if TARGET_OS_IOS
    OSType rawType = 0u;
    for (NSNumber* num in photoOutput.availableRawPhotoPixelFormatTypes) {
      const OSType cand = (OSType)num.unsignedIntValue;
      if (fmt == NV_HYBRID_PHOTO_CAPTURE_FORMAT_APPLE_PRO_RAW) {
        if (@available(iOS 14.3, *)) {
          if ([AVCapturePhotoOutput isAppleProRAWPixelFormat:cand] &&
              photoOutput.isAppleProRAWEnabled) {
            rawType = cand;
            break;
          }
        }
      } else {
        if (@available(iOS 14.3, *)) {
          if ([AVCapturePhotoOutput isBayerRAWPixelFormat:cand]) {
            rawType = cand;
            break;
          }
        } else {
          rawType = cand;
          break;
        }
      }
    }
    if (rawType == 0u) {
      if (out_err != NULL) *out_err = NV_MOD_UNSUPPORTED;
      return nil;
    }
    if (fmt == NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG) {
      NSDictionary<NSString*, id>* proc =
          nv_processed_format_dict(AVVideoCodecTypeJPEG, opts->quality);
      return [AVCapturePhotoSettings photoSettingsWithRawPixelFormatType:rawType
                                                         processedFormat:proc];
    }
    return [AVCapturePhotoSettings photoSettingsWithRawPixelFormatType:rawType];
#else
    (void)photoOutput;
    (void)reqPath;
    if (out_err != NULL) *out_err = NV_MOD_UNSUPPORTED;
    return nil;
#endif
  }

  bool wantHeif = (fmt == NV_HYBRID_PHOTO_CAPTURE_FORMAT_HEIF);
  if (!wantHeif && reqPath.length > 0u) {
    NSString* ext = reqPath.pathExtension.lowercaseString;
    if ([ext isEqualToString:@"heic"] || [ext isEqualToString:@"heif"]) {
      wantHeif = true;
    }
  }
  if (wantHeif && [photoOutput.availablePhotoCodecTypes containsObject:AVVideoCodecTypeHEVC]) {
    if (out_actual_heif != NULL) *out_actual_heif = true;
    return [AVCapturePhotoSettings
        photoSettingsWithFormat:nv_processed_format_dict(AVVideoCodecTypeHEVC, opts->quality)];
  }
  if ([photoOutput.availablePhotoCodecTypes containsObject:AVVideoCodecTypeJPEG]) {
    return [AVCapturePhotoSettings
        photoSettingsWithFormat:nv_processed_format_dict(AVVideoCodecTypeJPEG, opts->quality)];
  }
  return [AVCapturePhotoSettings photoSettings];
}

size_t nv_cam_apple_collect_supported_photo_dims(
    AVCaptureDeviceFormat* fmt,
    NvHybridCameraDimensions* out_dims,
    size_t cap,
    uint32_t* out_max_w,
    uint32_t* out_max_h) {
  size_t count = 0u;
  if (fmt == nil) return 0u;
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    for (NSValue* val in fmt.supportedMaxPhotoDimensions) {
      CMVideoDimensions d = {0, 0};
      [val getValue:&d];
      if (d.width <= 0 || d.height <= 0) continue;
      const uint32_t dw = (uint32_t)d.width;
      const uint32_t dh = (uint32_t)d.height;
      if (out_max_w != NULL && out_max_h != NULL &&
          (uint64_t)dw * (uint64_t)dh > (uint64_t)(*out_max_w) * (uint64_t)(*out_max_h)) {
        *out_max_w = dw;
        *out_max_h = dh;
      }
      if (out_dims != NULL && count < cap) {
        bool dup = false;
        for (size_t k = 0u; k < count; ++k) {
          if (out_dims[k].width == dw && out_dims[k].height == dh) {
            dup = true;
            break;
          }
        }
        if (!dup) {
          out_dims[count].width = dw;
          out_dims[count].height = dh;
          count += 1u;
        }
      }
    }
  }
  return count;
}

void nv_cam_apple_configure_photo_output(
    AVCapturePhotoOutput* photoOutput,
    AVCaptureDevice* dev,
    const NvHybridCameraSessionConfigDecodeView* cfg,
    NvHybridCameraPhotoQualityPrioritization* out_prio,
    uint32_t* out_max_pw,
    uint32_t* out_max_ph) {
  if (out_prio != NULL) *out_prio = cfg->photo_quality_prioritization;
  if (out_max_pw != NULL) *out_max_pw = 0u;
  if (out_max_ph != NULL) *out_max_ph = 0u;
  if (photoOutput == nil || dev == nil || cfg == NULL) return;

  if (!cfg->enable_multi_cam) {
    if (@available(macOS 13.0, iOS 13.0, tvOS 17.0, *)) {
      AVCapturePhotoQualityPrioritization prio = AVCapturePhotoQualityPrioritizationBalanced;
      if (cfg->photo_quality_prioritization == NV_HYBRID_CAMERA_PHOTO_QUALITY_PRIORITIZATION_SPEED) {
        prio = AVCapturePhotoQualityPrioritizationSpeed;
      } else if (cfg->photo_quality_prioritization ==
                 NV_HYBRID_CAMERA_PHOTO_QUALITY_PRIORITIZATION_QUALITY) {
        prio = AVCapturePhotoQualityPrioritizationQuality;
      }
      photoOutput.maxPhotoQualityPrioritization = prio;
    }
  }

  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvHybridCameraDimensions supported[64];
    const size_t slen =
        nv_cam_apple_collect_supported_photo_dims(dev.activeFormat, supported, 64u, NULL, NULL);
    if (slen > 0u) {
      uint32_t cw = 0u, ch = 0u;
      if (!cfg->has_max_photo_dimensions) {
        NvHybridCameraConstraint constraints[16];
        const size_t c_len = nv_cam_apple_decode_constraints(cfg, constraints, 16u);
        for (size_t i = 0u; i < c_len; ++i) {
          if (constraints[i].kind == NV_HYBRID_CAMERA_CONSTRAINT_KIND_PHOTO_RESOLUTION &&
              constraints[i].target_width > 0u && constraints[i].target_height > 0u) {
            cw = constraints[i].target_width;
            ch = constraints[i].target_height;
            break;
          }
        }
      }
      const NvHybridCameraDimensions resolved = nv_camera_apple_resolve_max_photo_dims(
          supported, slen, cfg->has_max_photo_dimensions, cfg->max_photo_dimensions, cw, ch);
      if (resolved.width > 0u && resolved.height > 0u) {
        CMVideoDimensions cmDim = {(int32_t)resolved.width, (int32_t)resolved.height};
        photoOutput.maxPhotoDimensions = cmDim;
        if (out_max_pw != NULL) *out_max_pw = resolved.width;
        if (out_max_ph != NULL) *out_max_ph = resolved.height;
      }
    }
  }
}

NvCameraApplePhotoOp* nv_cam_apple_photo_begin(
    AVCapturePhotoOutput* photoOutput,
    AVCaptureDevice* videoDevice,
    uint64_t request_id,
    const NvHybridPhotoCaptureOptionsView* opts,
    NvHybridCameraPhotoQualityPrioritization prioritization,
    uint32_t max_photo_width,
    uint32_t max_photo_height,
    bool is_mirrored,
    uint16_t orientation_deg,
    NvAsyncBytesDone on_done,
    void* done_ctx,
    bool (^register_op)(NvCameraApplePhotoOp* op),
    void (^on_release)(NvCameraApplePhotoOp* op)) {
  if (photoOutput == nil || opts == NULL || on_done == NULL || opts->quality > 100u) {
    if (on_done != NULL) {
      nv_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NV_MOD_INVALID_ARG);
    }
    return nil;
  }

  NSString* reqPath =
      opts->has_output_path ? nv_cam_apple_nsstring_from_view(opts->output_path) : nil;
  int32_t settingsErr = NV_MOD_OK;
  bool actualHeif = false;
  AVCapturePhotoSettings* settings =
      nv_build_photo_settings(photoOutput, opts, reqPath, &actualHeif, &settingsErr);
  if (settings == nil) {
    nv_mod_camera_take_photo_complete_err(
        on_done, done_ctx, request_id, settingsErr != NV_MOD_OK ? settingsErr : NV_MOD_UNSUPPORTED);
    return nil;
  }

  AVCaptureFlashMode desiredFlash = nv_map_flash_mode(opts->flash);
  if ([photoOutput.supportedFlashModes containsObject:@(desiredFlash)]) {
    settings.flashMode = desiredFlash;
  }

  if (@available(macOS 13.0, iOS 13.0, tvOS 17.0, *)) {
    AVCapturePhotoQualityPrioritization prio = AVCapturePhotoQualityPrioritizationBalanced;
    if (prioritization == NV_HYBRID_CAMERA_PHOTO_QUALITY_PRIORITIZATION_SPEED) {
      prio = AVCapturePhotoQualityPrioritizationSpeed;
    } else if (prioritization == NV_HYBRID_CAMERA_PHOTO_QUALITY_PRIORITIZATION_QUALITY) {
      prio = AVCapturePhotoQualityPrioritizationQuality;
    }
    /* iOS Bayer RAW rejects Balanced/Quality with a fatal NSInvalidArgumentException. */
    if (opts->format == NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_DNG ||
        opts->format == NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG) {
      prio = AVCapturePhotoQualityPrioritizationSpeed;
    }
    if (prio > photoOutput.maxPhotoQualityPrioritization) {
      prio = photoOutput.maxPhotoQualityPrioritization;
    }
    settings.photoQualityPrioritization = prio;
  }

  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    /* Pure Bayer RAW uses native sensor dimensions (assigning 48MP ProRAW maxPhotoDimensions onto
     * Bayer RAW throws NSInvalidArgumentException on iPhone Pro). For processed/ProRAW captures,
     * intersect live `activeFormat.supportedMaxPhotoDimensions` with `photoOutput.maxPhotoDimensions`
     * so `capturePhotoWithSettings:` never throws `NSInvalidArgumentException` on format drift. */
    const bool is_bayer_raw =
#if TARGET_OS_IOS
        (opts->format == NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_DNG ||
         opts->format == NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG) &&
        settings.rawPhotoPixelFormatType != 0u;
#else
        false;
#endif
    if (!is_bayer_raw) {
      /* Validate against BOTH live `activeFormat.supportedMaxPhotoDimensions` and
       * `photoOutput.maxPhotoDimensions` so an OS/Continuity format drift never throws
       * `NSInvalidArgumentException`. */
      NvHybridCameraDimensions liveSupported[64];
      const size_t liveLen = (videoDevice != nil)
          ? nv_cam_apple_collect_supported_photo_dims(
                videoDevice.activeFormat, liveSupported, 64u, NULL, NULL)
          : 0u;
      const CMVideoDimensions outMax = photoOutput.maxPhotoDimensions;
      const NvHybridCameraDimensions outMaxDim = {
          outMax.width > 0 ? (uint32_t)outMax.width : 0u,
          outMax.height > 0 ? (uint32_t)outMax.height : 0u,
      };
      const NvHybridCameraDimensions desiredDim = {max_photo_width, max_photo_height};
      const NvHybridCameraDimensions matched =
          nv_camera_apple_match_live_photo_dims(liveSupported, liveLen, outMaxDim, desiredDim);
      if (matched.width > 0u && matched.height > 0u) {
        CMVideoDimensions cmDim = {(int32_t)matched.width, (int32_t)matched.height};
        settings.maxPhotoDimensions = cmDim;
      }
    }
  }

  NSString* targetMain = @"";
  NSString* targetRaw = @"";
  nv_cam_apple_resolve_photo_paths_ns(reqPath, opts->format, actualHeif, &targetMain, &targetRaw);

  NvCameraApplePhotoOp* op = [[NvCameraApplePhotoOp alloc] init];
  op.requestId = request_id;
  op.onDone = on_done;
  op.doneCtx = done_ctx;
  op.targetMainPath = targetMain;
  op.targetRawPath = targetRaw;
  op.format = opts->format;
  op.preserveExif = opts->preserve_exif;
#if TARGET_OS_OSX
  /* macOS Continuity Camera (iPhone `AVCaptureDeviceTypeExternal`) embeds a 90°-rotated,
   * uncropped `kCGImageAuxiliaryDataTypeHDRGainMap` mismatched to the upright primary JPEG
   * (docs/UPSTREAM.md). Strip gain maps on macOS; cameras without one take the zero-copy fast path. */
  op.stripHdrGainMap = true;
#else
  op.stripHdrGainMap = !opts->enable_hdr;
#endif
  op.captureQuality = opts->quality;
  op.isMirrored = is_mirrored;
  op.orientationDeg = orientation_deg;
  op.onRelease = on_release;

  if (register_op != nil && !register_op(op)) {
    nv_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
    return nil;
  }

  [photoOutput capturePhotoWithSettings:settings delegate:op];
  return op;
}

void nv_cam_apple_photo_cancel_op(NvCameraApplePhotoOp* op, int32_t err_code) {
  if (op != nil) {
    [op completeWithError:err_code];
  }
}

uint64_t nv_cam_apple_photo_op_req_id(NvCameraApplePhotoOp* op) {
  return op != nil ? op.requestId : 0u;
}

#endif /* NV_CAMERA_APPLE_HAS_AVCAPTURE */
