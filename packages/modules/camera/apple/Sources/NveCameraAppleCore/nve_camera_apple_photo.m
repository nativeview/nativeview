/* Still-photo capture delegate (`AVCapturePhotoOutput`) supporting JPEG/HEIF/RAW/ProRAW/RAW+JPEG,
 * `CGImageSourceCopyPropertiesAtIndex` EXIF & orientation extraction, orientation-preserving EXIF
 * stripping, deterministic paired `RAW+JPEG` path resolution, partial-file cleanup, and guaranteed
 * single-shot completion on normal capture, session close, error, or cancellation. */
#import "nve_camera_apple_internal.h"

#import <ImageIO/ImageIO.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#ifdef NVE_CAMERA_APPLE_RUST_BUILD
#define NveCameraApplePhotoOp NveCameraAppleRustPhotoOp
#endif

static uint16_t nve_exif_orientation_to_deg(int exif_orient) {
  switch (exif_orient) {
    case 3:
    case 4:
      return 180u;
    case 5:
    case 6:
      return 90u;
    case 7:
    case 8:
      return 270u;
    default:
      return 0u;
  }
}

static NSNumber* nve_read_orientation_prop(NSDictionary* props) {
  if (props == nil) return nil;
  NSNumber* orient = props[(__bridge NSString*)kCGImagePropertyOrientation];
  if ([orient isKindOfClass:[NSNumber class]]) return orient;
  NSDictionary* tiff = props[(__bridge NSString*)kCGImagePropertyTIFFDictionary];
  if ([tiff isKindOfClass:[NSDictionary class]]) {
    NSNumber* tiffOrient = tiff[(__bridge NSString*)kCGImagePropertyTIFFOrientation];
    if ([tiffOrient isKindOfClass:[NSNumber class]]) return tiffOrient;
  }
  return nil;
}

static void nve_extract_photo_exif_ns(NSData* data, NveCameraApplePhotoExif* out) {
  memset(out, 0, sizeof(*out));
  if (data == nil || data.length == 0u) return;
  CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
  if (src == NULL) return;
  NSDictionary* props =
      (__bridge_transfer NSDictionary*)CGImageSourceCopyPropertiesAtIndex(src, 0, NULL);
  if (props != nil) {
    NSNumber* pw = props[(__bridge NSString*)kCGImagePropertyPixelWidth];
    NSNumber* ph = props[(__bridge NSString*)kCGImagePropertyPixelHeight];
    if (pw != nil && ph != nil) {
      out->width = pw.unsignedIntValue;
      out->height = ph.unsignedIntValue;
    }
    NSNumber* orient = nve_read_orientation_prop(props);
    if (orient != nil && orient.intValue >= 1 && orient.intValue <= 8) {
      out->has_orientation = true;
      out->orientation_deg = nve_exif_orientation_to_deg(orient.intValue);
    }
    NSDictionary* exif = props[(__bridge NSString*)kCGImagePropertyExifDictionary];
    if ([exif isKindOfClass:[NSDictionary class]]) {
      id isoRatings = exif[(__bridge NSString*)kCGImagePropertyExifISOSpeedRatings];
      if ([isoRatings isKindOfClass:[NSArray class]] && [(NSArray*)isoRatings count] > 0u) {
        NSNumber* firstIso = ((NSArray*)isoRatings)[0];
        if ([firstIso isKindOfClass:[NSNumber class]]) out->iso = firstIso.floatValue;
      } else if ([isoRatings isKindOfClass:[NSNumber class]]) {
        out->iso = ((NSNumber*)isoRatings).floatValue;
      }
      NSNumber* expSec = exif[(__bridge NSString*)kCGImagePropertyExifExposureTime];
      if ([expSec isKindOfClass:[NSNumber class]] && isfinite(expSec.doubleValue) &&
          expSec.doubleValue > 0.0 && expSec.doubleValue < 3600.0) {
        out->exposure_duration_ns = (uint64_t)llround(expSec.doubleValue * 1e9);
      }
      NSNumber* fnum = exif[(__bridge NSString*)kCGImagePropertyExifFNumber];
      if ([fnum isKindOfClass:[NSNumber class]]) out->aperture_f_number = fnum.floatValue;
      NSNumber* focal = exif[(__bridge NSString*)kCGImagePropertyExifFocalLength];
      if ([focal isKindOfClass:[NSNumber class]]) out->focal_length_mm = focal.floatValue;
    }
  }
  CFRelease(src);
}

