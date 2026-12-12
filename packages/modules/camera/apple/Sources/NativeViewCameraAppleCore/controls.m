/* Camera controls (`set_zoom`, `ramp_zoom`, `cancel_zoom_ramp`, `set_torch`, `focus_point`,
 * `set_exposure_bias`, `set_manual_exposure`, `set_white_balance`, `set_3a_lock`) and
 * session-bound photo/recording orchestration. */
#import "internal.h"

#if NV_CAMERA_APPLE_HAS_AVCAPTURE

#include <math.h>

int32_t nv_cam_apple_set_zoom_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id, float zoom) {
  if (!isfinite(zoom) || zoom <= 0.0f) return NV_MOD_INVALID_ARG;
  NvCameraAppleSessionObj* session =
      nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) return NV_MOD_NOT_FOUND;
#if TARGET_OS_IOS
  AVCaptureDevice* dev = nv_session_video_device(session);
  if (dev == nil) return NV_MOD_NOT_FOUND;
  if (![dev lockForConfiguration:nil]) return NV_MOD_IO_ERROR;
  if (dev.isRampingVideoZoom) {
    [dev cancelVideoZoomRamp];
  }
  dev.videoZoomFactor = nv_cam_apple_clamp_zoom_for_device(dev, zoom);
  [dev unlockForConfiguration];
  return NV_MOD_OK;
#else
  (void)session;
  return NV_MOD_UNSUPPORTED;
#endif
}

int32_t nv_cam_apple_ramp_zoom_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id,
    float zoom, float rate) {
  if (!isfinite(zoom) || zoom <= 0.0f || !isfinite(rate) || rate <= 0.0f) {
    return NV_MOD_INVALID_ARG;
  }
  NvCameraAppleSessionObj* session =
      nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) return NV_MOD_NOT_FOUND;
#if TARGET_OS_IOS
  AVCaptureDevice* dev = nv_session_video_device(session);
  if (dev == nil) return NV_MOD_NOT_FOUND;
  if (![dev lockForConfiguration:nil]) return NV_MOD_IO_ERROR;
  const CGFloat clamped = nv_cam_apple_clamp_zoom_for_device(dev, zoom);
  const float minRate = (float)NV_CAMERA_MIN_ZOOM_RAMP_RATE_TENTHS / 10.0f;
  const float maxRate = (float)NV_CAMERA_MAX_ZOOM_RAMP_RATE_TENTHS / 10.0f;
  float clampedRate = rate;
  if (clampedRate < minRate) clampedRate = minRate;
  if (clampedRate > maxRate) clampedRate = maxRate;
  [dev rampToVideoZoomFactor:clamped withRate:clampedRate];
  [dev unlockForConfiguration];
  return NV_MOD_OK;
#else
  (void)session;
  return NV_MOD_UNSUPPORTED;
#endif
}

int32_t nv_cam_apple_cancel_zoom_ramp_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id) {
  NvCameraAppleSessionObj* session =
      nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) return NV_MOD_NOT_FOUND;
#if TARGET_OS_IOS
  AVCaptureDevice* dev = nv_session_video_device(session);
  if (dev == nil) return NV_MOD_NOT_FOUND;
  if (![dev lockForConfiguration:nil]) return NV_MOD_IO_ERROR;
  [dev cancelVideoZoomRamp];
  [dev unlockForConfiguration];
  return NV_MOD_OK;
#else
  (void)session;
  return NV_MOD_UNSUPPORTED;
#endif
}

