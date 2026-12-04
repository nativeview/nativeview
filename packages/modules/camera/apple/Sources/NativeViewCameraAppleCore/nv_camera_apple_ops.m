/* Canonical `NativeViewCameraAppleCore` lifecycle, ARC-owned state locking, session map, global observers,
 * and direct `NvModCameraHostOps` dispatch table wiring. */
#import "nv_camera_apple_internal.h"

#include <pthread.h>
#include <stdlib.h>
#include <string.h>

#ifdef NV_CAMERA_APPLE_RUST_BUILD
#define NvCameraAppleCoreObj NvCameraAppleRustCoreObj
#endif

enum { kNvCamMaxCancelTombstones = 256u };

@interface NvCameraAppleCoreObj : NSObject {
 @public
  os_unfair_lock _lock;
  pthread_mutex_t _sinkLock;
  pthread_cond_t _sinkCv;
  uint32_t _sinkInflight;
  NvDirectEventSink _sink;
  NvCameraAppleFrameFn _frameCb;
  void* _frameCtx;
  NvCameraAppleSessionClosedFn _sessionClosedCb;
  void* _sessionClosedCtx;
  uint64_t _frameSeq;
  uint32_t _nextSessionId;
  uint64_t _cancelRing[kNvCamMaxCancelTombstones];
  uint32_t _cancelHead;
  uint32_t _cancelCount;
  bool _destroyed;
}
@property(nonatomic, strong) NSMutableDictionary<NSNumber*, NvCameraAppleSessionObj*>* sessions;
@property(nonatomic, strong) NSMutableArray<NvCameraAppleSessionObj*>* pendingOpens;
@property(nonatomic, strong) NSMutableArray<id<NSObject>>* observers;
@property(nonatomic, strong) id effectsObserver;
@end

