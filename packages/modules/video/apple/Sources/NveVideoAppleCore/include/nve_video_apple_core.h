#ifndef NVE_VIDEO_APPLE_CORE_H
#define NVE_VIDEO_APPLE_CORE_H

#include <TargetConditionals.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __OBJC__
#import <Foundation/Foundation.h>
#if !TARGET_OS_WATCH
#import <AVFoundation/AVFoundation.h>
#import <QuartzCore/QuartzCore.h>
#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
typedef NSView NveVideoPlatformView;
#else
#import <UIKit/UIKit.h>
typedef UIView NveVideoPlatformView;
#endif
#endif
#endif

#ifdef __cplusplus
extern "C" {
#endif

typedef enum NveAppleVideoCommandKind {
  NVE_APPLE_VIDEO_CMD_PLAY = 1,
  NVE_APPLE_VIDEO_CMD_PAUSE = 2,
  NVE_APPLE_VIDEO_CMD_SEEK_MS = 3,
  NVE_APPLE_VIDEO_CMD_SET_VOLUME = 4,
} NveAppleVideoCommandKind;

typedef enum NveAppleVideoEventKind {
  NVE_APPLE_VIDEO_EVENT_READY = 0,
  NVE_APPLE_VIDEO_EVENT_PROGRESS = 1,
  NVE_APPLE_VIDEO_EVENT_ENDED = 2,
  NVE_APPLE_VIDEO_EVENT_ERROR = 3,
} NveAppleVideoEventKind;

enum {
  NVE_APPLE_VIDEO_EVENT_MASK_READY = 1u << 0,
  NVE_APPLE_VIDEO_EVENT_MASK_PROGRESS = 1u << 1,
  NVE_APPLE_VIDEO_EVENT_MASK_ENDED = 1u << 2,
  NVE_APPLE_VIDEO_EVENT_MASK_ERROR = 1u << 3,
};

/// Returns `true` if `uri` uses a safe media scheme (`https://`, `http://`, or `file://`)
/// with optional leading ASCII spaces and zero ASCII control characters.
bool nve_apple_video_is_safe_media_uri(const char * _Nullable uri, size_t len);

/// Converts finite non-negative seconds to milliseconds, clamping safely below `2^64` before cast.
uint64_t nve_apple_video_seconds_to_clamped_ms(double sec);

#ifdef __cplusplus
}
#endif

#if defined(__OBJC__) && !TARGET_OS_WATCH
NS_ASSUME_NONNULL_BEGIN

typedef void (^NveAppleVideoEventHandler)(
    uint32_t eventId,
    uint64_t posMs,
    uint64_t durMs,
    NSString * _Nullable errorText);

/// Canonical Apple (AppKit & UIKit) native `AVPlayerLayer` view shared by `apple-common` and `swiftui-kit`.
@interface NveAppleVideoPlayerView : NveVideoPlatformView
@property (nonatomic, strong, readonly) AVPlayer *nvePlayer;
@property (nonatomic, strong, readonly) AVPlayerLayer *nvePlayerLayer;
@property (nonatomic, readonly, copy, nullable) NSString *nveSourceUri;
@property (nonatomic, readonly) BOOL nveAutoplay;
@property (nonatomic, readonly) BOOL nveMuted;
@property (nonatomic, readonly) BOOL nveLooping;
@property (nonatomic, readonly) BOOL nveControls;
@property (nonatomic, readonly) BOOL nveIsPlaying;
@property (nonatomic, readonly) uint64_t nvePositionMs;
@property (nonatomic, readonly) float nveVolume;
@property (nonatomic, readonly) uint32_t nveEventMask;
@property (nonatomic, readonly) BOOL nveHasProgressObserver;
@property (nonatomic, readonly) NSUInteger nvePlayCount;
@property (nonatomic, readonly) NSUInteger nvePauseCount;
@property (nonatomic, readonly) NSUInteger nveSeekCount;
@property (nonatomic, readonly) NSUInteger nveVolumeChangeCount;
@property (nonatomic, readonly) NSUInteger nveEndedCount;

- (void)configureEventMask:(uint32_t)eventMask handler:(nullable NveAppleVideoEventHandler)handler;
- (void)applySourceUri:(NSString *)sourceUri
              autoplay:(BOOL)autoplay
                 muted:(BOOL)muted
               looping:(BOOL)looping
              controls:(BOOL)controls;
- (BOOL)dispatchCommandKind:(NveAppleVideoCommandKind)kind seekMs:(uint64_t)seekMs volume:(float)volume;
- (void)stopAndCleanup;
@end

NS_ASSUME_NONNULL_END
#endif

#endif /* NVE_VIDEO_APPLE_CORE_H */
