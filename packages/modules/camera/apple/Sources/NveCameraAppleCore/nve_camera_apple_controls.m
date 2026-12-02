/* Camera controls (`set_zoom`, `set_torch`, `focus_point`, `set_exposure_bias`),
 * session-bound photo/recording orchestration, and native `AVCaptureVideoPreviewLayer` hooks. */
#import "nve_camera_apple_internal.h"

#include <math.h>

int32_t nve_cam_apple_set_zoom_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id, float zoom) {
  if (!isfinite(zoom) || zoom <= 0.0f) return NVE_MOD_INVALID_ARG;
  NveCameraAppleSessionObj* session =
      nve_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) return NVE_MOD_NOT_FOUND;
#if TARGET_OS_IOS
  AVCaptureDevice* dev = nve_session_video_device(session);
  if (dev == nil) return NVE_MOD_NOT_FOUND;
  if (![dev lockForConfiguration:nil]) return NVE_MOD_IO_ERROR;
  CGFloat clamped = (CGFloat)zoom;
  if (clamped < dev.minAvailableVideoZoomFactor) clamped = dev.minAvailableVideoZoomFactor;
  if (clamped > dev.activeFormat.videoMaxZoomFactor) clamped = dev.activeFormat.videoMaxZoomFactor;
  dev.videoZoomFactor = clamped;
  [dev unlockForConfiguration];
  return NVE_MOD_OK;
#else
  (void)session;
  return NVE_MOD_UNSUPPORTED;
#endif
}

int32_t nve_cam_apple_set_torch_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraTorchMode mode) {
  if (!nve_hybrid_camera_is_valid_camera_torch_mode(mode)) return NVE_MOD_INVALID_ARG;
  NveCameraAppleSessionObj* session =
      nve_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) return NVE_MOD_NOT_FOUND;
  AVCaptureDevice* dev = nve_session_video_device(session);
  if (dev == nil) return NVE_MOD_NOT_FOUND;
  if (!dev.hasTorch) return NVE_MOD_UNSUPPORTED;
  AVCaptureTorchMode tm = AVCaptureTorchModeOff;
  if (mode == NVE_HYBRID_CAMERA_TORCH_MODE_ON) tm = AVCaptureTorchModeOn;
  else if (mode == NVE_HYBRID_CAMERA_TORCH_MODE_AUTO) tm = AVCaptureTorchModeAuto;
  if (![dev isTorchModeSupported:tm]) return NVE_MOD_UNSUPPORTED;
  if (![dev lockForConfiguration:nil]) return NVE_MOD_IO_ERROR;
  dev.torchMode = tm;
  [dev unlockForConfiguration];
  return NVE_MOD_OK;
}

int32_t nve_cam_apple_focus_point_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id, float x, float y) {
  if (!isfinite(x) || !isfinite(y) || x < 0.0f || x > 1.0f || y < 0.0f || y > 1.0f) {
    return NVE_MOD_INVALID_ARG;
  }
  NveCameraAppleSessionObj* session =
      nve_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) return NVE_MOD_NOT_FOUND;
  AVCaptureDevice* dev = nve_session_video_device(session);
  if (dev == nil) return NVE_MOD_NOT_FOUND;
  const bool canFocus = dev.isFocusPointOfInterestSupported ? true : false;
  const bool canExpose = dev.isExposurePointOfInterestSupported ? true : false;
  if (!canFocus && !canExpose) return NVE_MOD_UNSUPPORTED;
  if (![dev lockForConfiguration:nil]) return NVE_MOD_IO_ERROR;
  const CGPoint pt = CGPointMake((CGFloat)x, (CGFloat)y);
  if (canFocus) {
    dev.focusPointOfInterest = pt;
    if ([dev isFocusModeSupported:AVCaptureFocusModeAutoFocus]) {
      dev.focusMode = AVCaptureFocusModeAutoFocus;
    } else if ([dev isFocusModeSupported:AVCaptureFocusModeContinuousAutoFocus]) {
      dev.focusMode = AVCaptureFocusModeContinuousAutoFocus;
    }
  }
  if (canExpose) {
    dev.exposurePointOfInterest = pt;
    if ([dev isExposureModeSupported:AVCaptureExposureModeAutoExpose]) {
      dev.exposureMode = AVCaptureExposureModeAutoExpose;
    } else if ([dev isExposureModeSupported:AVCaptureExposureModeContinuousAutoExposure]) {
      dev.exposureMode = AVCaptureExposureModeContinuousAutoExposure;
    }
  }
  [dev unlockForConfiguration];
  return NVE_MOD_OK;
}