@implementation NvCameraAppleCoreObj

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
  __weak NvCameraAppleCoreObj* weakSelf = self;
  void (^emitDeviceList)(NSNotification*) = ^(NSNotification* note) {
    (void)note;
    NvCameraAppleCoreObj* strong = weakSelf;
    if (strong == nil) return;
    const NvDirectEventSink sink = nv_cam_apple_get_sink(strong);
    if (sink.emit_fn != NULL) {
      const NvSurfaceToken tok = {0u, 0u};
      (void)nv_mod_camera_push_device_list_changed(sink, tok);
    }
  };
  void (^emitThermal)(NSNotification*) = ^(NSNotification* note) {
    (void)note;
    NvCameraAppleCoreObj* strong = weakSelf;
    if (strong == nil) return;
    const NvDirectEventSink sink = nv_cam_apple_get_sink(strong);
    if (sink.emit_fn != NULL) {
      const NvSurfaceToken tok = {0u, 0u};
      (void)nv_mod_camera_push_thermal_state_changed(sink, tok, nv_cam_apple_thermal_state_now());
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

NvCameraAppleCoreObj* nv_cam_apple_core_obj(const NativeViewCameraAppleCore* core) {
  if (core == NULL || core->retained_obj == NULL) return nil;
  return (__bridge NvCameraAppleCoreObj*)core->retained_obj;
}

bool nv_cam_apple_core_is_destroyed(NvCameraAppleCoreObj* obj) {
  if (obj == nil) return true;
  os_unfair_lock_lock(&obj->_lock);
  const bool dead = obj->_destroyed;
  os_unfair_lock_unlock(&obj->_lock);
  return dead;
}

static _Thread_local uint32_t tl_nv_cam_apple_sink_depth = 0u;

NvDirectEventSink nv_cam_apple_get_sink(NvCameraAppleCoreObj* obj) {
  NvDirectEventSink out = {NULL, NULL};
  if (obj == nil) return out;
  pthread_mutex_lock(&obj->_sinkLock);
  if (!obj->_destroyed) out = obj->_sink;
  pthread_mutex_unlock(&obj->_sinkLock);
  return out;
}

bool nv_cam_apple_begin_sink_cb(NvCameraAppleCoreObj* obj, NvDirectEventSink* out_sink) {
  if (obj == nil || out_sink == NULL) return false;
  pthread_mutex_lock(&obj->_sinkLock);
  if (obj->_destroyed || obj->_sink.emit_fn == NULL) {
    pthread_mutex_unlock(&obj->_sinkLock);
    return false;
  }
  *out_sink = obj->_sink;
  obj->_sinkInflight += 1u;
  pthread_mutex_unlock(&obj->_sinkLock);
  tl_nv_cam_apple_sink_depth += 1u;
  return true;
}

void nv_cam_apple_end_sink_cb(NvCameraAppleCoreObj* obj) {
  if (tl_nv_cam_apple_sink_depth > 0u) tl_nv_cam_apple_sink_depth -= 1u;
  if (obj == nil) return;
  pthread_mutex_lock(&obj->_sinkLock);
  if (obj->_sinkInflight > 0u) obj->_sinkInflight -= 1u;
  if (obj->_sinkInflight == 0u) pthread_cond_broadcast(&obj->_sinkCv);
  pthread_mutex_unlock(&obj->_sinkLock);
}

void nv_cam_apple_get_frame_cb(
    NvCameraAppleCoreObj* obj, NvCameraAppleFrameFn* out_cb, void** out_ctx) {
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

void nv_cam_apple_notify_session_closed(NvCameraAppleCoreObj* obj, uint32_t session_id) {
  if (obj == nil || session_id == 0u) return;
  NvCameraAppleSessionClosedFn cb = NULL;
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

uint64_t nv_cam_apple_next_frame_seq(NvCameraAppleCoreObj* obj) {
  if (obj == nil) return 1u;
  os_unfair_lock_lock(&obj->_lock);
  obj->_frameSeq += 1u;
  const uint64_t seq = obj->_frameSeq;
  os_unfair_lock_unlock(&obj->_lock);
  return seq;
}

void nv_cam_apple_cancel_record(NvCameraAppleCoreObj* obj, uint64_t request_id) {
  if (obj == nil || request_id == 0u) return;
  os_unfair_lock_lock(&obj->_lock);
  for (uint32_t i = 0u; i < obj->_cancelCount; ++i) {
    if (obj->_cancelRing[i] == request_id) {
      os_unfair_lock_unlock(&obj->_lock);
      return;
    }
  }
  obj->_cancelRing[obj->_cancelHead] = request_id;
  obj->_cancelHead = (obj->_cancelHead + 1u) % kNvCamMaxCancelTombstones;
  if (obj->_cancelCount < kNvCamMaxCancelTombstones) obj->_cancelCount += 1u;
  os_unfair_lock_unlock(&obj->_lock);
}

bool nv_cam_apple_cancel_is_recorded(NvCameraAppleCoreObj* obj, uint64_t request_id) {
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

bool nv_cam_apple_core_dispatch_pending_open(
    NvCameraAppleCoreObj* obj, NvCameraAppleSessionObj* session, dispatch_block_t block) {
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

void nv_cam_apple_core_finish_pending_open(
    NvCameraAppleCoreObj* obj, NvCameraAppleSessionObj* session) {
  if (obj == nil || session == nil) return;
  os_unfair_lock_lock(&obj->_lock);
  [obj.pendingOpens removeObjectIdenticalTo:session];
  os_unfair_lock_unlock(&obj->_lock);
}

uint32_t nv_cam_apple_core_register_session(
    NvCameraAppleCoreObj* obj, NvCameraAppleSessionObj* session) {
  if (obj == nil || session == nil) return 0u;
  os_unfair_lock_lock(&obj->_lock);
  [obj.pendingOpens removeObjectIdenticalTo:session];
  if (obj->_destroyed || nv_session_is_closed(session)) {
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

NvCameraAppleSessionObj* nv_cam_apple_session_lookup(
    NvCameraAppleCoreObj* obj, uint32_t session_id) {
  if (obj == nil || session_id == 0u) return nil;
  os_unfair_lock_lock(&obj->_lock);
  NvCameraAppleSessionObj* session = obj->_destroyed ? nil : obj.sessions[@(session_id)];
  os_unfair_lock_unlock(&obj->_lock);
  return session;
}

NvCameraAppleSessionObj* nv_cam_apple_session_lookup_for_surface(
    NvCameraAppleCoreObj* obj, NvSurfaceToken surface, uint32_t session_id) {
  if (obj == nil || session_id == 0u) return nil;
  os_unfair_lock_lock(&obj->_lock);
  NvCameraAppleSessionObj* session = obj->_destroyed ? nil : obj.sessions[@(session_id)];
  if (session != nil && !nv_cam_surface_allows_session(surface, session.surface)) {
    session = nil;
  }
  os_unfair_lock_unlock(&obj->_lock);
  return session;
}

NvCameraAppleSessionObj* nv_cam_apple_core_remove_session(
    NvCameraAppleCoreObj* obj, uint32_t session_id) {
  if (obj == nil || session_id == 0u) return nil;
  os_unfair_lock_lock(&obj->_lock);
  NvCameraAppleSessionObj* session = obj.sessions[@(session_id)];
  if (session != nil) [obj.sessions removeObjectForKey:@(session_id)];
  os_unfair_lock_unlock(&obj->_lock);
  return session;
}

NvCameraAppleSessionObj* nv_cam_apple_core_remove_session_for_surface(
    NvCameraAppleCoreObj* obj, NvSurfaceToken surface, uint32_t session_id) {
  if (obj == nil || session_id == 0u) return nil;
  os_unfair_lock_lock(&obj->_lock);
  NvCameraAppleSessionObj* session = obj.sessions[@(session_id)];
  if (session != nil) {
    if (!nv_cam_surface_allows_session(surface, session.surface)) {
      session = nil;
    } else {
      [obj.sessions removeObjectForKey:@(session_id)];
    }
  }
  os_unfair_lock_unlock(&obj->_lock);
  return session;
}

NSArray<NvCameraAppleSessionObj*>* nv_cam_apple_core_all_sessions(NvCameraAppleCoreObj* obj) {
  if (obj == nil) return @[];
  os_unfair_lock_lock(&obj->_lock);
  NSArray<NvCameraAppleSessionObj*>* list = obj->_destroyed ? @[] : [obj.sessions.allValues copy];
  os_unfair_lock_unlock(&obj->_lock);
  return list ?: @[];
}

static void op_on_surface_teardown(void* host_ctx, NvSurfaceToken surface) {
  surface = nv_cam_canonicalize_surface(surface);
  if (host_ctx == NULL || nv_cam_surface_is_null(surface)) return;
  @autoreleasepool {
    NvCameraAppleCoreObj* obj = nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx);
    if (obj == nil) return;

    NSMutableArray<NSNumber*>* keysToRemove = [NSMutableArray array];
    NSMutableArray<NvCameraAppleSessionObj*>* sessionsToClose = [NSMutableArray array];
    NSMutableArray<NvCameraAppleSessionObj*>* pendingToDrain = [NSMutableArray array];

    os_unfair_lock_lock(&obj->_lock);
    for (NSNumber* key in obj.sessions) {
      NvCameraAppleSessionObj* session = obj.sessions[key];
      if (nv_cam_surface_eq(session.surface, surface)) {
        [keysToRemove addObject:key];
        [sessionsToClose addObject:session];
      }
    }
    for (NSNumber* key in keysToRemove) {
      [obj.sessions removeObjectForKey:key];
    }
    for (NSInteger i = (NSInteger)obj.pendingOpens.count - 1; i >= 0; --i) {
      NvCameraAppleSessionObj* pending = obj.pendingOpens[(NSUInteger)i];
      if (nv_cam_surface_eq(pending.surface, surface)) {
        atomic_store_explicit(&pending->_closed, true, memory_order_release);
        [pendingToDrain addObject:pending];
        [obj.pendingOpens removeObjectAtIndex:(NSUInteger)i];
      }
    }
    os_unfair_lock_unlock(&obj->_lock);

    for (NvCameraAppleSessionObj* session in sessionsToClose) {
      nv_cam_apple_session_close_sync(session, obj);
    }
    for (NvCameraAppleSessionObj* pending in pendingToDrain) {
      dispatch_sync(pending.sessionQueue, ^{});
      dispatch_sync(pending.videoQueue, ^{});
    }
  }
}

static int32_t op_open_session(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id,
    const uint8_t* config_ptr, size_t config_len, NvAsyncBytesDone on_done, void* done_ctx) {
  return nv_cam_apple_open_session_impl(
      nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx), surface, request_id,
      config_ptr, config_len, on_done, done_ctx);
}

static int32_t op_configure_session(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* config_ptr, size_t config_len, NvAsyncBytesDone on_done, void* done_ctx) {
  return nv_cam_apple_configure_session_impl(
      nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx), surface, request_id, session_id,
      config_ptr, config_len, on_done, done_ctx);
}

#define NV_APPLE_CORE_OBJ(ctx) nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)(ctx))
static int32_t op_set_active(void* h, NvSurfaceToken s, uint32_t sid, uint8_t a) {
  return nv_cam_apple_set_active_impl(NV_APPLE_CORE_OBJ(h), s, sid, a);
}
static int32_t op_close_session(void* h, NvSurfaceToken s, uint32_t sid) {
  return nv_cam_apple_close_session_impl(NV_APPLE_CORE_OBJ(h), s, sid);
}
static int32_t op_set_zoom(void* h, NvSurfaceToken s, uint32_t sid, float z) {
  return nv_cam_apple_set_zoom_impl(NV_APPLE_CORE_OBJ(h), s, sid, z);
}
static int32_t op_set_torch(void* h, NvSurfaceToken s, uint32_t sid, NvHybridCameraTorchMode m) {
  return nv_cam_apple_set_torch_impl(NV_APPLE_CORE_OBJ(h), s, sid, m);
}
static int32_t op_focus_point(void* h, NvSurfaceToken s, uint32_t sid, float x, float y) {
  return nv_cam_apple_focus_point_impl(NV_APPLE_CORE_OBJ(h), s, sid, x, y);
}
static int32_t op_set_exposure_bias(void* h, NvSurfaceToken s, uint32_t sid, float ev) {
  return nv_cam_apple_set_exposure_bias_impl(NV_APPLE_CORE_OBJ(h), s, sid, ev);
}
static int32_t op_ramp_zoom(void* h, NvSurfaceToken s, uint32_t sid, float z, float r) {
  return nv_cam_apple_ramp_zoom_impl(NV_APPLE_CORE_OBJ(h), s, sid, z, r);
}
static int32_t op_cancel_zoom_ramp(void* h, NvSurfaceToken s, uint32_t sid) {
  return nv_cam_apple_cancel_zoom_ramp_impl(NV_APPLE_CORE_OBJ(h), s, sid);
}

static int32_t op_set_manual_exposure(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id, float iso, uint64_t duration_ns) {
  return nv_cam_apple_set_manual_exposure_impl(
      nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx), surface, session_id, iso,
      duration_ns);
}

static int32_t op_set_white_balance(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id,
    NvHybridCameraWhiteBalanceMode mode, float temperature_k, float tint) {
  return nv_cam_apple_set_white_balance_impl(
      nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx), surface, session_id, mode,
      temperature_k, tint);
}

static int32_t op_set_3a_lock(
    void* host_ctx, NvSurfaceToken surface, uint32_t session_id,
    uint8_t lock_af, uint8_t lock_ae, uint8_t lock_awb) {
  return nv_cam_apple_set_3a_lock_impl(
      nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx), surface, session_id,
      lock_af, lock_ae, lock_awb);
}

static int32_t op_take_photo(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx) {
  return nv_cam_apple_take_photo_impl(
      nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx), surface, request_id, session_id,
      opts_ptr, opts_len, on_done, done_ctx);
}

static int32_t op_take_snapshot(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx) {
  return nv_cam_apple_take_snapshot_impl(
      nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx), surface, request_id, session_id,
      opts_ptr, opts_len, on_done, done_ctx);
}

