#import "nve_video_apple_internal.h"

#include <ctype.h>
#include <math.h>
#include <string.h>

#if !__has_feature(objc_arc)
#error "nve_video_apple_core.m requires ARC (-fobjc-arc)"
#endif

bool nve_apple_video_is_safe_media_uri(const char * _Nullable uri, size_t len) {
  if (uri == NULL || len == 0u) return false;
  size_t off = 0u;
  while (off < len && uri[off] == ' ') ++off;
  if (off == len) return false;
  const char *s = uri + off;
  const size_t n = len - off;
  for (size_t i = 0u; i < n; ++i) {
    const unsigned char c = (unsigned char)s[i];
    if (c < 0x20u || c == 0x7Fu) return false;
  }
  static const char *const kPrefixes[3] = {"https://", "http://", "file://"};
  static const size_t kLens[3] = {8u, 7u, 7u};
  for (size_t p = 0u; p < 3u; ++p) {
    if (n <= kLens[p]) continue;
    bool ok = true;
    for (size_t i = 0u; i < kLens[p]; ++i) {
      if (tolower((unsigned char)s[i]) != (unsigned char)kPrefixes[p][i]) {
        ok = false;
        break;
      }
    }
    if (ok) return true;
  }
  return false;
}

uint64_t nve_apple_video_seconds_to_clamped_ms(double sec) {
  if (!isfinite(sec) || sec <= 0.0) return 0u;
  const double ms = sec * 1000.0;
  /* Largest IEEE-754 binary64 value strictly below 2^64 is 2^64 - 2048 (0x1.fffffffffffffp+63). */
  const double kMaxUint64AsDouble = 18446744073709549568.0;
  if (!isfinite(ms) || ms >= kMaxUint64AsDouble) return UINT64_MAX;
  return (uint64_t)ms;
}

