/* Canonical `NveCameraAppleCore` lifecycle, ARC-owned state locking, session map, global observers,
 * and direct `NveModCameraHostOps` dispatch table wiring. */
#import "nve_camera_apple_internal.h"

#include <pthread.h>
#include <stdlib.h>
#include <string.h>

#ifdef NVE_CAMERA_APPLE_RUST_BUILD
#define NveCameraAppleCoreObj NveCameraAppleRustCoreObj
#endif

enum { kNveCamMaxCancelTombstones = 256u };

@interface NveCameraAppleCoreObj : NSObject {
 @public
  os_unfair_lock _lock;
  pthread_mutex_t _sinkLock;
  pthread_cond_t _sinkCv;
  uint32_t _sinkInflight;
  NveDirectEventSink _sink;
  NveCameraAppleFrameFn _frameCb;
  void* _frameCtx;
  NveCameraAppleSessionClosedFn _sessionClosedCb;
  void* _sessionClosedCtx;
  uint64_t _frameSeq;
  uint32_t _nextSessionId;
  uint64_t _cancelRing[kNveCamMaxCancelTombstones];
  uint32_t _cancelHead;
  uint32_t _cancelCount;
  bool _destroyed;
}
@property(nonatomic, strong) NSMutableDictionary<NSNumber*, NveCameraAppleSessionObj*>* sessions;
@property(nonatomic, strong) NSMutableArray<NveCameraAppleSessionObj*>* pendingOpens;
@property(nonatomic, strong) NSMutableArray<id<NSObject>>* observers;
@property(nonatomic, strong) id effectsObserver;
@end

@implementation NveCameraAppleCoreObj

- (instancetype)init {
  self = [super init];
  if (self != nil) {
    _lock = OS_UNFAIR_LOCK_INIT;
    pthread_mutex_init(&_sinkLock, NULL);
    pthread_cond_init(&_sinkCv, NULL);
    _sinkInflight = 0u;
    _sink.sink_ctx = NULL;
    _sink.emit_fn = NULL;
    _frameCb = NULL;
    _frameCtx = NULL;
    _sessionClosedCb = NULL;
    _sessionClosedCtx = NULL;
    _frameSeq = 0u;
    _nextSessionId = 1u;
    _cancelHead = 0u;
    _cancelCount = 0u;
    _destroyed = false;
    _sessions = [NSMutableDictionary dictionary];
    _pendingOpens = [NSMutableArray array];
    _observers = [NSMutableArray array];
  }
  return self;
}

- (void)dealloc {
  pthread_cond_destroy(&_sinkCv);
  pthread_mutex_destroy(&_sinkLock);
}

- (void)installGlobalObservers {
  NSNotificationCenter* nc = [NSNotificationCenter defaultCenter];
  __weak NveCameraAppleCoreObj* weakSelf = self;
  void (^emitDeviceList)(NSNotification*) = ^(NSNotification* note) {
    (void)note;
    NveCameraAppleCoreObj* strong = weakSelf;
    if (strong == nil) return;
    const NveDirectEventSink sink = nve_cam_apple_get_sink(strong);
    if (sink.emit_fn != NULL) {
      const NveSurfaceToken tok = {0u, 0u};
      (void)nve_mod_camera_push_device_list_changed(sink, tok);
    }
  };
  void (^emitThermal)(NSNotification*) = ^(NSNotification* note) {
    (void)note;
    NveCameraAppleCoreObj* strong = weakSelf;
    if (strong == nil) return;
    const NveDirectEventSink sink = nve_cam_apple_get_sink(strong);
    if (sink.emit_fn != NULL) {
      const NveSurfaceToken tok = {0u, 0u};
      (void)nve_mod_camera_push_thermal_state_changed(sink, tok, nve_cam_apple_thermal_state_now());
    }
  };

#if TARGET_OS_OSX
  [self.observers addObject:[nc addObserverForName:AVCaptureDeviceWasConnectedNotification
                                            object:nil
                                             queue:nil
                                        usingBlock:emitDeviceList]];
  [self.observers addObject:[nc addObserverForName:AVCaptureDeviceWasDisconnectedNotification
                                            object:nil
                                             queue:nil
                                        usingBlock:emitDeviceList]];
#else
  if (@available(iOS 17.0, *)) {
    [self.observers addObject:[nc addObserverForName:AVCaptureDeviceWasConnectedNotification
                                              object:nil
                                               queue:nil
                                          usingBlock:emitDeviceList]];
    [self.observers addObject:[nc addObserverForName:AVCaptureDeviceWasDisconnectedNotification
                                              object:nil
                                               queue:nil
                                          usingBlock:emitDeviceList]];
  }
#endif
  [self.observers addObject:[nc addObserverForName:NSProcessInfoThermalStateDidChangeNotification
                                            object:nil
                                             queue:nil
                                        usingBlock:emitThermal]];
}

