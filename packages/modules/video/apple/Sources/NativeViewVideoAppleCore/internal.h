#ifndef NV_VIDEO_APPLE_INTERNAL_H
#define NV_VIDEO_APPLE_INTERNAL_H

#import "nv/video/apple/core.h"
#include "../../../cxx/include/nv/video/nv_video_policy.generated.h"

#include <math.h>
#include <stdatomic.h>
#include <stdlib.h>

#ifdef NV_VIDEO_APPLE_CORE_RUST_BUILD
#define NvVideoAppleSession NvVideoAppleSession_RustBuild
#define NvVideoAppleRegistryObj NvVideoAppleRegistryObj_RustBuild
#endif

static inline float nv_video_clamp_rate(float r) {
  if (!isfinite(r)) return 1.0f;
  const float minRate = (float)NV_VIDEO_MIN_PLAYBACK_RATE_TEN_THOUSANDTHS / 10000.0f;
  const float maxRate = (float)NV_VIDEO_MAX_PLAYBACK_RATE_TEN_THOUSANDTHS / 10000.0f;
  return r < minRate ? minRate : (r > maxRate ? maxRate : r);
}

#if !TARGET_OS_WATCH

#import <dispatch/dispatch.h>

NS_ASSUME_NONNULL_BEGIN

static inline void nv_video_run_main_sync(dispatch_block_t block) {
  if ([NSThread isMainThread]) {
    block();
  } else {
    dispatch_sync(dispatch_get_main_queue(), block);
  }
}

static inline float nv_video_clamp_volume(float v) {
  if (!isfinite(v)) return 1.0f;
  return v < 0.0f ? 0.0f : (v > 1.0f ? 1.0f : v);
}

struct NvVideoAppleRegistryOpaque {
  void * _Nullable obj;
  _Atomic uint32_t refs;
  bool is_shared;
};

@class NvVideoAppleRegistryObj;

@interface NvVideoAppleSession : NSObject
@property (nonatomic, readonly) uint32_t sessionId;
@property (nonatomic, readonly) uint32_t ownerSurfaceId;
@property (nonatomic, readonly) uint32_t ownerReloadGen;
@property (nonatomic, strong, readonly) AVPlayer *player;
@property (nonatomic, readonly) uint8_t state;
@property (nonatomic, readonly) BOOL allowBackgroundAudio;
@property (nonatomic, readonly) BOOL hasProgressObserver;

- (instancetype)initWithSessionId:(uint32_t)sessionId
                        surfaceId:(uint32_t)surfaceId
                        reloadGen:(uint32_t)reloadGen
                         registry:(NvVideoAppleRegistryObj *)registry
                           config:(const NvVideoAppleConfig *)cfg;
- (void)startInitialLoadWithValidatedUri:(nullable NSString *)validatedUri;
- (BOOL)matchesSurfaceId:(uint32_t)surfaceId reloadGen:(uint32_t)reloadGen;
- (void)setValidatedSourceUri:(NSString *)uri;
- (void)play;
- (void)pause;
- (void)seekMs:(uint64_t)positionMs;
- (void)setVolume:(float)volume;
- (void)setMuted:(BOOL)muted;
- (void)setLooping:(BOOL)looping;
- (void)setPlaybackRate:(float)rate;
- (void)setAllowBackgroundAudio:(BOOL)allow;
- (void)setProgressIntervalMs:(uint32_t)intervalMs;
- (void)fillSnapshot:(NvVideoAppleSnapshot *)outSnap;
- (void)attachView:(NvAppleVideoPlayerView *)view;
- (void)detachView:(nullable NvAppleVideoPlayerView *)view isDeallocating:(BOOL)isDeallocating;
- (void)closeAndCleanup;
@end

@interface NvVideoAppleRegistryObj : NSObject {
 @package
  NSMutableDictionary<NSNumber *, NvVideoAppleSession *> *_sessions;
  uint32_t _nextSessionId;
  BOOL _hasCallbacks;
  NvVideoAppleEventCallbacks _callbacks;
}
- (nullable NvVideoAppleSession *)sessionForIdOnMain:(uint32_t)sessionId;
- (void)emitReadyForSession:(NvVideoAppleSession *)session
                 durationMs:(uint64_t)durationMs
                      width:(uint32_t)width
                     height:(uint32_t)height;
- (void)emitStateChangedForSession:(NvVideoAppleSession *)session state:(uint8_t)state;
- (void)emitProgressForSession:(NvVideoAppleSession *)session
                    positionMs:(uint64_t)posMs
                    durationMs:(uint64_t)durMs
                    bufferedMs:(uint64_t)bufMs;
- (void)emitEndedForSession:(NvVideoAppleSession *)session;
- (void)emitErrorForSession:(NvVideoAppleSession *)session
                       code:(int32_t)code
                    message:(NSString *)message;
- (void)emitPipChangedForSession:(NvVideoAppleSession *)session
                          active:(BOOL)active
                        rejected:(BOOL)rejected
                      requestGen:(uint32_t)requestGen;
- (void)closeAllSessionsOnMain;
@end

static inline NvVideoAppleRegistryObj * _Nullable nv_video_reg_obj(
    NvVideoAppleRegistryRef _Nullable reg) {
  NvVideoAppleRegistryRef resolved = reg != NULL ? reg : nv_video_apple_shared_registry();
  if (resolved == NULL || resolved->obj == NULL) return nil;
  return (__bridge NvVideoAppleRegistryObj *)resolved->obj;
}

NS_ASSUME_NONNULL_END

#endif /* !TARGET_OS_WATCH */

#endif /* NV_VIDEO_APPLE_INTERNAL_H */
