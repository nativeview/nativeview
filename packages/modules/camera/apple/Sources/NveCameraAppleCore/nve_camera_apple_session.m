/* `AVCaptureSession` lifecycle, serial session/video queues, device/format selection,
 * session observers, and sample-buffer routing to zero-copy frames and `AVAssetWriter`. */
#import "nve_camera_apple_internal.h"

#include <math.h>
#include <string.h>

@implementation NveCameraApplePreviewBinding
@end

@implementation NveCameraAppleSessionObj

- (instancetype)initWithCoreObj:(NveCameraAppleCoreObj*)coreObj surface:(NveSurfaceToken)surface {
  self = [super init];
  if (self != nil) {
    _stateLock = OS_UNFAIR_LOCK_INIT;
    atomic_init(&_closed, false);
    _coreObj = coreObj;
    _surface = nve_cam_canonicalize_surface(surface);
    _sessionQueue = dispatch_queue_create("nve.camera.session", DISPATCH_QUEUE_SERIAL);
    _videoQueue = dispatch_queue_create("nve.camera.video", DISPATCH_QUEUE_SERIAL);
    _captureSession = [[AVCaptureSession alloc] init];
    _pendingPhotos = [NSMutableArray array];
    _previews = [NSMutableArray array];
    _observers = [NSMutableArray array];
    _activeWidth = 1280u;
    _activeHeight = 720u;
  }
  return self;
}

- (void)emitSessionState:(NveHybridCameraSessionState)state {
  NveCameraAppleCoreObj* coreObj = self.coreObj;
  if (coreObj == nil || self.sessionId == 0u) return;
  const NveDirectEventSink sink = nve_cam_apple_get_sink(coreObj);
  if (sink.emit_fn != NULL) {
    (void)nve_mod_camera_push_session_state_changed(sink, self.surface, self.sessionId, state);
  }
}