int32_t nve_cam_apple_set_exposure_bias_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id, float ev) {
  if (!isfinite(ev)) return NVE_MOD_INVALID_ARG;
  NveCameraAppleSessionObj* session =
      nve_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) return NVE_MOD_NOT_FOUND;
#if TARGET_OS_IOS
  AVCaptureDevice* dev = nve_session_video_device(session);
  if (dev == nil) return NVE_MOD_NOT_FOUND;
  if (![dev lockForConfiguration:nil]) return NVE_MOD_IO_ERROR;
  float clamped = ev;
  if (clamped < dev.minExposureTargetBias) clamped = dev.minExposureTargetBias;
  if (clamped > dev.maxExposureTargetBias) clamped = dev.maxExposureTargetBias;
  [dev setExposureTargetBias:clamped completionHandler:nil];
  [dev unlockForConfiguration];
  return NVE_MOD_OK;
#else
  (void)session;
  return NVE_MOD_UNSUPPORTED;
#endif
}

void nve_cam_apple_session_cancel_all_photos(NveCameraAppleSessionObj* session) {
  os_unfair_lock_lock(&session->_stateLock);
  NSArray<NveCameraApplePhotoOp*>* ops = [session.pendingPhotos copy];
  [session.pendingPhotos removeAllObjects];
  os_unfair_lock_unlock(&session->_stateLock);
  for (NveCameraApplePhotoOp* op in ops) {
    nve_cam_apple_photo_cancel_op(op, NVE_MOD_CANCELLED);
  }
}

void nve_cam_apple_session_cancel_photo_req(NveCameraAppleSessionObj* session, uint64_t request_id) {
  NveCameraApplePhotoOp* target = nil;
  os_unfair_lock_lock(&session->_stateLock);
  for (NveCameraApplePhotoOp* op in session.pendingPhotos) {
    if (nve_cam_apple_photo_op_req_id(op) == request_id) {
      target = op;
      [session.pendingPhotos removeObject:op];
      break;
    }
  }
  os_unfair_lock_unlock(&session->_stateLock);
  if (target != nil) {
    nve_cam_apple_photo_cancel_op(target, NVE_MOD_CANCELLED);
  }
}

