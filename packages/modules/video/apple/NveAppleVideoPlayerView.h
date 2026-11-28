#pragma once

#import <Foundation/Foundation.h>
#import <QuartzCore/QuartzCore.h>
#import <TargetConditionals.h>

#if !TARGET_OS_WATCH
#import <AVFoundation/AVFoundation.h>

#if TARGET_OS_OSX
#import <AppKit/AppKit.h>
typedef NSView NveVideoPlatformView;
#else
#import <UIKit/UIKit.h>
typedef UIView NveVideoPlatformView;
#endif

#import "NveAppleTablePlugin.h"

#include <cstdint>
#include <memory>
#include <optional>
#include <span>
#include <string_view>

namespace nve::video::apple {

struct VideoPlayerProps {
  std::string_view source_uri;
  bool autoplay{false};
  bool muted{false};
  bool looping{false};
  bool controls{true};
};

enum class VideoPlayerCommandKind : uint32_t {
  Play = 1,
  Pause = 2,
  SeekMs = 3,
  SetVolume = 4,
};

struct VideoPlayerCommand {
  VideoPlayerCommandKind kind{VideoPlayerCommandKind::Play};
  uint64_t seek_ms{0};
  float volume{1.0f};
};

/// Returns `true` if `uri` uses a safe media scheme (`https://`, `http://`, or `file://`).
bool is_safe_apple_media_uri(std::string_view uri) noexcept;

/// Converts finite non-negative seconds to milliseconds, clamping safely below `2^64` before cast.
uint64_t seconds_to_clamped_ms(double sec) noexcept;

/// Decodes a compact LE `NveTableCommand` payload matching `nve_video::VideoPlayerCommand`.
std::optional<VideoPlayerCommand> decode_video_command(uint32_t op,
                                                       std::span<const uint8_t> payload) noexcept;

/// Returns a `TablePlugin` binding `nve.video_player` (`NVE_TABLE_VIDEO_PLAYER_DESC`) to
/// `NveAppleVideoPlayerView` via `nve::host::BoundTable`.
std::shared_ptr<nve::apple::TablePlugin> make_video_table_plugin();

}  // namespace nve::video::apple

NS_ASSUME_NONNULL_BEGIN

/// Shared Apple (AppKit & UIKit) native `AVPlayerLayer` adapter for `nve.video_player`.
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

- (void)configureEventHost:(nullable NveAppleComponentHost *)host
                    nodeId:(uint32_t)nodeId
                 eventMask:(uint32_t)eventMask;
- (void)applyVideoProps:(const nve::video::apple::VideoPlayerProps &)props;
- (BOOL)dispatchVideoCommand:(const nve::video::apple::VideoPlayerCommand &)cmd;
- (void)stopAndCleanup;
@end

NS_ASSUME_NONNULL_END
#endif