- (void)installSessionObservers {
  NSNotificationCenter* nc = [NSNotificationCenter defaultCenter];
  __weak NveCameraAppleSessionObj* weakSelf = self;

  [self.observers addObject:[nc addObserverForName:AVCaptureSessionRuntimeErrorNotification
                                            object:self.captureSession
                                             queue:nil
                                        usingBlock:^(NSNotification* note) {
    NveCameraAppleSessionObj* strong = weakSelf;
    if (strong == nil || nve_session_is_closed(strong)) return;
    NveCameraAppleCoreObj* coreObj = strong.coreObj;
    if (coreObj == nil) return;
    NSError* err = note.userInfo[AVCaptureSessionErrorKey];
    const uint32_t code = err != nil ? (uint32_t)err.code : 1u;
    const char* msg = err.localizedDescription.UTF8String ?: "AVCaptureSession runtime error";
    const NveDirectEventSink sink = nve_cam_apple_get_sink(coreObj);
    if (sink.emit_fn != NULL) {
      (void)nve_mod_camera_push_error(
          sink, strong.surface, strong.sessionId, code, nve_c11_str_view(msg));
    }
  }]];

  [self.observers addObject:[nc addObserverForName:AVCaptureSessionDidStartRunningNotification
                                            object:self.captureSession
                                             queue:nil
                                        usingBlock:^(NSNotification* note) {
    (void)note;
    NveCameraAppleSessionObj* strong = weakSelf;
    if (strong != nil && !nve_session_is_closed(strong)) {
      [strong emitSessionState:NVE_HYBRID_CAMERA_SESSION_STATE_ACTIVE];
    }
  }]];

  [self.observers addObject:[nc addObserverForName:AVCaptureSessionDidStopRunningNotification
                                            object:self.captureSession
                                             queue:nil
                                        usingBlock:^(NSNotification* note) {
    (void)note;
    NveCameraAppleSessionObj* strong = weakSelf;
    if (strong != nil && !nve_session_is_closed(strong)) {
      [strong emitSessionState:NVE_HYBRID_CAMERA_SESSION_STATE_READY];
    }
  }]];

#if TARGET_OS_IOS
  [self.observers addObject:[nc addObserverForName:AVCaptureSessionWasInterruptedNotification
                                            object:self.captureSession
                                             queue:nil
                                        usingBlock:^(NSNotification* note) {
    NveCameraAppleSessionObj* strong = weakSelf;
    if (strong == nil || nve_session_is_closed(strong)) return;
    NveCameraAppleCoreObj* coreObj = strong.coreObj;
    if (coreObj == nil) return;
    NSNumber* num = note.userInfo[AVCaptureSessionInterruptionReasonKey];
    NveHybridCameraInterruptionReason reason = NVE_HYBRID_CAMERA_INTERRUPTION_REASON_UNKNOWN;
    if (num != nil) {
      switch ((AVCaptureSessionInterruptionReason)num.integerValue) {
        case AVCaptureSessionInterruptionReasonVideoDeviceNotAvailableInBackground:
          reason = NVE_HYBRID_CAMERA_INTERRUPTION_REASON_BACKGROUNDED;
          break;
        case AVCaptureSessionInterruptionReasonAudioDeviceInUseByAnotherClient:
          reason = NVE_HYBRID_CAMERA_INTERRUPTION_REASON_AUDIO_DEVICE_IN_USE;
          break;
        case AVCaptureSessionInterruptionReasonVideoDeviceInUseByAnotherClient:
          reason = NVE_HYBRID_CAMERA_INTERRUPTION_REASON_IN_USE_BY_ANOTHER_CLIENT;
          break;
        case AVCaptureSessionInterruptionReasonVideoDeviceNotAvailableDueToSystemPressure:
          reason = NVE_HYBRID_CAMERA_INTERRUPTION_REASON_SYSTEM_PRESSURE;
          break;
        default:
          reason = NVE_HYBRID_CAMERA_INTERRUPTION_REASON_UNKNOWN;
          break;
      }
    }
    const NveDirectEventSink sink = nve_cam_apple_get_sink(coreObj);
    if (sink.emit_fn != NULL) {
      (void)nve_mod_camera_push_interrupted(sink, strong.surface, strong.sessionId, reason);
    }
    [strong emitSessionState:NVE_HYBRID_CAMERA_SESSION_STATE_INTERRUPTED];
  }]];

  [self.observers addObject:[nc addObserverForName:AVCaptureSessionInterruptionEndedNotification
                                            object:self.captureSession
                                             queue:nil
                                        usingBlock:^(NSNotification* note) {
    (void)note;
    NveCameraAppleSessionObj* strong = weakSelf;
    if (strong != nil && !nve_session_is_closed(strong)) {
      [strong emitSessionState:strong.captureSession.isRunning
                                   ? NVE_HYBRID_CAMERA_SESSION_STATE_ACTIVE
                                   : NVE_HYBRID_CAMERA_SESSION_STATE_READY];
    }
  }]];
#endif
}

- (void)captureOutput:(AVCaptureOutput*)output
    didOutputSampleBuffer:(CMSampleBufferRef)sampleBuffer
           fromConnection:(AVCaptureConnection*)connection {
  (void)connection;
  if (nve_session_is_closed(self) || sampleBuffer == NULL) return;
  os_unfair_lock_lock(&_stateLock);
  AVCaptureVideoDataOutput* vout = self.videoOutput;
  AVCaptureAudioDataOutput* aout = self.audioOutput;
  const bool front = self.isFrontCamera;
  NveCameraAppleRecorderObj* rec = self.recorder;
  os_unfair_lock_unlock(&_stateLock);
  if (output == vout) {
    CVPixelBufferRef pb = CMSampleBufferGetImageBuffer(sampleBuffer);
    NveCameraAppleCoreObj* coreObj = self.coreObj;
    if (pb != NULL && coreObj != nil) {
      const uint64_t ts_ns =
          nve_cam_cmtime_to_ns_u64(CMSampleBufferGetPresentationTimeStamp(sampleBuffer));
      (void)nve_cam_apple_emit_pb_internal(coreObj, self.sessionId, pb, ts_ns, 0u, front);
    }
    if (rec != nil) {
      (void)nve_cam_apple_recorder_obj_append_video_sb(rec, sampleBuffer);
    }
  } else if (output == aout) {
    if (rec != nil) {
      (void)nve_cam_apple_recorder_obj_append_audio_sb(rec, sampleBuffer);
    }
  }
}

