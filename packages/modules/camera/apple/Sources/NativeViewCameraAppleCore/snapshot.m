/* Instant preview-frame snapshot (`take_snapshot`) via retained `CVPixelBufferRef` ->
 * `VTCreateCGImageFromCVPixelBuffer` -> `ImageIO` JPEG/HEIF encoding on a serial off-thread
 * queue. Zero shutter lag, silent, no EXIF/RAW, immediate CoreVideo pool return. */
#import "internal.h"

#import <ImageIO/ImageIO.h>
#if NV_CAMERA_APPLE_HAS_AVCAPTURE
#import <VideoToolbox/VideoToolbox.h>
#endif
#include <math.h>
#include <stdatomic.h>
#include <string.h>
#include <time.h>

void nv_session_update_latest_pb(
    NvCameraAppleSessionObj* session,
    CVPixelBufferRef pb,
    uint64_t ts_ns,
    uint16_t rotation_deg,
    bool mirrored) {
  if (session == nil || pb == NULL || nv_session_is_closed(session)) return;
  const uint16_t norm_rot = (uint16_t)(((rotation_deg / 90u) % 4u) * 90u);
  CVPixelBufferRetain(pb);
  CVPixelBufferRef prev = NULL;
  os_unfair_lock_lock(&session->_stateLock);
  if (nv_session_is_closed(session) || !session->_active) {
    os_unfair_lock_unlock(&session->_stateLock);
    CVPixelBufferRelease(pb);
    return;
  }
  prev = session->_latestPixelBuffer;
  session->_latestPixelBuffer = pb;
  session->_latestFrameTimestampNs = ts_ns;
  session->_latestFrameRotationDeg = norm_rot;
  session->_latestFrameMirrored = mirrored;
  os_unfair_lock_unlock(&session->_stateLock);
  if (prev != NULL) {
    CVPixelBufferRelease(prev);
  }
}

void nv_session_clear_latest_pb(NvCameraAppleSessionObj* session) {
  if (session == nil) return;
  os_unfair_lock_lock(&session->_stateLock);
  CVPixelBufferRef prev = session->_latestPixelBuffer;
  session->_latestPixelBuffer = NULL;
  session->_latestFrameTimestampNs = 0u;
  session->_latestFrameRotationDeg = 0u;
  session->_latestFrameMirrored = false;
  os_unfair_lock_unlock(&session->_stateLock);
  if (prev != NULL) {
    CVPixelBufferRelease(prev);
  }
}

#if NV_CAMERA_APPLE_HAS_AVCAPTURE

static atomic_uint_fast64_t g_nv_apple_snapshot_seq = 0u;

uint16_t nv_cam_apple_connection_rotation_deg(AVCaptureConnection* connection) {
#if TARGET_OS_IOS
  if (connection == nil) return 0u;
  if (@available(iOS 17.0, *)) {
    const long deg = lround(connection.videoRotationAngle);
    const long norm = ((deg % 360L) + 360L) % 360L;
    return (uint16_t)(((norm / 90L) % 4L) * 90L);
  }
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
  switch (connection.videoOrientation) {
    case AVCaptureVideoOrientationPortrait:
      return 90u;
    case AVCaptureVideoOrientationPortraitUpsideDown:
      return 270u;
    case AVCaptureVideoOrientationLandscapeLeft:
      return 180u;
    case AVCaptureVideoOrientationLandscapeRight:
    default:
      return 0u;
  }
#pragma clang diagnostic pop
#else
  (void)connection;
  return 0u;
#endif
}

