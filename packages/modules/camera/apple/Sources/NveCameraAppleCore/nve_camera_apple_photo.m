/* Still-photo capture delegate (`AVCapturePhotoOutput`) with guaranteed single-shot completion
 * on normal capture, session close, error, or cancellation (zero hung futures). */
#import "nve_camera_apple_internal.h"

#import <ImageIO/ImageIO.h>
#include <stdatomic.h>
#include <time.h>

#ifdef NVE_CAMERA_APPLE_RUST_BUILD
#define NveCameraApplePhotoOp NveCameraAppleRustPhotoOp
#endif

@interface NveCameraApplePhotoOp : NSObject <AVCapturePhotoCaptureDelegate> {
 @public
  atomic_bool _completed;
}
@property(nonatomic, assign) uint64_t requestId;
@property(nonatomic, assign) NveAsyncBytesDone onDone;
@property(nonatomic, assign) void* doneCtx;
@property(nonatomic, copy) NSString* requestedPath;
@property(nonatomic, assign) bool isMirrored;
@property(nonatomic, assign) uint16_t orientationDeg;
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

- (void)completeWithPhotoPath:(NSString*)path
                        width:(uint32_t)width
                       height:(uint32_t)height
                  timestampNs:(uint64_t)timestampNs {
  if (atomic_exchange(&_completed, true)) return;
  NveAsyncBytesDone done = self.onDone;
  void* ctx = self.doneCtx;
  uint64_t req = self.requestId;
  void (^rel)(NveCameraApplePhotoOp*) = self.onRelease;
  self.onRelease = nil;
  if (rel != nil) rel(self);

  const char* utf8 = path.UTF8String ?: "";
  NveHybridCapturedPhotoView view;
  view.file_path = nve_c11_str_view(utf8);
  view.width = width;
  view.height = height;
  view.orientation_deg = self.orientationDeg;
  view.is_mirrored = self.isMirrored;
  view.timestamp_ns = timestampNs;
  nve_mod_camera_take_photo_complete_ok(done, ctx, req, &view);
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
    NSData* data = [photo fileDataRepresentation];
    if (data == nil || data.length == 0u) {
      [self completeWithError:NVE_MOD_IO_ERROR];
      return;
    }

    NSString* outPath = self.requestedPath;
    if (outPath.length == 0u) {
      NSString* ext = @"jpg";
      NSString* uuid = [NSUUID UUID].UUIDString;
      outPath = [NSTemporaryDirectory()
          stringByAppendingPathComponent:[NSString stringWithFormat:@"nve-photo-%@.%@", uuid, ext]];
    }
    NSString* parent = outPath.stringByDeletingLastPathComponent;
    if (parent.length > 0u) {
      [[NSFileManager defaultManager] createDirectoryAtPath:parent
                                withIntermediateDirectories:YES
                                                 attributes:nil
                                                      error:nil];
    }
    NSError* writeErr = nil;
    if (![data writeToFile:outPath options:NSDataWritingAtomic error:&writeErr]) {
      [self completeWithError:NVE_MOD_IO_ERROR];
      return;
    }

    uint32_t width = 0u;
    uint32_t height = 0u;
    CMVideoDimensions dims = photo.resolvedSettings.photoDimensions;
    if (dims.width > 0 && dims.height > 0) {
      width = (uint32_t)dims.width;
      height = (uint32_t)dims.height;
    } else {
      CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
      if (src != NULL) {
        NSDictionary* props =
            (__bridge_transfer NSDictionary*)CGImageSourceCopyPropertiesAtIndex(src, 0, NULL);
        NSNumber* pw = props[(__bridge NSString*)kCGImagePropertyPixelWidth];
        NSNumber* ph = props[(__bridge NSString*)kCGImagePropertyPixelHeight];
        if (pw != nil && ph != nil) {
          width = pw.unsignedIntValue;
          height = ph.unsignedIntValue;
        }
        CFRelease(src);
      }
    }

    uint64_t ts_ns = nve_cam_cmtime_to_ns_u64(photo.timestamp);
    if (ts_ns == 0u) {
      ts_ns = (uint64_t)clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
    }
    [self completeWithPhotoPath:outPath width:width height:height timestampNs:ts_ns];
  }
}

- (void)captureOutput:(AVCapturePhotoOutput*)output
    didFinishCaptureForResolvedSettings:(AVCaptureResolvedPhotoSettings*)resolvedSettings
                                  error:(NSError*)error {
  (void)output;
  (void)resolvedSettings;
  if (!atomic_load(&_completed)) {
    [self completeWithError:(error != nil ? NVE_MOD_IO_ERROR : NVE_MOD_INTERNAL_ERROR)];
  }
}

@end

/* Helpers invoked by `nve_camera_apple_session.m` to launch or cancel photo capture operations. */
#ifdef NVE_CAMERA_APPLE_RUST_BUILD
#define nve_cam_apple_photo_begin nve_cam_apple_rs_photo_begin
#define nve_cam_apple_photo_cancel_op nve_cam_apple_rs_photo_cancel_op
#define nve_cam_apple_photo_op_req_id nve_cam_apple_rs_photo_op_req_id
#endif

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
  bool wantHeif = false;
  if (reqPath.length > 0u) {
    NSString* ext = reqPath.pathExtension.lowercaseString;
    if ([ext isEqualToString:@"heic"] || [ext isEqualToString:@"heif"]) {
      wantHeif = true;
    }
  }

  AVCapturePhotoSettings* settings = nil;
  if (wantHeif && [photoOutput.availablePhotoCodecTypes containsObject:AVVideoCodecTypeHEVC]) {
    settings = [AVCapturePhotoSettings photoSettingsWithFormat:@{AVVideoCodecKey : AVVideoCodecTypeHEVC}];
  } else if ([photoOutput.availablePhotoCodecTypes containsObject:AVVideoCodecTypeJPEG]) {
    settings = [AVCapturePhotoSettings photoSettingsWithFormat:@{AVVideoCodecKey : AVVideoCodecTypeJPEG}];
  } else {
    settings = [AVCapturePhotoSettings photoSettings];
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