void nve_video_apple_capabilities(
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

NveVideoAppleRegistryRef _Nonnull nve_video_apple_shared_registry(void) {
  static int kWatchDummy = 0;
  return (NveVideoAppleRegistryRef)&kWatchDummy;
}
NveVideoAppleRegistryRef _Nonnull nve_video_apple_registry_create(void) {
  return nve_video_apple_shared_registry();
}
void nve_video_apple_registry_destroy(NveVideoAppleRegistryRef _Nullable reg) { (void)reg; }
void nve_video_apple_set_callbacks(
    NveVideoAppleRegistryRef _Nullable reg, const NveVideoAppleEventCallbacks * _Nullable cb) {
  (void)reg; (void)cb;
}
int32_t nve_video_apple_create_session(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t sid, uint32_t gen,
    const NveVideoAppleConfig * _Nullable cfg, uint32_t * _Nullable out_id) {
  (void)reg; (void)sid; (void)gen; (void)cfg; (void)out_id;
  return NVE_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nve_video_apple_close_session(NveVideoAppleRegistryRef _Nullable reg, uint32_t sid) {
  (void)reg; (void)sid; return NVE_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nve_video_apple_set_source(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t sid, const char * _Nullable u, size_t n) {
  (void)reg; (void)sid; (void)u; (void)n; return NVE_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nve_video_apple_play(NveVideoAppleRegistryRef _Nullable reg, uint32_t sid) {
  (void)reg; (void)sid; return NVE_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nve_video_apple_pause(NveVideoAppleRegistryRef _Nullable reg, uint32_t sid) {
  (void)reg; (void)sid; return NVE_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nve_video_apple_seek_ms(NveVideoAppleRegistryRef _Nullable reg, uint32_t sid, uint64_t ms) {
  (void)reg; (void)sid; (void)ms; return NVE_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nve_video_apple_set_volume(NveVideoAppleRegistryRef _Nullable reg, uint32_t sid, float v) {
  (void)reg; (void)sid; (void)v; return NVE_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nve_video_apple_set_muted(NveVideoAppleRegistryRef _Nullable reg, uint32_t sid, bool m) {
  (void)reg; (void)sid; (void)m; return NVE_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nve_video_apple_set_looping(NveVideoAppleRegistryRef _Nullable reg, uint32_t sid, bool l) {
  (void)reg; (void)sid; (void)l; return NVE_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nve_video_apple_set_playback_rate(NveVideoAppleRegistryRef _Nullable reg, uint32_t sid, float r) {
  (void)reg; (void)sid; (void)r; return NVE_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nve_video_apple_set_allow_background_audio(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t sid, bool a) {
  (void)reg; (void)sid; (void)a; return NVE_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nve_video_apple_set_progress_interval_ms(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t sid, uint32_t ms) {
  (void)reg; (void)sid; (void)ms; return NVE_VIDEO_APPLE_ERR_UNSUPPORTED;
}
int32_t nve_video_apple_playback_state(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t sid, NveVideoAppleSnapshot * _Nullable out) {
  (void)reg; (void)sid; (void)out; return NVE_VIDEO_APPLE_ERR_UNSUPPORTED;
}
void nve_video_apple_on_surface_teardown(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t sid, uint32_t gen) {
  (void)reg; (void)sid; (void)gen;
}
bool nve_video_apple_session_has_progress_observer(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t sid) {
  (void)reg; (void)sid; return false;
}
uint32_t nve_video_apple_session_count(NveVideoAppleRegistryRef _Nullable reg) {
  (void)reg; return 0u;
}

#else /* !TARGET_OS_WATCH */

static NSString * _Nullable nve_validated_nsstring_uri(const char * _Nullable uri, size_t len) {
  if (!nve_apple_video_is_safe_media_uri(uri, len)) return nil;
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

@implementation NveVideoAppleRegistry

+ (instancetype)sharedRegistry {
  static NveVideoAppleRegistry *shared = nil;
  static dispatch_once_t once;
  dispatch_once(&once, ^{ shared = [[NveVideoAppleRegistry alloc] init]; });
  return shared;
}

- (instancetype)init {
  self = [super init];
  if (self) {
    _lock = [[NSLock alloc] init];
    _sessions = [[NSMutableDictionary alloc] init];
    _nextSessionId = 1u;
  }
  return self;
}

- (nullable NveVideoAppleSession *)sessionForId:(uint32_t)sessionId {
  if (sessionId == 0u) return nil;
  [_lock lock];
  NveVideoAppleSession *s = _sessions[@(sessionId)];
  [_lock unlock];
  return s;
}

- (void)emitReadyForSession:(NveVideoAppleSession *)session
                 durationMs:(uint64_t)durationMs
                      width:(uint32_t)width
                     height:(uint32_t)height {
  [_lock lock];
  const BOOL has = _hasCallbacks;
  const NveVideoAppleEventCallbacks cb = _callbacks;
  [_lock unlock];
  if (has && cb.on_ready != NULL) {
    cb.on_ready(cb.ctx, session.ownerSurfaceId, session.ownerReloadGen,
                session.sessionId, durationMs, width, height);
  }
}

- (void)emitStateChangedForSession:(NveVideoAppleSession *)session state:(uint8_t)state {
  [_lock lock];
  const BOOL has = _hasCallbacks;
  const NveVideoAppleEventCallbacks cb = _callbacks;
  [_lock unlock];
  if (has && cb.on_state_changed != NULL) {
    cb.on_state_changed(cb.ctx, session.ownerSurfaceId, session.ownerReloadGen,
                        session.sessionId, state);
  }
}

- (void)emitProgressForSession:(NveVideoAppleSession *)session
                    positionMs:(uint64_t)posMs
                    durationMs:(uint64_t)durMs
                    bufferedMs:(uint64_t)bufMs {
  [_lock lock];
  const BOOL has = _hasCallbacks;
  const NveVideoAppleEventCallbacks cb = _callbacks;
  [_lock unlock];
  if (has && cb.on_progress != NULL) {
    cb.on_progress(cb.ctx, session.ownerSurfaceId, session.ownerReloadGen,
                   session.sessionId, posMs, durMs, bufMs);
  }
}

- (void)emitEndedForSession:(NveVideoAppleSession *)session {
  [_lock lock];
  const BOOL has = _hasCallbacks;
  const NveVideoAppleEventCallbacks cb = _callbacks;
  [_lock unlock];
  if (has && cb.on_ended != NULL) {
    cb.on_ended(cb.ctx, session.ownerSurfaceId, session.ownerReloadGen, session.sessionId);
  }
}

- (void)emitErrorForSession:(NveVideoAppleSession *)session
                       code:(int32_t)code
                    message:(NSString *)message {
  [_lock lock];
  const BOOL has = _hasCallbacks;
  const NveVideoAppleEventCallbacks cb = _callbacks;
  [_lock unlock];
  if (has && cb.on_error != NULL) {
    NSData *utf8 = [message dataUsingEncoding:NSUTF8StringEncoding];
    cb.on_error(cb.ctx, session.ownerSurfaceId, session.ownerReloadGen,
                session.sessionId, code,
                utf8 != nil ? (const char *)utf8.bytes : NULL,
                utf8 != nil ? utf8.length : 0u);
  }
}

- (void)closeAllSessions {
  [_lock lock];
  NSArray<NveVideoAppleSession *> *all = _sessions.allValues;
  [_sessions removeAllObjects];
  [_lock unlock];
  for (NveVideoAppleSession *s in all) {
    [s closeAndCleanup];
  }
}

@end

NS_ASSUME_NONNULL_END

NveVideoAppleRegistryRef _Nonnull nve_video_apple_shared_registry(void) {
  return (__bridge NveVideoAppleRegistryRef)[NveVideoAppleRegistry sharedRegistry];
}

NveVideoAppleRegistryRef _Nonnull nve_video_apple_registry_create(void) {
  NveVideoAppleRegistry *r = [[NveVideoAppleRegistry alloc] init];
  return (NveVideoAppleRegistryRef)CFBridgingRetain(r);
}

void nve_video_apple_registry_destroy(NveVideoAppleRegistryRef _Nullable reg) {
  if (reg == NULL || reg == nve_video_apple_shared_registry()) return;
  NveVideoAppleRegistry *r = (__bridge_transfer NveVideoAppleRegistry *)reg;
  [r closeAllSessions];
}

void nve_video_apple_set_callbacks(
    NveVideoAppleRegistryRef _Nullable reg,
    const NveVideoAppleEventCallbacks * _Nullable callbacks) {
  NveVideoAppleRegistry *r = nve_video_resolve_reg(reg);
  [r->_lock lock];
  if (callbacks != NULL) {
    r->_callbacks = *callbacks;
    r->_hasCallbacks = YES;
  } else {
    memset(&r->_callbacks, 0, sizeof(r->_callbacks));
    r->_hasCallbacks = NO;
  }
  [r->_lock unlock];
}

int32_t nve_video_apple_create_session(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t surface_id,
    uint32_t reload_gen,
    const NveVideoAppleConfig * _Nullable cfg,
    uint32_t * _Nullable out_session_id) {
  if (cfg == NULL || out_session_id == NULL) return NVE_VIDEO_APPLE_ERR_INVALID_ARG;
  if (!isfinite(cfg->volume)) return NVE_VIDEO_APPLE_ERR_INVALID_ARG;
  if (cfg->playback_rate != 0.0f && (!isfinite(cfg->playback_rate) || cfg->playback_rate <= 0.0f)) {
    return NVE_VIDEO_APPLE_ERR_INVALID_ARG;
  }
  NSString *validatedUri = nil;
  if (cfg->source_uri_len > 0u) {
    validatedUri = nve_validated_nsstring_uri(cfg->source_uri, cfg->source_uri_len);
    if (validatedUri == nil) return NVE_VIDEO_APPLE_ERR_INVALID_ARG;
  }
  NveVideoAppleRegistry *r = nve_video_resolve_reg(reg);
  [r->_lock lock];
  uint32_t sid = r->_nextSessionId++;
  if (sid == 0u) sid = r->_nextSessionId++;
  [r->_lock unlock];

  NveVideoAppleSession *session = [[NveVideoAppleSession alloc] initWithSessionId:sid
                                                                        surfaceId:surface_id
                                                                        reloadGen:reload_gen
                                                                         registry:r
                                                                           config:cfg
                                                                     validatedUri:validatedUri];
  [r->_lock lock];
  r->_sessions[@(sid)] = session;
  [r->_lock unlock];
  *out_session_id = sid;
  return NVE_VIDEO_APPLE_OK;
}

int32_t nve_video_apple_close_session(NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id) {
  NveVideoAppleRegistry *r = nve_video_resolve_reg(reg);
  [r->_lock lock];
  NveVideoAppleSession *s = r->_sessions[@(session_id)];
  if (s != nil) [r->_sessions removeObjectForKey:@(session_id)];
  [r->_lock unlock];
  if (s == nil) return NVE_VIDEO_APPLE_ERR_NOT_FOUND;
  [s closeAndCleanup];
  return NVE_VIDEO_APPLE_OK;
}

int32_t nve_video_apple_set_source(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t session_id,
    const char * _Nullable uri,
    size_t uri_len) {
  NSString *validated = nve_validated_nsstring_uri(uri, uri_len);
  if (validated == nil) return NVE_VIDEO_APPLE_ERR_INVALID_ARG;
  NveVideoAppleSession *s = [nve_video_resolve_reg(reg) sessionForId:session_id];
  if (s == nil) return NVE_VIDEO_APPLE_ERR_NOT_FOUND;
  [s setValidatedSourceUri:validated];
  return NVE_VIDEO_APPLE_OK;
}

int32_t nve_video_apple_play(NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id) {
  NveVideoAppleSession *s = [nve_video_resolve_reg(reg) sessionForId:session_id];
  if (s == nil) return NVE_VIDEO_APPLE_ERR_NOT_FOUND;
  [s play];
  return NVE_VIDEO_APPLE_OK;
}

int32_t nve_video_apple_pause(NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id) {
  NveVideoAppleSession *s = [nve_video_resolve_reg(reg) sessionForId:session_id];
  if (s == nil) return NVE_VIDEO_APPLE_ERR_NOT_FOUND;
  [s pause];
  return NVE_VIDEO_APPLE_OK;
}

int32_t nve_video_apple_seek_ms(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id, uint64_t position_ms) {
  NveVideoAppleSession *s = [nve_video_resolve_reg(reg) sessionForId:session_id];
  if (s == nil) return NVE_VIDEO_APPLE_ERR_NOT_FOUND;
  [s seekMs:position_ms];
  return NVE_VIDEO_APPLE_OK;
}

int32_t nve_video_apple_set_volume(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id, float volume) {
  if (!isfinite(volume)) return NVE_VIDEO_APPLE_ERR_INVALID_ARG;
  NveVideoAppleSession *s = [nve_video_resolve_reg(reg) sessionForId:session_id];
  if (s == nil) return NVE_VIDEO_APPLE_ERR_NOT_FOUND;
  [s setVolume:volume];
  return NVE_VIDEO_APPLE_OK;
}

int32_t nve_video_apple_set_muted(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id, bool muted) {
  NveVideoAppleSession *s = [nve_video_resolve_reg(reg) sessionForId:session_id];
  if (s == nil) return NVE_VIDEO_APPLE_ERR_NOT_FOUND;
  [s setMuted:muted ? YES : NO];
  return NVE_VIDEO_APPLE_OK;
}

int32_t nve_video_apple_set_looping(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id, bool looping) {
  NveVideoAppleSession *s = [nve_video_resolve_reg(reg) sessionForId:session_id];
  if (s == nil) return NVE_VIDEO_APPLE_ERR_NOT_FOUND;
  [s setLooping:looping ? YES : NO];
  return NVE_VIDEO_APPLE_OK;
}

int32_t nve_video_apple_set_playback_rate(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id, float rate) {
  if (!isfinite(rate) || rate <= 0.0f) return NVE_VIDEO_APPLE_ERR_INVALID_ARG;
  NveVideoAppleSession *s = [nve_video_resolve_reg(reg) sessionForId:session_id];
  if (s == nil) return NVE_VIDEO_APPLE_ERR_NOT_FOUND;
  [s setPlaybackRate:rate];
  return NVE_VIDEO_APPLE_OK;
}

int32_t nve_video_apple_set_allow_background_audio(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id, bool allow) {
  NveVideoAppleSession *s = [nve_video_resolve_reg(reg) sessionForId:session_id];
  if (s == nil) return NVE_VIDEO_APPLE_ERR_NOT_FOUND;
  [s setAllowBackgroundAudio:allow ? YES : NO];
  return NVE_VIDEO_APPLE_OK;
}

int32_t nve_video_apple_set_progress_interval_ms(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id, uint32_t interval_ms) {
  NveVideoAppleSession *s = [nve_video_resolve_reg(reg) sessionForId:session_id];
  if (s == nil) return NVE_VIDEO_APPLE_ERR_NOT_FOUND;
  [s setProgressIntervalMs:interval_ms];
  return NVE_VIDEO_APPLE_OK;
}

int32_t nve_video_apple_playback_state(
    NveVideoAppleRegistryRef _Nullable reg,
    uint32_t session_id,
    NveVideoAppleSnapshot * _Nullable out_snapshot) {
  if (out_snapshot == NULL) return NVE_VIDEO_APPLE_ERR_INVALID_ARG;
  NveVideoAppleSession *s = [nve_video_resolve_reg(reg) sessionForId:session_id];
  if (s == nil) return NVE_VIDEO_APPLE_ERR_NOT_FOUND;
  [s fillSnapshot:out_snapshot];
  return NVE_VIDEO_APPLE_OK;
}

void nve_video_apple_on_surface_teardown(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t surface_id, uint32_t reload_gen) {
  if (surface_id == 0u) return;
  NveVideoAppleRegistry *r = nve_video_resolve_reg(reg);
  NSMutableArray<NveVideoAppleSession *> *closing = [[NSMutableArray alloc] init];
  [r->_lock lock];
  NSArray<NSNumber *> *keys = r->_sessions.allKeys;
  for (NSNumber *k in keys) {
    NveVideoAppleSession *s = r->_sessions[k];
    if (s.ownerSurfaceId == surface_id && s.ownerReloadGen == reload_gen) {
      [closing addObject:s];
      [r->_sessions removeObjectForKey:k];
    }
  }
  [r->_lock unlock];
  for (NveVideoAppleSession *s in closing) {
    [s closeAndCleanup];
  }
}

bool nve_video_apple_session_has_progress_observer(
    NveVideoAppleRegistryRef _Nullable reg, uint32_t session_id) {
  NveVideoAppleSession *s = [nve_video_resolve_reg(reg) sessionForId:session_id];
  return s != nil && s.hasProgressObserver;
}

uint32_t nve_video_apple_session_count(NveVideoAppleRegistryRef _Nullable reg) {
  NveVideoAppleRegistry *r = nve_video_resolve_reg(reg);
  [r->_lock lock];
  const uint32_t count = (uint32_t)r->_sessions.count;
  [r->_lock unlock];
  return count;
}

#endif /* !TARGET_OS_WATCH */