int32_t nv_cam_apple_set_torch_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraTorchMode mode) {
  if (!nv_hybrid_camera_is_valid_camera_torch_mode(mode)) return NV_MOD_INVALID_ARG;
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvCameraAppleSessionObj* session =
        nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
    if (session == nil) return NV_MOD_NOT_FOUND;
    AVCaptureDevice* dev = nv_session_video_device(session);
    if (dev == nil) return NV_MOD_NOT_FOUND;
    if (!dev.hasTorch) return NV_MOD_UNSUPPORTED;
    AVCaptureTorchMode tm = AVCaptureTorchModeOff;
    if (mode == NV_HYBRID_CAMERA_TORCH_MODE_ON) tm = AVCaptureTorchModeOn;
    else if (mode == NV_HYBRID_CAMERA_TORCH_MODE_AUTO) tm = AVCaptureTorchModeAuto;
    if (![dev isTorchModeSupported:tm]) return NV_MOD_UNSUPPORTED;
    if (![dev lockForConfiguration:nil]) return NV_MOD_IO_ERROR;
    dev.torchMode = tm;
    [dev unlockForConfiguration];
    return NV_MOD_OK;
  }
  return NV_MOD_UNSUPPORTED;
}

int32_t nv_cam_apple_focus_point_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id, float x, float y) {
  if (!isfinite(x) || !isfinite(y) || x < 0.0f || x > 1.0f || y < 0.0f || y > 1.0f) {
    return NV_MOD_INVALID_ARG;
  }
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvCameraAppleSessionObj* session =
        nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
    if (session == nil) return NV_MOD_NOT_FOUND;
    AVCaptureDevice* dev = nv_session_video_device(session);
    if (dev == nil) return NV_MOD_NOT_FOUND;
    const bool canFocus = dev.isFocusPointOfInterestSupported ? true : false;
    const bool canExpose = dev.isExposurePointOfInterestSupported ? true : false;
    if (!canFocus && !canExpose) return NV_MOD_UNSUPPORTED;
    if (![dev lockForConfiguration:nil]) return NV_MOD_IO_ERROR;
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
    return NV_MOD_OK;
  }
  return NV_MOD_UNSUPPORTED;
}

int32_t nv_cam_apple_set_exposure_bias_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id, float ev) {
  if (!isfinite(ev)) return NV_MOD_INVALID_ARG;
  NvCameraAppleSessionObj* session =
      nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) return NV_MOD_NOT_FOUND;
#if TARGET_OS_IOS
  AVCaptureDevice* dev = nv_session_video_device(session);
  if (dev == nil) return NV_MOD_NOT_FOUND;
  if (![dev lockForConfiguration:nil]) return NV_MOD_IO_ERROR;
  float clamped = ev;
  if (clamped < dev.minExposureTargetBias) clamped = dev.minExposureTargetBias;
  if (clamped > dev.maxExposureTargetBias) clamped = dev.maxExposureTargetBias;
  [dev setExposureTargetBias:clamped completionHandler:nil];
  [dev unlockForConfiguration];
  return NV_MOD_OK;
#else
  (void)session;
  return NV_MOD_UNSUPPORTED;
#endif
}

int32_t nv_cam_apple_set_manual_exposure_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id,
    float iso, uint64_t duration_ns) {
  if (!isfinite(iso) || iso <= 0.0f || duration_ns == 0u) return NV_MOD_INVALID_ARG;
  NvCameraAppleSessionObj* session =
      nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) return NV_MOD_NOT_FOUND;
#if TARGET_OS_IOS
  AVCaptureDevice* dev = nv_session_video_device(session);
  if (dev == nil) return NV_MOD_NOT_FOUND;
  if (![dev isExposureModeSupported:AVCaptureExposureModeCustom]) return NV_MOD_UNSUPPORTED;
  if (![dev lockForConfiguration:nil]) return NV_MOD_IO_ERROR;
  AVCaptureDeviceFormat* fmt = dev.activeFormat;
  if (fmt == nil) {
    [dev unlockForConfiguration];
    return NV_MOD_UNSUPPORTED;
  }
  const CMTime minDur = fmt.minExposureDuration;
  const CMTime maxDur = fmt.maxExposureDuration;
  const double minSec = CMTIME_IS_NUMERIC(minDur) ? CMTimeGetSeconds(minDur) : 0.0;
  const double maxSec = CMTIME_IS_NUMERIC(maxDur) ? CMTimeGetSeconds(maxDur) : 0.0;
  if (!isfinite(minSec) || !isfinite(maxSec) || minSec <= 0.0 || maxSec < minSec) {
    [dev unlockForConfiguration];
    return NV_MOD_UNSUPPORTED;
  }
  float clampedIso = iso;
  if (clampedIso < fmt.minISO) clampedIso = fmt.minISO;
  if (clampedIso > fmt.maxISO) clampedIso = fmt.maxISO;
  const double reqSec = (double)duration_ns * 1e-9;
  CMTime dur;
  if (reqSec <= minSec) {
    dur = minDur;
  } else if (reqSec >= maxSec) {
    dur = maxDur;
  } else {
    const int64_t clampedNs = (int64_t)llround(reqSec * 1e9);
    dur = CMTimeMake(clampedNs > 1 ? clampedNs : 1, 1000000000);
    if (CMTimeCompare(dur, minDur) < 0) dur = minDur;
    if (CMTimeCompare(dur, maxDur) > 0) dur = maxDur;
  }
  [dev setExposureModeCustomWithDuration:dur ISO:clampedIso completionHandler:nil];
  [dev unlockForConfiguration];
  return NV_MOD_OK;
