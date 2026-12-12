/* `AVCaptureSession` lifecycle, serial session/video queues, device/format selection,
 * session observers, and sample-buffer routing to zero-copy frames and `AVAssetWriter`. */
#import "internal.h"
#if NV_CAMERA_APPLE_HAS_AVCAPTURE
#include <math.h>
#include <string.h>

@implementation NvCameraApplePreviewBinding
@end

@implementation NvCameraAppleSessionObj

- (instancetype)initWithCoreObj:(NvCameraAppleCoreObj*)coreObj surface:(NvSurfaceToken)surface {
  self = [super init];
  if (self != nil) {
    _stateLock = OS_UNFAIR_LOCK_INIT;
    atomic_init(&_closed, false);
    _active = true;
    _coreObj = coreObj;
    _surface = nv_cam_canonicalize_surface(surface);
    _sessionQueue = dispatch_queue_create("nv.camera.session", DISPATCH_QUEUE_SERIAL);
    _videoQueue = dispatch_queue_create("nv.camera.video", DISPATCH_QUEUE_SERIAL);
    _snapshotQueue = dispatch_queue_create("nv.camera.snapshot", DISPATCH_QUEUE_SERIAL);
    if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
      _captureSession = [[AVCaptureSession alloc] init];
      _pendingPhotos = [NSMutableArray array];
      _previews = [NSMutableArray array];
      _retiringBarcodeDelegates = [NSMutableArray array];
    }
    _observers = [NSMutableArray array];
    _activeWidth = 1280u;
    _activeHeight = 720u;
    _activePixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
    _photoQualityPrioritization = NV_HYBRID_CAMERA_PHOTO_QUALITY_PRIORITIZATION_BALANCED;
  }
  return self;
}

- (void)dealloc {
  nv_session_clear_latest_pb(self);
}

- (void)emitSessionState:(NvHybridCameraSessionState)state {
  NvCameraAppleCoreObj* coreObj = self.coreObj;
  if (coreObj == nil || self.sessionId == 0u) return;
  NvDirectEventSink sink;
  if (nv_cam_apple_begin_sink_cb(coreObj, &sink)) {
    (void)nv_mod_camera_push_session_state_changed(sink, self.surface, self.sessionId, state);
    nv_cam_apple_end_sink_cb(coreObj);
  }
}