static NSData* nve_strip_exif_if_needed(NSData* data, bool preserve_exif) {
  if (preserve_exif || data == nil || data.length == 0u) return data;
  CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
  if (src == NULL) return data;
  CFStringRef uti = CGImageSourceGetType(src);
  if (uti == NULL) {
    CFRelease(src);
    return data;
  }
  NSDictionary* props =
      (__bridge_transfer NSDictionary*)CGImageSourceCopyPropertiesAtIndex(src, 0, NULL);
  NSNumber* orient = nve_read_orientation_prop(props);

  NSMutableData* stripped = [NSMutableData dataWithCapacity:data.length];
  CGImageDestinationRef dst =
      CGImageDestinationCreateWithData((__bridge CFMutableDataRef)stripped, uti, 1, NULL);
  if (dst == NULL) {
    CFRelease(src);
    return data;
  }
  NSMutableDictionary* cleanProps = [@{
    (__bridge NSString*)kCGImagePropertyExifDictionary : (id)kCFNull,
    (__bridge NSString*)kCGImagePropertyExifAuxDictionary : (id)kCFNull,
    (__bridge NSString*)kCGImagePropertyGPSDictionary : (id)kCFNull,
    (__bridge NSString*)kCGImagePropertyIPTCDictionary : (id)kCFNull,
    (__bridge NSString*)kCGImagePropertyMakerAppleDictionary : (id)kCFNull,
    (__bridge NSString*)kCGImagePropertyTIFFDictionary : (id)kCFNull,
  } mutableCopy];
  /* Preserve upright portrait orientation while stripping all camera/device/location metadata. */
  if (orient != nil && orient.intValue >= 1 && orient.intValue <= 8) {
    cleanProps[(__bridge NSString*)kCGImagePropertyOrientation] = orient;
  }
  CGImageDestinationAddImageFromSource(dst, src, 0, (__bridge CFDictionaryRef)cleanProps);
  const bool ok = CGImageDestinationFinalize(dst);
  CFRelease(dst);
  CFRelease(src);
  return (ok && stripped.length > 0u) ? stripped : data;
}

static void nve_resolve_photo_paths_ns(
    NSString* requestedPath,
    NveHybridPhotoCaptureFormat format,
    bool actualIsHeif,
    NSString** outMainPath,
    NSString** outRawPath) {
  NSString* mainExt = actualIsHeif ? @"heic" : @"jpg";
  const bool isRawOnly =
      (format == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_DNG ||
       format == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_APPLE_PRO_RAW);
  const bool isRawPlusJpeg = (format == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG);

  if (requestedPath.length == 0u) {
    NSString* stem = [NSTemporaryDirectory()
        stringByAppendingPathComponent:[NSString stringWithFormat:@"nve-photo-%@",
                                                                  [NSUUID UUID].UUIDString]];
    if (isRawOnly) {
      NSString* dng = [stem stringByAppendingPathExtension:@"dng"];
      *outMainPath = dng;
      *outRawPath = dng;
    } else if (isRawPlusJpeg) {
      *outMainPath = [stem stringByAppendingPathExtension:@"jpg"];
      *outRawPath = [stem stringByAppendingPathExtension:@"dng"];
    } else {
      *outMainPath = [stem stringByAppendingPathExtension:mainExt];
      *outRawPath = @"";
    }
    return;
  }

  if (isRawOnly) {
    *outMainPath = requestedPath;
    *outRawPath = requestedPath;
    return;
  }
  if (isRawPlusJpeg) {
    NSString* ext = requestedPath.pathExtension.lowercaseString;
    if ([ext isEqualToString:@"dng"]) {
      *outRawPath = requestedPath;
      *outMainPath =
          [requestedPath.stringByDeletingPathExtension stringByAppendingPathExtension:@"jpg"];
    } else if (ext.length == 0u) {
      *outMainPath = [requestedPath stringByAppendingPathExtension:@"jpg"];
      *outRawPath = [requestedPath stringByAppendingPathExtension:@"dng"];
    } else {
      *outMainPath = requestedPath;
      *outRawPath =
          [requestedPath.stringByDeletingPathExtension stringByAppendingPathExtension:@"dng"];
    }
    return;
  }
  *outMainPath = requestedPath;
  *outRawPath = @"";
}