int32_t nv_cam_apple_set_active_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id, uint8_t active) {
  NvCameraAppleSessionObj* session =
      nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) return NV_MOD_NOT_FOUND;
  const bool want = active != 0u;
  CVPixelBufferRef stalePb = NULL;
  os_unfair_lock_lock(&session->_stateLock);
  session->_active = want;
  if (!want) {
    stalePb = session->_latestPixelBuffer;
    session->_latestPixelBuffer = NULL;
    session->_latestFrameTimestampNs = 0u;
    session->_latestFrameRotationDeg = 0u;
    session->_latestFrameMirrored = false;
  }
  os_unfair_lock_unlock(&session->_stateLock);
  if (stalePb != NULL) CVPixelBufferRelease(stalePb);

  dispatch_async(session.sessionQueue, ^{
    @autoreleasepool {
      if (nv_session_is_closed(session)) return;
      if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
        if (nv_session_video_device(session) == nil) {
          if (!want) {
            dispatch_sync(session.videoQueue, ^{});
            os_unfair_lock_lock(&session->_stateLock);
            CVPixelBufferRef postPb = NULL;
            if (!session->_active) {
              postPb = session->_latestPixelBuffer;
              session->_latestPixelBuffer = NULL;
              session->_latestFrameTimestampNs = 0u;
              session->_latestFrameRotationDeg = 0u;
              session->_latestFrameMirrored = false;
            }
            os_unfair_lock_unlock(&session->_stateLock);
            if (postPb != NULL) CVPixelBufferRelease(postPb);
          }
          [session emitSessionState:want ? NV_HYBRID_CAMERA_SESSION_STATE_ACTIVE
                                         : NV_HYBRID_CAMERA_SESSION_STATE_READY];
          return;
        }
        if (want && !session.captureSession.isRunning) {
          nv_cam_apple_start_running_preserving_format(session);
        } else if (!want) {
          if (session.captureSession.isRunning) {
            [session.captureSession stopRunning];
          }
          dispatch_sync(session.videoQueue, ^{});
          os_unfair_lock_lock(&session->_stateLock);
          CVPixelBufferRef postPb = NULL;
          if (!session->_active) {
            postPb = session->_latestPixelBuffer;
            session->_latestPixelBuffer = NULL;
            session->_latestFrameTimestampNs = 0u;
            session->_latestFrameRotationDeg = 0u;
            session->_latestFrameMirrored = false;
          }
          os_unfair_lock_unlock(&session->_stateLock);
          if (postPb != NULL) CVPixelBufferRelease(postPb);
        }
      }
    }
  });
  return NV_MOD_OK;
}

static int nv_snapshot_exif_orientation(uint16_t deg, bool mirrored) {
  switch (((deg / 90u) % 4u) * 90u) {
    case 90u:
      return mirrored ? 5 : 6;
    case 180u:
      return mirrored ? 4 : 3;
    case 270u:
      return mirrored ? 7 : 8;
    default:
      return mirrored ? 2 : 1;
  }
}

static NSString* nv_resolve_snapshot_path_ns(NSString* requestedPath, bool actualIsHeif) {
  if (requestedPath.length > 0u) return requestedPath;
  const uint64_t seq =
      (uint64_t)atomic_fetch_add_explicit(&g_nv_apple_snapshot_seq, 1u, memory_order_relaxed) + 1u;
  const uint64_t nowMs = (uint64_t)(clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1000000ull);
  NSString* ext = actualIsHeif ? @"heic" : @"jpg";
  NSString* name = [NSString stringWithFormat:@"nv-camera-snapshot-%llu-%llu.%@",
                                              (unsigned long long)nowMs,
                                              (unsigned long long)seq,
                                              ext];
  return [NSTemporaryDirectory() stringByAppendingPathComponent:name];
}