- (void)installSessionObservers {
  nv_cam_apple_remove_observers(self.observers);
  self.observersInstalled = true;
  NSNotificationCenter* nc = [NSNotificationCenter defaultCenter];
  __weak NvCameraAppleSessionObj* weakSelf = self;

  [self.observers addObject:[nc addObserverForName:AVCaptureSessionRuntimeErrorNotification
                                            object:self.captureSession
                                             queue:nil
                                        usingBlock:^(NSNotification* note) {
    NvCameraAppleSessionObj* strong = weakSelf;
    if (strong == nil || nv_session_is_closed(strong)) return;
    NvCameraAppleCoreObj* coreObj = strong.coreObj;
    if (coreObj == nil) return;
    NSError* err = note.userInfo[AVCaptureSessionErrorKey];
    const uint32_t code = err != nil ? (uint32_t)err.code : 1u;
    const char* msg = err.localizedDescription.UTF8String ?: "AVCaptureSession runtime error";
    NvDirectEventSink sink;
    if (nv_cam_apple_begin_sink_cb(coreObj, &sink)) {
      (void)nv_mod_camera_push_error(sink, strong.surface, strong.sessionId, code, nv_c11_str_view(msg));
      nv_cam_apple_end_sink_cb(coreObj);
    }
  }]];

  [self.observers addObject:[nc addObserverForName:AVCaptureSessionDidStartRunningNotification
                                            object:self.captureSession
                                             queue:nil
                                        usingBlock:^(NSNotification* note) {
    (void)note;
    NvCameraAppleSessionObj* strong = weakSelf;
    if (strong != nil && !nv_session_is_closed(strong)) {
      [strong emitSessionState:NV_HYBRID_CAMERA_SESSION_STATE_ACTIVE];
    }
  }]];

  [self.observers addObject:[nc addObserverForName:AVCaptureSessionDidStopRunningNotification
                                            object:self.captureSession
                                             queue:nil
                                        usingBlock:^(NSNotification* note) {
    (void)note;
    NvCameraAppleSessionObj* strong = weakSelf;
    if (strong != nil && !nv_session_is_closed(strong)) {
      [strong emitSessionState:NV_HYBRID_CAMERA_SESSION_STATE_READY];
    }
  }]];

#if TARGET_OS_IOS
  [self.observers addObject:[nc addObserverForName:AVCaptureSessionWasInterruptedNotification
                                            object:self.captureSession
                                             queue:nil
                                        usingBlock:^(NSNotification* note) {
    NvCameraAppleSessionObj* strong = weakSelf;
    if (strong == nil || nv_session_is_closed(strong)) return;
    NvCameraAppleCoreObj* coreObj = strong.coreObj;
    if (coreObj == nil) return;
    NSNumber* num = note.userInfo[AVCaptureSessionInterruptionReasonKey];
    NvHybridCameraInterruptionReason reason = NV_HYBRID_CAMERA_INTERRUPTION_REASON_UNKNOWN;
    if (num != nil) {
      switch ((AVCaptureSessionInterruptionReason)num.integerValue) {
        case AVCaptureSessionInterruptionReasonVideoDeviceNotAvailableInBackground:
          reason = NV_HYBRID_CAMERA_INTERRUPTION_REASON_BACKGROUNDED;
          break;
        case AVCaptureSessionInterruptionReasonAudioDeviceInUseByAnotherClient:
          reason = NV_HYBRID_CAMERA_INTERRUPTION_REASON_AUDIO_DEVICE_IN_USE;
          break;
        case AVCaptureSessionInterruptionReasonVideoDeviceInUseByAnotherClient:
          reason = NV_HYBRID_CAMERA_INTERRUPTION_REASON_IN_USE_BY_ANOTHER_CLIENT;
          break;
        case AVCaptureSessionInterruptionReasonVideoDeviceNotAvailableDueToSystemPressure:
          reason = NV_HYBRID_CAMERA_INTERRUPTION_REASON_SYSTEM_PRESSURE;
          break;
        default:
          reason = NV_HYBRID_CAMERA_INTERRUPTION_REASON_UNKNOWN;
          break;
      }
    }
    NvDirectEventSink sink;
    if (nv_cam_apple_begin_sink_cb(coreObj, &sink)) {
      (void)nv_mod_camera_push_interrupted(sink, strong.surface, strong.sessionId, reason);
      nv_cam_apple_end_sink_cb(coreObj);
    }
    [strong emitSessionState:NV_HYBRID_CAMERA_SESSION_STATE_INTERRUPTED];
  }]];

  [self.observers addObject:[nc addObserverForName:AVCaptureSessionInterruptionEndedNotification
                                            object:self.captureSession
                                             queue:nil
                                        usingBlock:^(NSNotification* note) {
    (void)note;
    NvCameraAppleSessionObj* strong = weakSelf;
    if (strong != nil && !nv_session_is_closed(strong)) {
      AVCaptureSession* cs = nv_session_capture_session(strong);
      [strong emitSessionState:cs.isRunning
                                   ? NV_HYBRID_CAMERA_SESSION_STATE_ACTIVE
                                   : NV_HYBRID_CAMERA_SESSION_STATE_READY];
    }
  }]];
#endif
}

- (void)captureOutput:(AVCaptureOutput*)output
    didOutputSampleBuffer:(CMSampleBufferRef)sampleBuffer
           fromConnection:(AVCaptureConnection*)connection NV_CAMERA_APPLE_AVCAPTURE_API {
  if (nv_session_is_closed(self) || sampleBuffer == NULL) return;
  CVPixelBufferRef pb = CMSampleBufferGetImageBuffer(sampleBuffer);
  const uint64_t ts_ns =
      pb != NULL ? nv_cam_cmtime_to_ns_u64(CMSampleBufferGetPresentationTimeStamp(sampleBuffer))
                 : 0u;
  const uint16_t rotDeg = nv_cam_apple_connection_rotation_deg(connection);
  const bool connMirrored = (connection != nil && connection.isVideoMirrored);
  CVPixelBufferRef prevPb = NULL;

  os_unfair_lock_lock(&_stateLock);
  AVCaptureVideoDataOutput* vout = self.videoOutput;
  AVCaptureAudioDataOutput* aout = self.audioOutput;
  const bool mirrored = connMirrored || self.isFrontCamera;
  NvCameraAppleRecorderObj* rec = self.recorder;
  if (output == vout && pb != NULL && !nv_session_is_closed(self) && _active) {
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
      NvCameraAppleCoreObj* coreObj = self.coreObj;
      if (coreObj != nil) {
        (void)nv_cam_apple_emit_pb_internal(coreObj, self.sessionId, pb, ts_ns, rotDeg, mirrored);
      }
    }
    if (rec != nil) {
      (void)nv_cam_apple_recorder_obj_append_video_sb(rec, sampleBuffer);
    }
  } else if (output == aout) {
    if (rec != nil) {
      (void)nv_cam_apple_recorder_obj_append_audio_sb(rec, sampleBuffer);
    }
  }
}

