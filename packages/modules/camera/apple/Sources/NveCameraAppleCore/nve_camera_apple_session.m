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
    _active = true;
    _coreObj = coreObj;
    _surface = nve_cam_canonicalize_surface(surface);
    _sessionQueue = dispatch_queue_create("nve.camera.session", DISPATCH_QUEUE_SERIAL);
    _videoQueue = dispatch_queue_create("nve.camera.video", DISPATCH_QUEUE_SERIAL);
    _snapshotQueue = dispatch_queue_create("nve.camera.snapshot", DISPATCH_QUEUE_SERIAL);
    _latestPixelBuffer = NULL;
    _latestFrameTimestampNs = 0u;
    _latestFrameRotationDeg = 0u;
    _latestFrameMirrored = false;
    _captureSession = [[AVCaptureSession alloc] init];
    _pendingPhotos = [NSMutableArray array];
    _previews = [NSMutableArray array];
    _observers = [NSMutableArray array];
    _activeWidth = 1280u;
    _activeHeight = 720u;
    _activePixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
    _photoQualityPrioritization = NVE_HYBRID_CAMERA_PHOTO_QUALITY_PRIORITIZATION_BALANCED;
    _maxPhotoWidth = 0u;
    _maxPhotoHeight = 0u;
  }
  return self;
}

- (void)dealloc {
  nve_session_clear_latest_pb(self);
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
  nve_cam_apple_remove_observers(self.observers);
  self.observersInstalled = true;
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
      AVCaptureSession* cs = nve_session_capture_session(strong);
      [strong emitSessionState:cs.isRunning
                                   ? NVE_HYBRID_CAMERA_SESSION_STATE_ACTIVE
                                   : NVE_HYBRID_CAMERA_SESSION_STATE_READY];
    }
  }]];
#endif
}