int32_t nve_cam_apple_take_photo_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx) {
  if (coreObj == nil || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveHybridPhotoCaptureOptionsView opts;
  if (!nve_hybrid_camera_decode_photo_capture_options_exact(opts_ptr, opts_len, &opts)) {
    return NVE_MOD_CODEC;
  }
  NveCameraAppleSessionObj* session =
      nve_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) {
    nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }
  if (nve_session_photo_output(session) == nil) {
    nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_UNSUPPORTED);
    return NVE_MOD_OK;
  }
  NSData* optsCopy =
      (opts_len > 0u && opts_ptr != NULL) ? [NSData dataWithBytes:opts_ptr length:opts_len] : [NSData data];
  __weak NveCameraAppleCoreObj* weakCore = coreObj;
  dispatch_async(session.sessionQueue, ^{
    @autoreleasepool {
      NveCameraAppleCoreObj* strongCore = weakCore;
      if (strongCore == nil || nve_session_is_closed(session) ||
          nve_cam_apple_core_is_destroyed(strongCore) ||
          nve_cam_apple_cancel_is_recorded(strongCore, request_id)) {
        nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
        return;
      }
      AVCapturePhotoOutput* photoOut = nve_session_photo_output(session);
      if (photoOut == nil) {
        nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_UNSUPPORTED);
        return;
      }
      NveHybridPhotoCaptureOptionsView localOpts;
      if (!nve_hybrid_camera_decode_photo_capture_options_exact(
              (const uint8_t*)optsCopy.bytes, optsCopy.length, &localOpts)) {
        nve_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NVE_MOD_CODEC);
        return;
      }
      os_unfair_lock_lock(&session->_stateLock);
      const bool front = session.isFrontCamera;
      os_unfair_lock_unlock(&session->_stateLock);
      __weak NveCameraAppleSessionObj* weakSess = session;
      (void)nve_cam_apple_photo_begin(
          photoOut, request_id, &localOpts, front, 0u, on_done, done_ctx,
          ^bool(NveCameraApplePhotoOp* newOp) {
            os_unfair_lock_lock(&session->_stateLock);
            if (nve_session_is_closed(session)) {
              os_unfair_lock_unlock(&session->_stateLock);
              return false;
            }
            [session.pendingPhotos addObject:newOp];
            os_unfair_lock_unlock(&session->_stateLock);
            return true;
          },
          ^(NveCameraApplePhotoOp* doneOp) {
            NveCameraAppleSessionObj* strong = weakSess;
            if (strong == nil) return;
            os_unfair_lock_lock(&strong->_stateLock);
            [strong.pendingPhotos removeObject:doneOp];
            os_unfair_lock_unlock(&strong->_stateLock);
          });
    }
  });
  return NVE_MOD_OK;
}

int32_t nve_cam_apple_start_recording_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx) {
  if (coreObj == nil || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveHybridRecordingOptionsView opts;
  if (!nve_hybrid_camera_decode_recording_options_exact(opts_ptr, opts_len, &opts)) {
    return NVE_MOD_CODEC;
  }
  NveCameraAppleSessionObj* session =
      nve_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) {
    nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }
  NSData* optsCopy =
      (opts_len > 0u && opts_ptr != NULL) ? [NSData dataWithBytes:opts_ptr length:opts_len] : [NSData data];
  __weak NveCameraAppleCoreObj* weakCore = coreObj;
  dispatch_async(session.sessionQueue, ^{
    @autoreleasepool {
      NveCameraAppleCoreObj* strongCore = weakCore;
      if (strongCore == nil || nve_session_is_closed(session) ||
          nve_cam_apple_core_is_destroyed(strongCore) ||
          nve_cam_apple_cancel_is_recorded(strongCore, request_id)) {
        nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
        return;
      }
      os_unfair_lock_lock(&session->_stateLock);
      const bool already = (session.recorder != nil);
      const uint32_t w = session.activeWidth;
      const uint32_t h = session.activeHeight;
      os_unfair_lock_unlock(&session->_stateLock);
      if (already) {
        nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_INVALID_ARG);
        return;
      }
      NveHybridRecordingOptionsView localOpts;
      if (!nve_hybrid_camera_decode_recording_options_exact(
              (const uint8_t*)optsCopy.bytes, optsCopy.length, &localOpts)) {
        nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_CODEC);
        return;
      }
      NSString* outPath = nve_cam_apple_nsstring_from_view(localOpts.output_path);
      int32_t st = NVE_MOD_INTERNAL_ERROR;
      NveCameraAppleRecorderObj* rec = nve_cam_apple_recorder_obj_start(
          outPath.UTF8String, w, h, localOpts.video_bitrate_bps,
          localOpts.enable_audio && session.audioOutput != nil, &st);
      if (rec == nil) {
        nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, st);
        return;
      }
      nve_cam_apple_recorder_obj_set_limits(rec, localOpts.max_duration_ms, localOpts.max_file_size_bytes);
      nve_cam_apple_recorder_obj_set_progress_sink(rec, strongCore, session.surface, session_id);
      os_unfair_lock_lock(&session->_stateLock);
      if (nve_session_is_closed(session) || session.recorder != nil) {
        os_unfair_lock_unlock(&session->_stateLock);
        (void)nve_cam_apple_recorder_obj_cancel(rec);
        nve_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
        return;
      }
      session.recorder = rec;
      os_unfair_lock_unlock(&session->_stateLock);
      nve_mod_camera_start_recording_complete_ok(on_done, done_ctx, request_id);
    }
  });
  return NVE_MOD_OK;
}