@end

NveCameraAppleCoreObj* nve_cam_apple_core_obj(const NveCameraAppleCore* core) {
  if (core == NULL || core->retained_obj == NULL) return nil;
  return (__bridge NveCameraAppleCoreObj*)core->retained_obj;
}

bool nve_cam_apple_core_is_destroyed(NveCameraAppleCoreObj* obj) {
  if (obj == nil) return true;
  os_unfair_lock_lock(&obj->_lock);
  const bool dead = obj->_destroyed;
  os_unfair_lock_unlock(&obj->_lock);
  return dead;
}

static _Thread_local uint32_t tl_nve_cam_apple_sink_depth = 0u;

NveDirectEventSink nve_cam_apple_get_sink(NveCameraAppleCoreObj* obj) {
  NveDirectEventSink out = {NULL, NULL};
  if (obj == nil) return out;
  pthread_mutex_lock(&obj->_sinkLock);
  if (!obj->_destroyed) out = obj->_sink;
  pthread_mutex_unlock(&obj->_sinkLock);
  return out;
}

bool nve_cam_apple_begin_sink_cb(NveCameraAppleCoreObj* obj, NveDirectEventSink* out_sink) {
  if (obj == nil || out_sink == NULL) return false;
  pthread_mutex_lock(&obj->_sinkLock);
  if (obj->_destroyed || obj->_sink.emit_fn == NULL) {
    pthread_mutex_unlock(&obj->_sinkLock);
    return false;
  }
  *out_sink = obj->_sink;
  obj->_sinkInflight += 1u;
  pthread_mutex_unlock(&obj->_sinkLock);
  tl_nve_cam_apple_sink_depth += 1u;
  return true;
}

void nve_cam_apple_end_sink_cb(NveCameraAppleCoreObj* obj) {
  if (tl_nve_cam_apple_sink_depth > 0u) tl_nve_cam_apple_sink_depth -= 1u;
  if (obj == nil) return;
  pthread_mutex_lock(&obj->_sinkLock);
  if (obj->_sinkInflight > 0u) obj->_sinkInflight -= 1u;
  if (obj->_sinkInflight == 0u) pthread_cond_broadcast(&obj->_sinkCv);
  pthread_mutex_unlock(&obj->_sinkLock);
}

void nve_cam_apple_get_frame_cb(
    NveCameraAppleCoreObj* obj, NveCameraAppleFrameFn* out_cb, void** out_ctx) {
  if (out_cb != NULL) *out_cb = NULL;
  if (out_ctx != NULL) *out_ctx = NULL;
  if (obj == nil) return;
  os_unfair_lock_lock(&obj->_lock);
  if (!obj->_destroyed) {
    if (out_cb != NULL) *out_cb = obj->_frameCb;
    if (out_ctx != NULL) *out_ctx = obj->_frameCtx;
  }
  os_unfair_lock_unlock(&obj->_lock);
}

void nve_cam_apple_notify_session_closed(NveCameraAppleCoreObj* obj, uint32_t session_id) {
  if (obj == nil || session_id == 0u) return;
  NveCameraAppleSessionClosedFn cb = NULL;
  void* ctx = NULL;
  os_unfair_lock_lock(&obj->_lock);
  if (!obj->_destroyed) {
    cb = obj->_sessionClosedCb;
    ctx = obj->_sessionClosedCtx;
  }
  os_unfair_lock_unlock(&obj->_lock);
  if (cb != NULL) {
    cb(ctx, session_id);
  }
}

