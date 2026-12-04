#import "nv_video_apple_internal.h"

#include <math.h>
#include <string.h>

#if !__has_feature(objc_arc)
#error "nv_video_apple_core.m requires ARC (-fobjc-arc)"
#endif

static inline unsigned char nv_ascii_lower(unsigned char c) {
  return (c >= 'A' && c <= 'Z') ? (unsigned char)(c + ('a' - 'A')) : c;
}

static bool nv_has_valid_authority(const char *rest, size_t rest_len) {
  if (rest_len == 0u) return false;
  const char first = rest[0];
  return first != '/' && first != '?' && first != '#';
}

bool nv_apple_video_is_safe_media_uri(const char * _Nullable uri, size_t len) {
  if (uri == NULL || len == 0u || len > (size_t)NV_VIDEO_MAX_URI_BYTES) return false;
  size_t off = 0u;
  while (off < len && uri[off] == ' ') ++off;
  if (off == len) return false;
  const char *s = uri + off;
  const size_t n = len - off;
  for (size_t i = 0u; i < n; ++i) {
    const unsigned char c = (unsigned char)s[i];
    if (c <= 0x20u || c == 0x7Fu) return false;
  }
  static const char *const kPrefixes[3] = {"https://", "http://", "file://"};
  static const size_t kLens[3] = {8u, 7u, 7u};
  for (size_t p = 0u; p < 3u; ++p) {
    if (n <= kLens[p]) continue;
    bool ok = true;
    for (size_t i = 0u; i < kLens[p]; ++i) {
      if (nv_ascii_lower((unsigned char)s[i]) != (unsigned char)kPrefixes[p][i]) {
        ok = false;
        break;
      }
    }
    if (ok) {
      if (p < 2u) {
        return nv_has_valid_authority(s + kLens[p], n - kLens[p]);
      }
      return true;
    }
  }
  return false;
}

uint64_t nv_apple_video_seconds_to_clamped_ms(double sec) {
  if (!isfinite(sec) || sec <= 0.0) return 0u;
  const double ms = sec * 1000.0;
  /* Largest IEEE-754 binary64 value strictly below 2^64 is 2^64 - 2048 (0x1.fffffffffffffp+63). */
  const double kMaxUint64AsDouble = 18446744073709549568.0;
  if (!isfinite(ms) || ms >= kMaxUint64AsDouble) return UINT64_MAX;
  return (uint64_t)ms;
}

void nv_video_apple_capabilities(
    bool * _Nullable supported,
    bool * _Nullable hardware_decode,
    bool * _Nullable external_texture,
    bool * _Nullable rate_control,
    bool * _Nullable pip) {
#if TARGET_OS_WATCH
  const bool sup = false;
#else
  const bool sup = true;
#endif
  if (supported) *supported = sup;
  if (hardware_decode) *hardware_decode = sup;
  if (external_texture) *external_texture = false;
  if (rate_control) *rate_control = sup;
  if (pip) *pip = false;
}

#if TARGET_OS_WATCH