int32_t nve_cam_apple_pause_recording_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id) {
  NveCameraAppleSessionObj* session =
      nve_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) return NVE_MOD_NOT_FOUND;
  os_unfair_lock_lock(&session->_stateLock);
  NveCameraAppleRecorderObj* rec = session.recorder;
  os_unfair_lock_unlock(&session->_stateLock);
  return rec != nil ? nve_cam_apple_recorder_obj_pause(rec) : NVE_MOD_NOT_FOUND;
}

int32_t nve_cam_apple_resume_recording_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id) {
  NveCameraAppleSessionObj* session =
      nve_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) return NVE_MOD_NOT_FOUND;
  os_unfair_lock_lock(&session->_stateLock);
  NveCameraAppleRecorderObj* rec = session.recorder;
  os_unfair_lock_unlock(&session->_stateLock);
  return rec != nil ? nve_cam_apple_recorder_obj_resume(rec) : NVE_MOD_NOT_FOUND;
}

int32_t nve_cam_apple_stop_recording_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NveAsyncBytesDone on_done, void* done_ctx) {
  if (coreObj == nil || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveCameraAppleSessionObj* session =
      nve_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) {
    nve_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }
  os_unfair_lock_lock(&session->_stateLock);
  NveCameraAppleRecorderObj* rec = session.recorder;
  session.recorder = nil;
  os_unfair_lock_unlock(&session->_stateLock);
  if (rec == nil) {
    nve_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }
  nve_cam_apple_recorder_obj_stop_async(
      rec,
      ^(int32_t st, uint64_t dur_ms, uint64_t bytes, uint32_t w, uint32_t h, bool has_audio, NSString* path) {
        if (st != NVE_MOD_OK) {
          nve_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, st);
          return;
        }
        NveHybridRecordedVideoView view;
        view.file_path = nve_c11_str_view(path.UTF8String ?: "");
        view.duration_ms = dur_ms;
        view.bytes_written = bytes;
        view.width = w;
        view.height = h;
        view.has_audio = has_audio;
        nve_mod_camera_stop_recording_complete_ok(on_done, done_ctx, request_id, &view);
      });
  return NVE_MOD_OK;
}

void nve_cam_apple_session_cancel_rec_sync(NveCameraAppleSessionObj* session) {
  os_unfair_lock_lock(&session->_stateLock);
  NveCameraAppleRecorderObj* rec = session.recorder;
  session.recorder = nil;
  os_unfair_lock_unlock(&session->_stateLock);
  if (rec != nil) {
    (void)nve_cam_apple_recorder_obj_cancel(rec);
  }
}

void nve_cam_apple_cancel_session_ops(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint64_t request_id) {
  for (NveCameraAppleSessionObj* session in nve_cam_apple_core_all_sessions(coreObj)) {
    if (nve_cam_surface_allows_session(surface, session.surface)) {
      nve_cam_apple_session_cancel_photo_req(session, request_id);
    }
  }
}

static CALayer* nve_resolve_host_layer(
    void* target_view_or_layer, bool is_layer, bool create_if_missing) {
  if (target_view_or_layer == NULL) return nil;
  if (is_layer) return (__bridge CALayer*)target_view_or_layer;
#if TARGET_OS_OSX
  __unsafe_unretained NSView* view = (__bridge NSView*)target_view_or_layer;
  if (create_if_missing) {
    view.wantsLayer = YES;
  } else if (!view.wantsLayer) {
    return nil;
  }
  return view.layer;
#elif TARGET_OS_IOS || (defined(TARGET_OS_VISION) && TARGET_OS_VISION)
  (void)create_if_missing;
  __unsafe_unretained UIView* view = (__bridge UIView*)target_view_or_layer;
  return view.layer;
#else
  (void)create_if_missing;
  return nil;
#endif
}