#else
  (void)session;
  return NV_MOD_UNSUPPORTED;
#endif
}

int32_t nv_cam_apple_set_white_balance_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraWhiteBalanceMode mode, float temperature_k, float tint) {
  if (!nv_hybrid_camera_is_valid_camera_white_balance_mode(mode) ||
      !isfinite(temperature_k) || !isfinite(tint) ||
      (mode == NV_HYBRID_CAMERA_WHITE_BALANCE_MODE_MANUAL && temperature_k <= 0.0f)) {
    return NV_MOD_INVALID_ARG;
  }
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvCameraAppleSessionObj* session =
        nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
    if (session == nil) return NV_MOD_NOT_FOUND;
    AVCaptureDevice* dev = nv_session_video_device(session);
    if (dev == nil) return NV_MOD_NOT_FOUND;
    if (mode == NV_HYBRID_CAMERA_WHITE_BALANCE_MODE_AUTO) {
      AVCaptureWhiteBalanceMode wb = AVCaptureWhiteBalanceModeContinuousAutoWhiteBalance;
      if (![dev isWhiteBalanceModeSupported:wb]) {
        wb = AVCaptureWhiteBalanceModeAutoWhiteBalance;
        if (![dev isWhiteBalanceModeSupported:wb]) return NV_MOD_UNSUPPORTED;
      }
      if (![dev lockForConfiguration:nil]) return NV_MOD_IO_ERROR;
      dev.whiteBalanceMode = wb;
      [dev unlockForConfiguration];
      return NV_MOD_OK;
    }
    if (mode == NV_HYBRID_CAMERA_WHITE_BALANCE_MODE_LOCKED) {
      if (![dev isWhiteBalanceModeSupported:AVCaptureWhiteBalanceModeLocked]) {
        return NV_MOD_UNSUPPORTED;
      }
      if (![dev lockForConfiguration:nil]) return NV_MOD_IO_ERROR;
      dev.whiteBalanceMode = AVCaptureWhiteBalanceModeLocked;
      [dev unlockForConfiguration];
      return NV_MOD_OK;
    }
#if TARGET_OS_IOS
    if (!dev.isLockingWhiteBalanceWithCustomDeviceGainsSupported ||
        dev.maxWhiteBalanceGain <= 1.0f) {
      return NV_MOD_UNSUPPORTED;
    }
    const float minTemp = (float)NV_CAMERA_MIN_WB_TEMPERATURE_K;
    const float maxTemp = (float)NV_CAMERA_MAX_WB_TEMPERATURE_K;
    const float maxTint = (float)NV_CAMERA_MAX_WB_TINT_ABS;
    float temp = temperature_k < minTemp ? minTemp : (temperature_k > maxTemp ? maxTemp : temperature_k);
    float clampedTint = tint < -maxTint ? -maxTint : (tint > maxTint ? maxTint : tint);
    AVCaptureWhiteBalanceTemperatureAndTintValues tt = {temp, clampedTint};
    AVCaptureWhiteBalanceGains gains = [dev deviceWhiteBalanceGainsForTemperatureAndTintValues:tt];
    if (!isfinite(gains.redGain) || !isfinite(gains.greenGain) || !isfinite(gains.blueGain)) {
      return NV_MOD_INVALID_ARG;
    }
    const float maxGain = dev.maxWhiteBalanceGain;
    if (gains.redGain < 1.0f) gains.redGain = 1.0f;
    if (gains.redGain > maxGain) gains.redGain = maxGain;
    if (gains.greenGain < 1.0f) gains.greenGain = 1.0f;
    if (gains.greenGain > maxGain) gains.greenGain = maxGain;
    if (gains.blueGain < 1.0f) gains.blueGain = 1.0f;
    if (gains.blueGain > maxGain) gains.blueGain = maxGain;
    if (![dev lockForConfiguration:nil]) return NV_MOD_IO_ERROR;
    [dev setWhiteBalanceModeLockedWithDeviceWhiteBalanceGains:gains completionHandler:nil];
    [dev unlockForConfiguration];
    return NV_MOD_OK;
#else
    return NV_MOD_UNSUPPORTED;
#endif
  }
  return NV_MOD_UNSUPPORTED;
}