@end

static AVCaptureDevice* nve_select_device(const NveHybridCameraSessionConfigDecodeView* cfg) {
  if (cfg->device_id.len > 0u) {
    NSString* uid = nve_cam_apple_nsstring_from_view(cfg->device_id);
    AVCaptureDevice* exact = [AVCaptureDevice deviceWithUniqueID:uid];
    if (exact != nil) return exact;
  }
  NSArray<AVCaptureDevice*>* devices = nve_cam_apple_all_devices();
  for (AVCaptureDevice* dev in devices) {
    if (nve_cam_apple_device_position(dev) == cfg->position &&
        nve_cam_apple_device_lens_kind(dev) == cfg->lens_kind) {
      return dev;
    }
  }
  for (AVCaptureDevice* dev in devices) {
    if (nve_cam_apple_device_position(dev) == cfg->position) {
      return dev;
    }
  }
  return devices.firstObject;
}

static AVCaptureDeviceFormat* nve_select_auto_format(
    AVCaptureDevice* dev, const NveHybridCameraSessionConfigDecodeView* cfg) {
  const bool want_hdr = cfg->enable_hdr;
  const bool want_high_fps = isfinite(cfg->target_fps) && cfg->target_fps > 60.0f;
  if (!want_hdr && !want_high_fps) return nil;

  AVCaptureDeviceFormat* best = nil;
  uint64_t best_area = 0u;
  double best_max_fps = 0.0;
  for (AVCaptureDeviceFormat* fmt in dev.formats) {
    if (want_hdr) {
      bool hdr_ok = false;
#if TARGET_OS_IOS
      if (fmt.isVideoHDRSupported) hdr_ok = true;
#endif
      const FourCharCode sub = CMFormatDescriptionGetMediaSubType(fmt.formatDescription);
      if (sub == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange ||
          sub == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange) {
        hdr_ok = true;
      }
      if (!hdr_ok) continue;
    }
    double max_fps = 0.0;
    bool fps_ok = !want_high_fps;
    for (AVFrameRateRange* range in fmt.videoSupportedFrameRateRanges) {
      if (range.maxFrameRate > max_fps) max_fps = range.maxFrameRate;
      if (want_high_fps && (double)cfg->target_fps >= range.minFrameRate &&
          (double)cfg->target_fps <= range.maxFrameRate) {
        fps_ok = true;
      }
    }
    if (!fps_ok) continue;
    const CMVideoDimensions dim = CMVideoFormatDescriptionGetDimensions(fmt.formatDescription);
    const uint64_t area = (dim.width > 0 && dim.height > 0)
                              ? (uint64_t)dim.width * (uint64_t)dim.height
                              : 0u;
    if (best == nil || area > best_area || (area == best_area && max_fps > best_max_fps)) {
      best = fmt;
      best_area = area;
      best_max_fps = max_fps;
    }
  }
  return best;
}