void nve_cam_apple_apply_preview_props(
    AVCaptureVideoPreviewLayer* layer, uint8_t resize_mode, uint8_t mirror_mode,
    uint8_t orientation_lock, bool is_front_camera) {
  if (layer == nil) return;
  switch (resize_mode) {
    case 1u:
      layer.videoGravity = AVLayerVideoGravityResizeAspect;
      break;
    case 2u:
      layer.videoGravity = AVLayerVideoGravityResize;
      break;
    default:
      layer.videoGravity = AVLayerVideoGravityResizeAspectFill;
      break;
  }
  AVCaptureConnection* conn = layer.connection;
  if (conn == nil) return;
  if (conn.isVideoMirroringSupported) {
    conn.automaticallyAdjustsVideoMirroring = NO;
    if (mirror_mode == 1u) conn.videoMirrored = NO;
    else if (mirror_mode == 2u) conn.videoMirrored = YES;
    else conn.videoMirrored = is_front_camera ? YES : NO;
  }
  if (orientation_lock >= 1u && orientation_lock <= 4u) {
    static const CGFloat kAngles[5] = {0.0, 90.0, 0.0, 180.0, 270.0};
    if (@available(macOS 14.0, iOS 17.0, *)) {
      const CGFloat angle = kAngles[orientation_lock];
      if ([conn isVideoRotationAngleSupported:angle]) conn.videoRotationAngle = angle;
    }
  }
}

int32_t nve_camera_apple_core_objc_attach_preview(
    void* core_objc_handle, uint32_t session_id, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  if (core_objc_handle == NULL || target_view_or_layer == NULL) return NVE_MOD_INVALID_ARG;
  NveCameraAppleCoreObj* coreObj = (__bridge NveCameraAppleCoreObj*)core_objc_handle;
  if (nve_cam_apple_core_is_destroyed(coreObj)) return NVE_MOD_NOT_FOUND;
  nve_camera_apple_core_objc_detach_preview(core_objc_handle, target_view_or_layer, is_layer);
  if (session_id == 0u) return NVE_MOD_OK;

  NveCameraAppleSessionObj* session = nve_cam_apple_session_lookup(coreObj, session_id);
  if (session == nil) return NVE_MOD_NOT_FOUND;

  __block int32_t rc = NVE_MOD_NOT_FOUND;
  dispatch_block_t attachBlock = ^{
    CALayer* hostLayer = nve_resolve_host_layer(target_view_or_layer, is_layer, true);
    if (hostLayer == nil || nve_session_is_closed(session)) return;
    AVCaptureVideoPreviewLayer* preview =
        [AVCaptureVideoPreviewLayer layerWithSession:session.captureSession];
    preview.frame = hostLayer.bounds;
#if TARGET_OS_OSX
    preview.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
#endif
    os_unfair_lock_lock(&session->_stateLock);
    const bool front = session.isFrontCamera;
    os_unfair_lock_unlock(&session->_stateLock);
    nve_cam_apple_apply_preview_props(preview, resize_mode, mirror_mode, orientation_lock, front);
    [hostLayer insertSublayer:preview atIndex:0u];

    NveCameraApplePreviewBinding* binding = [[NveCameraApplePreviewBinding alloc] init];
    binding.hostLayer = hostLayer;
    binding.previewLayer = preview;
    binding.resizeMode = resize_mode;
    binding.mirrorMode = mirror_mode;
    binding.orientationLock = orientation_lock;
    os_unfair_lock_lock(&session->_stateLock);
    if (nve_session_is_closed(session)) {
      os_unfair_lock_unlock(&session->_stateLock);
      preview.session = nil;
      [preview removeFromSuperlayer];
      return;
    }
    [session.previews addObject:binding];
    os_unfair_lock_unlock(&session->_stateLock);
    rc = NVE_MOD_OK;
  };
  if ([NSThread isMainThread]) attachBlock();
  else dispatch_sync(dispatch_get_main_queue(), attachBlock);
  return rc;
}

