/* Instant preview-frame snapshot (`take_snapshot`) via retained `CVPixelBufferRef` ->
 * `VTCreateCGImageFromCVPixelBuffer` -> `ImageIO` JPEG/HEIF encoding on a serial off-thread
 * queue. Zero shutter lag, silent, no EXIF/RAW, immediate CoreVideo pool return. */
#import "nve_camera_apple_internal.h"

#import <ImageIO/ImageIO.h>
#import <VideoToolbox/VideoToolbox.h>
#include <stdatomic.h>
#include <string.h>
#include <time.h>

static atomic_uint_fast64_t g_nve_apple_snapshot_seq = 0u;

static int nve_snapshot_deg_to_exif_orientation(uint16_t deg) {
  switch (((deg / 90u) % 4u) * 90u) {
    case 90u:
      return 6;
    case 180u:
      return 3;
    case 270u:
      return 8;
    default:
      return 1;
  }
}

void nve_session_update_latest_pb(
    NveCameraAppleSessionObj* session,
    CVPixelBufferRef pb,
    uint64_t ts_ns,
    uint16_t rotation_deg,
    bool mirrored) {
  if (session == nil || pb == NULL || nve_session_is_closed(session)) return;
  const uint16_t norm_rot = (uint16_t)(((rotation_deg / 90u) % 4u) * 90u);
  CVPixelBufferRetain(pb);
  CVPixelBufferRef prev = NULL;
  os_unfair_lock_lock(&session->_stateLock);
  if (nve_session_is_closed(session)) {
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

void nve_session_clear_latest_pb(NveCameraAppleSessionObj* session) {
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

static NSString* nve_resolve_snapshot_path_ns(NSString* requestedPath, bool actualIsHeif) {
  if (requestedPath.length > 0u) return requestedPath;
  const uint64_t seq =
      (uint64_t)atomic_fetch_add_explicit(&g_nve_apple_snapshot_seq, 1u, memory_order_relaxed) + 1u;
  const uint64_t nowMs = (uint64_t)(clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1000000ull);
  NSString* ext = actualIsHeif ? @"heic" : @"jpg";
  NSString* name = [NSString stringWithFormat:@"nve-camera-snapshot-%llu-%llu.%@",
                                              (unsigned long long)nowMs,
                                              (unsigned long long)seq,
                                              ext];
  return [NSTemporaryDirectory() stringByAppendingPathComponent:name];
}

int32_t nve_cam_apple_take_snapshot_impl(
    NveCameraAppleCoreObj* coreObj,
    NveSurfaceToken surface,
    uint64_t request_id,
    uint32_t session_id,
    const uint8_t* opts_ptr,
    size_t opts_len,
    NveAsyncBytesDone on_done,
    void* done_ctx) {
  if (coreObj == nil || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveHybridSnapshotOptionsView opts;
  if (!nve_hybrid_camera_decode_snapshot_options_exact(opts_ptr, opts_len, &opts)) {
    return NVE_MOD_CODEC;
  }
  if (nve_cam_apple_core_is_destroyed(coreObj) ||
      nve_cam_apple_cancel_is_recorded(coreObj, request_id)) {
    nve_mod_camera_take_snapshot_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  if (opts.format == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_DNG ||
      opts.format == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_APPLE_PRO_RAW ||
      opts.format == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_RAW_PLUS_JPEG) {
    nve_mod_camera_take_snapshot_complete_err(on_done, done_ctx, request_id, NVE_MOD_UNSUPPORTED);
    return NVE_MOD_OK;
  }

  NveCameraAppleSessionObj* session =
      nve_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) {
    nve_mod_camera_take_snapshot_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }

  CVPixelBufferRef retainedPb = NULL;
  uint64_t frameTsNs = 0u;
  uint16_t frameRotDeg = 0u;
  bool frameMirrored = false;
  os_unfair_lock_lock(&session->_stateLock);
  if (!nve_session_is_closed(session) && session->_latestPixelBuffer != NULL) {
    retainedPb = CVPixelBufferRetain(session->_latestPixelBuffer);
    frameTsNs = session->_latestFrameTimestampNs;
    frameRotDeg = session->_latestFrameRotationDeg;
    frameMirrored = session->_latestFrameMirrored;
  }
  os_unfair_lock_unlock(&session->_stateLock);

  if (retainedPb == NULL) {
    nve_mod_camera_take_snapshot_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }

  const uint8_t clampedQuality =
      opts.quality == 0u
          ? (uint8_t)NVE_CAMERA_DEFAULT_SNAPSHOT_QUALITY
          : (opts.quality > 100u ? 100u : opts.quality);
  const NveHybridPhotoCaptureFormat fmt = opts.format;
  NSString* reqPath =
      opts.has_output_path ? nve_cam_apple_nsstring_from_view(opts.output_path) : nil;

  __weak NveCameraAppleCoreObj* weakCore = coreObj;
  dispatch_async(session.snapshotQueue, ^{
    @autoreleasepool {
      NveCameraAppleCoreObj* strongCore = weakCore;
      if (strongCore == nil || nve_session_is_closed(session) ||
          nve_cam_apple_core_is_destroyed(strongCore) ||
          nve_cam_apple_cancel_is_recorded(strongCore, request_id)) {
        CVPixelBufferRelease(retainedPb);
        nve_mod_camera_take_snapshot_complete_err(
            on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
        return;
      }

      const uint32_t width = (uint32_t)CVPixelBufferGetWidth(retainedPb);
      const uint32_t height = (uint32_t)CVPixelBufferGetHeight(retainedPb);
      CGImageRef cgImage = NULL;
      const OSStatus vtStatus = VTCreateCGImageFromCVPixelBuffer(retainedPb, NULL, &cgImage);
      /* Return the pixel buffer to CoreVideo's pool immediately before encoding or disk I/O. */
      CVPixelBufferRelease(retainedPb);

      if (vtStatus != noErr || cgImage == NULL || width == 0u || height == 0u) {
        if (cgImage != NULL) CGImageRelease(cgImage);
        nve_mod_camera_take_snapshot_complete_err(
            on_done, done_ctx, request_id, NVE_MOD_INTERNAL_ERROR);
        return;
      }

      bool wantHeif = (fmt == NVE_HYBRID_PHOTO_CAPTURE_FORMAT_HEIF);
      if (!wantHeif && reqPath.length > 0u) {
        NSString* ext = reqPath.pathExtension.lowercaseString;
        if ([ext isEqualToString:@"heic"] || [ext isEqualToString:@"heif"]) {
          wantHeif = true;
        }
      }
      CFStringRef uti = CFSTR("public.jpeg");
      bool actualHeif = false;
      if (wantHeif) {
        NSArray* destTypes =
            (__bridge_transfer NSArray*)CGImageDestinationCopyTypeIdentifiers();
        if ([destTypes containsObject:@"public.heic"]) {
          uti = CFSTR("public.heic");
          actualHeif = true;
        }
      }

      NSMutableData* outData = [NSMutableData data];
      CGImageDestinationRef dst =
          CGImageDestinationCreateWithData((__bridge CFMutableDataRef)outData, uti, 1, NULL);
      if (dst == NULL) {
        CGImageRelease(cgImage);
        nve_mod_camera_take_snapshot_complete_err(
            on_done, done_ctx, request_id, NVE_MOD_INTERNAL_ERROR);
        return;
      }
      NSDictionary* destProps = @{
        (__bridge NSString*)kCGImageDestinationLossyCompressionQuality :
            @((double)clampedQuality / 100.0),
        (__bridge NSString*)kCGImagePropertyOrientation :
            @(nve_snapshot_deg_to_exif_orientation(frameRotDeg)),
      };
      CGImageDestinationAddImage(dst, cgImage, (__bridge CFDictionaryRef)destProps);
      const bool finalized = CGImageDestinationFinalize(dst);
      CFRelease(dst);
      CGImageRelease(cgImage);

      if (!finalized || outData.length == 0u) {
        nve_mod_camera_take_snapshot_complete_err(on_done, done_ctx, request_id, NVE_MOD_IO_ERROR);
        return;
      }

      if (nve_session_is_closed(session) || nve_cam_apple_core_is_destroyed(strongCore) ||
          nve_cam_apple_cancel_is_recorded(strongCore, request_id)) {
        nve_mod_camera_take_snapshot_complete_err(
            on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
        return;
      }

      NSString* outPath = nve_resolve_snapshot_path_ns(reqPath, actualHeif);
      NSString* parent = outPath.stringByDeletingLastPathComponent;
      if (parent.length > 0u) {
        [[NSFileManager defaultManager] createDirectoryAtPath:parent
                                  withIntermediateDirectories:YES
                                                   attributes:nil
                                                        error:nil];
      }
      NSError* writeErr = nil;
      if (![outData writeToFile:outPath options:NSDataWritingAtomic error:&writeErr]) {
        nve_mod_camera_take_snapshot_complete_err(on_done, done_ctx, request_id, NVE_MOD_IO_ERROR);
        return;
      }

      NveHybridCapturedPhotoView view;
      memset(&view, 0, sizeof(view));
      view.file_path = nve_c11_str_view(outPath.UTF8String ?: "");
      view.width = width;
      view.height = height;
      view.orientation_deg = frameRotDeg;
      view.is_mirrored = frameMirrored;
      view.timestamp_ns =
          frameTsNs != 0u ? frameTsNs : (uint64_t)clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
      view.has_raw_file_path = false;
      view.raw_file_path = nve_c11_str_view("");
      nve_mod_camera_take_snapshot_complete_ok(on_done, done_ctx, request_id, &view);
    }
  });
  return NVE_MOD_OK;
}
