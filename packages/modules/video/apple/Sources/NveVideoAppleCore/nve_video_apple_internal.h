#ifndef NVE_VIDEO_APPLE_INTERNAL_H
#define NVE_VIDEO_APPLE_INTERNAL_H

#import "nve_video_apple_core.h"

#ifdef NVE_VIDEO_APPLE_CORE_RUST_BUILD
#define NveVideoAppleSession NveVideoAppleSession_RustBuild
#define NveVideoAppleRegistry NveVideoAppleRegistry_RustBuild
#define NveAppleVideoPlayerView NveAppleVideoPlayerView_RustBuild
#endif

#if !TARGET_OS_WATCH

NS_ASSUME_NONNULL_BEGIN

static inline float nve_video_clamp_volume(float v) {
  return v < 0.0f ? 0.0f : (v > 1.0f ? 1.0f : v);
}

static inline float nve_video_clamp_rate(float r) {
  return r < 0.0625f ? 0.0625f : (r > 16.0f ? 16.0f : r);
}

@class NveVideoAppleRegistry;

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
                         registry:(NveVideoAppleRegistry *)registry
                           config:(const NveVideoAppleConfig *)cfg
                     validatedUri:(nullable NSString *)validatedUri;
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
- (void)detachView:(NveAppleVideoPlayerView *)view;
- (void)closeAndCleanup;
@end

@interface NveVideoAppleRegistry : NSObject {
 @package
  NSLock *_lock;
  NSMutableDictionary<NSNumber *, NveVideoAppleSession *> *_sessions;
  uint32_t _nextSessionId;
  BOOL _hasCallbacks;
  NveVideoAppleEventCallbacks _callbacks;
}
+ (instancetype)sharedRegistry;
- (nullable NveVideoAppleSession *)sessionForId:(uint32_t)sessionId;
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
- (void)closeAllSessions;
@end

static inline NveVideoAppleRegistry *nve_video_resolve_reg(NveVideoAppleRegistryRef _Nullable reg) {
  return reg != NULL ? (__bridge NveVideoAppleRegistry *)reg : [NveVideoAppleRegistry sharedRegistry];
}

NS_ASSUME_NONNULL_END

#endif /* !TARGET_OS_WATCH */

#endif /* NVE_VIDEO_APPLE_INTERNAL_H */