void nve_camera_apple_extract_photo_exif(
    const uint8_t* data_ptr, size_t data_len, NveCameraApplePhotoExif* out_exif) {
  if (out_exif == NULL) return;
  memset(out_exif, 0, sizeof(*out_exif));
  if (data_ptr == NULL || data_len == 0u) return;
  @autoreleasepool {
    NSData* data = [NSData dataWithBytesNoCopy:(void*)data_ptr length:data_len freeWhenDone:NO];
    nve_extract_photo_exif_ns(data, out_exif);
  }
}

size_t nve_camera_apple_strip_exif_preserving_orientation(
    const uint8_t* data_ptr, size_t data_len, uint8_t** out_ptr) {
  if (out_ptr != NULL) *out_ptr = NULL;
  if (data_ptr == NULL || data_len == 0u || out_ptr == NULL) return 0u;
  @autoreleasepool {
    NSData* input = [NSData dataWithBytesNoCopy:(void*)data_ptr length:data_len freeWhenDone:NO];
    NSData* stripped = nve_strip_exif_if_needed(input, false);
    if (stripped == nil || stripped.length == 0u) return 0u;
    uint8_t* buf = (uint8_t*)malloc(stripped.length);
    if (buf == NULL) return 0u;
    memcpy(buf, stripped.bytes, stripped.length);
    *out_ptr = buf;
    return stripped.length;
  }
}

void nve_camera_apple_free_bytes(uint8_t* ptr) {
  free(ptr);
}

void nve_camera_apple_resolve_photo_paths(
    const char* requested_path_utf8,
    uint8_t format,
    bool actual_is_heif,
    char* out_main_buf,
    size_t out_main_cap,
    char* out_raw_buf,
    size_t out_raw_cap) {
  if (out_main_buf != NULL && out_main_cap > 0u) out_main_buf[0] = '\0';
  if (out_raw_buf != NULL && out_raw_cap > 0u) out_raw_buf[0] = '\0';
  @autoreleasepool {
    NSString* req =
        (requested_path_utf8 != NULL && requested_path_utf8[0] != '\0')
            ? [NSString stringWithUTF8String:requested_path_utf8]
            : nil;
    NSString* mainPath = @"";
    NSString* rawPath = @"";
    nve_resolve_photo_paths_ns(
        req, (NveHybridPhotoCaptureFormat)format, actual_is_heif, &mainPath, &rawPath);
    if (out_main_buf != NULL && out_main_cap > 0u) {
      const char* m = mainPath.UTF8String ?: "";
      snprintf(out_main_buf, out_main_cap, "%s", m);
    }
    if (out_raw_buf != NULL && out_raw_cap > 0u) {
      const char* r = rawPath.UTF8String ?: "";
      snprintf(out_raw_buf, out_raw_cap, "%s", r);
    }
  }
}

@interface NveCameraApplePhotoOp : NSObject <AVCapturePhotoCaptureDelegate> {
 @public
  os_unfair_lock _stateLock;
  bool _completed;
}
@property(nonatomic, assign) uint64_t requestId;
@property(nonatomic, assign) NveAsyncBytesDone onDone;
@property(nonatomic, assign) void* doneCtx;
@property(nonatomic, copy) NSString* targetMainPath;
@property(nonatomic, copy) NSString* targetRawPath;
@property(nonatomic, assign) NveHybridPhotoCaptureFormat format;
@property(nonatomic, assign) bool preserveExif;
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
@property(nonatomic, copy) void (^onRelease)(NveCameraApplePhotoOp* op);
@end

@implementation NveCameraApplePhotoOp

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
  void (^rel)(NveCameraApplePhotoOp*) = self.onRelease;
  self.onRelease = nil;
  os_unfair_lock_unlock(&_stateLock);

  NSFileManager* fm = [NSFileManager defaultManager];
  if (mainToRemove.length > 0u) [fm removeItemAtPath:mainToRemove error:nil];
  if (rawToRemove.length > 0u) [fm removeItemAtPath:rawToRemove error:nil];
  if (rel != nil) rel(self);
  nve_mod_camera_take_photo_complete_err(self.onDone, self.doneCtx, self.requestId, errCode);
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
  void (^rel)(NveCameraApplePhotoOp*) = self.onRelease;
  self.onRelease = nil;
  os_unfair_lock_unlock(&_stateLock);

  if (rel != nil) rel(self);

  NSString* mainPath = savedMain.length > 0u ? savedMain : (savedRaw ?: @"");
  NveHybridCapturedPhotoView view;
  memset(&view, 0, sizeof(view));
  view.file_path = nve_c11_str_view(mainPath.UTF8String ?: "");
  view.width = width;
  view.height = height;
  view.orientation_deg = orientationDeg;
  view.is_mirrored = self.isMirrored;
  view.timestamp_ns = timestampNs;
  view.has_raw_file_path = savedRaw.length > 0u;
  view.raw_file_path =
      view.has_raw_file_path ? nve_c11_str_view(savedRaw.UTF8String ?: "") : nve_c11_str_view("");
  view.iso = iso;
  view.exposure_duration_ns = exposureNs;
  view.aperture_f_number = aperture;
  view.focal_length_mm = focalLength;
  nve_mod_camera_take_photo_complete_ok(self.onDone, self.doneCtx, self.requestId, &view);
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
      [self completeWithError:NVE_MOD_IO_ERROR];
      return;
    }
    NSData* rawData = [photo fileDataRepresentation];
    if (rawData == nil || rawData.length == 0u) {
      [self completeWithError:NVE_MOD_IO_ERROR];
      return;
    }