int32_t nv_cam_apple_set_3a_lock_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id,
    uint8_t lock_af, uint8_t lock_ae, uint8_t lock_awb) {
  if (lock_af > 1u || lock_ae > 1u || lock_awb > 1u) return NV_MOD_INVALID_ARG;
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvCameraAppleSessionObj* session =
        nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
    if (session == nil) return NV_MOD_NOT_FOUND;
    AVCaptureDevice* dev = nv_session_video_device(session);
    if (dev == nil) return NV_MOD_NOT_FOUND;

    bool hasFm = false;
    AVCaptureFocusMode fm = AVCaptureFocusModeLocked;
    if (lock_af != 0u) {
      hasFm = [dev isFocusModeSupported:AVCaptureFocusModeLocked];
    } else if ([dev isFocusModeSupported:AVCaptureFocusModeContinuousAutoFocus]) {
      fm = AVCaptureFocusModeContinuousAutoFocus;
      hasFm = true;
    } else if ([dev isFocusModeSupported:AVCaptureFocusModeAutoFocus]) {
      fm = AVCaptureFocusModeAutoFocus;
      hasFm = true;
    }

    bool hasEm = false;
    AVCaptureExposureMode em = AVCaptureExposureModeLocked;
    if (lock_ae != 0u) {
      hasEm = [dev isExposureModeSupported:AVCaptureExposureModeLocked];
    } else if ([dev isExposureModeSupported:AVCaptureExposureModeContinuousAutoExposure]) {
      em = AVCaptureExposureModeContinuousAutoExposure;
      hasEm = true;
    } else if ([dev isExposureModeSupported:AVCaptureExposureModeAutoExpose]) {
      em = AVCaptureExposureModeAutoExpose;
      hasEm = true;
    }

    bool hasWm = false;
    AVCaptureWhiteBalanceMode wm = AVCaptureWhiteBalanceModeLocked;
    if (lock_awb != 0u) {
      hasWm = [dev isWhiteBalanceModeSupported:AVCaptureWhiteBalanceModeLocked];
    } else if ([dev isWhiteBalanceModeSupported:AVCaptureWhiteBalanceModeContinuousAutoWhiteBalance]) {
      wm = AVCaptureWhiteBalanceModeContinuousAutoWhiteBalance;
      hasWm = true;
    } else if ([dev isWhiteBalanceModeSupported:AVCaptureWhiteBalanceModeAutoWhiteBalance]) {
      wm = AVCaptureWhiteBalanceModeAutoWhiteBalance;
      hasWm = true;
    }

    if (!hasFm && !hasEm && !hasWm) return NV_MOD_UNSUPPORTED;
    if (![dev lockForConfiguration:nil]) return NV_MOD_IO_ERROR;
    if (hasFm) dev.focusMode = fm;
    if (hasEm) dev.exposureMode = em;
    if (hasWm) dev.whiteBalanceMode = wm;
    [dev unlockForConfiguration];
    return NV_MOD_OK;
  }
  return NV_MOD_UNSUPPORTED;
}