NvVideoAppleRegistryRef _Nonnull nv_video_apple_shared_registry(void) {
  static int kWatchDummy = 0;
  return (NvVideoAppleRegistryRef)&kWatchDummy;
}
NvVideoAppleRegistryRef _Nonnull nv_video_apple_registry_create(void) {
  return nv_video_apple_shared_registry();
}
void nv_video_apple_registry_retain(NvVideoAppleRegistryRef _Nullable reg) { (void)reg; }
void nv_video_apple_registry_release(NvVideoAppleRegistryRef _Nullable reg) { (void)reg; }
void nv_video_apple_registry_destroy(NvVideoAppleRegistryRef _Nullable reg) { (void)reg; }
void nv_video_apple_set_callbacks(
    NvVideoAppleRegistryRef _Nullable reg, const NvVideoAppleEventCallbacks * _Nullable cb) {
  (void)reg; (void)cb;
}
void nv_video_apple_clear_callbacks(
    NvVideoAppleRegistryRef _Nullable reg, void * _Nullable expected_ctx) {
  (void)reg; (void)expected_ctx;
}
#define NV_VIDEO_UNUSED __attribute__((unused))
int32_t nv_video_apple_create_session(
    NV_VIDEO_UNUSED NvVideoAppleRegistryRef _Nullable reg, NV_VIDEO_UNUSED uint32_t sid,
    NV_VIDEO_UNUSED uint32_t gen, NV_VIDEO_UNUSED const NvVideoAppleConfig * _Nullable cfg,
    NV_VIDEO_UNUSED uint32_t * _Nullable out_id) {
  return NV_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nv_video_apple_close_session(
    NV_VIDEO_UNUSED NvVideoAppleRegistryRef _Nullable reg, NV_VIDEO_UNUSED uint32_t s,
    NV_VIDEO_UNUSED uint32_t g, NV_VIDEO_UNUSED uint32_t sid) {
  return NV_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nv_video_apple_set_source(
    NV_VIDEO_UNUSED NvVideoAppleRegistryRef _Nullable reg, NV_VIDEO_UNUSED uint32_t s,
    NV_VIDEO_UNUSED uint32_t g, NV_VIDEO_UNUSED uint32_t sid,
    NV_VIDEO_UNUSED const char * _Nullable u, NV_VIDEO_UNUSED size_t n) {
  return NV_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nv_video_apple_play(
    NV_VIDEO_UNUSED NvVideoAppleRegistryRef _Nullable reg, NV_VIDEO_UNUSED uint32_t s,
    NV_VIDEO_UNUSED uint32_t g, NV_VIDEO_UNUSED uint32_t sid) {
  return NV_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nv_video_apple_pause(
    NV_VIDEO_UNUSED NvVideoAppleRegistryRef _Nullable reg, NV_VIDEO_UNUSED uint32_t s,
    NV_VIDEO_UNUSED uint32_t g, NV_VIDEO_UNUSED uint32_t sid) {
  return NV_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nv_video_apple_seek_ms(
    NV_VIDEO_UNUSED NvVideoAppleRegistryRef _Nullable reg, NV_VIDEO_UNUSED uint32_t s,
    NV_VIDEO_UNUSED uint32_t g, NV_VIDEO_UNUSED uint32_t sid, NV_VIDEO_UNUSED uint64_t ms) {
  return NV_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nv_video_apple_set_volume(
    NV_VIDEO_UNUSED NvVideoAppleRegistryRef _Nullable reg, NV_VIDEO_UNUSED uint32_t s,
    NV_VIDEO_UNUSED uint32_t g, NV_VIDEO_UNUSED uint32_t sid, NV_VIDEO_UNUSED float v) {
  return NV_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nv_video_apple_set_muted(
    NV_VIDEO_UNUSED NvVideoAppleRegistryRef _Nullable reg, NV_VIDEO_UNUSED uint32_t s,
    NV_VIDEO_UNUSED uint32_t g, NV_VIDEO_UNUSED uint32_t sid, NV_VIDEO_UNUSED bool m) {
  return NV_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nv_video_apple_set_looping(
    NV_VIDEO_UNUSED NvVideoAppleRegistryRef _Nullable reg, NV_VIDEO_UNUSED uint32_t s,
    NV_VIDEO_UNUSED uint32_t g, NV_VIDEO_UNUSED uint32_t sid, NV_VIDEO_UNUSED bool l) {
  return NV_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nv_video_apple_set_playback_rate(
    NV_VIDEO_UNUSED NvVideoAppleRegistryRef _Nullable reg, NV_VIDEO_UNUSED uint32_t s,
    NV_VIDEO_UNUSED uint32_t g, NV_VIDEO_UNUSED uint32_t sid, NV_VIDEO_UNUSED float r) {
  return NV_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nv_video_apple_set_allow_background_audio(
    NV_VIDEO_UNUSED NvVideoAppleRegistryRef _Nullable reg, NV_VIDEO_UNUSED uint32_t s,
    NV_VIDEO_UNUSED uint32_t g, NV_VIDEO_UNUSED uint32_t sid, NV_VIDEO_UNUSED bool a) {
  return NV_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nv_video_apple_set_progress_interval_ms(
    NV_VIDEO_UNUSED NvVideoAppleRegistryRef _Nullable reg, NV_VIDEO_UNUSED uint32_t s,
    NV_VIDEO_UNUSED uint32_t g, NV_VIDEO_UNUSED uint32_t sid, NV_VIDEO_UNUSED uint32_t ms) {
  return NV_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nv_video_apple_playback_state(
    NV_VIDEO_UNUSED NvVideoAppleRegistryRef _Nullable reg, NV_VIDEO_UNUSED uint32_t s,
    NV_VIDEO_UNUSED uint32_t g, NV_VIDEO_UNUSED uint32_t sid,
    NV_VIDEO_UNUSED NvVideoAppleSnapshot * _Nullable out) {
  return NV_VIDEO_APPLE_ERR_UNSUPPORTED;
}
#undef NV_VIDEO_UNUSED
void nv_video_apple_on_surface_teardown(
    NvVideoAppleRegistryRef _Nullable reg, uint32_t sid, uint32_t gen) {
  (void)reg; (void)sid; (void)gen;
}
bool nv_video_apple_session_has_progress_observer(
    NvVideoAppleRegistryRef _Nullable reg, uint32_t sid) {
  (void)reg; (void)sid; return false;
}
uint32_t nv_video_apple_session_count(NvVideoAppleRegistryRef _Nullable reg) {
  (void)reg; return 0u;
}

#else /* !TARGET_OS_WATCH */

static NSString * _Nullable nv_validated_nsstring_uri(const char * _Nullable uri, size_t len) {
  if (!nv_apple_video_is_safe_media_uri(uri, len)) return nil;
  size_t off = 0u;
  while (off < len && uri[off] == ' ') ++off;
  NSString *str = [[NSString alloc] initWithBytes:uri + off
                                           length:len - off
                                         encoding:NSUTF8StringEncoding];
  if (str == nil) return nil;
  NSURL *url = [NSURL URLWithString:str];
  NSString *scheme = url.scheme;
  if (url == nil || scheme == nil) return nil;
  const BOOL ok =
      ([scheme caseInsensitiveCompare:@"https"] == NSOrderedSame ||
       [scheme caseInsensitiveCompare:@"http"] == NSOrderedSame ||
       [scheme caseInsensitiveCompare:@"file"] == NSOrderedSame);
  return ok ? str : nil;
}

NS_ASSUME_NONNULL_BEGIN

@implementation NvVideoAppleRegistryObj

- (instancetype)init {
  self = [super init];
  if (self) {
    _sessions = [[NSMutableDictionary alloc] init];
    _nextSessionId = 1u;
  }
  return self;
}

- (nullable NvVideoAppleSession *)sessionForIdOnMain:(uint32_t)sessionId {
  if (sessionId == 0u) return nil;
  return _sessions[@(sessionId)];
}

- (void)emitReadyForSession:(NvVideoAppleSession *)session
                 durationMs:(uint64_t)durationMs
                      width:(uint32_t)width
                     height:(uint32_t)height {
  if (session.ownerSurfaceId == 0u || !_hasCallbacks || _callbacks.on_ready == NULL) return;
  _callbacks.on_ready(_callbacks.ctx, session.ownerSurfaceId, session.ownerReloadGen,
                      session.sessionId, durationMs, width, height);
}

- (void)emitStateChangedForSession:(NvVideoAppleSession *)session state:(uint8_t)state {
  if (session.ownerSurfaceId == 0u || !_hasCallbacks || _callbacks.on_state_changed == NULL) return;
  _callbacks.on_state_changed(_callbacks.ctx, session.ownerSurfaceId, session.ownerReloadGen,
                              session.sessionId, state);
}

- (void)emitProgressForSession:(NvVideoAppleSession *)session
                    positionMs:(uint64_t)posMs
                    durationMs:(uint64_t)durMs
                    bufferedMs:(uint64_t)bufMs {
  if (session.ownerSurfaceId == 0u || !_hasCallbacks || _callbacks.on_progress == NULL) return;
  _callbacks.on_progress(_callbacks.ctx, session.ownerSurfaceId, session.ownerReloadGen,
                         session.sessionId, posMs, durMs, bufMs);
}

- (void)emitEndedForSession:(NvVideoAppleSession *)session {
  if (session.ownerSurfaceId == 0u || !_hasCallbacks || _callbacks.on_ended == NULL) return;
  _callbacks.on_ended(_callbacks.ctx, session.ownerSurfaceId, session.ownerReloadGen,
                      session.sessionId);
}

- (void)emitErrorForSession:(NvVideoAppleSession *)session
                       code:(int32_t)code
                    message:(NSString *)message {
  if (session.ownerSurfaceId == 0u || !_hasCallbacks || _callbacks.on_error == NULL) return;
  NSData *utf8 = [message dataUsingEncoding:NSUTF8StringEncoding];
  _callbacks.on_error(_callbacks.ctx, session.ownerSurfaceId, session.ownerReloadGen,
                      session.sessionId, code,
                      utf8 != nil ? (const char *)utf8.bytes : NULL,
                      utf8 != nil ? utf8.length : 0u);
}

- (void)closeAllSessionsOnMain {
  NSArray<NvVideoAppleSession *> *all = _sessions.allValues;
  [_sessions removeAllObjects];
  for (NvVideoAppleSession *s in all) {
    [s closeAndCleanup];
  }
}

@end

NS_ASSUME_NONNULL_END

NvVideoAppleRegistryRef _Nonnull nv_video_apple_shared_registry(void) {
  static struct NvVideoAppleRegistryOpaque shared;
  static dispatch_once_t once;
  dispatch_once(&once, ^{
    NvVideoAppleRegistryObj *obj = [[NvVideoAppleRegistryObj alloc] init];
    shared.obj = (__bridge_retained void *)obj;
    atomic_init(&shared.refs, 1u);
    shared.is_shared = true;
  });
  return &shared;
}

NvVideoAppleRegistryRef _Nonnull nv_video_apple_registry_create(void) {
  struct NvVideoAppleRegistryOpaque *reg =
      (struct NvVideoAppleRegistryOpaque *)calloc(1u, sizeof(*reg));
  NvVideoAppleRegistryObj *obj = [[NvVideoAppleRegistryObj alloc] init];
  reg->obj = (__bridge_retained void *)obj;
  atomic_init(&reg->refs, 1u);
  reg->is_shared = false;
  return reg;
}

void nv_video_apple_registry_retain(NvVideoAppleRegistryRef _Nullable reg) {
  if (reg == NULL || reg->is_shared) return;
  atomic_fetch_add_explicit(&reg->refs, 1u, memory_order_relaxed);
}

static void nv_video_teardown_registry_obj(NvVideoAppleRegistryObj * _Nullable obj) {
  if (obj == nil) return;
  nv_video_run_main_sync(^{
    memset(&obj->_callbacks, 0, sizeof(obj->_callbacks));
    obj->_hasCallbacks = NO;
    [obj closeAllSessionsOnMain];
  });
}

void nv_video_apple_registry_release(NvVideoAppleRegistryRef _Nullable reg) {
  if (reg == NULL || reg->is_shared) return;
  if (atomic_fetch_sub_explicit(&reg->refs, 1u, memory_order_acq_rel) != 1u) return;
  NvVideoAppleRegistryObj *obj = (__bridge_transfer NvVideoAppleRegistryObj *)reg->obj;
  reg->obj = NULL;
  nv_video_teardown_registry_obj(obj);
  free(reg);
}

void nv_video_apple_registry_destroy(NvVideoAppleRegistryRef _Nullable reg) {
  if (reg == NULL || reg->is_shared) return;
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  nv_video_teardown_registry_obj(obj);
  nv_video_apple_registry_release(reg);
}

void nv_video_apple_set_callbacks(
    NvVideoAppleRegistryRef _Nullable reg,
    const NvVideoAppleEventCallbacks * _Nullable callbacks) {
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return;
  const bool hasCb = (callbacks != NULL);
  NvVideoAppleEventCallbacks copy;
  if (hasCb) {
    copy = *callbacks;
  } else {
    memset(&copy, 0, sizeof(copy));
  }
  nv_video_run_main_sync(^{
    obj->_callbacks = copy;
    obj->_hasCallbacks = hasCb ? YES : NO;
  });
}

void nv_video_apple_clear_callbacks(
    NvVideoAppleRegistryRef _Nullable reg,
    void * _Nullable expected_ctx) {
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return;
  nv_video_run_main_sync(^{
    if (expected_ctx == NULL || obj->_callbacks.ctx == expected_ctx) {
      memset(&obj->_callbacks, 0, sizeof(obj->_callbacks));
      obj->_hasCallbacks = NO;
    }
  });
}

int32_t nv_video_apple_create_session(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    const NvVideoAppleConfig * _Nullable cfg,
    uint32_t * _Nullable out_session_id) {
  if (cfg == NULL || out_session_id == NULL) return NV_VIDEO_APPLE_ERR_INVALID_ARG;
  if (!isfinite(cfg->volume)) return NV_VIDEO_APPLE_ERR_INVALID_ARG;
  if (cfg->playback_rate != 0.0f && (!isfinite(cfg->playback_rate) || cfg->playback_rate <= 0.0f)) {
    return NV_VIDEO_APPLE_ERR_INVALID_ARG;
  }
  NSString *validatedUri = nil;
  if (cfg->source_uri_len > 0u) {
    validatedUri = nv_validated_nsstring_uri(cfg->source_uri, cfg->source_uri_len);
    if (validatedUri == nil) return NV_VIDEO_APPLE_ERR_INVALID_ARG;
  }
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return NV_VIDEO_APPLE_ERR_INTERNAL;

  const NvVideoAppleConfig cfgCopy = *cfg;
  __block uint32_t createdSid = 0u;
  nv_video_run_main_sync(^{
    uint32_t sid = obj->_nextSessionId;
    while (sid == 0u || obj->_sessions[@(sid)] != nil) {
      sid = (sid == UINT32_MAX) ? 1u : (sid + 1u);
    }
    obj->_nextSessionId = (sid == UINT32_MAX) ? 1u : (sid + 1u);

    NvVideoAppleSession *session =
        [[NvVideoAppleSession alloc] initWithSessionId:sid
                                              surfaceId:surface_id
                                              reloadGen:(surface_id == 0u ? 0u : reload_gen)
                                               registry:obj
                                                 config:&cfgCopy];
    /* Insert into `_sessions` BEFORE loading the item / attaching KVO / emitting state_changed. */
    obj->_sessions[@(sid)] = session;
    [session startInitialLoadWithValidatedUri:validatedUri];
    createdSid = sid;
  });
  *out_session_id = createdSid;
  return NV_VIDEO_APPLE_OK;
}

static NvVideoAppleSession * _Nullable nv_video_lookup_authorized_on_main(
    NvVideoAppleRegistryObj *obj,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id) {
  NvVideoAppleSession *s = [obj sessionForIdOnMain:session_id];
  if (s == nil || ![s matchesSurfaceId:surface_id reloadGen:reload_gen]) {
    return nil;
  }
  return s;
}

int32_t nv_video_apple_close_session(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id) {
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return NV_VIDEO_APPLE_ERR_NOT_FOUND;
  __block int32_t status = NV_VIDEO_APPLE_ERR_NOT_FOUND;
  nv_video_run_main_sync(^{
    NvVideoAppleSession *s =
        nv_video_lookup_authorized_on_main(obj, surface_id, reload_gen, session_id);
    if (s == nil) return;
    [obj->_sessions removeObjectForKey:@(session_id)];
    [s closeAndCleanup];
    status = NV_VIDEO_APPLE_OK;
  });
  return status;
}

int32_t nv_video_apple_set_source(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    const char * _Nullable uri,
    size_t uri_len) {
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return NV_VIDEO_APPLE_ERR_NOT_FOUND;
  __block int32_t status = NV_VIDEO_APPLE_ERR_NOT_FOUND;
  nv_video_run_main_sync(^{
    NvVideoAppleSession *s =
        nv_video_lookup_authorized_on_main(obj, surface_id, reload_gen, session_id);
    if (s == nil) return;
    NSString *validated = nv_validated_nsstring_uri(uri, uri_len);
    if (validated == nil) {
      status = NV_VIDEO_APPLE_ERR_INVALID_ARG;
      return;
    }
    [s setValidatedSourceUri:validated];
    status = NV_VIDEO_APPLE_OK;
  });
  return status;
}

int32_t nv_video_apple_play(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id) {
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return NV_VIDEO_APPLE_ERR_NOT_FOUND;
  __block int32_t status = NV_VIDEO_APPLE_ERR_NOT_FOUND;
  nv_video_run_main_sync(^{
    NvVideoAppleSession *s =
        nv_video_lookup_authorized_on_main(obj, surface_id, reload_gen, session_id);
    if (s == nil) return;
    [s play];
    status = NV_VIDEO_APPLE_OK;
  });
  return status;
}

int32_t nv_video_apple_pause(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id) {
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return NV_VIDEO_APPLE_ERR_NOT_FOUND;
  __block int32_t status = NV_VIDEO_APPLE_ERR_NOT_FOUND;
  nv_video_run_main_sync(^{
    NvVideoAppleSession *s =
        nv_video_lookup_authorized_on_main(obj, surface_id, reload_gen, session_id);
    if (s == nil) return;
    [s pause];
    status = NV_VIDEO_APPLE_OK;
  });
  return status;
}

int32_t nv_video_apple_seek_ms(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    uint64_t position_ms) {
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return NV_VIDEO_APPLE_ERR_NOT_FOUND;
  __block int32_t status = NV_VIDEO_APPLE_ERR_NOT_FOUND;
  nv_video_run_main_sync(^{
    NvVideoAppleSession *s =
        nv_video_lookup_authorized_on_main(obj, surface_id, reload_gen, session_id);
    if (s == nil) return;
    [s seekMs:position_ms];
    status = NV_VIDEO_APPLE_OK;
  });
  return status;
}

int32_t nv_video_apple_set_volume(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    float volume) {
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return NV_VIDEO_APPLE_ERR_NOT_FOUND;
  __block int32_t status = NV_VIDEO_APPLE_ERR_NOT_FOUND;
  nv_video_run_main_sync(^{
    NvVideoAppleSession *s =
        nv_video_lookup_authorized_on_main(obj, surface_id, reload_gen, session_id);
    if (s == nil) return;
    if (!isfinite(volume)) {
      status = NV_VIDEO_APPLE_ERR_INVALID_ARG;
      return;
    }
    [s setVolume:volume];
    status = NV_VIDEO_APPLE_OK;
  });
  return status;
}

int32_t nv_video_apple_set_muted(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    bool muted) {
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return NV_VIDEO_APPLE_ERR_NOT_FOUND;
  __block int32_t status = NV_VIDEO_APPLE_ERR_NOT_FOUND;
  nv_video_run_main_sync(^{
    NvVideoAppleSession *s =
        nv_video_lookup_authorized_on_main(obj, surface_id, reload_gen, session_id);
    if (s == nil) return;
    [s setMuted:muted ? YES : NO];
    status = NV_VIDEO_APPLE_OK;
  });
  return status;
}

int32_t nv_video_apple_set_looping(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    bool looping) {
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return NV_VIDEO_APPLE_ERR_NOT_FOUND;
  __block int32_t status = NV_VIDEO_APPLE_ERR_NOT_FOUND;
  nv_video_run_main_sync(^{
    NvVideoAppleSession *s =
        nv_video_lookup_authorized_on_main(obj, surface_id, reload_gen, session_id);
    if (s == nil) return;
    [s setLooping:looping ? YES : NO];
    status = NV_VIDEO_APPLE_OK;
  });
  return status;
}

int32_t nv_video_apple_set_playback_rate(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    float rate) {
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return NV_VIDEO_APPLE_ERR_NOT_FOUND;
  __block int32_t status = NV_VIDEO_APPLE_ERR_NOT_FOUND;
  nv_video_run_main_sync(^{
    NvVideoAppleSession *s =
        nv_video_lookup_authorized_on_main(obj, surface_id, reload_gen, session_id);
    if (s == nil) return;
    if (!isfinite(rate) || rate <= 0.0f) {
      status = NV_VIDEO_APPLE_ERR_INVALID_ARG;
      return;
    }
    [s setPlaybackRate:rate];
    status = NV_VIDEO_APPLE_OK;
  });
  return status;
}

int32_t nv_video_apple_set_allow_background_audio(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    bool allow) {
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return NV_VIDEO_APPLE_ERR_NOT_FOUND;
  __block int32_t status = NV_VIDEO_APPLE_ERR_NOT_FOUND;
  nv_video_run_main_sync(^{
    NvVideoAppleSession *s =
        nv_video_lookup_authorized_on_main(obj, surface_id, reload_gen, session_id);
    if (s == nil) return;
    [s setAllowBackgroundAudio:allow ? YES : NO];
    status = NV_VIDEO_APPLE_OK;
  });
  return status;
}

int32_t nv_video_apple_set_progress_interval_ms(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    uint32_t interval_ms) {
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return NV_VIDEO_APPLE_ERR_NOT_FOUND;
  __block int32_t status = NV_VIDEO_APPLE_ERR_NOT_FOUND;
  nv_video_run_main_sync(^{
    NvVideoAppleSession *s =
        nv_video_lookup_authorized_on_main(obj, surface_id, reload_gen, session_id);
    if (s == nil) return;
    [s setProgressIntervalMs:interval_ms];
    status = NV_VIDEO_APPLE_OK;
  });
  return status;
}

int32_t nv_video_apple_playback_state(
    NvVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    uint32_t session_id,
    NvVideoAppleSnapshot * _Nullable out_snapshot) {
  if (out_snapshot == NULL) return NV_VIDEO_APPLE_ERR_INVALID_ARG;
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return NV_VIDEO_APPLE_ERR_NOT_FOUND;
  __block int32_t status = NV_VIDEO_APPLE_ERR_NOT_FOUND;
  nv_video_run_main_sync(^{
    NvVideoAppleSession *s =
        nv_video_lookup_authorized_on_main(obj, surface_id, reload_gen, session_id);
    if (s == nil) return;
    [s fillSnapshot:out_snapshot];
    status = NV_VIDEO_APPLE_OK;
  });
  return status;
}

void nv_video_apple_on_surface_teardown(
    NvVideoAppleRegistryRef _Nullable reg, uint32_t surface_id, uint32_t reload_gen) {
  if (surface_id == 0u) return;
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return;
  nv_video_run_main_sync(^{
    NSArray<NSNumber *> *keys = obj->_sessions.allKeys;
    for (NSNumber *k in keys) {
      NvVideoAppleSession *s = obj->_sessions[k];
      if (s.ownerSurfaceId == surface_id && s.ownerReloadGen == reload_gen) {
        [obj->_sessions removeObjectForKey:k];
        [s closeAndCleanup];
      }
    }
  });
}

bool nv_video_apple_session_has_progress_observer(
    NvVideoAppleRegistryRef _Nullable reg, uint32_t session_id) {
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return false;
  __block bool hasObs = false;
  nv_video_run_main_sync(^{
    NvVideoAppleSession *s = [obj sessionForIdOnMain:session_id];
    hasObs = (s != nil && s.hasProgressObserver);
  });
  return hasObs;
}

uint32_t nv_video_apple_session_count(NvVideoAppleRegistryRef _Nullable reg) {
  NvVideoAppleRegistryObj *obj = nv_video_reg_obj(reg);
  if (obj == nil) return 0u;
  __block uint32_t count = 0u;
  nv_video_run_main_sync(^{
    count = (uint32_t)obj->_sessions.count;
  });
  return count;
}

#endif /* !TARGET_OS_WATCH */