uint64_t nve_cam_apple_next_frame_seq(NveCameraAppleCoreObj* obj) {
  if (obj == nil) return 1u;
  os_unfair_lock_lock(&obj->_lock);
  obj->_frameSeq += 1u;
  const uint64_t seq = obj->_frameSeq;
  os_unfair_lock_unlock(&obj->_lock);
  return seq;
}

void nve_cam_apple_cancel_record(NveCameraAppleCoreObj* obj, uint64_t request_id) {
  if (obj == nil || request_id == 0u) return;
  os_unfair_lock_lock(&obj->_lock);
  for (uint32_t i = 0u; i < obj->_cancelCount; ++i) {
    if (obj->_cancelRing[i] == request_id) {
      os_unfair_lock_unlock(&obj->_lock);
      return;
    }
  }
  obj->_cancelRing[obj->_cancelHead] = request_id;
  obj->_cancelHead = (obj->_cancelHead + 1u) % kNveCamMaxCancelTombstones;
  if (obj->_cancelCount < kNveCamMaxCancelTombstones) obj->_cancelCount += 1u;
  os_unfair_lock_unlock(&obj->_lock);
}

bool nve_cam_apple_cancel_is_recorded(NveCameraAppleCoreObj* obj, uint64_t request_id) {
  if (obj == nil || request_id == 0u) return false;
  bool found = false;
  os_unfair_lock_lock(&obj->_lock);
  for (uint32_t i = 0u; i < obj->_cancelCount; ++i) {
    if (obj->_cancelRing[i] == request_id) {
      found = true;
      break;
    }
  }
  os_unfair_lock_unlock(&obj->_lock);
  return found;
}

bool nve_cam_apple_core_dispatch_pending_open(
    NveCameraAppleCoreObj* obj, NveCameraAppleSessionObj* session, dispatch_block_t block) {
  if (obj == nil || session == nil || block == nil) return false;
  os_unfair_lock_lock(&obj->_lock);
  if (obj->_destroyed) {
    os_unfair_lock_unlock(&obj->_lock);
    return false;
  }
  [obj.pendingOpens addObject:session];
  /* Enqueue strictly before releasing `_lock` so `on_surface_teardown` / `core_destroy` barrier
   * `dispatch_sync(pending.sessionQueue, ^{})` is guaranteed to order strictly after `block`. */
  dispatch_async(session.sessionQueue, block);
  os_unfair_lock_unlock(&obj->_lock);
  return true;
}

void nve_cam_apple_core_finish_pending_open(
    NveCameraAppleCoreObj* obj, NveCameraAppleSessionObj* session) {
  if (obj == nil || session == nil) return;
  os_unfair_lock_lock(&obj->_lock);
  [obj.pendingOpens removeObjectIdenticalTo:session];
  os_unfair_lock_unlock(&obj->_lock);
}

uint32_t nve_cam_apple_core_register_session(
    NveCameraAppleCoreObj* obj, NveCameraAppleSessionObj* session) {
  if (obj == nil || session == nil) return 0u;
  os_unfair_lock_lock(&obj->_lock);
  [obj.pendingOpens removeObjectIdenticalTo:session];
  if (obj->_destroyed || nve_session_is_closed(session)) {
    os_unfair_lock_unlock(&obj->_lock);
    return 0u;
  }
  uint32_t sid = obj->_nextSessionId++;
  if (sid == 0u) sid = obj->_nextSessionId++;
  session.sessionId = sid;
  obj.sessions[@(sid)] = session;
  os_unfair_lock_unlock(&obj->_lock);
  return sid;
}

NveCameraAppleSessionObj* nve_cam_apple_session_lookup(
    NveCameraAppleCoreObj* obj, uint32_t session_id) {
  if (obj == nil || session_id == 0u) return nil;
  os_unfair_lock_lock(&obj->_lock);
  NveCameraAppleSessionObj* session = obj->_destroyed ? nil : obj.sessions[@(session_id)];
  os_unfair_lock_unlock(&obj->_lock);
  return session;
}