static int32_t op_start_recording(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    const uint8_t* opts_ptr, size_t opts_len, NvAsyncBytesDone on_done, void* done_ctx) {
  return nv_cam_apple_start_recording_impl(
      nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx), surface, request_id, session_id,
      opts_ptr, opts_len, on_done, done_ctx);
}

static int32_t op_pause_recording(void* host_ctx, NvSurfaceToken surface, uint32_t session_id) {
  return nv_cam_apple_pause_recording_impl(
      nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx), surface, session_id);
}

static int32_t op_resume_recording(void* host_ctx, NvSurfaceToken surface, uint32_t session_id) {
  return nv_cam_apple_resume_recording_impl(
      nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx), surface, session_id);
}

static int32_t op_stop_recording(
    void* host_ctx, NvSurfaceToken surface, uint64_t request_id, uint32_t session_id,
    NvAsyncBytesDone on_done, void* done_ctx) {
  return nv_cam_apple_stop_recording_impl(
      nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx), surface, request_id, session_id,
      on_done, done_ctx);
}

static void op_cancel(void* host_ctx, NvSurfaceToken surface, uint64_t request_id) {
  if (host_ctx == NULL || request_id == 0u) return;
  NvCameraAppleCoreObj* obj = nv_cam_apple_core_obj((const NativeViewCameraAppleCore*)host_ctx);
  if (obj == nil) return;
  nv_cam_apple_cancel_record(obj, request_id);
  nv_cam_apple_cancel_session_ops(obj, surface, request_id);
}