int32_t nv_cam_apple_take_snapshot_impl(
    NvCameraAppleCoreObj* coreObj,
    NvSurfaceToken surface,
    uint64_t request_id,
    uint32_t session_id,
    const uint8_t* opts_ptr,
    size_t opts_len,
    NvAsyncBytesDone on_done,
    void* done_ctx) {
  if (coreObj == nil || on_done == NULL) return NV_MOD_INVALID_ARG;
  NvHybridSnapshotOptionsView opts;
  if (!nv_hybrid_camera_decode_snapshot_options_exact(opts_ptr, opts_len, &opts)) {
    return NV_MOD_CODEC;
  }
  if (nv_cam_apple_core_is_destroyed(coreObj) ||
      nv_cam_apple_cancel_is_recorded(coreObj, request_id)) {
    nv_mod_camera_take_snapshot_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
    return NV_MOD_OK;
  }
  if (opts.format == NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_DNG ||
      opts.format == NV_HYBRID_PHOTO_CAPTURE_FORMAT_APPLE_PRO_RAW ||
      opts.format == NV_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG) {
    nv_mod_camera_take_snapshot_complete_err(on_done, done_ctx, request_id, NV_MOD_UNSUPPORTED);
    return NV_MOD_OK;
  }

  NvCameraAppleSessionObj* session =
      nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) {
    nv_mod_camera_take_snapshot_complete_err(on_done, done_ctx, request_id, NV_MOD_NOT_FOUND);
    return NV_MOD_OK;
  }

  const uint8_t clampedQuality =
      opts.quality == 0u
          ? (uint8_t)NV_CAMERA_DEFAULT_SNAPSHOT_QUALITY
          : (opts.quality > 100u ? 100u : opts.quality);
  const NvHybridPhotoCaptureFormat fmt = opts.format;
  NSString* reqPath =
      opts.has_output_path ? nv_cam_apple_nsstring_from_view(opts.output_path) : nil;

  CVPixelBufferRef retainedPb = NULL;
  uint64_t frameTsNs = 0u;
  uint16_t frameRotDeg = 0u;
  bool frameMirrored = false;
  bool enqueued = false;
  bool wasClosed = false;
  __weak NvCameraAppleCoreObj* weakCore = coreObj;

  /* Hold `_stateLock` while checking `!closed && _active` and enqueuing onto `snapshotQueue` so
   * `close_session` / `core_destroy`'s `dispatch_sync(snapshotQueue, ^{})` barrier is strictly
   * ordered after every enqueued snapshot block. */
  os_unfair_lock_lock(&session->_stateLock);
  wasClosed = nv_session_is_closed(session);
  if (!wasClosed && session->_active && session->_latestPixelBuffer != NULL) {
    retainedPb = CVPixelBufferRetain(session->_latestPixelBuffer);
    frameTsNs = session->_latestFrameTimestampNs;
    frameRotDeg = session->_latestFrameRotationDeg;
    frameMirrored = session->_latestFrameMirrored;
    enqueued = true;
    dispatch_async(session.snapshotQueue, ^{
      @autoreleasepool {
        NvCameraAppleCoreObj* strongCore = weakCore;
        if (strongCore == nil || nv_session_is_closed(session) ||
            nv_cam_apple_core_is_destroyed(strongCore) ||
            nv_cam_apple_cancel_is_recorded(strongCore, request_id)) {
          CVPixelBufferRelease(retainedPb);
          nv_mod_camera_take_snapshot_complete_err(
              on_done, done_ctx, request_id, NV_MOD_CANCELLED);
          return;
        }

        const uint32_t width = (uint32_t)CVPixelBufferGetWidth(retainedPb);
        const uint32_t height = (uint32_t)CVPixelBufferGetHeight(retainedPb);
        CGImageRef cgImage = NULL;
        const OSStatus vtStatus = VTCreateCGImageFromCVPixelBuffer(retainedPb, NULL, &cgImage);
        /* Release our local ref; `cgImage` retains its backing buffer until `CGImageRelease`. */
        CVPixelBufferRelease(retainedPb);

        if (vtStatus != noErr || cgImage == NULL || width == 0u || height == 0u) {
          if (cgImage != NULL) CGImageRelease(cgImage);
          nv_mod_camera_take_snapshot_complete_err(
              on_done, done_ctx, request_id, NV_MOD_INTERNAL_ERROR);
          return;
        }

        const bool wantHeif = (fmt == NV_HYBRID_PHOTO_CAPTURE_FORMAT_HEIF);
        CFStringRef uti = CFSTR("public.jpeg");
        if (wantHeif) {
          NSArray* destTypes =
              (__bridge_transfer NSArray*)CGImageDestinationCopyTypeIdentifiers();
          if (![destTypes containsObject:@"public.heic"]) {
            CGImageRelease(cgImage);
            nv_mod_camera_take_snapshot_complete_err(
                on_done, done_ctx, request_id, NV_MOD_UNSUPPORTED);
            return;
          }
          uti = CFSTR("public.heic");
        }

        NSMutableData* outData = [NSMutableData data];
        CGImageDestinationRef dst =
            CGImageDestinationCreateWithData((__bridge CFMutableDataRef)outData, uti, 1, NULL);
        if (dst == NULL) {
          CGImageRelease(cgImage);
          nv_mod_camera_take_snapshot_complete_err(
              on_done, done_ctx, request_id, NV_MOD_INTERNAL_ERROR);
          return;
        }
        NSDictionary* destProps = @{
          (__bridge NSString*)kCGImageDestinationLossyCompressionQuality :
              @((double)clampedQuality / 100.0),
          (__bridge NSString*)kCGImagePropertyOrientation :
              @(nv_snapshot_exif_orientation(frameRotDeg, frameMirrored)),
        };
        CGImageDestinationAddImage(dst, cgImage, (__bridge CFDictionaryRef)destProps);
        const bool finalized = CGImageDestinationFinalize(dst);
        CFRelease(dst);
        CGImageRelease(cgImage);

        if (!finalized || outData.length == 0u) {
          nv_mod_camera_take_snapshot_complete_err(
              on_done, done_ctx, request_id, NV_MOD_IO_ERROR);
          return;
        }

        if (nv_session_is_closed(session) || nv_cam_apple_core_is_destroyed(strongCore) ||
            nv_cam_apple_cancel_is_recorded(strongCore, request_id)) {
          nv_mod_camera_take_snapshot_complete_err(
              on_done, done_ctx, request_id, NV_MOD_CANCELLED);
          return;
        }

        NSString* outPath = nv_resolve_snapshot_path_ns(reqPath, wantHeif);
        NSString* parent = outPath.stringByDeletingLastPathComponent;
        if (parent.length > 0u) {
          [[NSFileManager defaultManager] createDirectoryAtPath:parent
                                    withIntermediateDirectories:YES
                                                     attributes:nil
                                                          error:nil];
        }
        NSError* writeErr = nil;
        if (![outData writeToFile:outPath options:NSDataWritingAtomic error:&writeErr]) {
          nv_mod_camera_take_snapshot_complete_err(
              on_done, done_ctx, request_id, NV_MOD_IO_ERROR);
          return;
        }

        NvHybridCapturedPhotoView view;
        memset(&view, 0, sizeof(view));
        view.file_path = nv_c11_str_view(outPath.UTF8String ?: "");
        view.width = width;
        view.height = height;
        view.orientation_deg = frameRotDeg;
        view.is_mirrored = frameMirrored;
        view.timestamp_ns =
            frameTsNs != 0u ? frameTsNs : (uint64_t)clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
        view.has_raw_file_path = false;
        view.raw_file_path = nv_c11_str_view("");
        nv_mod_camera_take_snapshot_complete_ok(on_done, done_ctx, request_id, &view);
      }
    });
  }
  os_unfair_lock_unlock(&session->_stateLock);

  if (!enqueued) {
    nv_mod_camera_take_snapshot_complete_err(
        on_done, done_ctx, request_id, wasClosed ? NV_MOD_CANCELLED : NV_MOD_NOT_FOUND);
  }
  return NV_MOD_OK;
}

#endif /* NV_CAMERA_APPLE_HAS_AVCAPTURE */