NveCameraAppleSessionObj* nve_cam_apple_session_lookup_for_surface(
    NveCameraAppleCoreObj* obj, NveSurfaceToken surface, uint32_t session_id) {
  if (obj == nil || session_id == 0u) return nil;
  os_unfair_lock_lock(&obj->_lock);
  NveCameraAppleSessionObj* session = obj->_destroyed ? nil : obj.sessions[@(session_id)];
  if (session != nil && !nve_cam_surface_allows_session(surface, session.surface)) {
    session = nil;
  }
  os_unfair_lock_unlock(&obj->_lock);
  return session;
}

NveCameraAppleSessionObj* nve_cam_apple_core_remove_session(
    NveCameraAppleCoreObj* obj, uint32_t session_id) {
  if (obj == nil || session_id == 0u) return nil;
  os_unfair_lock_lock(&obj->_lock);
  NveCameraAppleSessionObj* session = obj.sessions[@(session_id)];
  if (session != nil) [obj.sessions removeObjectForKey:@(session_id)];
  os_unfair_lock_unlock(&obj->_lock);
  return session;
}

NveCameraAppleSessionObj* nve_cam_apple_core_remove_session_for_surface(
    NveCameraAppleCoreObj* obj, NveSurfaceToken surface, uint32_t session_id) {
  if (obj == nil || session_id == 0u) return nil;
  os_unfair_lock_lock(&obj->_lock);
  NveCameraAppleSessionObj* session = obj.sessions[@(session_id)];
  if (session != nil) {
    if (!nve_cam_surface_allows_session(surface, session.surface)) {
      session = nil;
    } else {
      [obj.sessions removeObjectForKey:@(session_id)];
    }
  }
  os_unfair_lock_unlock(&obj->_lock);
  return session;
}

NSArray<NveCameraAppleSessionObj*>* nve_cam_apple_core_all_sessions(NveCameraAppleCoreObj* obj) {
  if (obj == nil) return @[];
  os_unfair_lock_lock(&obj->_lock);
  NSArray<NveCameraAppleSessionObj*>* list = obj->_destroyed ? @[] : [obj.sessions.allValues copy];
  os_unfair_lock_unlock(&obj->_lock);
  return list ?: @[];
}

static void op_on_surface_teardown(void* host_ctx, NveSurfaceToken surface) {
  surface = nve_cam_canonicalize_surface(surface);
  if (host_ctx == NULL || nve_cam_surface_is_null(surface)) return;
  @autoreleasepool {
    NveCameraAppleCoreObj* obj = nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx);
    if (obj == nil) return;

    NSMutableArray<NSNumber*>* keysToRemove = [NSMutableArray array];
    NSMutableArray<NveCameraAppleSessionObj*>* sessionsToClose = [NSMutableArray array];
    NSMutableArray<NveCameraAppleSessionObj*>* pendingToDrain = [NSMutableArray array];

    os_unfair_lock_lock(&obj->_lock);
    for (NSNumber* key in obj.sessions) {
      NveCameraAppleSessionObj* session = obj.sessions[key];
      if (nve_cam_surface_eq(session.surface, surface)) {
        [keysToRemove addObject:key];
        [sessionsToClose addObject:session];
      }
    }
    for (NSNumber* key in keysToRemove) {
      [obj.sessions removeObjectForKey:key];
    }
    for (NSInteger i = (NSInteger)obj.pendingOpens.count - 1; i >= 0; --i) {
      NveCameraAppleSessionObj* pending = obj.pendingOpens[(NSUInteger)i];
      if (nve_cam_surface_eq(pending.surface, surface)) {
        atomic_store_explicit(&pending->_closed, true, memory_order_release);
        [pendingToDrain addObject:pending];
        [obj.pendingOpens removeObjectAtIndex:(NSUInteger)i];
      }
    }
    os_unfair_lock_unlock(&obj->_lock);

    for (NveCameraAppleSessionObj* session in sessionsToClose) {
      nve_cam_apple_session_close_sync(session, obj);
    }
    for (NveCameraAppleSessionObj* pending in pendingToDrain) {
      dispatch_sync(pending.sessionQueue, ^{});
      dispatch_sync(pending.videoQueue, ^{});
    }
  }
}

static int32_t op_open_session(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx) {
  return nve_cam_apple_open_session_impl(
      nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx), surface, request_id,
      config_ptr, config_len, on_done, done_ctx);
}