NativeViewCameraAppleCore* nv_camera_apple_core_create(void) {
  @autoreleasepool {
    NativeViewCameraAppleCore* core = (NativeViewCameraAppleCore*)calloc(1u, sizeof(NativeViewCameraAppleCore));
    if (core == NULL) return NULL;
    NvCameraAppleCoreObj* obj = [[NvCameraAppleCoreObj alloc] init];
    if (obj == nil) {
      free(core);
      return NULL;
    }
    nv_cam_apple_init_default_video_effects();
    [obj installGlobalObservers];
    obj.effectsObserver = nv_cam_apple_install_effects_observer(obj);
    core->retained_obj = (__bridge_retained void*)obj;

    nv_mod_camera_init_host_ops(&core->ops, core);
    core->ops.on_surface_teardown = &op_on_surface_teardown;
    core->ops.capabilities = &nv_cam_apple_capabilities_impl;
    core->ops.check_permission = &nv_cam_apple_check_permission_impl;
    core->ops.request_permission = &nv_cam_apple_request_permission_impl;
    core->ops.list_devices = &nv_cam_apple_list_devices_impl;
    core->ops.list_formats = &nv_cam_apple_list_formats_impl;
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
    core->ops.get_video_effects = &nv_cam_apple_get_video_effects_impl;
    core->ops.set_video_effect_enabled = &nv_cam_apple_set_video_effect_enabled_impl;
    core->ops.set_video_effect_intensity = &nv_cam_apple_set_video_effect_intensity_impl;
    core->ops.set_background_replacement_url = &nv_cam_apple_set_background_replacement_url_impl;
    core->ops.perform_reaction = &nv_cam_apple_perform_reaction_impl;
    core->ops.show_system_video_effects_ui = &nv_cam_apple_show_system_video_effects_ui_impl;
    core->ops.cancel = &op_cancel;
    return core;
  }
}