void nve_camera_apple_core_objc_detach_preview(
    void* core_objc_handle, void* target_view_or_layer, bool is_layer) {
  if (core_objc_handle == NULL || target_view_or_layer == NULL) return;
  NveCameraAppleCoreObj* coreObj = (__bridge NveCameraAppleCoreObj*)core_objc_handle;
  if (nve_cam_apple_core_is_destroyed(coreObj)) return;
  dispatch_block_t detachBlock = ^{
    CALayer* hostLayer = nve_resolve_host_layer(target_view_or_layer, is_layer, false);
    if (hostLayer == nil) return;
    for (NveCameraAppleSessionObj* session in nve_cam_apple_core_all_sessions(coreObj)) {
      NSMutableArray<NveCameraApplePreviewBinding*>* removed = [NSMutableArray array];
      os_unfair_lock_lock(&session->_stateLock);
      for (NSInteger i = (NSInteger)session.previews.count - 1; i >= 0; --i) {
        NveCameraApplePreviewBinding* b = session.previews[(NSUInteger)i];
        if (b.hostLayer == nil || b.hostLayer == hostLayer) {
          [removed addObject:b];
          [session.previews removeObjectAtIndex:(NSUInteger)i];
        }
      }
      os_unfair_lock_unlock(&session->_stateLock);
      for (NveCameraApplePreviewBinding* b in removed) {
        b.previewLayer.session = nil;
        [b.previewLayer removeFromSuperlayer];
      }
    }
  };
  if ([NSThread isMainThread]) detachBlock();
  else dispatch_sync(dispatch_get_main_queue(), detachBlock);
}

void nve_camera_apple_core_objc_update_preview_layout(
    void* core_objc_handle, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  if (core_objc_handle == NULL || target_view_or_layer == NULL) return;
  NveCameraAppleCoreObj* coreObj = (__bridge NveCameraAppleCoreObj*)core_objc_handle;
  if (nve_cam_apple_core_is_destroyed(coreObj)) return;
  dispatch_block_t updateBlock = ^{
    CALayer* hostLayer = nve_resolve_host_layer(target_view_or_layer, is_layer, false);
    if (hostLayer == nil) return;
    for (NveCameraAppleSessionObj* session in nve_cam_apple_core_all_sessions(coreObj)) {
      os_unfair_lock_lock(&session->_stateLock);
      NSArray<NveCameraApplePreviewBinding*>* bindings = [session.previews copy];
      const bool front = session.isFrontCamera;
      os_unfair_lock_unlock(&session->_stateLock);
      for (NveCameraApplePreviewBinding* b in bindings) {
        if (b.hostLayer == hostLayer) {
          b.previewLayer.frame = hostLayer.bounds;
          b.resizeMode = resize_mode;
          b.mirrorMode = mirror_mode;
          b.orientationLock = orientation_lock;
          nve_cam_apple_apply_preview_props(
              b.previewLayer, resize_mode, mirror_mode, orientation_lock, front);
        }
      }
    }
  };
  if ([NSThread isMainThread]) updateBlock();
  else dispatch_sync(dispatch_get_main_queue(), updateBlock);
}

int32_t nve_camera_apple_core_attach_preview(
    NveCameraAppleCore* core, uint32_t session_id, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  return nve_camera_apple_core_objc_attach_preview(
      nve_camera_apple_core_objc_handle(core), session_id, target_view_or_layer, is_layer,
      resize_mode, mirror_mode, orientation_lock);
}

void nve_camera_apple_core_detach_preview(
    NveCameraAppleCore* core, void* target_view_or_layer, bool is_layer) {
  nve_camera_apple_core_objc_detach_preview(
      nve_camera_apple_core_objc_handle(core), target_view_or_layer, is_layer);
}

void nve_camera_apple_core_update_preview_layout(
    NveCameraAppleCore* core, void* target_view_or_layer, bool is_layer,
    uint8_t resize_mode, uint8_t mirror_mode, uint8_t orientation_lock) {
  nve_camera_apple_core_objc_update_preview_layout(
      nve_camera_apple_core_objc_handle(core), target_view_or_layer, is_layer,
      resize_mode, mirror_mode, orientation_lock);
}