static int32_t nve_apply_device_format_and_controls(
    AVCaptureDevice* dev,
    const NveHybridCameraSessionConfigDecodeView* cfg,
    uint32_t* out_w,
    uint32_t* out_h,
    bool* out_hdr_active) {
  if (out_hdr_active != NULL) *out_hdr_active = false;
  NSError* lockErr = nil;
  if (![dev lockForConfiguration:&lockErr]) {
    return NVE_MOD_IO_ERROR;
  }
  if (cfg->has_format_id && cfg->format_id > 0u) {
    NSArray<AVCaptureDeviceFormat*>* fmts = dev.formats;
    const NSUInteger idx = (NSUInteger)(cfg->format_id - 1u);
    if (idx < fmts.count) {
      dev.activeFormat = fmts[idx];
    }
  } else {
    AVCaptureDeviceFormat* autoFmt = nve_select_auto_format(dev, cfg);
    if (autoFmt != nil) {
      dev.activeFormat = autoFmt;
    }
  }
#if TARGET_OS_IOS
  if (dev.activeFormat.isVideoHDRSupported) {
    dev.automaticallyAdjustsVideoHDREnabled = NO;
    dev.videoHDREnabled = cfg->enable_hdr ? YES : NO;
    if (out_hdr_active != NULL) *out_hdr_active = cfg->enable_hdr;
  }
#else
  if (cfg->enable_hdr) {
    const FourCharCode sub = CMFormatDescriptionGetMediaSubType(dev.activeFormat.formatDescription);
    if (out_hdr_active != NULL &&
        (sub == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange ||
         sub == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange)) {
      *out_hdr_active = true;
    }
  }
#endif
  if (isfinite(cfg->target_fps) && cfg->target_fps > 0.0f) {
    const int32_t fps_i = (int32_t)lroundf(cfg->target_fps);
    if (fps_i > 0) {
      for (AVFrameRateRange* range in dev.activeFormat.videoSupportedFrameRateRanges) {
        if ((double)cfg->target_fps >= range.minFrameRate &&
            (double)cfg->target_fps <= range.maxFrameRate) {
          const CMTime dur = CMTimeMake(1, fps_i);
          dev.activeVideoMinFrameDuration = dur;
          dev.activeVideoMaxFrameDuration = dur;
          break;
        }
      }
    }
  }
#if TARGET_OS_IOS
  if (isfinite(cfg->zoom) && cfg->zoom > 0.0f) {
    CGFloat z = (CGFloat)cfg->zoom;
    if (z < dev.minAvailableVideoZoomFactor) z = dev.minAvailableVideoZoomFactor;
    if (z > dev.activeFormat.videoMaxZoomFactor) z = dev.activeFormat.videoMaxZoomFactor;
    dev.videoZoomFactor = z;
  }
#endif
  if (dev.hasTorch) {
    AVCaptureTorchMode tm = AVCaptureTorchModeOff;
    if (cfg->torch == NVE_HYBRID_CAMERA_TORCH_MODE_ON) tm = AVCaptureTorchModeOn;
    else if (cfg->torch == NVE_HYBRID_CAMERA_TORCH_MODE_AUTO) tm = AVCaptureTorchModeAuto;
    if ([dev isTorchModeSupported:tm]) {
      dev.torchMode = tm;
    }
  }
  [dev unlockForConfiguration];

  CMVideoDimensions dim = CMVideoFormatDescriptionGetDimensions(dev.activeFormat.formatDescription);
  *out_w = dim.width > 0 ? (uint32_t)dim.width : 1280u;
  *out_h = dim.height > 0 ? (uint32_t)dim.height : 720u;
  return NVE_MOD_OK;
}