void nv_camera_apple_core_destroy(NativeViewCameraAppleCore* core) {
  if (core == NULL) return;
  @autoreleasepool {
    if (core->retained_obj != NULL) {
      NvCameraAppleCoreObj* obj =
          (__bridge_transfer NvCameraAppleCoreObj*)core->retained_obj;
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
      NSArray<NvCameraAppleSessionObj*>* activeSessions = [obj.sessions.allValues copy];
      [obj.sessions removeAllObjects];
      NSArray<NvCameraAppleSessionObj*>* pendingOpens = [obj.pendingOpens copy];
      [obj.pendingOpens removeAllObjects];
      for (NvCameraAppleSessionObj* pending in pendingOpens) {
        atomic_store_explicit(&pending->_closed, true, memory_order_release);
      }
      os_unfair_lock_unlock(&obj->_lock);
      while (obj->_sinkInflight > tl_nv_cam_apple_sink_depth) {
        pthread_cond_wait(&obj->_sinkCv, &obj->_sinkLock);
      }
      pthread_mutex_unlock(&obj->_sinkLock);

      nv_cam_apple_uninstall_effects_observer(obj.effectsObserver);
      obj.effectsObserver = nil;
      nv_cam_apple_remove_observers(obj.observers);
      for (NvCameraAppleSessionObj* pending in pendingOpens) {
        dispatch_sync(pending.sessionQueue, ^{});
        dispatch_sync(pending.videoQueue, ^{});
      }
      for (NvCameraAppleSessionObj* session in activeSessions) {
        nv_cam_apple_session_close_sync(session, obj);
      }
    }
    free(core);
  }
}