static int32_t op_configure_session(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NveAsyncBytesDone on_done, void* done_ctx) {
  return nve_cam_apple_configure_session_impl(
      nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx), surface, request_id, session_id,
      config_ptr, config_len, on_done, done_ctx);
}

#define NVE_APPLE_CORE_OBJ(ctx) nve_cam_apple_core_obj((const NveCameraAppleCore*)(ctx))
static int32_t op_set_active(void* h, NveSurfaceToken s, uint32_t sid, uint8_t a) {
  return nve_cam_apple_set_active_impl(NVE_APPLE_CORE_OBJ(h), s, sid, a);
}
static int32_t op_close_session(void* h, NveSurfaceToken s, uint32_t sid) {
  return nve_cam_apple_close_session_impl(NVE_APPLE_CORE_OBJ(h), s, sid);
}
static int32_t op_set_zoom(void* h, NveSurfaceToken s, uint32_t sid, float z) {
  return nve_cam_apple_set_zoom_impl(NVE_APPLE_CORE_OBJ(h), s, sid, z);
}
static int32_t op_set_torch(void* h, NveSurfaceToken s, uint32_t sid, NveHybridCameraTorchMode m) {
  return nve_cam_apple_set_torch_impl(NVE_APPLE_CORE_OBJ(h), s, sid, m);
}
static int32_t op_focus_point(void* h, NveSurfaceToken s, uint32_t sid, float x, float y) {
  return nve_cam_apple_focus_point_impl(NVE_APPLE_CORE_OBJ(h), s, sid, x, y);
}
static int32_t op_set_exposure_bias(void* h, NveSurfaceToken s, uint32_t sid, float ev) {
  return nve_cam_apple_set_exposure_bias_impl(NVE_APPLE_CORE_OBJ(h), s, sid, ev);
}
static int32_t op_ramp_zoom(void* h, NveSurfaceToken s, uint32_t sid, float z, float r) {
  return nve_cam_apple_ramp_zoom_impl(NVE_APPLE_CORE_OBJ(h), s, sid, z, r);
}
static int32_t op_cancel_zoom_ramp(void* h, NveSurfaceToken s, uint32_t sid) {
  return nve_cam_apple_cancel_zoom_ramp_impl(NVE_APPLE_CORE_OBJ(h), s, sid);
}

static int32_t op_set_manual_exposure(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id, float iso, uint64_t duration_ns) {
  return nve_cam_apple_set_manual_exposure_impl(
      nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx), surface, session_id, iso,
      duration_ns);
}

static int32_t op_set_white_balance(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    NveHybridCameraWhiteBalanceMode mode, float temperature_k, float tint) {
  return nve_cam_apple_set_white_balance_impl(
      nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx), surface, session_id, mode,
      temperature_k, tint);
}

static int32_t op_set_3a_lock(
    void* host_ctx, NveSurfaceToken surface, uint32_t session_id,
    uint8_t lock_af, uint8_t lock_ae, uint8_t lock_awb) {
  return nve_cam_apple_set_3a_lock_impl(
      nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx), surface, session_id,
      lock_af, lock_ae, lock_awb);
}

static int32_t op_take_photo(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx) {
  return nve_cam_apple_take_photo_impl(
      nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx), surface, request_id, session_id,
      opts_ptr, opts_len, on_done, done_ctx);
}

static int32_t op_take_snapshot(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx) {
  return nve_cam_apple_take_snapshot_impl(
      nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx), surface, request_id, session_id,
      opts_ptr, opts_len, on_done, done_ctx);
}

static int32_t op_start_recording(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NveAsyncBytesDone on_done, void* done_ctx) {
  return nve_cam_apple_start_recording_impl(
      nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx), surface, request_id, session_id,
      opts_ptr, opts_len, on_done, done_ctx);
}

static int32_t op_pause_recording(void* host_ctx, NveSurfaceToken surface, uint32_t session_id) {
  return nve_cam_apple_pause_recording_impl(
      nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx), surface, session_id);
}

static int32_t op_resume_recording(void* host_ctx, NveSurfaceToken surface, uint32_t session_id) {
  return nve_cam_apple_resume_recording_impl(
      nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx), surface, session_id);
}