void nv_cam_apple_session_cancel_all_photos(NvCameraAppleSessionObj* session) {
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    os_unfair_lock_lock(&session->_stateLock);
    NSArray<NvCameraApplePhotoOp*>* ops = [session.pendingPhotos copy];
    [session.pendingPhotos removeAllObjects];
    os_unfair_lock_unlock(&session->_stateLock);
    for (NvCameraApplePhotoOp* op in ops) {
      nv_cam_apple_photo_cancel_op(op, NV_MOD_CANCELLED);
    }
  }
}

void nv_cam_apple_session_cancel_photo_req(NvCameraAppleSessionObj* session, uint64_t request_id) {
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvCameraApplePhotoOp* target = nil;
    os_unfair_lock_lock(&session->_stateLock);
    for (NvCameraApplePhotoOp* op in session.pendingPhotos) {
      if (nv_cam_apple_photo_op_req_id(op) == request_id) {
        target = op;
        [session.pendingPhotos removeObject:op];
        break;
      }
    }
    os_unfair_lock_unlock(&session->_stateLock);
    if (target != nil) {
      nv_cam_apple_photo_cancel_op(target, NV_MOD_CANCELLED);
    }
  }
}

int32_t nv_cam_apple_take_photo_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx) {
  if (coreObj == nil || on_done == NULL) return NV_MOD_INVALID_ARG;
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvHybridPhotoCaptureOptionsView opts;
    if (!nv_hybrid_camera_decode_photo_capture_options_exact(opts_ptr, opts_len, &opts)) {
      return NV_MOD_CODEC;
    }
    if (opts.quality > 100u) {
      nv_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NV_MOD_INVALID_ARG);
      return NV_MOD_OK;
    }
    NvCameraAppleSessionObj* session =
        nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
    if (session == nil) {
      nv_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NV_MOD_NOT_FOUND);
      return NV_MOD_OK;
    }
    if (nv_session_photo_output(session) == nil) {
      nv_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NV_MOD_UNSUPPORTED);
      return NV_MOD_OK;
    }
    NSData* optsCopy =
        (opts_len > 0u && opts_ptr != NULL) ? [NSData dataWithBytes:opts_ptr length:opts_len] : [NSData data];
    __weak NvCameraAppleCoreObj* weakCore = coreObj;
    dispatch_async(session.sessionQueue, ^{
      @autoreleasepool {
        NvCameraAppleCoreObj* strongCore = weakCore;
        if (strongCore == nil || nv_session_is_closed(session) ||
            nv_cam_apple_core_is_destroyed(strongCore) ||
            nv_cam_apple_cancel_is_recorded(strongCore, request_id)) {
          nv_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
          return;
        }
        os_unfair_lock_lock(&session->_stateLock);
        AVCaptureSession* cs = session.captureSession;
        AVCapturePhotoOutput* photoOut = session.photoOutput;
        AVCaptureDevice* videoDev = session.videoDevice;
        const bool front = session.isFrontCamera;
        const NvHybridCameraPhotoQualityPrioritization prio = session.photoQualityPrioritization;
        const uint32_t maxPhotoW = session.maxPhotoWidth;
        const uint32_t maxPhotoH = session.maxPhotoHeight;
        os_unfair_lock_unlock(&session->_stateLock);
        if (photoOut == nil) {
          nv_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NV_MOD_UNSUPPORTED);
          return;
        }
        NvHybridPhotoCaptureOptionsView localOpts;
        if (!nv_hybrid_camera_decode_photo_capture_options_exact(
                (const uint8_t*)optsCopy.bytes, optsCopy.length, &localOpts)) {
          nv_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NV_MOD_CODEC);
          return;
        }
        nv_cam_apple_reconcile_photo_output_dims(cs, videoDev, photoOut, maxPhotoW, maxPhotoH);
#if TARGET_OS_IOS
        const uint16_t fallbackOrient = front ? 270u : 90u;
#else
        const uint16_t fallbackOrient = 0u;
#endif
        __weak NvCameraAppleSessionObj* weakSess = session;
        (void)nv_cam_apple_photo_begin(
            photoOut, videoDev, request_id, &localOpts, prio, maxPhotoW, maxPhotoH, front, fallbackOrient,
            on_done, done_ctx,
            ^bool(NvCameraApplePhotoOp* newOp) {
              os_unfair_lock_lock(&session->_stateLock);
              if (nv_session_is_closed(session)) {
                os_unfair_lock_unlock(&session->_stateLock);
                return false;
              }
              [session.pendingPhotos addObject:newOp];
              os_unfair_lock_unlock(&session->_stateLock);
              return true;
            },
            ^(NvCameraApplePhotoOp* doneOp) {
              NvCameraAppleSessionObj* strong = weakSess;
              if (strong == nil) return;
              os_unfair_lock_lock(&strong->_stateLock);
              [strong.pendingPhotos removeObject:doneOp];
              os_unfair_lock_unlock(&strong->_stateLock);
            });
      }
    });
    return NV_MOD_OK;
  }
  nv_mod_camera_take_photo_complete_err(on_done, done_ctx, request_id, NV_MOD_UNSUPPORTED);
  return NV_MOD_OK;
}