static int32_t nve_configure_session_on_queue(
    NveCameraAppleSessionObj* session,
    const NveHybridCameraSessionConfigDecodeView* cfg,
    bool start_if_active) {
  if (cfg->enable_multi_cam) {
#if TARGET_OS_IOS
    if (!AVCaptureMultiCamSession.isMultiCamSupported) {
      return NVE_MOD_UNSUPPORTED;
    }
    if (![session.captureSession isKindOfClass:[AVCaptureMultiCamSession class]]) {
      if (session.captureSession.isRunning) {
        [session.captureSession stopRunning];
      }
      session.captureSession = [[AVCaptureMultiCamSession alloc] init];
      session.videoInput = nil;
      session.audioInput = nil;
    }
#else
    return NVE_MOD_UNSUPPORTED;
#endif
  }
  AVCaptureDevice* dev = nve_select_device(cfg);
  if (dev == nil) return NVE_MOD_NOT_FOUND;

  NSError* inErr = nil;
  AVCaptureDeviceInput* videoIn = [AVCaptureDeviceInput deviceInputWithDevice:dev error:&inErr];
  if (videoIn == nil || inErr != nil) return NVE_MOD_PERMISSION_DENIED;

  AVCaptureSession* cs = session.captureSession;
  AVCaptureDeviceInput* prevVideoIn = session.videoInput;
  [cs beginConfiguration];
  if (prevVideoIn != nil) [cs removeInput:prevVideoIn];
  if (![cs canAddInput:videoIn]) {
    if (prevVideoIn != nil && [cs canAddInput:prevVideoIn]) {
      [cs addInput:prevVideoIn];
    }
    [cs commitConfiguration];
    return NVE_MOD_INTERNAL_ERROR;
  }
  if (session.audioInput != nil) [cs removeInput:session.audioInput];
  os_unfair_lock_lock(&session->_stateLock);
  AVCaptureVideoDataOutput* oldVideoOut = session.videoOutput;
  AVCaptureAudioDataOutput* oldAudioOut = session.audioOutput;
  AVCapturePhotoOutput* oldPhoto = session.photoOutput;
  session.videoOutput = nil;
  session.audioOutput = nil;
  session.photoOutput = nil;
  os_unfair_lock_unlock(&session->_stateLock);
  if (oldVideoOut != nil) {
    [oldVideoOut setSampleBufferDelegate:nil queue:NULL];
    [cs removeOutput:oldVideoOut];
  }
  if (oldAudioOut != nil) {
    [oldAudioOut setSampleBufferDelegate:nil queue:NULL];
    [cs removeOutput:oldAudioOut];
  }
  if (oldPhoto != nil) [cs removeOutput:oldPhoto];
  session.audioInput = nil;

  [cs addInput:videoIn];
  session.videoInput = videoIn;

  AVCaptureVideoDataOutput* vout = nil;
  if (cfg->enable_video || cfg->enable_frame_processor) {
    AVCaptureVideoDataOutput* candidate = [[AVCaptureVideoDataOutput alloc] init];
    candidate.alwaysDiscardsLateVideoFrames = YES;
    OSType pixFmt = kCVPixelFormatType_420YpCbCr8BiPlanarFullRange;
    if (cfg->enable_hdr &&
        [candidate.availableVideoCVPixelFormatTypes
            containsObject:@(kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange)]) {
      pixFmt = kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange;
    }
    candidate.videoSettings = @{
      (NSString*)kCVPixelBufferPixelFormatTypeKey : @(pixFmt),
    };
    [candidate setSampleBufferDelegate:session queue:session.videoQueue];
    if ([cs canAddOutput:candidate]) {
      [cs addOutput:candidate];
      vout = candidate;
    }
  }

  AVCapturePhotoOutput* newPhoto = nil;
  if (cfg->enable_photo) {
    AVCapturePhotoOutput* pout = [[AVCapturePhotoOutput alloc] init];
    if ([cs canAddOutput:pout]) {
      [cs addOutput:pout];
#if TARGET_OS_IOS
      if (@available(iOS 14.3, *)) {
        if (pout.isAppleProRAWSupported) {
          pout.appleProRAWEnabled = YES;
        }
      }
#endif
      newPhoto = pout;
    }
  }

  AVCaptureAudioDataOutput* newAudioOut = nil;
  if (cfg->enable_audio) {
    AVCaptureDevice* mic = [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeAudio];
    if (mic != nil) {
      AVCaptureDeviceInput* audIn = [AVCaptureDeviceInput deviceInputWithDevice:mic error:nil];
      if (audIn != nil && [cs canAddInput:audIn]) {
        [cs addInput:audIn];
        session.audioInput = audIn;
        AVCaptureAudioDataOutput* aout = [[AVCaptureAudioDataOutput alloc] init];
        [aout setSampleBufferDelegate:session queue:session.videoQueue];
        if ([cs canAddOutput:aout]) {
          [cs addOutput:aout];
          newAudioOut = aout;
        }
      }
    }
  }

  os_unfair_lock_lock(&session->_stateLock);
  session.videoOutput = vout;
  session.audioOutput = newAudioOut;
  session.photoOutput = newPhoto;
  os_unfair_lock_unlock(&session->_stateLock);

  [cs commitConfiguration];

  uint32_t w = 1280u;
  uint32_t h = 720u;
  bool hdrActive = false;
  (void)nve_apply_device_format_and_controls(dev, cfg, &w, &h, &hdrActive);
  const bool isFront = (nve_cam_apple_device_position(dev) == NVE_HYBRID_CAMERA_POSITION_FRONT);

  os_unfair_lock_lock(&session->_stateLock);
  session.videoDevice = dev;
  session.isFrontCamera = isFront;
  session.activeWidth = w;
  session.activeHeight = h;
  session.hdrEnabled = hdrActive;
  session.multiCamEnabled = cfg->enable_multi_cam;
  os_unfair_lock_unlock(&session->_stateLock);

  if (start_if_active) {
    if (cfg->active && !cs.isRunning) {
      [cs startRunning];
    } else if (!cfg->active && cs.isRunning) {
      [cs stopRunning];
    }
  }
  return NVE_MOD_OK;
}