const NvModCameraHostOps* nv_camera_apple_core_host_ops(const NativeViewCameraAppleCore* core) {
  return core != NULL ? &core->ops : NULL;
}

void* nv_camera_apple_core_objc_handle(const NativeViewCameraAppleCore* core) {
  return core != NULL ? core->retained_obj : NULL;
}

void nv_camera_apple_core_set_event_sink(NativeViewCameraAppleCore* core, NvDirectEventSink sink) {
  NvCameraAppleCoreObj* obj = nv_cam_apple_core_obj(core);
  if (obj == nil) return;
  pthread_mutex_lock(&obj->_sinkLock);
  if (!obj->_destroyed) {
    obj->_sink = sink;
    while (obj->_sinkInflight > tl_nv_cam_apple_sink_depth) {
      pthread_cond_wait(&obj->_sinkCv, &obj->_sinkLock);
    }
  }
  pthread_mutex_unlock(&obj->_sinkLock);
}

void nv_camera_apple_core_set_frame_callback(
    NativeViewCameraAppleCore* core, NvCameraAppleFrameFn cb, void* ctx) {
  NvCameraAppleCoreObj* obj = nv_cam_apple_core_obj(core);
  if (obj == nil) return;
  os_unfair_lock_lock(&obj->_lock);
  if (!obj->_destroyed) {
    obj->_frameCb = cb;
    obj->_frameCtx = cb != NULL ? ctx : NULL;
  }
  os_unfair_lock_unlock(&obj->_lock);
}

void nv_camera_apple_core_set_session_closed_callback(
    NativeViewCameraAppleCore* core, NvCameraAppleSessionClosedFn cb, void* ctx) {
  NvCameraAppleCoreObj* obj = nv_cam_apple_core_obj(core);
  if (obj == nil) return;
  os_unfair_lock_lock(&obj->_lock);
  if (!obj->_destroyed) {
    obj->_sessionClosedCb = cb;
    obj->_sessionClosedCtx = cb != NULL ? ctx : NULL;
  }
  os_unfair_lock_unlock(&obj->_lock);
}

uint32_t nv_camera_apple_core_insert_headless_session(
    NativeViewCameraAppleCore* core, NvSurfaceToken surface) {
  NvCameraAppleCoreObj* obj = nv_cam_apple_core_obj(core);
  if (obj == nil) return 0u;
  @autoreleasepool {
    NvCameraAppleSessionObj* session =
        [[NvCameraAppleSessionObj alloc] initWithCoreObj:obj surface:surface];
    const uint32_t sid = nv_cam_apple_core_register_session(obj, session);
    if (sid != 0u) {
      [session emitSessionState:NV_HYBRID_CAMERA_SESSION_STATE_READY];
    }
    return sid;
  }
}