int32_t nv_cam_apple_start_recording_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx) {
  if (coreObj == nil || on_done == NULL) return NV_MOD_INVALID_ARG;
  NvHybridRecordingOptionsView opts;
  if (!nv_hybrid_camera_decode_recording_options_exact(opts_ptr, opts_len, &opts)) {
    return NV_MOD_CODEC;
  }
  NvCameraAppleSessionObj* session =
      nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) {
    nv_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_NOT_FOUND);
    return NV_MOD_OK;
  }
  NSData* optsCopy =
      (opts_len > 0u && opts_ptr != NULL) ? [NSData dataWithBytes:opts_ptr length:opts_len] : [NSData data];
  __weak NvCameraAppleCoreObj* weakCore = coreObj;
  dispatch_async(session.sessionQueue, ^{
    @autoreleasepool {
      NvCameraAppleCoreObj* strongCore = weakCore;
      if (strongCore == nil || nv_session_is_closed(session) ||
          nv_cam_apple_core_is_destroyed(strongCore) ||
          nv_cam_apple_cancel_is_recorded(strongCore, request_id)) {
        nv_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
        return;
      }
      os_unfair_lock_lock(&session->_stateLock);
      const bool already = (session.recorder != nil);
      const uint32_t w = session.activeWidth;
      const uint32_t h = session.activeHeight;
      const bool hdr = session.hdrEnabled;
      const OSType pixFmt = session.activePixelFormat;
      os_unfair_lock_unlock(&session->_stateLock);
      if (already) {
        nv_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_INVALID_ARG);
        return;
      }
      NvHybridRecordingOptionsView localOpts;
      if (!nv_hybrid_camera_decode_recording_options_exact(
              (const uint8_t*)optsCopy.bytes, optsCopy.length, &localOpts)) {
        nv_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_CODEC);
        return;
      }
      NSString* outPath = nv_cam_apple_nsstring_from_view(localOpts.output_path);
      int32_t st = NV_MOD_INTERNAL_ERROR;
      bool diskFull = false;
      bool hasAudioOut = false;
      if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
        hasAudioOut = (session.audioOutput != nil);
      }
      NvCameraAppleRecorderObj* rec = nv_cam_apple_recorder_obj_start_ex(
          outPath.UTF8String, w, h, localOpts.video_bitrate_bps,
          localOpts.enable_audio && hasAudioOut, hdr, pixFmt, &st, &diskFull);
      if (rec == nil) {
        if (diskFull) {
          NvDirectEventSink sink;
          if (nv_cam_apple_begin_sink_cb(strongCore, &sink)) {
            (void)nv_mod_camera_push_error(
                sink, session.surface, session_id, NV_HYBRID_CAMERA_ERROR_CODE_DISK_FULL,
                nv_c11_str_view("disk full: insufficient free space to start recording"));
            nv_cam_apple_end_sink_cb(strongCore);
          }
        }
        nv_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, st);
        return;
      }
      nv_cam_apple_recorder_obj_set_limits(rec, localOpts.max_duration_ms, localOpts.max_file_size_bytes);
      nv_cam_apple_recorder_obj_set_progress_sink(rec, strongCore, session.surface, session_id);
      os_unfair_lock_lock(&session->_stateLock);
      if (nv_session_is_closed(session) || session.recorder != nil) {
        os_unfair_lock_unlock(&session->_stateLock);
        (void)nv_cam_apple_recorder_obj_cancel(rec);
        nv_mod_camera_start_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
        return;
      }
      session.recorder = rec;
      os_unfair_lock_unlock(&session->_stateLock);
      nv_mod_camera_start_recording_complete_ok(on_done, done_ctx, request_id);
    }
  });
  return NV_MOD_OK;
}

