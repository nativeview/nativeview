/* Still-photo capture delegate (`AVCapturePhotoOutput`) supporting JPEG/HEIF/RAW/ProRAW/RAW+JPEG,
 * `CGImageSourceCopyPropertiesAtIndex` EXIF extraction, optional EXIF stripping, and guaranteed
 * single-shot completion on normal capture, session close, error, or cancellation. */
#import "nve_camera_apple_internal.h"

#import <ImageIO/ImageIO.h>
#include <math.h>
#include <stdatomic.h>
#include <string.h>
#include <time.h>

#ifdef NVE_CAMERA_APPLE_RUST_BUILD
#define NveCameraApplePhotoOp NveCameraAppleRustPhotoOp
#endif

typedef struct NvePhotoExifMeta {
  uint32_t width;
  uint32_t height;
  float iso;
  uint64_t exposure_duration_ns;
  float aperture_f_number;
  float focal_length_mm;
} NvePhotoExifMeta;

static void nve_extract_photo_exif(NSData* data, NvePhotoExifMeta* out) {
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
          expSec.doubleValue > 0.0) {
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
  NSMutableData* stripped = [NSMutableData dataWithCapacity:data.length];
  CGImageDestinationRef dst =
      CGImageDestinationCreateWithData((__bridge CFMutableDataRef)stripped, uti, 1, NULL);
  if (dst == NULL) {
    CFRelease(src);
    return data;
  }
  NSDictionary* removeKeys = @{
    (__bridge NSString*)kCGImagePropertyExifDictionary : (id)kCFNull,
    (__bridge NSString*)kCGImagePropertyGPSDictionary : (id)kCFNull,
    (__bridge NSString*)kCGImagePropertyTIFFDictionary : (id)kCFNull,
    (__bridge NSString*)kCGImagePropertyMakerAppleDictionary : (id)kCFNull,
  };
  CGImageDestinationAddImageFromSource(dst, src, 0, (__bridge CFDictionaryRef)removeKeys);
  const bool ok = CGImageDestinationFinalize(dst);
  CFRelease(dst);
  CFRelease(src);
  return (ok && stripped.length > 0u) ? stripped : data;
}

@interface NveCameraApplePhotoOp : NSObject <AVCapturePhotoCaptureDelegate> {
 @public
  atomic_bool _completed;
}
@property(nonatomic, assign) uint64_t requestId;
@property(nonatomic, assign) NveAsyncBytesDone onDone;
@property(nonatomic, assign) void* doneCtx;
@property(nonatomic, copy) NSString* requestedPath;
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
    atomic_init(&_completed, false);
  }
  return self;
}

- (void)completeWithError:(int32_t)errCode {
  if (atomic_exchange(&_completed, true)) return;
  NveAsyncBytesDone done = self.onDone;
  void* ctx = self.doneCtx;
  uint64_t req = self.requestId;
  void (^rel)(NveCameraApplePhotoOp*) = self.onRelease;
  self.onRelease = nil;
  if (rel != nil) rel(self);
  nve_mod_camera_take_photo_complete_err(done, ctx, req, errCode);
}

- (void)completeSuccess {
  if (atomic_exchange(&_completed, true)) return;
  NveAsyncBytesDone done = self.onDone;
  void* ctx = self.doneCtx;
  uint64_t req = self.requestId;
  void (^rel)(NveCameraApplePhotoOp*) = self.onRelease;
  self.onRelease = nil;
  if (rel != nil) rel(self);

  NSString* mainPath = self.savedMainPath.length > 0u ? self.savedMainPath : (self.savedRawPath ?: @"");
  NveHybridCapturedPhotoView view;
  memset(&view, 0, sizeof(view));
  view.file_path = nve_c11_str_view(mainPath.UTF8String ?: "");
  view.width = self.capturedWidth;
  view.height = self.capturedHeight;
  view.orientation_deg = self.orientationDeg;
  view.is_mirrored = self.isMirrored;
  view.timestamp_ns = self.capturedTimestampNs;
  view.has_raw_file_path = self.savedRawPath.length > 0u;
  view.raw_file_path =
      view.has_raw_file_path ? nve_c11_str_view(self.savedRawPath.UTF8String ?: "") : nve_c11_str_view("");
  view.iso = self.capturedIso;
  view.exposure_duration_ns = self.capturedExposureNs;
  view.aperture_f_number = self.capturedAperture;
  view.focal_length_mm = self.capturedFocalLength;
  nve_mod_camera_take_photo_complete_ok(done, ctx, req, &view);
}

- (NSString*)resolveOutputPathForRaw:(bool)isRaw {
  NSString* ext = isRaw ? @"dng"
                        : (self.format == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_HEIF ? @"heic" : @"jpg");
  if (self.requestedPath.length > 0u) {
    if (self.format == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG && isRaw) {
      return [self.requestedPath.stringByDeletingPathExtension stringByAppendingPathExtension:@"dng"];
    }
    return self.requestedPath;
  }
  NSString* uuid = [NSUUID UUID].UUIDString;
  return [NSTemporaryDirectory()
      stringByAppendingPathComponent:[NSString stringWithFormat:@"nve-photo-%@.%@", uuid, ext]];
}

- (void)captureOutput:(AVCapturePhotoOutput*)output
    didFinishProcessingPhoto:(AVCapturePhoto*)photo
                       error:(NSError*)error {
  (void)output;
  @autoreleasepool {
    if (atomic_load(&_completed)) return;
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
    NvePhotoExifMeta exif;
    nve_extract_photo_exif(rawData, &exif);
    NSData* writeData = isRaw ? rawData : nve_strip_exif_if_needed(rawData, self.preserveExif);

    NSString* outPath = [self resolveOutputPathForRaw:isRaw];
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

    if (isRaw) {
      self.savedRawPath = outPath;
    } else {
      self.savedMainPath = outPath;
    }

    CMVideoDimensions dims = photo.resolvedSettings.photoDimensions;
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
      uint64_t ts_ns = nve_cam_cmtime_to_ns_u64(photo.timestamp);
      if (ts_ns == 0u) ts_ns = (uint64_t)clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
      self.capturedTimestampNs = ts_ns;
    }

    if (self.format != NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG ||
        (self.savedMainPath.length > 0u && self.savedRawPath.length > 0u)) {
      [self completeSuccess];
    }
  }
}

- (void)captureOutput:(AVCapturePhotoOutput*)output
    didFinishCaptureForResolvedSettings:(AVCaptureResolvedPhotoSettings*)resolvedSettings
                                  error:(NSError*)error {
  (void)output;
  (void)resolvedSettings;
  if (!atomic_load(&_completed)) {
    if (error == nil && (self.savedMainPath.length > 0u || self.savedRawPath.length > 0u)) {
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
    int32_t* out_err) {
  if (out_err != NULL) *out_err = NVE_MOD_OK;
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
        rawType = cand;
        break;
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
  AVCapturePhotoSettings* settings = nve_build_photo_settings(photoOutput, opts, reqPath, &settingsErr);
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
  if (prio > photoOutput.maxPhotoQualityPrioritization) {
    prio = photoOutput.maxPhotoQualityPrioritization;
  }
  settings.photoQualityPrioritization = prio;

  NveCameraApplePhotoOp* op = [[NveCameraApplePhotoOp alloc] init];
  op.requestId = request_id;
  op.onDone = on_done;
  op.doneCtx = done_ctx;
  op.requestedPath = reqPath;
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