@end

NV_CAMERA_APPLE_AVCAPTURE_API
static NvCameraAppleBarcodeDelegate* nv_detach_session_outputs_locked_cs(
    NvCameraAppleSessionObj* session, AVCaptureSession* cs) {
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
  NvCameraAppleBarcodeDelegate* detached = nv_cam_apple_barcode_detach_output(session, cs);
  nv_session_clear_latest_pb(session);
  return detached;
}

#if TARGET_OS_IOS
static void nv_rebind_previews_to_session(NvCameraAppleSessionObj* session) {
  os_unfair_lock_lock(&session->_stateLock);
  NSArray<NvCameraApplePreviewBinding*>* bindings = [session.previews copy];
  os_unfair_lock_unlock(&session->_stateLock);
  if (bindings.count == 0u) return;
  dispatch_block_t rebind = ^{
    AVCaptureSession* target = nv_session_capture_session(session);
    for (NvCameraApplePreviewBinding* b in bindings) {
      b.previewLayer.session = target;
    }
  };
  if ([NSThread isMainThread]) rebind();
  else dispatch_async(dispatch_get_main_queue(), rebind);
}
#endif

NV_CAMERA_APPLE_AVCAPTURE_API
static int32_t nv_configure_session_on_queue(
    NvCameraAppleSessionObj* session,
    const NvHybridCameraSessionConfigDecodeView* cfg,
    bool start_if_active,
    NvCameraAppleBarcodeDelegate* __strong* outDetachedBarcode) {
  if (outDetachedBarcode != NULL) *outDetachedBarcode = nil;
#if TARGET_OS_IOS
  if (cfg->enable_multi_cam && !AVCaptureMultiCamSession.isMultiCamSupported) {
    return NV_MOD_UNSUPPORTED;
  }
#else
  if (cfg->enable_multi_cam) {
    return NV_MOD_UNSUPPORTED;
  }
#endif
  /* Validate target device, explicit `format_id`, and input creation BEFORE touching the live
   * `AVCaptureSession` so invalid configurations leave an active stream intact. */
  NvCameraAppleContinuityLens targetLens = NV_CAMERA_APPLE_CONTINUITY_LENS_NONE;
  AVCaptureDevice* dev = nv_cam_apple_select_device(cfg, &targetLens);
  if (dev == nil) return NV_MOD_NOT_FOUND;
  if (cfg->has_format_id &&
      (cfg->format_id == 0u || (NSUInteger)(cfg->format_id - 1u) >= dev.formats.count)) {
    return NV_MOD_NOT_FOUND;
  }
  if (nv_cam_apple_try_fast_continuity_lens_switch(session, dev, cfg, targetLens, start_if_active)) {
    return NV_MOD_OK;
  }

  NSError* inErr = nil;
  AVCaptureDeviceInput* videoIn = [AVCaptureDeviceInput deviceInputWithDevice:dev error:&inErr];
  if (videoIn == nil || inErr != nil) return NV_MOD_PERMISSION_DENIED;

#if TARGET_OS_IOS
  AVCaptureSession* curCs = nv_session_capture_session(session);
  const bool isMulti = [curCs isKindOfClass:[AVCaptureMultiCamSession class]];
  if (cfg->enable_multi_cam != isMulti) {
    if (curCs.isRunning) {
      [curCs stopRunning];
    }
    [curCs beginConfiguration];
    NvCameraAppleBarcodeDelegate* multiDetached = nv_detach_session_outputs_locked_cs(session, curCs);
    if (outDetachedBarcode != NULL && multiDetached != nil) *outDetachedBarcode = multiDetached;
    if (session.videoInput != nil) {
      [curCs removeInput:session.videoInput];
      session.videoInput = nil;
    }
    if (session.audioInput != nil) {
      [curCs removeInput:session.audioInput];
      session.audioInput = nil;
    }
    [curCs commitConfiguration];
    nv_cam_apple_remove_observers(session.observers);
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
    nv_rebind_previews_to_session(session);
  }
#endif

  AVCaptureSession* cs = nv_session_capture_session(session);
  AVCaptureDeviceInput* prevVideoIn = session.videoInput;
  [cs beginConfiguration];
  if (prevVideoIn != nil) [cs removeInput:prevVideoIn];
  if (![cs canAddInput:videoIn]) {
    if (prevVideoIn != nil && [cs canAddInput:prevVideoIn]) {
      [cs addInput:prevVideoIn];
    }
    [cs commitConfiguration];
    return NV_MOD_INTERNAL_ERROR;
  }
  if (session.audioInput != nil) [cs removeInput:session.audioInput];
  NvCameraAppleBarcodeDelegate* detachedBarcode = nv_detach_session_outputs_locked_cs(session, cs);
  if (outDetachedBarcode != NULL && detachedBarcode != nil) *outDetachedBarcode = detachedBarcode;
  session.audioInput = nil;

  [cs addInput:videoIn];
  session.videoInput = videoIn;
  if (targetLens != NV_CAMERA_APPLE_CONTINUITY_LENS_NONE) {
    (void)nv_cam_apple_continuity_set_lens_ns(dev.uniqueID, targetLens);
  }

  /* Add outputs BEFORE applying format & querying `availableVideoCVPixelFormatTypes` /
   * `isAppleProRAWSupported` so AVFoundation evaluates capabilities against the live graph. */
  AVCaptureVideoDataOutput* vout = nil;
  NvCameraAppleFrameFn frame_cb = NULL;
  void* frame_ctx = NULL;
  if (session.coreObj != nil) {
    nv_cam_apple_get_frame_cb(session.coreObj, &frame_cb, &frame_ctx);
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
  const int32_t fmtRc = nv_cam_apple_apply_device_format_and_controls(
      dev, cfg, &w, &h, &deviceHdrActive, &desiredFmt, &hasDesiredDur, &desiredDur);
  if (fmtRc != NV_MOD_OK) {
    if (vout != nil) { [vout setSampleBufferDelegate:nil queue:NULL]; [cs removeOutput:vout]; }
    if (newAudioOut != nil) { [newAudioOut setSampleBufferDelegate:nil queue:NULL]; [cs removeOutput:newAudioOut]; }
    if (newPhoto != nil) [cs removeOutput:newPhoto];
    if (session.audioInput != nil) { [cs removeInput:session.audioInput]; session.audioInput = nil; }
    [cs removeInput:videoIn]; session.videoInput = nil;
    os_unfair_lock_lock(&session->_stateLock); session.videoDevice = nil; os_unfair_lock_unlock(&session->_stateLock);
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
    activePixFmt = (OSType)nv_camera_apple_pick_video_pixel_format(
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

  NvHybridCameraPhotoQualityPrioritization resolvedPrio = cfg->photo_quality_prioritization;
  uint32_t resolvedMaxPhotoW = 0u;
  uint32_t resolvedMaxPhotoH = 0u;
  if (newPhoto != nil) {
    nv_cam_apple_configure_photo_output(
        newPhoto, dev, cfg, &resolvedPrio, &resolvedMaxPhotoW, &resolvedMaxPhotoH);
  }
  nv_cam_apple_barcode_attach_output(session, cs, cfg);

  nv_cam_apple_commit_and_reconcile_config(
      cs, dev, desiredFmt, hasDesiredDur, desiredDur, newPhoto, resolvedMaxPhotoW, resolvedMaxPhotoH, &w, &h);
  nv_cam_apple_barcode_apply_types(session, cs);

  const bool isFront = (nv_cam_apple_device_position(dev) == NV_HYBRID_CAMERA_POSITION_FRONT);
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
  nv_cam_apple_record_session_topology_locked(session, cfg);
  os_unfair_lock_unlock(&session->_stateLock);

  if (start_if_active) {
    if (cfg->active && !cs.isRunning) nv_cam_apple_start_running_preserving_format(session);
    else if (!cfg->active && cs.isRunning) [cs stopRunning];
  }
  return NV_MOD_OK;
}

int32_t nv_cam_apple_open_session_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NvAsyncBytesDone on_done, void* done_ctx) {
  if (coreObj == nil || on_done == NULL) return NV_MOD_INVALID_ARG;
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvHybridCameraSessionConfigDecodeView cfg;
    if (!nv_hybrid_camera_decode_camera_session_config_exact(config_ptr, config_len, &cfg)) return NV_MOD_CODEC;
    if (cfg.has_max_photo_dimensions && (cfg.max_photo_dimensions.width == 0u || cfg.max_photo_dimensions.height == 0u)) {
      nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_INVALID_ARG);
      return NV_MOD_OK;
    }
    if (nv_cam_apple_core_is_destroyed(coreObj) || nv_cam_apple_cancel_is_recorded(coreObj, request_id)) {
      nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
      return NV_MOD_OK;
    }
    NSData* cfgCopy = (config_len > 0u && config_ptr != NULL) ? [NSData dataWithBytes:config_ptr length:config_len] : [NSData data];
    NvCameraAppleSessionObj* session = [[NvCameraAppleSessionObj alloc] initWithCoreObj:coreObj surface:surface];
    __weak NvCameraAppleCoreObj* weakCore = coreObj;
    const bool dispatched = nv_cam_apple_core_dispatch_pending_open(coreObj, session, ^{
      @autoreleasepool {
        NvCameraAppleCoreObj* strongCore = weakCore;
        if (strongCore == nil || nv_session_is_closed(session) || nv_cam_apple_core_is_destroyed(strongCore) ||
            nv_cam_apple_cancel_is_recorded(strongCore, request_id)) {
          nv_cam_apple_core_finish_pending_open(strongCore, session);
          nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
          return;
        }
        NvHybridCameraSessionConfigDecodeView localCfg;
        if (!nv_hybrid_camera_decode_camera_session_config_exact((const uint8_t*)cfgCopy.bytes, cfgCopy.length, &localCfg)) {
          nv_cam_apple_core_finish_pending_open(strongCore, session);
          nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_CODEC);
          return;
        }
        const int32_t rc = nv_configure_session_on_queue(session, &localCfg, false, NULL);
        if (rc != NV_MOD_OK) {
          nv_cam_apple_core_finish_pending_open(strongCore, session);
          nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, rc);
          return;
        }
        const uint32_t sid = nv_cam_apple_core_register_session(strongCore, session);
        if (sid == 0u) {
          if (session.captureSession.isRunning) [session.captureSession stopRunning];
          [session.videoOutput setSampleBufferDelegate:nil queue:NULL];
          [session.audioOutput setSampleBufferDelegate:nil queue:NULL];
          dispatch_sync(session.videoQueue, ^{});
          nv_cam_apple_barcode_drain(session);
          nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
          return;
        }
        if (!nv_session_is_closed(session)) {
          [session installSessionObservers];
          if (localCfg.active && !session.captureSession.isRunning) nv_cam_apple_start_running_preserving_format(session);
          [session emitSessionState:localCfg.active ? NV_HYBRID_CAMERA_SESSION_STATE_ACTIVE : NV_HYBRID_CAMERA_SESSION_STATE_READY];
        }
        nv_mod_camera_open_session_complete_ok(on_done, done_ctx, request_id, sid);
      }
    });
    if (!dispatched) nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
    return NV_MOD_OK;
  }
  nv_mod_camera_open_session_complete_err(on_done, done_ctx, request_id, NV_MOD_UNSUPPORTED);
  return NV_MOD_OK;
}