#if TARGET_OS_IOS
    const bool isRaw = photo.isRawPhoto ? true : false;
#else
    const bool isRaw = false;
#endif
    NveCameraApplePhotoExif exif;
    nve_extract_photo_exif_ns(rawData, &exif);
    NSData* writeData = isRaw ? rawData : nve_strip_exif_if_needed(rawData, self.preserveExif);

    NSString* outPath = isRaw ? self.targetRawPath : self.targetMainPath;
    if (outPath.length == 0u) {
      [self completeWithError:NVE_MOD_INTERNAL_ERROR];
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
      [self completeWithError:NVE_MOD_IO_ERROR];
      return;
    }

    CMVideoDimensions dims = photo.resolvedSettings.photoDimensions;
    uint64_t ts_ns = nve_cam_cmtime_to_ns_u64(photo.timestamp);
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
    shouldComplete = (self.format != NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG ||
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
      (self.format == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG)
          ? (self.savedMainPath.length > 0u && self.savedRawPath.length > 0u)
          : (self.savedMainPath.length > 0u || self.savedRawPath.length > 0u);
  os_unfair_lock_unlock(&_stateLock);
  if (!done) {
    if (error == nil && complete) {
      [self completeSuccess];
    } else {
      [self completeWithError:(error != nil ? NVE_MOD_IO_ERROR : NVE_MOD_INTERNAL_ERROR)];
    }
  }
}

@end

static AVCaptureFlashMode nve_map_flash_mode(NveHybridCameraFlashMode mode) {
  switch (mode) {
    case NVE_HYBRID_CAMERA_FLASH_MODE_ON:
      return AVCaptureFlashModeOn;
    case NVE_HYBRID_CAMERA_FLASH_MODE_AUTO:
      return AVCaptureFlashModeAuto;
    default:
      return AVCaptureFlashModeOff;
  }
}