- (void)captureOutput:(AVCaptureOutput*)output
    didOutputSampleBuffer:(CMSampleBufferRef)sampleBuffer
           fromConnection:(AVCaptureConnection*)connection {
  if (nve_session_is_closed(self) || sampleBuffer == NULL) return;
  CVPixelBufferRef pb = CMSampleBufferGetImageBuffer(sampleBuffer);
  const uint64_t ts_ns =
      pb != NULL ? nve_cam_cmtime_to_ns_u64(CMSampleBufferGetPresentationTimeStamp(sampleBuffer))
                 : 0u;
  const uint16_t rotDeg = nve_cam_apple_connection_rotation_deg(connection);
  const bool connMirrored = (connection != nil && connection.isVideoMirrored);
  CVPixelBufferRef prevPb = NULL;

  os_unfair_lock_lock(&_stateLock);
  AVCaptureVideoDataOutput* vout = self.videoOutput;
  AVCaptureAudioDataOutput* aout = self.audioOutput;
  const bool mirrored = connMirrored || self.isFrontCamera;
  NveCameraAppleRecorderObj* rec = self.recorder;
  if (output == vout && pb != NULL && !nve_session_is_closed(self) && _active) {
    prevPb = _latestPixelBuffer;
    _latestPixelBuffer = CVPixelBufferRetain(pb);
    _latestFrameTimestampNs = ts_ns;
    _latestFrameRotationDeg = rotDeg;
    _latestFrameMirrored = mirrored;
  }
  os_unfair_lock_unlock(&_stateLock);
  if (prevPb != NULL) {
    CVPixelBufferRelease(prevPb);
  }

  if (output == vout) {
    if (pb != NULL) {
      NveCameraAppleCoreObj* coreObj = self.coreObj;
      if (coreObj != nil) {
        (void)nve_cam_apple_emit_pb_internal(coreObj, self.sessionId, pb, ts_ns, rotDeg, mirrored);
      }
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

static void nve_detach_session_outputs_locked_cs(
    NveCameraAppleSessionObj* session, AVCaptureSession* cs) {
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
  nve_session_clear_latest_pb(session);
}

#if TARGET_OS_IOS
static void nve_rebind_previews_to_session(NveCameraAppleSessionObj* session) {
  os_unfair_lock_lock(&session->_stateLock);
  NSArray<NveCameraApplePreviewBinding*>* bindings = [session.previews copy];
  os_unfair_lock_unlock(&session->_stateLock);
  if (bindings.count == 0u) return;
  dispatch_block_t rebind = ^{
    AVCaptureSession* target = nve_session_capture_session(session);
    for (NveCameraApplePreviewBinding* b in bindings) {
      b.previewLayer.session = target;
    }
  };
  if ([NSThread isMainThread]) rebind();
  else dispatch_async(dispatch_get_main_queue(), rebind);
}
#endif

static int32_t nve_configure_session_on_queue(
    NveCameraAppleSessionObj* session,
    const NveHybridCameraSessionConfigDecodeView* cfg,
    bool start_if_active) {
#if TARGET_OS_IOS
  if (cfg->enable_multi_cam && !AVCaptureMultiCamSession.isMultiCamSupported) {
    return NVE_MOD_UNSUPPORTED;
  }
#else
  if (cfg->enable_multi_cam) {
    return NVE_MOD_UNSUPPORTED;
  }
#endif
  /* Validate target device, explicit `format_id`, and input creation BEFORE touching the live
   * `AVCaptureSession` so invalid configurations leave an active stream intact. */
  NveCameraAppleContinuityLens targetLens = NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE;
  AVCaptureDevice* dev = nve_cam_apple_select_device(cfg, &targetLens);
  if (dev == nil) return NVE_MOD_NOT_FOUND;
  if (cfg->has_format_id &&
      (cfg->format_id == 0u || (NSUInteger)(cfg->format_id - 1u) >= dev.formats.count)) {
    return NVE_MOD_NOT_FOUND;
  }
  if (nve_cam_apple_try_fast_continuity_lens_switch(session, dev, cfg, targetLens, start_if_active)) {
    return NVE_MOD_OK;
  }

  NSError* inErr = nil;
  AVCaptureDeviceInput* videoIn = [AVCaptureDeviceInput deviceInputWithDevice:dev error:&inErr];
  if (videoIn == nil || inErr != nil) return NVE_MOD_PERMISSION_DENIED;

#if TARGET_OS_IOS
  AVCaptureSession* curCs = nve_session_capture_session(session);
  const bool isMulti = [curCs isKindOfClass:[AVCaptureMultiCamSession class]];
  if (cfg->enable_multi_cam != isMulti) {
    if (curCs.isRunning) {
      [curCs stopRunning];
    }
    [curCs beginConfiguration];
    nve_detach_session_outputs_locked_cs(session, curCs);
    if (session.videoInput != nil) {
      [curCs removeInput:session.videoInput];
      session.videoInput = nil;
    }
    if (session.audioInput != nil) {
      [curCs removeInput:session.audioInput];
      session.audioInput = nil;
    }
    [curCs commitConfiguration];
    nve_cam_apple_remove_observers(session.observers);
    AVCaptureSession* newCs =
        cfg->enable_multi_cam ? [[AVCaptureMultiCamSession alloc] init]
                              : [[AVCaptureSession alloc] init];
    os_unfair_lock_lock(&session->_stateLock);
    session.captureSession = newCs;
    session.videoDevice = nil;
    os_unfair_lock_unlock(&session->_stateLock);
    if (session.observersInstalled) {
      [session installSessionObservers];
    }
    nve_rebind_previews_to_session(session);
  }
#endif

  AVCaptureSession* cs = nve_session_capture_session(session);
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
  nve_detach_session_outputs_locked_cs(session, cs);
  session.audioInput = nil;

  [cs addInput:videoIn];
  session.videoInput = videoIn;
  if (targetLens != NVE_CAMERA_APPLE_CONTINUITY_LENS_NONE) {
    (void)nve_cam_apple_continuity_set_lens_ns(dev.uniqueID, targetLens);
  }

  /* Add outputs BEFORE applying format & querying `availableVideoCVPixelFormatTypes` /
   * `isAppleProRAWSupported` so AVFoundation evaluates capabilities against the live graph. */
  AVCaptureVideoDataOutput* vout = nil;
  NveCameraAppleFrameFn frame_cb = NULL;
  void* frame_ctx = NULL;
  if (session.coreObj != nil) {
    nve_cam_apple_get_frame_cb(session.coreObj, &frame_cb, &frame_ctx);
  }
  if (!cfg->enable_multi_cam || cfg->enable_video || cfg->enable_frame_processor ||
      frame_cb != NULL) {
    AVCaptureVideoDataOutput* candidate = [[AVCaptureVideoDataOutput alloc] init];
    candidate.alwaysDiscardsLateVideoFrames = YES;
    if ([cs canAddOutput:candidate]) {
      [candidate setSampleBufferDelegate:session queue:session.videoQueue];
      [cs addOutput:candidate];
      vout = candidate;
    }
  }

  AVCapturePhotoOutput* newPhoto = nil;
  if (cfg->enable_photo) {
    AVCapturePhotoOutput* pout = [[AVCapturePhotoOutput alloc] init];
    if ([cs canAddOutput:pout]) {
      [cs addOutput:pout];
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
        if ([cs canAddOutput:aout]) {
          [aout setSampleBufferDelegate:session queue:session.videoQueue];
          [cs addOutput:aout];
          newAudioOut = aout;
        }
      }
    }
  }

  uint32_t w = 1280u;
  uint32_t h = 720u;
  bool deviceHdrActive = false;
  AVCaptureDeviceFormat* desiredFmt = nil;
  bool hasDesiredDur = false;
  CMTime desiredDur = kCMTimeInvalid;
  const int32_t fmtRc = nve_cam_apple_apply_device_format_and_controls(
      dev, cfg, &w, &h, &deviceHdrActive, &desiredFmt, &hasDesiredDur, &desiredDur);
  if (fmtRc != NVE_MOD_OK) {
    if (vout != nil) { [vout setSampleBufferDelegate:nil queue:NULL]; [cs removeOutput:vout]; }
    if (newAudioOut != nil) { [newAudioOut setSampleBufferDelegate:nil queue:NULL]; [cs removeOutput:newAudioOut]; }
    if (newPhoto != nil) [cs removeOutput:newPhoto];
    if (session.audioInput != nil) { [cs removeInput:session.audioInput]; session.audioInput = nil; }
    [cs removeInput:videoIn];
    session.videoInput = nil;
    os_unfair_lock_lock(&session->_stateLock);
    session.videoDevice = nil;
    os_unfair_lock_unlock(&session->_stateLock);
    [cs commitConfiguration];
    return fmtRc;
  }

  bool vout10Bit = false;
  OSType activePixFmt = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
  if (vout != nil) {
    const FourCharCode nativeFourcc =
        CMFormatDescriptionGetMediaSubType(dev.activeFormat.formatDescription);
    NSArray<NSNumber*>* availObjs = vout.availableVideoCVPixelFormatTypes;
    uint32_t avail[32];
    size_t availLen = 0u;
    for (NSNumber* num in availObjs) {
      if (availLen >= 32u) break;
      avail[availLen++] = num.unsignedIntValue;
    }
    activePixFmt = (OSType)nve_camera_apple_pick_video_pixel_format(
        (uint32_t)nativeFourcc, cfg->enable_hdr && deviceHdrActive, avail, availLen);
    vout10Bit = (activePixFmt == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange ||
                 activePixFmt == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange);
    vout.videoSettings = @{
      (NSString*)kCVPixelBufferPixelFormatTypeKey : @(activePixFmt),
    };
  }

#if TARGET_OS_IOS
  if (newPhoto != nil && !cfg->enable_multi_cam) {
    if (@available(iOS 14.3, *)) {
      if (newPhoto.isAppleProRAWSupported) {
        newPhoto.appleProRAWEnabled = YES;
      }
    }
  }
#endif

  NveHybridCameraPhotoQualityPrioritization resolvedPrio = cfg->photo_quality_prioritization;
  uint32_t resolvedMaxPhotoW = 0u;
  uint32_t resolvedMaxPhotoH = 0u;
  if (newPhoto != nil) {
    nve_cam_apple_configure_photo_output(
        newPhoto, dev, cfg, &resolvedPrio, &resolvedMaxPhotoW, &resolvedMaxPhotoH);
  }

  nve_cam_apple_commit_and_reconcile_config(
      cs, dev, desiredFmt, hasDesiredDur, desiredDur, newPhoto, resolvedMaxPhotoW, resolvedMaxPhotoH, &w, &h);

  const bool isFront = (nve_cam_apple_device_position(dev) == NVE_HYBRID_CAMERA_POSITION_FRONT);
  const bool hdrNegotiated = deviceHdrActive && (vout == nil || vout10Bit);

  os_unfair_lock_lock(&session->_stateLock);
  session.videoOutput = vout;
  session.audioOutput = newAudioOut;
  session.photoOutput = newPhoto;
  session.videoDevice = dev;
  session.desiredFormat = desiredFmt;
  session.hasDesiredFrameDuration = hasDesiredDur;
  session.desiredFrameDuration = desiredDur;
  session.isFrontCamera = isFront;
  session.activeWidth = w;
  session.activeHeight = h;
  session.activePixelFormat = activePixFmt;
  session.photoQualityPrioritization = resolvedPrio;
  session.maxPhotoWidth = resolvedMaxPhotoW;
  session.maxPhotoHeight = resolvedMaxPhotoH;
  session.hdrEnabled = hdrNegotiated;
  session.multiCamEnabled = cfg->enable_multi_cam;
  session->_active = cfg->active;
  nve_cam_apple_record_session_topology_locked(session, cfg);
  os_unfair_lock_unlock(&session->_stateLock);

  if (start_if_active) {
    if (cfg->active && !cs.isRunning) {
      nve_cam_apple_start_running_preserving_format(session);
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
  if (cfg.has_max_photo_dimensions &&
      (cfg.max_photo_dimensions.width == 0u || cfg.max_photo_dimensions.height == 0u)) {
    nve_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_INVALID_ARG);
    return NVE_MOD_OK;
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
          nve_cam_apple_start_running_preserving_format(session);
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
  if (cfg.has_max_photo_dimensions &&
      (cfg.max_photo_dimensions.width == 0u || cfg.max_photo_dimensions.height == 0u)) {
    nve_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NVE_MOD_INVALID_ARG);
    return NVE_MOD_OK;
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

void nve_cam_apple_session_close_sync(
    NveCameraAppleSessionObj* session, NveCameraAppleCoreObj* coreObj) {
  if (session == nil) return;
  /* Publish `_closed` under `_stateLock` so any concurrent `take_snapshot` either sees `_closed`
   * and aborts or has already enqueued on `snapshotQueue` before the `dispatch_sync` barrier. */
  os_unfair_lock_lock(&session->_stateLock);
  atomic_store_explicit(&session->_closed, true, memory_order_release);
  session->_active = false;
  os_unfair_lock_unlock(&session->_stateLock);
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
  nve_session_clear_latest_pb(session);
  dispatch_sync(session.snapshotQueue, ^{});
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