int32_t nve_cam_apple_open_session_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx) {
  if (coreObj == nil || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveHybridCameraSessionConfigDecodeView cfg;
  if (!nve_hybrid_camera_decode_camera_session_config_exact(config_ptr, config_len, &cfg)) {
    return NVE_MOD_CODEC;
  }
  if (nve_cam_apple_core_is_destroyed(coreObj) ||
      nve_cam_apple_cancel_is_recorded(coreObj, request_id)) {
    nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
    return NVE_MOD_OK;
  }
  NSData* cfgCopy =
      (config_len > 0u && config_ptr != NULL) ? [NSData dataWithBytes:config_ptr length:config_len] : [NSData data];
  NveCameraAppleSessionObj* session =
      [[NveCameraAppleSessionObj alloc] initWithCoreObj:coreObj surface:surface];
  __weak NveCameraAppleCoreObj* weakCore = coreObj;
  const bool dispatched = nve_cam_apple_core_dispatch_pending_open(coreObj, session, ^{
    @autoreleasepool {
      NveCameraAppleCoreObj* strongCore = weakCore;
      if (strongCore == nil || nve_session_is_closed(session) ||
          nve_cam_apple_core_is_destroyed(strongCore) ||
          nve_cam_apple_cancel_is_recorded(strongCore, request_id)) {
        nve_cam_apple_core_finish_pending_open(strongCore, session);
        nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
        return;
      }
      NveHybridCameraSessionConfigDecodeView localCfg;
      if (!nve_hybrid_camera_decode_camera_session_config_exact(
              (const uint8_t*)cfgCopy.bytes, cfgCopy.length, &localCfg)) {
        nve_cam_apple_core_finish_pending_open(strongCore, session);
        nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_CODEC);
        return;
      }
      /* Configure without starting so a cancelled/torn-down open never starts capture hardware. */
      const int32_t rc = nve_configure_session_on_queue(session, &localCfg, false);
      if (rc != NVE_MOD_OK) {
        nve_cam_apple_core_finish_pending_open(strongCore, session);
        nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, rc);
        return;
      }
      const uint32_t sid = nve_cam_apple_core_register_session(strongCore, session);
      if (sid == 0u) {
        if (session.captureSession.isRunning) {
          [session.captureSession stopRunning];
        }
        [session.videoOutput setSampleBufferDelegate:nil queue:NULL];
        [session.audioOutput setSampleBufferDelegate:nil queue:NULL];
        dispatch_sync(session.videoQueue, ^{});
        nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
        return;
      }
      if (!nve_session_is_closed(session)) {
        [session installSessionObservers];
        if (localCfg.active && !session.captureSession.isRunning) {
          [session.captureSession startRunning];
        }
        [session emitSessionState:localCfg.active ? NVE_HYBRID_CAMERA_SESSION_STATE_ACTIVE
                                                  : NVE_HYBRID_CAMERA_SESSION_STATE_READY];
      }
      nve_mod_camera_open_session_complete_ok(on_done, done_ctx, request_id, sid);
    }
  });
  if (!dispatched) {
    nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
  }
  return NVE_MOD_OK;
}