static AVCapturePhotoSettings* nve_build_photo_settings(
    AVCapturePhotoOutput* photoOutput,
    const NveHybridPhotoCaptureOptionsView* opts,
    NSString* reqPath,
    bool* out_actual_heif,
    int32_t* out_err) {
  if (out_err != NULL) *out_err = NVE_MOD_OK;
  if (out_actual_heif != NULL) *out_actual_heif = false;
  const NveHybridPhotoCaptureFormat fmt = opts->format;

  if (fmt == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_DNG ||
      fmt == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_APPLE_PRO_RAW ||
      fmt == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG) {
#if TARGET_OS_IOS
    OSType rawType = 0u;
    for (NSNumber* num in photoOutput.availableRawPhotoPixelFormatTypes) {
      const OSType cand = (OSType)num.unsignedIntValue;
      if (fmt == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_APPLE_PRO_RAW) {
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
      if (out_err != NULL) *out_err = NVE_MOD_UNSUPPORTED;
      return nil;
    }
    if (fmt == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG) {
      NSDictionary* proc = @{AVVideoCodecKey : AVVideoCodecTypeJPEG};
      return [AVCapturePhotoSettings photoSettingsWithRawPixelFormatType:rawType
                                                         processedFormat:proc];
    }
    return [AVCapturePhotoSettings photoSettingsWithRawPixelFormatType:rawType];
#else
    (void)photoOutput;
    (void)reqPath;
    if (out_err != NULL) *out_err = NVE_MOD_UNSUPPORTED;
    return nil;
#endif
  }

  bool wantHeif = (fmt == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_HEIF);
  if (!wantHeif && reqPath.length > 0u) {
    NSString* ext = reqPath.pathExtension.lowercaseString;
    if ([ext isEqualToString:@"heic"] || [ext isEqualToString:@"heif"]) {
      wantHeif = true;
    }
  }
  if (wantHeif && [photoOutput.availablePhotoCodecTypes containsObject:AVVideoCodecTypeHEVC]) {
    if (out_actual_heif != NULL) *out_actual_heif = true;
    return [AVCapturePhotoSettings photoSettingsWithFormat:@{AVVideoCodecKey : AVVideoCodecTypeHEVC}];
  }
  if ([photoOutput.availablePhotoCodecTypes containsObject:AVVideoCodecTypeJPEG]) {
    return [AVCapturePhotoSettings photoSettingsWithFormat:@{AVVideoCodecKey : AVVideoCodecTypeJPEG}];
  }
  return [AVCapturePhotoSettings photoSettings];
}

NveCameraApplePhotoOp* nve_cam_apple_photo_begin(
    AVCapturePhotoOutput* photoOutput,
    uint64_t request_id,
    const NveHybridPhotoCaptureOptionsView* opts,
    bool is_mirrored,
    uint16_t orientation_deg,
    NveAsyncBytesDone on_done,
    void* done_ctx,
    bool (^register_op)(NveCameraApplePhotoOp* op),
    void (^on_release)(NveCameraApplePhotoOp* op)) {
  if (photoOutput == nil || opts == NULL || on_done == NULL) {
    nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_INVALID_ARG);
    return nil;
  }

  NSString* reqPath =
      opts->has_output_path ? nve_cam_apple_nsstring_from_view(opts->output_path) : nil;
  int32_t settingsErr = NVE_MOD_OK;
  bool actualHeif = false;
  AVCapturePhotoSettings* settings =
      nve_build_photo_settings(photoOutput, opts, reqPath, &actualHeif, &settingsErr);
  if (settings == nil) {
    nve_mod_camera_take_photo_complete_err(
        on_done, done_ctx, request_id, settingsErr != NVE_MOD_OK ? settingsErr : NVE_MOD_UNSUPPORTED);
    return nil;
  }

  AVCaptureFlashMode desiredFlash = nve_map_flash_mode(opts->flash);
  if ([photoOutput.supportedFlashModes containsObject:@(desiredFlash)]) {
    settings.flashMode = desiredFlash;
  }

  AVCapturePhotoQualityPrioritization prio = AVCapturePhotoQualityPrioritizationBalanced;
  if (opts->quality >= 90u) {
    prio = AVCapturePhotoQualityPrioritizationQuality;
  } else if (opts->quality > 0u && opts->quality <= 50u) {
    prio = AVCapturePhotoQualityPrioritizationSpeed;
  }
  /* iOS Bayer RAW rejects Balanced/Quality with a fatal NSInvalidArgumentException. */
  if (opts->format == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_DNG ||
      opts->format == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG) {
    prio = AVCapturePhotoQualityPrioritizationSpeed;
  }
  if (prio > photoOutput.maxPhotoQualityPrioritization) {
    prio = photoOutput.maxPhotoQualityPrioritization;
  }
  settings.photoQualityPrioritization = prio;

  NSString* targetMain = @"";
  NSString* targetRaw = @"";
  nve_resolve_photo_paths_ns(reqPath, opts->format, actualHeif, &targetMain, &targetRaw);

  NveCameraApplePhotoOp* op = [[NveCameraApplePhotoOp alloc] init];
  op.requestId = request_id;
  op.onDone = on_done;
  op.doneCtx = done_ctx;
  op.targetMainPath = targetMain;
  op.targetRawPath = targetRaw;
  op.format = opts->format;
  op.preserveExif = opts->preserve_exif;
  op.isMirrored = is_mirrored;
  op.orientationDeg = orientation_deg;
  op.onRelease = on_release;

  if (register_op != nil && !register_op(op)) {
    nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return nil;
  }

  [photoOutput capturePhotoWithSettings:settings delegate:op];
  return op;
}

void nve_cam_apple_photo_cancel_op(NveCameraApplePhotoOp* op, int32_t err_code) {
  if (op != nil) {
    [op completeWithError:err_code];
  }
}

uint64_t nve_cam_apple_photo_op_req_id(NveCameraApplePhotoOp* op) {
  return op != nil ? op.requestId : 0u;
}