static int32_t op_stop_recording(
    void* host_ctx, NveSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NveAsyncBytesDone on_done, void* done_ctx) {
  return nve_cam_apple_stop_recording_impl(
      nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx), surface, request_id, session_id,
      on_done, done_ctx);
}

static void op_cancel(void* host_ctx, NveSurfaceToken surface, uint64_t request_id) {
  if (host_ctx == NULL || request_id == 0u) return;
  NveCameraAppleCoreObj* obj = nve_cam_apple_core_obj((const NveCameraAppleCore*)host_ctx);
  if (obj == nil) return;
  nve_cam_apple_cancel_record(obj, request_id);
  nve_cam_apple_cancel_session_ops(obj, surface, request_id);
}

NveCameraAppleCore* nve_camera_apple_core_create(void) {
  @autoreleasepool {
    NveCameraAppleCore* core = (NveCameraAppleCore*)calloc(1u, sizeof(NveCameraAppleCore));
    if (core == NULL) return NULL;
    NveCameraAppleCoreObj* obj = [[NveCameraAppleCoreObj alloc] init];
    if (obj == nil) {
      free(core);
      return NULL;
    }
    nve_cam_apple_init_default_video_effects();
    [obj installGlobalObservers];
    obj.effectsObserver = nve_cam_apple_install_effects_observer(obj);
    core->retained_obj = (__bridge_retained void*)obj;

    nve_mod_camera_init_host_ops(&core->ops, core);
    core->ops.on_surface_teardown = &op_on_surface_teardown;
    core->ops.capabilities = &nve_cam_apple_capabilities_impl;
    core->ops.check_permission = &nve_cam_apple_check_permission_impl;
    core->ops.request_permission = &nve_cam_apple_request_permission_impl;
    core->ops.list_devices = &nve_cam_apple_list_devices_impl;
    core->ops.list_formats = &nve_cam_apple_list_formats_impl;
    core->ops.open_session = &op_open_session;
    core->ops.configure_session = &op_configure_session;
    core->ops.set_active = &op_set_active;
    core->ops.close_session = &op_close_session;
    core->ops.set_zoom = &op_set_zoom;
    core->ops.set_torch = &op_set_torch;
    core->ops.focus_point = &op_focus_point;
    core->ops.set_exposure_bias = &op_set_exposure_bias;
    core->ops.ramp_zoom = &op_ramp_zoom;
    core->ops.cancel_zoom_ramp = &op_cancel_zoom_ramp;
    core->ops.set_manual_exposure = &op_set_manual_exposure;
    core->ops.set_white_balance = &op_set_white_balance;
    core->ops.set_3a_lock = &op_set_3a_lock;
    core->ops.take_photo = &op_take_photo;
    core->ops.take_snapshot = &op_take_snapshot;
    core->ops.start_recording = &op_start_recording;
    core->ops.pause_recording = &op_pause_recording;
    core->ops.resume_recording = &op_resume_recording;
    core->ops.stop_recording = &op_stop_recording;
    core->ops.get_video_effects = &nve_cam_apple_get_video_effects_impl;
    core->ops.set_video_effect_enabled = &nve_cam_apple_set_video_effect_enabled_impl;
    core->ops.set_video_effect_intensity = &nve_cam_apple_set_video_effect_intensity_impl;
    core->ops.set_background_replacement_url = &nve_cam_apple_set_background_replacement_url_impl;
    core->ops.perform_reaction = &nve_cam_apple_perform_reaction_impl;
    core->ops.show_system_video_effects_ui = &nve_cam_apple_show_system_video_effects_ui_impl;
    core->ops.cancel = &op_cancel;
    return core;
  }
}

