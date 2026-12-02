#ifndef NVE_VIDEO_APPLE_INTERNAL_H
#define NVE_VIDEO_APPLE_INTERNAL_H

#import "nve_video_apple_core.h"
#include "../../../cxx/include/nve/video/nve_video_policy.generated.h"

#include <stdatomic.h>
#include <stdlib.h>

#ifdef NVE_VIDEO_APPLE_CORE_RUST_BUILD
#define NveVideoAppleSession NveVideoAppleSession_RustBuild
#define NveVideoAppleRegistryObj NveVideoAppleRegistryObj_RustBuild
#endif

#if !TARGET_OS_WATCH

#import <dispatch/dispatch.h>

NS_ASSUME_NONNULL_BEGIN

static inline void nve_video_run_main_sync(dispatch_block_t block) {
  if ([NSThread isMainThread]) {
    block();
  } else {
    dispatch_sync(dispatch_get_main_queue(), block);
  }
}

static inline float nve_video_clamp_volume(float v) {
  return v < 0.0f ? 0.0f : (v > 1.0f ? 1.0f : v);
}

static inline float nve_video_clamp_rate(float r) {
  const float minRate = (float)NVE_VIDEO_MIN_PLAYBACK_RATE_TEN_THOUSANDTHS / 10000.0f;
  const float maxRate = (float)NVE_VIDEO_MAX_PLAYBACK_RATE_TEN_THOUSANDTHS / 10000.0f;
  return r < minRate ? minRate : (r > maxRate ? maxRate : r);
}

struct NveVideoAppleRegistryOpaque {
  void * _Nullable obj;
  _Atomic uint32_t refs;
  bool is_shared;
};

@class NveVideoAppleRegistryObj;

@interface NveVideoAppleSession : NSObject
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
                         registry:(NveVideoAppleRegistryObj *)registry
                           config:(const NveVideoAppleConfig *)cfg;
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
- (void)fillSnapshot:(NveVideoAppleSnapshot *)outSnap;
- (void)attachView:(NveAppleVideoPlayerView *)view;
- (void)detachView:(nullable NveAppleVideoPlayerView *)view isDeallocating:(BOOL)isDeallocating;
- (void)closeAndCleanup;
@end

@interface NveVideoAppleRegistryObj : NSObject {
 @package
  NSMutableDictionary<NSNumber *, NveVideoAppleSession *> *_sessions;
  uint32_t _nextSessionId;
  BOOL _hasCallbacks;
  NveVideoAppleEventCallbacks _callbacks;
}
- (nullable NveVideoAppleSession *)sessionForIdOnMain:(uint32_t)sessionId;
- (void)emitReadyForSession:(NveVideoAppleSession *)session
                 durationMs:(uint64_t)durationMs
                      width:(uint32_t)width
                     height:(uint32_t)height;
- (void)emitStateChangedForSession:(NveVideoAppleSession *)session state:(uint8_t)state;
- (void)emitProgressForSession:(NveVideoAppleSession *)session
                    positionMs:(uint64_t)posMs
                    durationMs:(uint64_t)durMs
                    bufferedMs:(uint64_t)bufMs;
- (void)emitEndedForSession:(NveVideoAppleSession *)session;
- (void)emitErrorForSession:(NveVideoAppleSession *)session
                       code:(int32_t)code
                    message:(NSString *)message;
- (void)closeAllSessionsOnMain;
@end

static inline NveVideoAppleRegistryObj * _Nullable nve_video_reg_obj(
    NveVideoAppleRegistryRef _Nullable reg) {
  NveVideoAppleRegistryRef resolved = reg != NULL ? reg : nve_video_apple_shared_registry();
  if (resolved == NULL || resolved->obj == NULL) return nil;
  return (__bridge NveVideoAppleRegistryObj *)resolved->obj;
}

NS_ASSUME_NONNULL_END

#endif /* !TARGET_OS_WATCH */

#endif /* NVE_VIDEO_APPLE_INTERNAL_H */