int32_t nv_cam_apple_configure_session_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NvAsyncBytesDone on_done, void* done_ctx) {
  if (coreObj == nil || on_done == NULL) return NV_MOD_INVALID_ARG;
  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    NvHybridCameraSessionConfigDecodeView cfg;
    if (!nv_hybrid_camera_decode_camera_session_config_exact(config_ptr, config_len, &cfg)) return NV_MOD_CODEC;
    if (cfg.has_max_photo_dimensions && (cfg.max_photo_dimensions.width == 0u || cfg.max_photo_dimensions.height == 0u)) {
      nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NV_MOD_INVALID_ARG);
      return NV_MOD_OK;
    }
    NvCameraAppleSessionObj* session = nv_cam_apple_session_lookup_for_surface(coreObj, surface, session_id);
    if (session == nil) {
      nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NV_MOD_NOT_FOUND);
      return NV_MOD_OK;
    }
    NSData* cfgCopy = (config_len > 0u && config_ptr != NULL) ? [NSData dataWithBytes:config_ptr length:config_len] : [NSData data];
    __weak NvCameraAppleCoreObj* weakCore = coreObj;
    dispatch_async(session.sessionQueue, ^{
      @autoreleasepool {
        NvCameraAppleCoreObj* strongCore = weakCore;
        if (strongCore == nil || nv_session_is_closed(session) || nv_cam_apple_core_is_destroyed(strongCore) ||
            nv_cam_apple_cancel_is_recorded(strongCore, request_id)) {
          nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NV_MOD_CANCELLED);
          return;
        }
        NvHybridCameraSessionConfigDecodeView localCfg;
        if (!nv_hybrid_camera_decode_camera_session_config_exact((const uint8_t*)cfgCopy.bytes, cfgCopy.length, &localCfg)) {
          nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NV_MOD_CODEC);
          return;
        }
        NvCameraAppleBarcodeDelegate* detachedBarcode = nil;
        const int32_t rc = nv_configure_session_on_queue(session, &localCfg, true, &detachedBarcode);
        nv_cam_apple_barcode_complete_after_drain(session, detachedBarcode, ^{
          if (rc != NV_MOD_OK) nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, rc);
          else nv_mod_camera_configure_session_complete_ok(on_done, done_ctx, request_id);
        });
      }
    });
    return NV_MOD_OK;
  }
  nv_mod_camera_configure_session_complete_err(on_done, done_ctx, request_id, NV_MOD_UNSUPPORTED);
  return NV_MOD_OK;
}