int32_t nv_cam_apple_pause_recording_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id) {
  NvCameraAppleSessionObj* session =
      nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) return NV_MOD_NOT_FOUND;
  os_unfair_lock_lock(&session->_stateLock);
  NvCameraAppleRecorderObj* rec = session.recorder;
  os_unfair_lock_unlock(&session->_stateLock);
  return rec != nil ? nv_cam_apple_recorder_obj_pause(rec) : NV_MOD_NOT_FOUND;
}

int32_t nv_cam_apple_resume_recording_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id) {
  NvCameraAppleSessionObj* session =
      nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) return NV_MOD_NOT_FOUND;
  os_unfair_lock_lock(&session->_stateLock);
  NvCameraAppleRecorderObj* rec = session.recorder;
  os_unfair_lock_unlock(&session->_stateLock);
  return rec != nil ? nv_cam_apple_recorder_obj_resume(rec) : NV_MOD_NOT_FOUND;
}

int32_t nv_cam_apple_stop_recording_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NvAsyncBytesDone on_done, void* done_ctx) {
  if (coreObj == nil || on_done == NULL) return NV_MOD_INVALID_ARG;
  NvCameraAppleSessionObj* session =
      nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) {
    nv_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_NOT_FOUND);
    return NV_MOD_OK;
  }
  os_unfair_lock_lock(&session->_stateLock);
  NvCameraAppleRecorderObj* rec = session.recorder;
  session.recorder = nil;
  os_unfair_lock_unlock(&session->_stateLock);
  if (rec == nil) {
    nv_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, NV_MOD_NOT_FOUND);
    return NV_MOD_OK;
  }
  nv_cam_apple_recorder_obj_stop_async(
      rec,
      ^(int32_t st, uint64_t dur_ms, uint64_t bytes, uint32_t w, uint32_t h, bool has_audio, NSString* path) {
        if (st != NV_MOD_OK) {
          nv_mod_camera_stop_recording_complete_err(on_done, done_ctx, request_id, st);
          return;
        }
        NvHybridRecordedVideoView view;
        view.file_path = nv_c11_str_view(path.UTF8String ?: "");
        view.duration_ms = dur_ms;
        view.bytes_written = bytes;
        view.width = w;
        view.height = h;
        view.has_audio = has_audio;
        nv_mod_camera_stop_recording_complete_ok(on_done, done_ctx, request_id, &view);
      });
  return NV_MOD_OK;
}

void nv_cam_apple_session_cancel_rec_sync(NvCameraAppleSessionObj* session) {
  os_unfair_lock_lock(&session->_stateLock);
  NvCameraAppleRecorderObj* rec = session.recorder;
  session.recorder = nil;
  os_unfair_lock_unlock(&session->_stateLock);
  if (rec != nil) {
    (void)nv_cam_apple_recorder_obj_cancel(rec);
  }
}

void nv_cam_apple_cancel_session_ops(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id) {
  for (NvCameraAppleSessionObj* session in nv_cam_apple_core_all_sessions(coreObj)) {
    if (nv_cam_surface_allows_session(surface, session.surface)) {
      nv_cam_apple_session_cancel_photo_req(session, request_id);
    }
  }
}

#endif /* NV_CAMERA_APPLE_HAS_AVCAPTURE */