void nve_camera_apple_core_destroy(NveCameraAppleCore* core) {
  if (core == NULL) return;
  @autoreleasepool {
    if (core->retained_obj != NULL) {
      NveCameraAppleCoreObj* obj =
          (__bridge_transfer NveCameraAppleCoreObj*)core->retained_obj;
      core->retained_obj = NULL;

      pthread_mutex_lock(&obj->_sinkLock);
      os_unfair_lock_lock(&obj->_lock);
      obj->_destroyed = true;
      obj->_sink.sink_ctx = NULL;
      obj->_sink.emit_fn = NULL;
      obj->_frameCb = NULL;
      obj->_frameCtx = NULL;
      obj->_sessionClosedCb = NULL;
      obj->_sessionClosedCtx = NULL;
      NSArray<NveCameraAppleSessionObj*>* activeSessions = [obj.sessions.allValues copy];
      [obj.sessions removeAllObjects];
      NSArray<NveCameraAppleSessionObj*>* pendingOpens = [obj.pendingOpens copy];
      [obj.pendingOpens removeAllObjects];
      for (NveCameraAppleSessionObj* pending in pendingOpens) {
        atomic_store_explicit(&pending->_closed, true, memory_order_release);
      }
      os_unfair_lock_unlock(&obj->_lock);
      while (obj->_sinkInflight > tl_nve_cam_apple_sink_depth) {
        pthread_cond_wait(&obj->_sinkCv, &obj->_sinkLock);
      }
      pthread_mutex_unlock(&obj->_sinkLock);

      nve_cam_apple_uninstall_effects_observer(obj.effectsObserver);
      obj.effectsObserver = nil;
      nve_cam_apple_remove_observers(obj.observers);
      for (NveCameraAppleSessionObj* pending in pendingOpens) {
        dispatch_sync(pending.sessionQueue, ^{});
        dispatch_sync(pending.videoQueue, ^{});
      }
      for (NveCameraAppleSessionObj* session in activeSessions) {
        nve_cam_apple_session_close_sync(session, obj);
      }
    }
    free(core);
  }
}

const NveModCameraHostOps* nve_camera_apple_core_host_ops(const NveCameraAppleCore* core) {
  return core != NULL ? &core->ops : NULL;
}

void* nve_camera_apple_core_objc_handle(const NveCameraAppleCore* core) {
  return core != NULL ? core->retained_obj : NULL;
}

void nve_camera_apple_core_set_event_sink(NveCameraAppleCore* core, NveDirectEventSink sink) {
  NveCameraAppleCoreObj* obj = nve_cam_apple_core_obj(core);
  if (obj == nil) return;
  pthread_mutex_lock(&obj->_sinkLock);
  if (!obj->_destroyed) {
    obj->_sink = sink;
    while (obj->_sinkInflight > tl_nve_cam_apple_sink_depth) {
      pthread_cond_wait(&obj->_sinkCv, &obj->_sinkLock);
    }
  }
  pthread_mutex_unlock(&obj->_sinkLock);
}

void nve_camera_apple_core_set_frame_callback(
    NveCameraAppleCore* core, NveCameraAppleFrameFn cb, void* ctx) {
  NveCameraAppleCoreObj* obj = nve_cam_apple_core_obj(core);
  if (obj == nil) return;
  os_unfair_lock_lock(&obj->_lock);
  if (!obj->_destroyed) {
    obj->_frameCb = cb;
    obj->_frameCtx = cb != NULL ? ctx : NULL;
  }
  os_unfair_lock_unlock(&obj->_lock);
}

void nve_camera_apple_core_set_session_closed_callback(
    NveCameraAppleCore* core, NveCameraAppleSessionClosedFn cb, void* ctx) {
  NveCameraAppleCoreObj* obj = nve_cam_apple_core_obj(core);
  if (obj == nil) return;
  os_unfair_lock_lock(&obj->_lock);
  if (!obj->_destroyed) {
    obj->_sessionClosedCb = cb;
    obj->_sessionClosedCtx = cb != NULL ? ctx : NULL;
  }
  os_unfair_lock_unlock(&obj->_lock);
}

uint32_t nve_camera_apple_core_insert_headless_session(
    NveCameraAppleCore* core, NveSurfaceToken surface) {
  NveCameraAppleCoreObj* obj = nve_cam_apple_core_obj(core);
  if (obj == nil) return 0u;
  @autoreleasepool {
    NveCameraAppleSessionObj* session =
        [[NveCameraAppleSessionObj alloc] initWithCoreObj:obj surface:surface];
    const uint32_t sid = nve_cam_apple_core_register_session(obj, session);
    if (sid != 0u) {
      [session emitSessionState:NVE_HYBRID_CAMERA_SESSION_STATE_READY];
    }
    return sid;
  }
}