void nv_cam_apple_session_close_sync(
    NvCameraAppleSessionObj* session, NvCameraAppleCoreObj* coreObj) {
  if (session == nil) return;
  os_unfair_lock_lock(&session->_stateLock);
  atomic_store_explicit(&session->_closed, true, memory_order_release);
  session->_active = false;
  os_unfair_lock_unlock(&session->_stateLock);
  nv_cam_apple_session_cancel_all_photos(session);
  nv_cam_apple_session_cancel_rec_sync(session);
  dispatch_sync(session.sessionQueue, ^{
    @autoreleasepool {
      if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
        if (session.captureSession.isRunning) [session.captureSession stopRunning];
        [session.videoOutput setSampleBufferDelegate:nil queue:NULL];
        [session.audioOutput setSampleBufferDelegate:nil queue:NULL];
      }
    }
  });
  nv_cam_apple_remove_observers(session.observers);
  dispatch_sync(session.videoQueue, ^{});
  nv_cam_apple_barcode_drain(session);
  nv_session_clear_latest_pb(session);
  dispatch_sync(session.snapshotQueue, ^{});
  [session emitSessionState:NV_HYBRID_CAMERA_SESSION_STATE_CLOSED];
  if (coreObj != nil && session.sessionId != 0u) nv_cam_apple_notify_session_closed(coreObj, session.sessionId);

  if (@available(macOS 13.0, iOS 16.0, tvOS 17.0, *)) {
    os_unfair_lock_lock(&session->_stateLock);
    NSArray<NvCameraApplePreviewBinding*>* bindings = [session.previews copy];
    [session.previews removeAllObjects];
    os_unfair_lock_unlock(&session->_stateLock);
    if (bindings.count > 0u) {
      dispatch_block_t detach = ^{
        for (NvCameraApplePreviewBinding* b in bindings) {
          b.previewLayer.session = nil;
          [b.previewLayer removeFromSuperlayer];
        }
      };
      if ([NSThread isMainThread]) detach();
      else dispatch_async(dispatch_get_main_queue(), detach);
    }
  }
}

int32_t nv_cam_apple_close_session_impl(
    NvCameraAppleCoreObj* coreObj, NvSurfaceToken surface, uint32_t session_id) {
  NvCameraAppleSessionObj* session = nv_cam_apple_core_remove_session_for_surface(coreObj, surface, session_id);
  if (session == nil) return NV_MOD_NOT_FOUND;
  nv_cam_apple_session_close_sync(session, coreObj);
  return NV_MOD_OK;
}
#endif /* NV_CAMERA_APPLE_HAS_AVCAPTURE */