int32_t nve_cam_apple_configure_session_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx) {
  if (coreObj == nil || on_done == NULL) return NVE_MOD_INVALID_ARG;
  NveHybridCameraSessionConfigDecodeView cfg;
  if (!nve_hybrid_camera_decode_camera_session_config_exact(config_ptr, config_len, &cfg)) {
    return NVE_MOD_CODEC;
  }
  NveCameraAppleSessionObj* session =
      nve_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) {
    nve_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_NOT_FOUND);
    return NVE_MOD_OK;
  }
  NSData* cfgCopy =
      (config_len > 0u && config_ptr != NULL) ? [NSData dataWithBytes:config_ptr length:config_len] : [NSData data];
  __weak NveCameraAppleCoreObj* weakCore = coreObj;
  dispatch_async(session.sessionQueue, ^{
    @autoreleasepool {
      NveCameraAppleCoreObj* strongCore = weakCore;
      if (strongCore == nil || nve_session_is_closed(session) ||
          nve_cam_apple_core_is_destroyed(strongCore) ||
          nve_cam_apple_cancel_is_recorded(strongCore, request_id)) {
        nve_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_CANCELLED);
        return;
      }
      NveHybridCameraSessionConfigDecodeView localCfg;
      if (!nve_hybrid_camera_decode_camera_session_config_exact(
              (const uint8_t*)cfgCopy.bytes, cfgCopy.length, &localCfg)) {
        nve_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_CODEC);
        return;
      }
      const int32_t rc = nve_configure_session_on_queue(session, &localCfg, true);
      if (rc != NVE_MOD_OK) {
        nve_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, rc);
      } else {
        nve_mod_camera_configure_session_complete_ok(on_done, done_ctx, request_id);
      }
    }
  });
  return NVE_MOD_OK;
}

int32_t nve_cam_apple_set_active_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id, uint8_t active) {
  NveCameraAppleSessionObj* session =
      nve_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
  if (session == nil) return NVE_MOD_NOT_FOUND;
  const bool want = active != 0u;
  dispatch_async(session.sessionQueue, ^{
    @autoreleasepool {
      if (nve_session_is_closed(session)) return;
      if (nve_session_video_device(session) == nil) {
        [session emitSessionState:want ? NVE_HYBRID_CAMERA_SESSION_STATE_ACTIVE
                                       : NVE_HYBRID_CAMERA_SESSION_STATE_READY];
        return;
      }
      if (want && !session.captureSession.isRunning) {
        [session.captureSession startRunning];
      } else if (!want && session.captureSession.isRunning) {
        [session.captureSession stopRunning];
      }
    }
  });
  return NVE_MOD_OK;
}

void nve_cam_apple_session_close_sync(
    NveCameraAppleSessionObj* session, NveCameraAppleCoreObj* coreObj) {
  if (session == nil) return;
  atomic_store_explicit(&session->_closed, true, memory_order_release);
  nve_cam_apple_session_cancel_all_photos(session);
  nve_cam_apple_session_cancel_rec_sync(session);
  dispatch_sync(session.sessionQueue, ^{
    @autoreleasepool {
      if (session.captureSession.isRunning) {
        [session.captureSession stopRunning];
      }
      [session.videoOutput setSampleBufferDelegate:nil queue:NULL];
      [session.audioOutput setSampleBufferDelegate:nil queue:NULL];
    }
  });
  /* Barrier-ordered strictly AFTER `sessionQueue` so any in-flight `installSessionObservers` has
   * finished and cannot concurrently mutate or leak `session.observers`. */
  nve_cam_apple_remove_observers(session.observers);
  dispatch_sync(session.videoQueue, ^{});
  [session emitSessionState:NVE_HYBRID_CAMERA_SESSION_STATE_CLOSED];
  if (coreObj != nil && session.sessionId != 0u) {
    nve_cam_apple_notify_session_closed(coreObj, session.sessionId);
  }

  os_unfair_lock_lock(&session->_stateLock);
  NSArray<NveCameraApplePreviewBinding*>* bindings = [session.previews copy];
  [session.previews removeAllObjects];
  os_unfair_lock_unlock(&session->_stateLock);
  if (bindings.count > 0u) {
    dispatch_block_t detach = ^{
      for (NveCameraApplePreviewBinding* b in bindings) {
        b.previewLayer.session = nil;
        [b.previewLayer removeFromSuperlayer];
      }
    };
    if ([NSThread isMainThread]) detach();
    else dispatch_async(dispatch_get_main_queue(), detach);
  }
}

int32_t nve_cam_apple_close_session_impl(
    NveCameraAppleCoreObj* coreObj, NveSurfaceToken surface, uint32_t session_id) {
  NveCameraAppleSessionObj* session =
      nve_cam_apple_core_remove_session_for_surface(coreObj, surface, session_id);
  if (session == nil) return NVE_MOD_NOT_FOUND;
  nve_cam_apple_session_close_sync(session, coreObj);
  return NVE_MOD_OK;
}
